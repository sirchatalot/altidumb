//! Turns a library symbol into a part on a sheet.
//!
//! Libraries keep pins as binary records with streams beside them. Sheets have only text records.
//! What goes where follows parts in the samples whose library is there too.

use std::collections::BTreeMap;

use altium_io::Params;

use super::{Group, Sheet, kind};
use crate::edit::Fault;
use crate::library::{Outcomes, Streams};
use crate::symbol::pin::{self, Pin};
use crate::symbol::{Item, Symbol, fields, kind as symbol_kind, unique_id};

/// A symbol to place, with what its library says about it.
#[derive(Debug, Clone)]
pub(crate) struct LibraryPart {
    pub streams: Streams,
    /// The library's settings, which have its fonts.
    pub settings: Params,
    /// The library's file name.
    pub library: String,
}

/// What makes fonts different, apart from their number.
const FONT: [&str; 7] = [
    "Size",
    "Italic",
    "Bold",
    "Underline",
    "Strikeout",
    "Rotation",
    "FontName",
];

fn font(settings: &Params, id: i32) -> [Option<String>; 7] {
    FONT.map(|key| settings.get(&format!("{key}{id}")))
}

/// The number that a font of another file has in a sheet or a library, which is added if it isn't there yet.
pub(crate) fn font_in(sheet: &mut Params, library: &Params, id: i32) -> i32 {
    let wanted = font(library, id);
    if wanted.iter().all(Option::is_none) {
        return 1;
    }
    let count = fields::count(sheet, "FontIdCount");
    if let Some(same) = (1..=count).find(|&i| font(sheet, i) == wanted) {
        return same;
    }
    let new = count + 1;
    fields::set(sheet, "FontIdCount", &new.to_string());
    let capitals = sheet.uses_capitals();
    // Fonts come right after their count, in order.
    let next = (sheet.keys())
        .skip_while(|k| !k.eq_ignore_ascii_case(&format!("FontName{count}")))
        .nth(1);
    for (key, value) in FONT.iter().zip(wanted) {
        let Some(value) = value else { continue };
        let mut key = format!("{key}{new}");
        if capitals {
            key.make_ascii_uppercase();
        }
        match &next {
            Some(next) => sheet.insert_before(next, &key, &value),
            None => sheet.set(&key, &value),
        }
    }
    new
}

fn text(bytes: &[u8]) -> String {
    altium::encoding::decode_utf8_or_1252(bytes)
}

/// The text record of a pin.
pub(crate) fn pin_record(item: &Item, looks: &Params) -> Option<Params> {
    let pin: Pin = item.pin()?;
    let [x, y, length] = pin::fractions(&item.extras);
    let whole = |units: i16, rest: i32| i32::from(units) * pin::UNIT + rest;
    let mut p = Params::parse(b"|RECORD=2|OwnerIndex=0\0");
    let part = pin.part.to_string();
    p.set("OwnerPartId", &part);
    let number = |p: &mut Params, key: &str, value: i32| {
        if value != 0 {
            p.set(key, &value.to_string());
        }
    };
    number(&mut p, "OwnerPartDisplayMode", pin.display_mode.into());
    let edges = [
        "Symbol_InnerEdge",
        "Symbol_OuterEdge",
        "Symbol_Inner",
        "Symbol_Outer",
    ];
    for (key, value) in edges.into_iter().zip(pin.symbols) {
        number(&mut p, key, value.into());
    }
    if !pin.description.is_empty() {
        p.set("Description", &text(&pin.description));
    }
    number(&mut p, "FormalType", pin.formal_type.into());
    number(&mut p, "Electrical", pin.electrical.into());
    number(&mut p, "PinConglomerate", pin.flags.into());
    fields::set_length(&mut p, "PinLength", whole(pin.length, length));
    fields::set_length(&mut p, "Location.X", whole(pin.x, x));
    fields::set_length(&mut p, "Location.Y", whole(pin.y, y));
    number(&mut p, "Color", pin.color);
    for (key, value) in [("Name", &pin.name), ("Designator", &pin.designator)] {
        if !value.is_empty() {
            // Altium leaves out spaces at the end here.
            p.set(key, text(value).trim_end());
        }
    }
    let [swap, swap_part, default] = &pin.rest;
    let others = [
        ("SwapIdPin", swap),
        ("SwapIdPart", swap_part),
        ("DefaultValue", default),
    ];
    for (key, value) in others.into_iter().filter(|(_, v)| !v.is_empty()) {
        p.set(key, &text(value));
    }
    // Fonts, colors and places of the pin's texts, where they aren't the usual ones.
    for key in looks.keys() {
        let special = ["CONGLOMERATE", "_CUSTOM"].iter().any(|k| key.contains(k));
        if special && key != "PINCONGLOMERATE" {
            p.set(&key, &looks.get(&key).unwrap_or_default());
        }
    }
    Some(p)
}

