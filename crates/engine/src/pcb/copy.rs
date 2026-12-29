//! Copying objects and whole components, pasting them, and placing components by hand.

use std::collections::{BTreeMap, BTreeSet};

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::source::{Model, models};
use super::{Board, COMPONENT, COMPONENTS, EXTENDED, Id, LibraryFootprint, Thing, Wanted, place};
use crate::edit::{Fault, FieldValue};
use crate::layers;
use crate::library::Outcomes;
use crate::symbol::{Motion, unique_id};

/// How to paste onto a board, as in Altium's Paste Special.
///
/// Its documentation doesn't say what is ticked at first. Nets are kept, because what is cut and
/// pasted again should be as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteOptions {
    /// The layer for everything that is on one layer and in no component.
    pub layer: Option<i32>,
    pub keep_nets: bool,
    pub same_designators: bool,
    /// Whether components join the classes of those they were copied from.
    pub join_classes: bool,
}

impl Default for PasteOptions {
    fn default() -> Self {
        Self {
            layer: None,
            keep_nets: true,
            same_designators: false,
            join_classes: false,
        }
    }
}

/// An object, the name of its net, and what else the board says about it, such as other openings in
/// the solder mask.
#[derive(Debug, Clone)]
pub(crate) struct CopiedThing {
    pub(super) thing: Thing,
    net: Option<String>,
    pub(super) extended: Vec<Params>,
}

#[derive(Debug, Clone)]
pub(crate) struct CopiedComponent {
    fields: Params,
    designator: String,
    parts: Vec<CopiedThing>,
    extended: Vec<Params>,
    models: BTreeMap<String, Model>,
}

/// The next name that isn't taken: `R12` after `R9`, if there are `R10` and `R11`.
fn next_name(name: &str, taken: &BTreeSet<String>) -> String {
    let start = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number: u64 = name[start.len()..].parse().unwrap_or(0);
    (number + 1..)
        .map(|n| format!("{start}{n}"))
        .find(|n| !taken.contains(&n.to_uppercase()))
        .unwrap_or_default()
}

