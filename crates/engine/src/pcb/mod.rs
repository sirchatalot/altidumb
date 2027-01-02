//! The streams of a `.PcbDoc` file, taken apart for changing them.
//!
//! Each kind of object has a stream of its own. Objects refer to their net, polygon and component
//! by position, and several lists refer to objects by kind and position, so those have to follow
//! when something is added or removed. Everything else keeps its bytes.

mod array;
mod body;
#[cfg(test)]
mod compare;
mod contour;
mod copy;
pub(crate) mod dimension;
mod import;
mod library;
mod lists;
mod outline;
mod pair;
mod place;
mod planes;
mod polygon;
pub(crate) use polygon::SPLIT_PLANE;
mod regions;
mod room;
mod rule;
mod shape;
mod slice;
mod source;
mod stack;
mod stack_xml;
mod sync;
mod trace;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use altium_io::{Layout, Package, Params, Record, Records};

use crate::align::{self, Unit};
use crate::board::Source;
use crate::board::pour::Settings;
use crate::edit::{Fault, FieldValue};
use crate::footprint::{self, Shape, kind, mil, model};
use crate::layers;
use crate::library::Outcomes;
use crate::symbol::{Motion, unique_id};

pub(crate) use array::{ARRAYS, corners, margins};
pub use array::{BoardArray, relative_name};
pub(crate) use contour::{Contour, Corner};
pub use copy::PasteOptions;
pub(crate) use copy::{CopiedComponent, CopiedThing};
pub use dimension::NewDimension;
pub(crate) use import::{Imported, ImportedPart, ImportedPolygon, Wired, filled};
pub use pair::Pair;
pub(crate) use planes::EDGE;
pub use polygon::PolygonEntry;
pub(crate) use polygon::{CopiedPolygon, region_of};
pub use regions::{BendingLine, BoardRegion};
pub(crate) use room::KIND as ROOM_RULE;
pub use room::ObjectClass;
pub(crate) use rule::rule_label;
pub use rule::{Checks, DesignRule, RuleField, RuleKind, rule_kinds};
pub use source::{FootprintLibraries, LibraryFootprint};
pub(crate) use source::{Model, models};
pub use stack::{LayerKind, StackLayer, old_number, read_all};
pub(crate) use sync::GRAPHICAL;
pub use sync::{Change, Target, Wanted, duplicate_designators, incomplete, obstacle, wanted};
pub use trace::OutlineTracks;

/// Kinds that aren't drawn objects, for telling records apart.
pub(crate) const COMPONENT: u8 = 100;
pub(crate) const POLYGON: u8 = 101;
const NET_KIND: u8 = 102;
/// A room, by the position of its rule.
pub(crate) const ROOM: u8 = 103;
/// An array of other boards.
pub(crate) const ARRAY: u8 = 104;
/// A dimension.
pub(crate) const DIMENSION: u8 = 105;

/// Where an object says what it belongs to.
const NET: usize = 3;
const IN_POLYGON: usize = 5;
const IN_COMPONENT: usize = 7;
const NONE: u16 = u16::MAX;

/// The kinds of drawn objects, with the storages they are in.
const KINDS: [(u8, &str); 8] = [
    (kind::ARC, "Arcs6"),
    (kind::PAD, "Pads6"),
    (kind::VIA, "Vias6"),
    (kind::TRACK, "Tracks6"),
    (kind::TEXT, "Texts6"),
    (kind::FILL, "Fills6"),
    (kind::REGION, "Regions6"),
    (kind::BODY, "ComponentBodies6"),
];

const COMPONENTS: &str = "Components6";
pub(crate) const POLYGONS: &str = "Polygons6";
const NETS: &str = "Nets6";
const IDS: &str = "UniqueIDPrimitiveInformation";
const EXTENDED: &str = "ExtendedPrimitiveInformation";
/// Violations that someone accepted.
pub(crate) const WAIVED: &str = "WaivedViolations";
const TEXTS: &str = "/WideStrings6/Data";

/// One record of a board: its kind and its position among those.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Id(pub u8, pub usize);

impl Id {
    /// As one number, which is never 0.
    pub fn number(self) -> u32 {
        u32::from(self.0) << 24 | self.1 as u32
    }

    pub fn of(number: usize) -> Self {
        Self((number >> 24) as u8, number & 0xFF_FFFF)
    }
}

fn storage(kind: u8) -> &'static str {
    let known = KINDS.iter().find(|(k, _)| *k == kind);
    known.map_or("", |(_, storage)| storage)
}

/// Regions and bodies have a second record, with their arcs as arcs.
fn twin(kind: u8) -> Option<&'static str> {
    match kind {
        kind::REGION => Some("ShapeBasedRegions6"),
        kind::BODY => Some("ShapeBasedComponentBodies6"),
        _ => None,
    }
}

/// The kind that lists of ids and violations call by a name.
fn teardrop_key(kind: &str, what: &str) -> String {
    format!("TEARDROPPARAM_PERCENTFOR{kind}_{what}")
}

pub(crate) fn kind_named(name: &str) -> Option<u8> {
    Some(match name.to_ascii_uppercase().as_str() {
        "ARC" => kind::ARC,
        "PAD" => kind::PAD,
        "VIA" => kind::VIA,
        "TRACK" => kind::TRACK,
        "TEXT" => kind::TEXT,
        "FILL" => kind::FILL,
        "REGION" | "POLYREGION" => kind::REGION,
        "BODY" | "COMPONENTBODY" => kind::BODY,
        "COMPONENT" => COMPONENT,
        "NET" => NET_KIND,
        _ => return None,
    })
}

