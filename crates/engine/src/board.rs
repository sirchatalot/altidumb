//! Pages for boards and footprints.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::OnceLock;

use altium::pcb::{
    Arc, Component, ComponentBody, Document, Fill, Library, Pad, Polygon, PolygonVertex, Region,
    RegionKind, ShapeVertex, Text, Track, VertexKind, Via,
};
use altium::{
    Coord, CoordPoint, Diagnostic, MaskExpansionMode, PadHoleType, PadShape, PcbTextKind,
};
use altium_io::Params;
use scene::{Color, Font, NO_OBJECT, Painter, Point, Scene, Shape};

use crate::check::Violation;
use crate::compile::natural;
use crate::copper::{self, Copper, Outline};
use crate::document::{PageContent, Zone};
use crate::footprint::kind;
use crate::layers::{self, BoardLayers};
use crate::net_color::NetColor;
use crate::{
    LayerInfo, Net, Object, OutputKind, Page, RuleSet, Section, Variant, pcb, stroke_font,
};

mod attached;
mod dimensions;
mod drc;
mod export;
mod fabrication;
mod gerber;
mod information;
mod length;
mod limits;
mod mask;
mod pairs;
mod planes;
pub(crate) mod pour;
mod push;
mod ready;
mod route;
mod rules;
mod soldering;
mod solid;
mod spacing;
mod teardrops;

pub use export::{StepOptions, export_step};
pub use fabrication::{Output, OutputFile};
pub use information::Fact;
pub(crate) use information::{changed as changed_copper, nearest};
pub use length::{NetLength, TuneRequest, Tuned};
pub use pairs::{PairEnd, PairRequest, PairRoute};
pub use planes::PlanePart;
pub use push::Pushed;
pub use ready::{Advice, Readiness, Verdict};
pub use route::{Conflicts, Corners, Dragged, Request, Route, Sizes, ViaSize};
pub(crate) use solid::Models;
pub use solid::{Body, Flat, Hole, Solid};
pub use teardrops::{Failed, Size, TeardropOptions, Teardrops};

use dimensions::Dimension;
use drc::Design;
pub(crate) use drc::{CHECKED, shorten};

/// The gray around the board, which also shows through its cutouts.
const OUTSIDE: [u8; 3] = [51; 3];

const LABEL_FONT: Font = Font {
    family: "Arial",
    bold: false,
    italic: false,
};
/// In mils, so that labels on big pads don't hide the board.
const LARGEST_LABEL: f32 = 40.0;

/// What an object number stands for, as an index into the matching list.
#[derive(Debug, Clone, Copy)]
enum Item {
    Component(usize),
    Track(usize),
    Arc(usize),
    Pad(usize),
    Via(usize),
    Text(usize),
    Fill(usize),
    Region(usize),
    Body(usize),
    /// A polygon without any copper, which is an outline only.
    Polygon(usize),
    /// A room, by the position of its rule.
    Room(usize),
    /// An array of other boards.
    Array(usize),
    Dimension(usize),
}

/// The length and width of a pad's hole, how far it is turned, and the radius of its corners.
fn hole_of(pad: &Pad) -> Option<([f32; 2], f32, f32)> {
    let size = pad.hole_size.to_mils() as f32;
    let angle = (pad.rotation + pad.hole_rotation).to_radians() as f32;
    let (length, corner) = match pad.hole_type {
        PadHoleType::Round => (size, size / 2.0),
        PadHoleType::Square => (size, 0.0),
        PadHoleType::Slot => (
            (Coord::from_raw(pad.hole_slot_length).to_mils() as f32).max(size),
            size / 2.0,
        ),
    };
    (size > 0.0).then_some(([length, size], angle, corner))
}

/// An area for the components that a scope has.
#[derive(Debug)]
struct Room {
    rule: usize,
    name: String,
    layer: i32,
    fields: Params,
}

impl Room {
    fn read(document: &Document) -> Vec<Self> {
        let rules = document.rules.iter().enumerate();
        let rules = rules.filter(|(_, r)| r.rule_kind == pcb::ROOM_RULE);
        let read = |(rule, r): (usize, &altium::pcb::Rule)| {
            let text = r.parameters.iter().map(|(k, v)| format!("|{k}={v}"));
            let fields = Params::parse((text.collect::<String>() + "\0").as_bytes());
            let layer = fields.get("LAYER").unwrap_or_default();
            Self {
                rule,
                name: fields.get("NAME").unwrap_or_default(),
                layer: layers::by_name(&layer, layers::TOP),
                fields,
            }
        };
        rules.map(read).collect()
    }

    fn is_on(&self, key: &str) -> bool {
        let value = self.fields.get(key);
        value.is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
    }
}

/// An array of other boards, with where all of it is.
#[derive(Debug)]
struct Array {
    fields: Params,
    corners: [[f64; 2]; 4],
}

impl Array {
    fn read(board: &altium::pcb::EmbeddedBoard) -> Self {
        let mil =
            |key: &str, value: Coord| format!("|{key}={}", crate::footprint::mil(value.to_mils()));
        let text = [
            ("X", board.x_location),
            ("Y", board.y_location),
            ("X1", board.x1_location),
            ("Y1", board.y1_location),
            ("X2", board.x2_location),
            ("Y2", board.y2_location),
            ("COLSPACING", board.col_spacing),
            ("ROWSPACING", board.row_spacing),
        ];
        let text: String = text.map(|(key, value)| mil(key, value)).concat();
        let text = format!(
            "{text}|ROTATION={}|COLCOUNT={}|ROWCOUNT={}|MIRROR={}|LOCKED={}|DOCUMENTPATH={}\0",
            board.rotation,
            board.col_count,
            board.row_count,
            board.mirror_flag,
            board.additional_parameters.get("LOCKED").map_or("", |v| v),
            board.document_path.as_deref().unwrap_or_default(),
        );
        let fields = Params::parse(text.as_bytes());
        let corners = pcb::corners(&fields);
        Self { fields, corners }
    }

    /// Whether a point is in it. Its corners go around counterclockwise.
    fn has(&self, at: [f64; 2]) -> bool {
        let sides = self.corners.iter().zip(self.corners.iter().cycle().skip(1));
        let mut left =
            sides.map(|(a, b)| (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]));
        left.all(|side| side >= 0.0)
    }
}

/// What the decoder calls a part of an internal plane.
const SPLIT_PLANE: i32 = 3;

/// The objects of a board or footprint.
#[derive(Default)]
struct Parts {
    components: Vec<Component>,
    tracks: Vec<Track>,
    arcs: Vec<Arc>,
    pads: Vec<Pad>,
    vias: Vec<Via>,
    texts: Vec<Text>,
    fills: Vec<Fill>,
    regions: Vec<Region>,
    bodies: Vec<ComponentBody>,
    polygons: Vec<Polygon>,
    models: Models,
}

/// Whether a track or an arc keeps a plane away from the board's edge. Altium makes those by itself,
/// and nobody can change them.
fn is_plane_edge(raw: Option<&[u8]>) -> bool {
    raw.is_some_and(|r| r.get(5..7) == Some(&pcb::EDGE.to_le_bytes()))
}

