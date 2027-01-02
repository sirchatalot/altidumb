//! Fills polygons with copper, around everything that has to keep its distance.
//!
//! The area starts as the polygon's outline. Whatever is in the way is cut out, grown by its
//! clearance. Pads of the polygon's own net get a gap with spokes across, if the rules want that.
//! Then parts that are too narrow go, and islands that are small or connected to nothing.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock, PoisonError};

use altium::pcb::Polygon;
use altium_io::Params;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::mesh::float::outline::offset::OutlineOffset;
use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};

use super::drc::Check;
use super::rules::Subject;
use super::{Corner, trace};
use crate::copper::{At, Copper, Outline};

/// Polygons closer than this to each other, or to a change, are poured again.
const NEAR: f64 = 50.0;

pub(super) type Ring = Vec<At>;
/// An outline and its holes.
pub type Area = Vec<Ring>;

/// What a polygon does with other copper of its net.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PourOver {
    /// Only pads and vias are connected.
    Nothing,
    /// Everything of the net is covered.
    All,
    /// Other polygons are covered.
    Polygons,
}

/// Which way the lines of a hatched polygon go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hatch {
    /// Up and across.
    Right,
    /// Both diagonals.
    Slanted,
    Horizontal,
    Vertical,
}

/// What a polygon is filled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Solid,
    /// Only tracks along its edges.
    None,
    Hatched(Hatch),
}

/// The copper of a polygon: areas if it is solid, and otherwise tracks with their widths.
#[derive(Debug, Clone, Default)]
pub(crate) struct Fill {
    pub areas: Vec<Area>,
    pub lines: Vec<([At; 2], f64)>,
}

impl Hatch {
    pub const ALL: [Self; 4] = [Self::Right, Self::Slanted, Self::Horizontal, Self::Vertical];

    /// The directions of its lines, in degrees.
    fn directions(self) -> &'static [f64] {
        match self {
            Self::Right => &[0.0, 90.0],
            Self::Slanted => &[45.0, -45.0],
            Self::Horizontal => &[0.0],
            Self::Vertical => &[90.0],
        }
    }
}

impl Style {
    /// As a record says it.
    pub fn read(fields: &Params) -> Self {
        let style = fields.get("HATCHSTYLE").unwrap_or_default();
        match style.trim() {
            "None" => Self::None,
            "90Degree" => Self::Hatched(Hatch::Right),
            "45Degree" => Self::Hatched(Hatch::Slanted),
            "Horizontal" => Self::Hatched(Hatch::Horizontal),
            "Vertical" => Self::Hatched(Hatch::Vertical),
            _ => Self::Solid,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::None => "None",
            Self::Hatched(Hatch::Right) => "90Degree",
            Self::Hatched(Hatch::Slanted) => "45Degree",
            Self::Hatched(Hatch::Horizontal) => "Horizontal",
            Self::Hatched(Hatch::Vertical) => "Vertical",
        }
    }

    pub fn is_hatched(self) -> bool {
        matches!(self, Self::Hatched(_))
    }
}

/// How a polygon is poured.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    /// Its position among the polygons, if it is there already.
    pub polygon: Option<usize>,
    pub outline: Ring,
    pub layer: i32,
    pub net: Option<u32>,
    /// Its name, which rules can ask for.
    pub name: String,
    pub style: Style,
    /// The width of tracks and how far apart they are, if it isn't solid.
    pub width: f64,
    pub grid: f64,
    /// Tracks shorter than this are left out.
    pub shortest: f64,
    /// Whether tracks go around pads in octagons instead of circles.
    pub octagons: bool,
    pub over: PourOver,
    /// Copper narrower than this goes.
    pub neck: f64,
    /// Islands smaller than this go, in square mils.
    pub island: f64,
    /// Whether islands that connect nothing go.
    pub remove_dead: bool,
    /// How far curves may be off.
    pub precision: f64,
    /// Polygons with lower numbers are poured first.
    pub order: i32,
}