/// What the `altium` crate makes of the streams beside the pins, by pin.
fn pin_looks(streams: &Streams) -> Outcomes<Vec<Params>> {
    let component = altium::sch::Component::from_streams(streams.clone());
    let component = component.ok().flatten().ok_or(Fault::Unreadable)?;
    let looks = component.pins.iter().map(|pin| {
        let mut params = altium::parameter::ParameterMap::new();
        altium::sch::codec::pin_to_params(pin, &mut params);
        let mut out = Params::parse(b"\0");
        for (key, value, _) in params.iter().filter(|(_, v, _)| *v != "0") {
            out.set(key, value);
        }
        out
    });
    Ok(looks.collect())
}

/// Makes the records of a part, placed at the sheet's origin.
pub(crate) fn from_library(sheet: &mut Sheet, from: &LibraryPart, part: i32) -> Outcomes<Group> {
    let symbol = Symbol::load(&from.streams)?;
    let mut looks = pin_looks(&from.streams)?.into_iter();
    let mut group = Group::new();
    // Where each of the symbol's records went, for finding owners.
    let mut places = BTreeMap::new();
    let mut fonts: BTreeMap<i32, i32> = BTreeMap::new();
    let mut settings = sheet.items[0].params().ok_or(Fault::Unreadable)?;
    let mut mapped = |id: i32| {
        *fonts
            .entry(id)
            .or_insert_with(|| font_in(&mut settings, &from.settings, id))
    };
    for (position, item) in symbol.items.iter().enumerate() {
        places.insert(position, group.len());
        if item.is_pin() {
            let looks = looks.next().unwrap_or_else(|| Params::parse(b"\0"));
            let mut record = pin_record(item, &looks).ok_or(Fault::Unreadable)?;
            for key in ["Name_CustomFontId", "Designator_CustomFontId"] {
                let id = fields::int(&record, key);
                if id > 0 {
                    record.set(key, &mapped(id).to_string());
                }
            }
            let owner = group.len();
            group.push(Item::text(&record));
            group.push(pin_id(&record, owner));
            continue;
        }
        let mut params = item.params().ok_or(Fault::Unreadable)?;
        let id = fields::int(&params, "FontID");
        if id > 0 {
            fields::set(&mut params, "FontID", &mapped(id).to_string());
        }
        match item.kind() {
            kind::COMPONENT => part_record(&mut params, &from.library, part),
            record => {
                // Models say who owns them. Everything else belongs to the part.
                let owner = params.get("OwnerIndex").and_then(|o| o.trim().parse().ok());
                let owner = owner
                    .and_then(|o: usize| places.get(&o).copied())
                    .unwrap_or(0);
                fields::set(&mut params, "OwnerIndex", &owner.to_string());
                let texts = [kind::DESIGNATOR, kind::PARAMETER];
                if record < 34 && !texts.contains(&record) {
                    fields::set(&mut params, "IsNotAccesible", "T");
                }
                if record == symbol_kind::MODEL {
                    model_record(&mut params);
                }
            }
        }
        group.push(Item::text(&params));
    }
    sheet.items[0].change(|p| *p = settings);
    Ok(group)
}

