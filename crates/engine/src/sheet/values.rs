//! The parts of a sheet as rows, for the Parameter Manager and the Footprint Manager.

use altium_io::Params;
use serde::{Deserialize, Serialize};

use super::{Sheet, kind};
use crate::edit::{Fault, FieldValue};
use crate::library::Outcomes;
use crate::symbol::{Item, fields, kind as symbol_kind, parameter, unique_id};

/// A part with what the managers show of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartRow {
    pub record: u32,
    pub designator: String,
    pub library_ref: String,
    pub description: String,
    pub comment: String,
    /// The current one, if it has any.
    pub footprint: Option<String>,
    /// Names and values, in the order of the file, without the comment.
    pub parameters: Vec<(String, String)>,
}

/// A new value for something of a part. `Comment` and `Footprint` are such names, too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartValue {
    pub record: u32,
    pub name: String,
    /// `None` takes the parameter away.
    pub value: Option<String>,
}

const COMMENT: &str = "Comment";
const FOOTPRINT: &str = "Footprint";

impl Sheet {
    /// The records that belong to a part itself, and not to its pins or models.
    fn own(&self, part: usize) -> impl Iterator<Item = (usize, i32, Params)> + '_ {
        let group = self.group(part).skip(1);
        group.filter_map(move |record| {
            let item = &self.items[record];
            (self.owner(record) == Some(part)).then_some(())?;
            Some((record, item.kind(), item.params()?))
        })
    }

    fn parameter_of(&self, part: usize, name: &str) -> Option<usize> {
        let mut own = self.own(part);
        let found = own.find(|(_, kind, p)| {
            let own = p.get("Name").unwrap_or_default();
            *kind == kind::PARAMETER && own.eq_ignore_ascii_case(name)
        });
        found.map(|(record, ..)| record)
    }

    fn footprint_record(&self, part: usize) -> Option<usize> {
        let models = self.group(part).filter(|&r| {
            let params = self.items[r]
                .params()
                .filter(|_| self.items[r].kind() == symbol_kind::MODEL);
            params.is_some_and(|p| {
                let is_footprint = p
                    .get("ModelType")
                    .is_some_and(|t| t.eq_ignore_ascii_case("PCBLIB"));
                is_footprint && fields::flag(&p, "IsCurrent")
            })
        });
        models.into_iter().next()
    }

    pub fn part_rows(&self) -> Vec<PartRow> {
        let parts = self.items.iter().enumerate();
        let parts = parts.filter(|(_, item)| item.kind() == kind::COMPONENT);
        let rows = parts.filter_map(|(record, item)| {
            let params = item.params()?;
            let get = |key: &str| params.get(key).unwrap_or_default();
            let mut row = PartRow {
                record: record as u32,
                designator: String::new(),
                library_ref: get("LibReference"),
                description: get("ComponentDescription"),
                comment: String::new(),
                footprint: self
                    .footprint_record(record)
                    .and_then(|r| self.items[r].params()?.get("ModelName")),
                parameters: Vec::new(),
            };
            for (_, kind, p) in self.own(record) {
                let text = p.get("Text").unwrap_or_default();
                match (kind, p.get("Name").unwrap_or_default()) {
                    (kind::DESIGNATOR, _) => row.designator = text,
                    (kind::PARAMETER, name) if name.eq_ignore_ascii_case(COMMENT) => {
                        row.comment = text
                    }
                    (kind::PARAMETER, name) if !name.is_empty() => {
                        row.parameters.push((name, text))
                    }
                    _ => {}
                }
            }
            Some(row)
        });
        rows.collect()
    }

    /// Gives parts other values. What isn't named stays as it is.
    pub fn set_part_values(&mut self, values: &[PartValue]) -> Outcomes<()> {
        // From the last part to the first, because adding a record moves those after it.
        let mut values: Vec<_> = values.iter().collect();
        values.sort_by_key(|v| std::cmp::Reverse(v.record));
        for PartValue {
            record,
            name,
            value,
        } in values
        {
            let part = *record as usize;
            if self.items.get(part).map(Item::kind) != Some(kind::COMPONENT) {
                return Err(Fault::Missing);
            }
            let name = name.trim();
            if name.is_empty() {
                return Err(Fault::NoName);
            }
            if name.eq_ignore_ascii_case(FOOTPRINT) {
                let value = value.as_deref().map(str::trim).filter(|v| !v.is_empty());
                self.set_footprint(part, value.ok_or(Fault::NoName)?)?;
                continue;
            }
            let there = self.parameter_of(part, name);
            match (there, value) {
                (Some(at), Some(value)) => {
                    self.set_field(at, "Text", &FieldValue::Text(value.clone()))?;
                }
                (None, Some(value)) => {
                    self.add_child(part, parameter(name, value));
                }
                (Some(_), None) if name.eq_ignore_ascii_case(COMMENT) => {
                    return Err(Fault::Required);
                }
                (Some(at), None) => self.remove(&[at])?,
                (None, None) => {}
            }
        }
        Ok(())
    }

    /// Gives a part another footprint, or its first one.
    fn set_footprint(&mut self, part: usize, name: &str) -> Outcomes<()> {
        if self.footprint_record(part).is_some() {
            let update = crate::PartUpdate {
                record: part as u32,
                footprint: Some(name.to_owned()),
                ..crate::PartUpdate::default()
            };
            return self.update_part(&update);
        }
        let mut lists = self.own(part);
        let list = lists.find(|(_, kind, _)| *kind == symbol_kind::MODEL_LIST);
        let list = list.map(|(record, ..)| record);
        drop(lists);
        let list = match list {
            Some(list) => list,
            None => self.add_child(part, Item::text(&Params::parse(b"|RECORD=44\0"))),
        };
        let mut model = Params::parse(b"|RECORD=45\0");
        model.set("IndexInSheet", "-1");
        for (key, value) in [
            ("ModelName", name),
            ("ModelType", "PCBLIB"),
            ("DatafileCount", "1"),
            ("ModelDatafileEntity0", name),
            ("ModelDatafileKind0", "PCBLib"),
            ("IsCurrent", "T"),
        ] {
            fields::set(&mut model, key, value);
        }
        fields::set(&mut model, "UniqueID", &unique_id());
        let model = self.add_child(list, Item::text(&model));
        for record in [symbol_kind::MODEL_MAP_LIST, symbol_kind::MODEL_PARAMETERS] {
            let text = format!("|RECORD={record}\0");
            self.add_child(model, Item::text(&Params::parse(text.as_bytes())));
        }
        Ok(())
    }
}