/// When a polygon is poured.
pub(super) fn order_of(polygon: &Polygon) -> i32 {
    let more = polygon.additional_parameters.as_ref();
    let order = more.and_then(|m| m.get("POURINDEX"));
    order
        .and_then(|o| o.trim().parse().ok())
        .unwrap_or(polygon.pour_index)
}

impl Settings {
    /// Of a polygon as it was read.
    pub fn of(polygon: &Polygon) -> Self {
        let mut fields = Params::parse(b"");
        for (key, value) in polygon.additional_parameters.iter().flatten() {
            fields.set(key, value);
        }
        let flag = |on: bool| if on { "TRUE" } else { "FALSE" };
        fields.set("REMOVEDEAD", flag(polygon.remove_dead));
        // The decoder has these for itself.
        let names = [
            Style::None,
            Style::Solid,
            Style::Hatched(Hatch::Slanted),
            Style::Hatched(Hatch::Right),
            Style::Hatched(Hatch::Horizontal),
            Style::Hatched(Hatch::Vertical),
        ];
        let style = usize::try_from(polygon.poly_hatch_style).ok();
        let style = style.and_then(|s| names.get(s)).unwrap_or(&Style::Solid);
        for (key, value) in [
            ("HATCHSTYLE", style.name().to_owned()),
            ("TRACKWIDTH", polygon.track_size.to_mils().to_string()),
            ("GRIDSIZE", polygon.grid.to_mils().to_string()),
            ("MINPRIMLENGTH", polygon.min_track.to_mils().to_string()),
            ("USEOCTAGONS", flag(polygon.use_octagons).to_owned()),
        ] {
            if !fields.has(key) {
                fields.set(key, &value);
            }
        }
        for (key, on) in [
            ("REMOVENECKS", polygon.remove_narrow_necks),
            ("REMOVEISLANDSBYAREA", polygon.remove_islands_by_area),
        ] {
            if !fields.has(key) {
                fields.set(key, flag(on));
            }
        }
        Self::read(None, polygon.layer, &fields)
    }

    /// From the fields of a record.
    pub fn read(polygon: Option<usize>, layer: i32, fields: &Params) -> Self {
        let get = |key: &str| fields.get(key).map(|v| v.trim().to_owned());
        let number =
            |key: &str| -> Option<f64> { get(key)?.trim_end_matches("mil").trim().parse().ok() };
        let flag = |key: &str| get(key).is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
        let over = match get("POUROVERSTYLE").as_deref() {
            Some("0") => PourOver::Nothing,
            Some("1") => PourOver::All,
            Some("2") => PourOver::Polygons,
            _ if flag("POUROVER") => PourOver::All,
            _ => PourOver::Nothing,
        };
        let corners = (0..).map_while(|i| {
            let of = |key: &str| number(&format!("{key}{i}"));
            let point = |x: f64, y: f64| [x as f32, y as f32];
            let is_arc = of("KIND").is_some_and(|k| k != 0.0);
            let arc = || {
                let center = point(of("CX")?, of("CY")?);
                Some((center, of("R")?, of("SA")?, of("EA")?))
            };
            Some(Corner {
                at: point(of("VX")?, of("VY")?),
                arc: if is_arc { arc() } else { None },
            })
        });
        let corners: Vec<_> = corners.collect();
        let mut outline: Ring = trace(&corners).iter().map(|p| p.map(f64::from)).collect();
        outline.dedup();
        if outline.len() > 1 && outline.first() == outline.last() {
            outline.pop();
        }
        // In square units of the file, of which 10,000 are a mil.
        let island = number("AREATHRESHOLD").unwrap_or(0.0) / 1e8;
        let neck = number("NECKWIDTHTHRESHOLD").unwrap_or(5.0);
        let precision = number("ARCRESOLUTION").unwrap_or(0.5);
        Self {
            polygon,
            outline,
            layer,
            net: get("NET").and_then(|n| n.parse().ok()),
            name: crate::pcb::polygon_name(fields.get("NAME").as_deref()).unwrap_or_default(),
            style: Style::read(fields),
            width: number("TRACKWIDTH").unwrap_or(8.0).max(0.1),
            grid: number("GRIDSIZE").unwrap_or(20.0).max(1.0),
            shortest: number("MINPRIMLENGTH").unwrap_or(3.0),
            octagons: flag("USEOCTAGONS"),
            over,
            neck: if flag("REMOVENECKS") { neck } else { 0.0 },
            island: if flag("REMOVEISLANDSBYAREA") {
                island
            } else {
                0.0
            },
            remove_dead: flag("REMOVEDEAD"),
            precision: precision.clamp(0.01, 5.0),
            order: number("POURINDEX").map_or(0, |o| o as i32),
        }
    }

