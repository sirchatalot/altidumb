//! A schematic sheet as its records, which is what editing changes.
//!
//! Records are in order: each comes after its owner and before its owner's next sibling. They name
//! their owner by position. Positions of everything on a sheet are absolute, so moving a part
//! moves everything it owns.

mod links;
mod new;
mod part;
pub(crate) mod smart;

use std::collections::BTreeSet;
use std::ops::Range;

use altium_io::{Layout, Package, Params, Record, Records};

pub(crate) use new::build;
pub(crate) use new::{new_sheet, set_field};
pub(crate) use part::{LibraryPart, from_library};

use crate::edit::{Fault, FieldValue};
use crate::handles::At;
use crate::library::Outcomes;
use crate::symbol::{Item, Motion, fields, pin, unique_id};

pub(crate) const STREAM: &str = "/FileHeader";
/// Harnesses are kept apart. They name each other only.
const HARNESSES: &str = "/Additional";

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
    pub const PARAMETER: i32 = 41;
    pub const PARAMETER_SET: i32 = 43;
}

/// Records that belong together. The first owns the others, directly or not, and owners are
/// positions in the group.
pub(crate) type Group = Vec<Item>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sheet {
    header: Record,
    /// The sheet's settings come first.
    pub items: Vec<Item>,
    /// The highest number harnesses have among the objects of the sheet.
    harness_index: i32,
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
        // Editing relies on every record being text, and on where owners are.
        let sheet = Self {
            harness_index: harness_index(package),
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
            fields::set(&mut params, "Weight", &self.items.len().to_string());
            header.set_params(&params);
        }
        let items = self.items.iter().map(|i| i.record.clone());
        Records {
            layout: Layout::Blocks,
            items: std::iter::once(header).chain(items).collect(),
        }
        .to_bytes()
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
            kind::DESIGNATOR | kind::PARAMETER | kind::SHEET_NAME | kind::SHEET_FILE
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
        let dots = self.items.iter().rev();
        let dots = dots.take_while(|i| is_automatic_junction(i)).count();
        let mut at = self.items.len() - dots;
        let mut added = Vec::new();
        for mut group in groups {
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
            self.items.splice(at..at, group);
            added.push(at);
            at += count;
        }
        added
    }

    fn next_index(&self) -> i32 {
        let top = self.items.iter().filter(|i| owner_of(i).is_none());
        let indexes = top.filter_map(|i| Some(fields::int(&i.params()?, "IndexInSheet")));
        indexes.max().unwrap_or(0).max(self.harness_index) + 1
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
        self.items.insert(at, item);
        self.number_children(owner);
        at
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
        for &root in &roots {
            match self.items[root].kind() {
                kind::COMPONENT => self.transform_component(root, motions),
                kind::SHEET_SYMBOL => self.transform_sheet_symbol(root, motions),
                kind::SHEET_ENTRY => self.move_entry(root, motions),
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
            });
            for i in group.skip(1) {
                let item = &mut self.items[i];
                match item.kind() {
                    kind::SHEET_NAME | kind::SHEET_FILE => item.change(|p| shift(p, by)),
                    kind::SHEET_ENTRY if matches!(motion, Motion::FlipX { .. }) => {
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

/// Puts a sheet entry on the side of its symbol nearest to a point.
pub(crate) fn put_entry(symbol: &Params, entry: &mut Params, to: At) {
    let of = |key: &str| fields::length(symbol, key);
    let step = links::ENTRY_STEP;
    let right = to.0 > of("Location.X") + of("XSize") / 2;
    let last = (of("YSize") / step - 1).max(1);
    let down = f64::from(of("Location.Y") - to.1) / f64::from(step);
    fields::set_int(entry, "Side", i32::from(right));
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

fn harness_index(package: &Package) -> i32 {
    let records = package.records(HARNESSES).map(|r| r.items);
    let params = records.unwrap_or_default();
    let params = params.iter().filter_map(Record::params);
    let top = params.filter(|p| !p.has("OwnerIndexAdditionalList"));
    let indexes = top.map(|p| fields::int(&p, "IndexInSheet"));
    indexes.max().unwrap_or(0)
}
