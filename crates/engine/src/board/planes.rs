//! Internal planes: layers that are all copper, except for what is drawn on them.
//!
//! A plane ends some distance from the board's edge. Tracks and arcs on it are gaps, and can split it
//! into parts with nets of their own. Holes of other nets go through with room around them, and those
//! of its own net are connected, with spokes across a gap if the rules want that.

use std::sync::Arc;

use altium::pcb::RegionKind;
use i_overlay::core::overlay_rule::OverlayRule;
use serde::Serialize;

use super::drc::Check;
use super::pour::{Area, Ring, area_of, combined, grown, merged, merged_in_order, turned};
use super::{Board, Corner, Item, SPLIT_PLANE, place as at, trace};
use crate::copper::{At, Copper, Outline, gap, inside};
use crate::nets::Groups;
use crate::pcb::{LayerKind, old_number};
use crate::{Page, layers};

/// How far curves may be off.
pub(super) const PRECISION: f64 = 0.5;

/// A part of an internal plane, or all of it.
#[derive(Debug, Clone)]
pub(super) struct Part {
    pub layer: i32,
    pub net: Option<u32>,
    /// What it covers, without the gaps around holes.
    pub area: Area,
    /// Its copper.
    pub copper: Vec<Area>,
    /// Contacts grouped by connected copper after all the gaps are cut.
    pub joined: Vec<Vec<u32>>,
    /// Its position among the polygons, if the file has it there.
    pub polygon: Option<usize>,
}

/// The same, for showing and changing it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanePart {
    pub layer: i32,
    pub net: Option<String>,
    /// Its outer edge, in mils.
    pub outline: Vec<At>,
    #[serde(skip)]
    pub holes: Vec<Vec<At>>,
    /// Whether it is only a part of its plane.
    pub is_split: bool,
    /// Its position among the polygons, if the file has it there.
    pub polygon: Option<usize>,
    /// Pads and vias that are connected to it.
    pub objects: Vec<u32>,
}

impl PlanePart {
    /// How far a point is away from it, and 0 if it is on it.
    pub(crate) fn distance(&self, at: At) -> f64 {
        let area = Outline::area(self.outline.clone(), self.holes.clone());
        area.distance(&Outline::line(vec![at], 0.0), f64::MAX)
    }
}

/// A hole through a plane.
struct Hole {
    object: u32,
    net: Option<u32>,
    outline: Outline,
}

impl Part {
    fn covers(&self, at: At) -> bool {
        inside(&self.area[0], at) && !self.area[1..].iter().any(|h| inside(h, at))
    }

    fn size(&self) -> f64 {
        self.area.iter().map(|r| area_of(r)).sum::<f64>().abs()
    }
}

/// A plane with what it was made from, as far as edits often change that.
struct Plane {
    layer: i32,
    gaps: Vec<Outline>,
    voids: Vec<Outline>,
    parts: Vec<Part>,
}

/// All planes of a board, for the page after the next edit.
pub(super) struct Planes {
    all: Vec<Arc<Plane>>,
    edges: Vec<Ring>,
    zones: Vec<crate::Zone>,
    /// The object numbers of the first via and the first pad.
    firsts: [u32; 2],
}

