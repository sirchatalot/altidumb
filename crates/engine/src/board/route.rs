//! Finds a path for a track: in steps of 45 degrees, around everything that is in the way.
//!
//! The usual path has two straight pieces. If something is in the way of both ways to draw it, a
//! search over a fine grid finds a way around, which is then pulled straight again. Whatever comes
//! out has been checked against the real shapes, not against the grid.

use std::collections::{BinaryHeap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::drc::{Check, SLACK as CHECK_SLACK};
use super::push::{Distances, Layout, OWN, OWN_VIA, Pushed, Pusher, Pushing, Role};
use super::rules::Subject;
use crate::copper::{At, Copper, Outline, between, gap};

/// Less than the rule check allows, because positions are rounded when they are stored.
pub(super) const SLACK: f64 = CHECK_SLACK / 2.0;

/// What to do about things in the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conflicts {
    Ignore,
    /// Ends before the first obstacle.
    Stop,
    #[default]
    WalkAround,
    /// Moves other tracks out of the way, and ends before anything that can't be moved.
    Push,
    /// Moves other tracks, and walks around what can't be moved.
    HugAndPush,
}

/// How a track turns, as `Shift+Space` chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Corners {
    #[default]
    #[serde(rename = "45")]
    Slanted,
    #[serde(rename = "90")]
    Square,
    /// Straight to where it goes.
    #[serde(rename = "any")]
    Any,
}

/// A track to find, from one point to another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub from: At,
    pub to: At,
    pub layer: i32,
    pub net: Option<String>,
    pub width: f64,
    #[serde(default)]
    pub conflicts: Conflicts,
    /// Whether the slanted piece comes first, or the vertical one if there is none.
    #[serde(default)]
    pub slanted_first: bool,
    /// If there is no way with these corners around what is in the way, it has slanted ones.
    #[serde(default)]
    pub corners: Corners,
    /// A via to end with, through the whole board.
    #[serde(default)]
    pub via: Option<ViaSize>,
    /// Whether tracks that aren't needed any more go, as when a connection is routed again. These are
    /// the corners of the pieces that this route has already, except for its start.
    #[serde(default)]
    pub replaces: Option<Vec<At>>,
    /// Whether the live preview also draws the active clearance boundary around the route.
    #[serde(default)]
    pub boundaries: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViaSize {
    pub diameter: f64,
    pub hole: f64,
}

/// What the rules prefer for a net.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Sizes {
    pub width: f64,
    /// The least and the most that a width may be, if a rule says so.
    pub limits: [Option<f64>; 2],
    pub via: ViaSize,
    pub diameter_limits: [Option<f64>; 2],
    pub hole_limits: [Option<f64>; 2],
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Route {
    /// The corners, with both ends. Empty if there is no way at all.
    pub points: Vec<At>,
    /// Whether it gets to the point that was asked for.
    pub reached: bool,
    /// Whether there is room for the via at its end.
    pub via: bool,
    /// Other tracks that have to move for it.
    pub pushed: Vec<Pushed>,
    /// Tracks and vias that this makes needless.
    pub loops: Vec<u32>,
}

/// A track to move sideways, by how far the pointer goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dragged {
    pub object: u32,
    pub from: At,
    pub to: At,
    #[serde(default)]
    pub conflicts: Conflicts,
}

/// Steps on the grid, one for each eighth of a turn.
const STEPS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

/// How many places to look at for a new track before giving up.
const PATIENCE: usize = 12_000;

/// The two pieces from one point to another, with the corner between them.
pub(super) fn corner(from: At, to: At, slanted_first: bool) -> At {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let slant = dx.abs().min(dy.abs());
    let step = [slant * dx.signum(), slant * dy.signum()];
    if slanted_first {
        [from[0] + step[0], from[1] + step[1]]
    } else {
        [to[0] - step[0], to[1] - step[1]]
    }
}

impl Corners {
    /// The way between two points if nothing is in it.
    fn direct(self, from: At, to: At, other_way: bool) -> Vec<At> {
        match (self, other_way) {
            (Self::Slanted, _) => vec![from, corner(from, to, other_way), to],
            (Self::Square, false) => vec![from, [to[0], from[1]], to],
            (Self::Square, true) => vec![from, [from[0], to[1]], to],
            (Self::Any, _) => vec![from, to],
        }
    }
}

