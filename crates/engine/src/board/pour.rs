//! Fills polygons with copper, around everything that has to keep its distance.
//!
//! The area starts as the polygon's outline. Whatever is in the way is cut out, grown by its
//! clearance. Pads of the polygon's own net get a gap with spokes across, if the rules want that.
//! Then parts that are too narrow go, and islands that are small or connected to nothing.

use std::f64::consts::{PI, TAU};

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

type Ring = Vec<At>;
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

/// How a polygon is poured.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    /// Its position among the polygons, if it is there already.
    pub polygon: Option<usize>,
    pub outline: Ring,
    pub layer: i32,
    pub net: Option<u32>,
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

    fn subject(&self, check: &Check) -> Subject {
        let net = self.net.and_then(|n| check.page.nets.get(n as usize));
        Subject {
            kind: "Region",
            net: net.map(|n| n.name.clone()).unwrap_or_default(),
            layer: check.layer_name(self.layer),
            poured: true,
            ..Subject::default()
        }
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

impl Obstacle {
    pub fn poured(check: &Check, settings: &Settings, area: &Area) -> Self {
        let outline = Outline::area(area[0].clone(), area[1..].to_vec());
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

fn area_of(ring: &[At]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    ring.iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
        / 2.0
}

fn turned(mut ring: Ring, counterclockwise: bool) -> Ring {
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
    let ratio = (1.0 - precision / radius.max(precision * 1.01)).clamp(-1.0, 1.0);
    let sides = (PI / ratio.acos().max(0.01)).ceil() as usize;
    sides.div_ceil(4).clamp(3, 64) * 4
}

/// The shape of copper, grown by a distance, as areas that may overlap.
fn grown(outline: &Outline, by: f64, precision: f64, into: &mut Vec<Ring>) {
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
        into.extend(whole.outline(&style).into_iter().flatten());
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
fn merged(rings: &[Ring]) -> Vec<Area> {
    rings.to_vec().simplify_shape(FillRule::NonZero)
}

fn combined(a: &[Area], b: &[Area], rule: OverlayRule) -> Vec<Area> {
    a.to_vec().overlay(&b.to_vec(), rule, FillRule::NonZero)
}

/// Takes away what is narrower than a width: first everything shrinks, then it grows back.
fn without_necks(areas: &[Area], width: f64) -> Vec<Area> {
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
    match rule.text("CONNECTSTYLE") {
        "Direct" => Connection::Direct,
        "NoConnect" | "None" => Connection::None,
        _ => {
            let angle = rule.text("POLYGONRELIEFANGLE");
            let spokes = rule.length("RELIEFENTRIES").unwrap_or(4.0);
            Connection::Relief {
                gap: rule.length("AIRGAPWIDTH").unwrap_or(10.0),
                width: rule.length("RELIEFCONDUCTORWIDTH").unwrap_or(10.0),
                spokes: if spokes < 3.0 { 2 } else { 4 },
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
) -> Vec<Area> {
    if settings.outline.len() < 3 {
        return Vec::new();
    }
    let layer = settings.layer_bit();
    let subject = settings.subject(check);
    let whole = Outline::area(settings.outline.clone(), Vec::new());
    let bounds = whole.bounds();
    let reach = check.largest_clearance();
    let clearance = |other: &Subject| {
        let rule = check.rule_among("Clearance", &subject, other);
        rule.and_then(|r| r.clearance(&subject, other))
            .unwrap_or(0.0)
    };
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
                    grown(&copper.outline, gap, settings.precision, &mut gaps);
                    bars.extend(spokes(obstacle, gap, width, count, angle));
                }
                Connection::None => {
                    let gap = clearance(&obstacle.subject);
                    grown(&copper.outline, gap, settings.precision, &mut away);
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
        let gap = clearance(&obstacle.subject);
        grown(&copper.outline, gap, settings.precision, &mut away);
    }
    away.extend(cutouts.iter().map(|c| turned(c.clone(), true)));
    if let Some(gap) = check.edge_clearance(&subject) {
        for edge in edges {
            let mut line = edge.clone();
            line.extend(edge.first());
            grown(
                &Outline::line(line, 0.0),
                gap,
                settings.precision,
                &mut away,
            );
        }
    }
    let base = vec![vec![turned(settings.outline.clone(), true)]];
    let free = combined(&base, &merged(&away), OverlayRule::Difference);
    let mut areas = combined(&free, &merged(&gaps), OverlayRule::Difference);
    if settings.neck > 0.0 {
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
