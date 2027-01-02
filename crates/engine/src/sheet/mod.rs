//! A schematic sheet as its records, which is what editing changes.
//!
//! Records are in order: each comes after its owner and before its owner's next sibling. They name
//! their owner by position. Positions of everything on a sheet are absolute, so moving a part
//! moves everything it owns.

mod around;
mod cut;
mod held;
pub(crate) mod hierarchy;
mod library;
mod links;
mod new;
mod part;
pub(crate) mod pictures;
mod replace;
pub(crate) mod smart;
mod values;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use altium_io::{Layout, Package, Params, Record, Records};

pub(crate) use held::{Before, Crossings};
pub use hierarchy::{SheetPort, SheetSymbol};
use links::set_path;
pub(crate) use links::{Ties, useful_wires};
pub(crate) use new::build;
pub(crate) use new::{new_sheet, set_field, set_parameter};
pub(crate) use part::{LibraryPart, apply_part_fields, font_in, from_library, pin_id, pin_record};
pub use pictures::Picture;
pub use replace::{Identifiers, Replaced, Replacement};
pub use values::{PartRow, PartValue};

use crate::edit::{Fault, FieldValue};
use crate::handles::At;
use crate::library::Outcomes;
use crate::symbol::{Item, Motion, fields, moved_place, pin, unique_id};

pub(crate) const STREAM: &str = "/FileHeader";
/// Harnesses are kept apart. They name each other only, by their positions there.
pub(crate) const HARNESSES: &str = "/Additional";
/// Marks the position of a harness among those on a page, where both lists have numbers of their own.
pub(crate) const HARNESS: u32 = 1 << 30;
/// Says that an owner is in the list of harnesses.
const IN_HARNESSES: &str = "OwnerIndexAdditionalList";

/// Kinds of record on sheets, besides those that symbols have.
pub(crate) mod kind {
    pub const COMPONENT: i32 = 1;
    pub const PIN: i32 = 2;
    pub const SHEET_SYMBOL: i32 = 15;
    pub const SHEET_ENTRY: i32 = 16;
    pub const POWER: i32 = 17;
    pub const PORT: i32 = 18;
    pub const NO_ERC: i32 = 22;
    pub const NET_LABEL: i32 = 25;
    pub const BUS: i32 = 26;
    pub const WIRE: i32 = 27;
    pub const JUNCTION: i32 = 29;
    pub const SETTINGS: i32 = 31;
    pub const SHEET_NAME: i32 = 32;
    pub const SHEET_FILE: i32 = 33;
    pub const DESIGNATOR: i32 = 34;
    pub const BUS_ENTRY: i32 = 37;
    pub const PARAMETER: i32 = 41;
    pub const PARAMETER_SET: i32 = 43;
    pub const HARNESS_CONNECTOR: i32 = 215;
    pub const HARNESS_ENTRY: i32 = 216;
    pub const HARNESS_TYPE: i32 = 217;
    pub const SIGNAL_HARNESS: i32 = 218;
}

/// Whether a record goes into the second stream, which has blankets as well.
fn is_harness(item: &Item) -> bool {
    const BLANKET: i32 = 225;
    (kind::HARNESS_CONNECTOR..=kind::SIGNAL_HARNESS).contains(&item.kind())
        || item.kind() == BLANKET
}

/// Records that belong together. The first owns the others, directly or not, and owners are
/// positions in the group.
pub(crate) type Group = Vec<Item>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sheet {
    header: Record,
    /// The sheet's settings come first, and harnesses last. Owners are positions here.
    pub items: Vec<Item>,
    /// How many of them aren't harnesses.
    own: usize,
    /// The stream of the harnesses as it was, and its header.
    harnesses: Vec<u8>,
    harness_header: Record,
}

/// Whether the record is one of the dots that Altium adds itself where wires meet.
fn is_automatic_junction(item: &Item) -> bool {
    let params = item.params();
    params.is_some_and(|p| {
        fields::int(&p, "RECORD") == kind::JUNCTION && fields::int(&p, "IndexInSheet") == -1
    })
}

fn owner_of(item: &Item) -> Option<usize> {
    let params = item.params()?;
    params.get("OwnerIndex")?.trim().parse().ok()
}