impl Parts {
    /// The polygon that some copper was poured for.
    fn polygon_of(&self, item: &Item) -> Option<usize> {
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

/// How far masks reach past their pads, unless a pad says otherwise.
#[derive(Debug, Clone, Copy)]
struct Expansions {
    solder: f64,
    via_solder: f64,
    paste: f64,
}

pub(crate) fn board_page(
    name: &str,
    mut document: Document,
    folder: &Path,
    whole: bool,
) -> (Page, Vec<Diagnostic>) {
    let mut diagnostics = document.diagnostics.clone();
    // Before anything from other files joins them.
    let own_nets = document.nets.len();
    let arrays: Vec<_> = document.embedded_boards.iter().map(Array::read).collect();
    let dimensions = Dimension::read(&document, solder_rule(&document));
    let own = [
        (kind::ARC, document.arcs.len()),
        (kind::PAD, document.pads.len()),
        (kind::VIA, document.vias.len()),
        (kind::TRACK, document.tracks.len()),
        (kind::TEXT, document.texts.len()),
        (kind::FILL, document.fills.len()),
        (kind::REGION, document.regions.len()),
        (kind::BODY, document.component_bodies.len()),
        (pcb::COMPONENT, document.components.len()),
        (pcb::POLYGON, document.polygons.len()),
        (pcb::ROOM, document.rules.len()),
        (pcb::ARRAY, arrays.len()),
        (pcb::DIMENSION, dimensions.len()),
    ];
    if !document.embedded_boards.is_empty() {
        // Panels refer to other files, whose contents are drawn in place.
        let loader = altium::pcb::FileBoardLoader::new(folder);
        let known = document.diagnostics.len();
        document = document.flatten_embedded_boards_with(&loader);
        diagnostics.extend(document.diagnostics.iter().skip(known).cloned());
    }
    let mut info = BoardLayers::read(&document);
    let fields = document.board_parameters.as_deref();
    let (layers, delays) = pcb::read_all(fields.unwrap_or_default());
    let copper = layers.iter().filter(|l| l.kind.is_copper());
    info.add(copper.filter_map(|l| Some((pcb::old_number(l.id?)?, l.name.clone()))));
    let outline = document.board_outline().ok().flatten().unwrap_or_default();
    let outline = trace(&outline.iter().map(Corner::from).collect::<Vec<_>>());
    let expansions = Expansions {
        solder: solder_rule(&document),
        via_solder: rule(&document, "SolderMaskExpansion", "IsVia").unwrap_or(4.0),
        paste: rule(&document, "PasteMaskExpansion", "IsPad").unwrap_or(0.0),
    };
    let datum = document.board_origin();
    let metric = document.display_unit() == Some(0);
    let nets: Vec<_> = document.nets.iter().map(|n| n.name.clone()).collect();
    let colors = document.nets.iter();
    let colors = colors.map(|n| NetColor::of_board(&n.parameters)).collect();
    let design = Design::read(&document);
    let rooms = Room::read(&document);
    let stack = length::Stack { layers, delays };
    let parts = Parts {
        components: document.components,
        tracks: document.tracks,
        arcs: document.arcs,
        pads: document.pads,
        vias: document.vias,
        texts: document.texts,
        fills: document.fills,
        regions: document.regions,
        bodies: document.component_bodies,
        polygons: document.polygons,
        models: Models::from_streams(|path| document.additional_streams.get(path), |_| true),
    };
    let mut builder = Builder::new(name, parts, expansions, &outline);
    builder.own = own.into();
    builder.own_nets = own_nets;
    builder.whole = whole;
    builder.design = design;
    builder.rooms = rooms;
    builder.arrays = arrays;
    builder.dimensions = dimensions;
    builder.stack = stack;
    builder.colors = colors;
    let page = builder.page(info, &nets, datum, metric);
    (page, diagnostics)
}

/// The value of the first enabled rule of a kind that covers everything or just `only`.
fn rule(document: &Document, kind: &str, only: &str) -> Option<f64> {
    let rules = document
        .rules
        .iter()
        .filter(|r| r.enabled && r.rule_kind == kind);
    let get = |parameters: &[(String, String)], key: &str| {
        parameters
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let mut matching = rules.filter(|r| {
        get(&r.parameters, "SCOPE1EXPRESSION")
            .is_some_and(|s| s.eq_ignore_ascii_case("All") || s.eq_ignore_ascii_case(only))
    });
    let value = get(&matching.next()?.parameters, "EXPANSION")?;
    Some(Coord::parse_altium(&value).ok()?.to_mils())
}

pub(crate) fn footprint_pages(library: Library) -> Vec<Page> {
    let models = Models::from_library(&library.models);
    let footprints = library.components.into_iter();
    footprints
        .map(|f| footprint_page(f, models.clone()))
        .collect()
}

pub(crate) fn footprint_page(footprint: Component, models: Models) -> Page {
    let mut footprint = footprint;
    let parts = Parts {
        tracks: std::mem::take(&mut footprint.tracks),
        arcs: std::mem::take(&mut footprint.arcs),
        pads: std::mem::take(&mut footprint.pads),
        vias: std::mem::take(&mut footprint.vias),
        texts: std::mem::take(&mut footprint.texts),
        fills: std::mem::take(&mut footprint.fills),
        regions: std::mem::take(&mut footprint.regions),
        bodies: std::mem::take(&mut footprint.component_bodies),
        components: Vec::new(),
        polygons: Vec::new(),
        models,
    };
    let expansions = Expansions {
        solder: 4.0,
        via_solder: 4.0,
        paste: 0.0,
    };
    let name = footprint.name.clone();
    let mut builder = Builder::new(&name, parts, expansions, &[]);
    builder.footprint = Some(footprint);
    let layers = BoardLayers::for_footprint();
    builder.page(layers, &[], CoordPoint::ZERO, false)
}

/// One corner of an outline, and the arc that follows it, if any.
struct Corner {
    at: Point,
    /// Center, radius, and start and end angle in degrees, counterclockwise.
    arc: Option<(Point, f64, f64, f64)>,
}

impl From<&PolygonVertex> for Corner {
    fn from(v: &PolygonVertex) -> Self {
        let arc = (v.kind == VertexKind::Arc).then(|| {
            (
                mils(v.arc_center),
                v.radius.to_mils(),
                v.start_angle,
                v.end_angle,
            )
        });
        Self {
            at: mils(v.point),
            arc,
        }
    }
}

impl From<&ShapeVertex> for Corner {
    fn from(v: &ShapeVertex) -> Self {
        let arc = v.is_round.then(|| {
            (
                mils(v.center),
                v.radius.to_mils(),
                v.start_angle,
                v.end_angle,
            )
        });
        Self {
            at: mils(v.point),
            arc,
        }
    }
}

/// Follows an outline, turning its arcs into short lines.
fn trace(corners: &[Corner]) -> Vec<Point> {
    let mut points = Vec::with_capacity(corners.len());
    for corner in corners {
        points.push(corner.at);
        let Some((center, radius, start, end)) = corner.arc else {
            continue;
        };
        let mut arc = arc_points(center, radius, start, end);
        // Angles always run counterclockwise, but the outline may go the other way.
        let gap = |p: &Point| (p[0] - corner.at[0]).hypot(p[1] - corner.at[1]);
        if arc.last().map(gap) < arc.first().map(gap) {
            arc.reverse();
        }
        points.extend(arc);
    }
    points
}

fn place(p: CoordPoint) -> [f64; 2] {
    [p.x.to_mils(), p.y.to_mils()]
}

/// An arc as a line through points on it.
fn arc_line(arc: &Arc) -> Vec<[f64; 2]> {
    let radius = arc.radius.to_mils();
    let points = arc_points(mils(arc.center), radius, arc.start_angle, arc.end_angle);
    points.into_iter().map(|p| p.map(f64::from)).collect()
}

/// Points along an arc. Angles are in degrees.
fn arc_points(center: Point, radius: f64, start: f64, end: f64) -> Vec<Point> {
    let mut sweep = (end - start).rem_euclid(360.0);
    if sweep < 1e-6 {
        sweep = 360.0;
    }
    let steps = scene::arc_steps(radius, sweep.to_radians());
    let point = |i: usize| {
        let (sin, cos) = (start + sweep * i as f64 / steps as f64)
            .to_radians()
            .sin_cos();
        [
            center[0] + (radius * cos) as f32,
            center[1] + (radius * sin) as f32,
        ]
    };
    (0..=steps).map(point).collect()
}

fn mils(p: CoordPoint) -> Point {
    [p.x.to_mils() as f32, p.y.to_mils() as f32]
}

/// How far the openings in the solder mask go past pads, in mils.
fn solder_rule(document: &Document) -> f64 {
    rule(document, "SolderMaskExpansion", "IsPad").unwrap_or(4.0)
}

fn opaque([r, g, b]: [u8; 3]) -> Color {
    [r, g, b, 255]
}

fn turn(at: Point, by: Point, angle: f32) -> Point {
    let (sin, cos) = angle.sin_cos();
    [
        at[0] + by[0] * cos - by[1] * sin,
        at[1] + by[0] * sin + by[1] * cos,
    ]
}

struct Builder {
    name: String,
    parts: Parts,
    expansions: Expansions,
    /// Drawings by layer, in two steps so that areas end up below lines.
    areas: BTreeMap<i32, Painter>,
    lines: BTreeMap<i32, Painter>,
    items: Vec<Item>,
    objects: Vec<Object>,
    outline: Vec<Point>,
    /// What the texts say, for printing.
    words: Vec<scene::Word>,
    /// Object numbers of components.
    owners: Vec<u32>,
    /// In a library, the footprint without its objects.
    footprint: Option<Component>,
    /// On a board, how many objects of each kind are its own.
    own: HashMap<u8, usize>,
    own_nets: usize,
    /// Of each net.
    colors: Vec<NetColor>,
    /// Whether it is all of a board, and not some objects of one.
    whole: bool,
    design: Design,
    rooms: Vec<Room>,
    placed_rooms: Vec<Room>,
    dimensions: Vec<Dimension>,
    arrays: Vec<Array>,
    stack: length::Stack,
}

impl Builder {
    fn new(name: &str, parts: Parts, expansions: Expansions, outline: &[Point]) -> Self {
        Self {
            name: name.to_owned(),
            parts,
            expansions,
            areas: BTreeMap::new(),
            lines: BTreeMap::new(),
            items: Vec::new(),
            objects: Vec::new(),
            outline: outline.to_vec(),
            words: Vec::new(),
            owners: Vec::new(),
            footprint: None,
            own: HashMap::new(),
            own_nets: 0,
            colors: Vec::new(),
            whole: true,
            design: Design::default(),
            rooms: Vec::new(),
            placed_rooms: Vec::new(),
            dimensions: Vec::new(),
            arrays: Vec::new(),
            stack: length::Stack::default(),
        }
    }

    fn add(&mut self, item: Item, object: Object) -> u32 {
        self.items.push(item);
        self.objects.push(object);
        self.items.len() as u32 - 1
    }

    fn area(&mut self, layer: i32, object: u32) -> &mut Painter {
        let painter = self.areas.entry(layer).or_default();
        painter.set_object(object);
        painter
    }

    fn line(&mut self, layer: i32, object: u32) -> &mut Painter {
        let painter = self.lines.entry(layer).or_default();
        painter.set_object(object);
        painter
    }

    fn owner(&self, component: i32) -> Option<u32> {
        self.owners.get(usize::try_from(component).ok()?).copied()
    }

    fn page(mut self, info: BoardLayers, nets: &[String], datum: CoordPoint, metric: bool) -> Page {
        self.draw_board_area();
        self.number_components();
        let parts = std::mem::take(&mut self.parts);
        let net = |index: u16| (usize::from(index) < nets.len()).then_some(u32::from(index));
        let named = |index: u16| net(index).map_or("", |i| nets[i as usize].as_str());
        // Only names decide in the file's text records, so prefer them where they exist.
        let by_name: HashMap<_, _> = nets
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let find = |name: &Option<String>| {
            name.as_deref()
                .and_then(|n| by_name.get(n))
                .map(|&i| i as u32)
        };

        // Altium leaves the copper of a shelved polygon in the file, but it isn't there until the polygon
        // is restored, which pours it again.
        let shelved = |item: Item| {
            let polygon = parts.polygon_of(&item);
            polygon.is_some_and(|p| parts.polygons.get(p).is_some_and(|p| p.is_hidden))
        };
        for (i, region) in parts.regions.iter().enumerate() {
            if shelved(Item::Region(i)) {
                continue;
            }
            let link = Link::of(region);
            let polygon = link.polygon.and_then(|p| parts.polygons.get(p));
            // A polygon gives its net by number.
            let net = link
                .net
                .or_else(|| polygon?.net.as_deref()?.trim().parse().ok());
            let net = net.filter(|n| *n < nets.len());
            let object = Object {
                kind: region_kind(region),
                name: net.map(|n| nets[n].clone()).unwrap_or_default(),
                owner: self.owner(region.component_index),
                net: net.map(|n| n as u32),
                ..Object::default()
            };
            let object = self.add(Item::Region(i), object);
            self.draw_region(region, object);
        }
        let regions = (0..parts.regions.len()).map(Item::Region);
        let tracks = (0..parts.tracks.len()).map(Item::Track);
        let copper = regions.chain(tracks);
        let poured: std::collections::HashSet<_> =
            copper.filter_map(|item| parts.polygon_of(&item)).collect();
        for (i, polygon) in parts.polygons.iter().enumerate() {
            if poured.contains(&i) || polygon.is_hidden || polygon.polygon_type == SPLIT_PLANE {
                continue;
            }
            let net = polygon.net.as_deref().and_then(|n| n.trim().parse().ok());
            let net = net.filter(|n: &usize| *n < nets.len());
            let object = Object {
                kind: "Polygon",
                name: net.map(|n| nets[n].clone()).unwrap_or_default(),
                net: net.map(|n| n as u32),
                ..Object::default()
            };
            let object = self.add(Item::Polygon(i), object);
            let outline = trace(
                &polygon
                    .vertices
                    .iter()
                    .map(Corner::from)
                    .collect::<Vec<_>>(),
            );
            // Lighter, because it may be on top of other copper of its layer.
            let color = opaque(layers::color(polygon.layer).map(|c| c / 2 + 127));
            self.draw_outline(polygon.layer, object, &outline, 4.0, color);
        }
        for (i, fill) in parts.fills.iter().enumerate() {
            let object = Object {
                kind: "Fill",
                name: fill.net.clone().unwrap_or_default(),
                owner: self.owner(fill.component_index),
                net: find(&fill.net),
                ..Object::default()
            };
            let object = self.add(Item::Fill(i), object);
            self.draw_fill(fill, object);
        }
        for (i, body) in parts.bodies.iter().enumerate() {
            let object = Object {
                kind: "3D Body",
                name: body.name.clone().unwrap_or_default(),
                owner: self.owner(body.component_index),
                ..Object::default()
            };
            let object = self.add(Item::Body(i), object);
            self.draw_body(body, object);
        }
        for (i, track) in parts.tracks.iter().enumerate() {
            if shelved(Item::Track(i)) {
                continue;
            }
            let object = Object {
                kind: "Track",
                name: track.net.clone().unwrap_or_default(),
                owner: self.owner(track.component_index),
                net: find(&track.net),
                ..Object::default()
            };
            let object = self.add(Item::Track(i), object);
            if is_plane_edge(track.raw_record.as_deref()) {
                continue;
            }
            let layer = layers::of_object(track.layer, track.layer_v7);
            let color = opaque(layers::color(layer));
            let width = track.width.to_mils() as f32;
            self.line(layer, object)
                .draw_line(mils(track.start), mils(track.end), width, color);
        }
        for (i, arc) in parts.arcs.iter().enumerate() {
            if shelved(Item::Arc(i)) {
                continue;
            }
            let object = Object {
                kind: "Arc",
                name: arc.net.clone().unwrap_or_default(),
                owner: self.owner(arc.component_index),
                net: find(&arc.net),
                ..Object::default()
            };
            let object = self.add(Item::Arc(i), object);
            if is_plane_edge(arc.raw_record.as_deref()) {
                continue;
            }
            let layer = layers::of_object(arc.layer, arc.layer_v7);
            let color = opaque(layers::color(layer));
            let points = arc_points(
                mils(arc.center),
                arc.radius.to_mils(),
                arc.start_angle,
                arc.end_angle,
            );
            self.line(layer, object)
                .draw_lines(&points, arc.width.to_mils() as f32, color);
        }
        for (i, via) in parts.vias.iter().enumerate() {
            let object = Object {
                kind: "Via",
                name: via
                    .net
                    .clone()
                    .unwrap_or_else(|| named(via.net_index).to_owned()),
                owner: self.owner(via.component_index),
                net: find(&via.net),
                ..Object::default()
            };
            let object = self.add(Item::Via(i), object);
            self.draw_via(via, object);
        }
        for (i, pad) in parts.pads.iter().enumerate() {
            let number = pad.designator.as_deref().unwrap_or_default();
            let owner = self.owner(pad.component_index);
            let name = match owner {
                Some(owner) => format!("{}-{number}", self.objects[owner as usize].name),
                None => number.to_owned(),
            };
            let object = Object {
                kind: "Pad",
                name,
                owner,
                net: find(&pad.net),
                ..Object::default()
            };
            let object = self.add(Item::Pad(i), object);
            let shape = parts.regions.iter().any(|r| r.pad_ref == Some(i));
            self.draw_pad(pad, object, shape);
        }
        for (i, text) in parts.texts.iter().enumerate() {
            let component = usize::try_from(text.component_index).ok();
            let component = component.and_then(|c| parts.components.get(c));
            let content = content(text, component, &info);
            let kind = if text.is_designator {
                "Designator"
            } else if text.is_comment {
                "Comment"
            } else {
                "Text"
            };
            let owner = self.owner(text.component_index);
            let object = Object {
                kind,
                name: content.clone(),
                owner,
                ..Object::default()
            };
            let object = self.add(Item::Text(i), object);
            let hidden = component.is_some_and(|c| {
                text.is_designator && !c.name_on || text.is_comment && !c.comment_on
            });
            if !hidden && !text.is_hidden {
                self.draw_text(text, &content, object);
            }
        }
        self.draw_rooms();
        self.draw_arrays();
        self.draw_dimensions();
        self.number_records();
        self.mark_keepouts(&parts);
        let has_planes = self.whole && info.planes().next().is_some();
        if !has_planes {
            self.draw_connections(&parts);
        }
        self.finish(parts, info, nets, datum, metric, has_planes)
    }

    /// Rooms are outlines. They come last, so that they don't change the numbers of what is there.
    fn draw_rooms(&mut self) {
        for room in std::mem::take(&mut self.rooms) {
            let object = Object {
                kind: "Room",
                name: room.name.clone(),
                ..Object::default()
            };
            let object = self.add(Item::Room(room.rule), object);
            let points = pcb::Contour::read(&room.fields).points();
            let points: Vec<Point> = points.iter().map(|p| p.map(|v| v as f32)).collect();
            let color = opaque(layers::color(room.layer).map(|c| c / 2 + 64));
            self.draw_outline(room.layer, object, &points, 2.0, color);
            self.placed_rooms.push(room);
        }
    }

    /// An array has a thin border, and is selected by clicking anything in it.
    fn draw_arrays(&mut self) {
        for at in 0..self.arrays.len() {
            let array = &self.arrays[at];
            let points = array.corners.map(|p| p.map(|v| v as f32));
            let object = Object {
                kind: "Embedded Board Array",
                name: array.fields.get("DOCUMENTPATH").unwrap_or_default(),
                ..Object::default()
            };
            let object = self.add(Item::Array(at), object);
            let color = opaque(layers::color(KEEP_OUT).map(|c| c / 2 + 64));
            self.draw_outline(KEEP_OUT, object, &points, 2.0, color);
        }
    }

    /// Draws keepouts on signal layers with a rim in the color of the Keep-Out Layer. They look like
    /// copper otherwise.
    fn mark_keepouts(&mut self, parts: &Parts) {
        const RIM: f32 = 1.0;
        let color = opaque(layers::color(KEEP_OUT));
        for (object, item) in self.items.clone().iter().enumerate() {
            let (layer, is_keepout, ring) = match *item {
                Item::Track(i) => {
                    let track = &parts.tracks[i];
                    let ([ax, ay], [bx, by]) = (mils(track.start), mils(track.end));
                    let way = f64::from((by - ay).atan2(bx - ax)).to_degrees();
                    let radius = (track.width.to_mils() - f64::from(RIM)) / 2.0;
                    let end = |at, from| arc_points(at, radius.max(0.0), from, from + 180.0);
                    let ring = [end([bx, by], way - 90.0), end([ax, ay], way + 90.0)].concat();
                    (track.layer, track.is_keepout, ring)
                }
                Item::Arc(i) => {
                    let arc = &parts.arcs[i];
                    let half = (arc.width.to_mils() - f64::from(RIM)) / 2.0;
                    let side = |by: f64| {
                        let radius = (arc.radius.to_mils() + by).max(0.0);
                        arc_points(mils(arc.center), radius, arc.start_angle, arc.end_angle)
                    };
                    let mut ring = side(half);
                    ring.extend(side(-half).into_iter().rev());
                    (arc.layer, arc.is_keepout, ring)
                }
                Item::Fill(i) => {
                    let fill = &parts.fills[i];
                    let ring = area_of(fill).points.into_iter();
                    let ring = ring.map(|p| p.map(|v| v as f32)).collect();
                    (fill.layer, fill.is_keepout, ring)
                }
                Item::Region(i) => {
                    let region = &parts.regions[i];
                    let ring = region.outline.iter().map(|p| mils(*p)).collect();
                    (region.layer, region.is_keepout, ring)
                }
                _ => continue,
            };
            if is_keepout && (layers::TOP..=layers::BOTTOM).contains(&layer) {
                self.draw_outline(layer, object as u32, &ring, RIM, color);
            }
        }
    }

    /// Draws lines for the connections that aren't routed yet.
    fn draw_connections(&mut self, parts: &Parts) {
        if self.footprint.is_some() {
            return;
        }
        let pieces = copper_of(parts, &self.items, &self.objects);
        let colors = std::mem::take(&mut self.colors);
        let painter = self.line(layers::CONNECTIONS, NO_OBJECT);
        connection_lines(painter, &pieces, &[], |net| color_of(colors.get(net)));
        self.colors = colors;
    }

    fn draw_board_area(&mut self) {
        let outline = std::mem::take(&mut self.outline);
        if outline.len() < 3 {
            return;
        }
        self.area(layers::BOARD, NO_OBJECT)
            .draw_area(&outline, &[], [0, 0, 0, 255]);
        self.outline = outline;
    }

    /// Components come first, so that their numbers are known when drawing their parts.
    fn number_components(&mut self) {
        let mut names = HashMap::new();
        for text in self.parts.texts.iter().filter(|t| t.is_designator) {
            names.insert(text.component_index, text.text.clone());
        }
        for i in 0..self.parts.components.len() {
            let component = &self.parts.components[i];
            let name = names.remove(&(i as i32)).filter(|n| !n.starts_with('.'));
            let name = name.or_else(|| component.source_designator.clone());
            let object = Object {
                kind: "Component",
                name: name.unwrap_or_default(),
                unique_id: component.source_unique_id.clone(),
                ..Object::default()
            };
            let object = self.add(Item::Component(i), object);
            self.owners.push(object);
        }
    }

    fn draw_region(&mut self, region: &Region, object: u32) {
        let outline: Vec<_> = match &region.shape_outline {
            Some(shape) => trace(&shape.iter().map(Corner::from).collect::<Vec<_>>()),
            None => region.outline.iter().map(|p| mils(*p)).collect(),
        };
        let v7 = region
            .additional_parameters
            .as_ref()
            .and_then(|p| p.get("V7_LAYER"));
        let layer = v7.map_or(region.layer, |name| layers::by_name(name, region.layer));
        let color = opaque(layers::color(layer));
        if region.is_board_cutout {
            self.area(layers::BOARD, object)
                .draw_area(&outline, &[], opaque(OUTSIDE));
            // Copper stays over it until polygons are poured again.
            let rim = opaque(layers::color(layers::KEEP_OUT));
            self.draw_outline(layers::KEEP_OUT, object, &outline, 4.0, rim);
        } else if region.kind == RegionKind::Copper {
            let holes: Vec<Vec<_>> = region
                .holes
                .iter()
                .map(|h| h.iter().map(|p| mils(*p)).collect())
                .collect();
            self.area(layer, object).draw_area(&outline, &holes, color);
        } else {
            // Lighter, because a cutout has copper of its layer below it until that is poured again.
            let color = opaque(layers::color(layer).map(|c| c / 2 + 127));
            self.draw_outline(layer, object, &outline, 4.0, color);
        }
    }

    fn draw_outline(
        &mut self,
        layer: i32,
        object: u32,
        points: &[Point],
        width: f32,
        color: Color,
    ) {
        let mut closed = points.to_vec();
        closed.extend(points.first());
        self.line(layer, object).draw_lines(&closed, width, color);
    }

    fn draw_fill(&mut self, fill: &Fill, object: u32) {
        let ([ax, ay], [bx, by]) = (mils(fill.corner1), mils(fill.corner2));
        let color = opaque(layers::color(fill.layer));
        let size = [(bx - ax).abs(), (by - ay).abs()];
        let angle = fill.rotation.to_radians() as f32;
        let center = [(ax + bx) / 2.0, (ay + by) / 2.0];
        let shape = Shape::rounded_box(center, size, angle, 0.0, color, object);
        self.area(fill.layer, object).push(shape);
    }

    fn draw_body(&mut self, body: &ComponentBody, object: u32) {
        let outline: Vec<_> = body.outline.iter().map(|p| mils(*p)).collect();
        let layer = layers::by_name(&body.layer_name, body.layer);
        let [r, g, b] = layers::color(layer);
        self.area(layer, object)
            .draw_area(&outline, &[], [r, g, b, 40]);
        self.draw_outline(layer, object, &outline, 1.0, [r, g, b, 160]);
    }

    fn draw_via(&mut self, via: &Via, object: u32) {
        let at = mils(via.location);
        let (diameter, hole) = (
            via.diameter.to_mils() as f32,
            via.hole_size.to_mils() as f32,
        );
        let through = via.start_layer == layers::TOP && via.end_layer == layers::BOTTOM;
        if through {
            let color = opaque(layers::color(layers::MULTI));
            self.line(layers::MULTI, object)
                .push(Shape::disc(at, diameter, color, object));
        } else {
            // Blind and buried vias show the layers they join, half and half.
            for (layer, start) in [(via.start_layer, 90.0), (via.end_layer, 270.0)] {
                let color = opaque(layers::color(layer));
                let half = arc_points(at, f64::from(diameter) / 2.0, start, start + 180.0);
                self.line(layers::MULTI, object)
                    .draw_area(&half, &[], color);
            }
        }
        let color = opaque(layers::color(layers::VIA_HOLES));
        self.line(layers::VIA_HOLES, object)
            .push(Shape::disc(at, hole, color, object));

        let expansion = if via.solder_mask_expansion_manual {
            via.solder_mask_expansion.to_mils()
        } else {
            self.expansions.via_solder
        };
        let opening = diameter + 2.0 * expansion as f32;
        for (layer, covered, side) in [
            (
                layers::TOP_SOLDER,
                via.is_tenting_top,
                via.start_layer == layers::TOP,
            ),
            (
                layers::BOTTOM_SOLDER,
                via.is_tenting_bottom,
                via.end_layer == layers::BOTTOM,
            ),
        ] {
            if side && !covered && !via.is_tented && opening > 0.0 {
                let color = opaque(layers::color(layer));
                self.area(layer, object)
                    .push(Shape::disc(at, opening, color, object));
            }
        }
    }

    fn draw_pad(&mut self, pad: &Pad, object: u32, custom: bool) {
        let through = pad.layer == layers::MULTI;
        let side = |size, shape, index| Side { size, shape, index };
        let sides = &[
            side(pad.size_top, pad.shape_top, 0),
            side(pad.size_middle, pad.shape_middle, 1),
            side(pad.size_bottom, pad.shape_bottom, 31),
        ];
        // A pad on one layer has one shape. One through all layers may have three.
        let sides = match (through, pad.mode) {
            (false, _) => &sides[..1],
            (true, 0) => &sides[..1],
            (true, _) => sides,
        };
        let color = opaque(layers::color(pad.layer));
        if !custom {
            for &side in sides {
                let painter = self.line(pad.layer, object);
                draw_pad_shape(painter, pad, side, 0.0, color, object);
            }
        }
        self.draw_pad_masks(pad, object, through, custom);
        self.draw_hole(pad, object);
        self.draw_pad_label(pad, object);
    }

    fn draw_pad_masks(&mut self, pad: &Pad, object: u32, through: bool, custom: bool) {
        if custom {
            return;
        }
        let expand = |mode: MaskExpansionMode, own: Coord, rule: f64| match mode {
            MaskExpansionMode::Manual => own.to_mils(),
            _ => rule,
        };
        let solder = expand(
            pad.solder_mask_expansion_mode,
            pad.solder_mask_expansion,
            self.expansions.solder,
        );
        let paste = expand(
            pad.paste_mask_expansion_mode,
            pad.paste_mask_expansion,
            self.expansions.paste,
        );
        let (top, bottom) = (
            through || pad.layer == layers::TOP,
            through || pad.layer == layers::BOTTOM,
        );
        let size = [pad.size_top, pad.size_bottom];
        let shape = [pad.shape_top, pad.shape_bottom];
        for (layer, wanted, side, grow) in [
            (layers::TOP_SOLDER, top && !pad.is_tenting_top, 0, solder),
            (
                layers::BOTTOM_SOLDER,
                bottom && !pad.is_tenting_bottom,
                1,
                solder,
            ),
            // Paste is only for pads that parts sit on.
            (layers::TOP_PASTE, top && !through, 0, paste),
            (layers::BOTTOM_PASTE, bottom && !through, 1, paste),
        ] {
            if wanted {
                // A pad on one layer keeps its shape in the top fields, whichever side it is on.
                let side = if through { side } else { 0 };
                let side = Side {
                    size: size[side],
                    shape: shape[side],
                    index: 0,
                };
                let color = opaque(layers::color(layer));
                let painter = self.area(layer, object);
                draw_pad_shape(painter, pad, side, grow, color, object);
            }
        }
    }

    fn draw_hole(&mut self, pad: &Pad, object: u32) {
        let Some((size, angle, corner)) = hole_of(pad) else {
            return;
        };
        let color = opaque(layers::color(layers::PAD_HOLES));
        let shape = Shape::rounded_box(mils(pad.location), size, angle, corner, color, object);
        self.line(layers::PAD_HOLES, object).push(shape);
    }

    /// Writes the pad's number and net, as large as fits.
    fn draw_pad_label(&mut self, pad: &Pad, object: u32) {
        let (width, height) = (
            pad.size_top.x.to_mils() as f32,
            pad.size_top.y.to_mils() as f32,
        );
        let number = pad.designator.as_deref().unwrap_or_default();
        let net = pad.net.as_deref().unwrap_or_default();
        // Read upright or from the right, whichever way the pad is longer.
        let quarter = (pad.rotation / 90.0).round() as i32 % 2 != 0;
        let (across, up) = if quarter {
            (height, width)
        } else {
            (width, height)
        };
        let tall = up > across * 1.2;
        let (long, short) = if tall { (up, across) } else { (across, up) };
        let angle = if tall {
            std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
        let rows: Vec<_> = [number, net]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect();
        let row = short * 0.85 / rows.len().max(1) as f32;
        for (i, text) in rows.iter().enumerate() {
            // Letters average a little over half as wide as they are high.
            let fits = (row * 0.8).min(long * 0.85 / (text.chars().count() as f32 * 0.6));
            let size = fits.min(LARGEST_LABEL);
            let y = ((rows.len() as f32 - 1.0) / 2.0 - i as f32) * row;
            let triangles = scene::text_triangles(LABEL_FONT, size.into(), text);
            let [left, bottom, right, top] = ink(&triangles);
            let shift = [-(left + right) / 2.0, y - (bottom + top) / 2.0];
            let at = mils(pad.location);
            let layer = if pad.layer == layers::BOTTOM {
                layers::BOTTOM_LABELS
            } else {
                layers::LABELS
            };
            let painter = self.line(layer, object);
            for triangle in triangles {
                let points = triangle.map(|p| turn(at, [p[0] + shift[0], p[1] + shift[1]], angle));
                painter.push(Shape::triangle(points, [255; 4], object));
            }
        }
    }

    fn draw_text(&mut self, text: &Text, content: &str, object: u32) {
        let layer = layers::of_object(text.layer, text.layer_v7);
        let color = opaque(layers::color(layer));
        let height = text.height.to_mils() as f32;
        let at = mils(text.location);
        let angle = text.rotation.to_radians() as f32;
        let flip = if text.is_mirrored { -1.0 } else { 1.0 };
        let place = |p: Point| turn(at, [p[0] * flip, p[1]], angle);

        if text.text_kind == PcbTextKind::BarCode {
            self.draw_barcode(text, object, layer, color, place);
            return;
        }
        let width = text.stroke_width.to_mils() as f32;
        if text.text_kind == PcbTextKind::Stroke
            && self.draw_strokes(content, height, width, (layer, object, color), place)
        {
            return;
        }
        // TrueType, and letters the stroke font lacks.
        let family = text
            .font_name
            .as_deref()
            .unwrap_or("Arial")
            .trim_matches('"');
        let font = Font {
            family,
            bold: text.font_bold,
            italic: text.font_italic,
        };
        // The height covers a line from its highest to its lowest point.
        let metrics = scene::face_metrics(font);
        let em = metrics.em_for_cell(height.into());
        let rows: Vec<_> = content
            .split('\n')
            .map(|r| r.trim_end_matches('\r'))
            .collect();
        let mut triangles = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let y = (rows.len() - 1 - i) as f32 * height;
            let letters = scene::text_triangles(font, em, row);
            triangles.extend(letters.into_iter().map(|t| t.map(|p| [p[0], p[1] + y])));
        }
        // The text sits with the edges of its ink on its location, or of its box if inverted.
        let mut bounds = ink(&triangles);
        let mut ink_color = color;
        if text.is_inverted {
            let border = text.inverted_border.to_mils() as f32;
            let (mut width, mut depth) = (
                bounds[2] - bounds[0] + 2.0 * border,
                bounds[3] - bounds[1] + 2.0 * border,
            );
            if text.use_inverted_rectangle {
                width = text.inverted_rect_width.to_mils() as f32;
                depth = text.inverted_rect_height.to_mils() as f32;
            }
            let corners = [[0.0, 0.0], [width, 0.0], [width, depth], [0.0, depth]].map(place);
            self.line(layer, object).draw_area(&corners, &[], color);
            bounds[0] -= (width - (bounds[2] - bounds[0])) / 2.0;
            bounds[1] -= (depth - (bounds[3] - bounds[1])) / 2.0;
            ink_color = [0, 0, 0, 255];
        }
        let painter = self.line(layer, object);
        for triangle in triangles {
            let points = triangle.map(|p| place([p[0] - bounds[0], p[1] - bounds[1]]));
            painter.push(Shape::triangle(points, ink_color, object));
        }
        for (i, row) in rows.iter().enumerate().filter(|(_, row)| !row.is_empty()) {
            let y = (rows.len() - 1 - i) as f32 * height - bounds[1];
            let long = scene::text_width(font, em, row) as f32;
            let ends = [0.0, long].map(|x| place([x - bounds[0], y]));
            self.words
                .push(word(layer, row, ends[0], ends[1], em as f32));
        }
    }

    /// Draws text with lines. Returns whether the font for that has all of its letters.
    fn draw_strokes(
        &mut self,
        content: &str,
        height: f32,
        width: f32,
        (layer, object, color): (i32, u32, Color),
        place: impl Fn(Point) -> Point,
    ) -> bool {
        let Some(strokes) = stroke_font::layout(content, height) else {
            return false;
        };
        let painter = self.line(layer, object);
        let mut long = 0.0f32;
        for line in strokes.lines {
            long = line.iter().fold(long, |long, p| long.max(p[0]));
            let points: Vec<_> = line.into_iter().map(&place).collect();
            painter.draw_lines(&points, width, color);
        }
        let ends = [place([0.0, 0.0]), place([long, 0.0])];
        self.words
            .push(word(layer, content, ends[0], ends[1], height));
        true
    }

    /// Draws the bars Altium stored with the text.
    fn draw_barcode(
        &mut self,
        text: &Text,
        object: u32,
        layer: i32,
        color: Color,
        place: impl Fn(Point) -> Point,
    ) {
        let width = text.bar_code_full_width.to_mils() as f32;
        let height = text.bar_code_full_height.to_mils() as f32;
        let bars: Vec<_> = text
            .bar_code_bit_pattern
            .as_deref()
            .unwrap_or_default()
            .bytes()
            .collect();
        let margin = text.bar_code_x_margin.to_mils() as f32;
        let bar = (width - 2.0 * margin) / bars.len().max(1) as f32;
        let painter = self.line(layer, object);
        for (i, _) in bars
            .iter()
            .enumerate()
            .filter(|(_, b)| (**b == b'1') != text.bar_code_inverted)
        {
            let left = margin + i as f32 * bar;
            let corners = [
                [left, 0.0],
                [left + bar, 0.0],
                [left + bar, height],
                [left, height],
            ];
            painter.draw_area(&corners.map(&place), &[], color);
        }
        if bars.is_empty() {
            let corners = [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]].map(place);
            self.draw_outline(layer, object, &corners, 1.0, color);
        }
    }

    /// Ties objects to their records.
    fn number_records(&mut self) {
        // In a library, where the objects of each kind are. The first record is the footprint's
        // name.
        let mut records: HashMap<u8, Vec<u32>> = HashMap::new();
        if let Some(footprint) = &self.footprint {
            let order = footprint.primitive_order.iter();
            for (kind, record) in order.zip(&footprint.primitive_records) {
                let list = records.entry(*kind).or_default();
                list.push(*record as u32 + 1);
            }
        }
        for (object, item) in self.objects.iter_mut().zip(&self.items) {
            let (kind, index) = match *item {
                Item::Arc(i) => (kind::ARC, i),
                Item::Pad(i) => (kind::PAD, i),
                Item::Via(i) => (kind::VIA, i),
                Item::Track(i) => (kind::TRACK, i),
                Item::Text(i) => (kind::TEXT, i),
                Item::Fill(i) => (kind::FILL, i),
                Item::Region(i) => (kind::REGION, i),
                Item::Body(i) => (kind::BODY, i),
                Item::Component(i) => (pcb::COMPONENT, i),
                Item::Polygon(i) => (pcb::POLYGON, i),
                Item::Room(i) => (pcb::ROOM, i),
                Item::Array(i) => (pcb::ARRAY, i),
                Item::Dimension(i) => (pcb::DIMENSION, i),
            };
            object.record = match self.footprint {
                Some(_) => records.get(&kind).and_then(|r| r.get(index)).copied(),
                None => {
                    let is_own = self.own.get(&kind).is_some_and(|count| index < *count);
                    is_own.then(|| pcb::Id(kind, index).number())
                }
            };
        }
    }

    fn finish(
        mut self,
        parts: Parts,
        info: BoardLayers,
        nets: &[String],
        datum: CoordPoint,
        metric: bool,
        has_planes: bool,
    ) -> Page {
        let mut drawn: BTreeMap<i32, Vec<Shape>> = BTreeMap::new();
        for (layer, painter) in self.areas.into_iter().chain(self.lines) {
            drawn
                .entry(layer)
                .or_default()
                .extend(painter.into_shapes());
        }
        drawn.retain(|_, shapes| !shapes.is_empty());
        let described = info.describe(drawn.keys().copied());

        let layers = described.iter().map(|layer| {
            let shapes = drawn.remove(&layer.id).unwrap_or_default();
            scene::Layer {
                id: layer.id,
                shapes,
            }
        });
        let scene = Scene {
            // Positions stay the same while the board changes.
            origin: [0.0; 2],
            layers: layers.collect(),
            pictures: Vec::new(),
            words: std::mem::take(&mut self.words),
        };

        let area = if self.outline.len() >= 3 {
            let points = self.outline.iter().map(|p| [p[0], p[1], p[0], p[1]]);
            points.reduce(scene::join)
        } else {
            scene.bounds()
        };
        let mut members: Vec<Net> = nets
            .iter()
            .enumerate()
            .map(|(i, name)| Net {
                name: name.clone(),
                objects: Vec::new(),
                color: self.colors.get(i).copied().unwrap_or_default(),
            })
            .collect();
        for (i, object) in self.objects.iter().enumerate() {
            if let Some(net) = object.net {
                members[net as usize].objects.push(i as u32);
            }
        }
        let in_arrays = objects_in(&self.arrays, &self.items, &self.objects, &scene);
        let zones = component_zones(&scene, &self.objects, &parts.components, &described);
        let area = match self.footprint {
            Some(_) => scene::join(area.unwrap_or_default(), [-100.0, -100.0, 100.0, 100.0]),
            None => area.unwrap_or([-500.0, -500.0, 500.0, 500.0]),
        };
        let footprint = |get: fn(&Component) -> Option<String>| {
            self.footprint.as_ref().and_then(get).unwrap_or_default()
        };
        let mut page = Page {
            name: self.name,
            component: footprint(|f| Some(f.name.clone())),
            description: footprint(|f| f.description.clone()),
            area: with_margin(area),
            scene,
            layers: described,
            zones,
            datum: [datum.x.to_mils(), datum.y.to_mils()],
            metric,
            objects: self.objects,
            nets: members,
            content: Box::new(Blank),
        };
        let mut board = Board {
            layout: OnceLock::new(),
            design: self.design,
            rooms: self.placed_rooms,
            arrays: self.arrays,
            dimensions: self.dimensions,
            in_arrays,
            stack: self.stack,
            own_nets: self.own_nets,
            own_polygons: self.own.get(&pcb::POLYGON).copied().unwrap_or(0),
            edges: edges(&self.outline, &parts),
            connections: connections(&parts),
            parts,
            items: self.items,
            info,
            footprint: self.footprint.clone(),
            planes: Vec::new(),
        };
        if has_planes {
            // Which parts there are depends on the rules, which need the rest.
            board.planes = planes::parts(&board, &page);
            draw_planes(&board, &mut page);
        }
        page.content = Box::new(board);
        page
    }
}

/// Stands in for a board while it is put together.
struct Blank;

impl PageContent for Blank {
    fn properties(&self, _: &Page, _: u32) -> Vec<Section> {
        Vec::new()
    }
}

/// Draws lines for the connections that nothing makes.
/// The color of a net's connection lines.
fn color_of(net: Option<&NetColor>) -> [u8; 4] {
    let own = net.and_then(|n| n.color);
    opaque(own.unwrap_or_else(|| layers::color(layers::CONNECTIONS)))
}

fn connection_lines(
    painter: &mut Painter,
    pieces: &[Copper],
    planes: &[planes::Part],
    color: impl Fn(usize) -> [u8; 4],
) {
    let mut groups = copper::groups(pieces, &copper::Index::new(pieces));
    planes::join(pieces, &mut groups, planes);
    let point = |at: copper::At| at.map(|v| v as f32);
    for line in copper::missing(pieces, &groups) {
        let color = color(line.net as usize);
        painter.draw_line(point(line.from), point(line.to), 0.5, color);
    }
}

/// Draws the copper of internal planes, and then the connections that are still missing. What is
/// drawn on a plane is a gap, so it isn't shown as copper.
fn draw_planes(board: &Board, page: &mut Page) {
    let mut lines = Painter::default();
    let pieces = copper_of(&board.parts, &board.items, &page.objects);
    let color = |net: usize| color_of(page.nets.get(net).map(|n| &n.color));
    connection_lines(&mut lines, &pieces, &board.planes, color);
    let mut lines = lines.into_shapes();
    for (layer, info) in page.scene.layers.iter_mut().zip(&mut page.layers) {
        if layer.id == layers::CONNECTIONS {
            layer.shapes.append(&mut lines);
        }
        let own: Vec<_> = board
            .planes
            .iter()
            .filter(|p| p.layer == layer.id)
            .collect();
        if own.is_empty() {
            continue;
        }
        let [r, g, b] = layers::color(layer.id);
        let mut painter = Painter::default();
        painter.set_object(NO_OBJECT);
        for area in own.iter().flat_map(|p| &p.copper) {
            let ring = |r: &pour::Ring| r.iter().map(|p| p.map(|v| v as f32)).collect::<Vec<_>>();
            let holes: Vec<_> = area[1..].iter().map(ring).collect();
            painter.draw_area(&ring(&area[0]), &holes, [r, g, b, 255]);
        }
        // Gaps stay visible as thin lines of their own, so that they can be found and selected.
        let mut shapes = painter.into_shapes();
        for shape in &mut layer.shapes {
            shape.color = [r / 3, g / 3, b / 3, 255];
        }
        shapes.append(&mut layer.shapes);
        layer.shapes = shapes;
        info.used = true;
    }
}

/// The copper of a board, for finding out what is connected.
fn copper_of(parts: &Parts, items: &[Item], objects: &[Object]) -> Vec<Copper> {
    // Boards inside a panel are finished, and their nets are their own.
    let mut pieces = all_copper(parts, items, objects);
    pieces.retain(|p| objects[p.object as usize].record.is_some());
    pieces
}

/// The same, with that of boards inside a panel.
fn all_copper(parts: &Parts, items: &[Item], objects: &[Object]) -> Vec<Copper> {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let on = |layer: i32| match layer {
        layers::TOP..=layers::BOTTOM => 1u32 << (layer - layers::TOP),
        _ => 0,
    };
    let mut pieces = Vec::new();
    for (number, (item, object)) in items.iter().zip(objects).enumerate() {
        let is_poured = parts.polygon_of(item).is_some();
        let mut add = |layers: u32, outline: Outline, anchors: Vec<copper::At>| {
            if layers != 0 && !outline.points.is_empty() {
                let number = number as u32;
                // Copper that a pour leaves by itself needs no connection.
                let anchors = if is_poured { Vec::new() } else { anchors };
                pieces.push(Copper::new(number, object.net, layers, outline, anchors));
            }
        };
        match *item {
            Item::Track(i) => {
                let track = &parts.tracks[i];
                let ends = vec![at(track.start), at(track.end)];
                if !track.is_keepout {
                    let outline = Outline::line(ends.clone(), track.width.to_mils());
                    add(
                        on(layers::of_object(track.layer, track.layer_v7)),
                        outline,
                        ends,
                    );
                }
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                let points = arc_points(
                    mils(arc.center),
                    arc.radius.to_mils(),
                    arc.start_angle,
                    arc.end_angle,
                );
                let points: Vec<_> = points.into_iter().map(|p| p.map(f64::from)).collect();
                let ends = points.first().into_iter().chain(points.last());
                let ends = ends.copied().collect();
                if !arc.is_keepout {
                    let outline = Outline::line(points, arc.width.to_mils());
                    add(
                        on(layers::of_object(arc.layer, arc.layer_v7)),
                        outline,
                        ends,
                    );
                }
            }
            Item::Via(i) => {
                let via = &parts.vias[i];
                let (from, to) = (via.start_layer.max(1), via.end_layer.min(layers::BOTTOM));
                let layers = (from..=to).map(on).fold(0, |a, b| a | b);
                let size = via.diameter.to_mils();
                let center = at(via.location);
                let outline = Outline::rounded(center, [size; 2], 0.0, size / 2.0);
                add(layers, outline, vec![center]);
            }
            Item::Pad(i) => {
                let pad = &parts.pads[i];
                let sides = if pad.layer != layers::MULTI {
                    vec![(on(pad.layer), pad.size_top, pad.shape_top, 0)]
                } else if pad.mode == 0 {
                    vec![(u32::MAX, pad.size_top, pad.shape_top, 0)]
                } else {
                    let (top, bottom) = (on(layers::TOP), on(layers::BOTTOM));
                    vec![
                        (top, pad.size_top, pad.shape_top, 0),
                        (!(top | bottom), pad.size_middle, pad.shape_middle, 1),
                        (bottom, pad.size_bottom, pad.shape_bottom, 31),
                    ]
                };
                for (layers, size, shape, index) in sides {
                    let size = [size.x.to_mils(), size.y.to_mils()];
                    if size[0] <= 0.0 || size[1] <= 0.0 {
                        continue;
                    }
                    let center = at(pad.location);
                    let offset = [
                        pad.offset_x_from_hole_center[index],
                        pad.offset_y_from_hole_center[index],
                    ];
                    let [x, y] = offset.map(|v| Coord::from_raw(v).to_mils());
                    let (sin, cos) = pad.rotation.to_radians().sin_cos();
                    let middle = [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos];
                    let short = size[0].min(size[1]);
                    let corner = match shape {
                        PadShape::Round => short / 2.0,
                        PadShape::RoundedRectangle => {
                            f64::from(pad.corner_radius_percentage.clamp(0, 100)) / 200.0 * short
                        }
                        _ => 0.0,
                    };
                    let cut = match shape {
                        PadShape::Octagonal => short / 4.0,
                        PadShape::ChamferedRectangle => {
                            f64::from(pad.corner_radius_percentage.clamp(0, 100)) / 200.0 * short
                        }
                        _ => 0.0,
                    };
                    let outline = if cut > 0.0 {
                        Outline::cut(middle, size, pad.rotation, cut)
                    } else {
                        Outline::rounded(middle, size, pad.rotation, corner)
                    };
                    add(layers, outline, vec![center]);
                }
            }
            Item::Fill(i) => {
                let fill = &parts.fills[i];
                if !fill.is_keepout {
                    let outline = area_of(fill);
                    let middle = outline.middle();
                    add(on(fill.layer), outline, vec![middle]);
                }
            }
            Item::Region(i) => {
                let region = &parts.regions[i];
                let is_copper = region.kind == RegionKind::Copper && !region.is_board_cutout;
                if is_copper && !region.is_keepout {
                    let ring = |points: &[CoordPoint]| points.iter().map(|p| at(*p)).collect();
                    let outline: Vec<_> = ring(&region.outline);
                    let holes = region.holes.iter().map(|h| ring(h)).collect();
                    // Without anchors, because copper that a pour leaves by itself needs no connection.
                    add(on(region.layer), Outline::area(outline, holes), Vec::new());
                }
            }
            Item::Component(_)
            | Item::Text(_)
            | Item::Body(_)
            | Item::Polygon(_)
            | Item::Room(_)
            | Item::Array(_)
            | Item::Dimension(_) => {}
        }
    }
    pieces
}

fn word(layer: i32, text: &str, at: Point, end: Point, height: f32) -> scene::Word {
    scene::Word {
        layer,
        text: text.to_owned(),
        at,
        along: [end[0] - at[0], end[1] - at[1]],
        height,
    }
}

fn edges(outline: &[Point], parts: &Parts) -> Vec<Vec<[f64; 2]>> {
    let at = |p: &CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let cutouts = parts.regions.iter().filter(|r| r.is_board_cutout);
    let cutouts = cutouts.map(|r| r.outline.iter().map(at).collect());
    let outline = outline.iter().map(|p| p.map(f64::from)).collect();
    let all = std::iter::once(outline).chain(cutouts);
    all.filter(|ring: &Vec<_>| ring.len() > 2).collect()
}

/// Where new tracks can start or end, for attracting the pointer.
fn connections(parts: &Parts) -> Vec<(Vec<[f64; 2]>, bool)> {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let is_copper = |layer: i32| (layers::TOP..=layers::BOTTOM).contains(&layer);
    let pads = parts.pads.iter().map(|p| (vec![at(p.location)], false));
    let vias = parts.vias.iter().map(|v| (vec![at(v.location)], false));
    let is_drawn = |i: &usize| parts.polygon_of(&Item::Track(*i)).is_none();
    let tracks = (0..parts.tracks.len())
        .filter(is_drawn)
        .map(|i| &parts.tracks[i]);
    let tracks = tracks.filter(|t| is_copper(t.layer));
    let tracks = tracks.map(|t| (vec![at(t.start), at(t.end)], true));
    pads.chain(vias).chain(tracks).collect()
}

const KEEP_OUT: i32 = 56;

fn area_of(fill: &Fill) -> Outline {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let ([ax, ay], [bx, by]) = (at(fill.corner1), at(fill.corner2));
    let middle = [(ax + bx) / 2.0, (ay + by) / 2.0];
    let size = [(bx - ax).abs(), (by - ay).abs()];
    Outline::rounded(middle, size, fill.rotation, 0.0)
}

/// What a keepout can keep out, as bits.
mod keeps_out {
    pub const VIAS: u8 = 1;
    pub const TRACKS: u8 = 2;
    /// Poured copper, regions and fills.
    pub const COPPER: u8 = 4;
    /// Pads on one side.
    pub const SMD_PADS: u8 = 8;
    /// Pads with a hole.
    pub const HOLE_PADS: u8 = 16;
    pub const EVERYTHING: u8 = 31;

    /// How Altium's Properties panel calls them, and the fields that change them.
    pub const NAMES: [(u8, &str, &str); 5] = [
        (VIAS, "Via", "KeepoutVias"),
        (TRACKS, "Track", "KeepoutTracks"),
        (COPPER, "Copper", "KeepoutCopper"),
        (SMD_PADS, "SMD Pad", "KeepoutSmdPads"),
        (HOLE_PADS, "TH Pad", "KeepoutThPads"),
    ];
}

/// What a keepout keeps out, if its record says so. Those of older files don't, and keep out everything.
fn restrictions(parts: &Parts, item: &Item) -> Option<u8> {
    let of_record = |raw: &Option<Vec<u8>>, at: usize| raw.as_ref()?.get(at).copied();
    match *item {
        Item::Track(i) => of_record(&parts.tracks[i].raw_record, 45),
        Item::Arc(i) => of_record(&parts.arcs[i].raw_record, 56),
        Item::Fill(i) => of_record(&parts.fills[i].raw_record, 46),
        Item::Region(i) => {
            let fields = parts.regions[i].additional_parameters.as_ref()?;
            fields.get("KEEPOUTRESTRICTIONS")?.trim().parse().ok()
        }
        _ => None,
    }
}

/// What a keepout keeps out, to be chosen. Records of older files have no place for that.
fn restriction_section(parts: &Parts, item: &Item) -> Option<Section> {
    let keeps = |layer: i32, is_keepout: bool| is_keepout || layer == KEEP_OUT;
    let (is_keepout, is_newer) = match *item {
        Item::Track(i) => (
            keeps(parts.tracks[i].layer, parts.tracks[i].is_keepout),
            false,
        ),
        Item::Arc(i) => (keeps(parts.arcs[i].layer, parts.arcs[i].is_keepout), false),
        Item::Fill(i) => (
            keeps(parts.fills[i].layer, parts.fills[i].is_keepout),
            false,
        ),
        // These have fields with names, which can be added.
        Item::Region(i) => {
            let region = &parts.regions[i];
            let is_keepout = keeps(region.layer, region.is_keepout);
            (is_keepout && !region.is_board_cutout, true)
        }
        _ => return None,
    };
    let bits = restrictions(parts, item);
    if !is_keepout || bits.is_none() && !is_newer {
        return None;
    }
    let bits = bits.unwrap_or(keeps_out::EVERYTHING);
    let section = Section::new("Keepout Restrictions");
    Some(
        keeps_out::NAMES
            .iter()
            .fold(section, |section, (bit, name, key)| {
                section.flag(name, bits & bit != 0).key(key)
            }),
    )
}

/// Areas that something may not enter, as copper without a net, and what they keep out. `what` has bits of
/// `keeps_out`.
fn keepouts(parts: &Parts, items: &[Item], objects: &[Object], what: u8) -> Vec<(Copper, u8)> {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let on = |layer: i32, is_keepout: bool| match layer {
        KEEP_OUT => u32::MAX,
        layers::TOP..=layers::BOTTOM if is_keepout => 1u32 << (layer - layers::TOP),
        _ => 0,
    };
    let mut pieces = Vec::new();
    for (number, (item, object)) in items.iter().zip(objects).enumerate() {
        let (layers, outline) = match *item {
            Item::Track(i) => {
                let track = &parts.tracks[i];
                let ends = vec![at(track.start), at(track.end)];
                let outline = Outline::line(ends, track.width.to_mils());
                (on(track.layer, track.is_keepout), outline)
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                let (center, radius) = (mils(arc.center), arc.radius.to_mils());
                let points = arc_points(center, radius, arc.start_angle, arc.end_angle);
                let points = points.into_iter().map(|p| p.map(f64::from)).collect();
                let outline = Outline::line(points, arc.width.to_mils());
                (on(arc.layer, arc.is_keepout), outline)
            }
            Item::Region(i) => {
                let region = &parts.regions[i];
                let points = region.outline.iter().map(|p| at(*p)).collect();
                let ring = |hole: &Vec<CoordPoint>| hole.iter().map(|p| at(*p)).collect();
                let holes = region.holes.iter().map(ring).collect();
                let layers = on(region.layer, region.is_keepout);
                (layers, Outline::area(points, holes))
            }
            Item::Fill(i) => {
                let fill = &parts.fills[i];
                (on(fill.layer, fill.is_keepout), area_of(fill))
            }
            // Holes that are larger than their pads.
            Item::Pad(i) => {
                let pad = &parts.pads[i];
                let hole = pad.hole_size.to_mils();
                let size = pad.size_top.x.to_mils().min(pad.size_top.y.to_mils());
                if hole <= size {
                    continue;
                }
                let long = match pad.hole_type {
                    PadHoleType::Slot => Coord::from_raw(pad.hole_slot_length).to_mils(),
                    _ => hole,
                };
                let angle = pad.rotation + pad.hole_rotation;
                let size = [long.max(hole), hole];
                let outline = Outline::rounded(at(pad.location), size, angle, hole / 2.0);
                (u32::MAX, outline)
            }
            _ => continue,
        };
        let bits = restrictions(parts, item).unwrap_or(keeps_out::EVERYTHING);
        if layers != 0 && bits & what != 0 && object.record.is_some() && !outline.points.is_empty()
        {
            let copper = Copper::new(number as u32, None, layers, outline, Vec::new());
            pieces.push((copper, bits));
        }
    }
    pieces
}

fn with_margin([left, bottom, right, top]: [f32; 4]) -> [f32; 4] {
    let margin = 0.03 * (right - left).max(top - bottom).max(50.0);
    [left - margin, bottom - margin, right + margin, top + margin]
}

/// The space each component's pads and drawing take up. Texts don't count.
fn component_zones(
    scene: &Scene,
    objects: &[Object],
    components: &[Component],
    layers: &[LayerInfo],
) -> Vec<Zone> {
    let mut bounds: Vec<Option<[f32; 4]>> = vec![None; components.len()];
    for shape in scene
        .layers
        .iter()
        .flat_map(|l| &l.shapes)
        .filter(|s| s.object != NO_OBJECT)
    {
        let object = &objects[shape.object as usize];
        // Component objects are numbered first, in the same order as `components`.
        let owner = object.owner.and_then(|o| bounds.get_mut(o as usize));
        if let (Some(owner), false) = (
            owner,
            matches!(object.kind, "Designator" | "Comment" | "Text"),
        ) {
            *owner = Some(owner.map_or(shape.bounds(), |b| scene::join(b, shape.bounds())));
        }
    }
    let zones = bounds
        .into_iter()
        .zip(components)
        .enumerate()
        .filter_map(|(i, (bounds, c))| {
            let layer = layers.iter().position(|l| l.id == c.layer);
            Some(Zone {
                object: i as u32,
                bounds: bounds?,
                layer,
            })
        });
    zones.collect()
}

/// The bounds of some triangles, or zeros if there are none.
fn ink(triangles: &[[Point; 3]]) -> [f32; 4] {
    let points = triangles.iter().flatten().map(|p| [p[0], p[1], p[0], p[1]]);
    points.reduce(scene::join).unwrap_or_default()
}

/// A pad as it is on one side of the board.
#[derive(Clone, Copy)]
struct Side {
    size: CoordPoint,
    shape: PadShape,
    /// Position in the pad's lists of offsets.
    index: usize,
}

/// Draws a pad's outline, `grow` mils larger on every side.
fn draw_pad_shape(
    painter: &mut Painter,
    pad: &Pad,
    side: Side,
    grow: f64,
    color: Color,
    object: u32,
) {
    let Side { size, shape, index } = side;
    let width = (size.x.to_mils() + 2.0 * grow) as f32;
    let height = (size.y.to_mils() + 2.0 * grow) as f32;
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let angle = pad.rotation.to_radians() as f32;
    let offset = [
        pad.offset_x_from_hole_center[index],
        pad.offset_y_from_hole_center[index],
    ];
    let offset = offset.map(|v| Coord::from_raw(v).to_mils() as f32);
    let at = turn(mils(pad.location), offset, angle);
    let short = width.min(height);
    let percent = pad.corner_radius_percentage.clamp(0, 100) as f32 / 100.0;
    // Growing a rounded corner also grows its radius.
    let corner = (short - 2.0 * grow as f32) / 2.0 * percent + grow as f32;
    let radius = match shape {
        PadShape::Round => short / 2.0,
        PadShape::RoundedRectangle => corner.max(0.0),
        PadShape::Octagonal | PadShape::ChamferedRectangle => {
            let cut = if shape == PadShape::Octagonal {
                short / 4.0
            } else {
                corner.max(0.0)
            };
            let (x, y) = (width / 2.0, height / 2.0);
            let corners = [
                [x - cut, y],
                [cut - x, y],
                [-x, y - cut],
                [-x, cut - y],
                [cut - x, -y],
                [x - cut, -y],
                [x, cut - y],
                [x, y - cut],
            ];
            painter.draw_area(&corners.map(|p| turn(at, p, angle)), &[], color);
            return;
        }
        _ => 0.0,
    };
    painter.push(Shape::rounded_box(
        at,
        [width, height],
        angle,
        radius,
        color,
        object,
    ));
}

/// The net and polygon pour a region belongs to, which only its raw record says.
#[derive(Debug, Default, PartialEq)]
struct Link {
    net: Option<usize>,
    polygon: Option<usize>,
}

impl Link {
    /// Every board object starts with its layer (1 byte), flags (2), net (2) and polygon (2).
    /// 0xFFFF stands for none.
    fn of(region: &Region) -> Self {
        Self::read(region.raw_record.as_deref().unwrap_or_default())
    }

    fn read(raw: &[u8]) -> Self {
        let number = |at: usize| {
            let value = u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?);
            (value != u16::MAX).then_some(usize::from(value))
        };
        Self {
            net: number(3),
            polygon: number(5),
        }
    }
}

fn polygon_name(polygon: &Polygon) -> Option<String> {
    pcb::polygon_name(polygon.name.as_deref())
}

fn region_kind(region: &Region) -> &'static str {
    match region.kind {
        _ if region.is_board_cutout => "Board Cutout",
        RegionKind::PolygonCutout => "Polygon Pour Cutout",
        RegionKind::Cavity => "Cavity",
        _ if region.is_teardrop => "Teardrop",
        _ => "Region",
    }
}

