//! Pushes tracks out of the way of others, and drags them along with what they are connected to.
//!
//! What moves is a line: all tracks between two fixed points, such as pads. A line that comes too
//! close to another is led around it, along an outline at just the distance the rules ask for. It
//! may then push others itself. In the end everything is checked against the real shapes, and
//! if anything is wrong, nothing is pushed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::float::simplify::SimplifyShape;
use serde::Serialize;

use super::drc::Check;
use super::route::{Conflicts, Obstacles, SLACK, octile, search, straighten};
use super::rules::Subject;
use crate::copper::{At, Copper, Index, Outline, between, gap, inside, nearest};
use crate::layers;

/// Stands for what is being routed, which isn't on the board yet.
pub(super) const OWN: u32 = u32::MAX - 1;
/// Stands for the via at its end, which can have other clearances than its track.
pub(super) const OWN_VIA: u32 = u32::MAX - 2;
/// Stands for the edge of the board.
pub(super) const EDGE: u32 = u32::MAX;

/// Closer than this is the same point.
const SAME: f64 = 0.01;
/// How often one line may be moved, and how often lines are moved in all.
const TIMES: usize = 8;
const MOVES: usize = 120;

/// Tracks that were replaced, and the line they became.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Pushed {
    /// The tracks' numbers on the page.
    pub objects: Vec<u32>,
    pub points: Vec<At>,
}

/// What a router may do with a piece of copper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Fixed,
    /// A track that may be pushed.
    Free,
    /// Copper of a polygon, which makes way when it is poured again.
    Poured,
    /// No copper, but a place that tracks, vias or both may not enter.
    Keepout {
        tracks: bool,
        vias: bool,
    },
}

/// The copper of a board, and what is connected to what.
pub(super) struct Layout {
    pub pieces: Vec<Copper>,
    pub roles: Vec<Role>,
    pub index: Index,
    /// For both ends of a free track, the only other track there, if nothing else is.
    links: HashMap<u32, [Option<u32>; 2]>,
}

impl Layout {
    /// `roles` says which tracks may be pushed at all. Those that others branch off from can't.
    pub fn new(pieces: Vec<Copper>, mut roles: Vec<Role>) -> Self {
        let index = Index::new(&pieces);
        let mut links = HashMap::new();
        let mut close = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            let [from, to] = piece.outline.points[..] else {
                if roles[i] == Role::Free {
                    roles[i] = Role::Fixed;
                }
                continue;
            };
            if roles[i] != Role::Free {
                continue;
            }
            if piece.net.is_none() || gap(from, to) < SAME {
                roles[i] = Role::Fixed;
                continue;
            }
            index.near(piece.bounds, SAME, &mut close);
            let mut ends = [Some(None::<u32>); 2];
            for &j in &close {
                let other = &pieces[j as usize];
                let is_connected = other.net == piece.net && other.layers & piece.layers != 0;
                if j as usize == i || !is_connected || roles[j as usize] == Role::Poured {
                    continue;
                }
                let is_line = !other.outline.filled && other.outline.points.len() > 1;
                let mut touches = [false; 2];
                for (end, at) in [from, to].into_iter().enumerate() {
                    touches[end] = if is_line {
                        other.anchors.iter().any(|a| gap(*a, at) < SAME)
                    } else {
                        let point = Outline::line(vec![at], 0.0);
                        other.outline.distance(&point, SAME) <= 0.0
                    };
                    if touches[end] {
                        // Only one other straight track of the same width can go along.
                        let is_alike = is_line
                            && other.outline.points.len() == 2
                            && (other.outline.radius - piece.outline.radius).abs() < 1e-6;
                        ends[end] = match ends[end] {
                            Some(None) if is_alike => Some(Some(j)),
                            _ => None,
                        };
                    }
                }
                // Something that is connected along the way holds a track in place.
                let holds = if is_line {
                    other.anchors.iter().any(|a| {
                        let on = nearest((from, to), *a);
                        gap(on, *a) < SAME && gap(*a, from) >= SAME && gap(*a, to) >= SAME
                    }) || [from, to].iter().any(|at| {
                        // The end of this one is on the middle of the other.
                        let sides = other.outline.points.windows(2);
                        let ends = other.anchors.iter().any(|a| gap(*a, *at) < SAME);
                        !ends
                            && sides
                                .into_iter()
                                .any(|s| gap(nearest((s[0], s[1]), *at), *at) < SAME)
                    })
                } else {
                    let middle = Outline::line(vec![from, to], 0.0);
                    touches == [false; 2] && other.outline.distance(&middle, SAME) <= 0.0
                };
                if holds {
                    roles[i] = Role::Fixed;
                }
            }
            links.insert(i as u32, ends.map(Option::flatten));
        }
        Self {
            pieces,
            roles,
            index,
            links,
        }
    }

    fn is_free(&self, piece: u32) -> bool {
        self.roles[piece as usize] == Role::Free
    }

    /// Everything that moves with a track, and the corners it goes through.
    pub fn chain(&self, piece: u32) -> (Vec<u32>, Vec<At>) {
        let (line, _) = self.line(piece);
        (line.pieces, line.points)
    }

    /// Everything that moves with a track. Also gives which of its sides the track is.
    fn line(&self, piece: u32) -> (Line, usize) {
        let ends = |p: u32| {
            let points = &self.pieces[p as usize].outline.points;
            [points[0], points[1]]
        };
        let [from, to] = ends(piece);
        let mut line = Line {
            pieces: vec![piece],
            points: vec![from, to],
            times: 0,
        };
        let mut side = 0;
        for end in [1, 0] {
            let (mut at, mut current) = (ends(piece)[end], piece);
            let mut leaving = end;
            while let Some(next) = self.links[&current][leaving] {
                let is_new = !line.pieces.contains(&next);
                // Both have to see each other as the only connection.
                let entering = usize::from(gap(ends(next)[0], at) >= SAME);
                let back = self.links.get(&next).and_then(|l| l[entering]);
                if !is_new || !self.is_free(next) || back != Some(current) {
                    break;
                }
                leaving = 1 - entering;
                at = ends(next)[leaving];
                current = next;
                if end == 1 {
                    line.pieces.push(next);
                    line.points.push(at);
                } else {
                    line.pieces.insert(0, next);
                    line.points.insert(0, at);
                    side += 1;
                }
            }
        }
        (line, side)
    }
}

