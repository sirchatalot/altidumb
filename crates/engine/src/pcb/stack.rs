//! The layer stack of a board, which files describe up to four times: as a chain of old layer
//! numbers, as two lists, and in newer files as XML of the Layer Stack Manager. See
//! `docs/FILE_FORMAT.md`.

use std::collections::{BTreeMap, BTreeSet};

use altium_io::{Field, Params};
use serde::{Deserialize, Serialize};

use super::Board;
use super::stack_xml;
use crate::edit::Fault;
use crate::footprint::{guid_text, mil};
use crate::layers;
use crate::library::Outcomes;

pub(super) const BOARD: &str = "Board6";
pub(super) const NO_NET: &str = "(No Net)";
/// What it says instead of a net if the parts of a plane have different ones.
pub(super) const MULTIPLE: &str = "(Multiple Nets)";
const DETAILS: &str = "V9_STACKCUSTOMDATA";

/// What a layer of a board is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayerKind {
    Signal,
    Plane,
    /// Between copper, without saying more.
    Dielectric,
    Core,
    Prepreg,
    SolderMask,
    Overlay,
    Paste,
}

/// A layer of the stack, from top to bottom.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackLayer {
    /// Its number in newer files. `None` for a new one.
    pub id: Option<u32>,
    pub kind: LayerKind,
    pub name: String,
    /// Mils. Overlays and paste have none.
    pub thickness: Option<f64>,
    pub material: Option<String>,
    /// The dielectric constant and the loss tangent.
    pub constant: Option<f64>,
    pub loss: Option<f64>,
    /// The net of an internal plane.
    pub net: Option<String>,
    /// How far a plane ends from the board's edge, in mils.
    #[serde(default)]
    pub pullback: Option<f64>,
}

impl LayerKind {
    pub fn is_copper(self) -> bool {
        matches!(self, Self::Signal | Self::Plane)
    }

    pub(super) fn is_dielectric(self) -> bool {
        matches!(self, Self::Dielectric | Self::Core | Self::Prepreg)
    }

    fn of(id: u32, dielectric: &str) -> Option<Self> {
        Some(match (id >> 16, id & 0xFFFF) {
            (0x0100, _) => Self::Signal,
            (0x0101, _) => Self::Plane,
            (0x0104, _) => match dielectric.trim() {
                "1" => Self::Core,
                "2" => Self::Prepreg,
                _ => Self::Dielectric,
            },
            (0x0103, 6 | 7) => Self::Overlay,
            (0x0103, 8 | 9) => Self::Paste,
            (0x0103, 10 | 11) => Self::SolderMask,
            _ => return None,
        })
    }

    /// `DIELTYPE` in files.
    fn number(self) -> &'static str {
        match self {
            Self::Core => "1",
            Self::Prepreg => "2",
            Self::SolderMask => "3",
            _ => "0",
        }
    }
}

const TOP: u32 = 0x0100_0001;
const BOTTOM: u32 = 0x0100_FFFF;

/// The number of a layer in older files, if it is copper.
pub fn old_number(id: u32) -> Option<i32> {
    layers::from_v7(id.into()).filter(|l| matches!(l, 1..=32 | 39..=54))
}

/// One layer in one of the lists.
#[derive(Debug, Clone, Default)]
struct Entry(Vec<Field>);

impl Entry {
    fn get(&self, name: &str) -> Option<String> {
        let mut own = self.0.iter().filter(|f| f.name == name);
        // The UTF-8 copy is better.
        let first = own.next()?;
        Some(own.find(|f| f.is_copy).unwrap_or(first).text())
    }

    fn set(&mut self, name: &str, value: &str) {
        if self.get(name).as_deref() == Some(value) {
            return;
        }
        let place = self.0.iter().position(|f| f.name == name);
        self.0.retain(|f| f.name != name);
        let place = place.unwrap_or(self.0.len());
        self.0.splice(place..place, Field::new(name, value));
    }