/// What a text says, with the common special strings filled in.
fn content(text: &Text, component: Option<&Component>, info: &BoardLayers) -> String {
    let raw = text
        .converted_string
        .as_deref()
        .filter(|t| !t.is_empty())
        .unwrap_or(&text.text);
    let special = raw.to_ascii_uppercase();
    let filled = match (special.as_str(), component) {
        (".DESIGNATOR", Some(c)) => c.source_designator.clone(),
        (".COMMENT", Some(c)) => c.comment.clone(),
        (".LAYER_NAME", _) => Some(info.name(layers::of_object(text.layer, text.layer_v7))),
        _ => None,
    };
    filled.unwrap_or_else(|| raw.to_owned())
}

/// The net of an object, which can be any of the board's.
#[derive(Clone, Copy)]
struct Nets<'a> {
    page: &'a Page,
    object: u32,
    /// How many of the nets are the board's own. The others are of boards inside it.
    own: usize,
}

impl Nets<'_> {
    fn row(self, section: Section) -> Section {
        let object = self.page.object(self.object);
        // Footprints in a library have no nets.
        if self.own == 0 || object.is_none_or(|o| o.record.is_none()) {
            return section.net(self.page.net_name(self.object));
        }
        let names = self.page.nets.iter().take(self.own).enumerate();
        let mut names: Vec<_> = names.map(|(i, n)| (i as i32, n.name.as_str())).collect();
        names.sort_by_cached_key(|(_, name)| natural(name));
        names.insert(0, (-1, "No Net"));
        let net = object.and_then(|o| o.net).map_or(-1, |n| n as i32);
        section.choice("Net", "Net", net, &names)
    }
}

