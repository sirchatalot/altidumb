//! A library symbol as its records, which is what editing changes.

mod check;
pub mod fields;
mod motion;
mod new;
pub mod pin;
mod reshape;
mod table;

use std::collections::BTreeMap;

use altium_io::{Layout, Params, Record, Records};

pub use motion::Motion;
pub use new::{ItemKind, NewItem, unique_id};
pub(crate) use reshape::put_bounds;
pub use table::PinEntry;

use crate::edit::{Fault, FieldValue};
use crate::handles::At;
use pin::{Extras, Pin};

/// Kinds of record, by number.
pub mod kind {
    pub const COMPONENT: i32 = 1;
    pub const TEXT_FRAME: i32 = 28;
    pub const DESIGNATOR: i32 = 34;
    pub const PARAMETER: i32 = 41;
    pub const MODEL_LIST: i32 = 44;
    pub const MODEL: i32 = 45;
    pub const MODEL_MAP_LIST: i32 = 46;
    pub const MODEL_PARAMETERS: i32 = 48;
}

/// One record, with what the streams beside it say about it if it is a pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub record: Record,
    pub extras: Extras,
}

impl Item {
    /// Whether it is the designator or the comment, which every symbol has.
    pub fn is_required(&self) -> bool {
        let name = || self.params().and_then(|p| p.get("Name"));
        match self.kind() {
            kind::DESIGNATOR => true,
            kind::PARAMETER => name().is_some_and(|n| n.eq_ignore_ascii_case("Comment")),
            _ => false,
        }
    }

    pub fn text(params: &Params) -> Self {
        Self {
            record: Record::from_params(params),
            extras: Extras::new(),
        }
    }

    /// A pin, with the parts of its lengths that aren't whole units.
    pub fn pin_record(own: &Pin, rests: [i32; 3]) -> Self {
        let mut record = Record::binary(own.to_bytes());
        record.blocks[0].flag = 1;
        let mut extras = Extras::new();
        pin::set_fractions(&mut extras, rests);
        Self { record, extras }
    }

    pub fn from_record(record: Record) -> Self {
        Self {
            record,
            extras: Extras::new(),
        }
    }

    pub fn location(&self) -> At {
        let at = |p: &Params, key: &str| fields::length(p, key);
        self.params()
            .map_or((0, 0), |p| (at(&p, "Location.X"), at(&p, "Location.Y")))
    }

    pub fn text_pin(&self) -> Option<TextPin> {
        let params = self.params()?;
        (fields::int(&params, "RECORD") == 2).then(|| TextPin::read(&params))
    }

    pub fn from_pin(pin: &Pin) -> Self {
        Self {
            record: Record::binary(pin.to_bytes()),
            extras: Extras::new(),
        }
    }

    pub fn is_pin(&self) -> bool {
        self.record.blocks[0].flag == 1
    }

    pub fn pin(&self) -> Option<Pin> {
        self.is_pin()
            .then(|| Pin::parse(&self.record.blocks[0].data))?
    }

    pub fn params(&self) -> Option<Params> {
        self.record.params()
    }

    /// The record's number for its kind. Pins count as 2, though theirs is binary.
    pub fn kind(&self) -> i32 {
        self.params().map_or(2, |p| fields::int(&p, "RECORD"))
    }

    /// Changes a text record's fields.
    pub fn change(&mut self, change: impl FnOnce(&mut Params)) {
        if let Some(mut params) = self.params() {
            change(&mut params);
            self.record.set_params(&params);
        }
    }

    pub fn change_pin(&mut self, change: impl FnOnce(&mut Pin, &mut Extras)) {
        if let Some(mut pin) = self.pin() {
            change(&mut pin, &mut self.extras);
            self.record.blocks[0].data = pin.to_bytes();
        }
    }

