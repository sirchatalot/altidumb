//! `|KEY=value|KEY=value` text, as used by most Altium records.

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
        let value = self.raw(key.as_bytes())?;
        Some(
            WINDOWS_1252
                .decode_without_bom_handling(value)
                .0
                .into_owned(),
        )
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

    /// Removes `key` and reports whether it was there.
    pub fn remove(&mut self, key: &str) -> bool {
        self.remove_raw(&marked(key));
        self.remove_raw(key.as_bytes())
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