/// What a track would run into on one layer.
pub(super) struct Obstacles<'a> {
    pub layout: &'a Layout,
    pub distances: &'a Distances<'a>,
    /// An object the track is like, or `OWN`.
    pub who: u32,
    pub net: Option<u32>,
    /// The other net of a differential pair, which isn't in the way either.
    pub partner: Option<u32>,
    pub layer: u32,
    pub width: f64,
    /// The largest clearance of any rule.
    pub reach: f64,
    /// Whether tracks that can be pushed don't count.
    pub only_fixed: bool,
    /// Pieces that aren't there any more.
    pub gone: HashSet<u32>,
    /// What is there in addition.
    pub pushers: Vec<Pusher>,
    /// How many places to look at before giving up.
    pub patience: usize,
}

impl Obstacles<'_> {
    /// Whether a straight piece comes too close to something.
    pub fn is_blocked(&self, from: At, to: At) -> bool {
        let is_other = |net: Option<u32>| {
            self.net.is_none() || net != self.net && (net.is_none() || net != self.partner)
        };
        let blocks = |pusher: &Pusher| {
            is_other(pusher.net) && {
                let clearance = self.distances.between(self.who, pusher.who) - SLACK;
                pusher.sides.iter().any(|(a, b, width)| {
                    between((*a, *b), (from, to)) < clearance + (width + self.width) / 2.0
                })
            }
        };
        if self.pushers.iter().any(blocks) {
            return true;
        }
        let outline = Outline::line(vec![from, to], self.width);
        let own = Copper::new(u32::MAX, self.net, self.layer, outline, Vec::new());
        let mut close = Vec::new();
        self.layout.index.near(own.bounds, self.reach, &mut close);
        close.iter().any(|&i| {
            let piece = &self.layout.pieces[i as usize];
            let counts = match self.layout.roles[i as usize] {
                Role::Fixed => true,
                Role::Free => !self.only_fixed,
                Role::Poured => false,
                Role::Keepout { tracks, vias } => match self.who {
                    OWN_VIA => vias,
                    _ => tracks,
                },
            };
            if !counts || piece.layers & self.layer == 0 || !is_other(piece.net) {
                return false;
            }
            if self.gone.contains(&i) {
                return false;
            }
            let wanted = self.distances.between(self.who, piece.object);
            let distance = own.distance(piece, wanted);
            distance.is_some_and(|d| d < wanted - SLACK)
        })
    }

    /// The path of two pieces, if nothing is in its way.
    pub fn simple(&self, from: At, to: At, slanted_first: bool) -> Option<Vec<At>> {
        [slanted_first, !slanted_first]
            .into_iter()
            .find_map(|first| {
                let corner = corner(from, to, first);
                let is_free = !self.is_blocked(from, corner) && !self.is_blocked(corner, to);
                is_free.then(|| vec![from, corner, to])
            })
    }
}

/// A place on the grid and the direction it was reached in.
type State = (i32, i32, u8);

#[derive(PartialEq)]
struct Open {
    estimate: f64,
    cost: f64,
    state: State,
}

impl Eq for Open {}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The smallest estimate comes first, and of those the one that got furthest.
impl Ord for Open {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let order = other.estimate.total_cmp(&self.estimate);
        order
            .then(self.cost.total_cmp(&other.cost))
            .then_with(|| other.state.cmp(&self.state))
    }
}

/// The shortest way between two points in steps of 45 degrees.
pub(super) fn octile([ax, ay]: At, [bx, by]: At) -> f64 {
    let (dx, dy) = ((ax - bx).abs(), (ay - by).abs());
    dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy)
}

/// Searches for a way around, first in big steps and then in small ones. Gives the best it found,
/// and whether that gets there.
pub(super) fn search(obstacles: &Obstacles, from: At, to: At) -> (Vec<At>, bool) {
    let clearance = obstacles.reach.max(1.0);
    let finest = ((obstacles.width + clearance) / 3.0).clamp(2.0, 12.0);
    let mut best: Option<(f64, Vec<At>)> = None;
    for step in [8.0 * finest, 3.0 * finest, finest] {
        // Big steps are no use for short ways.
        if step > finest && step > octile(from, to) / 3.0 {
            continue;
        }
        let (points, reached) = search_with(obstacles, from, to, step);
        if reached {
            return (points, true);
        }
        let left = octile(*points.last().unwrap_or(&from), to);
        if best.as_ref().is_none_or(|(b, _)| left < *b) {
            best = Some((left, points));
        }
    }
    (best.map_or_else(|| vec![from], |(_, points)| points), false)
}

