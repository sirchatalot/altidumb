//! Fills an empty board with what another program's file has.
//!
//! What reads such a file makes an [`Imported`] board of it, with positions in mils and up as the positive
//! direction. This is the part that is the same for all of them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use altium_io::Package;

use super::contour::Contour;
use super::rule::DesignRule;
use super::stack::{self, BOARD, StackLayer};
use super::sync::Wanted;
use super::{Board, COMPONENTS, Id, LibraryFootprint, ObjectClass, POLYGONS, Thing};
use crate::board::pour::{Area, Fill, PourOver, Settings, Style};
use crate::edit::FieldValue;
use crate::footprint::scientific;
use crate::layers;
use crate::library::Outcomes;

type At = [f64; 2];

/// An object, and the name of its net.
pub(crate) type Wired = (Thing, Option<String>);

pub(crate) struct ImportedPart {
    pub wanted: Wanted,
    /// What the footprint is, in words.
    pub description: String,
    pub at: At,
    pub rotation: f64,
    pub is_on_bottom: bool,
    pub is_locked: bool,
    /// The designator and the comment, and whether each is shown.
    pub labels: [(Thing, bool); 2],
    /// Everything else, where it is on the board.
    pub things: Vec<Wired>,
}

pub(crate) struct ImportedPolygon {
    pub name: String,
    pub layer: i32,
    pub net: Option<String>,
    pub outline: Vec<At>,
    /// Its copper, if it was poured.
    pub copper: Option<Vec<Area>>,
}

#[derive(Default)]
pub(crate) struct Imported {
    /// From top to bottom, with signal layers in the order of their numbers.
    pub stack: Vec<StackLayer>,
    /// The names of mechanical layers that are used.
    pub mechanical: BTreeMap<i32, String>,
    /// Mechanical layers that change places when a component goes to the other side.
    pub pairs: Vec<[i32; 2]>,
    pub nets: BTreeSet<String>,
    pub classes: Vec<ObjectClass>,
    /// They take the place of the blank board's rules of the same kinds.
    pub rules: Vec<DesignRule>,
    pub parts: Vec<ImportedPart>,
    pub free: Vec<Wired>,
    /// The first are poured first.
    pub polygons: Vec<ImportedPolygon>,
    pub shape: Option<Contour>,
    pub datum: At,
}

