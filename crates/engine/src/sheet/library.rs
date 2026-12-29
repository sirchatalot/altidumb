//! Turns a part on a sheet back into a library symbol: the opposite of `part.rs`.

use std::collections::BTreeSet;

use altium_io::Params;

use super::{Sheet, kind};
use crate::Kind;
use crate::edit::{Clipboard, Fault};
use crate::library::{Carried, Outcomes, Streams};
use crate::symbol::pin::{self, Pin};
use crate::symbol::{Item, Motion, Symbol, fields, unique_id};
use crate::symbol_library::blank_symbol;

const PIN: i32 = 2;

/// The binary record of a pin.
fn pin_of(record: &Params) -> Item {
    let bytes =
        |key: &str| altium::encoding::encode_local(&record.get(key).unwrap_or_default()).to_vec();
    let small = |key: &str| fields::int(record, key) as u8;
    let mut rests = [0; 3];
    let mut whole = |place: usize, key: &str| {
        let (units, rest) = pin::split(fields::length(record, key));
        rests[place] = rest;
        units.clamp(i16::MIN.into(), i16::MAX.into()) as i16
    };
    let mut made = Pin::new(fields::int(record, "OwnerPartId") as i16);
    made.display_mode = small("OwnerPartDisplayMode");
    made.symbols = [
        "Symbol_InnerEdge",
        "Symbol_OuterEdge",
        "Symbol_Inner",
        "Symbol_Outer",
    ]
    .map(small);
    made.description = bytes("Description");
    made.formal_type = small("FormalType");
    made.electrical = small("Electrical");
    made.flags = small("PinConglomerate");
    made.x = whole(0, "Location.X");
    made.y = whole(1, "Location.Y");
    made.length = whole(2, "PinLength");
    made.color = fields::int(record, "Color");
    made.name = bytes("Name");
    made.designator = bytes("Designator");
    made.rest = ["SwapIdPin", "SwapIdPart", "DefaultValue"].map(bytes);
    Item::pin_record(&made, rests)
}

/// `R12` as it is in a library: `R?`.
fn without_number(designator: &str) -> String {
    let letters = designator.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?');
    format!("{letters}?")
}

impl Sheet {
    /// Makes a symbol from the first part with each name.
    pub fn symbols(&self) -> Outcomes<Vec<Clipboard>> {
        let fonts = self.items[0].params();
        let mut names = BTreeSet::new();
        let mut found = Vec::new();
        for (record, item) in self.items[..self.own].iter().enumerate() {
            let params = item.params().filter(|_| item.kind() == kind::COMPONENT);
            let name = params.and_then(|p| p.get("LibReference"));
            let Some(name) = name.filter(|n| !n.trim().is_empty()) else {
                continue;
            };
            if !names.insert(name.trim().to_uppercase()) {
                continue;
            }
            found.push(Clipboard {
                component: Some((Kind::SymbolLibrary, name, self.symbol_of(record)?)),
                carried: Carried {
                    fonts: fonts.clone(),
                    ..Carried::default()
                },
                ..Clipboard::default()
            });
        }
        Ok(found)
    }

    /// The streams of a symbol, upright and with its origin at the origin.
    fn symbol_of(&self, part: usize) -> Outcomes<Streams> {
        // A sheet with nothing else, so that turning it doesn't cost more than it has to.
        let mut items = vec![self.items[0].clone()];
        items.extend(self.items[self.group(part)].iter().cloned());
        for item in &mut items[2..] {
            if let Some(owner) = super::owner_of(item) {
                super::set_owner(item, owner - part + 1);
            }
        }
        let mut alone = Self {
            own: items.len(),
            header: self.header.clone(),
            harnesses: Vec::new(),
            harness_header: self.harness_header.clone(),
            items,
        };
        let around = [0.0; 2];
        let own = |sheet: &Self| sheet.items[1].params().ok_or(Fault::Unreadable);
        let mils = |p: &Params, key: &str| f64::from(fields::length(p, key)) / 10_000.0;
        let at = own(&alone)?;
        let by = [-mils(&at, "Location.X"), -mils(&at, "Location.Y")];
        alone.transform(&[1], &[Motion::Move { by }], false);
        if fields::flag(&own(&alone)?, "IsMirrored") {
            alone.transform(&[1], &[Motion::FlipX { around }], false);
        }
        let turned = fields::int(&own(&alone)?, "Orientation").rem_euclid(4);
        if turned > 0 {
            let quarters = 4 - turned as u8;
            alone.transform(&[1], &[Motion::Turn { quarters, around }], false);
        }

        let component = own(&alone)?;
        let name = component.get("LibReference").unwrap_or_default();
        let streams = blank_symbol(&name);
        let before = Symbol::load(&streams)?;
        let items = alone.symbol_items(component)?;
        let symbol = before.clone().with_items(items);
        let mut streams = streams;
        for (stream, data) in symbol.changes(&before) {
            match data {
                Some(data) => streams.insert(stream, data),
                None => streams.remove(&stream),
            };
        }
        Ok(streams)
    }

    /// The records of the only part, as a library has them.
    fn symbol_items(&self, mut component: Params) -> Outcomes<Vec<Item>> {
        for key in [
            "Location.X",
            "Location.X_Frac",
            "Location.Y",
            "Location.Y_Frac",
            "Orientation",
            "IsMirrored",
            "SelectionMemory",
        ] {
            component.remove(key);
        }
        for (key, value) in [
            ("IndexInSheet", "-1"),
            ("CurrentPartId", "1"),
            ("SourceLibraryName", "*"),
            ("UniqueID", &unique_id()),
        ] {
            fields::set(&mut component, key, value);
        }
        let mut items = vec![Item::text(&component)];
        // Where each record went. What belongs to a pin is only on sheets.
        let mut places = vec![None, Some(0)];
        for (record, item) in self.items.iter().enumerate().skip(2) {
            let owner = self.owner(record).unwrap_or(1);
            let above = places.get(owner).copied().flatten();
            let Some(above) = above.filter(|_| self.items[owner].kind() != PIN) else {
                places.push(None);
                continue;
            };
            let mut params = item.params().ok_or(Fault::Unreadable)?;
            let place = items.len();
            places.push(Some(place));
            if item.kind() == PIN {
                items.push(pin_of(&params));
                continue;
            }
            params.remove("IsNotAccesible");
            match above {
                0 => drop(params.remove("OwnerIndex")),
                above => fields::set(&mut params, "OwnerIndex", &above.to_string()),
            }
            if fields::int(&params, "IndexInSheet") >= 0 {
                fields::set_int(&mut params, "IndexInSheet", place as i32 - 1);
            }
            if item.kind() == kind::DESIGNATOR {
                let text = params.get("Text").unwrap_or_default();
                fields::set(&mut params, "Text", &without_number(&text));
            }
            items.push(Item::text(&params));
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::without_number;

    #[test]
    fn designators_lose_their_numbers() {
        assert_eq!(
            ["R12", "U?", "TP", "J3A"].map(without_number),
            ["R?", "U?", "TP?", "J3A?"]
        );
    }
}