impl Sheet {
    pub fn load(package: &Package) -> Outcomes<Self> {
        let records = package.records(STREAM).ok_or(Fault::Unreadable)?;
        let mut records = records.items.into_iter();
        let header = records.next().ok_or(Fault::Unreadable)?;
        let items: Vec<_> = records.map(Item::from_record).collect();
        let own = items.len();
        let bytes = package.contents().streams.get(HARNESSES);
        let harnesses = bytes.and_then(|b| Records::parse(Layout::Blocks, b));
        let mut harnesses = harnesses.map(|r| r.items).unwrap_or_default().into_iter();
        let new_header = || Record::from_params(&Params::parse(HARNESS_HEADER.as_bytes()));
        let harness_header = harnesses.next().unwrap_or_else(new_header);
        let mut items = items;
        for record in harnesses {
            let mut item = Item::from_record(record);
            let owner = item.params().filter(|p| fields::flag(p, IN_HARNESSES));
            if let Some(owner) = owner.map(|p| fields::int(&p, "OwnerIndex")) {
                let owner = usize::try_from(owner).map_err(|_| Fault::Unreadable)?;
                set_owner(&mut item, own + owner);
            }
            items.push(item);
        }
        // Editing relies on every record being text, and on where owners are.
        let sheet = Self {
            own,
            harnesses: bytes.cloned().unwrap_or_default(),
            harness_header,
            header,
            items,
        };
        let known = sheet.items.iter().enumerate().all(|(i, item)| {
            item.params().is_some() && owner_of(item).is_none_or(|owner| owner < i)
        });
        let settings = sheet.items.first().map(Item::kind) == Some(kind::SETTINGS);
        (known && settings)
            .then_some(sheet)
            .ok_or(Fault::Unreadable)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut header = self.header.clone();
        if let Some(mut params) = header.params() {
            // The header itself doesn't count.
            fields::set(&mut params, "Weight", &self.own.to_string());
            header.set_params(&params);
        }
        let items = self.items[..self.own].iter().map(|i| i.record.clone());
        Records {
            layout: Layout::Blocks,
            items: std::iter::once(header).chain(items).collect(),
        }
        .to_bytes()
    }

    /// The stream of the harnesses, if they aren't as they were.
    pub fn harnesses_to_bytes(&self) -> Option<Vec<u8>> {
        let harnesses = self.items[self.own..].iter();
        let items: Vec<Record> = harnesses
            .map(|item| {
                let mut item = item.clone();
                if let Some(owner) = owner_of(&item) {
                    // The first is left out, like all zeros.
                    let owner = owner.saturating_sub(self.own) as i32;
                    item.change(|p| fields::set_int(p, "OwnerIndex", owner));
                }
                item.record
            })
            .collect();
        let bytes = |header: &Record| {
            Records {
                layout: Layout::Blocks,
                items: std::iter::once(header).chain(&items).cloned().collect(),
            }
            .to_bytes()
        };
        if items.is_empty() && self.harnesses.is_empty()
            || bytes(&self.harness_header) == self.harnesses
        {
            return None;
        }
        let mut header = self.harness_header.clone();
        if let Some(mut params) = header.params() {
            fields::set(&mut params, "Weight", &items.len().to_string());
            header.set_params(&params);
        }
        Some(bytes(&header))
    }

    /// Where something is that has a number on the page, and the other way around.
    pub fn place_of(&self, record: u32) -> usize {
        match record & HARNESS {
            0 => record as usize,
            _ => self.own + (record & !HARNESS) as usize,
        }
    }

    pub fn on_page(&self, record: usize) -> usize {
        match record.checked_sub(self.own) {
            Some(harness) => harness | HARNESS as usize,
            None => record,
        }
    }

    /// The sheet without its harnesses, for what is only about the rest. They come back when the
    /// result is given to `with_harnesses`.
    fn without_harnesses(&mut self) -> Vec<Item> {
        self.items.split_off(self.own)
    }

    fn with_harnesses(&mut self, mut harnesses: Vec<Item>) {
        let now = self.items.len();
        for item in &mut harnesses {
            if let Some(owner) = owner_of(item) {
                set_owner(item, owner - self.own + now);
            }
        }
        self.own = now;
        self.items.append(&mut harnesses);
    }

    pub fn owner(&self, record: usize) -> Option<usize> {
        owner_of(self.items.get(record)?)
    }

    /// A record and everything it owns, directly or not.
    pub fn group(&self, record: usize) -> Range<usize> {
        let mut end = record + 1;
        while self.owner(end).is_some_and(|owner| owner >= record) {
            end += 1;
        }
        record..end
    }