/// Clearances between anything on a board and what is being routed.
pub(super) struct Distances<'a> {
    check: &'a Check<'a>,
    own: Rc<Subject>,
    own_via: Rc<Subject>,
    subjects: RefCell<HashMap<u32, Rc<Subject>>>,
    known: RefCell<HashMap<(u32, u32), f64>>,
}

impl<'a> Distances<'a> {
    pub fn new(check: &'a Check<'a>, own: Subject) -> Self {
        Self {
            check,
            own_via: Rc::new(Subject {
                kind: "Via",
                layer: check.layer_name(layers::MULTI),
                ..own.clone()
            }),
            own: Rc::new(own),
            subjects: RefCell::default(),
            known: RefCell::default(),
        }
    }

    fn subject(&self, who: u32) -> Rc<Subject> {
        if who == OWN {
            return Rc::clone(&self.own);
        }
        if who == OWN_VIA {
            return Rc::clone(&self.own_via);
        }
        let known = self.subjects.borrow().get(&who).cloned();
        known.unwrap_or_else(|| {
            let subject = Rc::new(self.check.describe(who));
            self.subjects.borrow_mut().insert(who, Rc::clone(&subject));
            subject
        })
    }

    pub fn between(&self, a: u32, b: u32) -> f64 {
        let pair = (a.min(b), a.max(b));
        let known = self.known.borrow().get(&pair).copied();
        known.unwrap_or_else(|| {
            let first = self.subject(pair.0);
            let clearance = if pair.1 == EDGE {
                // Which edge it is isn't known here, so the larger distance counts.
                let edges = [false, true].map(|c| self.check.edge_clearance(&first, c));
                edges.into_iter().flatten().fold(f64::MIN, f64::max)
            } else {
                let second = self.subject(pair.1);
                let rule = self.check.rule_among("Clearance", &first, &second);
                rule.and_then(|r| r.clearance(&first, &second))
                    .unwrap_or(0.0)
            };
            self.known.borrow_mut().insert(pair, clearance);
            clearance
        })
    }
}