    /// Whether the bounds of two outlines overlap, or nearly do.
    pub fn may_touch(&self, other: &Self) -> bool {
        self.is_around(
            Outline::area(other.outline.clone(), Vec::new()).bounds(),
            NEAR,
        )
    }

    /// Whether copper in an area, with a bit for each of its layers, can matter to it.
    pub fn is_near(&self, area: [f64; 4], layers: u32, reach: f64) -> bool {
        let own = u32::try_from(self.layer - super::layers::TOP).ok();
        own.is_some_and(|l| l < 32 && layers >> l & 1 == 1) && self.is_around(area, reach.max(NEAR))
    }

    fn is_around(&self, its: [f64; 4], reach: f64) -> bool {
        let own = Outline::area(self.outline.clone(), Vec::new()).bounds();
        own[0] <= its[2] + reach
            && its[0] <= own[2] + reach
            && own[1] <= its[3] + reach
            && its[1] <= own[3] + reach
    }

    fn subject(&self, check: &Check) -> Subject {
        let net = self.net.and_then(|n| check.page.nets.get(n as usize));
        Subject {
            kind: "Region",
            net: net.map(|n| n.name.clone()).unwrap_or_default(),
            layer: check.layer_name(self.layer),
            poured: true,
            polygon: self.name.clone(),
            ..Subject::default()
        }
    }

    /// Internal planes aren't poured.
    fn is_on_signal(&self) -> bool {
        (1..=32).contains(&self.layer)
    }

    fn layer_bit(&self) -> u32 {
        1u32 << (self.layer - 1).clamp(0, 31)
    }
}

/// What is in a polygon's way, or may be connected to it.
pub(super) struct Obstacle {
    pub copper: Copper,
    pub subject: Subject,
    pub is_pad: bool,
    /// When it was poured, if it belongs to a polygon.
    pub order: Option<i32>,
    /// Degrees that spokes turn with.
    pub rotation: f64,
}

impl Fill {
    /// Its copper, piece by piece.
    pub fn outlines(&self) -> impl Iterator<Item = Outline> + '_ {
        let areas = self.areas.iter();
        let areas = areas.map(|a| Outline::area(a[0].clone(), a[1..].to_vec()));
        let lines = self.lines.iter();
        areas.chain(lines.map(|(ends, width)| Outline::line(ends.to_vec(), *width)))
    }
}

impl Obstacle {
    pub fn poured(check: &Check, settings: &Settings, outline: Outline) -> Self {
        let layer = settings.layer_bit();
        Self {
            copper: Copper::new(u32::MAX, settings.net, layer, outline, Vec::new()),
            subject: settings.subject(check),
            is_pad: false,
            order: Some(settings.order),
            rotation: 0.0,
        }
    }
}

/// How a pad or via is connected to the copper around it.
enum Connection {
    Direct,
    Relief {
        gap: f64,
        width: f64,
        spokes: usize,
        angle: f64,
    },
    None,
}

/// More than 0 if it goes around counterclockwise.
pub(crate) fn area_of(ring: &[At]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    ring.iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
        / 2.0
}