/// Applies pending property overrides edited before placing a part (via Tab).
pub(crate) fn apply_part_fields(
    group: &mut Group,
    fields: &[(String, crate::edit::FieldValue)],
) -> Outcomes<()> {
    for (key, value) in fields {
        match key.as_str() {
            "Designator" => {
                if let Some(item) = group.iter_mut().find(|i| i.kind() == kind::DESIGNATOR) {
                    super::set_field(item, "Text", value)?;
                }
            }
            "Comment" => {
                if let Some(item) = group.iter_mut().find(|i| {
                    i.kind() == kind::PARAMETER
                        && i.params()
                            .and_then(|p| p.get("Name"))
                            .is_some_and(|n| n.eq_ignore_ascii_case("Comment"))
                }) {
                    super::set_field(item, "Text", value)?;
                }
            }
            "ComponentDescription" | "CurrentPartId" => {
                if let Some(root) = group.first_mut() {
                    super::set_field(root, key, value)?;
                }
            }
            other => {
                if let Some(name) = other.strip_prefix("Param:")
                    && let Some(item) = group.iter_mut().find(|i| {
                        i.kind() == kind::PARAMETER
                            && i.params()
                                .and_then(|p| p.get("Name"))
                                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                    })
                {
                    super::set_field(item, "Text", value)?;
                }
            }
        }
    }
    Ok(())
}

/// Every pin on a sheet owns a hidden parameter that identifies it.
pub(crate) fn pin_id(pin: &Params, owner: usize) -> Item {
    let mut p = Params::parse(b"|RECORD=41\0");
    p.set("OwnerIndex", &owner.to_string());
    p.set("OwnerPartId", "-1");
    for key in ["Location.X", "Location.Y"] {
        fields::set_length(&mut p, key, fields::length(pin, key));
    }
    for (key, value) in [("Color", "8388608"), ("FontID", "1"), ("IsHidden", "T")] {
        p.set(key, value);
    }
    p.set("Text", &unique_id());
    p.set("Name", "PinUniqueId");
    p.set("UniqueID", &unique_id());
    Item::text(&p)
}

fn part_record(params: &mut Params, library: &str, part: i32) {
    let name = params.get("LibReference").unwrap_or_default();
    fields::set(params, "IndexInSheet", "0");
    fields::set(params, "CurrentPartId", &part.to_string());
    fields::set(params, "SourceLibraryName", library);
    params.remove("SheetPartFileName");
    if !params.has("DesignItemId") {
        fields::set(params, "DesignItemId", &name);
    }
}

impl Sheet {
    /// Puts pins of a part where others of it are.
    fn move_pins(&mut self, own: &[usize], pins: &[(u32, u32)]) -> Outcomes<()> {
        const PIN: i32 = 2;
        const WHERE: [&str; 6] = [
            "Location.X",
            "Location.X_Frac",
            "Location.Y",
            "Location.Y_Frac",
            "PinLength",
            "PinLength_Frac",
        ];
        let params = |record: u32| {
            let record = record as usize;
            let is_own = own.contains(&record) && self.items[record].kind() == PIN;
            let params = self.items.get(record).filter(|_| is_own);
            params.and_then(Item::params).ok_or(Fault::Missing)
        };
        // All of them before any is changed.
        let there: Vec<_> = pins
            .iter()
            .map(|(_, from)| params(*from))
            .collect::<Outcomes<_>>()?;
        for (pin, _) in pins {
            params(*pin)?;
        }
        for ((pin, _), there) in pins.iter().zip(there) {
            self.items[*pin as usize].change(|p| {
                for key in WHERE {
                    match there.get(key) {
                        Some(value) => fields::set(p, key, &value),
                        None => drop(p.remove(key)),
                    }
                }
                let flags = fields::int(p, "PinConglomerate") & !3;
                let way = fields::int(&there, "PinConglomerate") & 3;
                fields::set_int(p, "PinConglomerate", flags | way);
            });
        }
        Ok(())
    }