    /// The part a record belongs to, if any.
    pub fn component(&self, record: usize) -> Option<usize> {
        let mut at = Some(record);
        while let Some(record) = at {
            if self.items[record].kind() == kind::COMPONENT {
                return Some(record);
            }
            at = self.owner(record);
        }
        None
    }

    /// The records that moving or deleting some others really is about: pins and drawings of a
    /// part stand for the part, and what is in another's group goes with that.
    pub fn roots(&self, records: &[usize]) -> BTreeSet<usize> {
        let whole = |record: usize| match self.items[record].kind() {
            kind::DESIGNATOR | kind::PARAMETER => record,
            _ => self.component(record).unwrap_or(record),
        };
        let chosen = records.iter().filter(|&&r| r > 0 && r < self.items.len());
        let all: BTreeSet<_> = chosen.map(|&r| whole(r)).collect();
        let inside = |record: usize| {
            let mut owner = self.owner(record);
            std::iter::from_fn(|| {
                let now = owner?;
                owner = self.owner(now);
                Some(now)
            })
            .any(|o| all.contains(&o))
        };
        all.iter().copied().filter(|&r| !inside(r)).collect()
    }

    /// Whether a record is a dot that comes and goes with the wires it is on.
    pub fn follows_wires(&self, record: usize) -> bool {
        is_automatic_junction(&self.items[record])
    }

    /// Whether a record is a text that belongs to something else.
    pub fn is_text(&self, record: usize) -> bool {
        matches!(
            self.items[record].kind(),
            kind::DESIGNATOR
                | kind::PARAMETER
                | kind::SHEET_NAME
                | kind::SHEET_FILE
                | kind::HARNESS_TYPE
        )
    }

    /// Copies records with what they own.
    pub fn copy(&self, records: &[usize]) -> Vec<Group> {
        let roots = self.roots(records).into_iter();
        // Texts of a part mean nothing without it, and dots come back by themselves.
        let whole =
            roots.filter(|&r| self.owner(r).is_none() && !is_automatic_junction(&self.items[r]));
        let groups = whole.map(|root| {
            let mut group: Group = self.items[self.group(root)].to_vec();
            for item in &mut group[1..] {
                if let Some(owner) = owner_of(item) {
                    set_owner(item, owner - root);
                }
            }
            group
        });
        groups.collect()
    }

    /// Adds groups on top of the others and returns their first records.
    pub fn add(&mut self, groups: Vec<Group>) -> Vec<usize> {
        let mut added = Vec::new();
        for mut group in groups {
            let harness = group.first().is_some_and(is_harness);
            let at = match harness {
                true => self.items.len(),
                false => self.next_place(),
            };
            let next = self.next_index();
            for (i, item) in group.iter_mut().enumerate() {
                if i == 0 {
                    item.change(|p| {
                        // -1 marks what has no place in the order.
                        if fields::int(p, "IndexInSheet") != -1 {
                            fields::set_int(p, "IndexInSheet", next);
                        }
                    });
                } else if let Some(owner) = owner_of(item) {
                    set_owner(item, owner + at);
                }
                item.change(|p| {
                    if p.has("UniqueID") {
                        fields::set(p, "UniqueID", &unique_id());
                    }
                });
            }
            let count = group.len();
            if !harness {
                for later in &mut self.items[at..] {
                    if let Some(owner) = owner_of(later).filter(|&o| o >= at) {
                        set_owner(later, owner + count);
                    }
                }
                self.own += count;
                // Harnesses that were added before are further on now.
                added
                    .iter_mut()
                    .filter(|a| **a >= at)
                    .for_each(|a| *a += count);
            }
            self.items.splice(at..at, group);
            added.push(at);
        }
        added
    }

    fn next_index(&self) -> i32 {
        let top = self.items.iter().filter(|i| owner_of(i).is_none());
        let indexes = top.filter_map(|i| Some(fields::int(&i.params()?, "IndexInSheet")));
        indexes.max().unwrap_or(0) + 1
    }

    /// Adds a record at the end of what `owner` owns, before its models.
    pub fn add_child(&mut self, owner: usize, mut item: Item) -> usize {
        let group = self.group(owner);
        let mut models = group.clone().skip(1);
        let at = models.find(|&i| self.items[i].kind() == crate::symbol::kind::MODEL_LIST);
        let at = at.unwrap_or(group.end);
        for later in &mut self.items[at..] {
            if let Some(owner) = owner_of(later).filter(|&o| o >= at) {
                set_owner(later, owner + 1);
            }
        }
        set_owner(&mut item, owner);
        self.own += usize::from(owner < self.own);
        self.items.insert(at, item);
        self.number_children(owner);
        at
    }