/// Tracks between two fixed points.
#[derive(Debug, Clone)]
struct Line {
    pieces: Vec<u32>,
    points: Vec<At>,
    times: usize,
}

/// Something others have to make way for.
#[derive(Debug, Clone)]
pub(super) struct Pusher {
    pub who: u32,
    pub net: Option<u32>,
    /// Straight pieces with their widths. A via is one without length.
    pub sides: Vec<(At, At, f64)>,
}

impl Pusher {
    pub fn new(who: u32, net: Option<u32>, points: &[At], width: f64) -> Self {
        let sides = points.windows(2).map(|s| (s[0], s[1], width));
        Self {
            who,
            net,
            sides: sides.collect(),
        }
    }

    /// Whether a line of some width is closer than a clearance.
    fn is_near(&self, points: &[At], width: f64, clearance: f64) -> bool {
        self.sides.iter().any(|(a, b, own)| {
            let wanted = clearance + (own + width) / 2.0 - SLACK;
            points
                .windows(2)
                .any(|s| between((*a, *b), (s[0], s[1])) < wanted)
        })
    }

    /// Outlines around all of it, with eight directions like tracks have.
    fn around(&self, extra: f64) -> Vec<Vec<At>> {
        let rings = self.sides.iter().map(|(a, b, own)| {
            let far = (own / 2.0 + extra) / (std::f64::consts::PI / 8.0).cos();
            let corner = |i: usize| {
                let (sin, cos) = ((i as f64 + 0.5) * std::f64::consts::FRAC_PI_4).sin_cos();
                [far * cos, far * sin]
            };
            // Each corner of the octagon belongs to the end that is further towards the sides next
            // to it, or to both if those disagree.
            let ahead = |i: usize| {
                let (sin, cos) = (i as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
                let by = (b[0] - a[0]) * cos + (b[1] - a[1]) * sin;
                if by.abs() < 1e-9 { 0.0 } else { by }
            };
            let mut ring = Vec::with_capacity(10);
            for i in 0..8 {
                let [x, y] = corner(i);
                let (before, after) = (ahead(i), ahead(i + 1));
                let mut add = |p: &At| ring.push([p[0] + x, p[1] + y]);
                if before > 0.0 || before == 0.0 && after > 0.0 {
                    add(b);
                    if after < 0.0 {
                        add(a);
                    }
                } else {
                    add(a);
                    if before < 0.0 && after > 0.0 {
                        add(b);
                    }
                }
            }
            ring
        });
        let merged = rings.collect::<Vec<_>>().simplify_shape(FillRule::NonZero);
        merged
            .into_iter()
            .filter_map(|area| area.into_iter().next())
            .collect()
    }
}

/// Leads a line around an area. There are two ways for each time it goes through, of which the
/// shorter is taken, or the longer if `other_way`. `None` if it ends inside.
fn led_around(points: &[At], ring: &[At], other_way: bool) -> Option<Vec<At>> {
    if [points.first()?, points.last()?]
        .iter()
        .any(|p| inside(ring, **p))
    {
        return None;
    }
    let sides: Vec<_> = (0..ring.len())
        .map(|i| (ring[i], ring[(i + 1) % ring.len()]))
        .collect();
    let mut out = vec![points[0]];
    let mut entered: Option<At> = None;
    for side in points.windows(2) {
        let (from, to) = (side[0], side[1]);
        let by = [to[0] - from[0], to[1] - from[1]];
        let mut cuts = vec![0.0, 1.0];
        for (a, b) in &sides {
            let along = [b[0] - a[0], b[1] - a[1]];
            let cross = by[0] * along[1] - by[1] * along[0];
            if cross.abs() < 1e-12 {
                continue;
            }
            let start = [a[0] - from[0], a[1] - from[1]];
            let t = (start[0] * along[1] - start[1] * along[0]) / cross;
            let u = (start[0] * by[1] - start[1] * by[0]) / cross;
            if (0.0..=1.0).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
                cuts.push(t);
            }
        }
        cuts.sort_by(f64::total_cmp);
        let at = |t: f64| [from[0] + t * by[0], from[1] + t * by[1]];
        for pair in cuts.windows(2) {
            if (pair[1] - pair[0]) * gap(from, to) < 1e-6 {
                continue;
            }
            let is_in = inside(ring, at((pair[0] + pair[1]) / 2.0));
            match (entered, is_in) {
                (None, true) => {
                    entered = Some(at(pair[0]));
                    out.push(at(pair[0]));
                }
                (Some(start), false) => {
                    out.extend(along_ring(&sides, start, at(pair[0]), other_way));
                    out.push(at(pair[0]));
                    out.push(at(pair[1]));
                    entered = None;
                }
                (None, false) => out.push(at(pair[1])),
                (Some(_), true) => {}
            }
        }
    }
    if let Some(start) = entered {
        let end = *points.last()?;
        out.extend(along_ring(&sides, start, end, other_way));
        out.push(end);
    }
    Some(out)
}

