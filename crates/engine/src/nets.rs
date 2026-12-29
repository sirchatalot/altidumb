//! Works out which objects on a sheet are connected.

use std::collections::{BTreeMap, HashMap};

use altium::enums::PinOrientation;
use altium::render::SchItem;
use altium::sch::{Document, Pin};
use altium::{Coord, CoordPoint};

use crate::{Net, Object};

type At = (i32, i32);

/// How strongly an object names its net. The first wins.
///
/// These are the defaults of Altium's project options. Labels beat power ports, and ports don't
/// name nets at all: one of the net's pins does instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Strength {
    NetLabel,
    PowerPort,
    SheetEntry,
    Pin,
    Port,
}

/// Something with electrical contact points.
pub(crate) struct Contact {
    pub object: u32,
    pub points: Vec<At>,
    /// Whether the points form a line that others can touch anywhere, as for a wire.
    pub line: bool,
    /// Objects in the same scope connect if their names match.
    name: Option<(Strength, String)>,
}

/// Groups that can be merged.
#[derive(Default)]
pub(crate) struct Groups(pub Vec<usize>);

impl Groups {
    pub fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    pub fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

pub(crate) fn key(at: CoordPoint) -> At {
    (at.x.to_raw(), at.y.to_raw())
}

/// Where a wire attaches to a pin.
pub(crate) fn pin_end(pin: &Pin) -> CoordPoint {
    let CoordPoint { x, y } = pin.location;
    match pin.orientation {
        PinOrientation::Right => CoordPoint::new(x + pin.length, y),
        PinOrientation::Left => CoordPoint::new(x - pin.length, y),
        PinOrientation::Up => CoordPoint::new(x, y + pin.length),
        PinOrientation::Down => CoordPoint::new(x, y - pin.length),
    }
}

/// Coordinates with a fraction can be off by a rounding step, so allow 1/10 mil.
const SLACK: i64 = 1_000;

pub(crate) fn touches(at: At, from: At, to: At) -> bool {
    let (px, py) = (i64::from(at.0), i64::from(at.1));
    let (ax, ay) = (i64::from(from.0), i64::from(from.1));
    let (bx, by) = (i64::from(to.0), i64::from(to.1));
    let outside = |p: i64, a: i64, b: i64| p < a.min(b) - SLACK || p > a.max(b) + SLACK;
    if outside(px, ax, bx) || outside(py, ay, by) {
        return false;
    }
    let (dx, dy) = ((bx - ax) as f64, (by - ay) as f64);
    let length = dx.hypot(dy);
    length < 1.0 || (dx * (py - ay) as f64 - dy * (px - ax) as f64).abs() / length <= SLACK as f64
}

/// Finds the contacts of a sheet. `number` gives each kind of item its object number.
pub(crate) fn contacts(
    document: &Document,
    mut number: impl FnMut(SchItem) -> u32,
) -> Vec<Contact> {
    let mut contacts = Vec::new();
    let mut add = |item: SchItem, points: Vec<At>, line: bool, name: Option<(Strength, &str)>| {
        let object = number(item);
        let name = name
            .filter(|(_, n)| !n.is_empty())
            .map(|(s, n)| (s, n.to_owned()));
        contacts.push(Contact {
            object,
            points,
            line,
            name,
        });
    };
    for (i, wire) in document.wires.iter().enumerate() {
        add(
            SchItem::Wire(i),
            wire.vertices.iter().map(|v| key(*v)).collect(),
            true,
            None,
        );
    }
    for (i, junction) in document.junctions.iter().enumerate() {
        add(
            SchItem::Junction(i),
            vec![key(junction.location)],
            false,
            None,
        );
    }
    for (i, label) in document.net_labels.iter().enumerate() {
        let name = Some((Strength::NetLabel, label.text.as_str()));
        add(SchItem::NetLabel(i), vec![key(label.location)], false, name);
    }
    for (i, port) in document.power_objects.iter().enumerate() {
        let name = Some((Strength::PowerPort, port.text.as_str()));
        add(
            SchItem::PowerObject(i),
            vec![key(port.location)],
            false,
            name,
        );
    }
    for (i, port) in document.ports.iter().enumerate() {
        if port.harness_type.as_deref().is_some_and(|h| !h.is_empty()) {
            continue;
        }
        let CoordPoint { x, y } = port.location;
        let far = if port.style >= 4 {
            CoordPoint::new(x, y + port.width)
        } else {
            CoordPoint::new(x + port.width, y)
        };
        let name = Some((Strength::Port, port.name.as_str()));
        add(
            SchItem::Port(i),
            vec![key(port.location), key(far)],
            false,
            name,
        );
    }
    for (i, symbol) in document.sheet_symbols.iter().enumerate() {
        for (j, entry) in symbol.entries.iter().enumerate() {
            if entry.harness_type.as_deref().is_some_and(|h| !h.is_empty()) {
                continue;
            }
            let at = entry_point(symbol.location, symbol.x_size, symbol.y_size, entry);
            // Entries only name their own net: another symbol may have one by the same name.
            let name = Some((Strength::SheetEntry, entry.name.as_str()));
            add(SchItem::SheetEntry(i, j), vec![key(at)], false, name);
        }
    }
    for (i, component) in document.components.iter().enumerate() {
        let designator = crate::schematic::designator(component);
        for (j, pin) in component.pins.iter().enumerate() {
            if !component.shows(&pin.common) {
                continue;
            }
            let number = pin.designator.as_deref().unwrap_or_default();
            let hidden = pin
                .hidden_net_name
                .as_deref()
                .filter(|n| pin.is_hidden && !n.is_empty());
            let own = format!("Net{designator}_{number}");
            let name = match hidden {
                Some(net) => (Strength::PowerPort, net),
                None => (Strength::Pin, own.as_str()),
            };
            add(
                SchItem::Pin(i, j),
                vec![key(pin_end(pin))],
                false,
                Some(name),
            );
        }
    }
    contacts
}

pub(crate) fn entry_point(
    corner: CoordPoint,
    width: Coord,
    height: Coord,
    entry: &altium::sch::SheetEntry,
) -> CoordPoint {
    let (x, y, along) = (corner.x, corner.y, entry.distance_from_top);
    match entry.side {
        1 => CoordPoint::new(x + width, y - along),
        2 => CoordPoint::new(x + along, y),
        3 => CoordPoint::new(x + along, y - height),
        _ => CoordPoint::new(x, y - along),
    }
}

/// Groups contacts that touch.
fn touching(contacts: &[Contact]) -> Groups {
    let mut groups = Groups((0..contacts.len()).collect());

    // Anything touching a line connects to it. For two lines that means an end of one lies on the
    // other: lines that merely cross stay apart unless a junction touches both.
    let lines: Vec<_> = (0..contacts.len()).filter(|&i| contacts[i].line).collect();
    for (i, contact) in contacts.iter().enumerate() {
        let ends = match (&contact.points[..], contact.line) {
            ([first, .., last], true) => vec![*first, *last],
            (points, _) => points.to_vec(),
        };
        for &line in lines.iter().filter(|&&line| line != i) {
            let segments = contacts[line].points.windows(2);
            if segments
                .into_iter()
                .any(|s| ends.iter().any(|&end| touches(end, s[0], s[1])))
            {
                groups.join(i, line);
            }
        }
    }
    // Anything else connects by sharing a point.
    let mut at: HashMap<At, usize> = HashMap::new();
    for (i, contact) in contacts.iter().enumerate().filter(|(_, c)| !c.line) {
        for &point in &contact.points {
            groups.join(*at.entry(point).or_insert(i), i);
        }
    }
    groups
}

/// The objects that are connected by touching alone, without what shares a name.
pub(crate) fn pieces(contacts: &[Contact]) -> Vec<Vec<u32>> {
    let mut groups = touching(contacts);
    let mut pieces: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for (i, contact) in contacts.iter().enumerate() {
        pieces
            .entry(groups.root(i))
            .or_default()
            .push(contact.object);
    }
    pieces.into_values().collect()
}

/// Connects contacts that touch or share a name, and records the nets in `objects`.
pub(crate) fn connect(contacts: &[Contact], objects: &mut [Object]) -> Vec<Net> {
    let mut groups = touching(contacts);
    // Labels and power ports connect by name, and so do ports.
    let mut names: HashMap<(bool, String), usize> = HashMap::new();
    for (i, contact) in contacts.iter().enumerate() {
        let Some((strength, name)) = &contact.name else {
            continue;
        };
        let port = match strength {
            Strength::PowerPort | Strength::NetLabel => false,
            Strength::Port => true,
            Strength::SheetEntry | Strength::Pin => continue,
        };
        groups.join(*names.entry((port, name.to_uppercase())).or_insert(i), i);
    }

    let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..contacts.len() {
        members.entry(groups.root(i)).or_default().push(i);
    }
    let mut nets = Vec::new();
    for group in members.into_values() {
        let names = group.iter().filter_map(|&i| contacts[i].name.as_ref());
        let Some((_, name)) = names.min() else {
            continue;
        };
        let index = nets.len() as u32;
        let mut parts: Vec<_> = group.iter().map(|&i| contacts[i].object).collect();
        parts.dedup();
        for &object in &parts {
            objects[object as usize].net = Some(index);
        }
        nets.push(Net {
            name: name.clone(),
            objects: parts,
            color: Default::default(),
        });
    }
    nets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contact(object: u32, points: &[At], line: bool, name: Option<&str>) -> Contact {
        let points = points
            .iter()
            .map(|p| (p.0 * 1_000_000, p.1 * 1_000_000))
            .collect();
        let name = name.map(|n| (Strength::NetLabel, n.to_owned()));
        Contact {
            object,
            points,
            line,
            name,
        }
    }

    fn nets(contacts: &[Contact]) -> Vec<(String, Vec<u32>)> {
        let mut objects = vec![Object::default(); contacts.len()];
        connect(contacts, &mut objects)
            .into_iter()
            .map(|n| (n.name, n.objects))
            .collect()
    }

    #[test]
    fn crossing_wires_connect_only_with_a_junction() {
        let across = contact(0, &[(0, 5), (10, 5)], true, Some("A"));
        let up = contact(1, &[(5, 0), (5, 10)], true, Some("B"));
        let apart = nets(&[across, up]);
        assert_eq!(
            apart,
            [("A".to_owned(), vec![0]), ("B".to_owned(), vec![1])]
        );

        let joined = nets(&[
            contact(0, &[(0, 5), (10, 5)], true, Some("A")),
            contact(1, &[(5, 0), (5, 10)], true, None),
            contact(2, &[(5, 5)], false, None),
        ]);
        assert_eq!(joined, [("A".to_owned(), vec![0, 1, 2])]);
    }

    #[test]
    fn a_wire_ending_on_another_connects() {
        let found = nets(&[
            contact(0, &[(0, 5), (10, 5)], true, Some("A")),
            contact(1, &[(5, 5), (5, 10)], true, None),
        ]);
        assert_eq!(found, [("A".to_owned(), vec![0, 1])]);
    }

    #[test]
    fn equal_names_connect_without_a_wire() {
        let found = nets(&[
            contact(0, &[(0, 0), (1, 0)], true, None),
            contact(1, &[(1, 0)], false, Some("VCC")),
            contact(2, &[(9, 9)], false, Some("vcc")),
        ]);
        assert_eq!(found, [("VCC".to_owned(), vec![0, 1, 2])]);
    }
}
