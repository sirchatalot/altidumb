//! `|KEY=value|KEY=value` text, as used by most Altium records.

use altium::encoding::decode_utf8_or_1252;
use encoding_rs::WINDOWS_1252;

/// Marks a UTF-8 copy of a field whose plain copy is in the old Windows encoding.
const UTF8_MARK: &[u8] = b"%UTF8%";

/// The fields of a text record, in file order.
///
/// Field names are matched without regard to case, because Altium versions differ, and are
/// written back as they were found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Params {
    /// Alternating pieces of the text between `|` separators.
    pieces: Vec<Vec<u8>>,
    /// Whether the text ended with a NUL.
    terminated: bool,
}

/// A field of a list, such as `3NAME=Top Layer` of the fields that begin with `LAYER_V8_`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// Whether it is the UTF-8 copy of another.
    pub is_copy: bool,
    pub value: Vec<u8>,
}

impl Field {
    /// A field for a value, and its copy if it needs one, which comes first.
    pub fn new(name: &str, value: &str) -> Vec<Self> {
        let value = value.replace('|', "\u{a6}");
        let field = |is_copy, value| Self {
            name: name.to_owned(),
            is_copy,
            value,
        };
        let old = WINDOWS_1252.encode(&value).0.into_owned();
        let mut fields = vec![field(false, old)];
        if !value.is_ascii() {
            fields.insert(0, field(true, value.into_bytes()));
        }
        fields
    }

    pub fn text(&self) -> String {
        match self.is_copy {
            true => String::from_utf8_lossy(&self.value).into_owned(),
            false => decode_utf8_or_1252(&self.value),
        }
    }
}