/// The corners of a ring between two points on it.
fn along_ring(sides: &[(At, At)], from: At, to: At, other_way: bool) -> Vec<At> {
    let side_of = |p: At| {
        let far = |i: &usize| gap(nearest(sides[*i], p), p);
        (0..sides.len())
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap_or(0)
    };
    let (start, end) = (side_of(from), side_of(to));
    let is_ahead = start == end && gap(sides[start].0, from) <= gap(sides[start].0, to);
    let count = sides.len();
    let steps = if is_ahead {
        0
    } else {
        (end + count - start - 1) % count + 1
    };
    let forward: Vec<At> = (0..steps).map(|i| sides[(start + i) % count].1).collect();
    let steps = if start == end && !is_ahead {
        0
    } else {
        (start + count - end - 1) % count + 1
    };
    let backward: Vec<At> = (0..steps)
        .map(|i| sides[(start + count - i) % count].0)
        .collect();
    let length = |way: &[At]| {
        let mut at = from;
        let mut sum = 0.0;
        for p in way.iter().chain([&to]) {
            sum += gap(at, *p);
            at = *p;
        }
        sum
    };
    if (length(&forward) <= length(&backward)) != other_way {
        forward
    } else {
        backward
    }
}

/// The pieces of a line that weren't there before.
fn changed(before: &[At], after: &[At]) -> Vec<(At, At)> {
    let was_there = |s: &[At]| {
        before.windows(2).any(|old| {
            let old = (old[0], old[1]);
            s.iter().all(|p| gap(nearest(old, *p), *p) < SAME / 4.0)
        })
    };
    let sides = after.windows(2).filter(|s| !was_there(s));
    sides.map(|s| (s[0], s[1])).collect()
}

pub(super) struct Pushing<'a> {
    pub layout: &'a Layout,
    pub distances: &'a Distances<'a>,
    pub layer: u32,
    pub reach: f64,
}

impl<'a> Pushing<'a> {
    fn net(&self, piece: u32) -> Option<u32> {
        self.layout.pieces[piece as usize].net
    }

    fn who(&self, line: &Line) -> u32 {
        self.layout.pieces[line.pieces[0] as usize].object
    }

    fn width(&self, line: &Line) -> f64 {
        self.layout.pieces[line.pieces[0] as usize].outline.radius * 2.0
    }

    fn pusher(&self, line: &Line) -> Pusher {
        let net = self.net(line.pieces[0]);
        Pusher::new(self.who(line), net, &line.points, self.width(line))
    }