pub(super) fn turned(mut ring: Ring, counterclockwise: bool) -> Ring {
    if (area_of(&ring) > 0.0) != counterclockwise {
        ring.reverse();
    }
    ring
}

/// Everything within a distance of a line, made of straight sides that never come closer.
fn around_side(a: At, b: At, radius: f64, precision: f64) -> Ring {
    let half = (PI / arc_sides(radius, precision) as f64).max(1e-6);
    let far = radius / half.cos();
    let toward = if a == b {
        0.0
    } else {
        (b[1] - a[1]).atan2(b[0] - a[0])
    };
    let point = |c: At, angle: f64| [c[0] + far * angle.cos(), c[1] + far * angle.sin()];
    let count = arc_sides(radius, precision) / 2;
    let mut ring = Vec::with_capacity(2 * count);
    for (center, start) in [(b, toward - PI / 2.0), (a, toward + PI / 2.0)] {
        ring.extend((0..count).map(|i| point(center, start + half * (2 * i + 1) as f64)));
    }
    ring
}

/// How many sides a circle needs, always a multiple of 4.
fn arc_sides(radius: f64, precision: f64) -> usize {
    if precision.is_infinite() {
        return 8;
    }
    let ratio = (1.0 - precision / radius.max(precision * 1.01)).clamp(-1.0, 1.0);
    let sides = (PI / ratio.acos().max(0.01)).ceil() as usize;
    sides.div_ceil(4).clamp(3, 64) * 4
}

/// The shape of copper, grown by a distance, as areas that may overlap.
pub(super) fn grown(outline: &Outline, by: f64, precision: f64, into: &mut Vec<Ring>) {
    let radius = outline.radius + by;
    let side = |a: At, b: At, into: &mut Vec<Ring>| {
        if radius > 1e-6 {
            into.push(around_side(a, b, radius, precision));
        }
    };
    let ring_sides = |ring: &[At], into: &mut Vec<Ring>| {
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if *a != b {
                side(*a, b, into);
            }
        }
    };
    if outline.filled && outline.points.len() > 12 && radius > 1e-6 {
        // Everything at once, because that is much quicker for copper with many corners. Steps
        // around corners are made up for by going a little further.
        let step = 0.3f64;
        let style = OutlineStyle::new(radius / (step / 2.0).cos()).line_join(LineJoin::Round(step));
        let mut whole = vec![turned(outline.points.clone(), true)];
        whole.extend(outline.holes.iter().map(|h| turned(h.clone(), false)));
        let what = format!("grown {:x}", radius.to_bits());
        let areas = remembered(&what, &[&whole], || whole.outline(&style));
        into.extend(areas.into_iter().flatten());
    } else if outline.filled {
        into.push(turned(outline.points.clone(), true));
        ring_sides(&outline.points, into);
        for hole in &outline.holes {
            into.push(turned(hole.clone(), false));
            ring_sides(hole, into);
        }
    } else if let [only] = outline.points[..] {
        side(only, only, into);
    } else {
        for pair in outline.points.windows(2) {
            side(pair[0], pair[1], into);
        }
    }
}

/// Merges areas that may overlap. Holes go the other way around than outlines.
pub(crate) fn merged(rings: &[Ring]) -> Vec<Area> {
    remembered("merged", &[rings], || {
        rings.to_vec().simplify_shape(FillRule::NonZero)
    })
}

/// Results of the last large areas, by their input. After an edit, most planes and polygons are the same.
#[derive(Default)]
struct Results {
    known: HashMap<[u64; 2], Vec<Area>>,
    /// How many points that are.
    size: usize,
}