struct Board {
    /// Everything a new track has to keep away from, once it was needed.
    layout: OnceLock<push::Layout>,
    design: Design,
    rooms: Vec<Room>,
    arrays: Vec<Array>,
    dimensions: Vec<Dimension>,
    /// Which array each object from another file is in, by the arrays' objects.
    in_arrays: HashMap<u32, u32>,
    stack: length::Stack,
    own_nets: usize,
    own_polygons: usize,
    /// The outline of the board and of holes in it.
    edges: Vec<Vec<[f64; 2]>>,
    /// Where tracks can connect: the middle of pads and vias, and along tracks.
    connections: Vec<(Vec<[f64; 2]>, bool)>,
    parts: Parts,
    items: Vec<Item>,
    info: BoardLayers,
    footprint: Option<Component>,
    planes: Vec<planes::Part>,
}

/// Which array each object from another file is in. Those have no record here.
fn objects_in(
    arrays: &[Array],
    items: &[Item],
    objects: &[Object],
    scene: &Scene,
) -> HashMap<u32, u32> {
    let mut found = HashMap::new();
    if arrays.is_empty() {
        return found;
    }
    for shape in scene.layers.iter().flat_map(|l| &l.shapes) {
        let object = objects.get(shape.object as usize);
        if object.is_none_or(|o| o.record.is_some()) || found.contains_key(&shape.object) {
            continue;
        }
        let [left, bottom, right, top] = shape.bounds().map(f64::from);
        let middle = [(left + right) / 2.0, (bottom + top) / 2.0];
        let array = arrays.iter().position(|a| a.has(middle));
        let own = |at: usize| {
            items
                .iter()
                .position(|i| matches!(i, Item::Array(a) if *a == at))
        };
        if let Some(array) = array.and_then(own) {
            found.insert(shape.object, array as u32);
            // Components draw nothing themselves.
            if let Some(owner) = object.and_then(|o| o.owner) {
                found.insert(owner, array as u32);
            }
        }
    }
    found
}

