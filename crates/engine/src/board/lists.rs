//! The records of a board, in one list for each kind.
//!
//! An edit mostly changes one or two of them. Only those are read again, and pages share the others.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use altium::Diagnostic;
use altium::pcb::{
    Arc as Curve, Component, ComponentBody, Document, Fill, Net, Pad, Polygon, Region, Text, Track,
    Via, resolve_region_pads,
};

use super::fonts::{self, Fonts};
use super::{Item, Link, Models};
use crate::Result;

/// Lists by their bits, for saying which have changed.
pub mod list {
    pub const NETS: u16 = 1;
    pub const COMPONENTS: u16 = 1 << 1;
    pub const POLYGONS: u16 = 1 << 2;
    pub const TRACKS: u16 = 1 << 3;
    pub const ARCS: u16 = 1 << 4;
    pub const PADS: u16 = 1 << 5;
    pub const VIAS: u16 = 1 << 6;
    pub const TEXTS: u16 = 1 << 7;
    pub const FILLS: u16 = 1 << 8;
    pub const REGIONS: u16 = 1 << 9;
    pub const BODIES: u16 = 1 << 10;
    pub const MODELS: u16 = 1 << 11;
    /// The board's own fields, rules, classes, dimensions and so on.
    pub const REST: u16 = 1 << 12;
    /// What pages don't depend on.
    pub const UNUSED: u16 = 1 << 13;
    pub const ALL: u16 = (1 << 14) - 1;
    /// Those whose records say which net they are on.
    pub const WITH_NETS: u16 = TRACKS | ARCS | PADS | VIAS | FILLS | REGIONS;
}

/// The list that a stream belongs to, such as `/Tracks6/Data`. What pages are made from has to be named here, or else
/// it isn't read.
fn list_of(path: &str) -> u16 {
    let storage = path.trim_start_matches('/').split('/').next();
    match storage.unwrap_or_default() {
        "Nets6" => list::NETS,
        "Components6" => list::COMPONENTS,
        "Polygons6" => list::POLYGONS,
        "Tracks6" => list::TRACKS,
        "Arcs6" => list::ARCS,
        "Pads6" => list::PADS,
        "Vias6" => list::VIAS,
        "Texts6" | "WideStrings6" => list::TEXTS,
        "Fills6" => list::FILLS,
        "Regions6" | "ShapeBasedRegions6" => list::REGIONS,
        "ComponentBodies6" | "ShapeBasedComponentBodies6" => list::BODIES,
        "Models" => list::MODELS,
        "Board6"
        | "Rules6"
        | "Classes6"
        | "DifferentialPairs6"
        | "Rooms6"
        | "EmbeddedBoards6"
        | "Dimensions6"
        | "Design Rule Checker Options6"
        | "SmartUnions"
        | crate::pcb::WAIVED => list::REST,
        _ => list::UNUSED,
    }
}

type Streams = BTreeMap<String, Vec<u8>>;

/// Where the streams of a board are.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub file: &'a Streams,
    /// Streams that take the place of those in the file.
    pub instead: Option<&'a Streams>,
}

impl<'a> Source<'a> {
    pub fn of(file: &'a Streams) -> Self {
        Self {
            file,
            instead: None,
        }
    }

    fn streams(self) -> impl Iterator<Item = (&'a String, &'a Vec<u8>)> {
        let instead = self.instead;
        let kept = self.file.iter();
        let kept = kept.filter(move |(path, _)| instead.is_none_or(|i| !i.contains_key(*path)));
        kept.chain(instead.into_iter().flatten())
    }

    pub fn get(self, path: &str) -> &'a [u8] {
        let instead = self.instead.and_then(|streams| streams.get(path));
        instead.or_else(|| self.file.get(path)).map_or(&[], |b| b)
    }

    /// Copies only what some lists need, because boards can have many megabytes of 3D models.
    fn some(self, lists: u16) -> Streams {
        let own = self
            .streams()
            .filter(|(path, _)| list_of(path) & lists != 0);
        own.map(|(path, bytes)| (path.clone(), bytes.clone()))
            .collect()
    }

    fn read(self, lists: u16) -> Result<Document> {
        Ok(Document::from_streams(self.some(lists))?)
    }

    pub fn whole(self) -> Result<Document> {
        self.read(list::ALL)
    }

    fn models(self) -> Models {
        let all: BTreeMap<&str, &Vec<u8>> = self
            .streams()
            .filter(|(path, _)| list_of(path) == list::MODELS)
            .map(|(path, bytes)| (path.trim_start_matches('/'), bytes))
            .collect();
        Models::from_streams(|path| all.get(path).copied(), |_| true)
    }
}