    /// Puts something with what it owns in front of all others or behind them, or next to one. What
    /// comes later is drawn over the rest. Returns its new position.
    pub fn restack(&mut self, record: usize, front: bool, of: Option<usize>) -> Outcomes<usize> {
        const TEMPLATE: i32 = 39;
        let root = |record: usize| self.roots(&[record]).into_iter().next();
        let record = root(record).ok_or(Fault::Missing)?;
        let of = of.map(|o| root(o).ok_or(Fault::Missing)).transpose()?;
        // Harnesses are in a list of their own.
        let is_free = |r: usize| (1..self.own).contains(&r) && self.owner(r).is_none();
        if !is_free(record) || of.is_some_and(|o| !is_free(o) || o == record) {
            return Err(Fault::Missing);
        }
        let group = self.group(record);
        let left = |at: usize| {
            if at >= group.end {
                at - group.len()
            } else {
                at
            }
        };
        let dots = self.items[..self.own].iter().rev();
        let dots = dots.take_while(|i| is_automatic_junction(i)).count();
        let to = match (of, front) {
            (Some(of), true) => left(self.group(of).end),
            (Some(of), false) => left(of),
            (None, true) => left(self.own - dots).max(1),
            // The template and its texts stay behind everything.
            (None, false) => match self.items.get(1).map(Item::kind) {
                Some(TEMPLATE) => self.group(1).end,
                _ => 1,
            },
        };
        let place = |old: usize| moved_place(old, group.clone(), to);
        for item in &mut self.items {
            if let Some(owner) = owner_of(item) {
                set_owner(item, place(owner));
            }
        }
        let own: Vec<_> = self.items.drain(group).collect();
        self.items.splice(to..to, own);
        self.number_top(to);
        Ok(to)
    }

    /// Gives what is on the sheet itself its numbers again, in order, if they were before one group
    /// was moved. Not all have one.
    fn number_top(&mut self, moved: usize) {
        let number = |item: &Item| {
            fields::int(
                &item.params().unwrap_or_else(|| Params::parse(b"")),
                "IndexInSheet",
            )
        };
        let has_number = |item: &Item| item.params().is_some_and(|p| p.has("IndexInSheet"));
        let top = (1..self.own).filter(|&i| owner_of(&self.items[i]).is_none());
        let top: Vec<_> = top.filter(|&i| has_number(&self.items[i])).collect();
        let others: Vec<_> = top
            .iter()
            .filter(|&&i| i != moved)
            .map(|&i| number(&self.items[i]))
            .collect();
        if !top.contains(&moved) || !others.is_sorted() {
            return;
        }
        let mut numbers: Vec<_> = top.iter().map(|&i| number(&self.items[i])).collect();
        numbers.sort_unstable();
        for (at, wanted) in top.into_iter().zip(numbers) {
            if number(&self.items[at]) != wanted {
                self.items[at].change(|p| fields::set_int(p, "IndexInSheet", wanted));
            }
        }
    }

    /// Removes records with what they own.
    pub fn remove(&mut self, records: &[usize]) -> Outcomes<()> {
        let roots = self.roots(records);
        let (own, others): (Vec<_>, Vec<_>) = roots
            .into_iter()
            .partition(|&r| self.items[r].is_required());
        if others.is_empty() && !own.is_empty() {
            return Err(Fault::Required);
        }
        let owners: BTreeSet<_> = others.iter().filter_map(|&r| self.owner(r)).collect();
        let gone: BTreeSet<usize> = others.iter().flat_map(|&r| self.group(r)).collect();
        let place = |old: usize| old - gone.range(..old).count();
        let own = place(self.own);
        for (i, item) in self.items.iter_mut().enumerate() {
            if let (Some(owner), false) = (owner_of(item), gone.contains(&i)) {
                set_owner(item, place(owner));
            }
        }
        let mut position = 0;
        self.items.retain(|_| {
            position += 1;
            !gone.contains(&(position - 1))
        });
        self.own = own;
        for owner in owners {
            self.number_children(place(owner));
        }
        Ok(())
    }

