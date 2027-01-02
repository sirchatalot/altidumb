//! Brings a board in line with its schematic: the Engineering Change Order.
//!
//! Components are matched by the unique ids of their parts, or else by designator. Nets are matched
//! by name, or else by the pins they have in common, so that a renamed net keeps its copper.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::source::{LibraryFootprint, Model, models};
use super::{
    Board, COMPONENT, COMPONENTS, IN_COMPONENT, Id, KINDS, NET, NETS, POLYGONS, Thing, link,
};
use super::{data, place, set_link, twin};
use crate::compile::{Netlist, natural};
use crate::edit::Fault;
use crate::footprint::{Shape, Stance, StepModel, kind, model};
use crate::layers;
use crate::library::Outcomes;
use crate::project::Options;
use crate::schematic::parameter;
use crate::symbol::{ItemKind, Motion, NewItem, unique_id};

/// A component as the schematic wants it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    pub designator: String,
    /// The id of its part, with those of the sheet symbols above it.
    pub id: String,
    pub comment: String,
    pub description: String,
    pub footprint: String,
    /// The library that the footprint should come from, if the schematic says so.
    pub footprint_library: String,
    pub library: String,
    pub lib_ref: String,
    /// The names of the sheets it is in, such as `Top\Motor 1`.
    pub path: String,
    pub kind: i32,
    /// The net of each pad, by the pad's number.
    pub pads: BTreeMap<String, String>,
}

/// A component on the board, by its position there and what it is called.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub component: usize,
    pub designator: String,
}

/// One difference, as a change that would settle it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Change {
    AddComponent {
        wanted: Box<Wanted>,
    },
    RemoveComponent {
        target: Target,
    },
    Designator {
        target: Target,
        to: String,
    },
    Comment {
        target: Target,
        from: String,
        to: String,
    },
    Footprint {
        target: Target,
        from: String,
        to: String,
        library: String,
    },
    /// Ties a component to its part again, if only its designator says they belong together.
    Link {
        target: Target,
        to: String,
    },
    AddNet {
        name: String,
    },
    RemoveNet {
        net: usize,
        name: String,
    },
    RenameNet {
        net: usize,
        from: String,
        to: String,
    },
    /// Gives a net the color that it has on the sheets.
    NetColor {
        net: String,
        to: crate::Rgb,
    },
    /// Puts a pad on a net. The component is a new one if it has no position yet.
    AddPin {
        component: Option<usize>,
        id: String,
        pad: String,
        net: String,
        /// The net it is on now, or nothing.
        #[serde(default)]
        from: String,
        name: String,
    },
    RemovePin {
        component: usize,
        pad: String,
        net: String,
        name: String,
    },
}

/// Symbols that stand for nothing on a board.
pub(crate) const GRAPHICAL: i32 = 2;

/// Names are the same only if all their letters are: `R1` and `R01` are two parts. They are in the order that people expect.
type Key = (Vec<(String, u64)>, String);

fn key(designator: &str) -> Key {
    (natural(designator), designator.to_uppercase())
}

/// Why a board can't be made to match these sheets without losing something, if so.
pub fn obstacle(netlist: &Netlist) -> Option<String> {
    if let Some(text) = incomplete(netlist) {
        return Some(text);
    }
    let nameless = nameless(netlist);
    // A single one, such as a logo, can't be taken for another.
    if nameless.len() > 1 {
        let places = nameless.join("; ");
        return Some(format!(
            "Parts without a designator: {places}. Give them one before updating the PCB."
        ));
    }
    let duplicates = duplicate_designators(netlist);
    let list = duplicates.join(", ");
    (!duplicates.is_empty()).then(|| {
        format!(
            "Duplicate schematic designators found: {list}. Fix or annotate them before updating the PCB."
        )
    })
}

/// What to say if not all sheets of a project could be read. Parts and nets would be missing in whatever is made of it.
pub fn incomplete(netlist: &Netlist) -> Option<String> {
    let absent = netlist.missing.iter().chain(&netlist.unreadable);
    let names = absent.map(|p| p.file_name().unwrap_or_default().to_string_lossy());
    let names: Vec<_> = names.collect();
    let list = names.join(", ");
    (!names.is_empty()).then(|| {
        format!(
            "These sheets can't be read, so their parts and nets would be missing: {list}. Repair them, or remove them from the project."
        )
    })
}

/// Where parts are that have an empty designator.
fn nameless(netlist: &Netlist) -> Vec<String> {
    let mut found = BTreeSet::new();
    for part in &netlist.parts {
        let (path, document) = &netlist.documents[netlist.sheets[part.sheet].document];
        let sheet = document.pages[0].content.sheet();
        let component = sheet.and_then(|s| s.component(part.object));
        let Some(component) = component.filter(|c| c.component_kind != GRAPHICAL) else {
            continue;
        };
        if part.designator.trim().is_empty() {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let what = component.lib_reference.as_deref().unwrap_or_default();
            let at = component.location;
            let at = crate::check::place(crate::nets::key(at));
            found.insert(format!("{what} ({file}, {at})"));
        }
    }
    found.into_iter().collect()
}