/// Does something with rings, or takes what came out of it the last time. `work` may only depend on `what` and
/// the rings.
fn remembered(what: &str, rings: &[&[Ring]], work: impl FnOnce() -> Vec<Area>) -> Vec<Area> {
    static RESULTS: OnceLock<Mutex<Results>> = OnceLock::new();
    // About 32 MB. Once it is full, it starts again with what is still there.
    const MOST: usize = 2_000_000;
    // Smaller ones are done as quickly as they are found.
    const FEW: usize = 200;
    let points = |rings: &[Ring]| rings.iter().map(Vec::len).sum::<usize>();
    if rings.iter().map(|r| points(r)).sum::<usize>() < FEW {
        return work();
    }
    // Two different sums, so that two inputs that happen to have the same don't exist for practical purposes.
    let key = [1u8, 2].map(|seed| {
        let mut sum = std::hash::DefaultHasher::new();
        (seed, what, rings.len()).hash(&mut sum);
        for ring in rings.iter().flat_map(|r| r.iter()) {
            ring.len().hash(&mut sum);
            for value in ring.iter().flatten() {
                sum.write_u64(value.to_bits());
            }
        }
        for part in rings {
            part.len().hash(&mut sum);
        }
        sum.finish()
    });
    let results = RESULTS.get_or_init(Mutex::default);
    let known = results.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(areas) = known.known.get(&key) {
        return areas.clone();
    }
    drop(known);
    let areas = work();
    let mut results = results.lock().unwrap_or_else(PoisonError::into_inner);
    if results.size > MOST {
        *results = Results::default();
    }
    results.size += areas.iter().map(|a| points(a)).sum::<usize>();
    results.known.insert(key, areas.clone());
    areas
}

/// The same as `merged` for rings without holes of which each overlaps those near it in the list, such as the pieces
/// of a border. All at once takes seconds for thousands of them.
pub(super) fn merged_in_order(rings: &[Ring]) -> Vec<Area> {
    const FEW: usize = 32;
    if rings.len() <= FEW {
        return merged(rings);
    }
    let (first, others) = rings.split_at(rings.len() / 2);
    let (first, others) = (merged_in_order(first), merged_in_order(others));
    combined(&first, &others, OverlayRule::Union)
}

pub(crate) fn combined(a: &[Area], b: &[Area], rule: OverlayRule) -> Vec<Area> {
    // Where one area ends and the next begins matters as well: an area's first ring is the outer one.
    let count = |areas: &[Area]| areas.iter().map(Vec::len).collect::<Vec<_>>();
    let what = format!("{rule:?} {:?} {:?}", count(a), count(b));
    let rings: Vec<&[Ring]> = a.iter().chain(b).map(Vec::as_slice).collect();
    remembered(&what, &rings, || {
        a.to_vec().overlay(&b.to_vec(), rule, FillRule::NonZero)
    })
}

/// Takes away what is narrower than a width: first everything shrinks, then it grows back.
fn without_necks(areas: &[Area], width: f64) -> Vec<Area> {
    let count: Vec<_> = areas.iter().map(Vec::len).collect();
    let what = format!("necks {:x} {count:?}", width.to_bits());
    let rings: Vec<&[Ring]> = areas.iter().map(Vec::as_slice).collect();
    remembered(&what, &rings, || cut_necks(areas, width))
}

fn cut_necks(areas: &[Area], width: f64) -> Vec<Area> {
    let radius = width / 2.0;
    let shrunk = areas
        .to_vec()
        .outline(&OutlineStyle::new(-radius).line_join(LineJoin::Round(0.3)));
    // Right angles come back whole, and sharper corners are cut off.
    let corner = LineJoin::Miter(89.0f64.to_radians());
    let grown = shrunk.outline(&OutlineStyle::new(radius).line_join(corner));
    combined(&grown, areas, OverlayRule::Intersect)
}