/// The objects of a board or footprint.
#[derive(Default, Clone)]
pub(super) struct Parts {
    pub components: Arc<Vec<Component>>,
    pub tracks: Arc<Vec<Track>>,
    pub arcs: Arc<Vec<Curve>>,
    pub pads: Arc<Vec<Pad>>,
    pub vias: Arc<Vec<Via>>,
    pub texts: Arc<Vec<Text>>,
    pub fills: Arc<Vec<Fill>>,
    pub regions: Arc<Vec<Region>>,
    pub bodies: Arc<Vec<ComponentBody>>,
    pub polygons: Arc<Vec<Polygon>>,
    pub models: Models,
    pub fonts: Arc<Fonts>,
}

impl Parts {
    /// The polygon that some copper was poured for.
    pub fn polygon_of(&self, item: &Item) -> Option<usize> {
        let raw = match *item {
            Item::Region(i) => self.regions[i].raw_record.as_deref(),
            Item::Track(i) => self.tracks[i].raw_record.as_deref(),
            Item::Arc(i) => self.arcs[i].raw_record.as_deref(),
            _ => None,
        };
        Link::read(raw?)
            .polygon
            .filter(|p| *p < self.polygons.len())
    }
}

/// All records of a board.
#[derive(Clone)]
pub(super) struct Lists {
    pub parts: Parts,
    pub nets: Arc<Vec<Net>>,
    /// What has no list of its own here.
    pub rest: Arc<Document>,
}

/// Gives records the names of their nets, which they only have the numbers of.
macro_rules! name_nets {
    ($records:expr, $nets:expr) => {
        for record in $records.iter_mut().filter(|r| r.net.is_none()) {
            let number = usize::from(record.net_index).checked_sub(1);
            let net = number.and_then(|n| $nets.get(n));
            record.net = net.map(|n: &Net| n.name.clone());
        }
    };
}