impl PageContent for Board {
    fn array_of(&self, object: u32) -> Option<u32> {
        self.in_arrays.get(&object).copied()
    }

    fn is_group(&self, object: u32) -> bool {
        match self.items.get(object as usize) {
            Some(
                Item::Component(_)
                | Item::Polygon(_)
                | Item::Room(_)
                | Item::Array(_)
                | Item::Dimension(_),
            ) => true,
            Some(item) => self.parts.polygon_of(item).is_some(),
            None => false,
        }
    }

    fn is_locked(&self, object: u32) -> bool {
        let parts = &self.parts;
        let on = |value: Option<&String>| value.is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
        let polygon = |i: usize| {
            let fields = parts.polygons.get(i);
            let fields = fields.and_then(|p| p.additional_parameters.as_ref());
            on(fields.and_then(|f| f.get("LOCKED")))
        };
        match self.items.get(object as usize) {
            Some(&Item::Component(i)) => {
                on(parts.components[i].additional_parameters.get("LOCKED"))
            }
            // Copper goes by its polygon.
            Some(item) if parts.polygon_of(item).is_some() => {
                parts.polygon_of(item).is_some_and(polygon)
            }
            Some(&Item::Track(i)) => parts.tracks[i].is_locked,
            Some(&Item::Arc(i)) => parts.arcs[i].is_locked,
            Some(&Item::Pad(i)) => parts.pads[i].is_locked,
            Some(&Item::Via(i)) => parts.vias[i].is_locked,
            Some(&Item::Text(i)) => parts.texts[i].is_locked,
            Some(&Item::Fill(i)) => parts.fills[i].is_locked,
            Some(&Item::Region(i)) => parts.regions[i].is_locked,
            Some(&Item::Body(i)) => parts.bodies[i].is_locked,
            Some(&Item::Polygon(i)) => polygon(i),
            Some(&Item::Room(rule)) => self.room(rule).is_some_and(|r| r.is_on("LOCKED")),
            Some(&Item::Array(at)) => on(self.arrays[at].fields.get("LOCKED").as_ref()),
            Some(&Item::Dimension(at)) => on(self.dimensions[at].fields.get("LOCKED").as_ref()),
            None => false,
        }
    }