    /// Sets one field from the Properties panel. A key starting with `!` is shown the other way
    /// round: `!IsHidden` is "Visible".
    pub fn set_field(&mut self, key: &str, value: &FieldValue) -> Result<(), Fault> {
        let (key, inverted) = key.strip_prefix('!').map_or((key, false), |k| (k, true));
        if self.is_pin() {
            let mut known = true;
            self.change_pin(|pin, extras| known = pin_field(pin, extras, key, inverted, value));
            return if known {
                Ok(())
            } else {
                Err(Fault::Field(key.to_owned()))
            };
        }
        if matches!(value, FieldValue::Net(_) | FieldValue::Mixed) {
            return Err(Fault::Field(key.to_owned()));
        }
        // Text frames write line breaks their own way.
        let frame = self.kind() == kind::TEXT_FRAME;
        if let (Some(number), FieldValue::Point([x, y])) = (key.strip_prefix("Vertex"), value) {
            // After the 50th point the names change.
            let extra = if number.parse::<u32>().is_ok_and(|n| n > 50) {
                "E"
            } else {
                ""
            };
            self.change(|params| {
                fields::set_length(params, &format!("{extra}X{number}"), raw(*x));
                fields::set_length(params, &format!("{extra}Y{number}"), raw(*y));
            });
            return Ok(());
        }
        self.change(|params| match *value {
            FieldValue::Text(ref text) if frame => {
                fields::set(params, key, &text.replace("\r\n", "\n").replace('\n', "~1"));
            }
            FieldValue::Text(ref text) => fields::set(params, key, text),
            FieldValue::Length(mils) => fields::set_length(params, key, raw(mils)),
            FieldValue::Point([x, y]) => {
                fields::set_length(params, &format!("{key}.X"), raw(x));
                fields::set_length(params, &format!("{key}.Y"), raw(y));
            }
            FieldValue::Angle(degrees) => fields::set_angle(params, key, degrees),
            FieldValue::Flag(on) => fields::set_flag(params, key, on != inverted),
            FieldValue::Choice(number) => fields::set_int(params, key, number),
            FieldValue::Color([r, g, b]) => {
                fields::set_int(params, key, i32::from_le_bytes([r, g, b, 0]));
            }
            FieldValue::Net(_) | FieldValue::Mixed => {}
        });
        Ok(())
    }
}

/// A hidden parameter of a symbol or part.
pub(crate) fn parameter(name: &str, value: &str) -> Item {
    let mut params = Params::parse(
        b"|RECORD=41|IndexInSheet=0|OwnerPartId=-1|Color=8388608|FontID=1|IsHidden=T\0",
    );
    fields::set(&mut params, "Text", value);
    fields::set(&mut params, "Name", name);
    fields::set(&mut params, "UniqueID", &unique_id());
    Item::text(&params)
}

/// A pin as sheets have it.
pub struct TextPin {
    pub at: At,
    pub length: i32,
    /// In quarter turns from pointing right.
    pub orientation: i32,
    pub hidden: bool,
}

impl TextPin {
    /// The same for a pin of a library.
    fn of(pin: &Pin, extras: &Extras) -> Self {
        let [x, y, length] = pin::fractions(extras);
        let whole = |units: i16, rest: i32| i32::from(units) * pin::UNIT + rest;
        Self {
            at: (whole(pin.x, x), whole(pin.y, y)),
            length: whole(pin.length, length),
            orientation: pin.orientation().into(),
            hidden: pin.flags & 4 != 0,
        }
    }

    pub fn read(params: &Params) -> Self {
        let flags = fields::int(params, "PinConglomerate");
        Self {
            at: (
                fields::length(params, "Location.X"),
                fields::length(params, "Location.Y"),
            ),
            length: fields::length(params, "PinLength"),
            orientation: flags & 3,
            hidden: flags & 4 != 0,
        }
    }

    /// Where wires connect.
    pub fn end(&self) -> At {
        let (x, y) = self.at;
        match self.orientation {
            0 => (x + self.length, y),
            1 => (x, y + self.length),
            2 => (x - self.length, y),
            _ => (x, y - self.length),
        }
    }
}

/// Mils to the file's units.
pub fn raw(mils: f64) -> i32 {
    let furthest = f64::from(fields::FURTHEST);
    (mils * 10_000.0).round().clamp(-furthest, furthest) as i32
}

