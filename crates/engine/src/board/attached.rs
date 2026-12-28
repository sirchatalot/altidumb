//! What tracks are attached to: which ones follow a pad or via that moves, and which ones aren't
//! needed any more after a connection was routed again.

use std::collections::{HashMap, HashSet, VecDeque};

use super::drc::Check;
use super::push::{Distances, Layout, Pushed, Pusher, Role};
use super::route::{Obstacles, corner, search, straighten, tighten};
use super::rules::Subject;
use crate::copper::{At, Copper, Outline, gap};

/// Closer than this is the same point.
const SAME: f64 = 0.01;

/// The way of a track when the end it is attached with goes elsewhere. It leaves its other end in
/// nearly the direction it had.
pub(super) fn bent(stays: At, was: At, goes: At) -> Vec<At> {
    let along = [was[0] - stays[0], was[1] - stays[1]];
    let turn = |slanted_first: bool| {
        let middle = corner(stays, goes, slanted_first);
        let first = if gap(middle, stays) < SAME {
            goes
        } else {
            middle
        };
        let by = [first[0] - stays[0], first[1] - stays[1]];
        let length = (by[0].hypot(by[1]) * along[0].hypot(along[1])).max(1e-9);
        let same = (by[0] * along[0] + by[1] * along[1]) / length;
        (same, vec![stays, middle, goes])
    };
    let (straight, slanted) = (turn(false), turn(true));
    straighten(if slanted.0 > straight.0 {
        slanted.1
    } else {
        straight.1
    })
}

/// How many places to look at for a way around, for one track and for all of them. Every movement of
/// the pointer looks for them again.
const PATIENCE: usize = 400;
const SEARCHES: usize = 24;
/// How many tracks in a row may be replaced by a way around.
const REACH: usize = 4;

/// A track that is attached to something that moves.
struct Attached {
    /// Its position in the layout.
    piece: u32,
    /// Where it is attached, and its other end.
    was: At,
    stays: At,
}

/// Tracks that hold on to things that move, and the lines that replace them. `moved` are the objects
/// that do, and `holds` says which of these tracks hold on to. `can_follow` says it of tracks.
///
/// A track bends in the simplest way. If that would come too close to something, it goes around that,
/// for which some of the tracks after it may be replaced as well. If there is no way, it bends all the
/// same, and the rule check finds that.
pub(super) fn follow(
    check: &Check,
    layout: &Layout,
    moved: &HashSet<u32>,
    holds: impl Fn(u32) -> bool,
    can_follow: impl Fn(u32) -> bool,
    to: &dyn Fn(At) -> At,
) -> Vec<Pushed> {
    let pieces = &layout.pieces;
    let movers: Vec<_> = pieces
        .iter()
        .filter(|p| moved.contains(&p.object))
        .collect();
    let holders: Vec<_> = movers.iter().filter(|p| holds(p.object)).collect();
    let mut lines = Vec::new();
    let mut attached = Vec::new();
    let mut gone: HashSet<u32> = HashSet::new();
    for (i, track) in pieces.iter().enumerate() {
        let [from, end] = track.anchors[..] else {
            continue;
        };
        if track.net.is_none() || moved.contains(&track.object) || !can_follow(track.object) {
            continue;
        }
        let is_held = |at: At| {
            let point = Outline::line(vec![at], 0.0);
            holders.iter().any(|m| {
                let is_same = m.net == track.net && m.layers & track.layers != 0;
                is_same && m.outline.distance(&point, 0.01) <= 0.0
            })
        };
        let (was, stays) = match (is_held(from), is_held(end)) {
            (true, true) => {
                gone.insert(i as u32);
                lines.push((i, vec![track.object], vec![to(from), to(end)]));
                continue;
            }
            (true, false) => (from, end),
            (false, true) => (end, from),
            (false, false) => continue,
        };
        gone.insert(i as u32);
        attached.push(Attached {
            piece: i as u32,
            was,
            stays,
        });
    }
    let is_gone = |p: &&Copper| moved.contains(&p.object);
    let all = pieces.iter().enumerate();
    gone.extend(all.filter(|(_, p)| is_gone(p)).map(|(i, _)| i as u32));

    // What moves is in the way at its new place, on its own layers.
    let mut new: Vec<(u32, Pusher)> = movers
        .iter()
        .map(|m| (m.layers, at_new_place(m, to)))
        .collect();
    for (i, _, points) in &lines {
        let width = 2.0 * pieces[*i].outline.radius;
        let pusher = Pusher::new(pieces[*i].object, pieces[*i].net, points, width);
        new.push((pieces[*i].layers, pusher));
    }
    let distances = Distances::new(check, Subject::default());
    let obstacles = |track: &Copper, gone: &HashSet<u32>, new: &[(u32, Pusher)]| Obstacles {
        layout,
        distances: &distances,
        who: track.object,
        net: track.net,
        partner: None,
        layer: track.layers,
        width: 2.0 * track.outline.radius,
        reach: check.largest_clearance(),
        only_fixed: false,
        gone: gone.clone(),
        pushers: new
            .iter()
            .filter(|(layers, _)| layers & track.layers != 0)
            .map(|(_, pusher)| pusher.clone())
            .collect(),
        patience: PATIENCE,
    };
    let is_free = |obstacles: &Obstacles, points: &[At]| {
        points.windows(2).all(|s| !obstacles.is_blocked(s[0], s[1]))
    };
    // Those that just bend come first, so that the others go around them, too.
    let mut blocked = Vec::new();
    for one in attached {
        let track = &pieces[one.piece as usize];
        let points = bent(one.stays, one.was, to(one.was));
        if is_free(&obstacles(track, &gone, &new), &points) {
            let width = 2.0 * track.outline.radius;
            let pusher = Pusher::new(track.object, track.net, &points, width);
            new.push((track.layers, pusher));
            lines.push((one.piece as usize, vec![track.object], points));
        } else {
            blocked.push((one, points));
        }
    }
    let mut searches = 0;
    for (one, simple) in blocked {
        let track = &pieces[one.piece as usize];
        let obstacles = obstacles(track, &gone, &new);
        let goes = to(one.was);
        let mut found = (vec![one.piece], simple);
        for (replaced, start) in starts(layout, &one, &gone) {
            if searches == SEARCHES {
                break;
            }
            // Nothing leads out of a place that is too close to something itself.
            if obstacles.is_blocked(start, start) {
                continue;
            }
            searches += 1;
            let direct = obstacles.simple(start, goes, false);
            let way = direct.map(straighten).or_else(|| {
                let (points, reached) = search(&obstacles, start, goes);
                reached.then(|| tighten(&obstacles, points))
            });
            if let Some(way) = way {
                found = (replaced, way);
                break;
            }
        }
        let (replaced, points) = found;
        let width = 2.0 * track.outline.radius;
        let pusher = Pusher::new(track.object, track.net, &points, width);
        new.push((track.layers, pusher));
        gone.extend(&replaced);
        let objects = replaced.iter().map(|p| pieces[*p as usize].object);
        lines.push((one.piece as usize, objects.collect(), points));
    }
    lines.sort_by_key(|(i, ..)| *i);
    let lines = lines.into_iter();
    lines
        .map(|(_, objects, points)| Pushed { objects, points })
        .collect()
}