fn link(shape: &Shape, at: usize) -> Option<usize> {
    let bytes = shape.main().get(at..at + 2)?;
    let number = u16::from_le_bytes([bytes[0], bytes[1]]);
    // Another number stands for the edges of planes.
    (number < planes::EDGE).then_some(usize::from(number))
}

fn set_link(shape: &mut Shape, at: usize, to: Option<usize>) {
    let number = to.and_then(|n| u16::try_from(n).ok()).unwrap_or(NONE);
    shape.put(at, &number.to_le_bytes());
}

/// A drawn object with its second record.
#[derive(Debug, Clone)]
pub(crate) struct Thing {
    pub shape: Shape,
    pub twin: Option<Shape>,
    /// What a text says.
    pub text: Option<String>,
}

impl Thing {
    fn of_library(object: &footprint::Object) -> Self {
        Self {
            shape: object.shape.clone(),
            twin: None,
            text: object.text.clone(),
        }
    }

    pub fn apply(&mut self, motion: Motion) {
        self.shape.apply(motion);
        if !matches!(motion, Motion::Move { .. }) {
            self.shape.sort_ends();
        }
        if let Some(twin) = &mut self.twin {
            outline::apply(twin, motion);
        }
    }

    pub fn flip_side(&mut self, pairs: &HashMap<i32, i32>) {
        self.shape.flip_side(pairs);
        if let Some(twin) = &mut self.twin {
            twin.flip_side(pairs);
        }
    }

    pub fn component(&self) -> Option<usize> {
        link(&self.shape, IN_COMPONENT)
    }

    pub fn polygon(&self) -> Option<usize> {
        link(&self.shape, IN_POLYGON)
    }

    pub fn set_links(
        &mut self,
        net: Option<usize>,
        polygon: Option<usize>,
        component: Option<usize>,
    ) {
        for shape in [Some(&mut self.shape), self.twin.as_mut()]
            .into_iter()
            .flatten()
        {
            set_link(shape, NET, net);
            set_link(shape, IN_POLYGON, polygon);
            set_link(shape, IN_COMPONENT, component);
        }
    }
}

/// A board that is being changed. Streams are split into records when they are first needed.
pub(crate) struct Board<'a> {
    package: &'a Package,
    lists: BTreeMap<String, Records>,
    streams: BTreeMap<String, Vec<u8>>,
    /// The tracks and pads that dimensions measure from, once somebody asked.
    measured: Option<BTreeSet<Id>>,
    /// What the board's own record says about planes, once somebody asked.
    edges: Option<Rc<planes::EdgeState>>,
}

fn data(storage: &str) -> String {
    format!("/{storage}/Data")
}

impl<'a> Board<'a> {
    pub fn new(package: &'a Package) -> Self {
        Self {
            package,
            lists: BTreeMap::new(),
            streams: BTreeMap::new(),
            measured: None,
            edges: None,
        }
    }

    fn list(&mut self, storage: &str) -> Outcomes<&mut Records> {
        if !self.lists.contains_key(storage) {
            let path = data(storage);
            let records = match self.package.contents().streams.get(&path) {
                Some(bytes) => {
                    let layout = Layout::of(&path, false).ok_or(Fault::Unreadable)?;
                    Records::parse(layout, bytes).ok_or(Fault::Unreadable)?
                }
                None => return Err(Fault::Unreadable),
            };
            self.lists.insert(storage.to_owned(), records);
        }
        self.lists.get_mut(storage).ok_or(Fault::Unreadable)
    }

    fn has(&self, storage: &str) -> bool {
        let streams = &self.package.contents().streams;
        streams.contains_key(&data(storage))
    }

    /// The streams that are different now, with the counts that go with them.
    pub fn changed(&self) -> BTreeMap<String, Vec<u8>> {
        let before = &self.package.contents().streams;
        let own = self.streams.iter();
        let own = own.map(|(path, bytes)| (path.clone(), bytes.clone()));
        let mut changes: BTreeMap<_, _> = own.collect();
        for (storage, records) in &self.lists {
            let path = data(storage);
            let bytes = records.to_bytes();
            if before.get(&path) != Some(&bytes) {
                let count = records.items.len() as u32;
                changes.insert(path, bytes);
                changes.insert(format!("/{storage}/Header"), count.to_le_bytes().to_vec());
            }
        }
        changes.retain(|path, bytes| before.get(path) != Some(bytes));
        changes
    }

    /// All streams, with these instead of those of the file.
    pub fn source<'s>(&'s self, changed: &'s BTreeMap<String, Vec<u8>>) -> Source<'s> {
        Source {
            file: &self.package.contents().streams,
            instead: Some(changed),
        }
    }

    // Objects.

    pub fn thing(&mut self, id: Id) -> Outcomes<Thing> {
        let mut thing = self.thing_without_text(id)?;
        if id.0 == kind::TEXT {
            thing.text = self.text(&thing.shape);
        }
        Ok(thing)
    }

    fn thing_without_text(&mut self, Id(kind, at): Id) -> Outcomes<Thing> {
        let record = |list: &mut Records| list.items.get(at).cloned().ok_or(Fault::Missing);
        let shape = Shape(record(self.list(storage(kind))?)?);
        let twin = match twin(kind).filter(|t| self.has(t)) {
            Some(twin) => Some(Shape(record(self.list(twin)?)?)),
            None => None,
        };
        Ok(Thing {
            shape,
            twin,
            text: None,
        })
    }

    fn put_thing(&mut self, id: Id, thing: Thing) -> Outcomes<()> {
        let Id(kind, at) = id;
        let before = self.measured_points(id)?;
        *self
            .list(storage(kind))?
            .items
            .get_mut(at)
            .ok_or(Fault::Missing)? = thing.shape.0;
        if let (Some(storage), Some(shape)) = (twin(kind), thing.twin) {
            *self
                .list(storage)?
                .items
                .get_mut(at)
                .ok_or(Fault::Missing)? = shape.0;
        }
        if !before.is_empty() {
            self.pull_dimensions(id, &before)?;
        }
        Ok(())
    }