impl Planes {
    /// Works out the planes of a board. Those `before` are still right if nothing on them has changed: it may only be
    /// given if vias, pads, components, nets, polygons and rules are the same as they were then.
    pub fn new(board: &Board, page: &Page, firsts: [u32; 2], before: Option<&Self>) -> Self {
        let before = before.filter(|b| b.edges == board.edges && b.zones == page.zones);
        let work = |plane: i32| {
            let layer = plane + 38;
            let (gaps, voids) = (gaps(board, layer), voids(board, layer));
            let old = before.and_then(|before| {
                let mut all = before.all.iter();
                let is_same =
                    |p: &&Arc<Plane>| p.layer == layer && p.gaps == gaps && p.voids == voids;
                Some((all.find(is_same)?, before.firsts))
            });
            if let Some((plane, then)) = old {
                return plane.renumbered(then, firsts);
            }
            let mut check = Check::new(board, page);
            let holes = holes(board, page, layer);
            let mut parts = split(board, page, layer, &gaps);
            for part in &mut parts {
                fill(&mut check, board, part, &holes, &voids);
            }
            Arc::new(Plane {
                layer,
                gaps,
                voids,
                parts,
            })
        };
        let layers: Vec<_> = board.info.planes().collect();
        let all = if cfg!(target_family = "wasm") || layers.len() < 2 {
            layers.into_iter().map(work).collect()
        } else {
            std::thread::scope(|threads| {
                let work = &work;
                let started = layers.into_iter();
                let started: Vec<_> = started.map(|l| threads.spawn(move || work(l))).collect();
                let done = started.into_iter().map(|thread| {
                    let plane = thread.join();
                    plane.unwrap_or_else(|p| std::panic::resume_unwind(p))
                });
                done.collect()
            })
        };
        Self {
            all,
            edges: board.edges.clone(),
            zones: page.zones.clone(),
            firsts,
        }
    }

    pub fn parts(&self) -> Vec<Part> {
        let parts = self.all.iter().flat_map(|p| &p.parts);
        parts.cloned().collect()
    }
}

impl Plane {
    /// The same plane on a page where vias and pads have other object numbers.
    fn renumbered(self: &Arc<Self>, then: [u32; 2], now: [u32; 2]) -> Arc<Self> {
        if then == now {
            return Arc::clone(self);
        }
        let number = |object: u32| {
            // Pads come after vias.
            let kind = usize::from(object >= then[1]);
            object - then[kind] + now[kind]
        };
        let part = |part: &Part| Part {
            joined: part
                .joined
                .iter()
                .map(|group| group.iter().map(|o| number(*o)).collect())
                .collect(),
            ..part.clone()
        };
        Arc::new(Self {
            layer: self.layer,
            gaps: self.gaps.clone(),
            voids: self.voids.clone(),
            parts: self.parts.iter().map(part).collect(),
        })
    }
}

fn stack_layer(board: &Board, layer: i32) -> Option<&crate::StackLayer> {
    let mut own = board.stack.layers.iter();
    own.find(|l| l.id.and_then(old_number) == Some(layer))
}

/// How far a plane stays from the edges of the board.
pub(super) fn pullback(board: &Board, layer: i32) -> f64 {
    let own = stack_layer(board, layer);
    own.and_then(|l| l.pullback).unwrap_or(20.0)
}

/// The areas that gaps split a plane into, largest first, with their nets.
fn split(board: &Board, page: &Page, layer: i32, gaps: &[Outline]) -> Vec<Part> {
    let Some(edge) = board.edges.first() else {
        return Vec::new();
    };
    let own = stack_layer(board, layer);
    let pullback = pullback(board, layer);
    let named = own.and_then(|l| l.net.as_deref());
    let net = named.and_then(|name| {
        let mut nets = page.nets.iter();
        let place = nets.position(|n| n.name.eq_ignore_ascii_case(name))?;
        u32::try_from(place).ok()
    });
    let mut away = Vec::new();
    for ring in &board.edges {
        let mut line = ring.clone();
        line.extend(ring.first());
        grown(&Outline::line(line, 0.0), pullback, PRECISION, &mut away);
    }
    away.extend(board.edges[1..].iter().map(|cut| turned(cut.clone(), true)));
    for outline in gaps {
        grown(outline, 0.0, PRECISION, &mut away);
    }
    let whole = vec![vec![turned(edge.clone(), true)]];
    let areas = combined(&whole, &merged_in_order(&away), OverlayRule::Difference);
    let new = |area| Part {
        layer,
        net,
        area,
        copper: Vec::new(),
        joined: Vec::new(),
        polygon: None,
    };
    let mut parts: Vec<_> = areas.into_iter().map(new).collect();
    // Slivers between lines that cross are nothing.
    parts.retain(|p| p.size() > 1.0);
    parts.sort_by(|a, b| b.size().total_cmp(&a.size()));
    find_nets(board, layer, &mut parts);
    parts
}