fn search_with(obstacles: &Obstacles, from: At, to: At, step: f64) -> (Vec<At>, bool) {
    let place = |(x, y): (i32, i32)| [from[0] + f64::from(x) * step, from[1] + f64::from(y) * step];
    // Whether each step is free, once it was needed. Half of them are the others backwards.
    let mut steps: HashMap<State, bool> = HashMap::new();
    let mut is_free = |at: (i32, i32), direction: usize| {
        let (dx, dy) = STEPS[direction];
        let next = (at.0 + dx, at.1 + dy);
        let key = if direction < 4 {
            (at.0, at.1, direction as u8)
        } else {
            (next.0, next.1, direction as u8 - 4)
        };
        let known = steps.entry(key);
        *known.or_insert_with(|| !obstacles.is_blocked(place(at), place(next)))
    };
    let bend = step / 2.0;
    let mut costs: HashMap<State, f64> = HashMap::new();
    let mut parents: HashMap<State, State> = HashMap::new();
    // The least it takes to get to each place, in any direction.
    let mut least: HashMap<(i32, i32), f64> = HashMap::new();
    let mut open = BinaryHeap::new();
    let start: State = (0, 0, u8::MAX);
    costs.insert(start, 0.0);
    open.push(Open {
        estimate: octile(from, to),
        cost: 0.0,
        state: start,
    });
    let mut best = (octile(from, to), start);
    let mut looked = 0;
    let trace = |parents: &HashMap<State, State>, mut state: State| {
        let mut points = vec![place((state.0, state.1))];
        while let Some(parent) = parents.get(&state) {
            state = *parent;
            points.push(place((state.0, state.1)));
        }
        points.reverse();
        points
    };
    while let Some(Open { cost, state, .. }) = open.pop() {
        if costs.get(&state).is_some_and(|c| cost > *c) {
            continue;
        }
        let at = (state.0, state.1);
        // A way that only comes from another side is hardly ever worth following.
        let shortest = least.entry(at).or_insert(cost);
        if cost > *shortest + 2.0 * bend {
            continue;
        }
        let left = octile(place(at), to);
        if left < best.0 {
            best = (left, state);
        }
        if left <= 3.0 * step
            && let Some(end) = obstacles.simple(place(at), to, false)
        {
            let mut points = trace(&parents, state);
            points.extend(end.into_iter().skip(1));
            return (points, true);
        }
        looked += 1;
        if looked > obstacles.patience {
            break;
        }
        for (direction, (dx, dy)) in STEPS.iter().enumerate() {
            let turn = match state.2 {
                u8::MAX => 0,
                old => {
                    let by = (direction as i32 - i32::from(old)).rem_euclid(8);
                    by.min(8 - by)
                }
            };
            // Never sharper than a right angle.
            if turn > 2 || !is_free(at, direction) {
                continue;
            }
            let next = (at.0 + dx, at.1 + dy);
            let length = step * f64::from(dx * dx + dy * dy).sqrt();
            let cost = cost + length + bend * f64::from(turn);
            let state_next = (next.0, next.1, direction as u8);
            if costs.get(&state_next).is_none_or(|c| cost < *c - 1e-9) {
                costs.insert(state_next, cost);
                parents.insert(state_next, state);
                open.push(Open {
                    estimate: cost + octile(place(next), to),
                    cost,
                    state: state_next,
                });
            }
        }
    }
    (trace(&parents, best.1), false)
}

/// Leaves out points on straight pieces.
pub(super) fn straighten(points: Vec<At>) -> Vec<At> {
    let mut out: Vec<At> = Vec::new();
    for point in points {
        if out.last().is_some_and(|last| gap(*last, point) < 1e-6) {
            continue;
        }
        if let [.., a, b] = out[..] {
            let cross = (b[0] - a[0]) * (point[1] - b[1]) - (b[1] - a[1]) * (point[0] - b[0]);
            let ahead = (b[0] - a[0]) * (point[0] - b[0]) + (b[1] - a[1]) * (point[1] - b[1]);
            if cross.abs() < 1e-6 * gap(a, b) * gap(b, point) && ahead > 0.0 {
                out.pop();
            }
        }
        out.push(point);
    }
    out
}