fn pin_field(
    pin: &mut Pin,
    extras: &mut Extras,
    key: &str,
    inverted: bool,
    value: &FieldValue,
) -> bool {
    let mut parts = pin::fractions(extras);
    let mut set = |place: usize, target: &mut i16, mils: f64| {
        let (units, rest) = pin::split(raw(mils));
        *target = units.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        parts[place] = rest;
    };
    match (key, value) {
        ("Name", FieldValue::Text(text)) => pin.name = altium::encoding::encode_local(text),
        ("Designator", FieldValue::Text(text)) => {
            pin.designator = altium::encoding::encode_local(text)
        }
        ("Description", FieldValue::Text(text)) => {
            pin.description = altium::encoding::encode_local(text);
        }
        ("Location", FieldValue::Point([x, y])) => {
            set(0, &mut pin.x, *x);
            set(1, &mut pin.y, *y);
        }
        ("PinLength", FieldValue::Length(mils)) => set(2, &mut pin.length, *mils),
        ("Electrical", FieldValue::Choice(number)) => pin.electrical = *number as u8,
        ("Orientation", FieldValue::Choice(number)) => pin.set_orientation(*number as u8),
        ("InnerEdge", FieldValue::Choice(number)) => pin.symbols[0] = *number as u8,
        ("OuterEdge", FieldValue::Choice(number)) => pin.symbols[1] = *number as u8,
        ("Inside", FieldValue::Choice(number)) => pin.symbols[2] = *number as u8,
        ("Outside", FieldValue::Choice(number)) => pin.symbols[3] = *number as u8,
        ("IsHidden", FieldValue::Flag(on)) => pin.set_hidden(*on != inverted),
        ("ShowName", FieldValue::Flag(on)) => pin.show_name(*on),
        ("ShowDesignator", FieldValue::Flag(on)) => pin.show_designator(*on),
        ("Color", FieldValue::Color([r, g, b])) => {
            pin.color = i32::from_le_bytes([*r, *g, *b, 0]);
        }
        _ => return false,
    }
    pin::set_fractions(extras, parts);
    true
}

/// Where a record goes, once it was taken out, to be the last or first of a range, or next to one.
pub(crate) fn to_place(
    record: usize,
    all: std::ops::Range<usize>,
    front: bool,
    of: Option<usize>,
) -> usize {
    let without = |at: usize| at - usize::from(at > record);
    match (of, front) {
        (Some(of), true) => without(of) + 1,
        (Some(of), false) => without(of),
        (None, true) => all.end - 1,
        (None, false) => all.start,
    }
}

/// Where something is after a group was taken out, and put in at a place among what is left.
pub(crate) fn moved_place(old: usize, group: std::ops::Range<usize>, to: usize) -> usize {
    if group.contains(&old) {
        return to + old - group.start;
    }
    let left = if old >= group.end {
        old - group.len()
    } else {
        old
    };
    if left >= to { left + group.len() } else { left }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// The component record comes first.
    pub items: Vec<Item>,
    /// Names of the streams about pins.
    pin_streams: Vec<String>,
    /// Such a stream with a layout we don't know. Pins can't be added or removed then, because
    /// we couldn't keep it in step.
    unknown: Option<String>,
}

impl Symbol {
    /// Takes the streams of the symbol's storage, by name.
    pub fn load(streams: &BTreeMap<String, Vec<u8>>) -> Result<Self, Fault> {
        let data = streams.get("Data").ok_or(Fault::Unreadable)?;
        let records = Records::parse(Layout::Blocks, data).ok_or(Fault::Unreadable)?;
        let mut items: Vec<_> = records
            .items
            .into_iter()
            .map(|record| Item {
                record,
                extras: Extras::new(),
            })
            .collect();
        if items.first().map(Item::kind) != Some(kind::COMPONENT) {
            return Err(Fault::Unreadable);
        }
        // Editing a pin we can't take apart would lose something.
        if items.iter().any(|i| i.is_pin() && i.pin().is_none()) {
            return Err(Fault::Unreadable);
        }
        let mut extras = vec![Extras::new(); items.iter().filter(|i| i.is_pin()).count()];
        let (mut pin_streams, mut unknown) = (Vec::new(), None);
        for (name, stream) in streams {
            if !name.starts_with("Pin") || name.contains('/') {
                continue;
            }
            let mut found = extras.clone();
            match pin::read_extras(name, stream, &mut found) {
                Some(()) => {
                    extras = found;
                    pin_streams.push(name.clone());
                }
                None => unknown = Some(name.clone()),
            }
        }
        for (item, extras) in items.iter_mut().filter(|i| i.is_pin()).zip(extras) {
            item.extras = extras;
        }
        Ok(Self {
            items,
            pin_streams,
            unknown,
        })
    }

