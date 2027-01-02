//! A short way to write down the XML of new objects.
//!
//! `Name=text`, `Name{A=1;B=2}` for what is inside, and `Name` alone for nothing. Before these can come `:Kind` for a
//! type, `@arrays` for a namespace (see [`SPACES`]), or `~` for a value that is missing. `Name#RRGGBB` and
//! `Name#RRGGBBAA` are colors.

use altium_io::xml::Element;

use super::values::{leaf, paint, paint_with_light};

/// The namespaces that Altium's files use inside, all but the last with the prefix `a`.
const SPACES: [(&str, &str); 6] = [
    (
        "arrays",
        "http://schemas.microsoft.com/2003/10/Serialization/Arrays",
    ),
    ("system", "http://schemas.datacontract.org/2004/07/System"),
    (
        "generic",
        "http://schemas.datacontract.org/2004/07/System.Collections.Generic",
    ),
    (
        "media",
        "http://schemas.datacontract.org/2004/07/System.Windows.Media",
    ),
    (
        "contracts",
        "http://schemas.datacontract.org/2004/07/Altium.Designer.PcbDrawing.Contracts",
    ),
    (
        "board",
        "http://schemas.datacontract.org/2004/07/Altium.Designer.PcbDrawing.Implementation.Data.Serialization.V1.Document.Page.Item.Board",
    ),
];

/// Reads elements. What is written here is part of the program, so that a mistake is found by its tests.
pub fn elements(plan: &str) -> Vec<Element<'static>> {
    let (found, rest) = list(plan);
    debug_assert!(rest.is_empty(), "this is left over: {rest}");
    found
}

/// The same for only one.
pub fn element(plan: &str) -> Element<'static> {
    elements(plan)
        .into_iter()
        .next()
        .unwrap_or_else(|| Element::new("Nothing"))
}

fn list(mut rest: &str) -> (Vec<Element<'static>>, &str) {
    let mut found = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c == ';' || c.is_whitespace());
        if rest.is_empty() || rest.starts_with('}') {
            return (found, rest);
        }
        let (element, more) = one(rest);
        found.push(element);
        rest = more;
    }
}

fn one(plan: &str) -> (Element<'static>, &str) {
    let end = plan
        .find(['=', '{', '}', ';', '#', '~'])
        .unwrap_or(plan.len());
    let (head, rest) = plan.split_at(end);
    let (head, space) = head.trim().split_once('@').unwrap_or((head.trim(), ""));
    // `a:` is a prefix, and any other name goes before a type.
    let after = if head.starts_with("a:") { 2 } else { 0 };
    let (name, kind) = match head[after..].split_once(':') {
        Some((name, kind)) => (&head[..after + name.len()], kind),
        None => (head, ""),
    };
    let mut attributes = String::new();
    if !kind.is_empty() {
        attributes = format!(" i:type=\"{kind}\"");
    }
    if rest.starts_with('~') {
        attributes.push_str(" i:nil=\"true\"");
    }
    if let Some((_, address)) = SPACES.iter().find(|(name, _)| *name == space) {
        let prefix = if space == "board" { "" } else { ":a" };
        attributes.push_str(&format!(" xmlns{prefix}=\"{address}\""));
    }
    let value = |rest: &str| rest.find([';', '}']).unwrap_or(rest.len());
    let (mut element, rest) = match rest.chars().next() {
        Some('=') => {
            let end = 1 + value(&rest[1..]);
            (leaf(name, &rest[1..end]), &rest[end..])
        }
        Some('#') => {
            let end = 1 + value(&rest[1..]);
            let part = |i: usize| {
                rest.get(1 + 2 * i..3 + 2 * i)
                    .and_then(|t| u8::from_str_radix(t, 16).ok())
            };
            let color = [0, 1, 2].map(|i| part(i).unwrap_or(0));
            let all = [
                color[0],
                color[1],
                color[2],
                if end > 7 { part(3).unwrap_or(255) } else { 255 },
            ];
            let made = if space == "media" {
                let mut made = paint_with_light(name, all);
                for child in made.children_mut() {
                    child.name = format!("a:{}", child.name).into();
                }
                made
            } else {
                paint(name, all)
            };
            (made, &rest[end..])
        }
        Some('{') => {
            let (inside, rest) = list(&rest[1..]);
            debug_assert!(rest.starts_with('}'), "{name} isn't closed");
            let mut made = Element::new(name.to_owned());
            inside.into_iter().for_each(|c| made.push(c));
            (made, rest.get(1..).unwrap_or_default())
        }
        Some('~') => (Element::new(name.to_owned()), &rest[1..]),
        _ => (Element::new(name.to_owned()), rest),
    };
    element.attributes = attributes.into();
    (element, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_become_xml() {
        let made = elements(
            "A{B=one two;C;D~};\n E:Kind@arrays{a:int=1;a:int=2};F#010203;G@media#FF000080;H@board=x",
        );
        let made: Vec<String> = made.iter().map(ToString::to_string).collect();
        assert_eq!(made[0], "<A><B>one two</B><C/><D i:nil=\"true\"/></A>");
        let arrays = SPACES[0].1;
        assert_eq!(
            made[1],
            format!("<E i:type=\"Kind\" xmlns:a=\"{arrays}\"><a:int>1</a:int><a:int>2</a:int></E>")
        );
        assert_eq!(made[2], "<F><A>255</A><B>3</B><G>2</G><R>1</R></F>");
        assert!(
            made[3].contains("<a:A>128</a:A><a:B>0</a:B>") && made[3].contains("<a:ScR>1</a:ScR>"),
            "{}",
            made[3]
        );
        assert!(made[4].starts_with("<H xmlns=\"http"));
        assert_eq!(made.len(), 5);
    }
}