    /// Children are numbered in order. Some have -1 instead, and pins have no number.
    fn number_children(&mut self, owner: usize) {
        let group = self.group(owner);
        let children = group.skip(1).filter(|&i| self.owner(i) == Some(owner));
        for (number, child) in children.collect::<Vec<_>>().into_iter().enumerate() {
            let kind = self.items[child].kind();
            self.items[child].change(|p| {
                let numbered = p.has("IndexInSheet") || number == 0 || p.has("IsNotAccesible");
                let models = (44..=48).contains(&kind);
                if kind != kind::PIN && !models && numbered && fields::int(p, "IndexInSheet") != -1
                {
                    fields::set_int(p, "IndexInSheet", number as i32);
                }
            });
        }
    }

    pub fn set_field(&mut self, record: usize, key: &str, value: &FieldValue) -> Outcomes<()> {
        let item = self.items.get_mut(record).ok_or(Fault::Missing)?;
        if let (kind::COMPONENT, "Rotation", FieldValue::Choice(quarters)) =
            (item.kind(), key, value)
        {
            let now = item.params().map_or(0, |p| fields::int(&p, "Orientation"));
            let mirrored = item
                .params()
                .is_some_and(|p| fields::flag(&p, "IsMirrored"));
            let by = if mirrored {
                now - quarters
            } else {
                quarters - now
            };
            let quarters = by.rem_euclid(4) as u8;
            let (x, y) = item.location();
            let around = [f64::from(x) / 10_000.0, f64::from(y) / 10_000.0];
            self.transform(&[record], &[Motion::Turn { quarters, around }], false);
            return Ok(());
        }
        set_field(item, key, value)
    }

    // Moving.

    pub fn transform(&mut self, records: &[usize], motions: &[Motion], keep_wires: bool) {
        let mut roots = self.roots(records);
        // Altium's own dots follow from what they are on.
        roots.retain(|&r| !is_automatic_junction(&self.items[r]));
        let ties = keep_wires.then(|| self.ties(&roots));
        self.apply_transform(&roots, motions, ties);
    }

    /// Precomputes wire attachments for repeated live-drag previews of the same records.
    pub(crate) fn ties_for(&self, records: &[usize]) -> Ties {
        let mut roots = self.roots(records);
        roots.retain(|&r| !is_automatic_junction(&self.items[r]));
        self.ties(&roots)
    }

    /// Applies a transform using precomputed [`Ties`], avoiding recomputing sheet-wide connectivity
    /// on every frame of a live drag.
    pub(crate) fn transform_with_ties(
        &mut self,
        records: &[usize],
        motions: &[Motion],
        ties: Ties,
    ) {
        let mut roots = self.roots(records);
        roots.retain(|&r| !is_automatic_junction(&self.items[r]));
        self.apply_transform(&roots, motions, Some(ties));
    }

    fn apply_transform(&mut self, roots: &BTreeSet<usize>, motions: &[Motion], ties: Option<Ties>) {
        for &root in roots {
            match self.items[root].kind() {
                kind::COMPONENT => self.transform_component(root, motions),
                kind::SHEET_SYMBOL | kind::HARNESS_CONNECTOR => {
                    self.transform_sheet_symbol(root, motions);
                }
                kind::SHEET_ENTRY | kind::HARNESS_ENTRY => self.move_entry(root, motions),
                kind => {
                    let item = &mut self.items[root];
                    motions.iter().for_each(|m| m.apply(item));
                    if matches!(kind, kind::DESIGNATOR | kind::PARAMETER) {
                        // From now on it stays where the user put it.
                        item.change(|p| fields::set(p, "NotAutoPosition", "T"));
                    }
                    // A parameter set's parameters are drawn with it.
                    for i in self.group(root).skip(1) {
                        motions.iter().for_each(|m| m.apply(&mut self.items[i]));
                    }
                }
            }
        }
        if let Some(ties) = ties {
            self.follow(ties, motions);
        }
    }