/// Tracks and arcs on a plane. Only these can split it.
pub(super) fn gaps(board: &Board, layer: i32) -> Vec<Outline> {
    let parts = &board.parts;
    let gap = |item: &Item| match *item {
        Item::Track(i) if parts.tracks[i].layer == layer => {
            let track = &parts.tracks[i];
            let ends = vec![at(track.start), at(track.end)];
            Some(Outline::line(ends, track.width.to_mils()))
        }
        Item::Arc(i) if parts.arcs[i].layer == layer => {
            let arc = &parts.arcs[i];
            Some(Outline::line(super::arc_line(arc), arc.width.to_mils()))
        }
        _ => None,
    };
    board.items.iter().filter_map(gap).collect()
}

/// Fills and regions on a plane, which only take copper away.
fn voids(board: &Board, layer: i32) -> Vec<Outline> {
    let parts = &board.parts;
    let void = |item: &Item| match *item {
        Item::Fill(i) if parts.fills[i].layer == layer => {
            let fill = &parts.fills[i];
            let ([ax, ay], [bx, by]) = (at(fill.corner1), at(fill.corner2));
            let middle = [(ax + bx) / 2.0, (ay + by) / 2.0];
            let size = [(bx - ax).abs(), (by - ay).abs()];
            Some(Outline::rounded(middle, size, fill.rotation, 0.0))
        }
        Item::Region(i) if parts.regions[i].layer == layer => {
            let region = &parts.regions[i];
            let is_drawn = region.kind == RegionKind::Copper && !region.is_board_cutout;
            let points = region.outline.iter().map(|p| at(*p)).collect();
            is_drawn.then(|| Outline::area(points, Vec::new()))
        }
        _ => None,
    };
    board.items.iter().filter_map(void).collect()
}

/// Finds the stored record of each part, and with it the net. A part has the net of the smallest record
/// that covers most of it, or else of the one that covers most, so that it keeps its net while the
/// lines around it move. Of several parts that one record covers, the largest keeps the record.
fn find_nets(board: &Board, layer: i32, parts: &mut [Part]) {
    let polygons = board.parts.polygons.iter().enumerate();
    let own = polygons.filter(|(_, p)| p.polygon_type == SPLIT_PLANE && p.layer == layer);
    let stored: Vec<_> = own
        .map(|(i, polygon)| {
            let corners: Vec<_> = polygon.vertices.iter().map(Corner::from).collect();
            let ring: Ring = trace(&corners).iter().map(|p| p.map(f64::from)).collect();
            let net = polygon.net.as_deref().and_then(|n| n.trim().parse().ok());
            (i, net, area_of(&ring).abs(), vec![vec![turned(ring, true)]])
        })
        .collect();
    let is_split = parts.len() > 1;
    let mut taken = Vec::new();
    // The largest come first.
    for part in parts {
        let half = part.size() / 2.0;
        let shared = stored.iter().map(|(i, net, size, area)| {
            let own = std::slice::from_ref(&part.area);
            let both = combined(area, own, OverlayRule::Intersect);
            let both: f64 = both.iter().flatten().map(|r| area_of(r)).sum();
            (*i, *net, *size, both.abs())
        });
        let shared: Vec<_> = shared.filter(|s| s.3 > 0.0).collect();
        let most = shared.iter().filter(|s| s.3 > half);
        let best = most.min_by(|a, b| a.2.total_cmp(&b.2));
        let best = best.or_else(|| shared.iter().max_by(|a, b| a.3.total_cmp(&b.3)));
        let Some(&(polygon, net, ..)) = best else {
            continue;
        };
        // The board says itself which net all of a plane is on.
        if is_split || part.net.is_none() {
            part.net = net;
        }
        if !taken.contains(&polygon) {
            taken.push(polygon);
            part.polygon = Some(polygon);
        }
    }
}

