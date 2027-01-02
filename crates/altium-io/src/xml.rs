//! XML that is written back just as it was, but for what is changed.
//!
//! Only as much of XML as Altium's own files need: no document types, and no entities apart from the usual ones.
//! Everything that isn't an element, such as a comment, is kept as it is.

use std::borrow::Cow;

/// Deeper than this, a file is damaged. It keeps reading it from using up the stack.
const DEEPEST: usize = 200;
/// Elements, texts and ends of elements. The largest drawing that we know has 7 million. Each needs far more memory
/// than it has letters.
const MOST_NODES: usize = 24_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node<'a> {
    Element(Element<'a>),
    /// Text, comments and the like, as they are written.
    Text(Cow<'a, str>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element<'a> {
    pub name: Cow<'a, str>,
    /// All of them as they are written, with the space in front.
    pub attributes: Cow<'a, str>,
    pub nodes: Vec<Node<'a>>,
    /// Whether it is written as `<A/>`.
    short: bool,
}

/// What `<...>` is.
enum Tag<'a> {
    Open {
        name: &'a str,
        attributes: &'a str,
        short: bool,
    },
    Close(&'a str),
    Other,
}

/// Reads the tag at the start of `text`, and returns its length.
fn tag(text: &str) -> Option<(Tag<'_>, usize)> {
    for (start, end) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")] {
        if text.starts_with(start) {
            return Some((Tag::Other, text.find(end)? + end.len()));
        }
    }
    let mut quote = None;
    let end = text.bytes().position(|b| match quote {
        Some(q) => {
            if b == q {
                quote = None;
            }
            false
        }
        None if b == b'"' || b == b'\'' => {
            quote = Some(b);
            false
        }
        None => b == b'>',
    })?;
    let inside = &text[1..end];
    if inside.starts_with('!') {
        return None;
    }
    let length = end + 1;
    if let Some(name) = inside.strip_prefix('/') {
        return Some((Tag::Close(name.trim_end()), length));
    }
    let short = inside.ends_with('/');
    let inside = inside.strip_suffix('/').unwrap_or(inside);
    let split = inside.find(|c: char| c.is_ascii_whitespace());
    let (name, attributes) = inside.split_at(split.unwrap_or(inside.len()));
    if name.is_empty() {
        return None;
    }
    let open = Tag::Open {
        name,
        attributes,
        short,
    };
    Some((open, length))
}

/// The elements directly inside the outermost one, as names and texts, with what is before and after them. `None` if
/// there is anything else among them, or if it isn't well formed.
#[allow(clippy::type_complexity)] // Three parts of one text, named above.
pub(crate) fn split(text: &str) -> Option<(&str, Vec<(&str, &str)>, &str)> {
    let mut at = 0;
    let mut open: Vec<&str> = Vec::new();
    let mut start = None;
    let mut parts = Vec::new();
    let mut begun = 0;
    while let Some(next) = text[at..].find('<') {
        if open.len() == 1 && next > 0 {
            return None;
        }
        at += next;
        let (found, length) = tag(&text[at..])?;
        match found {
            Tag::Open { name, short, .. } => {
                match open.len() {
                    0 if start.is_some() || short => return None,
                    0 => start = Some(at + length),
                    1 => begun = at,
                    _ => {}
                }
                if open.len() == 1 && short {
                    parts.push((name, &text[at..at + length]));
                }
                if !short {
                    open.push(name);
                }
            }
            Tag::Close(name) => {
                if open.pop() != Some(name) {
                    return None;
                }
                match open.len() {
                    0 => return Some((&text[..start?], parts, &text[at..])),
                    1 => parts.push((name, &text[begun..at + length])),
                    _ => {}
                }
            }
            Tag::Other if open.len() == 1 => return None,
            Tag::Other => {}
        }
        at += length;
    }
    None
}

impl<'a> Element<'a> {
    pub fn new(name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            name: name.into(),
            attributes: Cow::Borrowed(""),
            nodes: Vec::new(),
            short: true,
        }
    }

    /// An element with a text, which isn't escaped yet.
    pub fn with_text(name: impl Into<Cow<'a, str>>, text: &str) -> Self {
        let mut element = Self::new(name);
        element.set_text(text);
        element
    }

    /// Reads the only element in a text. `None` if the text isn't well formed.
    pub fn parse(text: &'a str) -> Option<Self> {
        let mut done: Option<Self> = None;
        let mut open: Vec<Self> = Vec::new();
        let mut at = 0;
        let mut count = 0;
        while at < text.len() {
            count += 1;
            if count > MOST_NODES {
                return None;
            }
            let rest = &text[at..];
            let node = if rest.starts_with('<') {
                let (found, length) = tag(rest)?;
                at += length;
                match found {
                    Tag::Open {
                        name,
                        attributes,
                        short,
                    } => {
                        let element = Self {
                            name: Cow::Borrowed(name),
                            attributes: Cow::Borrowed(attributes),
                            nodes: Vec::new(),
                            short,
                        };
                        if !short {
                            open.push(element);
                            if open.len() > DEEPEST {
                                return None;
                            }
                            continue;
                        }
                        Node::Element(element)
                    }
                    Tag::Close(name) => {
                        let element = open.pop().filter(|e| e.name == name)?;
                        Node::Element(element)
                    }
                    Tag::Other => Node::Text(Cow::Borrowed(&rest[..length])),
                }
            } else {
                let length = rest.find('<').unwrap_or(rest.len());
                at += length;
                Node::Text(Cow::Borrowed(&rest[..length]))
            };
            match (open.last_mut(), node) {
                (Some(parent), node) => parent.nodes.push(node),
                (None, Node::Element(element)) if done.is_none() => done = Some(element),
                (None, _) => return None,
            }
        }
        done.filter(|_| open.is_empty())
    }

    pub fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        out.push_str(&self.attributes);
        if self.short && self.nodes.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for node in &self.nodes {
            match node {
                Node::Element(element) => element.write(out),
                Node::Text(text) => out.push_str(text),
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }

    /// The same, independent of the text it was read from.
    pub fn into_owned(self) -> Element<'static> {
        let nodes = self.nodes.into_iter().map(|node| match node {
            Node::Element(element) => Node::Element(element.into_owned()),
            Node::Text(text) => Node::Text(Cow::Owned(text.into_owned())),
        });
        Element {
            name: Cow::Owned(self.name.into_owned()),
            attributes: Cow::Owned(self.attributes.into_owned()),
            nodes: nodes.collect(),
            short: self.short,
        }
    }

    pub fn children(&self) -> impl Iterator<Item = &Self> {
        self.nodes.iter().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    pub fn children_mut(&mut self) -> impl Iterator<Item = &mut Self> {
        self.nodes.iter_mut().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    /// The name without the prefix of its namespace.
    pub fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or_default()
    }

    /// Follows names from here, such as `Location/X`.
    pub fn at(&self, path: &str) -> Option<&Self> {
        path.split('/').try_fold(self, |element, name| {
            element.children().find(|c| c.local() == name)
        })
    }

    pub fn at_mut(&mut self, path: &str) -> Option<&mut Self> {
        path.split('/').try_fold(self, |element, name| {
            element.children_mut().find(|c| c.local() == name)
        })
    }

    /// The value of an attribute, without regard to namespaces. It isn't unescaped.
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let mut rest = self.attributes.trim_start();
        while let Some((key, after)) = rest.split_once('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, more) = after[1..].split_once(quote)?;
            if key.trim_end().rsplit(':').next() == Some(name) {
                return Some(value);
            }
            rest = more.trim_start();
        }
        None
    }

    /// Whether it stands for nothing at all, rather than for an empty text.
    pub fn is_nil(&self) -> bool {
        self.attribute("nil") == Some("true")
    }

    /// Its own text, without that of elements inside.
    pub fn text(&self) -> String {
        let texts = self.nodes.iter().filter_map(|node| match node {
            Node::Text(text) => Some(unescape(text)),
            Node::Element(_) => None,
        });
        texts.collect()
    }

    /// Puts a text in place of everything inside.
    pub fn set_text(&mut self, text: &str) {
        if self.is_nil() {
            // What else there is, such as a namespace, stays.
            let kept = self.attributes.replacen(" i:nil=\"true\"", "", 1);
            self.attributes = Cow::Owned(kept);
        }
        self.nodes = match text {
            "" => Vec::new(),
            _ => vec![Node::Text(Cow::Owned(escape(text)))],
        };
    }

    pub fn push(&mut self, element: Self) {
        self.nodes.push(Node::Element(element));
    }

    /// Takes out the elements directly inside that `gone` names.
    pub fn remove(&mut self, mut gone: impl FnMut(&Self) -> bool) {
        self.nodes.retain(|node| match node {
            Node::Element(element) => !gone(element),
            Node::Text(_) => true,
        });
    }
}