    fn id(&self, sep: &str) -> Option<u32> {
        self.get(&format!("{sep}LAYERID"))?.trim().parse().ok()
    }

    /// Fields that say which part of the board the layer belongs to.
    fn is_context(field: &Field) -> bool {
        field.name.starts_with("_{")
    }

    fn contexts(&self) -> Vec<Field> {
        self.0
            .iter()
            .filter(|f| Self::is_context(f))
            .cloned()
            .collect()
    }
}

/// A list of layers: `LAYER_V8_3NAME`, or `V9_STACK_LAYER3_NAME` with a line in between.
struct List {
    start: &'static str,
    separator: &'static str,
    place: usize,
    entries: Vec<Entry>,
}

const OLDER: (&str, &str) = ("LAYER_V8_", "");
const NEWER: (&str, &str) = ("V9_STACK_LAYER", "_");
const CACHE: (&str, &str) = ("V9_CACHE_LAYER", "_");

impl List {
    /// Takes a list out of the fields. `None` if there is none, or it isn't in order.
    fn take(fields: &mut Params, (start, separator): (&'static str, &'static str)) -> Option<Self> {
        let (place, all) = fields.take_list(start)?;
        let mut entries: Vec<Entry> = Vec::new();
        for mut field in all {
            let digits = field.name.bytes().take_while(u8::is_ascii_digit).count();
            let number: usize = field.name[..digits].parse().ok()?;
            field.name.drain(..digits);
            if number == entries.len() {
                entries.push(Entry::default());
            }
            if number + 1 != entries.len() {
                return None;
            }
            entries[number].0.push(field);
        }
        Some(Self {
            start,
            separator,
            place,
            entries,
        })
    }

    fn put(self, fields: &mut Params) {
        let entries = self.entries.into_iter().enumerate();
        let all = entries.flat_map(|(number, entry)| {
            entry.0.into_iter().map(move |field| Field {
                name: format!("{number}{}", field.name),
                ..field
            })
        });
        fields.put_list(self.place, self.start, all.collect());
    }

    fn layer(&self, entry: &Entry) -> Option<StackLayer> {
        let get = |name: &str| entry.get(&format!("{}{name}", self.separator));
        let id = entry.id(self.separator)?;
        let kind = LayerKind::of(id, &get("DIELTYPE").unwrap_or_default())?;
        let number = |name: &str| get(name)?.trim().trim_end_matches("mil").parse().ok();
        Some(StackLayer {
            id: Some(id),
            kind,
            name: get("NAME").unwrap_or_default(),
            thickness: number("COPTHICK").or_else(|| number("DIELHEIGHT")),
            material: get("DIELMATERIAL"),
            constant: number("DIELCONST"),
            loss: number("DIELLOSSTANGENT"),
            net: None,
            pullback: number("PULLBACKDISTANCE").filter(|_| kind == LayerKind::Plane),
        })
    }

    /// How many entries at the start are the stack. Drawing layers follow in the older list.
    fn stack_size(&self) -> usize {
        let is_in_stack = |e: &&Entry| self.layer(e).is_some() && e.get("MECHENABLED").is_none();
        self.entries.iter().take_while(is_in_stack).count()
    }

