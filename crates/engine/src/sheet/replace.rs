//! Edit, Replace Text: which texts of a sheet have something in them, and what they would become.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Sheet, kind};
use crate::edit::{Fault, FieldValue};
use crate::library::Outcomes;
use crate::symbol::fields;

/// Which texts to look at, in the words of Altium's dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Identifiers {
    #[default]
    All,
    /// Net labels, power ports, ports and sheet entries.
    Nets,
    Designators,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Replacement {
    pub find: String,
    pub replace: String,
    pub identifiers: Identifiers,
    pub case_sensitive: bool,
    /// Not as a part of a longer word.
    pub whole_words: bool,
}

/// A text that would change.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Replaced {
    pub record: u32,
    pub kind: &'static str,
    pub before: String,
    pub after: String,
}

impl Replacement {
    /// The text after the change, or `None` if there is nothing to change in it.
    pub fn apply(&self, text: &str) -> Option<String> {
        let wanted: Vec<char> = self.find.chars().collect();
        let own: Vec<char> = text.chars().collect();
        if wanted.is_empty() || wanted.len() > own.len() {
            return None;
        }
        let is_same = |a: char, b: char| {
            a == b || !self.case_sensitive && a.to_lowercase().eq(b.to_lowercase())
        };
        let is_letter = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let fits = |at: usize| {
            let end = at + wanted.len();
            let is_there = own
                .get(at..end)
                .is_some_and(|part| part.iter().zip(&wanted).all(|(a, b)| is_same(*a, *b)));
            let before = at.checked_sub(1).and_then(|i| own.get(i));
            is_there && !(self.whole_words && (is_letter(before) || is_letter(own.get(end))))
        };
        let mut out = String::new();
        let mut at = 0;
        while at < own.len() {
            if fits(at) {
                out.push_str(&self.replace);
                at += wanted.len();
            } else {
                out.push(own[at]);
                at += 1;
            }
        }
        (out != text).then_some(out)
    }

    /// Altium's name for a kind of record with a text, and the field that has it.
    fn field(&self, record: i32) -> Option<(&'static str, &'static str)> {
        let nets = [
            (kind::NET_LABEL, "Net Label", "Text"),
            (kind::POWER, "Power Port", "Text"),
            (kind::PORT, "Port", "Name"),
            (kind::SHEET_ENTRY, "Sheet Entry", "Name"),
        ];
        let designators = [(kind::DESIGNATOR, "Designator", "Text")];
        let others = [
            (4, "Text", "Text"),
            (28, "Text Frame", "Text"),
            (209, "Note", "Text"),
            (kind::PARAMETER, "Parameter", "Text"),
            (kind::SHEET_NAME, "Sheet Symbol Designator", "Text"),
            (kind::HARNESS_ENTRY, "Harness Entry", "Name"),
            (kind::HARNESS_TYPE, "Harness Type", "Text"),
        ];
        let [with_nets, with_designators, with_others] = match self.identifiers {
            Identifiers::All => [true; 3],
            Identifiers::Nets => [true, false, false],
            Identifiers::Designators => [false, true, false],
        };
        let all = (nets.iter().filter(|_| with_nets))
            .chain(designators.iter().filter(|_| with_designators))
            .chain(others.iter().filter(|_| with_others));
        let mut all = all.filter(|(kind, ..)| *kind == record);
        all.next().map(|(_, name, key)| (*name, *key))
    }
}

impl Sheet {
    /// What would change. Hidden texts aren't looked at, because nobody would see it.
    pub fn replaceable(&self, how: &Replacement) -> Vec<Replaced> {
        let records = self.items.iter().enumerate().filter_map(|(record, item)| {
            let (kind, key) = how.field(item.kind())?;
            let params = item.params().filter(|p| !fields::flag(p, "IsHidden"))?;
            let before = params.get(key)?;
            let after = how.apply(&before)?;
            Some(Replaced {
                record: self.on_page(record) as u32,
                kind,
                before,
                after,
            })
        });
        records.collect()
    }

    /// Changes those of the texts that were chosen, by their records.
    pub fn replace(&mut self, how: &Replacement, chosen: &BTreeSet<u32>) -> Outcomes<()> {
        let found = self.replaceable(how).into_iter();
        for text in found.filter(|t| chosen.contains(&t.record)) {
            let record = self.place_of(text.record);
            let key = how
                .field(self.items[record].kind())
                .ok_or(Fault::Missing)?
                .1;
            if text.after.is_empty() {
                return Err(Fault::Field(format!("{} without a text", text.kind)));
            }
            self.set_field(record, key, &FieldValue::Text(text.after))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Replacement;

    #[test]
    fn texts_are_replaced_as_asked() {
        let with = |find: &str, replace: &str, case_sensitive, whole_words| Replacement {
            find: find.into(),
            replace: replace.into(),
            case_sensitive,
            whole_words,
            ..Replacement::default()
        };
        let new = |how: &Replacement, text: &str| how.apply(text);
        let how = with("uart1", "UART2", false, false);
        assert_eq!(
            new(&how, "UART1_TX, uart1_rx").as_deref(),
            Some("UART2_TX, UART2_rx")
        );
        assert_eq!(new(&with("uart1", "X", true, false), "UART1_TX"), None);
        assert_eq!(
            new(&with("TX", "RX", true, true), "TX").as_deref(),
            Some("RX")
        );
        assert_eq!(new(&with("TX", "RX", true, true), "UART_TX"), None);
        assert_eq!(new(&with("a", "a", false, false), "a"), None);
        assert_eq!(new(&with("", "x", false, false), "a"), None);
        // What was put in isn't looked at again.
        assert_eq!(
            new(&with("a", "aa", true, false), "aba").as_deref(),
            Some("aabaa")
        );
    }
}