/// Designators that more than one component has with the same part of it. Update PCB would take them for one, and mix up
/// their nets (#52).
pub fn duplicate_designators(netlist: &Netlist) -> Vec<String> {
    let mut seen: BTreeSet<(Key, i32)> = BTreeSet::new();
    let mut duplicates: BTreeMap<Key, String> = BTreeMap::new();
    for part in &netlist.parts {
        let sheet = &netlist.sheets[part.sheet];
        let page = &netlist.documents[sheet.document].1.pages[0];
        let Some(component) = page.content.sheet().and_then(|s| s.component(part.object)) else {
            continue;
        };
        if component.component_kind == GRAPHICAL || part.designator.trim().is_empty() {
            continue;
        }
        let key = key(&part.designator);
        if !seen.insert((key.clone(), component.current_part_id)) {
            duplicates
                .entry(key)
                .or_insert_with(|| part.designator.clone());
        }
    }
    duplicates.into_values().collect()
}

/// What the schematic says there should be.
pub fn wanted(options: &Options, netlist: &Netlist) -> Vec<Wanted> {
    let mut found: BTreeMap<Key, Wanted> = BTreeMap::new();
    // Pins that go to other pads, by part.
    let mut maps: HashMap<usize, HashMap<String, Vec<String>>> = HashMap::new();
    let mut names = Vec::new();
    for (index, part) in netlist.parts.iter().enumerate() {
        let sheet = &netlist.sheets[part.sheet];
        let page = &netlist.documents[sheet.document].1.pages[0];
        let own = page.content.sheet();
        let component = own.and_then(|s| s.component(part.object));
        let Some(component) = component.filter(|c| c.component_kind != GRAPHICAL) else {
            names.push(None);
            continue;
        };
        let key = key(&part.designator);
        names.push(Some(key.clone()));
        let model = component.current_footprint();
        if let Some(model) = model {
            let other = model.map_definers.iter().filter(|m| !m.is_trivial);
            let other = other.filter_map(|m| {
                let pin = m.designator_interface.clone()?;
                Some((pin, m.designator_implementations.clone()))
            });
            maps.insert(index, other.collect());
        }
        let text = |value: Option<&str>| value.unwrap_or_default().to_owned();
        found.entry(key).or_insert_with(|| {
            let comment = parameter(component, "Comment")
                .map(|c| netlist.resolve_component(part, component, None, "Comment", c))
                .unwrap_or_default();
            let description = component
                .description
                .as_deref()
                .map(|d| netlist.resolve_component(part, component, None, "Description", d))
                .unwrap_or_default();
            Wanted {
                designator: part.designator.clone(),
                id: part.id.clone(),
                comment,
                description,
                footprint: text(model.and_then(|m| m.model_name.as_deref())),
                footprint_library: text(
                    model
                        .and_then(|m| m.data_file_entities.get(1))
                        .map(|s| &**s),
                ),
                library: text(component.source_library_name.as_deref()),
                lib_ref: text(component.lib_reference.as_deref()),
                path: sheet_path(netlist, part.sheet),
                kind: component.component_kind,
                pads: BTreeMap::new(),
            }
        });
    }
    for net in &netlist.nets {
        // Altium leaves out nets of one pin, unless something names them.
        if net.pins.len() < 2 && net.unnamed && !options.single_pin_nets {
            continue;
        }
        for pin in &net.pins {
            let Some(wanted) = names[pin.part].as_ref().and_then(|k| found.get_mut(k)) else {
                continue;
            };
            let mapped = maps.get(&pin.part).and_then(|m| m.get(&pin.number));
            let pads = mapped.filter(|m| !m.is_empty()).cloned();
            for pad in pads.unwrap_or_else(|| vec![pin.number.clone()]) {
                wanted.pads.insert(pad, net.name.clone());
            }
        }
    }
    found.into_values().collect()
}

fn sheet_path(netlist: &Netlist, sheet: usize) -> String {
    let own = &netlist.sheets[sheet];
    match own.parent {
        Some(parent) => format!("{}\\{}", sheet_path(netlist, parent), own.room),
        None => {
            let file = netlist.documents[own.document].0.file_stem();
            file.unwrap_or_default().to_string_lossy().into_owned()
        }
    }
}

/// A component as it is on the board.
#[derive(Debug, Default)]
struct Found {
    designator: String,
    id: String,
    comment: String,
    footprint: String,
    kind: i32,
    /// The net of each pad by its number. Several pads can have one number.
    pads: Vec<(String, Option<usize>)>,
}