    /// Writes what a layer is into its entry.
    fn write(&self, entry: &mut Entry, layer: &StackLayer, id: u32) {
        let sep = self.separator;
        let old = self.layer(entry);
        let old = old.as_ref();
        let mut set = |name: &str, value: String| entry.set(&format!("{sep}{name}"), &value);
        set("LAYERID", id.to_string());
        if old.is_none_or(|o| o.name != layer.name) {
            set("NAME", layer.name.clone());
        }
        let is_new = |of: fn(&StackLayer) -> Option<f64>| {
            of(layer).filter(|new| old.and_then(of).is_none_or(|old| old != *new))
        };
        if let Some(thickness) = is_new(|l| l.thickness) {
            let name = if layer.kind.is_copper() {
                "COPTHICK"
            } else {
                "DIELHEIGHT"
            };
            set(name, mil(thickness));
        }
        if let Some(pullback) = is_new(|l| l.pullback) {
            set("PULLBACKDISTANCE", mil(pullback));
        }
        if !layer.kind.is_dielectric() && layer.kind != LayerKind::SolderMask {
            return;
        }
        if old.is_none_or(|o| o.kind != layer.kind) {
            set("DIELTYPE", layer.kind.number().to_owned());
        }
        if let Some(constant) = is_new(|l| l.constant) {
            set("DIELCONST", format!("{constant:.3}"));
        }
        if let Some(material) = &layer.material
            && old.is_none_or(|o| o.material.as_ref() != Some(material))
        {
            set("DIELMATERIAL", material.clone());
        }
        if let Some(loss) = is_new(|l| l.loss) {
            set("DIELLOSSTANGENT", format!("{loss:.3}"));
        } else if layer.loss.is_none() {
            entry
                .0
                .retain(|f| f.name != format!("{sep}DIELLOSSTANGENT"));
        }
    }
}

/// Reads the stack from the fields of a board.
fn read(fields: &Params) -> Option<Vec<StackLayer>> {
    let mut rest = fields.clone();
    let list = List::take(&mut rest, NEWER).or_else(|| List::take(&mut rest, OLDER))?;
    let entries = &list.entries[..list.stack_size()];
    let mut stack: Vec<_> = entries.iter().filter_map(|e| list.layer(e)).collect();
    for layer in stack.iter_mut().filter(|l| l.kind == LayerKind::Plane) {
        let number = layer.id.unwrap_or_default() & 0xFFFF;
        let net = fields.get(&format!("PLANE{number}NETNAME"));
        let net = net.map(|n| n.trim_end_matches('\r').to_owned());
        layer.net = net.filter(|n| !n.is_empty() && n != NO_NET);
    }
    Some(stack)
}

/// The stack from fields that were read already, and how long signals take on its layers, in
/// picoseconds for each mil, as far as the impedance profiles say.
pub fn read_all(fields: &[(String, String)]) -> (Vec<StackLayer>, BTreeMap<i32, f64>) {
    let is_about = |key: &str| {
        let starts = ["V9_STACK", "LAYER_V8_", "PLANE"];
        starts.iter().any(|start| key.starts_with(start))
    };
    let own = fields.iter().filter(|(key, _)| is_about(key));
    let text: String = own.map(|(key, value)| format!("|{key}={value}")).collect();
    let fields = Params::parse(text.as_bytes());
    let stack = read(&fields).unwrap_or_default();
    let details = fields.get(DETAILS).and_then(|d| stack_xml::unpack(&d));
    let by_id = details.map(|d| stack_xml::delays(&d)).unwrap_or_default();
    let mut delays = BTreeMap::new();
    for (place, layer) in stack.iter().enumerate() {
        let guid = fields.get(&format!("V9_STACK_LAYER{place}_ID"));
        let delay = guid.and_then(|g| by_id.get(&stack_xml::plain(&g)).copied());
        if let (Some(number), Some(delay)) = (layer.id.and_then(old_number), delay) {
            delays.insert(number, delay);
        }
    }
    (stack, delays)
}