impl Board<'_> {
    pub fn fill_from(&mut self, from: Imported) -> Outcomes<()> {
        let stack = self.with_numbers(from.stack)?;
        self.set_stack(&stack)?;
        self.name_mechanical(&from.mechanical, &from.pairs)?;
        for net in &from.nets {
            self.add_net(net)?;
        }
        let nets = self.net_names()?;
        let nets: HashMap<String, usize> = nets.into_iter().zip(0..).collect();
        let net = |name: &Option<String>| nets.get(name.as_ref()?).copied();
        let mut classes = self.classes()?;
        classes.extend(from.classes);
        self.set_classes(&classes)?;
        self.import_rules(from.rules)?;

        let mut things = Vec::new();
        for part in from.parts {
            let number = self.add_imported(&part)?;
            let labels = part.labels.into_iter().map(|(label, _)| (label, None));
            for (mut thing, name) in labels.chain(part.things) {
                thing.set_links(net(&name), None, Some(number));
                things.push(thing);
            }
        }
        for (mut thing, name) in from.free {
            thing.set_links(net(&name), None, None);
            things.push(thing);
        }
        self.add(things)?;

        let mut pours = Vec::new();
        for (order, polygon) in from.polygons.into_iter().enumerate() {
            let Id(_, at) = self.add_polygon(&polygon.outline)?;
            let number = net(&polygon.net);
            let choice = number.map_or(-1, |n| n as i32);
            self.set_polygon_field(at, "Net", &FieldValue::Choice(choice))?;
            self.set_polygon_field(at, "Layer", &FieldValue::Choice(polygon.layer))?;
            self.set_polygon_field(at, "PolygonName", &FieldValue::Text(polygon.name.clone()))?;
            self.change_fields(POLYGONS, at, |p| p.set("POURINDEX", &order.to_string()))?;
            let Some(areas) = polygon.copper else {
                continue;
            };
            let settings = Settings {
                polygon: Some(at),
                outline: polygon.outline,
                layer: polygon.layer,
                net: number.map(|n| n as u32),
                name: polygon.name,
                style: Style::Solid,
                width: 8.0,
                grid: 20.0,
                shortest: 3.0,
                octagons: false,
                over: PourOver::All,
                neck: 5.0,
                island: 0.0,
                remove_dead: false,
                precision: 0.5,
                order: order as i32,
            };
            let lines = Vec::new();
            pours.push((settings, Fill { areas, lines }));
        }
        self.replace_pours(&pours, &BTreeSet::new())?;
        if let Some(shape) = from.shape {
            self.change_border(|border| {
                *border = shape;
                Ok(())
            })?;
        }
        self.set_datum(from.datum)
    }

    /// The outer layers are those that the board has already. Others get new numbers.
    fn with_numbers(&mut self, mut wanted: Vec<StackLayer>) -> Outcomes<Vec<StackLayer>> {
        let now = self.stack()?;
        for own in now.iter().filter(|l| !l.kind.is_dielectric()) {
            let is_first = now.iter().find(|l| l.kind == own.kind) == Some(own);
            let mut same = wanted.iter_mut().filter(|l| l.kind == own.kind);
            let layer = if is_first {
                same.next()
            } else {
                same.next_back()
            };
            if let Some(layer) = layer {
                layer.id = own.id;
            }
        }
        Ok(wanted)
    }

    /// The record of a component. Its objects come later, all at once.
    fn add_imported(&mut self, part: &ImportedPart) -> Outcomes<usize> {
        let footprint = LibraryFootprint {
            name: part.wanted.footprint.clone(),
            library: part.wanted.footprint_library.clone(),
            description: part.description.clone(),
            height: String::new(),
            things: Vec::new(),
            models: BTreeMap::new(),
        };
        let number = self.add_component_record(&part.wanted, &footprint, part.at)?;
        let flag = |on: bool| if on { "TRUE" } else { "FALSE" };
        self.change_fields(COMPONENTS, number, |fields| {
            if part.is_on_bottom {
                fields.set("LAYER", "BOTTOM");
            }
            fields.set("ROTATION", &scientific(part.rotation.rem_euclid(360.0)));
            fields.set("LOCKED", flag(part.is_locked));
            fields.set("NAMEON", flag(part.labels[0].1));
            fields.set("COMMENTON", flag(part.labels[1].1));
            // Where the labels are was chosen by someone.
            fields.set("NAMEAUTOPOSITION", "0");
            fields.set("COMMENTAUTOPOSITION", "0");
        })?;
        Ok(number)
    }

    /// Turns on mechanical layers and gives them names, in each of the lists that a board has.
    fn name_mechanical(
        &mut self,
        names: &BTreeMap<i32, String>,
        pairs: &[[i32; 2]],
    ) -> Outcomes<()> {
        const FIRST: u32 = 0x0102_0000;
        let number = |layer: i32| match layer {
            57..=72 => layer - 56,
            _ => layer - layers::HIGH_MECHANICAL,
        };
        let ids: HashMap<u32, &String> = names
            .iter()
            .map(|(layer, name)| (FIRST + number(*layer) as u32, name))
            .collect();
        self.change_fields(BOARD, 0, |fields| {
            for (start, separator) in [("V9_CACHE_LAYER", "_"), ("LAYER_V8_", "")] {
                for entry in 0.. {
                    let key = |name: &str| format!("{start}{entry}{separator}{name}");
                    let Some(id) = fields.get(&key("LAYERID")) else {
                        break;
                    };
                    let id = id.trim().parse().unwrap_or_default();
                    if let Some(name) = ids.get(&id) {
                        stack::put(fields, &key("NAME"), name);
                        stack::put(fields, &key("MECHENABLED"), "TRUE");
                    }
                }
            }
            for (layer, name) in names.iter().filter(|(layer, _)| **layer <= 72) {
                stack::put(fields, &format!("LAYER{layer}NAME"), name);
                stack::put(fields, &format!("LAYER{layer}MECHENABLED"), "TRUE");
            }
            for (at, pair) in pairs.iter().enumerate() {
                for (side, layer) in pair.iter().enumerate() {
                    let name = format!("MECHANICAL{}", number(*layer));
                    fields.set(&format!("MECHPAIR{at}L{}", side + 1), &name);
                }
            }
        })
    }

    fn import_rules(&mut self, new: Vec<DesignRule>) -> Outcomes<()> {
        let kinds: BTreeSet<String> = new.iter().map(|r| r.kind.clone()).collect();
        let mut rules = self.rules()?;
        // One of each kind stays, because it has all the fields that a rule of the kind needs.
        for kind in kinds {
            let mut own = new.iter().filter(|r| r.kind == kind).cloned();
            let place = rules.iter().position(|r| r.kind == kind);
            if let (Some(place), Some(last)) = (place, own.next_back()) {
                let old = &mut rules[place];
                for (key, value) in last.fields {
                    if let Some(field) = old.fields.iter_mut().find(|(k, _)| *k == key) {
                        field.1 = value;
                    }
                }
                old.name = last.name;
                old.priority = last.priority;
                old.scopes = last.scopes;
            }
            let keep = place.map(|p| rules[p].position);
            rules.retain(|r| r.kind != kind || keep == Some(r.position));
            rules.extend(own);
        }
        self.set_rules(&rules)
    }
}

/// The streams of an empty board after filling it.
pub(crate) fn filled(mut package: Package, from: Imported) -> Outcomes<Package> {
    let mut board = Board::new(&package);
    board.fill_from(from)?;
    let changed = board.changed();
    drop(board);
    for (path, bytes) in changed {
        package.put(&path, Some(bytes));
    }
    Ok(package)
}