impl Board<'_> {
    fn found(&mut self) -> Outcomes<Vec<Found>> {
        let mut found: Vec<Found> = Vec::new();
        for record in &self.list(COMPONENTS)?.items {
            let fields = record.params().ok_or(Fault::Unreadable)?;
            let get = |key: &str| fields.get(key).unwrap_or_default();
            found.push(Found {
                designator: get("SOURCEDESIGNATOR"),
                id: get("SOURCEUNIQUEID"),
                footprint: get("PATTERN"),
                kind: get("COMPONENTKIND").parse().unwrap_or(0),
                ..Found::default()
            });
        }
        let texts: HashMap<_, _> = self.wide_texts().into_iter().collect();
        for record in &self.list(super::storage(kind::TEXT))?.items {
            let shape = Shape(record.clone());
            let owner = link(&shape, IN_COMPONENT).and_then(|c| found.get_mut(c));
            let Some(owner) = owner else { continue };
            let wide = shape
                .wide_text()
                .and_then(|n| texts.get(&(n as u32)).cloned());
            let text = wide.or_else(|| shape.narrow_text()).unwrap_or_default();
            if shape.is_designator() && !text.starts_with('.') {
                owner.designator = text;
            } else if shape.is_comment() {
                owner.comment = text;
            }
        }
        for record in &self.list(super::storage(kind::PAD))?.items {
            let shape = Shape(record.clone());
            if let Some(owner) = link(&shape, IN_COMPONENT).and_then(|c| found.get_mut(c)) {
                owner.pads.push((shape.number(), link(&shape, NET)));
            }
        }
        Ok(found)
    }

    pub(super) fn net_names(&mut self) -> Outcomes<Vec<String>> {
        let nets = self.list(NETS)?.items.iter();
        let name = |r: &Record| r.params().and_then(|p| p.get("NAME")).unwrap_or_default();
        Ok(nets.map(name).collect())
    }

    /// Changes the color of a net, and whether its copper has it, if there is such a net.
    pub fn set_net_color(
        &mut self,
        name: &str,
        color: Option<Option<crate::Rgb>>,
        shown: Option<bool>,
    ) -> Outcomes<()> {
        let Some(net) = self.net_named(name)? else {
            return Ok(());
        };
        self.change_fields(NETS, net, |fields| {
            if let Some(color) = color {
                fields.set("COLOR", &crate::NetColor::number(color).to_string());
            }
            if let Some(shown) = shown {
                let value = if shown { "TRUE" } else { "FALSE" };
                fields.set("OVERRIDECOLORFORDRAW", value);
            }
        })
    }

    /// Lists the nets whose colors have to change, or get one. Those that have none on the sheets
    /// keep theirs.
    pub fn compare_colors(
        &mut self,
        wanted: &[Wanted],
        colors: &[(String, crate::Rgb)],
    ) -> Outcomes<Vec<Change>> {
        let mut own: HashMap<String, Option<crate::Rgb>> = HashMap::new();
        for record in &self.list(NETS)?.items {
            let fields = record.params().ok_or(Fault::Unreadable)?;
            let get = |key: &str| Some((key.to_owned(), fields.get(key)?));
            let fields: Vec<_> = ["COLOR"].into_iter().filter_map(get).collect();
            let name = record.params().and_then(|p| p.get("NAME"));
            let color = crate::NetColor::of_board(&fields).color;
            own.insert(name.unwrap_or_default().to_uppercase(), color);
        }
        // After the other changes, the board has the nets that pins are on.
        let nets = wanted.iter().flat_map(|w| w.pads.values());
        let nets: BTreeSet<_> = nets.map(|n| n.to_uppercase()).collect();
        let is_new = |(name, color): &&(String, crate::Rgb)| {
            let name = name.to_uppercase();
            nets.contains(&name) && own.get(&name).copied().flatten() != Some(*color)
        };
        let changes = colors
            .iter()
            .filter(is_new)
            .map(|(net, to)| Change::NetColor {
                net: net.clone(),
                to: *to,
            });
        Ok(changes.collect())
    }

    /// Lists what has to change on the board to match the schematic.
    pub fn compare(&mut self, wanted: &[Wanted]) -> Outcomes<Vec<Change>> {
        let found = self.found()?;
        let nets = self.net_names()?;
        let matches = pair(wanted, &found);
        let target = |component: usize| Target {
            component,
            designator: found[component].designator.clone(),
        };
        let mut changes = Vec::new();
        for (component, old) in found.iter().enumerate() {
            // Graphical ones don't take part in this, here or on sheets.
            if !matches.contains(&Some(component)) && old.kind != GRAPHICAL {
                changes.push(Change::RemoveComponent {
                    target: target(component),
                });
            }
        }
        for (own, component) in wanted.iter().zip(&matches) {
            let Some(component) = *component else {
                changes.push(Change::AddComponent {
                    wanted: Box::new(own.clone()),
                });
                continue;
            };
            let old = &found[component];
            if !old.designator.eq_ignore_ascii_case(&own.designator) {
                let to = own.designator.clone();
                changes.push(Change::Designator {
                    target: target(component),
                    to,
                });
            }
            if old.id != own.id && !same_part(&old.id, &own.id) {
                changes.push(Change::Link {
                    target: target(component),
                    to: own.id.clone(),
                });
            }
            if old.comment != own.comment {
                changes.push(Change::Comment {
                    target: target(component),
                    from: old.comment.clone(),
                    to: own.comment.clone(),
                });
            }
            if !old.footprint.eq_ignore_ascii_case(&own.footprint) && !own.footprint.is_empty() {
                changes.push(Change::Footprint {
                    target: target(component),
                    from: old.footprint.clone(),
                    to: own.footprint.clone(),
                    library: own.footprint_library.clone(),
                });
            }
        }

        // Pins by the names of their nets, on both sides.
        type Pins<'a> = BTreeSet<(usize, &'a str)>;
        let mut pins: BTreeMap<String, (String, Pins)> = BTreeMap::new();
        for (own, component) in wanted.iter().zip(&matches) {
            for (pad, net) in &own.pads {
                let entry = pins.entry(net.to_uppercase());
                let (_, pins) = entry.or_insert_with(|| (net.clone(), BTreeSet::new()));
                pins.extend(component.map(|c| (c, pad.as_str())));
            }
        }
        let mut board_pins: Vec<Pins> = vec![BTreeSet::new(); nets.len()];
        for (component, own) in found.iter().enumerate() {
            for (pad, net) in &own.pads {
                if let Some(pins) = net.and_then(|n| board_pins.get_mut(n)) {
                    pins.insert((component, pad));
                }
            }
        }
        let upper: Vec<_> = nets.iter().map(|n| n.to_uppercase()).collect();
        // What each net of the board is called afterwards.
        let mut after: Vec<Option<String>> = vec![None; nets.len()];
        for (net, name) in upper.iter().enumerate() {
            after[net] = pins.contains_key(name).then(|| name.clone());
        }
        for (name, (shown, own)) in &pins {
            if upper.contains(name) {
                continue;
            }
            // The net with most of the same pins, if it isn't wanted under its own name.
            let free = (0..nets.len()).filter(|&n| after[n].is_none());
            let common = |n: usize| board_pins[n].intersection(own).count();
            let best = free.max_by_key(|&n| (common(n), std::cmp::Reverse(n)));
            let best = best.filter(|&n| common(n) > 0 && 2 * common(n) >= board_pins[n].len());
            match best {
                Some(net) => {
                    after[net] = Some(name.clone());
                    let (from, to) = (nets[net].clone(), shown.clone());
                    changes.push(Change::RenameNet { net, from, to });
                }
                None => changes.push(Change::AddNet {
                    name: shown.clone(),
                }),
            }
        }
        for (own, component) in wanted.iter().zip(&matches) {
            let old = component.map(|c| &found[c]);
            for (pad, net) in &own.pads {
                let now = old.into_iter().flat_map(|o| &o.pads);
                let now: Vec<_> = now.filter(|(number, _)| number == pad).collect();
                let is_on = |on: &(String, Option<usize>)| {
                    let name = on.1.and_then(|n| after.get(n)?.as_ref());
                    name == Some(&net.to_uppercase())
                };
                // A pin without a pad stays a difference, because its connection is missing on the board (#67).
                if now.is_empty() || !now.iter().all(|on| is_on(on)) {
                    // Of several pads with the same number, the first on another net.
                    let other = now.iter().find(|on| !is_on(on));
                    let from = other.and_then(|p| nets.get(p.1?)).cloned();
                    changes.push(Change::AddPin {
                        component: *component,
                        id: own.id.clone(),
                        pad: pad.clone(),
                        net: net.clone(),
                        from: from.unwrap_or_default(),
                        name: own.designator.clone(),
                    });
                }
            }
            let (Some(old), Some(component)) = (old, *component) else {
                continue;
            };
            let mut seen = BTreeSet::new();
            for (pad, net) in &old.pads {
                let is_extra = !own.pads.contains_key(pad) && seen.insert(pad);
                if let (true, Some(name)) = (is_extra, net.and_then(|n| nets.get(n))) {
                    changes.push(Change::RemovePin {
                        component,
                        pad: pad.clone(),
                        net: name.clone(),
                        name: own.designator.clone(),
                    });
                }
            }
        }
        for (net, name) in nets.iter().enumerate() {
            if after[net].is_none() {
                changes.push(Change::RemoveNet {
                    net,
                    name: name.clone(),
                });
            }
        }
        changes.sort_by_key(Change::rank);
        Ok(changes)
    }

    /// Why each of these changes can't be made, if so. They can depend on each other: a pin needs its net, and its pad can
    /// come with a footprint. `footprints` are in the order of the changes that need one.
    pub fn problems(
        &mut self,
        changes: &[Change],
        footprints: &[Option<LibraryFootprint>],
    ) -> Outcomes<Vec<Option<String>>> {
        let found = self.found()?;
        let mut nets: BTreeSet<_> = self.net_names()?.iter().map(|n| n.to_uppercase()).collect();
        for change in changes {
            if let Change::RenameNet { from, .. } = change {
                nets.remove(&from.to_uppercase());
            }
        }
        for change in changes {
            if let Change::RenameNet { to: name, .. } | Change::AddNet { name } = change {
                nets.insert(name.to_uppercase());
            }
        }
        let mut added: HashMap<&str, &LibraryFootprint> = HashMap::new();
        let mut replaced: HashMap<usize, &LibraryFootprint> = HashMap::new();
        let mut given = footprints.iter();
        let mut problems = Vec::new();
        for change in changes {
            let problem = change.footprint().and_then(|(name, _)| {
                let Some(footprint) = given.next().and_then(Option::as_ref) else {
                    return Some(if name.is_empty() {
                        "The schematic gives no footprint".to_owned()
                    } else {
                        format!("Footprint not found: {name}")
                    });
                };
                match change {
                    Change::AddComponent { wanted } => drop(added.insert(&wanted.id, footprint)),
                    Change::Footprint { target, .. } => {
                        replaced.insert(target.component, footprint);
                    }
                    _ => {}
                }
                None
            });
            problems.push(problem);
        }
        let is_there = |net: &str| nets.contains(&net.to_uppercase());
        for (change, problem) in changes.iter().zip(&mut problems) {
            match change {
                Change::NetColor { net, .. } if !is_there(net) => {
                    *problem = Some(format!("There is no net {net}"));
                }
                Change::AddPin {
                    component,
                    id,
                    pad,
                    net,
                    name,
                    ..
                } => {
                    let footprint = match component {
                        Some(component) => replaced.get(component),
                        None => added.get(&**id),
                    };
                    let has_pad = match (footprint, component) {
                        (Some(footprint), _) => footprint.has_pad(pad),
                        (None, Some(component)) => found
                            .get(*component)
                            .is_some_and(|own| own.pads.iter().any(|(number, _)| number == pad)),
                        (None, None) => {
                            *problem = Some(format!("{name} isn't on the board"));
                            continue;
                        }
                    };
                    if !has_pad {
                        *problem = Some(format!("The footprint of {name} has no pad {pad}"));
                    } else if !is_there(net) {
                        *problem = Some(format!("There is no net {net}"));
                    }
                }
                _ => {}
            }
        }
        Ok(problems)
    }

    /// Makes the changes. Footprints for new components are in the order of the changes that need
    /// one. Returns the new components.
    pub fn synchronize(
        &mut self,
        changes: &[Change],
        footprints: &[Option<LibraryFootprint>],
    ) -> Outcomes<Vec<Id>> {
        let mut footprints = footprints.iter();
        let mut added: HashMap<&str, usize> = HashMap::new();
        let mut gone = Vec::new();
        let mut spot = None;
        for change in changes {
            match change {
                Change::Designator { target, to } => {
                    self.rename_member("1", &target.designator, to)?;
                    self.set_own_text(target.component, true, to)?;
                    self.set_source(target.component, "SOURCEDESIGNATOR", to)?;
                }
                Change::Comment { target, to, .. } => {
                    self.set_own_text(target.component, false, to)?;
                }
                Change::Link { target, to } => {
                    self.set_source(target.component, "SOURCEUNIQUEID", to)?;
                }
                Change::Footprint { target, .. } => {
                    let footprint = footprints.next().and_then(Option::as_ref);
                    let footprint =
                        footprint.ok_or(Fault::NoFootprint(target.designator.clone()))?;
                    self.replace_footprint(target.component, footprint)?;
                }
                Change::AddNet { name } => self.add_net(name)?,
                // A net without pins isn't added, so it may be missing.
                Change::NetColor { net, to } => {
                    self.set_net_color(net, Some(Some(*to)), Some(true))?
                }
                Change::RenameNet { net, from, to } => {
                    self.rename_member("0", from, to)?;
                    self.change_fields(NETS, *net, |f| f.set("NAME", to))?;
                }
                Change::AddComponent { wanted } => {
                    let footprint = footprints.next().and_then(Option::as_ref);
                    let footprint =
                        footprint.ok_or(Fault::NoFootprint(wanted.designator.clone()))?;
                    let spot = match &mut spot {
                        Some(spot) => spot,
                        None => spot.insert(Spot::beside(&self.outline())),
                    };
                    let at = spot.next(footprint);
                    let component = self.add_component(wanted, footprint, at)?;
                    added.insert(&wanted.id, component);
                }
                Change::AddPin {
                    component,
                    id,
                    pad,
                    net,
                    ..
                } => {
                    // Its component may have been left out.
                    let component = component.or_else(|| added.get(id.as_str()).copied());
                    let net = self.net_named(net)?;
                    if let (Some(component), Some(net)) = (component, net) {
                        self.connect(component, pad, Some(net))?;
                    }
                }
                Change::RemovePin { component, pad, .. } => self.connect(*component, pad, None)?,
                Change::RemoveComponent { target } => gone.push(Id(COMPONENT, target.component)),
                Change::RemoveNet { .. } => {}
            }
        }
        let nets = changes.iter().filter_map(|c| match c {
            Change::RemoveNet { net, .. } => Some(*net),
            _ => None,
        });
        let nets: BTreeSet<_> = nets.collect();
        if !nets.is_empty() {
            self.remove_nets(&nets)?;
        }
        let count = self.list(COMPONENTS)?.items.len() - gone.len();
        if !gone.is_empty() {
            self.remove(&gone)?;
        }
        let new = count - added.len()..count;
        Ok(new.map(|at| Id(COMPONENT, at)).collect())
    }

    fn set_source(&mut self, component: usize, key: &str, value: &str) -> Outcomes<()> {
        self.change_fields(COMPONENTS, component, |f| f.set(key, value))
    }

    /// Whether the file is from a version that gives records of text this field.
    pub(super) fn is_newer(&mut self) -> Outcomes<bool> {
        for storage in [COMPONENTS, NETS, "Classes6"] {
            if self.has(storage)
                && let Some(fields) = self.list(storage)?.items.first().and_then(Record::params)
            {
                return Ok(fields.has("KEEPOUT"));
            }
        }
        Ok(true)
    }

    pub(super) fn add_net(&mut self, name: &str) -> Outcomes<()> {
        let keepout = if self.is_newer()? {
            "KEEPOUT=FALSE|"
        } else {
            ""
        };
        let fields = format!(
            "SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|{keepout}\
             UNIONINDEX=0|PRIMITIVELOCK=FALSE|NAME=|VISIBLE=TRUE|COLOR=7709086|LOOPREMOVAL=TRUE|\
             OVERRIDECOLORFORDRAW=FALSE|UNIQUEID={}|JUMPERSVISIBLE=TRUE\0",
            unique_id()
        );
        let mut fields = Params::parse(fields.as_bytes());
        fields.set("NAME", name);
        let list = self.list(NETS)?;
        let at = list.items.len();
        list.items.push(Record::from_params(&fields));
        self.add_guid(super::NET_KIND, at);
        Ok(())
    }

    /// Lets go of nets everywhere, then removes them.
    fn remove_nets(&mut self, gone: &BTreeSet<usize>) -> Outcomes<()> {
        for name in self
            .net_names()?
            .iter()
            .enumerate()
            .filter(|(i, _)| gone.contains(i))
        {
            self.leave_class("0", &BTreeSet::from([name.1.clone()]))?;
        }
        super::retain(self.list(NETS)?, gone);
        for (kind, storage) in KINDS {
            for storage in [Some(storage), twin(kind)].into_iter().flatten() {
                if !self.has(storage) {
                    continue;
                }
                for record in &mut self.list(storage)?.items {
                    if let Some(net) = Shape::link_of(record, NET) {
                        let new = super::position_after(gone, usize::from(net));
                        Shape::set_link_of(record, NET, new);
                    }
                }
            }
        }
        for record in &mut self.list(POLYGONS)?.items {
            let Some(mut fields) = record.params() else {
                continue;
            };
            let Some(net) = fields.get("NET").and_then(|n| n.trim().parse().ok()) else {
                continue;
            };
            match super::position_after(gone, net) {
                Some(net) => fields.set("NET", &net.to_string()),
                None => {
                    fields.remove("NET");
                }
            }
            record.set_params(&fields);
        }
        self.follow(super::NET_KIND, gone)
    }

    /// Changes a name in the classes of a kind: `0` for nets, `1` for components.
    fn rename_member(&mut self, kind: &str, from: &str, to: &str) -> Outcomes<()> {
        if !self.has("Classes6") {
            return Ok(());
        }
        for record in &mut self.list("Classes6")?.items {
            let Some(mut fields) = record
                .params()
                .filter(|f| f.get("KIND").as_deref() == Some(kind))
            else {
                continue;
            };
            let members = (0..).map(|n| format!("M{n}")).take_while(|k| fields.has(k));
            let member = members
                .collect::<Vec<_>>()
                .into_iter()
                .find(|k| fields.get(k).as_deref() == Some(from));
            if let Some(key) = member {
                fields.set(&key, to);
                record.set_params(&fields);
            }
        }
        Ok(())
    }

    fn own_texts(&mut self, component: usize) -> Outcomes<Vec<(Id, bool)>> {
        let list = self
            .list(super::storage(kind::TEXT))?
            .items
            .iter()
            .enumerate();
        let own = list.filter_map(|(at, record)| {
            let shape = Shape(record.clone());
            let is_own = link(&shape, IN_COMPONENT) == Some(component);
            let is_name = shape.is_designator();
            (is_own && (is_name || shape.is_comment())).then_some((Id(kind::TEXT, at), is_name))
        });
        Ok(own.collect())
    }

    /// Changes the designator or the comment of a component.
    fn set_own_text(&mut self, component: usize, designator: bool, text: &str) -> Outcomes<()> {
        let own = self.own_texts(component)?;
        for (id, _) in own
            .into_iter()
            .filter(|(_, is_name)| *is_name == designator)
        {
            let mut thing = self.thing(id)?;
            self.set_text(&mut thing.shape, text);
            self.put_thing(id, thing)?;
        }
        Ok(())
    }

    /// Puts every pad with a number on a net.
    fn connect(&mut self, component: usize, pad: &str, net: Option<usize>) -> Outcomes<()> {
        let list = self.list(super::storage(kind::PAD))?;
        let mut changed = Vec::new();
        for (at, record) in list.items.iter_mut().enumerate() {
            if Shape::link_of(record, IN_COMPONENT).map(usize::from) != Some(component) {
                continue;
            }
            let mut shape = Shape(record.clone());
            if shape.number() == pad {
                set_link(&mut shape, NET, net);
                *record = shape.0;
                changed.push(Id(kind::PAD, at));
            }
        }
        self.forget_violations(&changed)
    }

    /// The bounds of the board's outline in mils: left, bottom, right and top.
    fn outline(&self) -> [f64; 4] {
        let board = self.package.contents().streams.get(&data("Board6"));
        let fields = board.and_then(|b| b.get(4..)).map(Params::parse);
        let mut bounds: Option<[f64; 4]> = None;
        for n in 0.. {
            let get = |key: &str| {
                let fields = fields.as_ref()?;
                let key = format!("{key}{n}");
                fields.has(&key).then(|| super::mils_of(fields, &key))
            };
            let (Some(x), Some(y)) = (get("VX"), get("VY")) else {
                break;
            };
            let [l, b, r, t] = bounds.unwrap_or([x, y, x, y]);
            bounds = Some([l.min(x), b.min(y), r.max(x), t.max(y)]);
        }
        bounds.unwrap_or([0.0; 4])
    }

    /// Adds the record of a component, without any of its objects.
    pub(super) fn add_component_record(
        &mut self,
        wanted: &Wanted,
        footprint: &LibraryFootprint,
        [x, y]: [f64; 2],
    ) -> Outcomes<usize> {
        let newer = self.is_newer()?;
        let keepout = if newer { "KEEPOUT=FALSE|" } else { "" };
        let fields = format!(
            "SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|{keepout}\
             PRIMITIVELOCK=TRUE|X=|Y=|PATTERN=|NAMEON=TRUE|COMMENTON=FALSE|GROUPNUM=0|COUNT=0|\
             ROTATION= 0.00000000000000E+0000\0"
        );
        let mut fields = Params::parse(fields.as_bytes());
        fields.set("X", &crate::footprint::mil(x));
        fields.set("Y", &crate::footprint::mil(y));
        fields.set("PATTERN", &footprint.name);
        let mut set = |key: &str, value: &str| {
            if !value.is_empty() {
                fields.set(key, value);
            }
        };
        set(
            "HEIGHT",
            if footprint.height == "0mil" {
                ""
            } else {
                &footprint.height
            },
        );
        set("NAMEAUTOPOSITION", "1");
        set("COMMENTAUTOPOSITION", "3");
        set("UNIONINDEX", "0");
        if wanted.kind != 0 {
            set("COMPONENTKIND", &wanted.kind.to_string());
        }
        set("CHANNELOFFSET", "0");
        set("SOURCEDESIGNATOR", &wanted.designator);
        set("SOURCEUNIQUEID", &wanted.id);
        set("SOURCEHIERARCHICALPATH", &wanted.path);
        set("SOURCEFOOTPRINTLIBRARY", &footprint.library);
        set("SOURCECOMPONENTLIBRARY", &wanted.library);
        set("SOURCELIBREFERENCE", &wanted.lib_ref);
        set("SOURCEDESCRIPTION", &wanted.description);
        set("FOOTPRINTDESCRIPTION", &footprint.description);
        set("UNIQUEID", &unique_id());
        set("JUMPERSVISIBLE", "TRUE");
        let list = self.list(COMPONENTS)?;
        let component = list.items.len();
        list.items.push(Record::from_params(&fields));
        self.add_guid(COMPONENT, component);
        Ok(component)
    }

    pub(super) fn add_component(
        &mut self,
        wanted: &Wanted,
        footprint: &LibraryFootprint,
        [x, y]: [f64; 2],
    ) -> Outcomes<usize> {
        let newer = self.is_newer()?;
        let component = self.add_component_record(wanted, footprint, [x, y])?;
        let [left, bottom, _, top] = bounds(&footprint.things);
        let name = self.label(true, &wanted.designator, [x + left, y + top + 10.0])?;
        let comment = self.label(false, &wanted.comment, [x + left, y + bottom - 70.0])?;
        // Older versions have the comment first.
        let mut things = if newer {
            vec![name, comment]
        } else {
            vec![comment, name]
        };
        things.extend(footprint.things.iter().cloned().map(|mut thing| {
            thing.apply(Motion::Move { by: [x, y] });
            thing
        }));
        for thing in &mut things {
            thing.set_links(None, None, Some(component));
        }
        self.add(things)?;
        self.add_models(&footprint.models)?;
        Ok(component)
    }

    #[cfg(test)]
    pub fn add_component_at(
        &mut self,
        wanted: &Wanted,
        footprint: &LibraryFootprint,
        at: [f64; 2],
    ) -> Outcomes<usize> {
        self.add_component(wanted, footprint, at)
    }

    /// Makes a designator or comment that looks like the others on the board.
    fn label(&mut self, designator: bool, text: &str, [x, y]: [f64; 2]) -> Outcomes<Thing> {
        let count = self.list(super::storage(kind::TEXT))?.items.len();
        let mut like = None;
        for at in 0..count {
            let thing = self.thing_without_text(Id(kind::TEXT, at))?;
            let is_like = if designator {
                thing.shape.is_designator()
            } else {
                thing.shape.is_comment()
            };
            if is_like && thing.shape.layer() == layers::TOP_OVERLAY {
                like = Some(thing);
                break;
            }
        }
        let mut thing = match like {
            Some(like) => like,
            None => super::build(&NewItem {
                kind: ItemKind::PcbText,
                points: vec![[0.0, 0.0]],
                motions: Vec::new(),
                fields: Vec::new(),
            })?,
        };
        thing.shape.make_label(designator, [x, y])?;
        thing.text = Some(text.to_owned());
        Ok(thing)
    }

    /// Copies 3D models that new components use, unless the board has them.
    pub(super) fn add_models(&mut self, new: &BTreeMap<String, Model>) -> Outcomes<()> {
        const LIST: &str = "/Models/Data";
        let known = models(self.package, "/Models");
        for (id, (fields, contents)) in new {
            let streams = &self.package.contents().streams;
            let list = self.streams.get(LIST).or_else(|| streams.get(LIST));
            let list = list.map(Vec::as_slice).unwrap_or_default();
            if known.contains_key(id) {
                continue;
            }
            let Some((list, number)) = model::listed(list, id, fields)? else {
                continue;
            };
            self.streams.insert(LIST.to_owned(), list);
            self.streams
                .insert(format!("/Models/{number}"), contents.clone());
            let count = (number as u32 + 1).to_le_bytes().to_vec();
            self.streams.insert("/Models/Header".to_owned(), count);
        }
        Ok(())
    }

    /// Adds a body with a model that belongs to no component.
    pub fn place_model(
        &mut self,
        model: &StepModel,
        stance: &Stance,
        motions: &[Motion],
    ) -> Outcomes<Id> {
        let one = (model.fields(), model.packed.to_vec());
        self.add_models(&BTreeMap::from([(model.id.clone(), one)]))?;
        let mut thing = Thing::of_library(&model.body(stance)?);
        motions.iter().for_each(|m| thing.apply(*m));
        thing.set_links(None, None, None);
        let added = self.add(vec![thing])?;
        added.first().copied().ok_or(Fault::Missing)
    }

    /// Gives a component another footprint in the same place. Pads keep their nets by number.
    fn replace_footprint(
        &mut self,
        component: usize,
        footprint: &LibraryFootprint,
    ) -> Outcomes<()> {
        let fields = self.fields(COMPONENTS, component)?;
        let (x, y) = self.origin(component)?;
        let degrees = place::number(&fields, "ROTATION").rem_euclid(360.0);
        let is_bottom = fields
            .get("LAYER")
            .is_some_and(|l| l.eq_ignore_ascii_case("BOTTOM"));
        let labels: Vec<_> = self
            .own_texts(component)?
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let mut old = Vec::new();
        let mut nets = HashMap::new();
        for id in self.members(IN_COMPONENT, component)? {
            if labels.contains(&id) {
                continue;
            }
            let shape = self.thing_without_text(id)?.shape;
            if id.0 == kind::PAD {
                nets.insert(shape.number(), link(&shape, NET));
            }
            old.push(id);
        }
        self.remove(&old)?;
        let pairs = self.layer_pairs()?;
        let mut things = footprint.things.clone();
        for thing in &mut things {
            if is_bottom {
                thing.apply(Motion::FlipX { around: [0.0; 2] });
                thing.flip_side(&pairs);
            }
            thing.apply(Motion::Rotate {
                degrees,
                around: [0.0; 2],
            });
            thing.apply(Motion::Move { by: [x, y] });
            let net = (thing.shape.kind() == kind::PAD).then(|| nets.get(&thing.shape.number()));
            thing.set_links(net.flatten().copied().flatten(), None, Some(component));
        }
        self.add(things)?;
        self.add_models(&footprint.models)?;
        self.change_fields(COMPONENTS, component, |fields| {
            fields.set("PATTERN", &footprint.name);
            for (key, value) in [
                ("HEIGHT", &footprint.height),
                ("SOURCEFOOTPRINTLIBRARY", &footprint.library),
                ("FOOTPRINTDESCRIPTION", &footprint.description),
            ] {
                if !value.is_empty() || fields.has(key) {
                    fields.set(key, value);
                }
            }
        })
    }
}