/// Says what is wrong with a stack.
fn problem(stack: &[StackLayer], now: &[StackLayer]) -> Option<&'static str> {
    let copper: Vec<_> = stack.iter().filter(|l| l.kind.is_copper()).collect();
    let ends = [copper.first(), copper.last()].map(|l| l.and_then(|l| l.id));
    if ends != [Some(TOP), Some(BOTTOM)] {
        return Some("the top and bottom layers have to stay outside");
    }
    let count = |kind| stack.iter().filter(|l| l.kind == kind).count();
    if count(LayerKind::Signal) > 32 {
        return Some("there can't be more than 32 signal layers");
    }
    if count(LayerKind::Plane) > 16 {
        return Some("there can't be more than 16 internal planes");
    }
    // Copper and what is between it.
    let inside = stack.iter().skip_while(|l| l.id != Some(TOP));
    let mut before = LayerKind::Dielectric;
    for layer in inside {
        if layer.id == Some(BOTTOM) && before.is_copper()
            || before.is_copper() && layer.kind.is_copper()
        {
            return Some("copper layers need a dielectric between them");
        }
        before = layer.kind;
        if layer.id == Some(BOTTOM) {
            break;
        }
    }
    let outside = |stack: &[StackLayer]| {
        let is_outer = |l: &&StackLayer| !l.kind.is_copper() && !l.kind.is_dielectric();
        stack
            .iter()
            .filter(is_outer)
            .map(|l| l.id)
            .collect::<Vec<_>>()
    };
    if outside(stack) != outside(now) {
        return Some("overlays and masks can't be added, moved or removed");
    }
    let place = |id| stack.iter().position(|l: &StackLayer| l.id == Some(id));
    let (top, bottom) = (place(TOP), place(BOTTOM));
    let is_out = |(i, l): (usize, &StackLayer)| {
        let is_within = Some(i) > top && Some(i) < bottom;
        l.kind.is_dielectric() && !is_within
    };
    if stack.iter().enumerate().any(is_out) {
        return Some("dielectrics have to be between copper layers");
    }
    let mut ids = BTreeSet::new();
    if !stack.iter().filter_map(|l| l.id).all(|id| ids.insert(id)) {
        return Some("a layer is there twice");
    }
    if stack
        .iter()
        .any(|l| l.name.trim().is_empty() || l.name.contains(['|', '\0']))
    {
        return Some("every layer needs a name");
    }
    let is_bad = |v: Option<f64>| v.is_some_and(|v| !v.is_finite() || v < 0.0);
    if stack
        .iter()
        .any(|l| is_bad(l.thickness) || is_bad(l.constant) || is_bad(l.loss) || is_bad(l.pullback))
    {
        return Some("thicknesses and constants can't be negative");
    }
    None
}

impl Board<'_> {
    /// Connects all of an internal plane, counting from 1, to a net.
    pub fn set_plane(&mut self, number: i32, net: Option<&str>) -> Outcomes<()> {
        self.change_fields(BOARD, 0, |fields| {
            put(
                fields,
                &format!("PLANE{number}NETNAME"),
                net.unwrap_or(NO_NET),
            );
        })
    }

    pub fn stack(&mut self) -> Outcomes<Vec<StackLayer>> {
        read(&self.fields(BOARD, 0)?).ok_or(Fault::ReadOnly)
    }

    /// Gives a board another stack. New layers get numbers that aren't used.
    pub fn set_stack(&mut self, wanted: &[StackLayer]) -> Outcomes<()> {
        let mut fields = self.fields(BOARD, 0)?;
        let now = read(&fields).ok_or(Fault::ReadOnly)?;
        // Files with two lists that differ, such as panels, stay as they are.
        if wanted == now {
            return Ok(());
        }
        if let Some(problem) = problem(wanted, &now) {
            return Err(Fault::Stack(problem));
        }
        let known = |id: u32| now.iter().any(|l| l.id == Some(id));
        if wanted.iter().filter_map(|l| l.id).any(|id| !known(id)) {
            return Err(Fault::Missing);
        }
        let ids =
            numbered(wanted).ok_or(Fault::Stack("there is no number left for a new layer"))?;
        let stack: Vec<_> = wanted.iter().zip(ids).collect();
        write_lists(&mut fields, &stack)?;
        if wanted != now {
            write_chain(&mut fields, &stack);
        }
        write_sets(&mut fields, &stack);
        for (layer, id) in stack.iter().filter(|(l, _)| l.kind == LayerKind::Plane) {
            let net = layer.net.as_deref().unwrap_or(NO_NET);
            let key = format!("PLANE{}NETNAME", id & 0xFFFF);
            put(&mut fields, &key, net);
            if let Some(pullback) = layer.pullback {
                put(
                    &mut fields,
                    &format!("PLANE{}PULLBACK", id & 0xFFFF),
                    &mil(pullback),
                );
            }
        }
        self.list(BOARD)?.items[0].set_params(&fields);
        Ok(())
    }
}