fn connection(check: &Check, own: &Subject, obstacle: &Obstacle) -> Connection {
    let Some(rule) = check.rule_among("PolygonConnect", own, &obstacle.subject) else {
        return Connection::Direct;
    };
    // Newer rules have settings of their own for each of these.
    let part = match obstacle.subject.kind {
        "Via" => "VIA",
        _ if obstacle.copper.layers.count_ones() > 1 => "THPAD",
        _ => "SMDPAD",
    };
    let length = |key: &str, usual: f64| rule.length_of(&[part], key).unwrap_or(usual);
    match rule.text_of(&[part], "CONNECTSTYLE") {
        "Direct" => Connection::Direct,
        "NoConnect" | "None" => Connection::None,
        _ => {
            let angle = rule.text_of(&[part], "POLYGONRELIEFANGLE");
            Connection::Relief {
                gap: length("AIRGAPWIDTH", 10.0),
                width: length("RELIEFCONDUCTORWIDTH", 10.0),
                spokes: if length("RELIEFENTRIES", 4.0) < 3.0 {
                    2
                } else {
                    4
                },
                angle: if angle.starts_with("45") { 45.0 } else { 0.0 },
            }
        }
    }
}

/// A bar from the middle of a pad to the copper around it.
struct Spoke {
    bar: Ring,
    /// Points that have to be on the copper around the pad.
    ends: [At; 3],
}

/// The spokes of a pad. They go just past the gap.
fn spokes(obstacle: &Obstacle, gap: f64, width: f64, count: usize, angle: f64) -> Vec<Spoke> {
    const PAST: f64 = 1.0;
    let copper = &obstacle.copper;
    let [left, bottom, right, top] = copper.bounds;
    let far = (right - left).hypot(top - bottom) + gap;
    let center = [(left + right) / 2.0, (bottom + top) / 2.0];
    let start = (obstacle.rotation + angle).to_radians();
    let half = width / 2.0;
    let spoke = |i: usize| {
        let (sin, cos) = (start + TAU * i as f64 / count as f64).sin_cos();
        let at = |x: f64, y: f64| [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos];
        // Where all of its width is outside of the gap.
        let is_out = |x: f64| {
            [-half, 0.0, half].iter().all(|y| {
                let point = Outline::line(vec![at(x, *y)], 0.0);
                copper.outline.distance(&point, gap + 1.0) >= gap
            })
        };
        let (mut near, mut out) = (0.0, far);
        while out - near > 0.05 {
            let middle = (near + out) / 2.0;
            if is_out(middle) {
                out = middle;
            } else {
                near = middle;
            }
        }
        let end = out + PAST;
        Spoke {
            bar: vec![at(0.0, -half), at(end, -half), at(end, half), at(0.0, half)],
            ends: [-0.9 * half, 0.0, 0.9 * half].map(|y| at(end, y)),
        }
    };
    (0..count).map(spoke).collect()
}

/// The copper of a polygon.
pub(super) fn pour(
    check: &Check,
    settings: &Settings,
    obstacles: &[Obstacle],
    cutouts: &[Ring],
    edges: &[Ring],
) -> Fill {
    let areas = filled(check, settings, obstacles, cutouts, edges);
    if settings.style == Style::Solid {
        return Fill {
            areas,
            lines: Vec::new(),
        };
    }
    // Everything kept half a track more away, so the edges are where tracks can go.
    let rings = areas.iter().flatten();
    let sides = rings.flat_map(|r| (0..r.len()).map(|i| [r[i], r[(i + 1) % r.len()]]));
    let mut lines: Vec<[At; 2]> = sides.collect();
    if let Style::Hatched(hatch) = settings.style {
        for direction in hatch.directions() {
            let hatch = hatch_lines(&areas, *direction, settings.grid);
            let is_long = |l: &[At; 2]| {
                let size = (l[1][0] - l[0][0]).hypot(l[1][1] - l[0][1]);
                size >= settings.shortest.max(0.01)
            };
            lines.extend(hatch.into_iter().filter(is_long));
        }
    }
    let lines = lines.into_iter().map(|ends| (ends, settings.width));
    Fill {
        areas: Vec::new(),
        lines: lines.collect(),
    }
}

/// Lines in a hatched polygon. More of them are no pattern any more, and a damaged file can ask for billions.
const MOST_LINES: i64 = 200_000;