/// Whether something that joins two copper layers goes through a third.
fn is_between(board: &Board, from: i32, to: i32, layer: i32) -> bool {
    let stack = &board.stack.layers;
    let find = |layer: i32| {
        stack
            .iter()
            .position(|l| l.id.and_then(old_number) == Some(layer))
    };
    match (find(from), find(to), find(layer)) {
        (Some(a), Some(b), Some(own)) => (a.min(b)..=a.max(b)).contains(&own),
        _ => from == layers::TOP && to == layers::BOTTOM,
    }
}

fn holes(board: &Board, page: &Page, layer: i32) -> Vec<Hole> {
    let parts = &board.parts;
    let mut holes = Vec::new();
    for (object, item) in board.items.iter().enumerate() {
        let (outline, is_plated) = match *item {
            Item::Via(i) => {
                let via = &parts.vias[i];
                if !is_between(board, via.start_layer, via.end_layer, layer) {
                    continue;
                }
                let size = via.hole_size.to_mils();
                let outline = Outline::rounded(at(via.location), [size; 2], 0.0, size / 2.0);
                (outline, true)
            }
            Item::Pad(i) => {
                let pad = &parts.pads[i];
                let Some((outline, _)) = super::outlines::drill(pad) else {
                    continue;
                };
                (outline, pad.is_plated)
            }
            _ => continue,
        };
        holes.push(Hole {
            object: object as u32,
            net: page.objects[object].net.filter(|_| is_plated),
            outline,
        });
    }
    holes
}