    /// Gives a part what a board says about it, or a net label.
    pub fn update_part(&mut self, update: &crate::PartUpdate) -> Outcomes<()> {
        const MODEL: i32 = 45;
        let part = update.record as usize;
        if let Some(text) = &update.label {
            const LABEL: i32 = 25;
            let label = self.items.get_mut(part).filter(|i| i.kind() == LABEL);
            label
                .ok_or(Fault::Missing)?
                .change(|p| fields::set(p, "Text", text));
            return Ok(());
        }
        if self.items.get(part).map(Item::kind) != Some(kind::COMPONENT) {
            return Err(Fault::Missing);
        }
        let own: Vec<usize> = self.group(part).collect();
        let field = |sheet: &Self, record: usize, key: &str| {
            sheet.items[record].params().and_then(|p| p.get(key))
        };
        if let Some(shown) = update.part {
            self.items[part].change(|p| fields::set(p, "CurrentPartId", &shown.to_string()));
        }
        self.move_pins(&own, &update.pins)?;
        if let Some(text) = &update.designator {
            let of_kind = |r: &&usize| self.items[**r].kind() == kind::DESIGNATOR;
            let record = *own.iter().find(of_kind).ok_or(Fault::Missing)?;
            self.items[record].change(|p| fields::set(p, "Text", text));
        }
        if let Some(text) = &update.comment {
            let named = |sheet: &Self, name: &str| {
                own.iter().copied().find(|&r| {
                    let is_parameter = sheet.items[r].kind() == kind::PARAMETER;
                    let own = field(sheet, r, "Name");
                    is_parameter && own.is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
            };
            let mut record = named(self, "Comment").ok_or(Fault::Missing)?;
            // A comment such as `=Value` shows another parameter, which is the one to change.
            let shown = field(self, record, "Text").unwrap_or_default();
            if let Some(name) = shown.strip_prefix('=') {
                record = named(self, name.trim()).unwrap_or(record);
            }
            self.items[record].change(|p| fields::set(p, "Text", text));
        }
        if let Some(name) = &update.footprint {
            let is_current = |r: &&usize| {
                let is = |key: &str, value: &str| {
                    let own = field(self, **r, key);
                    own.is_some_and(|v| v.eq_ignore_ascii_case(value))
                };
                self.items[**r].kind() == MODEL && is("ModelType", "PCBLIB") && is("IsCurrent", "T")
            };
            let record = *own
                .iter()
                .find(is_current)
                .ok_or_else(|| Fault::NoFootprint(name.clone()))?;
            self.items[record].change(|p| {
                let old = p.get("ModelName");
                // The file it is in has the footprint's name as well.
                let entities = (0..).map(|n| format!("ModelDatafileEntity{n}"));
                let entities: Vec<_> = entities.take_while(|k| p.has(k)).collect();
                for key in entities {
                    if p.get(&key) == old {
                        fields::set(p, &key, name);
                    }
                }
                fields::set(p, "ModelName", name);
            });
        }
        Ok(())
    }
}

/// Sheets name the file that a footprint is in, which libraries can leave out.
fn model_record(params: &mut Params) {
    let footprint = params.get("ModelType");
    if params.has("DatafileCount") || !footprint.is_some_and(|t| t.eq_ignore_ascii_case("PCBLIB")) {
        return;
    }
    let name = params.get("ModelName").unwrap_or_default();
    let id = params.get("UniqueID");
    let current = params.get("IsCurrent");
    for key in ["UniqueID", "IsCurrent"] {
        params.remove(key);
    }
    fields::set(params, "DatafileCount", "1");
    fields::set(params, "ModelDatafileEntity0", &name);
    fields::set(params, "ModelDatafileKind0", "PCBLib");
    for (key, value) in [("IsCurrent", current), ("UniqueID", id)] {
        if let Some(value) = value {
            fields::set(params, key, &value);
        }
    }
}
