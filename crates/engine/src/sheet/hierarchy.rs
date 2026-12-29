//! A sheet symbol from the ports of a sheet, and a sheet from the entries of a symbol.

use altium_io::Params;
use serde::{Deserialize, Serialize};

use super::{Group, Sheet, kind, links, new};
use crate::edit::{Fault, FieldValue};
use crate::library::Outcomes;
use crate::symbol::{Item, ItemKind, NewItem, fields, raw, unique_id};

/// What connects a sheet with the one above it: a port, or the entry of its symbol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetPort {
    pub name: String,
    /// Altium's number: unspecified, output, input or bidirectional.
    pub io: i32,
    /// The type of the harness, if it is one.
    pub harness: Option<String>,
}

/// A sheet symbol with its entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetSymbol {
    /// As written on the symbol.
    pub file: String,
    pub name: String,
    pub entries: Vec<SheetPort>,
}

const OUTPUT: i32 = 1;
/// How wide a letter is, more or less, in mils.
const LETTER: f64 = 60.0;

fn port_of(params: &Params) -> Option<SheetPort> {
    let harness = params.get("HarnessType").filter(|h| !h.trim().is_empty());
    Some(SheetPort {
        name: params.get("Name").filter(|n| !n.trim().is_empty())?,
        io: fields::int(params, "IOType"),
        harness,
    })
}

/// Each name once, sorted as people do.
fn distinct(ports: impl Iterator<Item = SheetPort>) -> Vec<SheetPort> {
    let mut all: Vec<SheetPort> = Vec::new();
    for port in ports {
        let same = all
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&port.name));
        match same {
            // If two say different things, nobody knows.
            Some(same) if same.io != port.io => same.io = 0,
            Some(_) => {}
            None => all.push(port),
        }
    }
    all.sort_by_cached_key(|p| crate::compile::natural(&p.name));
    all
}

/// Outputs go to the right, as Altium does, and all others to the left.
fn sides(ports: &[SheetPort]) -> [Vec<&SheetPort>; 2] {
    let (right, left) = ports.iter().partition(|p| p.io == OUTPUT);
    [left, right]
}

fn letters(ports: &[&SheetPort]) -> f64 {
    let all = ports.iter().map(|p| p.name.chars().count());
    all.max().unwrap_or(0) as f64
}

/// A symbol with its upper left corner at the origin.
pub(crate) fn symbol(file: &str, name: &str, ports: &[SheetPort]) -> Outcomes<Group> {
    if file.trim().is_empty() {
        return Err(Fault::NoName);
    }
    let sides = sides(ports);
    let rows = sides[0].len().max(sides[1].len()).max(2);
    let width = (letters(&sides[0]) + letters(&sides[1])) * LETTER + 500.0;
    let width = ((width / 100.0).ceil() * 100.0).max(1000.0);
    let item = NewItem {
        kind: ItemKind::SheetSymbol,
        points: vec![[0.0, 0.0], [width, -(rows as f64 + 1.0) * 100.0]],
        motions: Vec::new(),
        fields: Vec::new(),
    };
    let mut group = new::build(&item)?;
    for item in &mut group {
        match item.kind() {
            kind::SHEET_NAME => item.change(|p| fields::set(p, "Text", name)),
            kind::SHEET_FILE => item.change(|p| fields::set(p, "Text", file)),
            _ => {}
        }
    }
    for (side, ports) in sides.iter().enumerate() {
        for (row, port) in ports.iter().enumerate() {
            let mut p = Params::parse(
                b"|RECORD=16|OwnerIndex=0|IndexInSheet=1|OwnerPartId=-1|DistanceFromTop=1|Color=128\
                  |AreaColor=8454143|TextColor=128|TextFontID=1|TextStyle=Full|Name=Entry\
                  |UniqueID=AAAAAAAA|Style=3|ArrowKind=Block & Triangle\0",
            );
            fields::set_int(&mut p, "Side", side as i32);
            fields::set_int(&mut p, "DistanceFromTop", row as i32 + 1);
            fields::set(&mut p, "Name", &port.name);
            fields::set_int(&mut p, "IOType", port.io);
            if let Some(harness) = &port.harness {
                fields::set(&mut p, "HarnessType", harness);
            }
            fields::set(&mut p, "UniqueID", &unique_id());
            group.push(Item::text(&p));
        }
    }
    debug_assert_eq!(links::ENTRY_STEP, raw(100.0));
    Ok(group)
}

/// Ports for a sheet that is empty: outputs on the right, and all others on the left.
pub(crate) fn ports(ports: &[SheetPort]) -> Outcomes<Vec<Group>> {
    const TOP: f64 = 6900.0;
    const STEP: f64 = 200.0;
    const ROWS: usize = 28;
    let mut groups = Vec::new();
    for (side, ports) in sides(ports).iter().enumerate() {
        let width = ((letters(ports) * LETTER + 200.0) / 100.0).ceil() * 100.0;
        for (i, port) in ports.iter().enumerate() {
            let along = (i / ROWS) as f64 * (width + 1000.0);
            let left = if side == 0 {
                500.0 + along
            } else {
                10_900.0 - along - width
            };
            let y = TOP - (i % ROWS) as f64 * STEP;
            let text =
                |key: &str, value: &str| (key.to_owned(), FieldValue::Text(value.to_owned()));
            let mut own = vec![
                text("Name", &port.name),
                ("IOType".to_owned(), FieldValue::Choice(port.io)),
            ];
            own.extend(port.harness.iter().map(|h| text("HarnessType", h)));
            groups.push(new::build(&NewItem {
                kind: ItemKind::Port,
                points: vec![[left, y], [left + width, y]],
                motions: Vec::new(),
                fields: own,
            })?);
        }
    }
    Ok(groups)
}

impl Sheet {
    /// What the sheet has for the one above it.
    pub fn ports(&self) -> Vec<SheetPort> {
        let all = self.items.iter().filter(|i| i.kind() == kind::PORT);
        distinct(all.filter_map(|i| port_of(&i.params()?)))
    }

    /// The symbol that a record is, or belongs to.
    pub fn sheet_symbol(&self, record: usize) -> Option<SheetSymbol> {
        let mut at = record;
        while self.items.get(at)?.kind() != kind::SHEET_SYMBOL {
            at = self.owner(at)?;
        }
        let own = &self.items[self.group(at)];
        let text = |wanted: i32| {
            let item = own.iter().find(|i| i.kind() == wanted)?;
            item.params()?.get("Text")
        };
        let entries = own.iter().filter(|i| i.kind() == kind::SHEET_ENTRY);
        Some(SheetSymbol {
            file: text(kind::SHEET_FILE).unwrap_or_default(),
            name: text(kind::SHEET_NAME).unwrap_or_default(),
            entries: distinct(entries.filter_map(|i| port_of(&i.params()?))),
        })
    }
}