impl Lists {
    /// Reads a board, or only what is different since `before`. Says which lists that were.
    pub fn read(
        source: Source,
        before: Option<(&Self, &BTreeSet<&str>)>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<(Self, u16)> {
        let mut stale = before.map_or(list::ALL, |(_, changed)| {
            changed.iter().fold(0, |all, path| all | list_of(path))
        });
        if stale & list::NETS != 0 {
            stale |= list::WITH_NETS;
        }
        let mut lists = before.map_or_else(Self::empty, |(lists, _)| lists.clone());
        if stale & list::NETS != 0 {
            lists.nets = Arc::new(source.read(list::NETS)?.nets);
        }
        if stale & list::MODELS != 0 {
            lists.parts.models = source.models();
        }
        let pads = lists.parts.pads.len();
        lists.read_some(source, stale, diagnostics)?;
        // Fonts aren't lists of their own, because hardly anything changes them.
        let has_new_fonts = before.is_none_or(|(_, changed)| changed.contains(fonts::STREAM));
        if has_new_fonts {
            lists.parts.fonts = Arc::new(Fonts::read(source.get(fonts::STREAM)));
            stale |= list::TEXTS | list::REST;
        }
        if stale & (list::TEXTS | list::REST) != 0 {
            lists.prepare_fonts(source.get(fonts::STREAM));
        }
        // Copper that has the shape of a pad says which pad that is.
        if lists.parts.pads.len() != pads && stale & list::REGIONS == 0 {
            stale |= list::REGIONS;
            lists.read_some(source, list::REGIONS, diagnostics)?;
        }
        if stale & list::REGIONS != 0 {
            let pads = lists.parts.pads.len();
            let regions: &mut Vec<_> = Arc::make_mut(&mut lists.parts.regions);
            resolve_region_pads(regions, pads);
        }
        Ok((lists, stale))
    }

    /// Takes a board apart that was read as a whole.
    pub fn of(mut document: Document) -> Self {
        use std::mem::take;
        let models = &document.additional_streams;
        let models = Models::from_streams(|path| models.get(path), |_| true);
        Self {
            parts: Parts {
                components: Arc::new(take(&mut document.components)),
                tracks: Arc::new(take(&mut document.tracks)),
                arcs: Arc::new(take(&mut document.arcs)),
                pads: Arc::new(take(&mut document.pads)),
                vias: Arc::new(take(&mut document.vias)),
                texts: Arc::new(take(&mut document.texts)),
                fills: Arc::new(take(&mut document.fills)),
                regions: Arc::new(take(&mut document.regions)),
                bodies: Arc::new(take(&mut document.component_bodies)),
                polygons: Arc::new(take(&mut document.polygons)),
                models,
                fonts: Arc::default(),
            },
            nets: Arc::new(take(&mut document.nets)),
            rest: Arc::new(document),
        }
    }

    /// Gets the fonts ready that texts use.
    pub fn prepare_fonts(&mut self, data: &[u8]) {
        let others = super::dimensions::fonts(&self.rest).into_iter();
        let fonts = Arc::make_mut(&mut self.parts.fonts);
        fonts.prepare(data, &self.parts.texts, others);
    }

    fn empty() -> Self {
        Self::of(Document::default())
    }

    /// Reads some lists, large ones at the same time.
    fn read_some(
        &mut self,
        source: Source,
        stale: u16,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<()> {
        const LARGE: usize = 1 << 16;
        let nets = &self.nets;
        let read = |list: u16| -> Result<Document> {
            let mut document = source.read(list)?;
            name_nets!(document.tracks, nets);
            name_nets!(document.arcs, nets);
            name_nets!(document.pads, nets);
            name_nets!(document.vias, nets);
            name_nets!(document.fills, nets);
            name_nets!(document.regions, nets);
            Ok(document)
        };
        let done = list::NETS | list::MODELS | list::UNUSED;
        let wanted = (0..u16::BITS).map(|bit| 1u16 << bit);
        let wanted: Vec<_> = wanted.filter(|l| stale & l & !done != 0).collect();
        let size = |list: u16| -> usize {
            let own = source.streams().filter(|(path, _)| list_of(path) == list);
            own.map(|(_, bytes)| bytes.len()).sum()
        };
        let is_large = |list: u16| !cfg!(target_family = "wasm") && size(list) > LARGE;
        let documents: Vec<(u16, Result<Document>)> = std::thread::scope(|threads| {
            let read = &read;
            let (large, small): (Vec<u16>, Vec<u16>) =
                wanted.into_iter().partition(|l| is_large(*l));
            let large: Vec<_> = large
                .into_iter()
                .map(|list| (list, threads.spawn(move || read(list))))
                .collect();
            let small = small.into_iter().map(|list| (list, read(list)));
            let mut all: Vec<_> = small.collect();
            all.extend(large.into_iter().map(|(list, thread)| {
                let read = thread.join();
                (list, read.unwrap_or_else(|p| std::panic::resume_unwind(p)))
            }));
            all
        });
        let parts = &mut self.parts;
        for (list, document) in documents {
            let mut document = document?;
            diagnostics.append(&mut document.diagnostics);
            match list {
                list::COMPONENTS => parts.components = Arc::new(document.components),
                list::POLYGONS => parts.polygons = Arc::new(document.polygons),
                list::TRACKS => parts.tracks = Arc::new(document.tracks),
                list::ARCS => parts.arcs = Arc::new(document.arcs),
                list::PADS => parts.pads = Arc::new(document.pads),
                list::VIAS => parts.vias = Arc::new(document.vias),
                list::TEXTS => parts.texts = Arc::new(document.texts),
                list::FILLS => parts.fills = Arc::new(document.fills),
                list::REGIONS => parts.regions = Arc::new(document.regions),
                list::BODIES => parts.bodies = Arc::new(document.component_bodies),
                _ => self.rest = Arc::new(document),
            }
        }
        Ok(())
    }
}