/// Where a way around may start: at the other end of the track, and then further along the tracks that
/// go on from there, with the tracks that it would replace.
fn starts(layout: &Layout, one: &Attached, gone: &HashSet<u32>) -> Vec<(Vec<u32>, At)> {
    let mut found = vec![(vec![one.piece], one.stays)];
    if layout.roles[one.piece as usize] != Role::Free {
        return found;
    }
    let (mut chain, mut points) = layout.chain(one.piece);
    if gap(points[0], one.was) >= SAME {
        chain.reverse();
        points.reverse();
    }
    // The track is at the end of its line, because nothing goes on from what it is attached to.
    if chain[0] != one.piece || gap(points[0], one.was) >= SAME {
        return found;
    }
    for n in 1..chain.len().min(REACH) {
        // Those that move themselves have been dealt with.
        if gone.contains(&chain[n]) {
            break;
        }
        found.push((chain[..=n].to_vec(), points[n + 1]));
    }
    found
}

/// Something that moved, for keeping away from it.
fn at_new_place(piece: &Copper, to: &dyn Fn(At) -> At) -> Pusher {
    let width = 2.0 * piece.outline.radius;
    let points: Vec<At> = piece.outline.points.iter().map(|p| to(*p)).collect();
    let mut pusher = Pusher::new(piece.object, piece.net, &points, width);
    if let [.., last] = points[..]
        && (piece.outline.filled || points.len() == 1)
    {
        pusher.sides.push((last, points[0], width));
    }
    pusher
}

/// The copper of one net, old and new, and what touches what. Poured copper is part of it.
struct Net<'a> {
    layout: &'a Layout,
    /// Positions in the layout, which come before the new pieces.
    old: Vec<u32>,
    new: Vec<Copper>,
    touching: Vec<Vec<usize>>,
}