    /// Extracts a minimal self-contained sheet containing only the sheet header, sheet-level
    /// parameters, and the given page-numbered records (plus their owners and descendants), for
    /// fast live preview rendering without re-rendering the entire schematic.
    pub(crate) fn excerpt(&self, on_page_records: &[usize]) -> (Self, Vec<usize>) {
        let places: Vec<usize> = on_page_records
            .iter()
            .map(|&r| self.place_of(r as u32))
            .filter(|&r| r < self.items.len())
            .collect();
        let mut kept = BTreeSet::new();
        if !self.items.is_empty() {
            kept.insert(0);
        }
        // Keep sheet-level parameters so special strings on dragged parts still resolve.
        for (i, item) in self.items.iter().enumerate().take(self.own).skip(1) {
            if item.kind() == kind::PARAMETER && owner_of(item).is_none_or(|o| o == 0) {
                kept.insert(i);
            }
        }
        for &r in &places {
            let mut cur = Some(r);
            while let Some(idx) = cur {
                kept.insert(idx);
                cur = self.owner(idx);
            }
            for child in self.group(r) {
                kept.insert(child);
            }
        }
        let mut remap = HashMap::with_capacity(kept.len());
        let mut items = Vec::with_capacity(kept.len());
        let mut own = 0;
        for &old in &kept {
            if old < self.own {
                remap.insert(old, items.len());
                items.push(self.items[old].clone());
                own += 1;
            }
        }
        for &old in &kept {
            if old >= self.own {
                remap.insert(old, items.len());
                items.push(self.items[old].clone());
            }
        }
        for item in &mut items {
            if let Some(old_owner) = owner_of(item)
                && let Some(&new_owner) = remap.get(&old_owner)
            {
                set_owner(item, new_owner);
            }
        }
        let sheet = Self {
            header: self.header.clone(),
            items,
            own,
            harnesses: Vec::new(),
            harness_header: self.harness_header.clone(),
        };
        let remapped = places
            .into_iter()
            .filter_map(|old| remap.get(&old).map(|&new| sheet.on_page(new)))
            .collect();
        (sheet, remapped)
    }

    /// Builds a tiny sheet containing only record 0 and the given wire records, returning the
    /// mapping from original record index to index inside the returned sheet.
    pub(crate) fn wire_excerpt(&self, wire_records: &[usize]) -> (Self, HashMap<usize, usize>) {
        let mut items = Vec::with_capacity(1 + wire_records.len());
        let mut slots = HashMap::with_capacity(wire_records.len());
        if !self.items.is_empty() {
            items.push(self.items[0].clone());
        }
        for &r in wire_records {
            if r < self.own {
                slots.insert(r, items.len());
                items.push(self.items[r].clone());
            }
        }
        let own = items.len();
        let sheet = Self {
            header: self.header.clone(),
            items,
            own,
            harnesses: Vec::new(),
            harness_header: self.harness_header.clone(),
        };
        (sheet, slots)
    }

    /// Updates a wire record's path and adds any bridge wires inside a wire excerpt.
    pub(crate) fn apply_wire_paths(
        &mut self,
        slots: &HashMap<usize, usize>,
        updated: &[(usize, Vec<At>)],
        bridge_paths: &[Vec<At>],
    ) {
        for (record, points) in updated {
            if let Some(&slot) = slots.get(record) {
                self.items[slot].change(|p| set_path(p, points));
            }
        }
        let mut bridges = Vec::new();
        for route in bridge_paths {
            bridges.extend(new::wire(route));
        }
        if !bridges.is_empty() {
            self.add(bridges);
        }
    }

    /// Whether a wire excerpt has all of these labels and markers, and can draw them. Parameter sets need what they own.
    pub(crate) fn has_marks(
        &self,
        slots: &HashMap<usize, usize>,
        marks: &[(usize, At, At)],
    ) -> bool {
        let mut marks = marks.iter().map(|(record, ..)| slots.get(record));
        marks.all(|slot| slot.is_some_and(|slot| self.items[*slot].kind() != kind::PARAMETER_SET))
    }

    /// Puts labels and markers inside a wire excerpt where they go.
    pub(crate) fn move_marks(&mut self, slots: &HashMap<usize, usize>, marks: &[(usize, At, At)]) {
        for (record, from, to) in marks {
            if let Some(&slot) = slots.get(record) {
                let by = [to.0 - from.0, to.1 - from.1].map(|v| f64::from(v) / 10_000.0);
                Motion::Move { by }.apply(&mut self.items[slot]);
            }
        }
    }

    pub(crate) fn has_pictures(&self) -> bool {
        const IMAGE: i32 = 30;
        self.items.iter().any(|i| i.kind() == IMAGE)
    }

    /// Where the next record goes that isn't a harness: before the automatic dots, which are always last.
    pub(crate) fn next_place(&self) -> usize {
        let last = self.items[..self.own].iter().rev();
        self.own - last.take_while(|i| is_automatic_junction(i)).count()
    }

    pub(crate) fn own_count(&self) -> usize {
        self.own
    }

    /// The wires that dragging some records changes.
    pub fn tied_wires(&self, records: &[usize]) -> Vec<usize> {
        self.ties(&self.roots(records)).records()
    }

