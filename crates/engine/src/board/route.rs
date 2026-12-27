//! Finds a path for a track: in steps of 45 degrees, around everything that is in the way.
//!
//! The usual path has two straight pieces. If something is in the way of both ways to draw it, a
//! search over a fine grid finds a way around, which is then pulled straight again. Whatever comes
//! out has been checked against the real shapes, not against the grid.

use std::cell::RefCell;
use std::collections::{BinaryHeap, HashMap};

use serde::{Deserialize, Serialize};

use super::drc::{Check, SLACK};
use super::rules::Subject;
use crate::copper::{At, Copper, Index, Outline, gap};

/// What to do about things in the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conflicts {
    Ignore,
    /// Ends before the first obstacle.
    Stop,
    #[default]
    WalkAround,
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
    /// Whether the slanted piece comes first.
    #[serde(default)]
    pub slanted_first: bool,
    /// A via to end with, through the whole board.
    #[serde(default)]
    pub via: Option<ViaSize>,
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
    pub via: ViaSize,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Route {
    /// The corners, with both ends. Empty if there is no way at all.
    pub points: Vec<At>,
    /// Whether it gets to the point that was asked for.
    pub reached: bool,
    /// Whether there is room for the via at its end.
    pub via: bool,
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

/// How many places to look at before giving up.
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

/// What a track would run into on one layer.
struct Obstacles<'a> {
    pieces: &'a [Copper],
    index: &'a Index,
    net: Option<u32>,
    layer: u32,
    width: f64,
    /// The largest clearance of any rule.
    reach: f64,
    /// The clearance to each piece, once it was needed.
    clearances: RefCell<HashMap<u32, f64>>,
    clearance: Box<dyn Fn(u32) -> f64 + 'a>,
}

impl Obstacles<'_> {
    fn clearance_to(&self, piece: u32) -> f64 {
        let object = self.pieces[piece as usize].object;
        let known = self.clearances.borrow().get(&object).copied();
        known.unwrap_or_else(|| {
            let clearance = (self.clearance)(object);
            self.clearances.borrow_mut().insert(object, clearance);
            clearance
        })
    }

    /// Whether a straight piece comes too close to something.
    fn is_blocked(&self, from: At, to: At) -> bool {
        let outline = Outline::line(vec![from, to], self.width);
        let own = Copper::new(u32::MAX, self.net, self.layer, outline, Vec::new());
        let mut close = Vec::new();
        self.index.near(own.bounds, self.reach, &mut close);
        close.iter().any(|&i| {
            let piece = &self.pieces[i as usize];
            if piece.layers & self.layer == 0 || self.net.is_some() && piece.net == self.net {
                return false;
            }
            let wanted = self.clearance_to(i);
            let distance = own.distance(piece, wanted);
            distance.is_some_and(|d| d < wanted - SLACK)
        })
    }

    /// The path of two pieces, if nothing is in its way.
    fn simple(&self, from: At, to: At, slanted_first: bool) -> Option<Vec<At>> {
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
fn octile([ax, ay]: At, [bx, by]: At) -> f64 {
    let (dx, dy) = ((ax - bx).abs(), (ay - by).abs());
    dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy)
}

/// Searches for a way around, first in big steps and then in small ones. Gives the best it found,
/// and whether that gets there.
fn search(obstacles: &Obstacles, from: At, to: At) -> (Vec<At>, bool) {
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
        if looked > PATIENCE {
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
fn straighten(points: Vec<At>) -> Vec<At> {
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
fn tighten(obstacles: &Obstacles, points: Vec<At>) -> Vec<At> {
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

pub(super) fn route(check: &Check, pieces: &[Copper], index: &Index, request: &Request) -> Route {
    let nets = &check.page.nets;
    let named = |name: &String| nets.iter().position(|n| n.name.eq_ignore_ascii_case(name));
    let net = request.net.as_ref().and_then(named);
    let layer = match request.layer {
        1..=32 => 1u32 << (request.layer - 1),
        _ => 0,
    };
    let subject = Subject {
        kind: "Track",
        net: request.net.clone().unwrap_or_default(),
        layer: check.layer_name(request.layer),
        ..Subject::default()
    };
    let obstacles = Obstacles {
        pieces,
        index,
        net: net.map(|n| n as u32),
        layer,
        width: request.width,
        reach: check.largest("Clearance", "GAP"),
        clearances: RefCell::new(HashMap::new()),
        clearance: Box::new(move |object| check.clearance_from(&subject, object)),
    };
    let (from, to) = (request.from, request.to);
    let direct = vec![from, corner(from, to, request.slanted_first), to];
    let (points, reached) = match request.conflicts {
        Conflicts::Ignore => (straighten(direct), true),
        Conflicts::Stop => stop(&obstacles, &direct),
        Conflicts::WalkAround => match obstacles.simple(from, to, request.slanted_first) {
            Some(points) => (straighten(points), true),
            None => {
                let (points, reached) = search(&obstacles, from, to);
                (tighten(&obstacles, points), reached)
            }
        },
    };
    let via = request.via.is_some_and(|via| {
        let end = points.last().copied().unwrap_or(to);
        let everywhere = Obstacles {
            layer: u32::MAX,
            width: via.diameter,
            ..obstacles
        };
        request.conflicts == Conflicts::Ignore || !everywhere.is_blocked(end, end)
    });
    Route {
        points,
        reached,
        via,
    }
}