impl<'a> Net<'a> {
    /// `on_plane` says that everything that goes through the board is connected by an internal plane.
    fn new(layout: &'a Layout, net: u32, new: Vec<Copper>, on_plane: bool) -> Self {
        let is_own = |i: &u32| layout.pieces[*i as usize].net == Some(net);
        let old: Vec<u32> = (0..layout.pieces.len() as u32).filter(is_own).collect();
        let place: HashMap<u32, usize> = old.iter().enumerate().map(|(i, p)| (*p, i)).collect();
        let mut touching = vec![Vec::new(); old.len() + new.len()];
        let mut join = |a: usize, b: usize| {
            touching[a].push(b);
            touching[b].push(a);
        };
        let mut close = Vec::new();
        for (i, &piece) in old.iter().enumerate() {
            let own = &layout.pieces[piece as usize];
            layout.index.near(own.bounds, SAME, &mut close);
            for j in close
                .iter()
                .filter_map(|j| place.get(j))
                .filter(|j| **j < i)
            {
                if own.touches(&layout.pieces[old[*j] as usize]) {
                    join(i, *j);
                }
            }
        }
        for (i, own) in new.iter().enumerate() {
            let at = old.len() + i;
            layout.index.near(own.bounds, SAME, &mut close);
            for j in close.iter().filter_map(|j| place.get(j)) {
                if own.touches(&layout.pieces[old[*j] as usize]) {
                    join(at, *j);
                }
            }
            for (j, other) in new[..i].iter().enumerate() {
                if own.touches(other) {
                    join(at, old.len() + j);
                }
            }
        }
        if on_plane {
            let all = old.iter().map(|p| &layout.pieces[*p as usize]).chain(&new);
            let through = all
                .enumerate()
                .filter(|(_, piece)| piece.layers == u32::MAX);
            let through: Vec<usize> = through.map(|(i, _)| i).collect();
            for &other in through.iter().skip(1) {
                join(through[0], other);
            }
        }
        Self {
            layout,
            old,
            new,
            touching,
        }
    }

    fn piece(&self, i: usize) -> &Copper {
        match self.old.get(i) {
            Some(piece) => &self.layout.pieces[*piece as usize],
            None => &self.new[i - self.old.len()],
        }
    }

    fn is_new(&self, i: usize) -> bool {
        i >= self.old.len()
    }
}

/// Something that goes as a whole: all tracks between two points, or a via.
struct Unit {
    pieces: Vec<usize>,
    /// The pieces that something else is attached to, and where. A via has one place.
    ends: Vec<(usize, At)>,
    is_via: bool,
}

impl Net<'_> {
    /// What else is at an end of a unit.
    fn at_end(&self, unit: &Unit, (piece, at): (usize, At), gone: &HashSet<usize>) -> Vec<usize> {
        let point = Outline::line(vec![at], 0.0);
        let others = self.touching[piece].iter().copied();
        let others = others.filter(|o| !gone.contains(o) && !unit.pieces.contains(o));
        others
            .filter(|o| unit.is_via || self.piece(*o).outline.distance(&point, SAME) <= 0.0)
            .collect()
    }

    /// The groups that what touches a unit falls apart into without it.
    fn groups(&self, unit: &Unit, gone: &HashSet<usize>, with_new: bool) -> Vec<HashSet<usize>> {
        let stays = |i: &usize| {
            (with_new || !self.is_new(*i)) && !gone.contains(i) && !unit.pieces.contains(i)
        };
        let around = unit.pieces.iter().flat_map(|i| &self.touching[*i]);
        let mut groups: Vec<HashSet<usize>> = Vec::new();
        for &first in around.filter(|i| stays(i)) {
            if groups.iter().any(|g| g.contains(&first)) {
                continue;
            }
            let mut queue = VecDeque::from([first]);
            let mut seen = HashSet::from([first]);
            while let Some(i) = queue.pop_front() {
                for next in self.touching[i].iter().filter(|n| stays(n)) {
                    if seen.insert(*next) {
                        queue.push_back(*next);
                    }
                }
            }
            groups.push(seen);
        }
        groups
    }

    /// Whether an end of a unit leads to nothing but things that could go too, and taking it away
    /// cuts nothing apart. `can_go` are all the pieces that could.
    fn is_dead(
        &self,
        unit: &Unit,
        gone: &HashSet<usize>,
        can_go: &HashSet<usize>,
        with_new: bool,
    ) -> bool {
        let mut groups = self.groups(unit, gone, with_new);
        groups.retain(|g| g.iter().any(|i| !can_go.contains(i)));
        let leads_on = |end: &(usize, At)| {
            let others = self.at_end(unit, *end, gone);
            others.iter().any(|o| groups.iter().any(|g| g.contains(o)))
        };
        groups.len() < 2 && !unit.ends.iter().all(leads_on)
    }

    /// Whether a track is inside one pad, via or new track, where it has no use once what it led to
    /// is gone.
    fn is_inside(&self, unit: &Unit, gone: &HashSet<usize>, own: &HashSet<usize>) -> bool {
        let [from, to] = unit.ends[..] else {
            return false;
        };
        let mut led_on = unit.pieces.iter().flat_map(|i| &self.touching[*i]);
        let covers = |i: &usize| {
            let shape = self.piece(*i);
            (shape.anchors.len() == 1 || self.is_new(*i) || own.contains(i))
                && self.at_end(unit, to, gone).contains(i)
        };
        led_on.any(|i| gone.contains(i))
            && self.at_end(unit, from, gone).iter().any(covers)
            && self.groups(unit, gone, true).len() == 1
    }

    /// Whether a unit is a second way between things that are connected without it.
    fn is_spare(&self, unit: &Unit, gone: &HashSet<usize>, with_new: bool) -> bool {
        let counts = |i: &usize| with_new || !self.is_new(*i);
        let leads_on = |end: &(usize, At)| self.at_end(unit, *end, gone).iter().any(counts);
        unit.ends.len() == 2
            && unit.ends.iter().all(leads_on)
            && self.groups(unit, gone, with_new).len() == 1
    }
}