    /// What a line can't go through: everything fixed, and some that push it.
    fn obstacles(&self, line: &Line, pushers: Vec<Pusher>) -> Obstacles<'a> {
        Obstacles {
            layout: self.layout,
            distances: self.distances,
            who: self.who(line),
            net: self.net(line.pieces[0]),
            partner: None,
            layer: self.layer,
            width: self.width(line),
            reach: self.reach,
            only_fixed: true,
            gone: HashSet::new(),
            pushers,
            patience: 1500,
        }
    }

    /// Whether a line is too close to something that pushes.
    fn is_near(&self, pusher: &Pusher, line: &Line) -> bool {
        let clearance = self.distances.between(pusher.who, self.who(line));
        let differs = pusher.net.is_none() || pusher.net != self.net(line.pieces[0]);
        differs && pusher.is_near(&line.points, self.width(line), clearance)
    }

    /// A line's new way around something.
    fn shove(&self, line: &Line, pusher: &Pusher, own: &[Pusher]) -> Option<Vec<At>> {
        let clearance = self.distances.between(pusher.who, self.who(line));
        let obstacles = self.obstacles(line, [std::slice::from_ref(pusher), own].concat());
        // A little more, because the ways are checked again.
        let rings = pusher.around(clearance + self.width(line) / 2.0 + 0.001);
        let is_fine = |points: &[At]| {
            let new = changed(&line.points, points);
            !new.iter().any(|(a, b)| obstacles.is_blocked(*a, *b))
        };
        for other_way in [false, true] {
            let mut points = Some(line.points.clone());
            for ring in &rings {
                points = points.and_then(|p| led_around(&p, ring, other_way));
            }
            if let Some(points) = points.map(straighten).filter(|p| is_fine(p)) {
                return Some(self.eased(&obstacles, &line.points, points));
            }
        }
        // Something fixed is in the way of that too. Look for any way between the parts that can
        // stay.
        let stays = |s: &[At]| !obstacles.is_blocked(s[0], s[1]);
        let sides: Vec<_> = line.points.windows(2).map(stays).collect();
        let first = sides.iter().position(|s| !s)?;
        let last = sides.iter().rposition(|s| !s)? + 1;
        let (from, to) = (line.points[first], line.points[last]);
        let (way, reached) = search(&obstacles, from, to);
        if !reached {
            return None;
        }
        let parts = [&line.points[..first], &way, &line.points[last + 1..]];
        let points = straighten(parts.concat());
        is_fine(&points).then_some(points)
    }

    /// Takes corners out of what is new in a line, where there is room.
    fn eased(&self, obstacles: &Obstacles, before: &[At], mut points: Vec<At>) -> Vec<At> {
        let mut at = 0;
        while at + 3 < points.len() {
            let (from, to) = (points[at], points[at + 3]);
            let is_new = !changed(before, &points[at..=at + 3]).is_empty();
            let now: f64 = points[at..=at + 3]
                .windows(2)
                .map(|s| gap(s[0], s[1]))
                .sum();
            let way = obstacles.simple(from, to, false);
            match way.filter(|_| is_new && octile(from, to) < now - 1e-6) {
                Some(way) => {
                    points.splice(at + 1..at + 3, [way[1]]);
                    points = straighten(points);
                    at = at.saturating_sub(2);
                }
                None => at += 1,
            }
        }
        points
    }

    /// Moves everything that is in the way of `own`. The pieces in `gone` are not there any more.
    /// `None` if there is no room.
    pub fn push(&self, own: &[Pusher], mut gone: HashSet<u32>) -> Option<Vec<Pushed>> {
        let layout = self.layout;
        let mut lines: Vec<Line> = Vec::new();
        let mut before: Vec<Vec<At>> = Vec::new();
        // What pushes: something of `own`, or one of the lines.
        let mut queue: VecDeque<(bool, usize)> = (0..own.len()).map(|i| (true, i)).collect();
        let mut close = Vec::new();
        let mut moves = 0;
        while let Some(next) = queue.pop_front() {
            let pusher = match next {
                (true, i) => own[i].clone(),
                (false, i) => self.pusher(&lines[i]),
            };
            for (a, b, width) in &pusher.sides {
                let outline = Outline::line(vec![*a, *b], *width);
                layout.index.near(outline.bounds(), self.reach, &mut close);
                for &piece in &close {
                    let copper = &layout.pieces[piece as usize];
                    let is_other = copper.layers & self.layer != 0
                        && layout.is_free(piece)
                        && !gone.contains(&piece)
                        && (pusher.net.is_none() || copper.net != pusher.net);
                    if !is_other {
                        continue;
                    }
                    let wanted = self.distances.between(pusher.who, copper.object);
                    let points = &copper.outline.points;
                    let away = between((*a, *b), (points[0], points[1]));
                    if away - width / 2.0 - copper.outline.radius < wanted - SLACK {
                        let (line, _) = layout.line(piece);
                        gone.extend(&line.pieces);
                        before.push(line.points.clone());
                        lines.push(line);
                    }
                }
            }
            for (i, line) in lines.iter_mut().enumerate() {
                if next == (false, i) || !self.is_near(&pusher, line) {
                    continue;
                }
                moves += 1;
                line.times += 1;
                if line.times > TIMES || moves > MOVES {
                    return None;
                }
                line.points = self.shove(line, &pusher, own)?;
                queue.push_back((false, i));
            }
        }
        // Pushing one line can bring it back to another, so look at all of them once more.
        for (i, line) in lines.iter().enumerate() {
            let pusher = self.pusher(line);
            let others = &lines[..i];
            let is_near_own = own.iter().any(|o| self.is_near(o, line));
            if is_near_own || others.iter().any(|o| self.is_near(&pusher, o)) {
                return None;
            }
            let obstacles = Obstacles {
                only_fixed: false,
                gone: gone.clone(),
                ..self.obstacles(line, Vec::new())
            };
            let new = changed(&before[i], &line.points);
            if new.iter().any(|(a, b)| obstacles.is_blocked(*a, *b)) {
                return None;
            }
        }
        let moved = lines
            .into_iter()
            .zip(before)
            .filter(|(line, old)| line.points != *old);
        Some(moved.map(|(line, _)| self.pushed(line)).collect())
    }

    fn pushed(&self, line: Line) -> Pushed {
        let object = |p: &u32| self.layout.pieces[*p as usize].object;
        Pushed {
            objects: line.pieces.iter().map(object).collect(),
            points: line.points,
        }
    }

    /// Moves a track sideways. What it is connected to keeps its directions and gets longer or
    /// shorter. If something is in the way, it goes as far as it can. `None` if the track is held in
    /// place, and nothing if there is no room at all.
    pub fn drag(&self, piece: u32, by: At, conflicts: Conflicts) -> Option<Vec<Pushed>> {
        let layout = self.layout;
        if !layout.is_free(piece) {
            return None;
        }
        let (line, side) = layout.line(piece);
        let (a, b) = (line.points[side], line.points[side + 1]);
        let length = gap(a, b);
        let normal = [(a[1] - b[1]) / length, (b[0] - a[0]) / length];
        let far = by[0] * normal[0] + by[1] * normal[1];
        let gone: HashSet<u32> = line.pieces.iter().copied().collect();
        let attempt = |far: f64| -> Option<Vec<Pushed>> {
            let points = straighten(shifted(&line.points, side, far)?);
            let new = Line {
                points,
                ..line.clone()
            };
            let pushes = matches!(conflicts, Conflicts::Push | Conflicts::HugAndPush);
            let mut others = Vec::new();
            if conflicts != Conflicts::Ignore {
                let obstacles = Obstacles {
                    only_fixed: pushes,
                    ..self.obstacles(&new, Vec::new())
                };
                let sides = changed(&line.points, &new.points);
                if sides.iter().any(|(a, b)| obstacles.is_blocked(*a, *b)) {
                    return None;
                }
            }
            if pushes {
                others = self.push(&[self.pusher(&new)], gone.clone())?;
            }
            others.insert(0, self.pushed(new));
            Some(others)
        };
        if let Some(done) = attempt(far) {
            return Some(done);
        }
        let (mut low, mut high, mut best) = (0.0, far, None);
        for _ in 0..7 {
            let middle = (low + high) / 2.0;
            match attempt(middle) {
                Some(done) => (low, best) = (middle, Some(done)),
                None => high = middle,
            }
        }
        Some(best.unwrap_or_default())
    }
}

