//! Streams that name records by their positions, which have to follow when others come or go.

use std::collections::BTreeSet;

use altium_io::{Layout, Records};

use super::{Board, COMPONENT, COMPONENTS, NET_KIND, POLYGON, data, position_after};
use crate::footprint::guid;
use crate::footprint::kind;
use crate::library::Outcomes;

const GUIDS: &str = "PrimitiveGuids";
const PARAMETERS: &str = "PrimitiveParameters";
/// How long an entry in the list of guids is: a kind, a position and the guid.
const ENTRY: usize = 24;

/// What the list of guids calls a kind of record. Regions and 3D bodies aren't in it.
fn number_of(kind: u8) -> Option<u8> {
    match kind {
        kind::ARC..=kind::FILL => Some(kind),
        NET_KIND => Some(8),
        COMPONENT => Some(9),
        POLYGON => Some(10),
        _ => None,
    }
}

impl Board<'_> {
    /// A stream as it is now.
    fn current(&self, storage: &str) -> Option<&Vec<u8>> {
        let path = data(storage);
        let streams = &self.package.contents().streams;
        self.streams.get(&path).or_else(|| streams.get(&path))
    }

    /// Replaces a stream and the count that goes with it.
    fn replace(&mut self, storage: &str, bytes: Vec<u8>, count: usize) {
        let header = (count as u32).to_le_bytes().to_vec();
        self.streams.insert(data(storage), bytes);
        self.streams.insert(format!("/{storage}/Header"), header);
    }

    /// Gives a new record a guid, if the board lists them. The list is in no particular order.
    pub(super) fn add_guid(&mut self, kind: u8, at: usize) {
        if let Some(number) = number_of(kind) {
            self.add_guid_as(number, at);
        }
    }

    /// The same, for a kind that is known by its number in the list.
    pub(super) fn add_guid_as(&mut self, number: u8, at: usize) {
        let path = data(GUIDS);
        // The list is long, and this happens for every new object, so it is only copied once.
        if !self.streams.contains_key(&path) {
            let Some(old) = self.package.contents().streams.get(&path) else {
                return;
            };
            self.streams.insert(path.clone(), old.clone());
        }
        let Some(bytes) = self.streams.get_mut(&path).filter(|b| !b.is_empty()) else {
            return;
        };
        bytes.extend([number, 0, 0, 0]);
        bytes.extend((at as u32).to_le_bytes());
        bytes.extend(guid());
        let count = (bytes.len() / ENTRY) as u32;
        let header = count.to_le_bytes().to_vec();
        self.streams.insert(format!("/{GUIDS}/Header"), header);
    }

    pub(super) fn follow_guids(&mut self, kind: u8, gone: &BTreeSet<usize>) {
        if let Some(number) = number_of(kind) {
            self.follow_guids_as(&|n| n == number, gone);
        }
    }

    /// Renumbers the entries of some kinds, and removes those of records that are gone.
    pub(super) fn follow_guids_as(&mut self, is_one: &dyn Fn(u8) -> bool, gone: &BTreeSet<usize>) {
        let Some(bytes) = self.current(GUIDS) else {
            return;
        };
        let (entries, rest) = bytes.as_chunks::<ENTRY>();
        let mut out = Vec::new();
        for entry in entries {
            let mut entry = *entry;
            if is_one(entry[0]) {
                let at = u32::from_le_bytes([4, 5, 6, 7].map(|i| entry[i])) as usize;
                let Some(at) = position_after(gone, at) else {
                    continue;
                };
                entry[4..8].copy_from_slice(&(at as u32).to_le_bytes());
            }
            out.extend(entry);
        }
        out.extend(rest);
        let count = out.len() / ENTRY;
        self.replace(GUIDS, out, count);
    }

    /// The parameters of components are in groups. Each starts with a record that names the
    /// component by its id, in newer files also by its position, and says how many records follow.
    /// The components themselves are gone already.
    pub(super) fn follow_parameters(&mut self, gone: &BTreeSet<usize>) -> Outcomes<()> {
        let Some(bytes) = self.current(PARAMETERS).filter(|b| !b.is_empty()) else {
            return Ok(());
        };
        let Some(records) = Records::parse(Layout::Blocks, bytes) else {
            return Ok(());
        };
        let components = self.list(COMPONENTS)?.items.iter();
        let ids = components.filter_map(|c| c.params()?.get("UNIQUEID"));
        let ids: BTreeSet<_> = ids.collect();
        let (mut kept, mut groups) = (Vec::new(), 0);
        let mut rest = records.items.into_iter();
        while let Some(mut first) = rest.next() {
            let Some(mut fields) = first.params() else {
                return Ok(());
            };
            let count = fields.get("COUNT").and_then(|c| c.trim().parse().ok());
            let own: Vec<_> = rest.by_ref().take(count.unwrap_or(0)).collect();
            let id = fields.get("ID").unwrap_or_default();
            let at = id.strip_prefix("Component#").and_then(|n| n.parse().ok());
            if let Some(at) = at {
                let Some(now) = position_after(gone, at) else {
                    continue;
                };
                if now != at {
                    fields.set("ID", &format!("Component#{now}"));
                    first.set_params(&fields);
                }
            } else if fields
                .get("PRIMITIVEID")
                .is_some_and(|id| !ids.contains(&id))
            {
                continue;
            }
            groups += 1;
            kept.push(first);
            kept.extend(own);
        }
        let records = Records {
            layout: Layout::Blocks,
            items: kept,
        };
        self.replace(PARAMETERS, records.to_bytes(), groups);
        Ok(())
    }

    /// Lets stored violations follow their rules. Those of rules that are gone or that changed are
    /// removed, because they may not be true any more.
    pub(super) fn follow_rules(
        &mut self,
        gone: &BTreeSet<usize>,
        changed: &BTreeSet<usize>,
    ) -> Outcomes<()> {
        // Marks of violations go when their rule changes. What someone accepted stays accepted.
        let marks = self.violations().into_iter().map(|s| (s, changed));
        let none = BTreeSet::new();
        let waived = self
            .has(super::WAIVED)
            .then(|| (super::WAIVED.to_owned(), &none));
        for (storage, changed) in marks.chain(waived).collect::<Vec<_>>() {
            self.list(&storage)?.items.retain_mut(|record| {
                let Some(mut fields) = record.params() else {
                    return true;
                };
                let rule = fields.get("RULEINDEX").and_then(|n| n.trim().parse().ok());
                let Some(rule) = rule else { return true };
                let now = position_after(gone, rule).filter(|_| !changed.contains(&rule));
                let Some(now) = now else { return false };
                if now != rule {
                    fields.set("RULEINDEX", &now.to_string());
                    record.set_params(&fields);
                }
                true
            });
        }
        Ok(())
    }
}