/// Sets a field that is there. The record of a board has lines, whose ends are part of the last
/// field in each.
pub(super) fn put(fields: &mut Params, key: &str, value: &str) {
    let Some(old) = fields.get(key) else { return };
    let plain = old.trim_end_matches('\r');
    if plain != value {
        fields.set(key, &format!("{value}{}", &old[plain.len()..]));
    }
}

/// The number of each layer: its own, or the lowest that is free.
fn numbered(wanted: &[StackLayer]) -> Option<Vec<u32>> {
    let mut used: BTreeSet<u32> = wanted.iter().filter_map(|l| l.id).collect();
    let mut number = |layer: &StackLayer| {
        if let Some(id) = layer.id {
            return Some(id);
        }
        let mut range = match layer.kind {
            LayerKind::Signal => 0x0100_0002..=0x0100_001F,
            LayerKind::Plane => 0x0101_0001..=0x0101_0010,
            _ => 0x0104_0001..=0x0104_00FF,
        };
        let id = range.find(|id| !used.contains(id))?;
        used.insert(id);
        Some(id)
    };
    wanted.iter().map(&mut number).collect()
}

/// Writes the lists, and the XML that goes with them.
fn write_lists(fields: &mut Params, stack: &[(&StackLayer, u32)]) -> Outcomes<()> {
    // The cache has an entry for every layer there can be, and for each dielectric there ever was.
    let mut cache = List::take(fields, CACHE);
    // Puts the cache back before the others are taken, so that their places are right.
    let cached = cache
        .as_ref()
        .map(|c| c.entries.clone())
        .unwrap_or_default();
    if let Some(cache) = cache.take() {
        cache.put(fields);
    }
    let mut entries = Vec::new();
    let mut gone = Vec::new();
    for which in [OLDER, NEWER] {
        let Some(mut list) = List::take(fields, which) else {
            continue;
        };
        let sep = list.separator;
        let size = list.stack_size();
        let old: Vec<Entry> = list.entries.drain(..size).collect();
        let mut new = Vec::new();
        for (layer, id) in stack {
            let own = old
                .iter()
                .find(|e| e.id(sep) == Some(*id) && layer.id.is_some());
            let mut entry = match own {
                Some(own) => own.clone(),
                None => new_entry(&old, &cached, layer, *id, sep).ok_or(Fault::ReadOnly)?,
            };
            // Both lists and the cache call a layer the same.
            if let Some(same) = entries.iter().find(|e: &&(u32, String)| e.0 == *id) {
                entry.set(&format!("{sep}ID"), &same.1);
            }
            list.write(&mut entry, layer, *id);
            new.push(entry);
        }
        let guid = |e: &Entry| e.get(&format!("{sep}ID"));
        entries = stack
            .iter()
            .zip(&new)
            .filter_map(|((_, id), e)| Some((*id, guid(e)?)))
            .collect();
        let is_gone = |e: &&Entry| !new.iter().any(|n| guid(n) == guid(e));
        gone = old.iter().filter(is_gone).filter_map(guid).collect();
        new.append(&mut list.entries);
        list.entries = new;
        list.put(fields);
    }
    if let Some(mut cache) = List::take(fields, CACHE) {
        let sep = cache.separator;
        let context = cache.entries.iter().find(|e| e.id(sep) == Some(TOP));
        let contexts = context.map(Entry::contexts).unwrap_or_default();
        let wanted = |e: &Entry| stack.iter().find(|(_, id)| e.id(sep) == Some(*id));
        let mut all = std::mem::take(&mut cache.entries);
        for (layer, id) in stack {
            if !all.iter().any(|e| e.id(sep) == Some(*id)) {
                all.push(new_entry(&all, &[], layer, *id, sep).ok_or(Fault::ReadOnly)?);
            }
        }
        for entry in &mut all {
            if let Some((layer, id)) = wanted(entry) {
                if entry.contexts().is_empty() {
                    entry.0.splice(0..0, contexts.iter().cloned());
                }
                cache.write(entry, layer, *id);
                if let Some((_, guid)) = entries.iter().find(|e| e.0 == *id) {
                    entry.set(&format!("{sep}ID"), guid);
                }
            } else if entry.id(sep).is_some_and(is_inner) {
                entry.0.retain(|f| !Entry::is_context(f));
            }
        }
        cache.entries = all;
        cache.put(fields);
    }
    if let Some(data) = fields.get(DETAILS).filter(|d| !d.is_empty()) {
        let guids = stack.iter().map(|(layer, id)| {
            let own = entries.iter().find(|e| e.0 == *id);
            (*layer, own.map(|e| e.1.clone()).unwrap_or_default())
        });
        let new = stack_xml::update(&data, &guids.collect::<Vec<_>>(), &gone)?;
        if let Some(new) = new {
            fields.set(DETAILS, &new);
        }
    }
    Ok(())
}