    /// The streams that have to change to turn `before` into this symbol. `None` removes one.
    pub fn changes(&self, before: &Self) -> BTreeMap<String, Option<Vec<u8>>> {
        let mut changes = BTreeMap::new();
        let data = |symbol: &Self| {
            let items = symbol.items.iter().map(|i| i.record.clone()).collect();
            Records {
                layout: Layout::Blocks,
                items,
            }
            .to_bytes()
        };
        let (old, new) = (data(before), data(self));
        if old != new {
            changes.insert("Data".to_owned(), Some(new));
        }
        let pins = |symbol: &Self| -> Vec<Extras> {
            symbol
                .items
                .iter()
                .filter(|i| i.is_pin())
                .map(|i| i.extras.clone())
                .collect()
        };
        let (old, new) = (pins(before), pins(self));
        let names = new.iter().flat_map(|e| e.keys()).chain(&before.pin_streams);
        for name in names.collect::<std::collections::BTreeSet<_>>() {
            let of =
                |pins: &[Extras]| -> Vec<_> { pins.iter().map(|e| e.get(name).cloned()).collect() };
            let (old, mut now) = (of(&old), of(&new));
            // Pins added after the last entry don't change the stream.
            now.resize(now.len().max(old.len()), None);
            let mut was = old;
            was.resize(now.len(), None);
            if was != now {
                changes.insert(
                    name.clone(),
                    pin::write_extras(name, &new.iter().collect::<Vec<_>>()),
                );
            }
        }
        changes
    }

    /// Where drawn objects go: before the designator, as in the samples.
    fn end_of_drawing(&self) -> usize {
        let place = |kinds: &[i32]| self.items.iter().position(|i| kinds.contains(&i.kind()));
        place(&[kind::DESIGNATOR])
            .or_else(|| place(&[kind::MODEL_LIST]))
            .unwrap_or(self.items.len())
    }

    /// The same symbol with other records, which know where they are.
    pub fn with_items(mut self, items: Vec<Item>) -> Self {
        self.items = items;
        self.count_pins();
        self
    }

    /// Adds drawn objects and returns their positions.
    pub fn draw(&mut self, items: Vec<Item>) -> Result<Vec<usize>, Fault> {
        self.insert(self.end_of_drawing(), items)
    }

    /// Puts a drawn record in front of all others or behind them, or next to one. What comes later is
    /// drawn over the rest. Returns its new position.
    pub fn restack(
        &mut self,
        record: usize,
        front: bool,
        of: Option<usize>,
    ) -> Result<usize, Fault> {
        let end = self.end_of_drawing();
        let is_drawn = |r: usize| (1..end).contains(&r);
        if !is_drawn(record) || of.is_some_and(|o| !is_drawn(o) || o == record) {
            return Err(Fault::Missing);
        }
        let to = to_place(record, 1..end, front, of);
        if self.items[record.min(to)..=record.max(to)]
            .iter()
            .any(Item::is_pin)
            && self.items[record].is_pin()
        {
            self.check_pins_can_change()?;
        }
        self.renumber(|old| Some(moved_place(old, record..record + 1, to)));
        let item = self.items.remove(record);
        self.items.insert(to, item);
        Ok(to)
    }

    /// Adds records at a position, and keeps every reference to a position right.
    pub fn insert(&mut self, at: usize, items: Vec<Item>) -> Result<Vec<usize>, Fault> {
        if items.iter().any(Item::is_pin) {
            self.check_pins_can_change()?;
        }
        let count = items.len();
        self.renumber(|old| Some(if old < at { old } else { old + count }));
        self.items.splice(at..at, items);
        let added: Vec<_> = (at..at + count).collect();
        for &position in &added {
            self.items[position].change(|p| {
                if p.has("IndexInSheet") && fields::int(p, "IndexInSheet") >= 0 {
                    fields::set_int(p, "IndexInSheet", position as i32 - 1);
                }
            });
        }
        self.count_pins();
        Ok(added)
    }

    pub fn remove(&mut self, positions: &[usize]) -> Result<(), Fault> {
        if positions
            .iter()
            .any(|&p| self.items.get(p).is_some_and(Item::is_pin))
        {
            self.check_pins_can_change()?;
        }
        if positions.contains(&0) {
            return Err(Fault::Field("Component".to_owned()));
        }
        let gone = |old: usize| positions.contains(&old);
        self.renumber(|old| (!gone(old)).then(|| old - (0..old).filter(|&p| gone(p)).count()));
        let mut position = 0;
        self.items.retain(|_| {
            position += 1;
            !gone(position - 1)
        });
        self.count_pins();
        Ok(())
    }

    fn check_pins_can_change(&self) -> Result<(), Fault> {
        match &self.unknown {
            Some(name) => Err(Fault::PinStream(name.clone())),
            None => Ok(()),
        }
    }

