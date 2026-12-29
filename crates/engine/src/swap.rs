//! Swaps of pins and parts: what they mean for the sheets, if a board's nets differ by nothing else.
//!
//! As in Altium, a swap is made on a sheet by moving net labels, by moving pins on the symbol, or by
//! showing another part of the component. The project says which of the first two are allowed. Labels
//! are preferred, because the symbol stays as it is in its library.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use altium::render::SchItem;
use altium::sch::{Component, Pin};

use crate::back::{BackChange, BackKind, Found, PartUpdate};
use crate::nets::{key, pin_end};
use crate::pcb::Change;
use crate::project::Options;
use crate::schematic::Sheet;
use crate::{Netlist, Page};

const NOT_ALLOWED: &str = "The project's options allow no way to swap these pins";
const ONLY_LABELS: &str =
    "The project's options only allow this by net labels, and these pins have none of their own";
const NO_WAY: &str = "These pins have no net labels of their own, and aren't on one symbol";
const NOT_ONE: &str = "These pins aren't on the sheets exactly once";

/// A pad that is on another net than the schematic says.
struct Moved {
    pad: String,
    /// Its net on the board, by the name that the schematic has for it. Empty for none.
    now: String,
    /// Its net on the schematic.
    want: String,
    /// The change that would settle it on the board.
    change: usize,
}

/// A part on a sheet.
#[derive(Clone, Copy)]
struct Part<'a> {
    /// Index into [`Netlist::parts`].
    index: usize,
    sheet: usize,
    document: usize,
    object: u32,
    path: &'a PathBuf,
    page: &'a Page,
    own: &'a Sheet,
    component: &'a Component,
}

/// A pin on a sheet.
#[derive(Clone, Copy)]
struct Place<'a> {
    part: Part<'a>,
    object: u32,
    pin: &'a Pin,
}

fn number(pin: &Pin) -> &str {
    pin.designator.as_deref().unwrap_or_default()
}

fn record(index: Option<i32>) -> Option<u32> {
    index.and_then(|i| u32::try_from(i).ok())
}

/// The pads of each component that are on other nets.
fn moved(changes: &[Change]) -> BTreeMap<&str, Vec<Moved>> {
    let mut renamed: HashMap<String, String> = HashMap::new();
    let mut replaced = Vec::new();
    for change in changes {
        match change {
            Change::RenameNet { from, to, .. } => {
                renamed.insert(from.to_uppercase(), to.to_uppercase());
            }
            // Other pads are other nets.
            Change::Footprint { target, .. } => replaced.push(target.component),
            _ => {}
        }
    }
    let now = |name: &str| {
        let name = name.to_uppercase();
        renamed.get(&name).cloned().unwrap_or(name)
    };
    let mut found: BTreeMap<&str, Vec<Moved>> = BTreeMap::new();
    for (change, own) in changes.iter().enumerate() {
        let (component, name, pad, now, want) = match own {
            Change::AddPin {
                component: Some(component),
                pad,
                net,
                from,
                name,
                ..
            } => (component, name, pad, now(from), net.to_uppercase()),
            Change::RemovePin {
                component,
                pad,
                net,
                name,
            } => (component, name, pad, now(net), String::new()),
            _ => continue,
        };
        if replaced.contains(component) || now == want {
            continue;
        }
        found.entry(name).or_default().push(Moved {
            pad: pad.clone(),
            now,
            want,
            change,
        });
    }
    found
}

/// Splits moved pads into groups that only exchange their nets. For each pad of a group, the one
/// that has its net on the schematic. Pads that no exchange explains are left out.
fn exchanges(moved: &[&Moved]) -> Vec<Vec<(usize, usize)>> {
    let mut found = Vec::new();
    let mut is_used = vec![false; moved.len()];
    for first in 0..moved.len() {
        if is_used[first] {
            continue;
        }
        let mut chain = Vec::new();
        let mut at = first;
        let mut taken = is_used.clone();
        loop {
            taken[at] = true;
            // Back at the start?
            if moved[at].now == moved[first].want {
                chain.push((at, first));
                is_used = taken;
                found.push(chain);
                break;
            }
            let gives = |&i: &usize| !taken[i] && moved[i].want == moved[at].now;
            let mut others = (0..moved.len()).filter(gives);
            // The shortest way round, if there is one.
            let closes = others.clone().find(|&i| moved[i].now == moved[first].want);
            let Some(next) = closes.or_else(|| others.next()) else {
                break;
            };
            chain.push((at, next));
            at = next;
        }
    }
    found
}

struct Swaps<'a> {
    netlist: &'a Netlist,
    options: &'a Options,
    /// The net of each pin that has one, by part and number.
    nets: HashMap<(usize, &'a str), String>,
}

impl<'a> Swaps<'a> {
    fn new(netlist: &'a Netlist, options: &'a Options) -> Self {
        let mut nets = HashMap::new();
        for net in &netlist.nets {
            if net.pins.len() < 2 && net.unnamed && !options.single_pin_nets {
                continue;
            }
            for pin in &net.pins {
                nets.insert((pin.part, pin.number.as_str()), net.name.to_uppercase());
            }
        }
        Self {
            netlist,
            options,
            nets,
        }
    }