/// Whether a layer can be in the stack or not: inner copper and dielectrics.
fn is_inner(id: u32) -> bool {
    matches!(id >> 16, 0x0100 | 0x0101 | 0x0104)
}

/// Makes the entry of a new layer, like that of another of its kind.
fn new_entry(
    own: &[Entry],
    cached: &[Entry],
    layer: &StackLayer,
    id: u32,
    sep: &str,
) -> Option<Entry> {
    let contexts = own.iter().map(Entry::contexts).find(|c| !c.is_empty());
    let same_kind = |e: &&Entry| {
        let other = e.id(sep).or_else(|| e.id("_"));
        other.is_some_and(|o| o >> 16 == id >> 16 || layer.kind == LayerKind::Plane && o == TOP)
    };
    let known = cached.iter().find(|e| e.id("_") == Some(id));
    let model = known.or_else(|| own.iter().find(same_kind))?;
    // The cache has a line before its names, which the older list doesn't have.
    let named = model
        .0
        .iter()
        .filter(|f| !Entry::is_context(f))
        .map(|f| Field {
            name: format!("{sep}{}", f.name.trim_start_matches('_')),
            ..f.clone()
        });
    let mut entry = Entry(contexts.unwrap_or_default());
    entry.0.extend(named);
    entry.set(&format!("{sep}LAYERID"), &id.to_string());
    if known.is_none() {
        entry.set(&format!("{sep}ID"), &guid_text());
        entry.set(&format!("{sep}USEDBYPRIMS"), "FALSE");
        if layer.kind == LayerKind::Plane {
            entry
                .0
                .retain(|f| f.name.trim_start_matches('_') != "COMPONENTPLACEMENT");
            entry.set(&format!("{sep}PULLBACKDISTANCE"), "20mil");
        }
        // What isn't known of the new layer shouldn't be that of the other.
        if layer.loss.is_none() {
            entry
                .0
                .retain(|f| f.name.trim_start_matches('_') != "DIELLOSSTANGENT");
        }
    } else if layer.kind == LayerKind::Signal {
        entry.set(&format!("{sep}COMPONENTPLACEMENT"), "0");
    }
    Some(entry)
}