    fn route(&self, page: &Page, request: &Request) -> Route {
        let part = |object| self.part_of_route(page, object);
        route::route(
            &drc::Check::new(self, page),
            self.layout(page),
            request,
            part,
        )
    }

    fn route_pair(&self, page: &Page, request: &PairRequest) -> PairRoute {
        let part = |object| self.part_of_route(page, object);
        let check = drc::Check::new(self, page);
        pairs::route(&check, self.layout(page), request, part)
    }

    fn tune(&self, page: &Page, request: &TuneRequest) -> Option<Tuned> {
        length::tune(&drc::Check::new(self, page), self.layout(page), request)
    }

    fn net_lengths(&self, page: &Page) -> Vec<NetLength> {
        drc::Check::new(self, page).net_lengths(&page.copper())
    }

    fn polygon_of(&self, object: u32) -> Option<usize> {
        match self.items.get(object as usize)? {
            Item::Polygon(i) => Some(*i),
            item => self.parts.polygon_of(item),
        }
    }

    fn planes(&self, page: &Page) -> Vec<PlanePart> {
        let count = |layer| self.planes.iter().filter(|p| p.layer == layer).count();
        let part = |part: &planes::Part| PlanePart {
            layer: part.layer,
            net: part
                .net
                .and_then(|n| page.nets.get(n as usize))
                .map(|n| n.name.clone()),
            outline: part.area[0].clone(),
            holes: part.area[1..].to_vec(),
            is_split: count(part.layer) > 1,
            polygon: part.polygon,
            objects: part.joined.clone(),
        };
        self.planes.iter().map(part).collect()
    }

    fn polygons(&self, page: &Page) -> Vec<crate::PolygonEntry> {
        let polygons = self.parts.polygons.iter().enumerate();
        // Those of other boards in a panel can't be changed.
        let polygons = polygons.take(self.own_polygons);
        let polygons = polygons.filter(|(_, p)| p.polygon_type != SPLIT_PLANE);
        let poured: std::collections::HashSet<_> = self
            .items
            .iter()
            .filter_map(|i| self.parts.polygon_of(i))
            .collect();
        let entry = |(index, polygon): (usize, &Polygon)| {
            let more = polygon.additional_parameters.as_ref();
            let is_on = |key: &str| {
                let value = more.and_then(|m| m.get(key));
                value.is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
            };
            let corners: Vec<_> = polygon.vertices.iter().map(Corner::from).collect();
            let outline: Vec<_> = trace(&corners).iter().map(|p| p.map(f64::from)).collect();
            let net = polygon.net.as_deref().and_then(|n| n.trim().parse().ok());
            let net = net.and_then(|n: usize| page.nets.get(n));
            crate::PolygonEntry {
                index,
                name: polygon_name(polygon).unwrap_or_default(),
                layer: polygon.layer,
                net: net.map(|n| n.name.clone()),
                order: pour::order_of(polygon),
                shelved: polygon.is_hidden,
                locked: is_on("LOCKED"),
                ignore_violations: is_on("IGNOREVIOLATIONS") || polygon.ignore_violations,
                modified: !polygon.is_hidden
                    && (is_on("COPPERINVALID")
                        || is_on("COPPERINVALIDATE")
                        || !poured.contains(&index)),
                area: pour::area_of(&outline).abs(),
            }
        };
        polygons.map(entry).collect()
    }

    fn pairs(&self) -> &[crate::Pair] {
        &self.design.pairs
    }

    fn follow(&self, page: &Page, moved: &[u32], to: &dyn Fn([f64; 2]) -> [f64; 2]) -> Vec<Pushed> {
        // Tracks only hold on to pads and vias.
        let holds = |object: u32| {
            let item = self.items.get(object as usize);
            matches!(item, Some(Item::Pad(_) | Item::Via(_)))
        };
        let can_follow = |object: u32| {
            let item = self.items.get(object as usize);
            let is_free = page.object(object).is_some_and(|o| o.owner.is_none());
            matches!(item, Some(Item::Track(_)))
                && is_free
                && item.is_some_and(|i| self.parts.polygon_of(i).is_none())
        };
        attached::follow(
            &drc::Check::new(self, page),
            self.layout(page),
            &moved.iter().copied().collect(),
            holds,
            can_follow,
            to,
        )
    }

    fn solid(&self) -> Solid {
        solid::solid(self)
    }

    fn model_texts(&self, ids: &[String]) -> Vec<(String, Vec<u8>)> {
        self.parts.models.texts(ids)
    }

    fn models(&self, ids: &[String]) -> Vec<(String, crate::step::Model)> {
        self.parts.models.read(ids)
    }

    fn left_out(&self, page: &Page, variant: &Variant) -> Vec<u32> {
        let items = (0u32..).zip(&self.items);
        let left_out = items.filter(|(object, item)| {
            let Item::Component(i) = **item else {
                return false;
            };
            let name = &page.objects[*object as usize].name;
            variant.leaves_out(name, &self.parts.components[i])
        });
        left_out.map(|(object, _)| object).collect()
    }

    fn output(&self, page: &Page, kind: OutputKind, variant: Option<&Variant>) -> Output {
        let plotter = fabrication::Plotter { board: self, page };
        match kind {
            OutputKind::Gerbers => plotter.gerbers(),
            OutputKind::Drills => plotter.drills(),
            OutputKind::Positions => plotter.positions(variant),
            OutputKind::Soldering => plotter.soldering(variant),
        }
    }

    fn matching(&self, page: &Page, scope: &str) -> Result<Vec<u32>, String> {
        drc::Check::new(self, page).matching(scope)
    }

    fn drag(&self, page: &Page, dragged: &Dragged) -> Option<Vec<Pushed>> {
        route::drag(&drc::Check::new(self, page), self.layout(page), dragged)
    }

    fn pour(&self, page: &Page, wanted: &[pour::Settings]) -> Vec<pour::Fill> {
        let check = drc::Check::new(self, page);
        let mut copper = copper_of(&self.parts, &self.items, &page.objects);
        let own = keepouts(&self.parts, &self.items, &page.objects, keeps_out::COPPER);
        copper.extend(own.into_iter().map(|(copper, _)| copper));
        let obstacles = copper.into_iter().filter_map(|copper| {
            let item = &self.items[copper.object as usize];
            let polygon = self.parts.polygon_of(item);
            let (is_pad, rotation) = match *item {
                Item::Pad(i) => (copper.net.is_some(), self.parts.pads[i].rotation),
                Item::Via(_) => (true, 0.0),
                _ => (false, 0.0),
            };
            // What is poured now replaces what was.
            if polygon.is_some_and(|p| wanted.iter().any(|w| w.polygon == Some(p))) {
                return None;
            }
            let order = |p: usize| self.parts.polygons.get(p).map_or(0, pour::order_of);
            Some(pour::Obstacle {
                subject: check.describe(copper.object),
                order: polygon.map(order),
                copper,
                is_pad,
                rotation,
            })
        });
        let mut obstacles: Vec<_> = obstacles.collect();
        let at = |p: &CoordPoint| [p.x.to_mils(), p.y.to_mils()];
        let mut in_order: Vec<_> = (0..wanted.len()).collect();
        in_order.sort_by_key(|i| wanted[*i].order);
        let mut pours = vec![pour::Fill::default(); wanted.len()];
        for i in in_order {
            let settings = &wanted[i];
            let is_cutout = |r: &&Region| {
                let cuts = r.kind == RegionKind::PolygonCutout || r.is_board_cutout;
                cuts && (r.layer == settings.layer || r.layer == layers::MULTI)
            };
            let cutouts = self.parts.regions.iter().filter(is_cutout);
            let cutouts: Vec<_> = cutouts
                .map(|r| r.outline.iter().map(at).collect())
                .collect();
            let fill = pour::pour(&check, settings, &obstacles, &cutouts, &self.edges);
            // The next ones have to keep away from this one.
            let new = fill.outlines();
            obstacles.extend(new.map(|o| pour::Obstacle::poured(&check, settings, o)));
            pours[i] = fill;
        }
        pours
    }