/// Replaces stretches of a path by simpler ones wherever nothing is in the way.
pub(super) fn tighten(obstacles: &Obstacles, points: Vec<At>) -> Vec<At> {
    let mut points = straighten(points);
    for _ in 0..4 {
        let before = points.len();
        let mut out = vec![points[0]];
        let mut at = 0;
        while at + 1 < points.len() {
            let from = points[at];
            let mut next = at + 1;
            for further in (at + 2..points.len()).rev() {
                let direct: f64 = octile(from, points[further]);
                let now: f64 = points[at..=further]
                    .windows(2)
                    .map(|p| gap(p[0], p[1]))
                    .sum();
                if direct <= now + 1e-6
                    && let Some(way) = obstacles.simple(from, points[further], false)
                {
                    out.push(way[1]);
                    next = further;
                    break;
                }
            }
            out.push(points[next]);
            at = next;
        }
        points = straighten(out);
        if points.len() >= before {
            break;
        }
    }
    points
}

/// Follows a path up to where it would hit something.
fn stop(obstacles: &Obstacles, points: &[At]) -> (Vec<At>, bool) {
    let mut out = vec![points[0]];
    for side in points.windows(2) {
        let (from, to) = (side[0], side[1]);
        if !obstacles.is_blocked(from, to) {
            out.push(to);
            continue;
        }
        let at = |t: f64| {
            [
                from[0] + t * (to[0] - from[0]),
                from[1] + t * (to[1] - from[1]),
            ]
        };
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..24 {
            let middle = (low + high) / 2.0;
            if obstacles.is_blocked(from, at(middle)) {
                high = middle;
            } else {
                low = middle;
            }
        }
        out.push(at(low));
        return (straighten(out), false);
    }
    (straighten(out), true)
}

pub(super) fn layer_bit(layer: i32) -> u32 {
    match layer {
        1..=32 => 1u32 << (layer - 1),
        _ => 0,
    }
}

pub(super) fn route(
    check: &Check,
    layout: &Layout,
    request: &Request,
    part: impl Fn(u32) -> Option<super::attached::Part>,
) -> Route {
    let mut route = find(check, layout, request);
    let nets = &check.page.nets;
    let named = |name: &String| nets.iter().position(|n| n.name.eq_ignore_ascii_case(name));
    let net = request.net.as_ref().and_then(named).map(|n| n as u32);
    if let (Some(net), Some(own)) = (net, &request.replaces) {
        let piece = |layers: u32, points: &[At], width: f64| {
            let outline = Outline::line(points.to_vec(), width);
            Copper::new(OWN, Some(net), layers, outline, points.to_vec())
        };
        let sides = route.points.windows(2);
        let mut new: Vec<_> = sides
            .map(|s| piece(layer_bit(request.layer), s, request.width))
            .collect();
        if let (Some(via), true, Some(end)) = (request.via, route.via, route.points.last()) {
            new.push(piece(u32::MAX, &[*end], via.diameter));
        }
        route.loops = super::attached::loops(layout, net, new, own, check.is_on_plane(net), part);
    }
    route
}

pub(super) fn via_subject(check: &Check, net: &str) -> Subject {
    Subject {
        kind: "Via",
        ..check.subject_of(net, crate::layers::MULTI)
    }
}

/// Hole clearance is independent of whether the copper belongs to the same net.
/// Use the router's spatial index, which also contains drills extending past pads.
pub(super) fn drill_fits(check: &Check, layout: &Layout, via: &Subject, at: At, hole: f64) -> bool {
    const KIND: &str = "HoleToHoleClearance";
    let reach = check.largest(KIND, "GAP");
    if reach <= 0.0 {
        return true;
    }
    let proposed = Outline::rounded(at, [hole; 2], 0., hole / 2.);
    let mut near = Vec::new();
    layout.index.near(proposed.bounds(), reach, &mut near);
    for i in near {
        let object = layout.pieces[i as usize].object;
        let Some((outline, _)) = check.drill(object) else {
            continue;
        };
        let distance = proposed.distance(&outline, reach);
        if distance >= reach - SLACK {
            continue;
        }
        let own = check.describe(object);
        let rule = check.rule_among(KIND, via, &own);
        if rule
            .and_then(|r| r.length("GAP"))
            .is_some_and(|gap| distance < gap - SLACK)
        {
            return false;
        }
    }
    true
}