/// A line with one of its sides moved by a distance to its left. `None` if there is no room.
fn shifted(points: &[At], side: usize, far: f64) -> Option<Vec<At>> {
    let (a, b) = (points[side], points[side + 1]);
    let length = gap(a, b);
    let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
    let normal = [-along[1], along[0]];
    let dot = |p: At, q: At| p[0] * q[0] + p[1] * q[1];
    // How far a point is from where the side goes.
    let left = |p: At| far - dot([p[0] - a[0], p[1] - a[1]], normal);
    // From the moved side outwards. Slanted connections need room on the side.
    let end = |outward: &[At], inward: f64, slanted: bool| {
        let connect = |k: usize| {
            let (e, h) = (outward[k], left(outward[k]));
            let inset = if slanted { h.abs() * inward } else { 0.0 };
            let corner = [
                e[0] + normal[0] * h + along[0] * inset,
                e[1] + normal[1] * h + along[1] * inset,
            ];
            [&[corner][..], &outward[k..]].concat()
        };
        for k in 0..outward.len() - 1 {
            let (e, c) = (outward[k], outward[k + 1]);
            let (here, there) = (left(e), left(c));
            if (here - there).abs() < 1e-6 * gap(e, c) {
                // It runs alongside, so it stays, and a new piece connects the two.
                return connect(k);
            }
            let t = here / (here - there);
            if t < 1.0 {
                let corner = [e[0] + t * (c[0] - e[0]), e[1] + t * (c[1] - e[1])];
                return [&[corner][..], &outward[k + 1..]].concat();
            }
        }
        connect(outward.len() - 1)
    };
    let backward: Vec<At> = points[..=side].iter().rev().copied().collect();
    [true, false].into_iter().find_map(|slanted| {
        let mut out = end(&backward, 1.0, slanted);
        let ahead = end(&points[side + 1..], -1.0, slanted);
        let (p, q) = (out[0], ahead[0]);
        out.reverse();
        out.extend(ahead);
        (dot([q[0] - p[0], q[1] - p[1]], along) > -1e-9).then_some(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_go_around_the_shorter_way() {
        let square = [[40.0, -10.0], [60.0, -10.0], [60.0, 30.0], [40.0, 30.0]];
        let line = [[0.0, 0.0], [100.0, 0.0]];
        let below = led_around(&line, &square, false).unwrap();
        let below = straighten(below);
        let wanted = [
            [0.0, 0.0],
            [40.0, 0.0],
            [40.0, -10.0],
            [60.0, -10.0],
            [60.0, 0.0],
            [100.0, 0.0],
        ];
        assert_eq!(below, wanted);
        let above = straighten(led_around(&line, &square, true).unwrap());
        assert_eq!(above[2..4], [[40.0, 30.0], [60.0, 30.0]]);
        // One that ends inside can't.
        assert_eq!(led_around(&[[0.0, 0.0], [50.0, 0.0]], &square, false), None);
    }

    #[test]
    fn outlines_keep_the_distance() {
        let sides = vec![
            ([0.0, 0.0], [100.0, 0.0], 10.0),
            ([100.0, 0.0], [150.0, 50.0], 10.0),
        ];
        let pusher = Pusher {
            who: OWN,
            net: None,
            sides,
        };
        let rings = pusher.around(15.0);
        assert_eq!(rings.len(), 1);
        for (i, a) in rings[0].iter().enumerate() {
            let side = (*a, rings[0][(i + 1) % rings[0].len()]);
            let away = pusher.sides.iter().map(|(a, b, _)| between((*a, *b), side));
            let away = away.fold(f64::MAX, f64::min);
            assert!((away - 20.0).abs() < 0.001, "{away} at {side:?}");
            let (dx, dy) = ((side.1[0] - side.0[0]).abs(), (side.1[1] - side.0[1]).abs());
            assert!(dx < 1e-6 || dy < 1e-6 || (dx - dy).abs() < 1e-3, "{side:?}");
        }
    }

    #[test]
    fn neighbours_keep_their_directions() {
        // Up, right and down again, like a bridge.
        let line = [[0.0, 0.0], [0.0, 50.0], [100.0, 50.0], [100.0, 0.0]];
        let higher = shifted(&line, 1, 20.0).unwrap();
        assert_eq!(
            higher,
            [[0.0, 0.0], [0.0, 70.0], [100.0, 70.0], [100.0, 0.0]]
        );
        // A track between two pads bends at both.
        let bent = shifted(&[[0.0, 0.0], [100.0, 0.0]], 0, 20.0).unwrap();
        assert_eq!(bent, [[0.0, 0.0], [20.0, 20.0], [80.0, 20.0], [100.0, 0.0]]);
        // Without room for that, the connections are upright.
        let short = shifted(&[[0.0, 0.0], [30.0, 0.0]], 0, 20.0).unwrap();
        assert_eq!(short, [[0.0, 0.0], [0.0, 20.0], [30.0, 20.0], [30.0, 0.0]]);
    }
}
