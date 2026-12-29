//! Update Schematics: what a board's changes mean for the sheets it was made from.
//!
//! As in Altium, only designators, comments and footprints go this way, and swaps of pins and parts.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Netlist;
use crate::compile::natural;
use crate::pcb::Change;
use crate::project::Options;
use crate::schematic::designator;

/// What changes about a part on a sheet, or about a net label.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartUpdate {
    /// The record of the part, or of the label.
    pub record: u32,
    pub designator: Option<String>,
    pub comment: Option<String>,
    pub footprint: Option<String>,
    /// Which part of the component to show.
    pub part: Option<i32>,
    /// Records of pins, each with the one whose place it takes.
    pub pins: Vec<(u32, u32)>,
    /// The text of a net label.
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackKind {
    Designator,
    Comment,
    Footprint,
    /// Pins change places on their symbol.
    Pins,
    /// Net labels change places.
    Nets,
    /// Parts of a component change places.
    Part,
}

/// A difference that the schematic can take over from the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackChange {
    pub kind: BackKind,
    /// What the part is called on the schematic now. Several names if its sheet repeats.
    pub designator: String,
    pub from: String,
    pub to: String,
    /// What to change on which sheets. A part can be on several.
    pub parts: Vec<(PathBuf, PartUpdate)>,
    /// Why it can't be made.
    pub problem: Option<&'static str>,
    /// Which of the board's changes this makes needless.
    pub settles: Vec<usize>,
}

/// A change for one component of the board, and the parts it is about, by document and object.
pub(crate) struct Found {
    pub change: BackChange,
    pub owners: Vec<(usize, u32)>,
}

const REPEATED: &str =
    "The sheet of this part repeats, and its other channels differ from this one";
const NO_BASE: &str = "The name doesn't fit how the project names parts in channels";
const NOT_FOUND: &str = "The part isn't on any sheet that can be changed";
const NO_NAME: &str = "The board has no text for this";

/// Turns what would update a board into what would update the schematic instead.
pub fn back_changes(netlist: &Netlist, options: &Options, changes: &[Change]) -> Vec<BackChange> {
    // What parts of the board are called on the schematic, where that differs.
    let renamed = changes.iter().filter_map(|c| match c {
        Change::Designator { target, to } => Some((target.component, to.as_str())),
        _ => None,
    });
    let renamed: BTreeMap<usize, &str> = renamed.collect();
    let change = |(index, change): (usize, &Change)| {
        let (kind, target, from, to) = match change {
            Change::Designator { target, to } => {
                let old = target.designator.clone();
                (BackKind::Designator, target, to.clone(), old)
            }
            Change::Comment { target, from, to } => {
                (BackKind::Comment, target, to.clone(), from.clone())
            }
            Change::Footprint {
                target, from, to, ..
            } => (BackKind::Footprint, target, to.clone(), from.clone()),
            _ => return None,
        };
        let name = renamed.get(&target.component);
        let name = name.map_or(target.designator.as_str(), |n| n);
        let own = netlist.parts.iter();
        let own = own.filter(|p| p.designator.eq_ignore_ascii_case(name));
        let (mut parts, mut owners) = (Vec::new(), Vec::new());
        let mut problem = to.trim().is_empty().then_some(NO_NAME);
        for part in own {
            let instance = &netlist.sheets[part.sheet];
            let (path, file) = &netlist.documents[instance.document];
            let sheet = file.pages.first().and_then(|p| p.content.sheet());
            let component = sheet.and_then(|s| s.component(part.object));
            let record = component.and_then(|c| u32::try_from(c.source_index?).ok());
            let (Some(component), Some(record)) = (component, record) else {
                continue;
            };
            let mut update = PartUpdate {
                record,
                ..PartUpdate::default()
            };
            match kind {
                // The project gives parts in a channel other names than their sheet does.
                BackKind::Designator => {
                    let (before, after) = &instance.around;
                    let base = |name: &str| {
                        let rest = name.strip_prefix(&**before)?.strip_suffix(&**after)?;
                        (!rest.is_empty()).then(|| rest.to_owned())
                    };
                    let is_known = base(&part.designator)
                        .is_some_and(|b| b.eq_ignore_ascii_case(designator(component)));
                    update.designator = base(&to).filter(|_| is_known);
                    if update.designator.is_none() {
                        problem = problem.or(Some(NO_BASE));
                    }
                }
                BackKind::Comment => update.comment = Some(to.clone()),
                _ => update.footprint = Some(to.clone()),
            }
            parts.push((path.clone(), update));
            owners.push((instance.document, part.object));
        }
        if parts.is_empty() {
            problem = Some(NOT_FOUND);
        }
        let change = BackChange {
            kind,
            designator: name.to_owned(),
            from,
            to,
            parts,
            problem,
            settles: vec![index],
        };
        Some(Found { change, owners })
    };
    let mut found: Vec<_> = changes.iter().enumerate().filter_map(change).collect();
    found.extend(crate::swap::swaps(netlist, options, changes));
    found.sort_by_key(|f| (f.change.kind, natural(&f.change.designator)));
    let mut found = for_all_channels(netlist, found);
    found.sort_by_key(|c| (c.kind, natural(&c.designator)));
    found
}

/// Puts the same change in several channels together, because their sheet is one file. What only
/// some of the channels have can't be made there.
fn for_all_channels(netlist: &Netlist, found: Vec<Found>) -> Vec<BackChange> {
    let mut uses: BTreeMap<(usize, u32), usize> = BTreeMap::new();
    for part in &netlist.parts {
        let document = netlist.sheets[part.sheet].document;
        *uses.entry((document, part.object)).or_default() += 1;
    }
    // With how many channels have it.
    let mut out: Vec<(Found, usize)> = Vec::new();
    for own in found {
        let repeats = own
            .owners
            .iter()
            .any(|o| uses.get(o).is_some_and(|n| *n > 1));
        let same = out.iter_mut().find(|(other, _)| {
            let (a, b) = (&other.change, &own.change);
            repeats && a.kind == b.kind && a.parts == b.parts && a.problem == b.problem
        });
        let Some((other, count)) = same.filter(|_| own.change.problem.is_none()) else {
            out.push((own, 1));
            continue;
        };
        *count += 1;
        let (all, own) = (&mut other.change, own.change);
        all.designator = format!("{}, {}", all.designator, own.designator);
        if all.kind == BackKind::Designator {
            all.from = format!("{}, {}", all.from, own.from);
            all.to = format!("{}, {}", all.to, own.to);
        }
        all.settles.extend(own.settles);
    }
    let checked = out
        .into_iter()
        .map(|(Found { mut change, owners }, count)| {
            let is_whole = owners.iter().all(|o| uses.get(o) == Some(&count));
            if !is_whole {
                change.problem = change.problem.or(Some(REPEATED));
            }
            change
        });
    checked.collect()
}
