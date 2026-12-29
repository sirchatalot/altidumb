//! The text of a STEP file (ISO 10303-21), as records that are taken apart when they are needed. Models can
//! have hundreds of thousands of them.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    Ref(u32),
    Number(f64),
    Text,
    /// Such as `T` for `.T.`.
    Word(&'a str),
    List(Vec<Value<'a>>),
    /// `$` or `*`.
    Missing,
}

impl<'a> Value<'a> {
    pub fn reference(&self) -> Option<u32> {
        match self {
            Self::Ref(id) => Some(*id),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            // Such as LENGTH_MEASURE(2.54).
            Self::List(list) if list.len() == 1 => list[0].number(),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Value<'a>] {
        match self {
            Self::List(list) => list,
            _ => &[],
        }
    }

    pub fn is_true(&self) -> bool {
        *self == Self::Word("T")
    }

    pub fn references(&self) -> impl Iterator<Item = u32> + '_ {
        self.list().iter().filter_map(Value::reference)
    }

    pub fn numbers(&self) -> Vec<f64> {
        self.list().iter().filter_map(Value::number).collect()
    }
}

/// What a record says. Most have one name. Others are put together from several, which each have their own
/// values.
#[derive(Debug)]
pub struct Record<'a> {
    pub parts: Vec<(&'a str, Vec<Value<'a>>)>,
}

impl<'a> Record<'a> {
    pub fn name(&self) -> &'a str {
        self.parts.first().map_or("", |p| p.0)
    }

    pub fn part(&self, name: &str) -> Option<&[Value<'a>]> {
        self.parts.iter().find(|p| p.0 == name).map(|p| &p.1[..])
    }

    /// The values of a record with one name.
    pub fn values(&self) -> &[Value<'a>] {
        self.parts.first().map_or(&[], |p| &p.1)
    }

    pub fn value(&self, index: usize) -> &Value<'a> {
        self.values().get(index).unwrap_or(&Value::Missing)
    }
}

pub struct Records<'a> {
    text: &'a [u8],
    places: HashMap<u32, (usize, usize)>,
    order: Vec<u32>,
}

/// Lists in lists, in lists. Nothing real has more, and damaged files must not use up the stack.
const DEEPEST: usize = 24;

impl<'a> Records<'a> {
    pub fn read(text: &'a [u8]) -> Self {
        let mut found = Self {
            text,
            places: HashMap::new(),
            order: Vec::new(),
        };
        let mut start = 0;
        let mut i = 0;
        while i < text.len() {
            match text[i] {
                // A quote in a text is written twice, which comes down to two texts.
                b'\'' => i = after(text, i + 1, b"'"),
                b'/' if text.get(i + 1) == Some(&b'*') => {
                    let end = after(text, i + 2, b"*/");
                    // Before a record, it isn't part of it.
                    if text[start..i].iter().all(u8::is_ascii_whitespace) {
                        start = end;
                    }
                    i = end;
                }
                b';' => {
                    found.add(start, i);
                    i += 1;
                    start = i;
                }
                _ => i += 1,
            }
        }
        found
    }

    fn add(&mut self, start: usize, end: usize) {
        let mut parser = Parser {
            text: &self.text[..end],
            at: start,
        };
        parser.space();
        if parser.take(b'#')
            && let Some(id) = parser.digits()
            && parser.next_is(b'=')
        {
            self.places.insert(id, (parser.at, end));
            self.order.push(id);
        }
    }