impl Change {
    /// Whether it needs a footprint: its name and its library.
    pub fn footprint(&self) -> Option<(&str, &str)> {
        match self {
            Self::AddComponent { wanted } => Some((&wanted.footprint, &wanted.footprint_library)),
            Self::Footprint { to, library, .. } => Some((to, library)),
            _ => None,
        }
    }

    /// The order to list and to make them in.
    fn rank(&self) -> u8 {
        match self {
            Self::RemovePin { .. } => 0,
            Self::Link { .. } => 1,
            Self::Designator { .. } => 2,
            Self::Comment { .. } => 3,
            Self::Footprint { .. } => 4,
            Self::RenameNet { .. } => 5,
            Self::RemoveComponent { .. } => 6,
            Self::RemoveNet { .. } => 7,
            Self::AddComponent { .. } => 8,
            Self::AddNet { .. } => 9,
            Self::AddPin { .. } => 10,
            Self::NetColor { .. } => 11,
        }
    }
}

/// The last id in a path. Sheet symbols above a part can be replaced without changing the part.
fn own_id(id: &str) -> &str {
    id.rsplit('\\').next().unwrap_or_default()
}

fn same_part(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Finds the component for each part.
fn pair(wanted: &[Wanted], found: &[Found]) -> Vec<Option<usize>> {
    let mut matches = vec![None; wanted.len()];
    let mut taken = BTreeSet::new();
    let ways: [fn(&Wanted, &Found) -> bool; 4] = [
        |w, f| {
            !f.id.is_empty()
                && same_part(&f.id, &w.id)
                && f.designator.eq_ignore_ascii_case(&w.designator)
        },
        |w, f| !f.id.is_empty() && same_part(&f.id, &w.id),
        |w, f| {
            let (a, b) = (own_id(&f.id), own_id(&w.id));
            !a.is_empty()
                && a.eq_ignore_ascii_case(b)
                && f.designator.eq_ignore_ascii_case(&w.designator)
        },
        |w, f| !w.designator.is_empty() && f.designator.eq_ignore_ascii_case(&w.designator),
    ];
    for fits in ways {
        for (own, place) in wanted.iter().zip(&mut matches) {
            if place.is_none() {
                let free = |i: &usize| !taken.contains(i) && fits(own, &found[*i]);
                *place = (0..found.len()).find(free);
                taken.extend(*place);
            }
        }
    }
    matches
}

/// The bounds of some objects without texts, in mils.
fn bounds(things: &[Thing]) -> [f64; 4] {
    let all = things.iter().filter_map(|t| t.shape.bounds());
    let all = all.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    });
    all.unwrap_or([-50.0, -50.0, 50.0, 50.0])
}

/// Where new components go: in rows to the right of the board.
struct Spot {
    left: f64,
    right: f64,
    at: [f64; 2],
    /// The height of the row so far.
    row: f64,
}

const GAP: f64 = 100.0;

impl Spot {
    fn beside([left, bottom, right, top]: &[f64; 4]) -> Self {
        let width = (right - left).max(top - bottom).max(2000.0);
        let start = right + 2.0 * GAP;
        Self {
            left: start,
            right: start + width,
            at: [start, *bottom],
            row: 0.0,
        }
    }

    /// The reference point for a footprint, on whole mils.
    fn next(&mut self, footprint: &LibraryFootprint) -> [f64; 2] {
        let [left, bottom, right, top] = bounds(&footprint.things);
        if self.at[0] + (right - left) > self.right && self.at[0] > self.left {
            self.at = [self.left, self.at[1] + self.row + 2.0 * GAP];
            self.row = 0.0;
        }
        let place = [(self.at[0] - left).round(), (self.at[1] - bottom).round()];
        self.at[0] += right - left + GAP;
        self.row = self.row.max(top - bottom);
        place
    }
}