    fn change_thing(&mut self, id: Id, change: impl FnOnce(&mut Thing)) -> Outcomes<()> {
        let mut thing = self.thing_without_text(id)?;
        change(&mut thing);
        self.put_thing(id, thing)
    }

    /// Everything that belongs to a component or a polygon.
    fn members(&mut self, link_at: usize, group: usize) -> Outcomes<Vec<Id>> {
        let mut found = Vec::new();
        for (kind, storage) in KINDS {
            let list = self.list(storage)?;
            for (at, record) in list.items.iter().enumerate() {
                let wanted = u16::try_from(group).ok().filter(|g| *g != NONE);
                if wanted.is_some() && Shape::link_of(record, link_at) == wanted {
                    found.push(Id(kind, at));
                }
            }
        }
        Ok(found)
    }

    #[cfg(test)]
    pub fn members_of(&mut self, component: usize) -> Outcomes<Vec<Id>> {
        self.members(IN_COMPONENT, component)
    }

    /// What really moves when the user drags some objects. Pads and drawings of a component take
    /// all of it along while its primitives are locked, but its texts don't. Poured copper takes
    /// its polygon along.
    pub fn grouped(&mut self, ids: &[Id]) -> Outcomes<Vec<Id>> {
        let mut found = BTreeSet::new();
        for &id in ids {
            if matches!(id.0, COMPONENT | POLYGON | ROOM | ARRAY | DIMENSION) {
                found.insert(id);
                continue;
            }
            let shape = self.thing_without_text(id)?.shape;
            let component = link(&shape, IN_COMPONENT).filter(|_| id.0 != kind::TEXT);
            if let Some(polygon) = link(&shape, IN_POLYGON) {
                found.insert(Id(POLYGON, polygon));
            } else if let Some(component) = component
                && self.is_locked_together(component)?
            {
                found.insert(Id(COMPONENT, component));
            } else {
                found.insert(id);
            }
        }
        // A text that moves with its component shouldn't move twice.
        let whole: BTreeSet<_> = found
            .iter()
            .filter(|i| i.0 == COMPONENT)
            .map(|i| i.1)
            .collect();
        let mut kept = Vec::new();
        for id in found {
            let drawn = !matches!(id.0, COMPONENT | POLYGON | ROOM | ARRAY | DIMENSION);
            let owner = if drawn {
                self.thing(id)?.component()
            } else {
                None
            };
            if owner.is_none_or(|o| !whole.contains(&o)) {
                kept.push(id);
            }
        }
        Ok(kept)
    }

    fn is_locked_together(&mut self, component: usize) -> Outcomes<bool> {
        let fields = self.fields(COMPONENTS, component)?;
        Ok(!fields
            .get("PRIMITIVELOCK")
            .is_some_and(|v| v.eq_ignore_ascii_case("FALSE")))
    }

    /// Every record that a change to these objects touches.
    pub fn spread(&mut self, ids: &[Id]) -> Outcomes<Vec<Id>> {
        let mut all = Vec::new();
        // All groups at once, because a whole board has many.
        let groups = |kind| {
            ids.iter()
                .filter(move |id| id.0 == kind)
                .map(|id| id.1 as u16)
        };
        for (kind, link_at) in [(COMPONENT, IN_COMPONENT), (POLYGON, IN_POLYGON)] {
            let groups: BTreeSet<u16> = groups(kind).filter(|g| *g != NONE).collect();
            if groups.is_empty() {
                continue;
            }
            for (kind, storage) in KINDS {
                let records = self.list(storage)?.items.iter().enumerate();
                let is_own =
                    |r: &Record| Shape::link_of(r, link_at).is_some_and(|g| groups.contains(&g));
                all.extend(
                    records
                        .filter(|(_, r)| is_own(r))
                        .map(|(at, _)| Id(kind, at)),
                );
            }
        }
        let is_drawn = |id: &&Id| !matches!(id.0, COMPONENT | POLYGON | ROOM | ARRAY | DIMENSION);
        all.extend(ids.iter().filter(is_drawn));
        all.sort_unstable();
        all.dedup();
        Ok(all)
    }

    // Records of text.

    pub fn fields(&mut self, storage: &str, at: usize) -> Outcomes<Params> {
        let record = self.list(storage)?.items.get(at).and_then(Record::params);
        record.ok_or(Fault::Missing)
    }

    fn change_fields(
        &mut self,
        storage: &str,
        at: usize,
        change: impl FnOnce(&mut Params),
    ) -> Outcomes<()> {
        let mut fields = self.fields(storage, at)?;
        change(&mut fields);
        self.list(storage)?.items[at].set_params(&fields);
        Ok(())
    }

    /// The sizes of teardrops that newer files keep, and Altium's defaults for others.
    pub fn teardrop_options(&mut self) -> Outcomes<crate::TeardropOptions> {
        let fields = self.fields("Board6", 0)?;
        let mut options = crate::TeardropOptions::default();
        let read = |kind: &str, what: &str, into: &mut f64| {
            let value = fields.get(&teardrop_key(kind, what));
            let value = value.and_then(|v| v.trim().parse::<f64>().ok());
            *into = value.filter(|v| *v > 0.0).unwrap_or(*into);
        };
        let kinds = [
            ("VIAS", &mut options.vias),
            ("PADS", &mut options.pads),
            ("TJUNCTIONS", &mut options.junctions),
        ];
        for (kind, size) in kinds {
            if let Some(size) = size {
                read(kind, "LENGTH", &mut size.length);
                read(kind, "WIDTH", &mut size.width);
            }
        }
        if let Some(length) = &mut options.tracks {
            read("TRACKS", "LENGTH", length);
        }
        Ok(options)
    }