/// Lines in one direction across areas, at multiples of a distance from the board's origin, so that
/// those of polygons beside each other meet.
fn hatch_lines(areas: &[Area], degrees: f64, grid: f64) -> Vec<[At; 2]> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turn = |p: &At| [p[0] * cos + p[1] * sin, p[1] * cos - p[0] * sin];
    let back = |p: At| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
    let mut lines = Vec::new();
    for area in areas {
        let rings: Vec<Ring> = area.iter().map(|r| r.iter().map(turn).collect()).collect();
        let heights = || rings.iter().flatten().map(|p| p[1]);
        let low = heights().fold(f64::MAX, f64::min);
        let high = heights().fold(f64::MIN, f64::max);
        // Where the lines cross the sides, by the number of the line.
        let first = (low / grid).ceil() as i64;
        let last = (high / grid).floor() as i64;
        let count = last.saturating_sub(first).saturating_add(1);
        if !(1..=MOST_LINES).contains(&count) {
            continue;
        }
        let mut crossed = vec![Vec::new(); count as usize];
        for ring in &rings {
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let (below, above) = (a[1].min(b[1]), a[1].max(b[1]));
                let mut n = ((below / grid).ceil() as i64).max(first);
                while n <= last && (n as f64 * grid) < above {
                    let y = n as f64 * grid;
                    let x = a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]);
                    crossed[(n - first) as usize].push(x);
                    n += 1;
                }
            }
        }
        for (i, mut xs) in crossed.into_iter().enumerate() {
            let y = (first + i as i64) as f64 * grid;
            xs.sort_by(f64::total_cmp);
            for [from, to] in xs.as_chunks::<2>().0 {
                lines.push([back([*from, y]), back([*to, y])]);
            }
        }
    }
    lines
}