    fn transform_component(&mut self, root: usize, motions: &[Motion]) {
        for motion in motions {
            for i in self.group(root) {
                let item = &mut self.items[i];
                match item.kind() {
                    kind::COMPONENT => item.change(|p| turn_component(p, *motion)),
                    kind::DESIGNATOR | kind::PARAMETER => item.change(|p| {
                        let placed = p.has("Location.X") || p.has("Location.Y");
                        let by_hand = fields::flag(p, "NotAutoPosition");
                        if by_hand {
                            motion.apply_to_text(kind::PARAMETER, p);
                        } else if placed || !fields::flag(p, "IsHidden") {
                            motion.move_point(p, "Location.X", "Location.Y");
                        }
                    }),
                    _ => motion.apply(item),
                }
            }
        }
        if motions.iter().any(|m| !matches!(m, Motion::Move { .. })) {
            self.place_texts(root);
        }
    }

    /// Puts a part's texts where Altium does after turning it: above and below if its pins point
    /// sideways, and to its right if they point up and down.
    fn place_texts(&mut self, root: usize) {
        let unit = pin::UNIT;
        let Some((low, high)) = self.extent(root) else {
            return;
        };
        let shown = self.shown_part(root);
        let pins = self.group(root).filter(|&i| shown(&self.items[i]));
        let directions = pins.filter_map(|i| self.items[i].text_pin());
        let (up, across): (Vec<_>, Vec<_>) = directions.partition(|p| p.orientation % 2 == 1);
        let beside = up.len() > across.len();
        let texts = self.group(root).skip(1).filter(|&i| {
            let item = &self.items[i];
            let params = item.params();
            let free = params.is_some_and(|p| {
                !fields::flag(&p, "IsHidden") && !fields::flag(&p, "NotAutoPosition")
            });
            free && self.owner(i) == Some(root)
                && matches!(item.kind(), kind::DESIGNATOR | kind::PARAMETER)
        });
        let (designators, others): (Vec<_>, Vec<_>) =
            texts.partition(|&i| self.items[i].kind() == kind::DESIGNATOR);
        let left = self.body(root).map_or(low.0, |b| b.0.0) - unit;
        let mut line = 0;
        for i in designators.into_iter().chain(others) {
            let designator = self.items[i].kind() == kind::DESIGNATOR;
            let at = if beside {
                line += 1;
                let from_top = 9 + 10 * line;
                (high.0 + unit, (low.1 + high.1) / 2 + (15 - from_top) * unit)
            } else if designator {
                (left, high.1 + unit)
            } else {
                line += 1;
                (left, low.1 - (1 + 10 * line) * unit)
            };
            self.items[i].change(|p| {
                fields::set_length(p, "Location.X", at.0);
                fields::set_length(p, "Location.Y", at.1);
                fields::set_int(p, "Orientation", 0);
            });
        }
    }

    /// Whether a record is drawn, for the part of a component that is shown.
    fn shown_part(&self, component: usize) -> impl Fn(&Item) -> bool + use<> {
        let params = self.items[component].params();
        let of = |key: &str| params.as_ref().map_or(0, |p| fields::int(p, key));
        let (part, mode) = (of("CurrentPartId"), of("DisplayMode"));
        move |item: &Item| {
            item.params().is_some_and(|p| {
                let own = fields::int(&p, "OwnerPartId");
                (own <= 0 || own == part) && fields::int(&p, "OwnerPartDisplayMode") == mode
            })
        }
    }

    /// The space the drawings of a part take up, without its pins.
    fn body(&self, component: usize) -> Option<(At, At)> {
        let shown = self.shown_part(component);
        let items = self.group(component).skip(1).map(|i| &self.items[i]);
        let points = items.filter(|i| shown(i)).flat_map(Item::handles);
        around(points)
    }

    /// The space a part takes up, with its pins.
    fn extent(&self, component: usize) -> Option<(At, At)> {
        let shown = self.shown_part(component);
        let items = self.group(component).skip(1).map(|i| &self.items[i]);
        let points = items.filter(|i| shown(i)).flat_map(|item| {
            let pin = item.text_pin().filter(|p| !p.hidden);
            let pin = pin.map(|p| [p.at, p.end()]).into_iter().flatten();
            pin.chain(item.handles())
        });
        around(points)
    }

