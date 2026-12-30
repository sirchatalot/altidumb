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
mod draw;
mod drc;
mod export;
mod fabrication;
mod gerber;
mod information;
mod length;
mod limits;
mod mask;
mod outlines;
mod pairs;
mod planes;
pub(crate) mod pour;
mod push;
mod ready;
mod route;
mod rules;
mod sections;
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
use draw::{Builder, Expansions};
use drc::Design;
pub(crate) use drc::{CHECKED, shorten};
use outlines::{
    all_copper, area_of, connections, copper_of, edges, keepouts, keeps_out, restrictions,
};
use sections::restriction_section;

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

/// The Keep-Out Layer.
const KEEP_OUT: i32 = 56;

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
}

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