    fn sizes_for(&self, page: &Page, net: &str, layer: i32) -> Option<Sizes> {
        Some(drc::Check::new(self, page).sizes_for(net, layer))
    }

    fn connections(&self) -> &[(Vec<[f64; 2]>, bool)] {
        &self.connections
    }

    fn check_rules(&self, page: &Page, which: RuleSet) -> Vec<Violation> {
        let checks = &self.design.checks;
        let kinds = match (which, checks) {
            (RuleSet::All, _) | (_, None) => None,
            (RuleSet::Batch, Some(checks)) => Some(checks.batch.clone()),
            (RuleSet::Any, Some(checks)) => Some([&checks.online[..], &checks.batch].concat()),
        };
        drc::check(self, page, kinds)
    }

    fn uses_layer(&self, layer: i32) -> bool {
        let parts = &self.parts;
        let is_on = |item: &Item| match *item {
            Item::Track(i) => parts.tracks[i].layer == layer,
            Item::Arc(i) => parts.arcs[i].layer == layer,
            Item::Pad(i) => parts.pads[i].layer == layer,
            Item::Text(i) => parts.texts[i].layer == layer,
            Item::Fill(i) => parts.fills[i].layer == layer,
            Item::Region(i) => parts.regions[i].layer == layer,
            Item::Polygon(i) => parts.polygons[i].layer == layer,
            Item::Via(i) => [parts.vias[i].start_layer, parts.vias[i].end_layer].contains(&layer),
            Item::Dimension(i) => self.dimensions[i].layer == layer,
            Item::Component(_) | Item::Body(_) | Item::Room(_) | Item::Array(_) => false,
        };
        self.items.iter().any(is_on)
    }

    fn checks(&self) -> Option<crate::Checks> {
        self.design.checks.clone()
    }

    fn components_of_room(&self, page: &Page, object: u32) -> Vec<u32> {
        let Some(&Item::Room(rule)) = self.items.get(object as usize) else {
            return Vec::new();
        };
        let scope = self
            .room(rule)
            .and_then(|r| r.fields.get("SCOPE1EXPRESSION"));
        let found = drc::Check::new(self, page).matching(&scope.unwrap_or_default());
        let is_free =
            |o: &u32| page.objects[*o as usize].kind == "Component" && !self.is_locked(*o);
        let mut found = found.unwrap_or_default();
        found.retain(is_free);
        found
    }

    fn teardrops(&self, page: &Page, options: &TeardropOptions) -> Teardrops {
        teardrops::find(&drc::Check::new(self, page), options)
    }

    fn is_teardrop(&self, object: u32) -> bool {
        teardrops::is_teardrop(self, object)
    }

    fn stale_teardrops(&self, page: &Page, before: &Page) -> Vec<u32> {
        teardrops::stale(self, page, before)
    }

    fn edges(&self) -> &[Vec<[f64; 2]>] {
        &self.edges
    }

    fn facts(&self, page: &Page) -> Vec<Fact> {
        self.facts(page)
    }

    fn readiness(&self, page: &Page) -> Readiness {
        self.readiness(page)
    }

    fn length_of(&self, object: u32) -> Option<f64> {
        match *self.items.get(object as usize)? {
            Item::Track(i) => {
                let track = &self.parts.tracks[i];
                let [dx, dy] = [track.end.x - track.start.x, track.end.y - track.start.y];
                Some(dx.to_mils().hypot(dy.to_mils()))
            }
            Item::Arc(i) => {
                let arc = &self.parts.arcs[i];
                let sweep = (arc.end_angle - arc.start_angle).rem_euclid(360.0);
                // A circle ends where it starts.
                let sweep = if sweep < 1e-9 { 360.0 } else { sweep };
                Some(arc.radius.to_mils() * sweep.to_radians())
            }
            _ => None,
        }
    }

    fn is_route(&self, page: &Page, object: u32) -> bool {
        // Boards inside a panel are finished, and have no records here.
        let has_net = page
            .object(object)
            .is_some_and(|o| o.net.is_some() && o.record.is_some());
        let is_arc = match self.items.get(object as usize) {
            Some(item @ &Item::Arc(i)) => {
                let is_alone = page.object(object).is_some_and(|o| o.owner.is_none());
                is_alone && !self.parts.arcs[i].is_locked && self.parts.polygon_of(item).is_none()
            }
            _ => false,
        };
        has_net && (is_arc || self.part_of_route(page, object).is_some())
    }

    fn copper(&self, page: &Page) -> Vec<Copper> {
        copper_of(&self.parts, &self.items, &page.objects)
    }

    fn pour_limits(&self, page: &Page) -> Vec<Copper> {
        let own = keepouts(&self.parts, &self.items, &page.objects, keeps_out::COPPER);
        let at = |p: &CoordPoint| [p.x.to_mils(), p.y.to_mils()];
        let cutouts = self.items.iter().enumerate().filter_map(|(number, item)| {
            let &Item::Region(i) = item else { return None };
            let region = &self.parts.regions[i];
            let layers = match region.layer {
                _ if region.kind != RegionKind::PolygonCutout => return None,
                layers::MULTI => u32::MAX,
                layer @ layers::TOP..=layers::BOTTOM => 1 << (layer - layers::TOP),
                _ => return None,
            };
            let outline = Outline::area(region.outline.iter().map(at).collect(), Vec::new());
            Some(Copper::new(
                number as u32,
                None,
                layers,
                outline,
                Vec::new(),
            ))
        });
        own.into_iter()
            .map(|(area, _)| area)
            .chain(cutouts)
            .collect()
    }

    fn pour_reach(&self, page: &Page) -> f64 {
        let check = drc::Check::new(self, page);
        let edge = check.largest("BoardOutlineClearance", "GAP");
        check.largest_clearance().max(edge)
    }

    fn page_properties(&self) -> Vec<Section> {
        let Some(footprint) = &self.footprint else {
            return Vec::new();
        };
        let description = footprint.description.as_deref().unwrap_or_default();
        vec![
            Section::new("General")
                .text("Name", &footprint.name)
                .text("Description", description)
                .key_of(Some(0), "Description")
                .length("Height", footprint.height)
                .key_of(Some(0), "Height")
                .text("Pads", self.parts.pads.len().to_string()),
        ]
    }

    fn properties(&self, page: &Page, object: u32) -> Vec<Section> {
        let mut sections = self.sections_of(page, object);
        let item = self.items.get(object as usize);
        sections.extend(item.and_then(|item| restriction_section(&self.parts, item)));
        sections
    }
}