    fn transform_sheet_symbol(&mut self, root: usize, motions: &[Motion]) {
        for motion in motions {
            let group = self.group(root);
            let mut by = (0, 0);
            self.items[root].change(|p| {
                let corner = (
                    fields::length(p, "Location.X"),
                    fields::length(p, "Location.Y"),
                );
                let half = (
                    fields::length(p, "XSize") / 2,
                    fields::length(p, "YSize") / 2,
                );
                // It is never turned, so only its middle moves.
                let middle = (corner.0 + half.0, corner.1 - half.1);
                let moved = motion.point(middle);
                by = (moved.0 - middle.0, moved.1 - middle.1);
                fields::set_length(p, "Location.X", corner.0 + by.0);
                fields::set_length(p, "Location.Y", corner.1 + by.1);
                // The brace of a harness connector points to the other side.
                if let (Motion::FlipX { .. }, kind::HARNESS_CONNECTOR, side @ 0..=1) =
                    (motion, fields::int(p, "RECORD"), fields::int(p, BRACE))
                {
                    fields::set_int(p, BRACE, 1 - side);
                }
            });
            for i in group.skip(1) {
                let item = &mut self.items[i];
                match item.kind() {
                    kind::SHEET_NAME | kind::SHEET_FILE | kind::HARNESS_TYPE => {
                        item.change(|p| shift(p, by));
                    }
                    kind::SHEET_ENTRY | kind::HARNESS_ENTRY
                        if matches!(motion, Motion::FlipX { .. }) =>
                    {
                        item.change(|p| match fields::int(p, "Side") {
                            0 => fields::set_int(p, "Side", 1),
                            1 => fields::set_int(p, "Side", 0),
                            _ => {}
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    /// Entries slide along the sides of their symbol.
    fn move_entry(&mut self, entry: usize, motions: &[Motion]) {
        let Some(symbol) = self.owner(entry).and_then(|o| self.items[o].params()) else {
            return;
        };
        let Some(from) = self.items[entry]
            .params()
            .and_then(|p| links::entry_point(&symbol, &p))
        else {
            return;
        };
        let to = motions.iter().fold(from, |at, m| m.point(at));
        self.items[entry].change(|p| put_entry(&symbol, p, to));
    }
}

/// The side of a harness connector that its harness is on: 0 left, 1 right, 2 top, 3 bottom.
const BRACE: &str = "HarnessConnectorSide";

const HARNESS_HEADER: &str =
    "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0\0";

/// Puts a sheet entry on the side of its symbol nearest to a point. Entries of a harness connector are
/// all opposite of its brace.
pub(crate) fn put_entry(symbol: &Params, entry: &mut Params, to: At) {
    let of = |key: &str| fields::length(symbol, key);
    let step = links::ENTRY_STEP;
    let right = to.0 > of("Location.X") + of("XSize") / 2;
    let last = (of("YSize") / step - 1).max(1);
    let down = f64::from(of("Location.Y") - to.1) / f64::from(step);
    let side = match (fields::int(symbol, "RECORD"), fields::int(symbol, BRACE)) {
        (kind::HARNESS_CONNECTOR, brace) => 1 - brace.clamp(0, 1),
        _ => i32::from(right),
    };
    fields::set_int(entry, "Side", side);
    fields::set_int(
        entry,
        "DistanceFromTop",
        (down.round() as i32).clamp(1, last),
    );
    entry.remove("DistanceFromTop_Frac1");
}

fn shift(params: &mut Params, by: (i32, i32)) {
    let (x, y) = (
        fields::length(params, "Location.X"),
        fields::length(params, "Location.Y"),
    );
    fields::set_length(params, "Location.X", x + by.0);
    fields::set_length(params, "Location.Y", y + by.1);
}

fn set_owner(item: &mut Item, owner: usize) {
    item.change(|p| fields::set(p, "OwnerIndex", &owner.to_string()));
}

fn turn_component(params: &mut Params, motion: Motion) {
    motion.move_point(params, "Location.X", "Location.Y");
    let (mirrored, turned) = motion.placement(
        fields::flag(params, "IsMirrored"),
        fields::int(params, "Orientation"),
    );
    fields::set_int(params, "Orientation", turned);
    fields::set_flag(params, "IsMirrored", mirrored);
}

fn around(points: impl Iterator<Item = At>) -> Option<(At, At)> {
    points.fold(None, |area, at| {
        let (low, high) = area.unwrap_or((at, at));
        Some((
            (low.0.min(at.0), low.1.min(at.1)),
            (high.0.max(at.0), high.1.max(at.1)),
        ))
    })
}