/// The area that copper can cover, or where the middle of tracks can go.
fn filled(
    check: &Check,
    settings: &Settings,
    obstacles: &[Obstacle],
    cutouts: &[Ring],
    edges: &[Ring],
) -> Vec<Area> {
    if settings.outline.len() < 3 || !settings.is_on_signal() {
        return Vec::new();
    }
    // Tracks are as wide as they are on both sides of their middle.
    let more = match settings.style {
        Style::Solid => 0.0,
        _ => settings.width / 2.0,
    };
    // How round copper goes around other copper.
    let precision = match settings.style {
        Style::Solid => settings.precision,
        _ if settings.octagons => f64::INFINITY,
        _ => settings.precision.max(settings.shortest / 4.0),
    };
    let layer = settings.layer_bit();
    let subject = settings.subject(check);
    let whole = Outline::area(settings.outline.clone(), Vec::new());
    let bounds = whole.bounds();
    let reach = check.largest_clearance() + more;
    let clearance = |other: &Subject| check.pour_clearance(&subject, other).unwrap_or(0.0);
    let near = |o: &&Obstacle| {
        let b = o.copper.bounds;
        o.copper.layers & layer != 0
            && b[0] <= bounds[2] + reach
            && b[2] >= bounds[0] - reach
            && b[1] <= bounds[3] + reach
            && b[3] >= bounds[1] - reach
    };
    // What has to stay free, and the gaps that spokes may cross.
    let (mut away, mut gaps): (Vec<Ring>, Vec<Ring>) = Default::default();
    let mut bars: Vec<Spoke> = Vec::new();
    let mut anchors: Vec<&Outline> = Vec::new();
    for obstacle in obstacles.iter().filter(near) {
        let copper = &obstacle.copper;
        let same_net = copper.net.is_some() && copper.net == settings.net;
        if let Some(order) = obstacle.order {
            // Polygons that are poured later make way.
            let is_later = order >= settings.order;
            if is_later || same_net && settings.over != PourOver::Nothing {
                continue;
            }
        }
        if same_net && obstacle.is_pad {
            match connection(check, &subject, obstacle) {
                Connection::Direct => anchors.push(&copper.outline),
                Connection::Relief {
                    gap,
                    width,
                    spokes: count,
                    angle,
                } => {
                    grown(&copper.outline, gap + more, precision, &mut gaps);
                    // In between tracks, a spoke is an area for tracks to go around.
                    let width = (width - 2.0 * more).max(0.2);
                    bars.extend(spokes(obstacle, gap + more, width, count, angle));
                }
                Connection::None => {
                    let gap = clearance(&obstacle.subject) + more;
                    grown(&copper.outline, gap, precision, &mut away);
                }
            }
            continue;
        }
        if same_net {
            anchors.push(&copper.outline);
            if settings.over == PourOver::All || obstacle.order.is_some() {
                continue;
            }
        }
        let gap = clearance(&obstacle.subject) + more;
        grown(&copper.outline, gap, precision, &mut away);
    }
    away.extend(cutouts.iter().map(|c| turned(c.clone(), true)));
    for (number, edge) in edges.iter().enumerate() {
        if let Some(gap) = check.edge_clearance(&subject, number > 0) {
            let mut line = edge.clone();
            line.extend(edge.first());
            grown(&Outline::line(line, 0.0), gap + more, precision, &mut away);
        }
    }
    let base = vec![vec![turned(settings.outline.clone(), true)]];
    let free = combined(&base, &merged(&away), OverlayRule::Difference);
    let mut areas = combined(&free, &merged(&gaps), OverlayRule::Difference);
    if settings.neck > 0.0 && settings.style == Style::Solid {
        areas = without_necks(&areas, settings.neck);
    }
    areas.retain(|area| {
        let size = area.iter().map(|r| area_of(r)).sum::<f64>().abs();
        size > settings.island.max(0.01)
    });
    // Spokes only help where they reach the copper.
    let body = Body::new(&areas);
    bars.retain(|spoke| spoke.ends.iter().all(|end| body.covers(*end)));
    if !bars.is_empty() {
        let bars: Vec<Ring> = bars.iter().map(|s| turned(s.bar.clone(), true)).collect();
        let bars = combined(&merged(&bars), &free, OverlayRule::Intersect);
        areas = combined(&areas, &bars, OverlayRule::Union);
    }
    if settings.remove_dead {
        let pads = obstacles
            .iter()
            .filter(near)
            .filter(|o| o.is_pad && o.copper.net.is_some() && o.copper.net == settings.net);
        anchors.extend(pads.map(|o| &o.copper.outline));
        areas.retain(|area| {
            let outline = Outline::area(area[0].clone(), area[1..].to_vec());
            anchors.iter().any(|a| outline.distance(a, 1.0) <= 0.0)
        });
    }
    areas
}

/// Areas to look up points in, with their sides sorted into horizontal strips.
struct Body {
    bottom: f64,
    strips: Vec<Vec<(At, At)>>,
}

impl Body {
    const STRIP: f64 = 20.0;

    fn new(areas: &[Area]) -> Self {
        let heights = || areas.iter().flatten().flatten().map(|p| p[1]);
        let (bottom, top) = (
            heights().fold(f64::MAX, f64::min),
            heights().fold(f64::MIN, f64::max),
        );
        let count = ((top - bottom).max(0.0) / Self::STRIP) as usize + 1;
        let mut strips = vec![Vec::new(); count];
        for ring in areas.iter().flatten() {
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let strip = |y: f64| (((y - bottom) / Self::STRIP) as usize).min(count - 1);
                for strip in &mut strips[strip(a[1].min(b[1]))..=strip(a[1].max(b[1]))] {
                    strip.push((*a, b));
                }
            }
        }
        Self { bottom, strips }
    }

    fn covers(&self, [x, y]: At) -> bool {
        if y < self.bottom {
            return false;
        }
        let strip = ((y - self.bottom) / Self::STRIP) as usize;
        let sides = self.strips.get(strip).into_iter().flatten();
        let crossed = sides.filter(|(a, b)| {
            (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]
        });
        crossed.count() % 2 == 1
    }
}