impl Board<'_> {
    /// What the board says about an object in its list of other settings.
    fn extended(&mut self, id: Id) -> Outcomes<Vec<Params>> {
        if !self.has(EXTENDED) {
            return Ok(Vec::new());
        }
        let is_about = |fields: &Params| {
            let kind = fields.get("PRIMITIVEOBJECTID");
            let at = fields.get("PRIMITIVEINDEX");
            kind.and_then(|k| super::kind_named(&k)) == Some(id.0)
                && at.and_then(|a| a.trim().parse().ok()) == Some(id.1)
        };
        let all = self.list(EXTENDED)?.items.iter();
        Ok(all.filter_map(Record::params).filter(is_about).collect())
    }

    fn extend(&mut self, id: Id, all: Vec<Params>) -> Outcomes<()> {
        if !self.has(EXTENDED) {
            return Ok(());
        }
        for mut fields in all {
            fields.set("PRIMITIVEINDEX", &id.1.to_string());
            self.list(EXTENDED)?
                .items
                .push(Record::from_params(&fields));
        }
        Ok(())
    }

    pub fn copy_thing(&mut self, id: Id) -> Outcomes<CopiedThing> {
        let thing = self.thing(id)?;
        Ok(CopiedThing {
            net: self.net_of(&thing)?,
            extended: self.extended(id)?,
            thing,
        })
    }

    pub fn copy_component(&mut self, component: usize) -> Outcomes<CopiedComponent> {
        let mut parts = Vec::new();
        for id in self.members(super::IN_COMPONENT, component)? {
            parts.push(self.copy_thing(id)?);
        }
        let mut models = models(self.package, "/Models");
        let used: Vec<_> = parts.iter().filter_map(|p| p.thing.shape.model()).collect();
        models.retain(|id, _| used.contains(id));
        Ok(CopiedComponent {
            fields: self.fields(COMPONENTS, component)?,
            designator: self.designator(component)?,
            extended: self.extended(Id(COMPONENT, component))?,
            parts,
            models,
        })
    }

    /// Adds what was copied, after moving and turning it. Returns the new objects, and components as
    /// a whole.
    pub fn paste(
        &mut self,
        things: &[CopiedThing],
        components: &[CopiedComponent],
        motions: &[Motion],
        how: &PasteOptions,
    ) -> Outcomes<Vec<Id>> {
        let mut pasted = self.paste_things(things, None, motions, how)?;
        if components.is_empty() {
            return Ok(pasted);
        }
        let count = self.list(COMPONENTS)?.items.len();
        let mut taken = BTreeSet::new();
        let mut parts = BTreeSet::new();
        for at in 0..count {
            taken.insert(self.designator(at)?.to_uppercase());
            parts.extend(self.fields(COMPONENTS, at)?.get("SOURCEUNIQUEID"));
        }
        for copied in components {
            let was = &copied.designator;
            let is_free = !taken.contains(&was.to_uppercase());
            let name = match is_free || how.same_designators {
                true => was.clone(),
                false => next_name(was, &taken),
            };
            taken.insert(name.to_uppercase());
            let mut fields = copied.fields.clone();
            // It stands for the same part of the schematic only if nothing else does.
            let part = fields.get("SOURCEUNIQUEID").unwrap_or_default();
            if name != *was || parts.contains(&part) {
                fields.set("SOURCEDESIGNATOR", &name);
                fields.remove("SOURCEUNIQUEID");
                fields.remove("SOURCEHIERARCHICALPATH");
            } else {
                parts.insert(part);
            }
            pasted.push(self.paste_component(copied, fields, &name, motions, how)?);
            if how.join_classes && name != *was {
                self.join_classes(was, &name)?;
            }
        }
        Ok(pasted)
    }

    fn paste_component(
        &mut self,
        copied: &CopiedComponent,
        mut fields: Params,
        name: &str,
        motions: &[Motion],
        how: &PasteOptions,
    ) -> Outcomes<Id> {
        // Versions of the format differ in this field, and all records of a file are alike.
        match (self.is_newer()?, fields.has("KEEPOUT")) {
            (true, false) => fields.insert_before("PRIMITIVELOCK", "KEEPOUT", "FALSE"),
            (false, true) => {
                fields.remove("KEEPOUT");
            }
            _ => {}
        }
        fields.set("UNIQUEID", &unique_id());
        for motion in motions {
            place::move_component(&mut fields, *motion);
        }
        let list = self.list(COMPONENTS)?;
        let component = list.items.len();
        list.items.push(Record::from_params(&fields));
        self.add_guid(COMPONENT, component);
        self.extend(Id(COMPONENT, component), copied.extended.clone())?;
        let mut parts = copied.parts.clone();
        for part in &mut parts {
            let is_name = part.thing.shape.is_designator();
            if is_name && part.thing.text.as_ref() == Some(&copied.designator) {
                part.thing.text = Some(name.to_owned());
            }
        }
        let how = PasteOptions {
            layer: None,
            ..how.clone()
        };
        self.paste_things(&parts, Some(component), motions, &how)?;
        self.add_models(&copied.models)?;
        Ok(Id(COMPONENT, component))
    }

    fn paste_things(
        &mut self,
        copied: &[CopiedThing],
        component: Option<usize>,
        motions: &[Motion],
        how: &PasteOptions,
    ) -> Outcomes<Vec<Id>> {
        let mut things = Vec::new();
        for one in copied {
            let mut thing = one.thing.clone();
            motions.iter().for_each(|m| thing.apply(*m));
            let is_flat = !matches!(thing.shape.kind(), super::kind::PAD | super::kind::VIA);
            if let Some(layer) = how.layer.filter(|_| is_flat)
                && thing.shape.layer() != layers::MULTI
            {
                let layer = FieldValue::Choice(layer);
                thing.shape.set_field("Layer", &layer)?;
                if let Some(twin) = &mut thing.twin {
                    twin.set_field("Layer", &layer)?;
                }
            }
            let net = match one.net.as_ref().filter(|_| how.keep_nets) {
                Some(name) => self.net_named(name)?,
                None => None,
            };
            thing.set_links(net, None, component);
            things.push(thing);
        }
        let added = self.add(things)?;
        for (id, one) in added.iter().zip(copied) {
            self.extend(*id, one.extended.clone())?;
        }
        Ok(added)
    }

    /// Puts a component into every class that another is in.
    fn join_classes(&mut self, like: &str, name: &str) -> Outcomes<()> {
        const COMPONENTS: i32 = 1;
        let mut classes = self.classes()?;
        for class in classes.iter_mut().filter(|c| c.kind == COMPONENTS) {
            if class.members.iter().any(|m| m == like) {
                class.members.push(name.to_owned());
            }
        }
        self.set_classes(&classes)
    }

    /// Places a footprint as a new component, which no part of a schematic stands for.
    pub fn place_component(
        &mut self,
        footprint: &LibraryFootprint,
        designator: &str,
        comment: &str,
        motions: &[Motion],
        side: bool,
    ) -> Outcomes<Id> {
        if designator.trim().is_empty() {
            return Err(Fault::NoName);
        }
        let wanted = Wanted {
            designator: designator.trim().to_owned(),
            comment: comment.to_owned(),
            ..Wanted::default()
        };
        let id = Id(COMPONENT, self.add_component(&wanted, footprint, [0.0; 2])?);
        self.transform(&[id], motions, side)?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_count_up() {
        let taken = ["R9", "R10", "R12", "J", "U_A1"].map(str::to_owned);
        let taken = BTreeSet::from(taken);
        assert_eq!(next_name("R9", &taken), "R11");
        assert_eq!(next_name("J", &taken), "J1");
        assert_eq!(next_name("U_A1", &taken), "U_A2");
    }
}