    /// Keeps the sizes in files that have them already.
    /// Where positions on the board are counted from.
    pub fn set_datum(&mut self, [x, y]: [f64; 2]) -> Outcomes<()> {
        self.change_fields("Board6", 0, |fields| {
            for (key, value) in [("ORIGINX", x), ("ORIGINY", y)] {
                match fields.has(key) {
                    true => stack::put(fields, key, &mil(value)),
                    false => fields.set(key, &mil(value)),
                }
            }
        })
    }

    pub fn keep_teardrop_options(&mut self, options: &crate::TeardropOptions) -> Outcomes<()> {
        let sizes = [
            ("VIAS", options.vias),
            ("PADS", options.pads),
            ("TJUNCTIONS", options.junctions),
        ];
        let sizes = sizes
            .into_iter()
            .filter_map(|(kind, size)| Some((kind, size?)));
        let mut wanted: Vec<_> = sizes
            .flat_map(|(k, s)| [(k, "LENGTH", s.length), (k, "WIDTH", s.width)])
            .collect();
        wanted.extend(options.tracks.map(|length| ("TRACKS", "LENGTH", length)));
        let old = self.fields("Board6", 0)?;
        wanted.retain(|(kind, what, value)| {
            let key = teardrop_key(kind, what);
            let old = old.get(&key).and_then(|v| v.trim().parse::<f64>().ok());
            old.is_some_and(|old| (old - value).abs() > 1e-6)
        });
        if wanted.is_empty() {
            return Ok(());
        }
        self.change_fields("Board6", 0, |fields| {
            for (kind, what, value) in wanted {
                stack::put(fields, &teardrop_key(kind, what), &format!("{value:.6}"));
            }
        })
    }

    pub fn net_named(&mut self, name: &str) -> Outcomes<Option<usize>> {
        let nets = self.list(NETS)?;
        let named = |r: &Record| {
            let own = r.params().and_then(|p| p.get("NAME"));
            own.is_some_and(|n| n.eq_ignore_ascii_case(name))
        };
        Ok(nets.items.iter().position(named))
    }

    /// Whether old tracks of a net stay when a connection is routed again.
    pub fn keeps_loops(&mut self, net: usize) -> Outcomes<bool> {
        let setting = self.fields(NETS, net)?.get("LOOPREMOVAL");
        Ok(setting.is_some_and(|v| v.eq_ignore_ascii_case("FALSE")))
    }

    /// The name of the net something is on.
    pub fn net_of(&mut self, thing: &Thing) -> Outcomes<Option<String>> {
        match link(&thing.shape, NET) {
            Some(net) => Ok(self.fields(NETS, net)?.get("NAME")),
            None => Ok(None),
        }
    }

    // Texts.

