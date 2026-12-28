//! Update Schematics: what a board's changes mean for the sheets it was made from.
//!
//! As in Altium, only designators, comments and footprints go this way.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Netlist;
use crate::pcb::Change;
use crate::schematic::designator;

/// New texts for a part on a sheet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartUpdate {
    /// The record of the part.
    pub record: u32,
    pub designator: Option<String>,
    pub comment: Option<String>,
    pub footprint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PartText {
    Designator,
    Comment,
    Footprint,
}

/// A difference that the schematic can take over from the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackChange {
    pub kind: PartText,
    /// What the part is called on the schematic now.
    pub designator: String,
    pub from: String,
    pub to: String,
    /// What to change on which sheets. A part can be on several.
    pub parts: Vec<(PathBuf, PartUpdate)>,
    /// Why it can't be made.
    pub problem: Option<&'static str>,
}

const REPEATED: &str = "The sheet of this part is used more than once";
const NOT_FOUND: &str = "The part isn't on any sheet that can be changed";
const NO_NAME: &str = "The board has no text for this";

/// Turns what would update a board into what would update the schematic instead.
pub fn back_changes(netlist: &Netlist, changes: &[Change]) -> Vec<BackChange> {
    // What parts of the board are called on the schematic, where that differs.
    let renamed: HashMap<usize, &str> = changes
        .iter()
        .filter_map(|c| match c {
            Change::Designator { target, to } => Some((target.component, to.as_str())),
            _ => None,
        })
        .collect();
    // How often each part of a sheet is there: more than once if the sheet repeats.
    let mut uses: BTreeMap<(usize, u32), usize> = BTreeMap::new();
    for part in &netlist.parts {
        let document = netlist.sheets[part.sheet].document;
        *uses.entry((document, part.object)).or_default() += 1;
    }
    let change = |change: &Change| {
        let (kind, target, from, to) = match change {
            Change::Designator { target, to } => (
                PartText::Designator,
                target,
                to.clone(),
                target.designator.clone(),
            ),
            Change::Comment { target, from, to } => {
                (PartText::Comment, target, to.clone(), from.clone())
            }
            Change::Footprint {
                target, from, to, ..
            } => (PartText::Footprint, target, to.clone(), from.clone()),
            _ => return None,
        };
        let name = renamed.get(&target.component);
        let name = name.map_or(target.designator.as_str(), |n| n);
        let own = netlist.parts.iter();
        let own = own.filter(|p| p.designator.eq_ignore_ascii_case(name));
        let mut parts = Vec::new();
        let mut problem = to.trim().is_empty().then_some(NO_NAME);
        for part in own {
            let document = netlist.sheets[part.sheet].document;
            let (path, file) = &netlist.documents[document];
            let sheet = file.pages.first().and_then(|p| p.content.sheet());
            let component = sheet.and_then(|s| s.component(part.object));
            let record = component.and_then(|c| u32::try_from(c.source_index?).ok());
            let (Some(component), Some(record)) = (component, record) else {
                continue;
            };
            if uses[&(document, part.object)] > 1 {
                problem = Some(REPEATED);
            }
            let text = Some(to.clone());
            let mut update = PartUpdate {
                record,
                ..PartUpdate::default()
            };
            match kind {
                // The project may give parts of a channel other names than their sheet does.
                PartText::Designator if !designator(component).eq_ignore_ascii_case(name) => {
                    problem = Some(REPEATED);
                }
                PartText::Designator => update.designator = text,
                PartText::Comment => update.comment = text,
                PartText::Footprint => update.footprint = text,
            }
            parts.push((path.clone(), update));
        }
        if parts.is_empty() {
            problem = Some(NOT_FOUND);
        }
        Some(BackChange {
            kind,
            designator: name.to_owned(),
            from,
            to,
            parts,
            problem,
        })
    };
    let mut found: Vec<_> = changes.iter().filter_map(change).collect();
    found.sort_by_key(|c| (c.kind, crate::compile::natural(&c.designator)));
    found
}