impl Params {
    pub fn parse(bytes: &[u8]) -> Self {
        let (text, terminated) = match bytes.split_last() {
            Some((0, text)) => (text, true),
            _ => (bytes, false),
        };
        Self {
            pieces: text.split(|b| *b == b'|').map(<[u8]>::to_vec).collect(),
            terminated,
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.pieces.join(&b'|');
        if self.terminated {
            bytes.push(0);
        }
        bytes
    }

    fn position(&self, key: &[u8]) -> Option<usize> {
        self.pieces.iter().position(|piece| {
            piece.len() > key.len()
                && piece[key.len()] == b'='
                && piece[..key.len()].eq_ignore_ascii_case(key)
        })
    }

    fn raw(&self, key: &[u8]) -> Option<&[u8]> {
        self.position(key).map(|i| &self.pieces[i][key.len() + 1..])
    }

    /// The value of `key`, preferring its UTF-8 copy.
    pub fn get(&self, key: &str) -> Option<String> {
        if let Some(value) = self.raw(&marked(key)) {
            return Some(String::from_utf8_lossy(value).into_owned());
        }
        Some(decode_utf8_or_1252(self.raw(key.as_bytes())?))
    }

    /// Sets `key`, in place if it exists and at the end if not.
    ///
    /// `|` separates fields and has no escape, so it is replaced with a broken bar.
    pub fn set(&mut self, key: &str, value: &str) {
        let value = value.replace('|', "\u{a6}");
        let old = WINDOWS_1252.encode(&value).0.into_owned();
        self.set_raw(key.as_bytes(), &old);
        let marked = marked(key);
        if value.is_ascii() {
            self.remove_raw(&marked);
        } else {
            self.set_raw(&marked, value.as_bytes());
        }
    }

    /// Like [`Params::set`], for a field that a record has more than once. All of them get the value.
    pub fn set_every(&mut self, key: &str, value: &str) {
        self.set(key, value);
        for key in [marked(key), key.as_bytes().to_vec()] {
            let Some(first) = self.position(&key) else {
                continue;
            };
            let new = self.pieces[first][key.len()..].to_vec();
            for piece in &mut self.pieces[first + 1..] {
                let is_same = piece
                    .get(..key.len())
                    .is_some_and(|k| k.eq_ignore_ascii_case(&key));
                if is_same && piece.get(key.len()) == Some(&b'=') {
                    piece.truncate(key.len());
                    piece.extend_from_slice(&new);
                }
            }
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.position(key.as_bytes()).is_some()
    }

    /// Like [`Params::set`], but puts a new field before the field `next`.
    pub fn insert_before(&mut self, next: &str, key: &str, value: &str) {
        // The UTF-8 copy of a field comes before it.
        let place = self
            .position(&marked(next))
            .or_else(|| self.position(next.as_bytes()));
        let known = self.pieces.len();
        self.set(key, value);
        if let Some(place) = place {
            // `set` put any new pieces at the end, before a trailing separator.
            let added = self.pieces.len() - known;
            let end = self
                .position(key.as_bytes())
                .max(self.position(&marked(key)));
            if let Some(end) = end.filter(|&end| added > 0 && end >= place) {
                self.pieces[place..=end].rotate_right(added);
            }
        }
    }

    /// Removes `key` and reports whether it was there.
    pub fn remove(&mut self, key: &str) -> bool {
        self.remove_raw(&marked(key));
        self.remove_raw(key.as_bytes())
    }

    /// Takes out all fields whose names begin with `start` and a digit, each with what follows
    /// `start`. They come as they are in the file, with their UTF-8 copies. Also gives the place
    /// of the first, for [`Params::put_list`].
    pub fn take_list(&mut self, start: &str) -> Option<(usize, Vec<Field>)> {
        let split = |piece: &[u8]| {
            let (is_copy, text) = match piece.strip_prefix(UTF8_MARK) {
                Some(rest) => (true, rest),
                None => (false, piece),
            };
            let end = text.iter().position(|b| *b == b'=')?;
            let key = std::str::from_utf8(&text[..end]).ok()?;
            let own = key.get(..start.len())?;
            let rest = &key[start.len()..];
            let is_own =
                own.eq_ignore_ascii_case(start) && rest.starts_with(|c: char| c.is_ascii_digit());
            is_own.then(|| Field {
                name: rest.to_owned(),
                is_copy,
                value: text[end + 1..].to_vec(),
            })
        };
        let place = self.pieces.iter().position(|p| split(p).is_some())?;
        let mut fields = Vec::new();
        self.pieces.retain(|piece| match split(piece) {
            Some(field) => {
                fields.push(field);
                false
            }
            None => true,
        });
        Some((place, fields))
    }

    /// Puts fields in at a place, with `start` before their names.
    pub fn put_list(&mut self, place: usize, start: &str, fields: Vec<Field>) {
        let pieces = fields.into_iter().map(|field| {
            let mark = if field.is_copy { UTF8_MARK } else { b"" };
            [
                mark,
                start.as_bytes(),
                field.name.as_bytes(),
                b"=",
                &field.value,
            ]
            .concat()
        });
        let place = place.min(self.pieces.len());
        self.pieces.splice(place..place, pieces);
    }

    fn set_raw(&mut self, key: &[u8], value: &[u8]) {
        match self.position(key) {
            Some(i) => {
                self.pieces[i].truncate(key.len() + 1);
                self.pieces[i].extend_from_slice(value);
            }
            None => {
                let piece = [key, b"=", value].concat();
                // Some records end with `|`, which shows up as an empty last piece.
                let end = match self.pieces.last() {
                    Some(last) if last.is_empty() && self.pieces.len() > 1 => self.pieces.len() - 1,
                    _ => self.pieces.len(),
                };
                self.pieces.insert(end, piece);
            }
        }
    }

    fn remove_raw(&mut self, key: &[u8]) -> bool {
        let found = self.position(key);
        if let Some(i) = found {
            self.pieces.remove(i);
        }
        found.is_some()
    }

    /// Whether field names are written in capitals only, as older versions do.
    pub fn uses_capitals(&self) -> bool {
        let mut keys = self.keys();
        keys.all(|key| !key.contains(|c: char| c.is_ascii_lowercase()))
    }

    /// Field names in file order, as written, without UTF-8 copies.
    pub fn keys(&self) -> impl Iterator<Item = String> + '_ {
        self.pieces.iter().filter_map(|piece| {
            let end = piece.iter().position(|b| *b == b'=')?;
            let key = &piece[..end];
            (!key.starts_with(UTF8_MARK)).then(|| String::from_utf8_lossy(key).into_owned())
        })
    }
}

fn marked(key: &str) -> Vec<u8> {
    [UTF8_MARK, key.as_bytes()].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unedited_text_is_unchanged() {
        for text in [
            &b"|A=1|b=x=y||Flag|C=\0"[..],
            b"A=1|",
            b"",
            b"\0",
            b"|A=\xb5F\0",
        ] {
            assert_eq!(Params::parse(text).to_bytes(), text);
        }
    }

    #[test]
    fn set_keeps_order_and_spelling() {
        let mut p = Params::parse(b"|RECORD=1|Location.X=10|Color=3\0");
        p.set("LOCATION.X", "20");
        p.set("New", "n");
        assert_eq!(p.to_bytes(), b"|RECORD=1|Location.X=20|Color=3|New=n\0");
        assert_eq!(p.get("location.x").as_deref(), Some("20"));
    }

    #[test]
    fn a_field_that_is_there_twice_can_be_set_as_one() {
        let mut p = Params::parse(b"|A=1|AB=1|B=2|a=3|A\0");
        p.set_every("A", "10");
        assert_eq!(p.to_bytes(), b"|A=10|AB=1|B=2|a=10|A\0");
        p.set_every("C", "4");
        assert_eq!(p.to_bytes(), b"|A=10|AB=1|B=2|a=10|A|C=4\0");
    }

    #[test]
    fn set_adds_before_a_trailing_separator() {
        let mut p = Params::parse(b"|A=1|");
        p.set("B", "2");
        assert_eq!(p.to_bytes(), b"|A=1|B=2|");
    }

    #[test]
    fn text_outside_the_old_encoding_gets_a_utf8_copy() {
        let mut p = Params::parse(b"|Text=R\0");
        p.set("Text", "10 k\u{3a9}");
        assert_eq!(p.get("Text").as_deref(), Some("10 k\u{3a9}"));
        assert!(p.raw(b"%UTF8%Text").is_some());
        p.set("Text", "10k");
        assert_eq!(p.to_bytes(), b"|Text=10k\0");
    }

    #[test]
    fn a_value_cannot_add_fields() {
        let mut p = Params::parse(b"|Text=R\0");
        p.set("Text", "a|RECORD=9");
        assert_eq!(p.keys().collect::<Vec<_>>(), ["Text"]);
    }
}