fn find(check: &Check, layout: &Layout, request: &Request) -> Route {
    let nets = &check.page.nets;
    let named = |name: &String| nets.iter().position(|n| n.name.eq_ignore_ascii_case(name));
    let net = request.net.as_ref().and_then(named).map(|n| n as u32);
    let own = request.net.as_deref().unwrap_or_default();
    let subject = check.subject_of(own, request.layer);
    let distances = Distances::new(check, subject);
    let obstacles = |only_fixed: bool| Obstacles {
        layout,
        distances: &distances,
        who: OWN,
        net,
        partner: None,
        layer: layer_bit(request.layer),
        width: request.width,
        reach: check.largest_clearance(),
        only_fixed,
        gone: HashSet::new(),
        pushers: Vec::new(),
        patience: PATIENCE,
    };
    let (from, to) = (request.from, request.to);
    let first = request.slanted_first;
    let direct = request.corners.direct(from, to, first);
    let simple = |obstacles: &Obstacles| {
        let is_free = |way: &Vec<At>| way.windows(2).all(|s| !obstacles.is_blocked(s[0], s[1]));
        let ways = [first, !first].map(|w| request.corners.direct(from, to, w));
        ways.into_iter()
            .find(is_free)
            .or_else(|| obstacles.simple(from, to, first))
    };
    let walk = |obstacles: &Obstacles| match simple(obstacles) {
        Some(points) => (straighten(points), true),
        None => {
            let (points, reached) = search(obstacles, from, to);
            (tighten(obstacles, points), reached)
        }
    };
    let ends_with = |points: &[At], pushed: &[Pushed]| {
        let end = points.last().copied().unwrap_or(to);
        let Some(via) = request.via else { return false };
        if request.conflicts == Conflicts::Ignore {
            return true;
        }
        // Tracks were only pushed on the layer of the route.
        let moved: HashSet<u32> = pushed.iter().flat_map(|p| &p.objects).copied().collect();
        let gone = layout.pieces.iter().enumerate();
        let gone = gone.filter(|(_, p)| moved.contains(&p.object));
        let everywhere = Obstacles {
            who: OWN_VIA,
            layer: u32::MAX,
            width: via.diameter,
            gone: gone.map(|(i, _)| i as u32).collect(),
            ..obstacles(false)
        };
        !everywhere.is_blocked(end, end)
            && drill_fits(check, layout, &via_subject(check, own), end, via.hole)
    };
    let (points, reached) = match request.conflicts {
        Conflicts::Ignore => (straighten(direct), true),
        Conflicts::Stop => stop(&obstacles(false), &direct),
        Conflicts::WalkAround => walk(&obstacles(false)),
        Conflicts::Push | Conflicts::HugAndPush => {
            let fixed = obstacles(true);
            let (points, reached) = if request.conflicts == Conflicts::HugAndPush {
                walk(&fixed)
            } else {
                simple(&fixed).map_or_else(|| stop(&fixed, &direct), |way| (straighten(way), true))
            };
            let pushing = Pushing {
                layout,
                distances: &distances,
                layer: layer_bit(request.layer),
                reach: check.largest_clearance(),
            };
            let own = Pusher::new(OWN, net, &points, request.width);
            let end = points.last().copied().unwrap_or(from);
            let mut both = vec![own.clone()];
            both.extend(request.via.map(|via| Pusher {
                who: OWN_VIA,
                net,
                sides: vec![(end, end, via.diameter)],
            }));
            // With room for the via if that is possible.
            let mut pushed = pushing.push(&both, HashSet::new());
            if let Some(pushed) = pushed.take_if(|p| ends_with(&points, p)) {
                return Route {
                    points,
                    reached,
                    via: true,
                    pushed,
                    loops: Vec::new(),
                };
            }
            if let Some(pushed) = pushing.push(&[own], HashSet::new()) {
                return Route {
                    points,
                    reached,
                    via: false,
                    pushed,
                    loops: Vec::new(),
                };
            }
            // There is no room for the others, so this one has to go around them.
            walk(&obstacles(false))
        }
    };
    let via = ends_with(&points, &[]);
    Route {
        points,
        reached,
        via,
        pushed: Vec::new(),
        loops: Vec::new(),
    }
}

/// Moves a track sideways. The lines to replace, or `None` if it can't be moved this way.
pub(super) fn drag(check: &Check, layout: &Layout, dragged: &Dragged) -> Option<Vec<Pushed>> {
    let mut pieces = layout.pieces.iter();
    let piece = pieces.position(|p| p.object == dragged.object)?;
    let distances = Distances::new(check, Subject::default());
    let pushing = Pushing {
        layout,
        distances: &distances,
        layer: layout.pieces[piece].layers,
        reach: check.largest_clearance(),
    };
    let by = [
        dragged.to[0] - dragged.from[0],
        dragged.to[1] - dragged.from[1],
    ];
    pushing.drag(piece as u32, by, dragged.conflicts)
}