impl Board {
    /// What the Properties panel says about an object.
    fn sections_of(&self, page: &Page, object: u32) -> Vec<Section> {
        let parts = &self.parts;
        let own = self.own_nets;
        let net = Nets { page, object, own };
        let owner = page
            .object(object)
            .and_then(|o| page.object(o.owner?))
            .map(|o| &*o.name);
        let general = Section::new("Properties").some_text("Component", owner);
        match self.items[object as usize] {
            Item::Component(i) => self.component_sections(page, object, &parts.components[i]),
            ref item @ (Item::Track(_) | Item::Arc(_)) if parts.polygon_of(item).is_some() => {
                let polygon = parts.polygon_of(item).map(|p| &parts.polygons[p]);
                polygon.map_or_else(Vec::new, |p| self.polygon_sections(&net, p))
            }
            Item::Track(i) => {
                let track = &parts.tracks[i];
                let (dx, dy) = (
                    (track.end.x - track.start.x).to_mils(),
                    (track.end.y - track.start.y).to_mils(),
                );
                vec![
                    general
                        .with(|s| net.row(s))
                        .with(|s| self.layer(s, layers::of_object(track.layer, track.layer_v7)))
                        .point("Start", track.start)
                        .key("Start")
                        .point("End", track.end)
                        .key("End")
                        .length("Width", track.width)
                        .key("Width")
                        .row("Length", crate::Value::Length(dx.hypot(dy)))
                        .flag("Locked", track.is_locked)
                        .key("Locked")
                        .flag("Keepout", track.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                vec![
                    general
                        .with(|s| net.row(s))
                        .with(|s| self.layer(s, layers::of_object(arc.layer, arc.layer_v7)))
                        .point("Center", arc.center)
                        .key("Location")
                        .length("Radius", arc.radius)
                        .key("Radius")
                        .length("Width", arc.width)
                        .key("Width")
                        .angle("Start Angle", arc.start_angle)
                        .key("StartAngle")
                        .angle("End Angle", arc.end_angle)
                        .key("EndAngle")
                        .flag("Locked", arc.is_locked)
                        .key("Locked")
                        .flag("Keepout", arc.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Pad(i) => self.pad_sections(general, net, &parts.pads[i]),
            Item::Via(i) => {
                let via = &parts.vias[i];
                vec![
                    general
                        .with(|s| net.row(s))
                        .text("From", self.info.name(via.start_layer))
                        .text("To", self.info.name(via.end_layer))
                        .point("Location", via.location)
                        .key("Location")
                        .length("Diameter", via.diameter)
                        .key("Diameter")
                        .length("Hole Size", via.hole_size)
                        .key("HoleSize")
                        .flag("Tented Top", via.is_tenting_top)
                        .key("TentedTop")
                        .flag("Tented Bottom", via.is_tenting_bottom)
                        .key("TentedBottom")
                        .flag("Locked", via.is_locked)
                        .key("Locked"),
                ]
            }
            Item::Text(i) => {
                let text = &parts.texts[i];
                let font = match text.text_kind {
                    PcbTextKind::Stroke => format!("Stroke, {:?}", text.stroke_font),
                    PcbTextKind::TrueType => {
                        let name = text.font_name.as_deref().unwrap_or("Arial");
                        format!("TrueType, {}", name.trim_matches('"'))
                    }
                    PcbTextKind::BarCode => "Barcode".to_owned(),
                };
                vec![
                    general
                        .text("Text", self.shown_text(text))
                        .key("Text")
                        .with(|s| self.layer(s, layers::of_object(text.layer, text.layer_v7)))
                        .point("Location", text.location)
                        .key("Location")
                        .angle("Rotation", text.rotation)
                        .key("Rotation")
                        .length("Text Height", text.height)
                        .key("Height")
                        .length("Stroke Width", text.stroke_width)
                        .key("StrokeWidth")
                        .text("Font", font)
                        .flag("Mirrored", text.is_mirrored)
                        .key("Mirrored")
                        .flag("Locked", text.is_locked)
                        .key("Locked"),
                ]
            }
            Item::Fill(i) => {
                let fill = &parts.fills[i];
                vec![
                    general
                        .with(|s| net.row(s))
                        .with(|s| self.layer(s, fill.layer))
                        .point("Corner 1", fill.corner1)
                        .key("Corner1")
                        .point("Corner 2", fill.corner2)
                        .key("Corner2")
                        .angle("Rotation", fill.rotation)
                        .key("Rotation")
                        .flag("Locked", fill.is_locked)
                        .key("Locked")
                        .flag("Keepout", fill.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Region(i) => {
                let region = &parts.regions[i];
                let corners = region.outline.len().to_string();
                let polygon = Link::of(region).polygon.and_then(|p| parts.polygons.get(p));
                if let Some(polygon) = polygon {
                    return self.polygon_sections(&net, polygon);
                }
                vec![
                    general
                        .with(|s| net.row(s))
                        .text("Kind", region_kind(region))
                        .with(|s| self.layer(s, region.layer))
                        .some_text("Name", region.name.as_deref())
                        .text("Vertices", corners)
                        .text("Holes", region.holes.len().to_string())
                        .flag("Locked", region.is_locked)
                        .key("Locked")
                        .flag("Keepout", region.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Polygon(i) => self.polygon_sections(&net, &parts.polygons[i]),
            Item::Room(rule) => self.room_sections(page, object, rule),
            Item::Array(at) => self.array_sections(at),
            Item::Dimension(at) => self.dimension_sections(at),
            Item::Body(i) => {
                let body = &parts.bodies[i];
                let has_model = body.model_type == solid::WITH_MODEL;
                let general = general
                    .some_text("Identifier", body.name.as_deref())
                    .some_text("Model", body.model_name.as_deref())
                    .with(|s| match has_model {
                        true => s
                            .angle("Rotation X", body.model_3d_rot_x)
                            .key("MODEL.3D.ROTX")
                            .angle("Rotation Y", body.model_3d_rot_y)
                            .key("MODEL.3D.ROTY")
                            .angle("Rotation Z", body.model_3d_rot_z)
                            .key("MODEL.3D.ROTZ"),
                        false => s,
                    })
                    .length("Standoff Height", body.standoff_height)
                    .key("STANDOFFHEIGHT")
                    .length("Overall Height", body.overall_height)
                    .with(|s| match has_model {
                        // It is as high as its model is.
                        true => s,
                        false => s.key("OVERALLHEIGHT"),
                    })
                    .flag("Locked", body.is_locked)
                    .key("Locked");
                vec![general]
            }
        }
    }

    /// What of a net may go when it is routed again.
    fn part_of_route(&self, page: &Page, object: u32) -> Option<attached::Part> {
        let is_alone = page.object(object).is_some_and(|o| o.owner.is_none());
        match self.items.get(object as usize)? {
            item if self.parts.polygon_of(item).is_some() => None,
            Item::Track(i) if is_alone => {
                let is_free = !self.parts.tracks[*i].is_locked;
                is_free.then_some(attached::Part::Track)
            }
            Item::Via(i) if is_alone => {
                let is_free = !self.parts.vias[*i].is_locked;
                is_free.then_some(attached::Part::Via)
            }
            _ => None,
        }
    }

    fn layout(&self, page: &Page) -> &push::Layout {
        self.layout.get_or_init(|| {
            let mut pieces = copper_of(&self.parts, &self.items, &page.objects);
            let role = |copper: &Copper| match self.items[copper.object as usize] {
                ref item if self.parts.polygon_of(item).is_some() => push::Role::Poured,
                Item::Track(i) => {
                    let track = &self.parts.tracks[i];
                    let owner = page.objects[copper.object as usize].owner;
                    match track.is_locked || owner.is_some() {
                        true => push::Role::Fixed,
                        false => push::Role::Free,
                    }
                }
                _ => push::Role::Fixed,
            };
            let mut roles: Vec<_> = pieces.iter().map(role).collect();
            let what = keeps_out::TRACKS | keeps_out::VIAS;
            for (piece, bits) in keepouts(&self.parts, &self.items, &page.objects, what) {
                pieces.push(piece);
                roles.push(push::Role::Keepout {
                    tracks: bits & keeps_out::TRACKS != 0,
                    vias: bits & keeps_out::VIAS != 0,
                });
            }
            for edge in &self.edges {
                let sides = edge.iter().zip(edge.iter().cycle().skip(1));
                pieces.extend(sides.map(|(a, b)| {
                    let outline = Outline::line(vec![*a, *b], 0.0);
                    Copper::new(push::EDGE, None, u32::MAX, outline, Vec::new())
                }));
            }
            roles.resize(pieces.len(), push::Role::Fixed);
            push::Layout::new(pieces, roles)
        })
    }

    fn room(&self, rule: usize) -> Option<&Room> {
        self.rooms.iter().find(|r| r.rule == rule)
    }

    fn array_sections(&self, at: usize) -> Vec<Section> {
        let fields = &self.arrays[at].fields;
        let get = |key: &str| fields.get(key).unwrap_or_default();
        let mils = |key: &str| pcb::mils_of(fields, key);
        let [across, up] = pcb::margins(fields);
        vec![
            Section::new("Embedded Board Array")
                .row(
                    "Location",
                    crate::properties::Value::Point([mils("X"), mils("Y")]),
                )
                .key("Location")
                .angle("Rotation", get("ROTATION").trim().parse().unwrap_or(0.0))
                .key("Rotation")
                .text("PCB Document", get("DOCUMENTPATH"))
                .text("Column Count", get("COLCOUNT"))
                .key("Columns")
                .text("Row Count", get("ROWCOUNT"))
                .key("Rows")
                .row(
                    "Column Spacing",
                    crate::properties::Value::Length(mils("COLSPACING")),
                )
                .key("ColumnSpacing")
                .row(
                    "Row Spacing",
                    crate::properties::Value::Length(mils("ROWSPACING")),
                )
                .key("RowSpacing")
                .row("Column Margin", crate::properties::Value::Length(across))
                .key("ColumnMargin")
                .row("Row Margin", crate::properties::Value::Length(up))
                .key("RowMargin")
                .flag("Locked", get("LOCKED").eq_ignore_ascii_case("TRUE"))
                .key("Locked")
                .flag("Mirrored", get("MIRROR").eq_ignore_ascii_case("TRUE")),
        ]
    }

    fn room_sections(&self, page: &Page, object: u32, rule: usize) -> Vec<Section> {
        let Some(room) = self.room(rule) else {
            return Vec::new();
        };
        let get = |key: &str| room.fields.get(key).unwrap_or_default();
        let is_outside = get("CONFINEMENTSTYLE").trim() == "ConfineOut";
        let count = self.components_of_room(page, object).len();
        vec![
            Section::new("Room")
                .text("Name", &room.name)
                .key("RoomName")
                .text("Object Match", get("SCOPE1EXPRESSION"))
                .key("Scope")
                .choice(
                    "Layer",
                    "Layer",
                    room.layer,
                    &[(1, "Top Layer"), (32, "Bottom Layer")],
                )
                .choice(
                    "Keep Objects",
                    "Confinement",
                    i32::from(is_outside),
                    &[(0, "Inside"), (1, "Outside")],
                )
                .flag("Room Locked", room.is_on("LOCKED"))
                .key("Locked")
                .flag("Components Locked", room.is_on("LOCKCOMPONENTS"))
                .key("ComponentsLocked")
                .text("Components", count.to_string()),
        ]
    }

    fn polygon_sections(&self, net: &Nets, polygon: &Polygon) -> Vec<Section> {
        let settings = pour::Settings::of(polygon);
        let copper = self.items.iter().filter_map(|i| self.parts.polygon_of(i));
        let pieces = copper.filter(|p| std::ptr::eq(&self.parts.polygons[*p], polygon));
        let styles = [
            (0, "Don't Pour Over Same Net Objects"),
            (1, "Pour Over All Same Net Objects"),
            (2, "Pour Over Same Net Polygons Only"),
        ];
        let general = Section::new("Polygon Pour")
            .with(|s| net.row(s))
            .with(|s| self.layer(s, polygon.layer))
            .text("Name", polygon_name(polygon).unwrap_or_default())
            .key("PolygonName");
        let modes = [
            (0, "Solid (Copper Regions)"),
            (1, "Hatched (Tracks/Arcs)"),
            (2, "None (Outlines Only)"),
        ];
        let mode = match settings.style {
            pour::Style::Solid => 0,
            pour::Style::Hatched(_) => 1,
            pour::Style::None => 2,
        };
        let hatches = [
            (0, "90 Degree"),
            (1, "45 Degree"),
            (2, "Horizontal"),
            (3, "Vertical"),
        ];
        let fill = Section::new("Fill Mode")
            .choice("Fill", "FillMode", mode, &modes)
            .with(|s| match settings.style {
                pour::Style::Solid => s,
                _ => s
                    .length("Track Width", Coord::from_mils(settings.width))
                    .key("HatchWidth")
                    .length("Min Prim Length", Coord::from_mils(settings.shortest))
                    .key("HatchLength"),
            })
            .with(|s| match settings.style {
                pour::Style::Hatched(hatch) => {
                    let at = pour::Hatch::ALL.iter().position(|h| *h == hatch);
                    s.length("Grid Size", Coord::from_mils(settings.grid))
                        .key("HatchGrid")
                        .choice("Hatch Mode", "HatchMode", at.unwrap_or(0) as i32, &hatches)
                }
                _ => s,
            })
            .choice("Pour Over", "PourOver", settings.over as i32, &styles)
            .flag("Remove Dead Copper", settings.remove_dead)
            .key("RemoveDead")
            .flag("Remove Islands", settings.island > 0.0)
            .key("RemoveIslands")
            .flag("Remove Necks", settings.neck > 0.0)
            .key("RemoveNecks")
            .with(|s| match settings.neck > 0.0 {
                true => s
                    .length("Less Than", Coord::from_mils(settings.neck))
                    .key("NeckWidth"),
                false => s,
            })
            .text("Pieces", pieces.count().to_string());
        vec![general, fill]
    }

    fn component_sections(&self, page: &Page, object: u32, c: &Component) -> Vec<Section> {
        let name = page
            .object(object)
            .map(|o| o.name.clone())
            .unwrap_or_default();
        let general = Section::new("General")
            .text("Designator", name)
            .some_text("Comment", c.comment.as_deref())
            .some_text("Description", c.source_description.as_deref())
            .some_text("Design Item ID", c.source_comp_design_item_id.as_deref());
        let location = Section::new("Location")
            .point("(X/Y)", CoordPoint::new(c.x, c.y))
            .key("Location")
            .angle("Rotation", c.rotation)
            .key("Rotation")
            .text("Layer", self.info.name(c.layer))
            .flag("Designator Visible", c.name_on)
            .key("NameOn")
            .flag("Comment Visible", c.comment_on)
            .key("CommentOn")
            .flag("Primitives Locked", c.primitive_lock)
            .key("PrimitivesLocked")
            .flag("Locked", self.is_locked(object))
            .key("Locked");
        let footprint = Section::new("Footprint")
            .some_text("Name", c.pattern.as_deref())
            .some_text("Library", c.source_footprint_library.as_deref())
            .some_text("Description", c.footprint_description.as_deref())
            .length("Height", c.height);
        let pads = page
            .objects
            .iter()
            .filter(|o| o.owner == Some(object) && o.kind == "Pad");
        let pads = pads.fold(Section::new("Pads"), |section, pad| {
            let number = pad.name.rsplit_once('-').map_or(&*pad.name, |(_, n)| n);
            match pad.net.and_then(|n| page.nets.get(n as usize)) {
                Some(net) => section.row(number, crate::Value::Net(net.name.clone())),
                None => section.text(number, "No Net"),
            }
        });
        vec![general, location, footprint, pads]
    }

    fn pad_sections(&self, general: Section, net: Nets, pad: &Pad) -> Vec<Section> {
        let general = general
            .text("Designator", pad.designator.as_deref().unwrap_or_default())
            .key("Designator")
            .with(|s| net.row(s))
            .with(|s| self.layer(s, pad.layer))
            .point("Location", pad.location)
            .key("Location")
            .angle("Rotation", pad.rotation)
            .key("Rotation")
            .flag("Locked", pad.is_locked)
            .key("Locked");
        let shape = Section::new("Pad Stack")
            .choice("Shape", "Shape", pad.shape_top.into(), SHAPES)
            .length("Size X", pad.size_top.x)
            .key("SizeX")
            .length("Size Y", pad.size_top.y)
            .key("SizeY");
        let shape = match pad.shape_top {
            PadShape::RoundedRectangle => {
                let corner = pad.corner_radius_percentage;
                let mut choices: Vec<_> = (0..=20).map(|n| n * 5).collect();
                choices.push(corner);
                choices.sort_unstable();
                choices.dedup();
                let names: Vec<_> = choices.iter().map(|n| (*n, format!("{n}%"))).collect();
                let choices: Vec<_> = names.iter().map(|(n, text)| (*n, &**text)).collect();
                shape.choice("Corner Radius", "Corner", corner, &choices)
            }
            _ => shape,
        };
        let mut sections = vec![general, shape];
        if pad.hole_size.to_raw() > 0 || pad.layer == layers::MULTI {
            let mut hole = Section::new("Hole")
                .choice("Shape", "HoleShape", pad.hole_type.into(), HOLES)
                .length("Hole Size", pad.hole_size)
                .key("HoleSize");
            if pad.hole_type == PadHoleType::Slot {
                hole = hole
                    .length("Length", Coord::from_raw(pad.hole_slot_length))
                    .key("HoleLength");
            }
            sections.push(hole.flag("Plated", pad.is_plated).key("Plated"));
        }
        {
            let masks = Section::new("Mask Expansion");
            let mask = |section: Section, name, key, mode, value| match mode {
                MaskExpansionMode::Manual => section.length(name, value).key(key),
                // The rules' value, which becomes the pad's own once it is changed.
                _ => section.length(name, Coord::from_mils(4.0)).key(key),
            };
            let paste = match pad.paste_mask_expansion_mode {
                MaskExpansionMode::Manual => pad.paste_mask_expansion,
                _ => Coord::ZERO,
            };
            let masks = masks.length("Paste Mask", paste).key("PasteMask");
            let (mode, value) = (pad.solder_mask_expansion_mode, pad.solder_mask_expansion);
            sections.push(mask(masks, "Solder Mask", "SolderMask", mode, value));
        }
        sections
    }

    /// The layer an object is on, which can be changed in a library.
    fn layer(&self, section: Section, layer: i32) -> Section {
        let mut choices = vec![(layers::MULTI, self.info.name(layers::MULTI))];
        let others = (layers::TOP..=layers::TOP).chain(layers::BOTTOM..=layers::BOTTOM_SOLDER);
        let others = others.chain([56]).chain(57..=72);
        // A board has only some of them.
        let used = |id: &i32| self.footprint.is_some() || *id == layer || self.info.has(*id);
        let inner = (2..layers::BOTTOM).filter(|_| self.footprint.is_none());
        let others = others.chain(inner).filter(used);
        choices.extend(others.map(|id| (id, self.info.name(id))));
        let choices: Vec<_> = choices.iter().map(|(id, name)| (*id, &**name)).collect();
        section.choice("Layer", "Layer", layer, &choices)
    }

    /// In a library, special strings are shown as they are, so that they can be changed.
    fn shown_text(&self, text: &Text) -> String {
        match self.footprint {
            Some(_) => text.text.clone(),
            // What it shows is what the user would change.
            None => text
                .converted_string
                .clone()
                .unwrap_or_else(|| text.text.clone()),
        }
    }
}

const SHAPES: &[(i32, &str)] = &[
    (1, "Round"),
    (2, "Rectangular"),
    (3, "Octagonal"),
    (9, "Rounded Rectangle"),
];

const HOLES: &[(i32, &str)] = &[(0, "Round"), (1, "Square"), (2, "Slot")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_know_their_net_and_polygon() {
        let region = |raw: &[u8]| Region {
            raw_record: Some(raw.to_vec()),
            ..Region::default()
        };
        let poured = Link::of(&region(&[32, 12, 0, 0xFF, 0xFF, 7, 0]));
        assert_eq!(
            poured,
            Link {
                net: None,
                polygon: Some(7)
            }
        );
        let drawn = Link::of(&region(&[1, 12, 0, 0x02, 0x01, 0xFF, 0xFF]));
        assert_eq!(
            drawn,
            Link {
                net: Some(258),
                polygon: None
            }
        );
        assert_eq!(Link::of(&region(&[1])), Link::default());
    }

    #[test]
    fn polygon_names_are_spelled_out() {
        let named = |name: &str| {
            polygon_name(&Polygon {
                name: Some(name.into()),
                ..Polygon::default()
            })
        };
        assert_eq!(named("71,78,68,95,49").as_deref(), Some("GND_1"));
        assert_eq!(named("Top GND").as_deref(), Some("Top GND"));
    }
}