/// The oldest form: each copper layer knows the next one, and what is between them.
fn write_chain(fields: &mut Params, stack: &[(&StackLayer, u32)]) {
    let set = |fields: &mut Params, key: String, value: String| put(fields, &key, &value);
    let copper: Vec<_> = stack
        .iter()
        .enumerate()
        .filter_map(|(i, (layer, id))| Some((i, *layer, old_number(*id)?)))
        .collect();
    for number in (1..=32).chain(39..=54) {
        if !copper.iter().any(|c| c.2 == number) {
            for end in ["PREV", "NEXT"] {
                set(fields, format!("LAYER{number}{end}"), "0".into());
            }
        }
    }
    for (n, (at, layer, number)) in copper.iter().enumerate() {
        let other = |n: Option<usize>| n.and_then(|n| copper.get(n)).map_or(0, |c| c.2);
        let key = |end: &str| format!("LAYER{number}{end}");
        set(fields, key("NAME"), layer.name.clone());
        set(fields, key("PREV"), other(n.checked_sub(1)).to_string());
        set(fields, key("NEXT"), other(Some(n + 1)).to_string());
        if let Some(thickness) = layer.thickness {
            set(fields, key("COPTHICK"), mil(thickness));
        }
        let Some((next, ..)) = copper.get(n + 1) else {
            continue;
        };
        let between: Vec<_> = stack[at + 1..*next].iter().map(|(l, _)| *l).collect();
        let Some(first) = between.first() else {
            continue;
        };
        let height: f64 = between.iter().filter_map(|l| l.thickness).sum();
        set(fields, key("DIELTYPE"), first.kind.number().to_owned());
        set(fields, key("DIELHEIGHT"), mil(height));
        if let Some(constant) = first.constant {
            set(fields, key("DIELCONST"), format!("{constant:.3}"));
        }
        if let Some(material) = &first.material {
            set(fields, key("DIELMATERIAL"), material.clone());
        }
    }
}

/// The lists of layers that can be shown together have the inner layers by name.
fn write_sets(fields: &mut Params, stack: &[(&StackLayer, u32)]) {
    let inner = |kind: LayerKind| {
        let own = stack
            .iter()
            .filter(|(l, id)| l.kind == kind && ![TOP, BOTTOM].contains(id));
        let mut numbers: Vec<_> = own.map(|(_, id)| id & 0xFFFF).collect();
        numbers.sort_unstable();
        numbers
    };
    let signals = inner(LayerKind::Signal)
        .into_iter()
        .map(|n| format!("MidLayer{}", n - 1));
    let signals: Vec<_> = signals.collect();
    let planes = inner(LayerKind::Plane)
        .into_iter()
        .map(|n| format!("InternalPlane{n}"));
    let planes: Vec<_> = planes.collect();
    for set in 1..=64 {
        let key = format!("LAYERSET{set}LAYERS");
        let Some(old) = fields.get(&key) else { break };
        let old = old.trim_end_matches('\r');
        let name = fields
            .get(&format!("LAYERSET{set}NAME"))
            .unwrap_or_default();
        let wanted = match name.as_str() {
            "&All Layers" => [&signals[..], &planes].concat(),
            "&Signal Layers" => signals.clone(),
            "&Plane Layers" => planes.clone(),
            _ => Vec::new(),
        };
        let is_inner = |l: &str| l.starts_with("MidLayer") || l.starts_with("InternalPlane");
        let is_there = |l: &str| signals.iter().chain(&planes).any(|s| s == l);
        let mut layers: Vec<String> = old
            .split(',')
            .filter(|l| !l.is_empty())
            .map(Into::into)
            .collect();
        layers.retain(|l| !is_inner(l) || is_there(l));
        let missing: Vec<_> = wanted.into_iter().filter(|w| !layers.contains(w)).collect();
        let last = layers
            .iter()
            .rposition(|l| is_inner(l) || l == "BottomPaste");
        let place = last.map_or(layers.len(), |i| i + 1);
        layers.splice(place..place, missing);
        let new = layers.join(",");
        put(fields, &key, &new);
    }
}