/// What may be taken away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Track,
    Via,
}

/// The objects that aren't needed any more now that there are new tracks: those that went the same
/// way, and what only led to them. `part` says what may go at all, and `own` are the corners of
/// tracks that belong to the new connection though they are there already.
pub(super) fn loops(
    layout: &Layout,
    net: u32,
    new: Vec<Copper>,
    own: &[At],
    on_plane: bool,
    part: impl Fn(u32) -> Option<Part>,
) -> Vec<u32> {
    let net = Net::new(layout, net, new, on_plane);
    let mut units = Vec::new();
    let mut taken: HashSet<usize> = HashSet::new();
    let place: HashMap<u32, usize> = net.old.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    for (i, &piece) in net.old.iter().enumerate() {
        let copper = &layout.pieces[piece as usize];
        match part(copper.object) {
            Some(Part::Via) if !on_plane => units.push(Unit {
                pieces: vec![i],
                ends: vec![(i, copper.outline.middle())],
                is_via: true,
            }),
            Some(Part::Track) if !taken.contains(&i) => {
                // Tracks that others branch off from go alone, if at all.
                let (pieces, points) = match layout.roles[piece as usize] {
                    Role::Free => layout.chain(piece),
                    _ => (vec![piece], copper.anchors.clone()),
                };
                let pieces = pieces.iter().filter_map(|p| place.get(p).copied());
                let pieces: Vec<usize> = pieces.collect();
                taken.extend(&pieces);
                let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
                units.push(Unit {
                    ends: vec![(first, points[0]), (last, points[points.len() - 1])],
                    pieces,
                    is_via: false,
                });
            }
            _ => {}
        }
    }
    let is_own = |unit: &Unit| {
        let anchors = unit.pieces.iter().flat_map(|i| &net.piece(*i).anchors);
        anchors
            .into_iter()
            .any(|a| own.iter().any(|o| gap(*a, *o) < SAME))
    };
    let (own, units): (Vec<Unit>, Vec<Unit>) = units.into_iter().partition(is_own);
    let own: HashSet<usize> = own.into_iter().flat_map(|u| u.pieces).collect();
    let can_go: HashSet<usize> = units.iter().flat_map(|u| u.pieces.clone()).collect();
    let (none, mut gone) = (HashSet::new(), HashSet::new());
    // Loops that were there before are left alone.
    for unit in units.iter().filter(|u| !u.is_via) {
        if net.is_spare(unit, &gone, true) && !net.is_spare(unit, &none, false) {
            gone.extend(&unit.pieces);
        }
    }
    // Then what doesn't lead anywhere any more.
    let mut before = usize::MAX;
    while !gone.is_empty() && gone.len() != before {
        before = gone.len();
        for unit in &units {
            if gone.contains(&unit.pieces[0]) {
                continue;
            }
            let is_dead = net.is_dead(unit, &gone, &can_go, true)
                && !net.is_dead(unit, &none, &can_go, false);
            if is_dead || net.is_inside(unit, &gone, &own) {
                gone.extend(&unit.pieces);
            }
        }
    }
    let mut objects: Vec<u32> = gone.iter().map(|i| net.piece(*i).object).collect();
    objects.sort_unstable();
    objects.dedup();
    objects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_bend_after_what_moves() {
        // Level before, so it stays level at the end that stays.
        assert_eq!(
            bent([0.0, 0.0], [100.0, 0.0], [120.0, 20.0]),
            [[0.0, 0.0], [100.0, 0.0], [120.0, 20.0]]
        );
        // Slanted before.
        assert_eq!(
            bent([0.0, 0.0], [50.0, 50.0], [80.0, 50.0]),
            [[0.0, 0.0], [50.0, 50.0], [80.0, 50.0]]
        );
        // Along its own direction it only gets longer.
        assert_eq!(
            bent([0.0, 0.0], [50.0, 0.0], [80.0, 0.0]),
            [[0.0, 0.0], [80.0, 0.0]]
        );
    }
}