    fn parts(&self, name: &str) -> Vec<Part<'a>> {
        let parts = self.netlist.parts.iter().enumerate();
        let own = parts.filter(|(_, p)| p.designator.eq_ignore_ascii_case(name));
        own.filter_map(|(index, part)| {
            let document = self.netlist.sheets[part.sheet].document;
            let (path, file) = &self.netlist.documents[document];
            let page = file.pages.first()?;
            let own = page.content.sheet()?;
            Some(Part {
                index,
                sheet: part.sheet,
                document,
                object: part.object,
                path,
                page,
                own,
                component: own.component(part.object)?,
            })
        })
        .collect()
    }

    /// Whether showing each other's part explains what is moved. Gives the pads that it settles.
    fn exchange(&self, a: &Part, b: &Part, moved: &[&Moved]) -> Option<Vec<usize>> {
        let shown = [a, b].map(|p| p.component.current_part_id.max(1));
        if shown[0] == shown[1] {
            return None;
        }
        let mut settled = Vec::new();
        for (part, other) in [(a, shown[1]), (b, shown[0])] {
            let component = part.component;
            let of = |number: i32| {
                let mode = component.display_mode;
                let pins = component.pins.iter();
                pins.filter(move |p| {
                    p.common.owner_part_id == number && p.common.owner_part_display_mode == mode
                })
            };
            let mut ends = HashMap::new();
            for pin in of(component.current_part_id.max(1)) {
                let net = self.nets.get(&(part.index, number(pin)));
                ends.insert(key(pin_end(pin)), net.cloned().unwrap_or_default());
            }
            if ends.len() != of(other).count() {
                return None;
            }
            for pin in of(other) {
                let net = ends.get(&key(pin_end(pin)))?;
                let number = number(pin);
                match moved.iter().find(|m| m.pad == number) {
                    Some(m) if m.now == *net => settled.push(m.change),
                    Some(_) => return None,
                    None => {
                        let from = if part.index == a.index { b } else { a };
                        let now = self.nets.get(&(from.index, number));
                        if now.map_or("", |n| n) != net {
                            return None;
                        }
                    }
                }
            }
        }
        (!settled.is_empty()).then_some(settled)
    }

    /// Where a pad's pin is, if there is just one.
    fn place(&self, parts: &[Part<'a>], pad: &str) -> Option<Place<'a>> {
        let mut found = parts.iter().flat_map(|part| {
            let items = part.own.items.iter().enumerate();
            items.filter_map(move |(object, item)| {
                let SchItem::Pin(_, pin) = *item else {
                    return None;
                };
                let object = object as u32;
                let is_own = part.page.object(object)?.owner == Some(part.object);
                let pin = part.component.pins.get(pin).filter(|_| is_own)?;
                (pin.designator.as_deref() == Some(pad)).then_some(Place {
                    part: *part,
                    object,
                    pin,
                })
            })
        });
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// Exchanges the texts of net labels, if each pin has one for itself.
    fn by_labels(&self, places: &[(Place, Place)]) -> Option<Vec<(PathBuf, PartUpdate)>> {
        let first = places.first()?.0.part;
        // Elsewhere, the same text can be another net.
        if places.iter().any(|(p, _)| p.part.sheet != first.sheet) {
            return None;
        }
        let pieces = first.own.pieces();
        let label = |place: &Place| {
            let piece = pieces.iter().find(|p| p.contains(&place.object))?;
            let mut label = None;
            for &object in piece {
                match first.own.items[object as usize] {
                    SchItem::Wire(_) | SchItem::Junction(_) => {}
                    SchItem::Pin(..) if object == place.object => {}
                    SchItem::NetLabel(i) if label.is_none() => label = Some(i),
                    _ => return None,
                }
            }
            first.own.document.net_labels.get(label?)
        };
        let update = |(place, from): &(Place, Place)| {
            let update = PartUpdate {
                record: record(label(place)?.common.source_index)?,
                label: Some(label(from)?.text.clone()),
                ..PartUpdate::default()
            };
            Some((first.path.clone(), update))
        };
        places.iter().map(update).collect()
    }

    /// Lets pins of one symbol change places.
    fn by_pins(&self, places: &[(Place, Place)]) -> Option<Vec<(PathBuf, PartUpdate)>> {
        let first = places.first()?.0.part;
        if places.iter().any(|(p, _)| p.part.index != first.index) {
            return None;
        }
        let record_of = |place: &Place| record(place.pin.common.source_index);
        let pins = places
            .iter()
            .map(|(p, from)| Some((record_of(p)?, record_of(from)?)));
        let update = PartUpdate {
            record: record(first.component.source_index)?,
            pins: pins.collect::<Option<_>>()?,
            ..PartUpdate::default()
        };
        Some(vec![(first.path.clone(), update)])
    }

    fn of_component(&self, name: &str, moved: &[Moved]) -> Vec<Found> {
        let parts = self.parts(name);
        // Which pin a pad belongs to isn't clear then.
        let is_mapped = parts.iter().any(|p| {
            let models = p.component.implementations.iter().filter(|m| m.is_current);
            models.flat_map(|m| &m.map_definers).any(|m| !m.is_trivial)
        });
        if is_mapped {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut left: Vec<&Moved> = moved.iter().collect();
        for (i, a) in parts.iter().enumerate() {
            for b in &parts[i + 1..] {
                let Some(settles) = self.exchange(a, b, &left) else {
                    continue;
                };
                left.retain(|m| !settles.contains(&m.change));
                let shown = [a, b].map(|p| p.component.current_part_id.max(1));
                let show = |part: &Part, shown: i32| {
                    let update = PartUpdate {
                        record: record(part.component.source_index)?,
                        part: Some(shown),
                        ..PartUpdate::default()
                    };
                    Some((part.path.clone(), update))
                };
                let updates = [show(a, shown[1]), show(b, shown[0])];
                let updates: Option<Vec<_>> = updates.into_iter().collect();
                let letters = shown.map(letter);
                found.push(Found {
                    change: BackChange {
                        kind: BackKind::Part,
                        designator: name.to_owned(),
                        from: letters.join(", "),
                        to: format!("{}, {}", letters[1], letters[0]),
                        problem: updates.is_none().then_some(NOT_ONE),
                        parts: updates.unwrap_or_default(),
                        settles,
                    },
                    owners: vec![(a.document, a.object), (b.document, b.object)],
                });
            }
        }
        for exchange in exchanges(&left) {
            let pads = |of: fn(&(usize, usize)) -> usize| {
                let pads: Vec<_> = exchange.iter().map(|e| &*left[of(e)].pad).collect();
                pads.join(", ")
            };
            let places = exchange.iter().map(|&(pad, from)| {
                let place = |i: usize| self.place(&parts, &left[i].pad);
                Some((place(pad)?, place(from)?))
            });
            let places: Option<Vec<_>> = places.collect();
            let made = match &places {
                None => Err(NOT_ONE),
                Some(places) => {
                    let labels = self.options.swap_by_labels.then(|| self.by_labels(places));
                    let pins = || self.options.swap_by_pins.then(|| self.by_pins(places));
                    match labels.clone().flatten() {
                        Some(updates) => Ok((BackKind::Nets, updates)),
                        None => match pins() {
                            Some(Some(updates)) => Ok((BackKind::Pins, updates)),
                            Some(None) => Err(NO_WAY),
                            None if self.options.swap_by_labels => Err(ONLY_LABELS),
                            None => Err(NOT_ALLOWED),
                        },
                    }
                }
            };
            let owners = places.iter().flatten();
            let mut owners: Vec<_> = owners
                .map(|(p, _)| (p.part.document, p.part.object))
                .collect();
            owners.sort_unstable();
            owners.dedup();
            let problem = made.as_ref().err().copied();
            let (kind, parts) = made.unwrap_or((BackKind::Pins, Vec::new()));
            found.push(Found {
                change: BackChange {
                    kind,
                    designator: name.to_owned(),
                    from: pads(|e| e.0),
                    to: pads(|e| e.1),
                    parts,
                    problem,
                    settles: exchange.iter().map(|e| left[e.0].change).collect(),
                },
                owners,
            });
        }
        found
    }
}

/// What a part of a component is called.
fn letter(part: i32) -> String {
    let letter = u32::try_from(part + 64).ok().and_then(char::from_u32);
    letter
        .filter(char::is_ascii_uppercase)
        .map_or_else(|| part.to_string(), String::from)
}

pub(crate) fn swaps(netlist: &Netlist, options: &Options, changes: &[Change]) -> Vec<Found> {
    let swaps = Swaps::new(netlist, options);
    let moved = moved(changes).into_iter();
    moved
        .flat_map(|(name, moved)| swaps.of_component(name, &moved))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(pads: &[(&str, &str)]) -> Vec<Vec<(usize, usize)>> {
        let pads = pads.iter().map(|(now, want)| Moved {
            pad: String::new(),
            now: (*now).to_owned(),
            want: (*want).to_owned(),
            change: 0,
        });
        let pads: Vec<_> = pads.collect();
        exchanges(&pads.iter().collect::<Vec<_>>())
    }

    #[test]
    fn only_pads_that_exchange_their_nets_are_swapped() {
        assert_eq!(found(&[("A", "B"), ("B", "A")]), [[(0, 1), (1, 0)]]);
        // One without a net.
        assert_eq!(found(&[("", "B"), ("B", "")]), [[(0, 1), (1, 0)]]);
        // Three in a ring, beside two of their own.
        let ring = [("A", "B"), ("X", "Y"), ("B", "C"), ("C", "A"), ("Y", "X")];
        let rings = [vec![(0, 3), (3, 2), (2, 0)], vec![(1, 4), (4, 1)]];
        assert_eq!(found(&ring), rings);
        // A net that nobody else has is no swap, and doesn't get in the way of one.
        assert!(found(&[("A", "B"), ("C", "A")]).is_empty());
        let mixed = [("Z", "A"), ("A", "B"), ("B", "A")];
        assert_eq!(found(&mixed), [[(1, 2), (2, 1)]]);
    }
}