impl std::fmt::Display for Element<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = String::new();
        self.write(&mut out);
        f.write_str(&out)
    }
}

fn unescape(text: &str) -> Cow<'_, str> {
    if text.starts_with("<!--") || text.starts_with("<?") {
        return Cow::Borrowed("");
    }
    if let Some(text) = text.strip_prefix("<![CDATA[") {
        return Cow::Borrowed(text.strip_suffix("]]>").unwrap_or(text));
    }
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').unwrap_or(0);
        let name = rest.get(1..end).unwrap_or_default();
        let found = match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name.strip_prefix('#').and_then(|number| {
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => number.parse(),
                };
                char::from_u32(code.ok()?)
            }),
        };
        match found {
            Some(letter) => {
                out.push(letter);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Escapes a text as .NET does.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\r' => out.push_str("&#xD;"),
            // XML can't have these at all.
            '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(letter),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"<A xmlns:i="x"><B i:type="C &gt; > D">a&amp;b&#xD;</B><!-- <Z> --><N i:nil="true"/><E></E></A>"#;

    #[test]
    fn what_isnt_changed_stays_as_it_was() {
        let mut a = Element::parse(TEXT).unwrap();
        assert_eq!(a.to_string(), TEXT);
        assert_eq!(a.at("B").unwrap().text(), "a&b\r");
        assert_eq!(
            a.at("B").unwrap().attribute("type"),
            Some("C &gt; > D"),
            "attributes stay escaped"
        );
        assert!(a.at("N").unwrap().is_nil() && !a.at("E").unwrap().is_nil());
        a.at_mut("N").unwrap().set_text("1 < 2");
        a.at_mut("E").unwrap().set_text("x\r\n\u{1}");
        let wanted = TEXT
            .replace(r#"<N i:nil="true"/>"#, "<N>1 &lt; 2</N>")
            .replace("<E></E>", "<E>x&#xD;\n</E>");
        assert_eq!(a.to_string(), wanted);
    }

    #[test]
    fn damaged_texts_are_refused() {
        for text in [
            "",
            "<A>",
            "<A></B>",
            "<A/><B/>",
            "</A>",
            "<A",
            "<A b='>",
            "a<A/>",
            "<>",
            "<A><!DOCTYPE x></A>",
        ] {
            assert!(Element::parse(text).is_none(), "{text}");
        }
        assert!(Element::parse(&"<A>".repeat(1_000_000)).is_none());
    }

    #[test]
    fn the_outermost_element_is_taken_apart() {
        let (start, parts, end) = split("<A x='1'><B><C/></B><D/></A>").unwrap();
        assert_eq!((start, end), ("<A x='1'>", "</A>"));
        assert_eq!(parts, [("B", "<B><C/></B>"), ("D", "<D/>")]);
        assert!(split("<A>text<B/></A>").is_none());
        assert!(split("<A><B></A></B>").is_none());
    }
}
