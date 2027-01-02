//! KiCad's files are words and texts in nested brackets. This reads them, whatever they are about.

use std::borrow::Cow;

/// Real files have about ten levels. Damaged ones must not use up the stack.
const DEEPEST: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Node<'a> {
    Word(Cow<'a, str>),
    /// Its first word says what it is.
    List(Vec<Node<'a>>),
}

impl<'a> Node<'a> {
    /// Reads the one list that a file consists of.
    pub fn read(text: &'a str) -> Option<Self> {
        let mut open: Vec<Vec<Self>> = Vec::new();
        let mut rest = text.trim_start_matches('\u{FEFF}');
        loop {
            rest = rest.trim_start();
            let first = rest.chars().next()?;
            let word = match first {
                '(' => {
                    if open.len() == DEEPEST {
                        return None;
                    }
                    open.push(Vec::new());
                    rest = &rest[1..];
                    continue;
                }
                ')' => {
                    let list = Self::List(open.pop()?);
                    rest = &rest[1..];
                    match open.last_mut() {
                        Some(outer) => outer.push(list),
                        None => return Some(list),
                    }
                    continue;
                }
                '"' => {
                    let (word, after) = quoted(&rest[1..])?;
                    rest = after;
                    word
                }
                _ => {
                    let end = rest.find(|c: char| c.is_whitespace() || "()\"".contains(c));
                    let (word, after) = rest.split_at(end?);
                    rest = after;
                    Cow::Borrowed(word)
                }
            };
            open.last_mut()?.push(Self::Word(word));
        }
    }

    pub fn items(&self) -> &[Self] {
        match self {
            Self::List(items) => items,
            Self::Word(_) => &[],
        }
    }

    pub fn word(&self) -> Option<&str> {
        match self {
            Self::Word(word) => Some(word),
            Self::List(_) => None,
        }
    }

    pub fn name(&self) -> &str {
        self.items().first().and_then(Self::word).unwrap_or("")
    }

    /// The lists in this one that have a name.
    pub fn all<'s>(&'s self, name: &'s str) -> impl Iterator<Item = &'s Self> {
        self.items().iter().filter(move |n| n.name() == name)
    }

    pub fn get(&self, name: &str) -> Option<&Self> {
        self.items().iter().find(|n| n.name() == name)
    }

    /// The word at a place. The name is at 0.
    pub fn text(&self, at: usize) -> &str {
        self.items().get(at).and_then(Self::word).unwrap_or("")
    }

    pub fn number(&self, at: usize) -> Option<f64> {
        let number: f64 = self.text(at).parse().ok()?;
        // Nothing real is a kilometer away.
        (number.abs() < 1e6).then_some(number)
    }

    /// The number in a list such as `(width 0.2)`.
    pub fn value(&self, name: &str) -> Option<f64> {
        self.get(name)?.number(1)
    }

    /// The words in a list such as `(layers "F.Cu" "F.Mask")`.
    pub fn words(&self, name: &str) -> Vec<&str> {
        let list = self.get(name).map_or(&[][..], Self::items);
        list.iter().skip(1).filter_map(Self::word).collect()
    }

    /// Whether something is on. Files say so with a word, or with a list that can also say `no`.
    pub fn has(&self, name: &str) -> bool {
        self.items().iter().skip(1).any(|n| match n {
            Self::Word(word) => word == name,
            Self::List(_) => n.name() == name && !matches!(n.text(1), "no" | "none" | "false"),
        })
    }
}

/// A text up to its closing quote, and what follows that.
fn quoted(text: &str) -> Option<(Cow<'_, str>, &str)> {
    let end = text.find(['"', '\\'])?;
    if text.as_bytes()[end] == b'"' {
        return Some((Cow::Borrowed(&text[..end]), &text[end + 1..]));
    }
    let mut own = text[..end].to_owned();
    let mut letters = text[end..].char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => return Some((Cow::Owned(own), &text[end + at + 1..])),
            '\\' => own.push(match letters.next()?.1 {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            }),
            other => own.push(other),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_words_and_texts_are_read() {
        let text = "(a (b 1.5 -2) (c \"x \\\"y\\\" (z)\\n\") locked (hide no)\n(d yes))\n";
        let node = Node::read(text).unwrap();
        assert_eq!(node.name(), "a");
        assert_eq!(node.get("b").unwrap().number(2), Some(-2.0));
        assert_eq!(node.get("c").unwrap().text(1), "x \"y\" (z)\n");
        let on = ["locked", "hide", "d", "e"].map(|name| node.has(name));
        assert_eq!(on, [true, false, true, false]);
    }

    #[test]
    fn damaged_files_are_refused() {
        for text in ["", "(a", "a b", "(a \"b)", ")", "(a \"b\\"] {
            assert_eq!(Node::read(text), None, "{text}");
        }
        let deep = "(a".repeat(100_000) + &")".repeat(100_000);
        assert_eq!(Node::read(&deep), None);
    }
}