    /// The texts that don't fit into records, by their numbers, as they are in the file.
    fn packed_texts(&self) -> Vec<(u32, &[u8])> {
        let bytes = match self.streams.get(TEXTS) {
            Some(changed) => changed,
            None => match self.package.contents().streams.get(TEXTS) {
                Some(bytes) => bytes,
                None => return Vec::new(),
            },
        };
        let mut found = Vec::new();
        let mut rest = bytes.as_slice();
        while let Some((head, after)) = rest.split_first_chunk::<8>() {
            let word = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| head[at + i]));
            let length = word(4) as usize;
            // Empty ones have a length, but nothing after it.
            let taken = if length > 2 { length } else { 0 };
            let Some((text, after)) = after.split_at_checked(taken) else {
                break;
            };
            found.push((word(0), text));
            rest = after;
        }
        found
    }

    /// The texts of strings, by the number their records have.
    fn wide_texts(&self) -> Vec<(u32, String)> {
        let texts = self.packed_texts().into_iter();
        texts
            .map(|(number, text)| (number, Self::unpacked(text)))
            .collect()
    }

    fn unpacked(text: &[u8]) -> String {
        let (units, _) = text.as_chunks::<2>();
        let units: Vec<_> = units.iter().map(|u| u16::from_le_bytes(*u)).collect();
        let text = String::from_utf16_lossy(&units);
        text.trim_end_matches('\0').to_owned()
    }

    fn text(&self, shape: &Shape) -> Option<String> {
        let number = shape.wide_text().and_then(|n| u32::try_from(n).ok());
        let wide = number.and_then(|n| {
            let texts = self.packed_texts();
            let own = texts.into_iter().find(|(i, _)| *i == n);
            own.map(|(_, text)| Self::unpacked(text))
        });
        wide.or_else(|| shape.narrow_text())
    }

    /// Gives a string another text, under a number of its own.
    fn set_text(&mut self, shape: &mut Shape, text: &str) {
        shape.set_narrow_text(text);
        let texts = self.packed_texts();
        let number = texts.iter().map(|(i, _)| i + 1).max().unwrap_or(0);
        let count = texts.len() as u32 + 1;
        let units: Vec<u8> = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        if !self.streams.contains_key(TEXTS) {
            let old = self.package.contents().streams.get(TEXTS).cloned();
            self.streams
                .insert(TEXTS.to_owned(), old.unwrap_or_default());
        }
        let bytes = self.streams.entry(TEXTS.to_owned()).or_default();
        bytes.extend(number.to_le_bytes());
        bytes.extend((units.len() as u32).to_le_bytes());
        if units.len() > 2 {
            bytes.extend(units);
        }
        self.streams.insert(
            "/WideStrings6/Header".to_owned(),
            count.to_le_bytes().to_vec(),
        );
        shape.set_wide_text(number as i32);
    }

    // Changes.

    pub fn set_field(&mut self, id: Id, key: &str, value: &FieldValue) -> Outcomes<()> {
        match (id, key, value) {
            (Id(COMPONENT, at), _, _) => return self.set_component_field(at, key, value),
            (Id(POLYGON, at), _, _) => self.set_polygon_field(at, key, value)?,
            (Id(ROOM, at), _, _) => return self.set_room_field(at, key, value),
            (Id(ARRAY, at), _, _) => return self.set_array_field(at, key, value),
            (Id(DIMENSION, at), _, _) => return self.set_dimension_field(at, key, value),
            (_, "Net", FieldValue::Choice(net)) => {
                let net = usize::try_from(*net).ok();
                let count = self.list(NETS)?.items.len();
                if net.is_some_and(|n| n >= count) {
                    return Err(Fault::Field("Net".to_owned()));
                }
                self.change_thing(id, |thing| {
                    set_link(&mut thing.shape, NET, net);
                    if let Some(twin) = &mut thing.twin {
                        set_link(twin, NET, net);
                    }
                })?;
            }
            (Id(kind::TEXT, _), "Text", FieldValue::Text(text)) => {
                if text.is_empty() {
                    return Err(Fault::Field("A string without text".to_owned()));
                }
                let mut thing = self.thing(id)?;
                self.set_text(&mut thing.shape, text);
                self.put_thing(id, thing)?;
            }
            _ => {
                let mut thing = self.thing(id)?;
                thing.shape.set_field(key, value)?;
                let is_shared = key.starts_with("Keepout")
                    || matches!(
                        key,
                        "Layer" | "Kind" | "Locked" | "STANDOFFHEIGHT" | "OVERALLHEIGHT"
                    );
                if let Some(twin) = thing.twin.as_mut().filter(|_| is_shared) {
                    twin.set_field(key, value)?;
                }
                if model::STANCE.contains(&key) && thing.shape.has_step() {
                    let wanted = thing.shape.model().unwrap_or_default();
                    let package = &self.package.contents().streams;
                    let stream = |path: &str| {
                        let own = self.streams.get(path).or_else(|| package.get(path));
                        own.map(Vec::as_slice)
                    };
                    let points = model::points_in(stream, "/Models", &wanted);
                    let points = points.ok_or(Fault::NoModel)?;
                    thing.shape.settle(&points, model::standoff(key, value));
                    if thing.twin.is_some() {
                        thing.twin = outline::twin_of(&thing.shape);
                    }
                }
                self.put_thing(id, thing)?;
            }
        }
        self.forget_violations(&[id])
    }

    fn set_component_field(&mut self, at: usize, key: &str, value: &FieldValue) -> Outcomes<()> {
        let flag = |on: bool| if on { "TRUE" } else { "FALSE" };
        let field = match (key, value) {
            ("Location", FieldValue::Point(to)) => {
                let (x, y) = self.origin(at)?;
                let by = [to[0] - x, to[1] - y];
                return self.transform(&[Id(COMPONENT, at)], &[Motion::Move { by }], false);
            }
            ("Rotation", FieldValue::Angle(to)) => return self.turn_component(at, *to),
            ("Locked", FieldValue::Flag(on)) => ("LOCKED", flag(*on)),
            ("PrimitivesLocked", FieldValue::Flag(on)) => ("PRIMITIVELOCK", flag(*on)),
            ("NameOn", FieldValue::Flag(on)) => ("NAMEON", flag(*on)),
            ("CommentOn", FieldValue::Flag(on)) => ("COMMENTON", flag(*on)),
            _ => return Err(Fault::Field(key.to_owned())),
        };
        self.change_fields(COMPONENTS, at, |p| p.set(field.0, field.1))
    }

    /// The position of a component, in mils.
    pub fn origin(&mut self, component: usize) -> Outcomes<(f64, f64)> {
        let fields = self.fields(COMPONENTS, component)?;
        Ok((mils_of(&fields, "X"), mils_of(&fields, "Y")))
    }

    /// Something from [`Self::grouped`] as a thing to line up. Only polygons know their bounds.
    pub fn unit(&mut self, id: Id) -> Outcomes<Unit> {
        let storage = match id.0 {
            COMPONENT => COMPONENTS,
            POLYGON => POLYGONS,
            ROOM => rule::RULES,
            ARRAY => ARRAYS,
            DIMENSION => dimension::DIMENSIONS,
            _ => return Ok(self.thing_without_text(id)?.shape.unit()),
        };
        let fields = self.fields(storage, id.1)?;
        let locked = fields.get("LOCKED");
        let locked = locked.is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
        if id.0 == COMPONENT {
            let (x, y) = self.origin(id.1)?;
            return Ok(Unit {
                bounds: None,
                anchor: Some([x, y]),
                locked,
            });
        }
        // Its copper may cover only a part of it.
        let outline = match id.0 {
            ARRAY => corners(&fields).to_vec(),
            DIMENSION => vec![
                [mils_of(&fields, "LX"), mils_of(&fields, "LY")],
                [mils_of(&fields, "HX"), mils_of(&fields, "HY")],
            ],
            _ => Settings::read(None, 0, &fields).outline,
        };
        Ok(Unit {
            bounds: align::around(&outline),
            anchor: outline.first().copied(),
            locked,
        })
    }

    /// Moves things, and turns them over to the other side of the board if asked to.
    pub fn transform(&mut self, ids: &[Id], motions: &[Motion], side: bool) -> Outcomes<()> {
        let pairs = if side {
            self.layer_pairs()?
        } else {
            HashMap::new()
        };
        if side && ids.iter().any(|id| id.0 == ARRAY) {
            return Err(Fault::ArrayFlip);
        }
        let all = self.spread(ids)?;
        let measured = self.leave_dimensions(&all, ids)?;
        for &id in &all {
            self.change_thing(id, |thing| {
                motions.iter().for_each(|m| thing.apply(*m));
                if side {
                    thing.flip_side(&pairs);
                }
            })?;
        }
        for &id in ids {
            match id {
                Id(COMPONENT, at) => self.change_fields(COMPONENTS, at, |fields| {
                    motions
                        .iter()
                        .for_each(|m| place::move_component(fields, *m));
                    if side {
                        place::flip_component(fields);
                    }
                })?,
                Id(POLYGON, at) => self.change_fields(POLYGONS, at, |fields| {
                    motions.iter().for_each(|m| place::move_polygon(fields, *m));
                    if side {
                        place::flip_polygon(fields);
                    }
                })?,
                Id(ROOM, at) => self.change_fields(rule::RULES, at, |fields| {
                    motions.iter().for_each(|m| place::move_polygon(fields, *m));
                    if side {
                        place::flip_polygon(fields);
                    }
                })?,
                Id(ARRAY, at) => self.move_array(at, motions)?,
                Id(DIMENSION, at) => self.move_dimension(at, motions, &all)?,
                _ => {}
            }
        }
        self.move_measured(&measured, motions)?;
        self.forget_violations(&all)
    }

    /// Which layers swap when something goes to the other side.
    fn layer_pairs(&mut self) -> Outcomes<HashMap<i32, i32>> {
        let mut found = vec![
            (layers::TOP, layers::BOTTOM),
            (layers::TOP_OVERLAY, layers::BOTTOM_OVERLAY),
            (layers::TOP_PASTE, layers::BOTTOM_PASTE),
            (layers::TOP_SOLDER, layers::BOTTOM_SOLDER),
        ];
        let fields = self.fields("Board6", 0)?;
        // Pairs of mechanical layers, by their names. The last one can have a line end behind it.
        let mechanical = |key: String| {
            let name = fields.get(&key)?;
            name.trim()
                .strip_prefix("MECHANICAL")?
                .parse::<i32>()
                .ok()?;
            Some(layers::by_name(name.trim(), layers::BOARD)).filter(|l| *l != layers::BOARD)
        };
        for pair in (0..).take_while(|i| fields.has(&format!("MECHPAIR{i}L1"))) {
            let [one, other] = [1, 2].map(|side| mechanical(format!("MECHPAIR{pair}L{side}")));
            found.extend(one.zip(other));
        }
        // They are also pairs if both have the same purpose, such as `AssemblyTop` and `AssemblyBottom`.
        let mut kinds: BTreeMap<String, i32> = BTreeMap::new();
        for key in fields.keys().filter(|key| key.ends_with("MECHKIND")) {
            let start = key.trim_end_matches("MECHKIND");
            let id = fields.get(&format!("{start}LAYERID"));
            let layer = match id.and_then(|id| id.trim().parse().ok()) {
                Some(id) => layers::from_v7(id),
                // The oldest list has the number of the layer in the name of the field.
                None => start.strip_prefix("LAYER").and_then(|n| n.parse().ok()),
            };
            if let (Some(layer), Some(kind)) = (layer, fields.get(&key)) {
                kinds.insert(kind.trim().to_owned(), layer);
            }
        }
        for (kind, top) in &kinds {
            let other = kind.strip_suffix("Top").map(|k| format!("{k}Bottom"));
            let is_new = |layer: &i32| !found.iter().any(|(a, b)| a == layer || b == layer);
            if let Some(bottom) = other.and_then(|k| kinds.get(&k))
                && is_new(top)
                && is_new(bottom)
            {
                found.push((*top, *bottom));
            }
        }
        let both = found.into_iter().flat_map(|(a, b)| [(a, b), (b, a)]);
        Ok(both.collect())
    }

    pub fn reshape(&mut self, id: Id, handle: usize, to: (i32, i32)) -> Outcomes<()> {
        let mut thing = self.thing(id)?;
        if thing.component().is_some() || link(&thing.shape, IN_POLYGON).is_some() {
            return Err(Fault::ReadOnly);
        }
        thing.shape.reshape(handle, to)?;
        if thing.twin.is_some() {
            thing.twin = outline::twin_of(&thing.shape);
        }
        self.put_thing(id, thing)?;
        self.forget_violations(&[id])
    }

    /// Adds objects on top of the others and returns where they are.
    pub fn add(&mut self, things: Vec<Thing>) -> Outcomes<Vec<Id>> {
        let mut added = Vec::new();
        for mut thing in things {
            let kind = thing.shape.kind();
            if let Some(text) = thing.text.take() {
                self.set_text(&mut thing.shape, &text);
            }
            // The other records of the kind say which version's fields they have.
            let list = self.list(storage(kind))?;
            if let Some(like) = list.items.first() {
                thing.shape.match_version(like);
            }
            let id = Id(kind, list.items.len());
            list.items.push(thing.shape.0.clone());
            if let Some(storage) = twin(kind).filter(|t| self.has(t)) {
                let own = thing.twin.or_else(|| outline::twin_of(&thing.shape));
                let own = own.ok_or(Fault::Unreadable)?;
                self.list(storage)?.items.push(own.0);
            }
            self.add_id(id)?;
            self.add_guid(kind, id.1);
            added.push(id);
        }
        Ok(added)
    }

    /// Lists an object's id, if ids of its kind are listed.
    fn add_id(&mut self, Id(kind, at): Id) -> Outcomes<()> {
        let name = Shape::id_name_of(kind).unwrap_or_default();
        if !self.has(IDS) || kind != kind::PAD {
            return Ok(());
        }
        let list = self.list(IDS)?;
        let is_pad = |r: &Record| {
            r.params()
                .is_some_and(|p| p.get("PRIMITIVEOBJECTID").as_deref() == Some(name))
        };
        let place = list
            .items
            .iter()
            .rposition(is_pad)
            .map_or(list.items.len(), |i| i + 1);
        let id = unique_id();
        let fields = format!("PRIMITIVEINDEX={at}|PRIMITIVEOBJECTID={name}|UNIQUEID={id}\0");
        let record = Record::from_params(&Params::parse(fields.as_bytes()));
        list.items.insert(place, record);
        Ok(())
    }

    /// Removes objects, and components and polygons with all that belongs to them.
    pub fn remove(&mut self, ids: &[Id]) -> Outcomes<()> {
        let all = self.spread(ids)?;
        let rooms: BTreeSet<_> = ids.iter().filter(|i| i.0 == ROOM).map(|i| i.1).collect();
        if !rooms.is_empty() {
            self.remove_rules(&rooms, &BTreeSet::new())?;
        }
        let arrays: BTreeSet<_> = ids.iter().filter(|i| i.0 == ARRAY).map(|i| i.1).collect();
        if !arrays.is_empty() {
            retain(self.list(ARRAYS)?, &arrays);
        }
        let dimensions = ids.iter().filter(|i| i.0 == DIMENSION);
        let dimensions: BTreeSet<_> = dimensions.map(|i| i.1).collect();
        if !dimensions.is_empty() {
            retain(self.list(dimension::DIMENSIONS)?, &dimensions);
        }
        for (group, storage, link_at) in [
            (COMPONENT, COMPONENTS, IN_COMPONENT),
            (POLYGON, POLYGONS, IN_POLYGON),
        ] {
            let gone: BTreeSet<_> = ids.iter().filter(|i| i.0 == group).map(|i| i.1).collect();
            if gone.is_empty() {
                continue;
            }
            if group == COMPONENT {
                self.leave_classes(&gone)?;
            }
            retain(self.list(storage)?, &gone);
            for (kind, storage) in KINDS {
                for storage in [Some(storage), twin(kind)].into_iter().flatten() {
                    if !self.has(storage) {
                        continue;
                    }
                    for record in &mut self.list(storage)?.items {
                        let old = Shape::link_of(record, link_at);
                        if let Some(old) = old {
                            let new = position_after(&gone, usize::from(old));
                            Shape::set_link_of(record, link_at, new);
                        }
                    }
                }
            }
            self.follow(group, &gone)?;
        }
        for (kind, storage) in KINDS {
            let gone: BTreeSet<_> = all.iter().filter(|i| i.0 == kind).map(|i| i.1).collect();
            if gone.is_empty() {
                continue;
            }
            retain(self.list(storage)?, &gone);
            if let Some(twin) = twin(kind).filter(|t| self.has(t)) {
                retain(self.list(twin)?, &gone);
            }
            self.follow(kind, &gone)?;
        }
        Ok(())
    }

    /// Takes the designators of components out of the classes that list them.
    fn leave_classes(&mut self, gone: &BTreeSet<usize>) -> Outcomes<()> {
        let mut names = BTreeSet::new();
        for &at in gone {
            names.insert(self.designator(at)?);
        }
        self.leave_class("1", &names)
    }

    /// Takes names out of the classes of a kind: `0` for nets, `1` for components.
    fn leave_class(&mut self, kind: &str, names: &BTreeSet<String>) -> Outcomes<()> {
        if !self.has("Classes6") {
            return Ok(());
        }
        for record in &mut self.list("Classes6")?.items {
            let Some(mut fields) = record.params() else {
                continue;
            };
            if fields.get("KIND").as_deref() != Some(kind) {
                continue;
            }
            let members: Vec<_> = (0..).map_while(|n| fields.get(&format!("M{n}"))).collect();
            let kept: Vec<_> = members.iter().filter(|m| !names.contains(*m)).collect();
            if kept.len() == members.len() {
                continue;
            }
            for (n, name) in kept.iter().enumerate() {
                fields.set(&format!("M{n}"), name);
            }
            (kept.len()..members.len()).for_each(|n| {
                fields.remove(&format!("M{n}"));
            });
            record.set_params(&fields);
        }
        Ok(())
    }

    /// What a component is called on the board.
    pub fn designator(&mut self, component: usize) -> Outcomes<String> {
        let count = self.list(storage(kind::TEXT))?.items.len();
        for at in 0..count {
            let record = &self.list(storage(kind::TEXT))?.items[at];
            let shape = Shape(record.clone());
            if link(&shape, IN_COMPONENT) == Some(component)
                && shape.is_designator()
                && let Some(text) = self.text(&shape).filter(|t| !t.starts_with('.'))
            {
                return Ok(text);
            }
        }
        let fields = self.fields(COMPONENTS, component)?;
        Ok(fields.get("SOURCEDESIGNATOR").unwrap_or_default())
    }

    /// Keeps the lists that refer to a kind of object in step after some of them went.
    fn follow(&mut self, kind: u8, gone: &BTreeSet<usize>) -> Outcomes<()> {
        for storage in [IDS, EXTENDED] {
            if self.has(storage) {
                let fields = [("PRIMITIVEOBJECTID", "PRIMITIVEINDEX")];
                follow_in(self.list(storage)?, &fields, kind, gone);
            }
        }
        for storage in self.violations() {
            let fields = [("PRIM1ID", "PRIM1INDEX"), ("PRIM2ID", "PRIM2INDEX")];
            follow_in(self.list(&storage)?, &fields, kind, gone);
        }
        if self.has(WAIVED) {
            let fields = [("PRIM1KIND", "PRIM1INDEX"), ("PRIM2KIND", "PRIM2INDEX")];
            follow_in(self.list(WAIVED)?, &fields, kind, gone);
        }
        if kind == kind::PAD {
            for storage in ["Regions6", "ShapeBasedRegions6"] {
                if self.has(storage) {
                    for record in &mut self.list(storage)?.items {
                        Shape::follow_pad(record, |pad| position_after(gone, pad));
                    }
                }
            }
        }
        self.follow_guids(kind, gone);
        self.follow_in_dimensions(kind, gone)?;
        if kind == COMPONENT {
            self.follow_parameters(gone)?;
        }
        Ok(())
    }

    fn violations(&self) -> Vec<String> {
        let streams = self.package.contents().streams.iter();
        let storages = streams.filter(|(_, bytes)| !bytes.is_empty());
        let storages = storages.filter_map(|(path, _)| {
            let storage = path.strip_prefix('/')?.strip_suffix("/Data")?;
            // Long names are cut off.
            let is_one = storage.starts_with('T') && storage.contains("Viola");
            is_one.then(|| storage.to_owned())
        });
        storages.collect()
    }

    /// Removes the marks of rule violations on objects that have changed since.
    fn forget_violations(&mut self, ids: &[Id]) -> Outcomes<()> {
        let ids: BTreeSet<_> = ids.iter().copied().collect();
        for storage in self.violations() {
            let list = self.list(&storage)?;
            list.items.retain(|record| {
                let Some(fields) = record.params() else {
                    return true;
                };
                let on = |name: &str, at: &str| {
                    let kind = fields.get(name).and_then(|n| kind_named(&n))?;
                    Some(Id(kind, fields.get(at)?.trim().parse().ok()?))
                };
                let marked = [on("PRIM1ID", "PRIM1INDEX"), on("PRIM2ID", "PRIM2INDEX")];
                !marked.into_iter().flatten().any(|id| ids.contains(&id))
            });
        }
        Ok(())
    }

    /// A small board with only some of the objects, for drawing them alone. Returns its streams,
    /// and which record each of its objects is.
    pub fn excerpt(&mut self, ids: &[Id]) -> Outcomes<BTreeMap<String, Vec<u8>>> {
        let all = self.spread(ids)?;
        let mut streams = BTreeMap::new();
        for (kind, storage) in KINDS {
            let wanted: Vec<_> = all.iter().filter(|i| i.0 == kind).map(|i| i.1).collect();
            for storage in [Some(storage), twin(kind)].into_iter().flatten() {
                if !self.has(storage) {
                    continue;
                }
                let list = self.list(storage)?;
                let items = wanted.iter().filter_map(|&at| list.items.get(at).cloned());
                let some = Records {
                    layout: list.layout,
                    items: items.collect(),
                };
                streams.insert(data(storage), some.to_bytes());
            }
        }
        let shared = [
            COMPONENTS,
            POLYGONS,
            NETS,
            dimension::DIMENSIONS,
            "Rules6",
            "Board6",
        ];
        for path in shared.map(data).into_iter().chain([TEXTS.to_owned()]) {
            let storage = path.trim_start_matches('/').trim_end_matches("/Data");
            let bytes = match (self.lists.get(storage), self.streams.get(&path)) {
                (Some(records), _) => Some(records.to_bytes()),
                (None, Some(bytes)) => Some(bytes.clone()),
                _ => self.package.contents().streams.get(&path).cloned(),
            };
            streams.extend(bytes.map(|b| (path, b)));
        }
        Ok(streams)
    }
}