    /// The numbers of all records, in the order of the file.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.order.iter().copied()
    }

    /// A record as it is written, after its number.
    pub fn text_of(&self, id: u32) -> &'a [u8] {
        self.places.get(&id).map_or(&[], |&(a, b)| &self.text[a..b])
    }

    pub fn get(&self, id: u32) -> Option<Record<'a>> {
        let (start, end) = *self.places.get(&id)?;
        let mut parser = Parser {
            text: &self.text[..end],
            at: start,
        };
        parser.space();
        let mut parts = Vec::new();
        if parser.take(b'(') {
            while !parser.next_is(b')') {
                parts.push(parser.part()?);
            }
        } else {
            parts.push(parser.part()?);
        }
        Some(Record { parts })
    }

    /// The records whose text has one of these names, in the order of the file.
    pub fn with(&self, names: &[&str]) -> Vec<(u32, Record<'a>)> {
        let is_wanted = |id: &&u32| {
            let (start, end) = self.places[id];
            let text = &self.text[start..end];
            let first = text.iter().position(|b| !b.is_ascii_whitespace());
            let text = &text[first.unwrap_or(0)..];
            if text.first() == Some(&b'(') {
                let has = |n: &&str| text.windows(n.len()).any(|w| w == n.as_bytes());
                return names.iter().any(has);
            }
            names.iter().any(|n| {
                let rest = text.strip_prefix(n.as_bytes());
                rest.is_some_and(|r| matches!(r.first(), Some(b'(' | b' ' | b'\r' | b'\n' | b'\t')))
            })
        };
        let wanted = self.order.iter().filter(is_wanted);
        wanted
            .filter_map(|id| Some((*id, self.get(*id)?)))
            .collect()
    }
}

/// The place after the next `end`, or that of the end of the text.
fn after(text: &[u8], from: usize, end: &[u8]) -> usize {
    let rest = text.get(from..).unwrap_or_default();
    let found = rest.windows(end.len()).position(|w| w == end);
    found.map_or(text.len(), |at| from + at + end.len())
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn space(&mut self) {
        loop {
            while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
                self.at += 1;
            }
            if !self.text[self.at..].starts_with(b"/*") {
                return;
            }
            self.at = after(self.text, self.at + 2, b"*/");
        }
    }

    fn take(&mut self, wanted: u8) -> bool {
        let is = self.peek() == Some(wanted);
        self.at += usize::from(is);
        is
    }

    /// Takes a character, if it comes next after space.
    fn next_is(&mut self, wanted: u8) -> bool {
        self.space();
        self.take(wanted)
    }

    fn while_(&mut self, is: impl Fn(u8) -> bool) -> &'a str {
        let start = self.at;
        while self.peek().is_some_and(&is) {
            self.at += 1;
        }
        str::from_utf8(&self.text[start..self.at]).unwrap_or_default()
    }

    fn digits(&mut self) -> Option<u32> {
        self.while_(|b| b.is_ascii_digit()).parse().ok()
    }

    fn part(&mut self) -> Option<(&'a str, Vec<Value<'a>>)> {
        self.space();
        let name = self.while_(|b| b.is_ascii_alphanumeric() || b == b'_');
        if name.is_empty() || !self.next_is(b'(') {
            return None;
        }
        Some((name, self.list(0)?))
    }

    /// The rest of a list, after its opening bracket.
    fn list(&mut self, depth: usize) -> Option<Vec<Value<'a>>> {
        let mut values = Vec::new();
        if depth > DEEPEST {
            return None;
        }
        while !self.next_is(b')') {
            if !values.is_empty() && !self.next_is(b',') {
                return None;
            }
            values.push(self.value(depth)?);
        }
        Some(values)
    }

    fn value(&mut self, depth: usize) -> Option<Value<'a>> {
        self.space();
        Some(match self.peek()? {
            b'#' => {
                self.at += 1;
                Value::Ref(self.digits()?)
            }
            b'\'' | b'"' => {
                while let Some(quote @ (b'\'' | b'"')) = self.peek() {
                    self.at = after(self.text, self.at + 1, &[quote]);
                }
                Value::Text
            }
            b'.' if self
                .text
                .get(self.at + 1)
                .is_some_and(u8::is_ascii_alphabetic) =>
            {
                self.at += 1;
                let word = self.while_(|b| b != b'.');
                self.take(b'.').then_some(())?;
                Value::Word(word)
            }
            b'(' => {
                self.at += 1;
                Value::List(self.list(depth + 1)?)
            }
            b'$' | b'*' => {
                self.at += 1;
                Value::Missing
            }
            b if b.is_ascii_alphabetic() => {
                self.while_(|b| b.is_ascii_alphanumeric() || b == b'_');
                self.next_is(b'(').then_some(())?;
                Value::List(self.list(depth + 1)?)
            }
            _ => {
                let is_part = |b: u8| b.is_ascii_digit() || b"+-.eE".contains(&b);
                Value::Number(self.while_(is_part).parse().ok()?)
            }
        })
    }
}
