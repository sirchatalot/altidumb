//! Names of nets, pins and buses, which KiCad marks in another way.

use std::collections::BTreeMap;

/// Names of KiCad's groups of nets, and what is in them.
pub(super) type Aliases = BTreeMap<String, Vec<String>>;

/// Without what would end a field in a record.
pub(super) fn plain(text: &str) -> String {
    let text = text.replace(['|', '\0', '\''], "");
    text.replace(['\r', '\n'], " ").trim().to_owned()
}

/// The parts of a text, and whether they are marked: `~{RESET}` has a bar over it. Marks for raised and lowered
/// letters are left out, and so are the names of letters that KiCad can't have in names, such as `{slash}`.
fn parts(text: &str) -> Vec<(String, bool)> {
    let mut out = vec![(String::new(), false)];
    let mut open = Vec::new();
    let mut rest = text;
    while let Some(letter) = rest.chars().next() {
        let bars = open.contains(&true);
        if let Some(after) = rest.strip_prefix("{slash}") {
            out.push(("/".to_owned(), bars));
            rest = after;
            continue;
        }
        let mark = ["~{", "^{", "_{"].iter().find(|m| rest.starts_with(**m));
        if let Some(mark) = mark {
            open.push(*mark == "~{");
            rest = &rest[mark.len()..];
            continue;
        }
        rest = &rest[letter.len_utf8()..];
        match letter {
            '}' if !open.is_empty() => {
                open.pop();
            }
            _ => match out.last_mut() {
                Some((own, same)) if *same == bars => own.push(letter),
                _ => out.push((letter.to_string(), bars)),
            },
        }
    }
    out
}

/// A name as Altium writes it, with a backslash after each letter that has a bar over it.
pub(super) fn barred(text: &str) -> String {
    let parts = parts(text).into_iter();
    let parts = parts.map(|(part, has_bar)| match has_bar {
        true => part.chars().flat_map(|c| [c, '\\']).collect(),
        false => part,
    });
    plain(&parts.collect::<String>())
}

/// A text that can't have bars.
pub(super) fn unmarked(text: &str) -> String {
    parts(text).into_iter().map(|(part, _)| part).collect()
}

/// Nets of different names that go together in one bus, as in `USB{DP DM}` or `RAM{HyperRAM}`. Altium's counterpart
/// is a harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Group {
    /// What comes before it, which may be nothing.
    pub prefix: String,
    /// What the harness is called.
    pub kind: String,
    pub members: Vec<String>,
}

impl Group {
    pub fn read(text: &str, aliases: &Aliases) -> Option<Self> {
        let inside = text.strip_suffix('}')?;
        let open = inside.char_indices().find(|(at, c)| {
            let before = inside[..*at].chars().next_back();
            *c == '{' && !matches!(before, Some('~' | '^' | '_'))
        });
        let (prefix, list) = (&text[..open?.0], &inside[open?.0 + 1..]);
        let names: Vec<&str> = list.split_whitespace().collect();
        let mut members = Vec::new();
        for name in &names {
            match aliases.get(*name) {
                Some(own) => members.extend(own.iter().flat_map(|m| signals(m))),
                None => members.extend(signals(name)),
            }
        }
        let kind = match names.as_slice() {
            [] => return None,
            [only] if aliases.contains_key(*only) => (*only).to_owned(),
            _ => names.join("_"),
        };
        Some(Self {
            prefix: barred(prefix),
            kind: unmarked(&plain(&kind)).replace(['[', ']', '.'], "_"),
            members: members.iter().map(|m| barred(m)).collect(),
        })
    }

    /// What its harness is called on a sheet.
    pub fn name(&self) -> &str {
        match self.prefix.as_str() {
            "" => &self.kind,
            name => name,
        }
    }

    /// The name of the net that is a member, on a sheet.
    pub fn net(&self, member: &str) -> String {
        match self.prefix.as_str() {
            "" => member.to_owned(),
            prefix => format!("{prefix}.{member}"),
        }
    }
}

/// The names in `D[0..7]`, or the name itself.
fn signals(name: &str) -> Vec<String> {
    let range = || {
        let (start, range) = name.strip_suffix(']')?.split_once('[')?;
        let (first, last) = range.split_once("..")?;
        let (first, last) = (first.parse::<u16>().ok()?, last.parse::<u16>().ok()?);
        let all = first.min(last)..=first.max(last);
        (all.len() <= 1024).then(|| all.map(|i| format!("{start}{i}")).collect())
    };
    range().unwrap_or_else(|| vec![name.to_owned()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_are_written_as_altium_does() {
        assert_eq!(barred("~{RST}"), "R\\S\\T\\");
        assert_eq!(barred("PHY.~{CS}_A"), "PHY.C\\S\\_A");
        assert_eq!(barred("A{slash}B"), "A/B");
        assert_eq!(unmarked("V_{CC} ~{X}"), "VCC X");
        assert_eq!(barred("D[0..7]"), "D[0..7]");
        // What isn't closed, or wasn't opened, does no harm.
        assert_eq!(barred("~{A"), "A\\");
        assert_eq!(barred("A}"), "A}");
    }

    #[test]
    fn groups_have_all_their_nets() {
        let members = ["DQ[0..1]", "~{CK}", "CK"].map(str::to_owned).to_vec();
        let aliases = Aliases::from([("RAM".to_owned(), members)]);
        let group = Group::read("MEM{RAM}", &aliases).unwrap();
        assert_eq!((group.name(), group.kind.as_str()), ("MEM", "RAM"));
        let nets: Vec<_> = group.members.iter().map(|m| group.net(m)).collect();
        assert_eq!(nets, ["MEM.DQ0", "MEM.DQ1", "MEM.C\\K\\", "MEM.CK"]);
        let own = Group::read("{SDA ~{INT}}", &aliases).unwrap();
        assert_eq!(own.net(&own.members[1]), "I\\N\\T\\");
        assert_eq!(own.name(), "SDA_INT");
        for none in ["~{RST}", "D[0..7]", "A", "", "}", "{}"] {
            assert_eq!(Group::read(none, &aliases), None, "{none}");
        }
    }
}
