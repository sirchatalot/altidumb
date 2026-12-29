//! All pins of a symbol as a table, for the Component Pin Editor.

use serde::{Deserialize, Serialize};

use super::{ItemKind, NewItem, Symbol};
use crate::edit::{Fault, FieldValue};

const PITCH: f64 = 100.0;
const LENGTH: f64 = 200.0;

/// A pin, with what the table shows of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinEntry {
    /// The pin's record. New ones have none.
    pub record: Option<u32>,
    /// The part of the symbol that it is in. Those of part 0 are in every part.
    pub part: i32,
    pub designator: String,
    pub name: String,
    pub description: String,
    /// The number that Altium has for its electrical type.
    pub electrical: i32,
    pub hidden: bool,
    pub show_designator: bool,
    pub show_name: bool,
    /// In mils.
    pub length: f64,
}

impl PinEntry {
    /// What is different from before, as fields of the pin.
    fn changes(&self, before: Option<&Self>) -> Vec<(&'static str, FieldValue)> {
        let text = |t: &String| FieldValue::Text(t.clone());
        let fields = |pin: &Self| {
            [
                ("Designator", text(&pin.designator)),
                ("Name", text(&pin.name)),
                ("Description", text(&pin.description)),
                ("Electrical", FieldValue::Choice(pin.electrical)),
                ("IsHidden", FieldValue::Flag(pin.hidden)),
                ("ShowDesignator", FieldValue::Flag(pin.show_designator)),
                ("ShowName", FieldValue::Flag(pin.show_name)),
                ("PinLength", FieldValue::Length(pin.length)),
            ]
        };
        let old = before.map(fields);
        let is_new = |(i, (_, value)): &(usize, (&str, FieldValue))| {
            old.as_ref().is_none_or(|old| old[*i].1 != *value)
        };
        let all = fields(self).into_iter().enumerate();
        all.filter(is_new).map(|(_, field)| field).collect()
    }
}

impl Symbol {
    /// The pins, in the order of the file.
    pub fn pins(&self) -> Vec<PinEntry> {
        let text = |bytes: &[u8]| altium::encoding::decode_utf8_or_1252(bytes);
        let entries = self.items.iter().enumerate().filter_map(|(record, item)| {
            let pin = item.pin()?;
            let length = super::TextPin::of(&pin, &item.extras).length;
            Some(PinEntry {
                record: Some(record as u32),
                part: pin.part.into(),
                designator: text(&pin.designator),
                name: text(&pin.name),
                description: text(&pin.description),
                electrical: pin.electrical.into(),
                hidden: pin.is_hidden(),
                show_designator: pin.shows_designator(),
                show_name: pin.shows_name(),
                length: f64::from(length) / 10_000.0,
            })
        });
        entries.collect()
    }

    /// Makes the pins what the table says. Those that it doesn't have are removed, and new ones go
    /// below the others of their part. What the table doesn't show stays as it was.
    /// Returns the new pins that are in a part.
    pub fn set_pins(&mut self, table: &[PinEntry], shown: i32) -> Result<Vec<usize>, Fault> {
        let before = self.pins();
        let old = |entry: &PinEntry| before.iter().find(|b| b.record == entry.record);
        for entry in table.iter().filter(|e| e.record.is_some()) {
            let was = old(entry).ok_or(Fault::Missing)?;
            let item = &mut self.items[entry.record.unwrap_or_default() as usize];
            for (key, value) in entry.changes(Some(was)) {
                item.set_field(key, &value)?;
            }
            if entry.part != was.part {
                self.check_part(entry.part)?;
                self.items[entry.record.unwrap_or_default() as usize]
                    .change_pin(|pin, _| pin.part = entry.part as i16);
            }
        }
        let gone = before
            .iter()
            .filter(|b| !table.iter().any(|e| e.record == b.record));
        let gone: Vec<_> = gone.filter_map(|b| b.record.map(|r| r as usize)).collect();
        if !gone.is_empty() {
            self.remove(&gone)?;
        }
        let mut new = Vec::new();
        for entry in table.iter().filter(|e| e.record.is_none()) {
            self.check_part(entry.part)?;
            let fields = entry
                .changes(None)
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value));
            let item = NewItem {
                kind: ItemKind::Pin,
                points: vec![self.below(entry.part)],
                motions: vec![super::Motion::Turn {
                    quarters: 2,
                    around: self.below(entry.part),
                }],
                fields: fields.collect(),
            };
            let placed = self.draw(vec![item.build(entry.part)?])?;
            if entry.part == shown {
                new.extend(placed);
            }
        }
        Ok(new)
    }

    fn check_part(&self, part: i32) -> Result<(), Fault> {
        match (0..=self.parts()).contains(&part) {
            true => Ok(()),
            false => Err(Fault::Field(format!("Part {part}"))),
        }
    }

    /// A place for another pin: on the left, below everything that is on that side.
    fn below(&self, part: i32) -> [f64; 2] {
        let pins = self.items.iter().filter_map(|item| {
            let pin = item.pin().filter(|p| i32::from(p.part) == part)?;
            Some(super::TextPin::of(&pin, &item.extras))
        });
        let mils = |raw: i32| f64::from(raw) / 10_000.0;
        let left = pins.filter(|p| p.orientation == 2).map(|p| p.at);
        let lowest = left.min_by_key(|&(x, y)| (y, x));
        lowest.map_or([0.0, 0.0], |(x, y)| [mils(x), mils(y) - PITCH])
    }
}

impl Default for PinEntry {
    /// As new pins are.
    fn default() -> Self {
        Self {
            record: None,
            part: 1,
            designator: String::new(),
            name: String::new(),
            description: String::new(),
            electrical: 4,
            hidden: false,
            show_designator: true,
            show_name: true,
            length: LENGTH,
        }
    }
}