/// Cuts holes into a part, and finds out what it connects.
fn fill(check: &mut Check, board: &Board, part: &mut Part, holes: &[Hole], voids: &[Outline]) {
    let mut away = Vec::new();
    let mut contacts = Vec::new();
    let bounds = Outline::area(part.area[0].clone(), Vec::new()).bounds();
    let is_near = |hole: &&Hole| {
        let [x, y] = hole.outline.middle();
        let reach = 200.0;
        (bounds[0] - reach..=bounds[2] + reach).contains(&x)
            && (bounds[1] - reach..=bounds[3] + reach).contains(&y)
    };
    for hole in holes.iter().filter(is_near) {
        let middle = hole.outline.middle();
        let is_own = hole.net.is_some() && hole.net == part.net && part.covers(middle);
        let rule = check
            .rule_for("PlaneConnect", hole.object)
            .filter(|_| is_own);
        // Newer rules have settings of their own for pads and for vias.
        let of = match board.items[hole.object as usize] {
            Item::Via(_) => "VIA",
            _ => "PAD",
        };
        let style = rule.map_or("Direct", |r| r.text_of(&[of], "PLANECONNECTSTYLE"));
        if !is_own || style.starts_with("No") {
            let rule = check.rule_for("PlaneClearance", hole.object);
            let clearance = rule.and_then(|r| r.length("CLEARANCE")).unwrap_or(20.0);
            grown(&hole.outline, clearance, PRECISION, &mut away);
            continue;
        }
        contacts.push(hole);
        let Some(rule) = rule.filter(|_| style != "Direct") else {
            continue;
        };
        let length = |key: &str, usual: f64| rule.length_of(&[of], key).unwrap_or(usual);
        let expansion = length("RELIEFEXPANSION", 20.0);
        let air = length("RELIEFAIRGAP", 10.0);
        let width = length("RELIEFCONDUCTORWIDTH", 10.0);
        let count = if length("RELIEFENTRIES", 4.0) < 3.0 {
            2
        } else {
            4
        };
        // Gaps of other holes stay gaps, so each is worked out by itself.
        let (mut ring, mut kept) = (Vec::new(), Vec::new());
        grown(&hole.outline, expansion + air, PRECISION, &mut ring);
        grown(&hole.outline, expansion, PRECISION, &mut kept);
        // Spokes go away at 45 degrees from the middle, or from both ends of a slot.
        let (from, to) = match hole.outline.points[..] {
            [from, to] => (from, to),
            _ => (middle, middle),
        };
        let slant = (to[1] - from[1]).atan2(to[0] - from[0]) + std::f64::consts::FRAC_PI_4;
        let far = hole.outline.radius + gap(from, middle) + expansion + air + 20.0;
        for i in 0..count {
            let angle = slant + i as f64 * std::f64::consts::TAU / count as f64;
            let (sin, cos) = angle.sin_cos();
            // The two that point toward an end start there.
            let along = cos * (to[0] - from[0]) + sin * (to[1] - from[1]);
            let a = if along >= 0.0 { to } else { from };
            let b = [a[0] + far * cos, a[1] + far * sin];
            let side = [-sin * width / 2.0, cos * width / 2.0];
            let corner = |p: At, by: f64| [p[0] + side[0] * by, p[1] + side[1] * by];
            let bar = vec![
                corner(a, 1.0),
                corner(a, -1.0),
                corner(b, -1.0),
                corner(b, 1.0),
            ];
            kept.push(turned(bar, true));
        }
        let ring = combined(&merged(&ring), &merged(&kept), OverlayRule::Difference);
        away.extend(ring.into_iter().flatten());
    }
    for void in voids {
        grown(void, 0.0, PRECISION, &mut away);
    }
    part.copper = combined(
        std::slice::from_ref(&part.area),
        &merged(&away),
        OverlayRule::Difference,
    );
    part.copper
        .retain(|area| area.iter().map(|r| area_of(r)).sum::<f64>().abs() > 0.1);
    // A fill can divide one named plane, and the clearance of another hole
    // can remove the copper around a contact altogether.
    for area in &part.copper {
        let copper = Outline::area(area[0].clone(), area[1..].to_vec());
        let group: Vec<_> = contacts
            .iter()
            .filter(|hole| copper.distance(&hole.outline, 0.0) == 0.0)
            .map(|hole| hole.object)
            .collect();
        if !group.is_empty() {
            part.joined.push(group);
        }
    }
}

/// Joins everything that is connected by a part of a plane.
pub(super) fn join(pieces: &[Copper], groups: &mut [usize], parts: &[Part]) {
    if parts.is_empty() {
        return;
    }
    let mut merged = Groups((0..pieces.len()).collect());
    for group in parts.iter().flat_map(|part| &part.joined) {
        // Pieces are in the order of their objects. A pad can have several.
        let own = group.iter().flat_map(|object| {
            let first = pieces.partition_point(|p| p.object < *object);
            let count = pieces[first..].iter().take_while(|p| p.object == *object);
            first..first + count.count()
        });
        let mut own = own.map(|i| groups[i]);
        if let Some(first) = own.next() {
            own.for_each(|group| merged.join(first, group));
        }
    }
    for group in groups {
        *group = merged.root(*group);
    }
}

/// Whether everything of a net that goes through the board is connected by a plane.
pub(super) fn connects(parts: &[Part], net: u32) -> bool {
    parts.iter().any(|part| {
        let is_split = parts.iter().filter(|o| o.layer == part.layer).count() > 1;
        part.net == Some(net) && !is_split
    })
}

/// The copper layers of a stack from the top, signals and planes.
pub(super) fn copper_layers(board: &Board) -> Vec<i32> {
    let stack = board.stack.layers.iter();
    let copper = stack.filter(|l| matches!(l.kind, LayerKind::Signal | LayerKind::Plane));
    let copper: Vec<_> = copper.filter_map(|l| l.id.and_then(old_number)).collect();
    // Some old files have no stack that can be read.
    match copper.len() {
        0 | 1 => board.info.copper(),
        _ => copper,
    }
}