    /// Records name their owner by position, and drawn ones also say their own.
    fn renumber(&mut self, new: impl Fn(usize) -> Option<usize>) {
        for (old, item) in self.items.iter_mut().enumerate() {
            let place = new(old);
            let Some(params) = item.params() else {
                continue;
            };
            let owner = params.get("OwnerIndex").and_then(|v| v.trim().parse().ok());
            let new_owner = owner.and_then(&new);
            // Position 1 is written as 0, which means leaving the field out.
            let numbered = old > 0
                && fields::int(&params, "IndexInSheet") == old as i32 - 1
                && !matches!(item.kind(), kind::MODEL_LIST..=kind::MODEL_PARAMETERS);
            if new_owner != owner || (numbered && place.is_some_and(|p| p != old)) {
                item.change(|p| {
                    if let Some(owner) = new_owner {
                        fields::set(p, "OwnerIndex", &owner.to_string());
                    }
                    if let (true, Some(place)) = (numbered, place) {
                        fields::set_int(p, "IndexInSheet", place as i32 - 1);
                    }
                });
            }
        }
    }

    /// Newer files also say how many pins there are.
    fn count_pins(&mut self) {
        let pins = self.items.iter().filter(|i| i.is_pin()).count();
        self.items[0].change(|p| {
            if p.has("AllPinCount") {
                fields::set(p, "AllPinCount", &pins.to_string());
            }
        });
    }

    pub fn component(&self) -> Params {
        // Checked when loading.
        self.items[0].params().unwrap_or_else(|| Params::parse(b""))
    }

    /// The number of parts. The file counts one more, for what all parts share.
    pub fn parts(&self) -> i32 {
        fields::int(&self.component(), "PartCount")
            .saturating_sub(1)
            .max(1)
    }

    /// Adds a hidden parameter after the others and returns its position.
    pub fn add_parameter(&mut self, name: &str, value: &str) -> Result<usize, Fault> {
        let last = self
            .items
            .iter()
            .rposition(|i| matches!(i.kind(), kind::DESIGNATOR | kind::PARAMETER));
        let at = last.map_or_else(|| self.end_of_drawing(), |last| last + 1);
        Ok(self.insert(at, vec![parameter(name, value)])?[0])
    }

    /// Links a footprint. The first one becomes the current one.
    pub fn add_footprint(&mut self, name: &str, description: &str) -> Result<(), Fault> {
        let list = match self.items.iter().position(|i| i.kind() == kind::MODEL_LIST) {
            Some(list) => list,
            None => {
                let end = self.items.len();
                self.insert(end, vec![Item::text(&Params::parse(b"|RECORD=44\0"))])?[0]
            }
        };
        let has_current = self.items.iter().any(|i| {
            i.params().is_some_and(|p| {
                fields::int(&p, "RECORD") == kind::MODEL
                    && fields::flag(&p, "IsCurrent")
                    && p.get("ModelType")
                        .is_some_and(|t| t.eq_ignore_ascii_case("PCBLIB"))
            })
        });
        let mut model = Params::parse(b"|RECORD=45\0");
        model.set("OwnerIndex", &list.to_string());
        model.set("IndexInSheet", "-1");
        if !description.is_empty() {
            model.set("Description", description);
        }
        model.set("ModelName", name);
        model.set("ModelType", "PCBLIB");
        model.set("DatafileCount", "1");
        model.set("ModelDatafileEntity0", name);
        model.set("ModelDatafileKind0", "PCBLib");
        if !has_current {
            model.set("IsCurrent", "T");
        }
        model.set("UniqueID", &unique_id());
        let at = self.items.len();
        let child = |kind: i32| {
            Item::text(&Params::parse(
                format!("|RECORD={kind}|OwnerIndex={at}\0").as_bytes(),
            ))
        };
        let added = vec![
            Item::text(&model),
            child(kind::MODEL_MAP_LIST),
            child(kind::MODEL_PARAMETERS),
        ];
        self.insert(at, added)?;
        Ok(())
    }

    /// Removes a model and the records that belong to it.
    pub fn remove_model(&mut self, position: usize) -> Result<(), Fault> {
        let mut gone = vec![position];
        // Owners come before what they own.
        for (i, item) in self.items.iter().enumerate().skip(position) {
            let owner = item
                .params()
                .and_then(|p| p.get("OwnerIndex")?.trim().parse().ok());
            if owner.is_some_and(|o| gone.contains(&o)) {
                gone.push(i);
            }
        }
        self.remove(&gone)
    }
}