/// Where something is once others are gone. `None` if it is one of them.
fn position_after(gone: &BTreeSet<usize>, at: usize) -> Option<usize> {
    (!gone.contains(&at)).then(|| at - gone.range(..at).count())
}

fn retain(list: &mut Records, gone: &BTreeSet<usize>) {
    let mut at = 0;
    list.items.retain(|_| {
        at += 1;
        !gone.contains(&(at - 1))
    });
}

/// Renumbers the positions in a list, and removes entries about what is gone.
fn follow_in(list: &mut Records, pairs: &[(&str, &str)], kind: u8, gone: &BTreeSet<usize>) {
    list.items.retain_mut(|record| {
        let Some(mut fields) = record.params() else {
            return true;
        };
        let mut changed = false;
        for (name, at) in pairs {
            let about = fields.get(name).and_then(|n| kind_named(&n));
            let position = fields.get(at).and_then(|a| a.trim().parse().ok());
            let (Some(about), Some(position)) = (about, position) else {
                continue;
            };
            if about != kind {
                continue;
            }
            match position_after(gone, position) {
                None => return false,
                Some(new) if new != position => {
                    fields.set(at, &new.to_string());
                    changed = true;
                }
                Some(_) => {}
            }
        }
        if changed {
            record.set_params(&fields);
        }
        true
    });
}

/// A length in the fields of a record, in mils.
/// Newer files write a polygon's name as the numbers of its letters: `71,78,68` for `GND`.
pub(crate) fn polygon_name(name: Option<&str>) -> Option<String> {
    let name = name?;
    let letters = name
        .split(',')
        .map(|n| n.trim().parse().ok().and_then(char::from_u32));
    let letters: Option<String> = letters.collect();
    Some(letters.unwrap_or_else(|| name.to_owned()))
}

pub(crate) fn mils_of(fields: &Params, key: &str) -> f64 {
    let text = fields.get(key).unwrap_or_default();
    text.trim().trim_end_matches("mil").parse().unwrap_or(0.0)
}

fn set_mils(fields: &mut Params, key: &str, value: f64) {
    fields.set(key, &mil(value));
}

/// Makes a drawn object, on a certain net if there is one.
pub(crate) fn build(item: &crate::NewItem) -> Outcomes<Thing> {
    let object = footprint::build(item)?;
    Ok(Thing {
        shape: object.shape,
        twin: None,
        text: object.text,
    })
}
