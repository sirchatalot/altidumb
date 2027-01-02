//! Where things on a sheet connect, for keeping wires attached and for the dots where they meet.

use std::collections::{BTreeSet, HashMap};

use altium_io::Params;

use super::held::{self, Held};
use super::{Sheet, around, is_automatic_junction, kind};
use crate::handles::At;
use crate::symbol::{Item, Motion, TextPin, fields};

/// The distance between places for sheet entries.
pub(super) const ENTRY_STEP: i32 = 1_000_000;
/// Positions with a fraction can be off by a rounding step.
pub(super) const SLACK: i32 = 1_000;
/// Spatial hash cell size (10 mil); must be strictly larger than `SLACK` so `near` only checks 3×3 cells.
const CELL: i32 = 100_000;

#[derive(Clone, Copy)]
pub(super) struct Box2d {
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
}

impl Box2d {
    pub fn of(points: &[At]) -> Self {
        let mut b = Self {
            min_x: i32::MAX,
            min_y: i32::MAX,
            max_x: i32::MIN,
            max_y: i32::MIN,
        };
        for &(x, y) in points {
            b.min_x = b.min_x.min(x);
            b.min_y = b.min_y.min(y);
            b.max_x = b.max_x.max(x);
            b.max_y = b.max_y.max(y);
        }
        b
    }

    pub fn contains(self, at: At) -> bool {
        at.0 >= self.min_x.saturating_sub(SLACK)
            && at.0 <= self.max_x.saturating_add(SLACK)
            && at.1 >= self.min_y.saturating_sub(SLACK)
            && at.1 <= self.max_y.saturating_add(SLACK)
    }

    fn overlaps(self, other: Self) -> bool {
        self.min_x.saturating_sub(SLACK) <= other.max_x
            && self.max_x.saturating_add(SLACK) >= other.min_x
            && self.min_y.saturating_sub(SLACK) <= other.max_y
            && self.max_y.saturating_add(SLACK) >= other.min_y
    }
}

fn cell(at: At) -> (i32, i32) {
    (at.0.div_euclid(CELL), at.1.div_euclid(CELL))
}

struct PointGrid {
    cells: HashMap<(i32, i32), Vec<(At, usize)>>,
}

impl PointGrid {
    fn new(points: impl Iterator<Item = (At, usize)>) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<(At, usize)>> = HashMap::new();
        for (at, id) in points {
            cells.entry(cell(at)).or_default().push((at, id));
        }
        Self { cells }
    }

    fn near_ids(&self, at: At) -> impl Iterator<Item = usize> + '_ {
        let (cx, cy) = cell(at);
        (-1..=1).flat_map(move |dx| {
            (-1..=1).flat_map(move |dy| {
                self.cells
                    .get(&(cx + dx, cy + dy))
                    .into_iter()
                    .flatten()
                    .filter(move |(p, _)| near(*p, at))
                    .map(|(_, id)| *id)
            })
        })
    }

    fn has_near(&self, at: At) -> bool {
        self.near_ids(at).next().is_some()
    }
}

pub(super) fn near(a: At, b: At) -> bool {
    a.0.abs_diff(b.0) <= SLACK as u32 && a.1.abs_diff(b.1) <= SLACK as u32
}

/// Whether something only tells about the wire it is on, such as its name. Pins and the like are what wires are for.
pub(super) fn is_mark(kind: i32) -> bool {
    matches!(kind, kind::NET_LABEL | kind::NO_ERC | kind::PARAMETER_SET)
}

/// Whether a point is on a line, away from its ends.
pub(super) fn inside(at: At, from: At, to: At) -> bool {
    let apart = |a: i32, b: i32| f64::from(a) - f64::from(b);
    let (dx, dy) = (apart(to.0, from.0), apart(to.1, from.1));
    let (px, py) = (apart(at.0, from.0), apart(at.1, from.1));
    let length = dx.hypot(dy).max(1.0);
    let along = (px * dx + py * dy) / length;
    let away = (dx * py - dy * px).abs() / length;
    away <= f64::from(SLACK) && along > f64::from(SLACK) && along < length - f64::from(SLACK)
}

pub(super) fn entry_point(symbol: &Params, entry: &Params) -> Option<At> {
    let of = |key: &str| fields::length(symbol, key);
    let (x, y) = (of("Location.X"), of("Location.Y"));
    let steps = fields::int(entry, "DistanceFromTop").checked_mul(ENTRY_STEP)?;
    let along = steps.checked_add(fields::int(entry, "DistanceFromTop_Frac1"))?;
    Some(match fields::int(entry, "Side") {
        1 => (x + of("XSize"), y - along),
        2 => (x + along, y),
        3 => (x + along, y - of("YSize")),
        _ => (x, y - along),
    })
}

/// The points of a wire or bus.
pub(super) fn path(params: &Params) -> Vec<At> {
    let at = |key: String| fields::length(params, &key);
    let count = fields::count(params, "LocationCount");
    (1..=count)
        .map(|i| (at(format!("X{i}")), at(format!("Y{i}"))))
        .collect()
}

/// What has to follow when something moves.
#[derive(Clone, Default)]
pub(crate) struct Ties {
    /// Wires by record, and for each end whether it follows and how.
    wires: Vec<(usize, End, End)>,
    /// Wires that nothing else is on, so that they can move as a whole.
    free: BTreeSet<usize>,
    /// Wires that are moved themselves. Others keep away from where they go.
    carried: BTreeSet<usize>,
    gaps: Vec<Gap>,
    marks: Vec<Mark>,
    /// Wires that are moved themselves, and are attached to something that stays.
    held: Vec<Held>,
    /// What was connected before, so that new routes don't connect anything else.
    nets: Nets,
    /// What the spots of these nets are.
    roles: Vec<Role>,
    /// The same with labels that make room, for where there is no way without changing a net.
    looser: Option<Box<Ties>>,
}

/// A net label or marker that is dragged with what it is about.
#[derive(Clone)]
pub(super) struct Mark {
    pub record: usize,
    pub at: At,
    /// The wires that it is on.
    pub wires: Vec<usize>,
    pub way: MarkWay,
}

/// Why a net label or marker moves in a drag.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MarkWay {
    /// It is moved itself.
    Moves,
    /// It is on a wire that is moved.
    Along,
    /// It is on a pin that is moved, without a wire.
    Pinned,
    /// It is on a wire that gets another shape, and makes room for that.
    Slides,
}

/// What something is that connects at one place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A pin, a port and the like, or a label that stays.
    Firm,
    /// A label or marker that moves, which is put in its place last.
    Mark,
    Dot,
    /// A dot that follows from the wires, and is worked out again after this.
    AutomaticDot,
}

/// A place where something that moves touches something that doesn't, without a wire end that would follow it.
#[derive(Clone)]
struct Gap {
    at: At,
    /// The wires that go through it.
    wires: Vec<usize>,
    /// Whether a pin, a port or the like stays there.
    is_fixed: bool,
    /// Whether only net labels and markers move away.
    is_marked: bool,
}

/// What is connected on a sheet, by position alone.
#[derive(Clone, Default)]
pub(super) struct Nets {
    /// Wires by record, with their points, bounding box, and a number for their net.
    pub wires: Vec<(usize, Vec<At>, Box2d, usize)>,
    /// Pins, ports and so on, their net, and whether they move.
    pub spots: Vec<(At, usize, bool)>,
}

/// Whether a wire touches a point.
pub(super) fn on(wire: &[At], at: At) -> bool {
    wire.iter().any(|p| near(*p, at)) || wire.windows(2).any(|l| inside(at, l[0], l[1]))
}

pub(super) fn ends(wire: &[At]) -> [At; 2] {
    [wire[0], wire[wire.len() - 1]]
}

pub(super) fn away(a: At, b: At) -> u64 {
    u64::from(a.0.abs_diff(b.0)) + u64::from(a.1.abs_diff(b.1))
}

/// The place on a line that is nearest to a point. On a slanted one it is an end, because others are rarely exact.
pub(super) fn nearest(line: &[At], to: At) -> At {
    let (a, b) = (line[0], line[1]);
    if a.0 != b.0 && a.1 != b.1 {
        return if away(a, to) <= away(b, to) { a } else { b };
    }
    let within = |v: i32, a: i32, b: i32| v.clamp(a.min(b), a.max(b));
    (within(to.0, a.0, b.0), within(to.1, a.1, b.1))
}

impl Nets {
    pub fn of(wires: &[(usize, Vec<At>)], spots: &[(At, bool)]) -> Self {
        // Wires first, then spots. Each net goes by its lowest member.
        let mut root: Vec<usize> = (0..wires.len() + spots.len()).collect();
        fn find(root: &mut [usize], mut i: usize) -> usize {
            while root[i] != i {
                root[i] = root[root[i]];
                i = root[i];
            }
            i
        }
        let mut join = |a: usize, b: usize| {
            let (a, b) = (find(&mut root, a), find(&mut root, b));
            root[a.max(b)] = a.min(b);
        };
        let boxes: Vec<Box2d> = wires.iter().map(|(_, w)| Box2d::of(w)).collect();
        let mut spot_grid = PointGrid::new(spots.iter().enumerate().map(|(i, (at, _))| (*at, i)));
        let _ = &mut spot_grid;
        for (i, (a, _)) in spots.iter().enumerate() {
            for j in spot_grid.near_ids(*a) {
                if j < i {
                    join(wires.len() + i, wires.len() + j);
                }
            }
        }
        for (i, (_, wire)) in wires.iter().enumerate() {
            let bbox = boxes[i];
            for (j, (_, other)) in wires.iter().enumerate() {
                if j == i || !bbox.overlaps(boxes[j]) {
                    continue;
                }
                if ends(other)
                    .iter()
                    .any(|end| bbox.contains(*end) && on(wire, *end))
                {
                    join(i, j);
                }
            }
            for (j, (spot, _)) in spots.iter().enumerate() {
                if bbox.contains(*spot) && on(wire, *spot) {
                    join(i, wires.len() + j);
                }
            }
        }
        let numbers: Vec<_> = (0..root.len()).map(|i| find(&mut root, i)).collect();
        let (of_wires, of_spots) = numbers.split_at(wires.len());
        let wires = wires.iter().zip(boxes).zip(of_wires);
        let spots = spots.iter().zip(of_spots);
        Self {
            wires: wires
                .map(|(((r, w), bbox), n)| (*r, w.clone(), bbox, *n))
                .collect(),
            spots: spots.map(|((at, moves), n)| (*at, *n, *moves)).collect(),
        }
    }

    /// Lets the corners of wires go along with the lines that move, all at once, so that wires get back their shape when
    /// a part is dragged back. One after the other, they would be in each other's way. `changing` are wires with their
    /// place, their points, how their ends move, and whether they are done.
    fn slide_corners(
        &mut self,
        changing: &mut [(usize, Vec<At>, End, End, bool)],
        moved: &impl Fn(At) -> At,
    ) {
        // The place among those that change, and the shape until its route is known.
        let mut slid = Vec::new();
        for (i, (place, points, first, last, is_done)) in changing.iter().enumerate() {
            if *is_done {
                continue;
            }
            let how = [*first, *last];
            let path = self.straight(*place, points, how, moved);
            if let Some(path) = path.or_else(|| self.slid(*place, points, how, moved)) {
                let before = self.set_path(*place, path);
                slid.push((i, *place, before));
            }
        }
        // Those that don't fit go back to where they were, which can make others fit no more.
        loop {
            let fits = |(_, place, _): &(usize, usize, Vec<At>)| {
                let (_, path, _, net) = &self.wires[*place];
                self.choose(*net, vec![path.clone()]).is_some()
            };
            let (fit, others): (Vec<_>, Vec<_>) = slid.into_iter().partition(fits);
            slid = fit;
            if others.is_empty() {
                break;
            }
            for (_, place, before) in others {
                self.set_path(place, before);
            }
        }
        for (i, ..) in slid {
            changing[i].4 = true;
        }
    }

    fn set_path(&mut self, place: usize, path: Vec<At>) -> Vec<At> {
        let wire = &mut self.wires[place];
        wire.2 = Box2d::of(&path);
        std::mem::replace(&mut wire.1, path)
    }

    /// Whether something of its own net is attached to a wire at a place where the `path` isn't any more. What moves with
    /// the wire doesn't count.
    fn leaves(&self, place: usize, old: &[At], path: &[At], moved: &impl Fn(At) -> At) -> bool {
        let net = self.wires[place].3;
        let wires = self.wires.iter().enumerate();
        let wires = wires.filter(|(i, (.., own))| *i != place && *own == net);
        let tips = wires.flat_map(|(_, (_, wire, ..))| wire.iter().copied());
        let spots = self.spots.iter().filter(|(_, own, _)| *own == net);
        let mut all = tips.chain(spots.map(|(at, ..)| *at));
        let goes = |at: At| ends(old).iter().any(|end| near(moved(*end), at));
        all.any(|at| on(old, at) && !on(path, at) && !goes(at))
    }

    /// A straight line instead of a wire with corners, if its ends get level with each other and weren't before. Someone
    /// who drew a detour between two places wanted that.
    fn straight(
        &self,
        place: usize,
        points: &[At],
        how: [End; 2],
        moved: &impl Fn(At) -> At,
    ) -> Option<Vec<At>> {
        let [first, last] = ends(points);
        let is_level = |a: At, b: At| a != b && (a.0 == b.0 || a.1 == b.1);
        let goes = |at: At, end: End| if end == End::Stays { at } else { moved(at) };
        let path = vec![goes(first, how[0]), goes(last, how[1])];
        let counts = points.len() > 2 && !is_level(first, last) && is_level(path[0], path[1]);
        (counts && !self.leaves(place, points, &path, moved)).then_some(path)
    }

    /// A wire whose moving ends take their lines along, up to the next corner. `None` if it has no such corner, or if
    /// something is attached to what would go away.
    fn slid(
        &self,
        place: usize,
        points: &[At],
        how: [End; 2],
        moved: &impl Fn(At) -> At,
    ) -> Option<Vec<At>> {
        let mut path = points.to_vec();
        for end in how {
            if end != End::Stays {
                let [from, next, after, ..] = path[..] else {
                    return None;
                };
                let to = moved(from);
                let corner = if end != End::Moves {
                    return None;
                } else if from.1 == next.1 && next.0 == after.0 {
                    (next.0, to.1)
                } else if from.0 == next.0 && next.1 == after.1 {
                    (to.0, next.1)
                } else {
                    return None;
                };
                if self.leaves(place, &[next, after], &[corner, after], moved) {
                    return None;
                }
                (path[0], path[1]) = (to, corner);
            }
            path.reverse();
        }
        let path = simplify(path);
        (path[0] != path[path.len() - 1]).then_some(path)
    }

    /// Whether those that were on a net still are, and nothing else is, now that wires and spots have moved. A single
    /// thing that wasn't connected, such as a free pin, may be.
    fn are_kept(&self, roles: &[Role], carried: &BTreeSet<usize>) -> bool {
        let wires: Vec<_> = self
            .wires
            .iter()
            .map(|(r, w, ..)| (*r, w.clone()))
            .collect();
        let spots = self.spots.iter().zip(roles);
        let spots = spots.filter(|(_, role)| matches!(role, Role::Firm | Role::Dot));
        let spots: Vec<_> = spots.collect();
        let places: Vec<_> = spots
            .iter()
            .map(|((at, _, moves), _)| (*at, *moves))
            .collect();
        let now = Self::of(&wires, &places);
        // By the number of the net before: whether some of it moves, whether some stays, how much there is, and the
        // nets that it is on now.
        let mut about: HashMap<usize, (bool, bool, usize, BTreeSet<usize>)> = HashMap::new();
        for ((record, .., net), (.., after)) in self.wires.iter().zip(&now.wires) {
            let own = about.entry(*net).or_default();
            own.3.insert(*after);
            if *record != usize::MAX {
                let moves = carried.contains(record);
                (own.0, own.1, own.2) = (own.0 || moves, own.1 || !moves, own.2 + 1);
            }
        }
        for (((_, net, moves), role), (_, after, _)) in spots.iter().zip(&now.spots) {
            if *role == &Role::Firm {
                let own = about.entry(*net).or_default();
                own.3.insert(*after);
                (own.0, own.1, own.2) = (own.0 || *moves, own.1 || !*moves, own.2 + 1);
            }
        }
        let mut users: HashMap<usize, usize> = HashMap::new();
        for (.., after) in about.values().filter(|own| own.2 > 1) {
            for net in after {
                *users.entry(*net).or_default() += 1;
            }
        }
        let mut held = about.values().filter(|own| own.0 && own.1);
        held.all(|(.., after)| after.len() == 1 && after.iter().all(|net| users[net] == 1))
    }

    /// Whether a wire of another net is at a place.
    fn has_other(&self, net: usize, at: At) -> bool {
        let mut others = self.wires.iter().filter(|(.., own)| *own != net);
        others.any(|(_, wire, bbox, _)| bbox.contains(at) && on(wire, at))
    }

    /// Where a new wire can lead to, the best place first, if something that moved isn't connected any more to all it
    /// was on: back to its old place, if that is still there, or to the nearest one on a wire that goes another way now.
    fn goals(&self, net: usize, gap: &Gap, to: At) -> Vec<At> {
        // Only through its own net. Through another one it would be connected by mistake.
        let wires = self.wires.iter().filter(|(.., own)| *own == net);
        let wires: Vec<_> = wires.map(|(r, wire, ..)| (*r, wire.clone())).collect();
        let spots = self.spots.iter().filter(|(_, own, _)| *own == net);
        let spots: Vec<_> = spots.map(|(at, _, moves)| (*at, *moves)).collect();
        let now = Self::of(&wires, &spots);
        let net_of = |wanted: At, moving: bool| {
            let mut spots = now.spots.iter();
            let spot = spots.find(|(at, _, moves)| *moves == moving && near(*at, wanted));
            spot.map(|(_, net, _)| *net)
        };
        let own = net_of(to, true);
        let lost = now.wires.iter();
        let lost = lost.filter(|(r, .., net)| gap.wires.contains(r) && Some(*net) != own);
        let lost: Vec<_> = lost.map(|(_, wire, ..)| wire).collect();
        let lines = lost.iter().flat_map(|wire| wire.windows(2));
        let mut goals: Vec<_> = lines.map(|line| nearest(line, to)).collect();
        goals.sort_by_key(|goal| away(*goal, to));
        let is_left = gap.is_fixed && net_of(gap.at, false) != own;
        if is_left || lost.iter().any(|wire| on(wire, gap.at)) {
            goals.insert(0, gap.at);
        }
        goals
    }

    /// Where a label or marker goes that belongs to some wires of a net. That is where the drag takes it, unless it would
    /// be off its net there, or on another one. Then it is the nearest place on its wires.
    fn place_for_mark(&self, net: usize, wires: &[usize], to: At) -> Option<At> {
        let is_free = |at: At| {
            let mut spots = self.spots.iter().filter(|(_, own, _)| *own != net);
            !self.has_other(net, at) && !spots.any(|(spot, ..)| near(*spot, at))
        };
        let mut own = self.wires.iter().filter(|(.., own)| *own == net);
        if own.any(|(_, wire, bbox, _)| bbox.contains(to) && on(wire, to)) && is_free(to) {
            return Some(to);
        }
        let own = self
            .wires
            .iter()
            .filter(|(record, wire, ..)| wires.contains(record) && !wire.is_empty());
        let mut places = Vec::new();
        for line in own.flat_map(|(_, wire, ..)| wire.windows(2)) {
            let best = nearest(line, to);
            places.push(best);
            // Others along the line, on the grid that the best one is on.
            for end in [line[0], line[1]] {
                let (x, y) = (end.0 - best.0, end.1 - best.1);
                let steps = (x.abs().max(y.abs()) / (ENTRY_STEP / 2)).min(100);
                if x == 0 || y == 0 {
                    let by = |n: i32, way: i32| n * way.signum() * (ENTRY_STEP / 2);
                    places.extend((1..=steps).map(|n| (best.0 + by(n, x), best.1 + by(n, y))));
                }
                places.push(end);
            }
        }
        places.sort_by_key(|at| away(*at, to));
        places.into_iter().find(|at| is_free(*at))
    }

    /// The first route that connects to nothing of another net. Crossing others is fine, but a corner on another wire
    /// isn't, nor is one of its corners on the route: an automatic dot goes there, which connects the two.
    pub fn choose(&self, net: usize, routes: Vec<Vec<At>>) -> Option<Vec<At>> {
        // What is at either end is there whatever the route: where the user put a pin, and what
        // the rest of the wire was connected to before.
        let new =
            |route: &[At], at: At| on(route, at) && !ends(route).iter().any(|end| near(*end, at));
        routes.into_iter().find(|route| {
            let rbox = Box2d::of(route);
            let mut spots = self.spots.iter().filter(|(_, n, _)| *n != net);
            if spots.any(|(at, ..)| rbox.contains(*at) && new(route, *at)) {
                return false;
            }
            let corners = &route[1..route.len() - 1];
            let others = self
                .wires
                .iter()
                .filter(|(_, wire, wbox, n)| *n != net && !wire.is_empty() && rbox.overlaps(*wbox));
            !others.into_iter().any(|(_, wire, wbox, _)| {
                let on_route = |at: &At| rbox.contains(*at) && new(route, *at);
                let on_wire = |at: &At| wbox.contains(*at) && on(wire, *at);
                wire.iter().any(on_route) || corners.iter().any(on_wire)
            })
        })
    }
}

impl Nets {
    /// A route for a wire of a net, if there is one: the first of those that are asked for, or with [`Way::Around`] any.
    pub fn route(
        &self,
        net: usize,
        from: At,
        to: At,
        way: Way,
        routes: Vec<Vec<At>>,
    ) -> Option<Vec<At>> {
        self.choose(net, routes).or_else(|| {
            if !matches!(way, Way::Around) {
                return None;
            }
            let spots = self.spots.iter().filter(|(_, own, _)| *own != net);
            let wires = self
                .wires
                .iter()
                .filter(|(_, wire, _, own)| *own != net && !wire.is_empty());
            around::way(
                from,
                to,
                &around::Obstacles {
                    spots: spots.map(|(at, ..)| *at).collect(),
                    wires: wires.map(|(_, wire, ..)| &wire[..]).collect(),
                },
            )
        })
    }
}

/// How the wires of a part get around each other when it is dragged.
#[derive(Clone, Copy)]
pub(super) enum Way {
    /// Around corners, with steps this far apart.
    Steps(i32),
    /// Whatever else gets there without connecting to anything.
    Around,
    /// Straight there, which always fits between other wires that do the same.
    Slanted,
}

/// In order of preference. Wires are usually on the 100 mil grid.
pub(super) const WAYS: [Way; 6] = [
    Way::Steps(ENTRY_STEP),
    Way::Steps(ENTRY_STEP / 2),
    Way::Steps(ENTRY_STEP / 10),
    Way::Steps(ENTRY_STEP / 20),
    Way::Around,
    Way::Slanted,
];

/// Simple routes from one place to another.
pub(super) fn routes(from: At, to: At, way: Way) -> Vec<Vec<At>> {
    let straight = vec![from, to];
    let step = match way {
        Way::Steps(step) => step,
        Way::Around => ENTRY_STEP,
        Way::Slanted => return vec![straight],
    };
    if from == to {
        return vec![straight];
    }
    if from.0 == to.0 || from.1 == to.1 {
        // Something can be on the line between them, such as the next pin of the same part.
        let aside = (1..=10).flat_map(|n| [n * step, -n * step]).map(|by| {
            let beside = |at: At| match from.0 == to.0 {
                true => (at.0 + by, at.1),
                false => (at.0, at.1 + by),
            };
            vec![from, beside(from), beside(to), to]
        });
        return std::iter::once(straight).chain(aside).collect();
    }
    let mut all = vec![
        vec![from, (from.0, to.1), to],
        vec![from, (to.0, from.1), to],
    ];
    // Starting next to where the wire comes from.
    let steps = |a: i32, b: i32| {
        let sign = (b - a).signum();
        let count = (b - a).abs() / step;
        (1..=count.min(100)).map(move |n| a + sign * n * step)
    };
    let across = steps(from.0, to.0).filter(|x| *x != to.0);
    all.extend(across.map(|x| vec![from, (x, from.1), (x, to.1), to]));
    let up = steps(from.1, to.1).filter(|y| *y != to.1);
    all.extend(up.map(|y| vec![from, (from.0, y), (to.0, y), to]));
    all
}

impl Ties {
    /// What changes beside what is moved, and the wires that change their shape although they are moved.
    pub fn records(&self) -> Vec<usize> {
        let mut records: Vec<_> = self.wires.iter().map(|(record, ..)| *record).collect();
        records.extend(self.held.iter().flat_map(Held::records));
        let marks = self.marks.iter();
        let marks = marks.filter(|mark| mark.way != MarkWay::Moves);
        records.extend(marks.map(|mark| mark.record));
        records.extend(self.looser.iter().flat_map(|ties| ties.records()));
        records.sort_unstable();
        records.dedup();
        records
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Stays,
    /// Nothing else is on the line up to the next corner, so it can move as well.
    Moves,
    /// Something else is, first at this place. The line stays from there on.
    Extends(At),
}

/// The records of a sheet taken apart once, for looking through all of them.
pub(super) struct View {
    pub records: Vec<Params>,
    pub kinds: Vec<i32>,
    pub owners: Vec<Option<usize>>,
}

impl View {
    pub fn of(sheet: &Sheet) -> Self {
        let empty = || Params::parse(b"");
        let records: Vec<_> = sheet
            .items
            .iter()
            .map(|i| i.params().unwrap_or_else(empty))
            .collect();
        let owner = |p: &Params| p.get("OwnerIndex")?.trim().parse().ok();
        Self {
            kinds: records.iter().map(|p| fields::int(p, "RECORD")).collect(),
            owners: records.iter().map(owner).collect(),
            records,
        }
    }

    /// Where the things that a record owns connect to wires. For parts, only what is shown.
    pub fn hot_spots(&self, record: usize) -> Vec<At> {
        let params = &self.records[record];
        let at = || {
            (
                fields::length(params, "Location.X"),
                fields::length(params, "Location.Y"),
            )
        };
        let owned = |kind: i32| {
            let later = record + 1..self.records.len();
            let group = later.take_while(|&i| self.owners[i].is_some_and(|o| o >= record));
            group
                .filter(move |&i| self.kinds[i] == kind && self.owners[i] == Some(record))
                .map(|i| &self.records[i])
        };
        match self.kinds[record] {
            kind::COMPONENT => {
                let part = fields::int(params, "CurrentPartId");
                let mode = fields::int(params, "DisplayMode");
                let shown = |p: &&Params| {
                    let own = fields::int(p, "OwnerPartId");
                    (own <= 0 || own == part) && fields::int(p, "OwnerPartDisplayMode") == mode
                };
                let pins = owned(kind::PIN).filter(shown);
                pins.map(|p| TextPin::read(p).end()).collect()
            }
            kind::SHEET_SYMBOL => owned(kind::SHEET_ENTRY)
                .filter_map(|p| entry_point(params, p))
                .collect(),
            kind::SHEET_ENTRY => self.owners[record]
                .and_then(|o| entry_point(&self.records[o], params))
                .into_iter()
                .collect(),
            kind::POWER | kind::NET_LABEL | kind::NO_ERC | kind::PARAMETER_SET => vec![at()],
            kind::PORT => {
                let (x, y) = at();
                let width = fields::length(params, "Width");
                let far = if fields::int(params, "Style") >= 4 {
                    (x, y + width)
                } else {
                    (x + width, y)
                };
                vec![(x, y), far]
            }
            _ => Vec::new(),
        }
    }

    pub fn wires(&self) -> Vec<(usize, Vec<At>)> {
        let wires = (0..self.records.len()).filter(|&i| self.kinds[i] == kind::WIRE);
        wires.map(|i| (i, path(&self.records[i]))).collect()
    }
}

/// The parts of a new wire that connect something, as *Optimize Wires & Buses* keeps them (#57).
///
/// What lies on another wire is left out, and so is a way from a wire back to the same wire, unless
/// something else is connected to it.
pub(crate) fn useful_wires(sheet: &Sheet, points: &[At]) -> Vec<Vec<At>> {
    let view = View::of(sheet);
    let mut pieces = trim_wire_overlaps(&view, points);
    pieces.retain(|piece| !is_idle_loop(&view, piece));
    pieces
}

/// Whether a wire only goes from one wire back to the same one.
fn is_idle_loop(view: &View, piece: &[At]) -> bool {
    let wires = view.wires();
    let [from, to] = ends(piece);
    let mut hosts = wires.iter().filter(|(_, w)| on(w, from) && on(w, to));
    let Some((host, own)) = hosts.next() else {
        return false;
    };
    let is_new = |at: At| on(piece, at) && !on(own, at);
    let meets_wire = wires.iter().filter(|(i, _)| i != host).any(|(_, other)| {
        other.iter().any(|at| is_new(*at)) || piece.iter().any(|at| is_new(*at) && on(other, *at))
    });
    let meets_other = (0..view.records.len()).any(|i| {
        let record = &view.records[i];
        let at = |x, y| (fields::length(record, x), fields::length(record, y));
        match view.kinds[i] {
            kind::JUNCTION => is_new(at("Location.X", "Location.Y")),
            kind::BUS_ENTRY => {
                is_new(at("Location.X", "Location.Y")) || is_new(at("Corner.X", "Corner.Y"))
            }
            _ => view.hot_spots(i).into_iter().any(is_new),
        }
    });
    !meets_wire && !meets_other
}

/// Subtracts collinear segments already covered by existing wires on the sheet so retracing or
/// branching off an existing wire never creates duplicate segments or spurious junction dots (#57).
fn trim_wire_overlaps(view: &View, points: &[At]) -> Vec<Vec<At>> {
    let existing: Vec<(At, At)> = view
        .wires()
        .into_iter()
        .flat_map(|(_, w)| w.windows(2).map(|s| (s[0], s[1])).collect::<Vec<_>>())
        .collect();
    let mut pieces: Vec<Vec<At>> = Vec::new();
    for seg in points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        if a == b {
            continue;
        }
        let uncovered = subtract_collinear(a, b, &existing);
        for (start, end) in uncovered {
            if let Some(last) = pieces.last_mut()
                && last.last().copied() == Some(start)
            {
                last.push(end);
            } else {
                pieces.push(vec![start, end]);
            }
        }
    }
    pieces
        .into_iter()
        .map(simplify)
        .filter(|p| p.len() >= 2 && p[0] != p[1])
        .collect()
}

fn subtract_collinear(a: At, b: At, existing: &[(At, At)]) -> Vec<(At, At)> {
    // Handle horizontal and vertical segments (which cover normal schematic wires).
    let (horizontal, vertical) = (a.1 == b.1, a.0 == b.0);
    if !horizontal && !vertical {
        // Check exact duplicate diagonal segment.
        let dup = existing
            .iter()
            .any(|&(p, q)| (near(a, p) && near(b, q)) || (near(a, q) && near(b, p)));
        return if dup { Vec::new() } else { vec![(a, b)] };
    }
    let (fixed, lo, hi, forward) = if horizontal {
        (a.1, a.0.min(b.0), a.0.max(b.0), a.0 <= b.0)
    } else {
        (a.0, a.1.min(b.1), a.1.max(b.1), a.1 <= b.1)
    };
    let mut covered: Vec<(i32, i32)> = Vec::new();
    for &(p, q) in existing {
        if horizontal && (p.1 - fixed).abs() <= SLACK && (q.1 - fixed).abs() <= SLACK {
            let (c0, c1) = (p.0.min(q.0), p.0.max(q.0));
            let (s, e) = (c0.max(lo), c1.min(hi));
            if e > s {
                covered.push((s, e));
            }
        } else if vertical && (p.0 - fixed).abs() <= SLACK && (q.0 - fixed).abs() <= SLACK {
            let (c0, c1) = (p.1.min(q.1), p.1.max(q.1));
            let (s, e) = (c0.max(lo), c1.min(hi));
            if e > s {
                covered.push((s, e));
            }
        }
    }
    if covered.is_empty() {
        return vec![(a, b)];
    }
    covered.sort_unstable();
    let mut gaps: Vec<(i32, i32)> = Vec::new();
    let mut cursor = lo;
    for (s, e) in covered {
        if s > cursor {
            gaps.push((cursor, s));
        }
        cursor = cursor.max(e);
    }
    if cursor < hi {
        gaps.push((cursor, hi));
    }
    if !forward {
        gaps.reverse();
    }
    gaps.into_iter()
        .map(|(s, e)| {
            let (u, v) = if forward { (s, e) } else { (e, s) };
            if horizontal {
                ((u, fixed), (v, fixed))
            } else {
                ((fixed, u), (fixed, v))
            }
        })
        .collect()
}

/// What a drag changes apart from what is dragged.
#[derive(Default)]
pub(crate) struct Followed {
    /// Whether everything is still connected to what it was, and to nothing else.
    pub keeps_nets: bool,
    /// Wires by record, with their new points.
    pub wires: Vec<(usize, Vec<At>)>,
    pub new_wires: Vec<Vec<At>>,
    /// Net labels and markers that can't go where the drag takes them, with their place there and a better one.
    pub marks: Vec<(usize, At, At)>,
}

impl Followed {
    /// How many points all wires together have.
    fn corners(&self) -> usize {
        let wires = self.wires.iter().map(|(_, wire)| wire.len());
        wires.chain(self.new_wires.iter().map(Vec::len)).sum()
    }
}

impl Sheet {
    /// The dots Altium would add: where three or more ends meet, counting a wire that goes on as
    /// two.
    pub fn automatic_junctions(&self) -> Vec<At> {
        let view = View::of(self);
        let wires = view.wires();
        let mut spots: Vec<At> = Vec::new();
        for (i, kind) in view.kinds.iter().enumerate() {
            // Labels don't take up an end, and entries come with their symbols.
            let connects = matches!(
                *kind,
                kind::COMPONENT | kind::POWER | kind::PORT | kind::SHEET_SYMBOL
            );
            if connects {
                spots.extend(view.hot_spots(i));
            }
        }
        // Only wire ends and corners can be where a dot goes. A line crossing another without
        // either doesn't connect to it.
        let mut places: Vec<At> = wires.iter().flat_map(|(_, w)| w).copied().collect();
        places.extend(&spots);
        places.sort_unstable();
        places.dedup_by(|a, b| near(*a, *b));
        let spot_grid = PointGrid::new(spots.iter().enumerate().map(|(i, at)| (*at, i)));
        let mut lines: Vec<(i32, i32, i32, i32, At, At)> = wires
            .iter()
            .flat_map(|(_, w)| w.windows(2))
            .map(|l| {
                (
                    l[0].0.min(l[1].0),
                    l[0].0.max(l[1].0),
                    l[0].1.min(l[1].1),
                    l[0].1.max(l[1].1),
                    l[0],
                    l[1],
                )
            })
            .collect();
        lines.sort_unstable_by_key(|l| l.0);
        let mut active: Vec<(i32, i32, i32, At, At)> = Vec::new();
        let mut next = 0;
        let mut out = Vec::new();
        for at in places {
            while next < lines.len() && lines[next].0.saturating_sub(SLACK) <= at.0 {
                let (_, max_x, min_y, max_y, a, b) = lines[next];
                if max_x.saturating_add(SLACK) >= at.0 {
                    active.push((max_x, min_y, max_y, a, b));
                }
                next += 1;
            }
            active.retain(|&(max_x, ..)| max_x.saturating_add(SLACK) >= at.0);
            let mut ends = spot_grid.near_ids(at).count();
            for &(_, min_y, max_y, a, b) in &active {
                if at.1 < min_y.saturating_sub(SLACK) || at.1 > max_y.saturating_add(SLACK) {
                    continue;
                }
                let touching = usize::from(near(a, at)) + usize::from(near(b, at));
                ends += match touching {
                    0 if inside(at, a, b) => 2,
                    touching => touching,
                };
            }
            if ends >= 3 {
                out.push(at);
            }
        }
        out
    }

    /// Adds and removes automatic dots after a change, given where they belonged before it. Dots
    /// that don't follow the rule for some other reason are left alone.
    pub fn update_junctions(&mut self, before: &[At]) {
        // New dots come after everything else that isn't a harness.
        let harnesses = self.without_harnesses();
        self.update_dots(before);
        self.with_harnesses(harnesses);
    }

    fn update_dots(&mut self, before: &[At]) {
        let now = self.automatic_junctions();
        let has = |list: &[At], at: At| list.iter().any(|p| near(*p, at));
        let mut present = Vec::new();
        let mut color = None;
        self.items.retain(|item| {
            if !is_automatic_junction(item) {
                return true;
            }
            let at = item.location();
            let stays = has(&now, at) || !has(before, at);
            color = color.or_else(|| Some(fields::int(&item.params()?, "Color")));
            if stays {
                present.push(at);
            }
            stays
        });
        let color = color.unwrap_or(128);
        for at in now {
            if has(&present, at) || has(before, at) {
                continue;
            }
            let capitals = self.items[0].params().is_some_and(|p| p.uses_capitals());
            let mut fields = format!("|RECORD=29|IndexInSheet=-1|OwnerPartId=-1|Color={color}\0");
            if capitals {
                fields.make_ascii_uppercase();
            }
            let mut params = Params::parse(fields.as_bytes());
            fields::set_length(&mut params, "Location.X", at.0);
            fields::set_length(&mut params, "Location.Y", at.1);
            self.items.push(Item::text(&params));
        }
    }

    // Keeping wires attached.

    /// Finds what touches the things that are about to move.
    pub(super) fn ties(&self, moving: &BTreeSet<usize>) -> Ties {
        let view = View::of(self);
        let dots = self.automatic_junctions();
        let mut ties = self.ties_with(&view, moving, &dots, false);
        let looser = self.ties_with(&view, moving, &dots, true);
        let slides = |mark: &Mark| mark.way == MarkWay::Slides;
        ties.looser = looser.marks.iter().any(slides).then(|| Box::new(looser));
        ties
    }

    /// `slide` says whether labels on the wires that follow may make room.
    fn ties_with(
        &self,
        view: &View,
        moving: &BTreeSet<usize>,
        automatic: &[At],
        slide: bool,
    ) -> Ties {
        let (marks, others): (Vec<usize>, Vec<usize>) =
            moving.iter().partition(|r| is_mark(view.kinds[**r]));
        let spots_of = |records: &[usize]| -> Vec<At> {
            records.iter().flat_map(|&r| view.hot_spots(r)).collect()
        };
        let firm = spots_of(&others);
        if firm.is_empty() && !others.iter().any(|&r| view.kinds[r] == kind::WIRE) {
            // By themselves, net labels and markers are moved along a wire, off it or to another one, and wires stay
            // as they are. One back to the old place would be in the way, or connect two nets.
            return Ties::default();
        }
        let spots = [firm.clone(), spots_of(&marks)].concat();
        let spot_grid = PointGrid::new(spots.iter().enumerate().map(|(i, at)| (*at, i)));
        let tied = |at: At| spot_grid.has_near(at);
        // Entries come with their symbols, and parts of a moving part move too.
        let staying = (0..view.records.len()).filter(|i| {
            let owner = view.owners[*i];
            !moving.contains(i) && owner.is_none_or(|o| !moving.contains(&o))
        });
        let fixed = staying.flat_map(|i| view.hot_spots(i).into_iter().map(move |at| (i, at)));
        let (staying_marks, fixed): (Vec<_>, Vec<_>) =
            fixed.partition(|(i, _)| is_mark(view.kinds[*i]));
        let mut fixed: Vec<_> = fixed.into_iter().map(|(_, at)| at).collect();
        let fixed_grid = PointGrid::new(fixed.iter().enumerate().map(|(i, at)| (*at, i)));
        let all_wires = view.wires().into_iter().filter(|(_, w)| w.len() >= 2);
        let (carried, wires): (Vec<_>, Vec<_>) = all_wires.partition(|(i, _)| moving.contains(i));
        let wire_boxes: Vec<Box2d> = wires.iter().map(|(_, w)| Box2d::of(w)).collect();
        let mut following = Vec::new();
        for (record, at) in staying_marks {
            let below = wires.iter().zip(&wire_boxes);
            let below = below.filter(|((_, w), bbox)| bbox.contains(at) && on(w, at));
            let below: Vec<_> = below.map(|(wire, _)| wire).collect();
            let is_pinned = below.is_empty()
                && firm.iter().any(|f| near(*f, at))
                && !fixed.iter().any(|f| near(*f, at));
            let slides = slide && below.iter().any(|(_, w)| ends(w).iter().any(|e| tied(*e)));
            let way = match (is_pinned, slides) {
                (true, _) => MarkWay::Pinned,
                (_, true) => MarkWay::Slides,
                _ => {
                    fixed.push(at);
                    continue;
                }
            };
            following.push(Mark {
                record,
                at,
                wires: below.iter().map(|(i, _)| *i).collect(),
                way,
            });
        }
        // Whether a wire goes on through a point, straight or around a corner.
        let crossing = |at: At, but: usize| {
            wires
                .iter()
                .zip(&wire_boxes)
                .filter(|((i, _), bbox)| *i != but && bbox.contains(at))
                .any(|((_, w), _)| {
                    w[1..w.len() - 1].iter().any(|p| near(*p, at))
                        || w.windows(2).any(|l| inside(at, l[0], l[1]))
                })
        };
        let end = |wire: usize, from: At, next: At| {
            if !tied(from) {
                return End::Stays;
            }
            let seg_box = Box2d::of(&[from, next]);
            let on_seg =
                |at: &At| seg_box.contains(*at) && (near(*at, from) || inside(*at, from, next));
            // Ends of other wires count unless they follow as well.
            let others = wires
                .iter()
                .zip(&wire_boxes)
                .filter(|((i, _), bbox)| *i != wire && bbox.overlaps(seg_box))
                .flat_map(|((_, w), _)| ends(w))
                .filter(|at| !tied(*at));
            let crossed = crossing(from, wire).then_some(from);
            let shared = fixed
                .iter()
                .copied()
                .chain(others)
                .chain(crossed)
                .filter(on_seg);
            let nearest = shared.min_by_key(|at| away(*at, from));
            nearest.map_or(End::Moves, End::Extends)
        };
        let ends: Vec<_> = wires
            .iter()
            .filter_map(|(i, w)| {
                let last = w.len() - 1;
                let (a, b) = (end(*i, w[0], w[1]), end(*i, w[last], w[last - 1]));
                ((a, b) != (End::Stays, End::Stays)).then_some((*i, a, b))
            })
            .collect();
        // Only wires with both ends moving can ever move as a whole; skip unmoving wires.
        let both_move: BTreeSet<usize> = ends
            .iter()
            .filter(|(_, a, b)| (*a, *b) == (End::Moves, End::Moves))
            .map(|(i, ..)| *i)
            .collect();
        let free = wires
            .iter()
            .zip(&wire_boxes)
            .filter(|((i, _), _)| both_move.contains(i))
            .filter(|((i, w), bbox)| {
                let on_wire = |at: At| {
                    bbox.contains(at)
                        && (w.iter().any(|p| near(*p, at))
                            || w.windows(2).any(|l| inside(at, l[0], l[1])))
                };
                let mut other_ends = wires
                    .iter()
                    .zip(&wire_boxes)
                    .filter(|((other, _), ob)| other != i && bbox.overlaps(**ob))
                    .flat_map(|((_, w), _)| [w[0], w[w.len() - 1]]);
                !fixed.iter().any(|&at| on_wire(at))
                    && !other_ends.any(|at| on_wire(at) && !tied(at))
                    && !w.iter().any(|&at| crossing(at, *i))
            })
            .map(|((i, _), _)| *i)
            .collect();
        let end_grid = PointGrid::new(
            wires
                .iter()
                .flat_map(|(_, w)| [w[0], w[w.len() - 1]])
                .enumerate()
                .map(|(i, at)| (at, i)),
        );
        let has_end = |at: At| end_grid.has_near(at);
        let manual = (0..view.records.len()).filter(|&i| view.kinds[i] == kind::JUNCTION);
        let dots = manual.map(|i| {
            let of = |key: &str| fields::length(&view.records[i], key);
            let at = (of("Location.X"), of("Location.Y"));
            let is_own = is_automatic_junction(&self.items[i]);
            let follows = is_own && automatic.iter().any(|dot| near(*dot, at));
            let role = if follows {
                Role::AutomaticDot
            } else {
                Role::Dot
            };
            (at, role)
        });
        let dots: Vec<_> = dots.collect();
        let roles = std::iter::repeat_n(Role::Firm, firm.len())
            .chain(std::iter::repeat_n(Role::Mark, spots.len() - firm.len()))
            .chain(std::iter::repeat_n(Role::Firm, fixed.len()))
            .chain(dots.iter().map(|(_, role)| *role));
        let roles = roles.collect();
        let mut all: Vec<_> = spots.iter().map(|at| (*at, true)).collect();
        let dots = dots.into_iter().map(|(at, _)| at);
        all.extend(fixed.iter().copied().chain(dots).map(|at| (at, false)));
        let nets = Nets::of(&[&wires[..], &carried].concat(), &all);
        let mut places = spots.clone();
        places.retain(|&at| !has_end(at));
        places.sort_unstable();
        places.dedup();
        let gaps = places.into_iter().map(|at| {
            let through = wires.iter().zip(&wire_boxes);
            let through = through.filter(|((_, w), bbox)| bbox.contains(at) && on(w, at));
            Gap {
                at,
                wires: through.map(|((i, _), _)| *i).collect(),
                is_fixed: fixed_grid.has_near(at),
                is_marked: !firm.iter().any(|f| near(*f, at)),
            }
        });
        let gaps = gaps.filter(|gap| gap.is_fixed || !gap.wires.is_empty());
        let labels = marks
            .iter()
            .flat_map(|&r| view.hot_spots(r).into_iter().map(move |at| (r, at)));
        let labels = labels.map(|(record, at)| {
            let below = nets
                .wires
                .iter()
                .filter(|(_, wire, bbox, _)| bbox.contains(at) && on(wire, at));
            Mark {
                record,
                at,
                wires: below.map(|(wire, ..)| *wire).collect(),
                way: MarkWay::Moves,
            }
        });
        let mut marks: Vec<_> = labels.filter(|mark| !mark.wires.is_empty()).collect();
        marks.extend(following);
        let held = held::find(view, moving, &wires, &carried, &tied, &ends, &mut marks);
        Ties {
            marks,
            held,
            wires: ends,
            free,
            carried: carried.into_iter().map(|(i, _)| i).collect(),
            gaps: gaps.collect(),
            nets,
            roles,
            looser: None,
        }
    }

    /// Computes updated wire paths and any bridge wires for a drag without mutating the sheet.
    pub(crate) fn follow_paths(mut ties: Ties, motions: &[Motion]) -> Followed {
        let looser = ties.looser.take();
        let first = Self::follow_with(ties, motions);
        let second = looser.map(|ties| Self::follow_with(*ties, motions));
        // Labels make room only if that keeps a net, or makes the wires simpler.
        let is_better = |second: &Followed| {
            second.keeps_nets && (!first.keeps_nets || second.corners() < first.corners())
        };
        match second {
            Some(second) if is_better(&second) => second,
            _ => first,
        }
    }

    fn follow_with(ties: Ties, motions: &[Motion]) -> Followed {
        let moved = |at: At| motions.iter().fold(at, |at, m| m.point(at));
        let only_moved = motions.iter().all(|m| matches!(m, Motion::Move { .. }));
        let Ties {
            wires,
            free,
            carried,
            gaps,
            marks,
            held,
            mut nets,
            roles,
            looser: _,
        } = ties;
        for (at, _, moves) in &mut nets.spots {
            if *moves {
                *at = moved(*at);
            }
        }
        for (record, wire, bbox, _) in &mut nets.wires {
            if carried.contains(record) {
                *wire = wire.iter().map(|at| moved(*at)).collect();
                *bbox = Box2d::of(wire);
            }
        }
        let mut reshaped = Vec::new();
        let mut bridge_paths = Vec::new();
        for held in &held {
            held.follow(motions, &mut nets, &mut reshaped, &mut bridge_paths);
        }
        let mut changing = Vec::new();
        for (record, first, last) in wires {
            let Some(place) = nets.wires.iter().position(|(r, ..)| *r == record) else {
                continue;
            };
            // Until its new route is known, only what stays is in the way of others.
            let points = nets.wires[place].1.clone();
            // The pin that a part is turned around doesn't go anywhere, and neither does its wire.
            let [first, last] = [(first, points[0]), (last, points[points.len() - 1])]
                .map(|(end, at)| if moved(at) == at { End::Stays } else { end });
            let whole = only_moved && free.contains(&record);
            let whole = whole && (first, last) == (End::Moves, End::Moves);
            let next_pts: Vec<At> = if whole {
                points.iter().map(|p| moved(*p)).collect()
            } else {
                let mut stays = points.clone();
                for end in [last, first] {
                    if end != End::Stays {
                        stays.pop();
                    }
                    if let End::Extends(at) = end {
                        stays.push(at);
                    }
                    stays.reverse();
                }
                stays
            };
            nets.wires[place].2 = Box2d::of(&next_pts);
            nets.wires[place].1 = next_pts;
            changing.push((place, points, first, last, whole));
        }
        // From the back of the movement to its front, so that each can use the room the one
        // before it leaves.
        changing.sort_by_key(|(_, points, first, ..)| {
            let [a, b] = ends(points);
            let from = if *first == End::Stays { b } else { a };
            let to = moved(from);
            let along = |from: i32, to: i32| i64::from(from) * i64::from(to - from);
            along(from.0, to.0) + along(from.1, to.1)
        });
        nets.slide_corners(&mut changing, &moved);
        let plan = |way: Way| {
            let mut nets = nets.clone();
            let mut stuck = 0;
            for (place, points, first, last, is_done) in &changing {
                if *is_done {
                    continue;
                }
                let net = nets.wires[*place].3;
                let mut points = points.clone();
                for end in [first, last] {
                    let go = |way: Way| drag_end(&points, *end, moved, &nets, net, way);
                    // One that doesn't fit in with the others may still get through by itself.
                    let route = go(way).or_else(|| {
                        stuck += 1;
                        [Way::Around, Way::Slanted].into_iter().find_map(go)
                    });
                    if let Some(route) = route {
                        points = route;
                    } else {
                        stuck += 100;
                    }
                    points.reverse();
                }
                nets.wires[*place].2 = Box2d::of(&points);
                nets.wires[*place].1 = points;
            }
            (stuck, nets)
        };
        let mut best = plan(WAYS[0]);
        for way in &WAYS[1..] {
            if best.0 == 0 {
                break;
            }
            let other = plan(*way);
            if other.0 < best.0 {
                best = other;
            }
        }
        nets = best.1;
        let changed = changing.iter().map(|(place, ..)| *place);
        let updated: Vec<(usize, Vec<At>)> = changed
            .chain(reshaped)
            .map(|place| {
                let (record, points, _, _) = &nets.wires[place];
                (*record, points.clone())
            })
            .collect();
        for gap in gaps {
            let to = moved(gap.at);
            let spot = nets
                .spots
                .iter()
                .find(|(p, _, moves)| *moves && near(*p, to));
            let (Some((_, net, _)), false) = (spot, to == gap.at) else {
                continue;
            };
            let net = *net;
            let mut others = nets.spots.iter().filter(|(_, own, _)| *own != net);
            let lands = nets.has_other(net, to) || others.any(|(p, ..)| near(*p, to));
            // A label that lands on another net names that one from now on. It mustn't connect it to its own.
            if gap.is_marked && lands {
                continue;
            }
            // Where a wire of another net is, too, a new one would connect the two. Pins still go there if there is no
            // other place, because they mustn't lose their net.
            let goals = nets.goals(net, &gap, to).into_iter();
            let (mut goals, shared): (Vec<_>, Vec<_>) =
                goals.partition(|goal| !nets.has_other(net, *goal));
            if !gap.is_marked {
                goals.extend(shared);
            }
            let route = goals.iter().find_map(|goal| {
                let mut ways = WAYS.iter();
                ways.find_map(|way| nets.route(net, to, *goal, *way, routes(to, *goal, *way)))
            });
            let Some(route) = route else { continue };
            let bbox = Box2d::of(&route);
            bridge_paths.push(route.clone());
            nets.wires.push((usize::MAX, route, bbox, net));
        }
        let marks = marks.into_iter().filter_map(|mark| {
            let to = moved(mark.at);
            if mark.way == MarkWay::Pinned {
                return (to != mark.at).then_some((mark.record, mark.at, to));
            }
            let goes_along = only_moved && mark.wires.iter().any(|wire| free.contains(wire));
            let to = match mark.way {
                MarkWay::Slides if !goes_along => mark.at,
                _ => to,
            };
            let net = nets.wires.iter();
            let net = net.into_iter().find(|(r, ..)| mark.wires.contains(r))?.3;
            let place = nets.place_for_mark(net, &mark.wires, to)?;
            let from = match mark.way {
                MarkWay::Moves => to,
                _ => mark.at,
            };
            (place != from).then_some((mark.record, from, place))
        });
        Followed {
            keeps_nets: nets.are_kept(&roles, &carried),
            marks: marks.collect(),
            wires: updated,
            new_wires: bridge_paths,
        }
    }

    /// Brings wires along with what they were attached to.
    pub(super) fn follow(&mut self, ties: Ties, motions: &[Motion]) {
        let Followed {
            wires,
            new_wires,
            marks,
            ..
        } = Self::follow_paths(ties, motions);
        for (record, from, to) in marks {
            let by = [to.0 - from.0, to.1 - from.1].map(|v| f64::from(v) / 10_000.0);
            for i in self.group(record) {
                Motion::Move { by }.apply(&mut self.items[i]);
            }
        }
        for (record, points) in wires {
            self.items[record].change(|p| set_path(p, &points));
        }
        let mut bridges = Vec::new();
        for route in new_wires {
            bridges.extend(super::new::wire(&route));
        }
        self.add(bridges);
    }
}

/// Moves the first point of a wire without touching anything else. `None` if there is no way,
/// because a loose end is better than connecting two nets: it can be seen.
fn drag_end(
    points: &[At],
    end: End,
    moved: impl Fn(At) -> At,
    nets: &Nets,
    net: usize,
    way: Way,
) -> Option<Vec<At>> {
    let (from, next) = (points[0], points[1]);
    let to = moved(from);
    // What stays: everything after the first line, or that line too if something else is on it.
    let (goal, rest) = match end {
        End::Stays => return Some(points.to_vec()),
        _ if to == from => return Some(points.to_vec()),
        End::Extends(at) => (at, &points[1..]),
        End::Moves => (next, &points[2..]),
    };
    let mut routes = routes(to, goal, way);
    let slanted = end == End::Moves && from.0 != next.0 && from.1 != next.1;
    if slanted {
        // A line that was slanted before stays that way if it can.
        routes.insert(0, vec![to, goal]);
    } else if end == End::Moves && from.0 == next.0 && to.0 != goal.0 && routes.len() > 2 {
        // Keep the direction the wire had at its other end.
        routes.swap(0, 1);
    }
    let route = nets.route(net, to, goal, way, routes)?;
    Some(simplify(
        route.into_iter().chain(rest.iter().copied()).collect(),
    ))
}

/// Leaves out points that repeat, or lie on the line between their neighbors.
pub(crate) fn simplify(points: Vec<At>) -> Vec<At> {
    let mut kept: Vec<At> = Vec::new();
    for at in points {
        if kept.last() == Some(&at) {
            continue;
        }
        if let [.., a, b] = kept[..]
            && inside(b, a, at)
        {
            kept.pop();
        }
        kept.push(at);
    }
    // A wire needs two points, even if they are the same.
    if let [only] = kept[..] {
        kept.push(only);
    }
    kept
}

pub(super) fn set_path(params: &mut Params, points: &[At]) {
    for i in 1..=fields::count(params, "LocationCount") {
        for key in ["X", "Y"] {
            params.remove(&format!("{key}{i}"));
            params.remove(&format!("{key}{i}_Frac"));
        }
    }
    fields::set_int(params, "LocationCount", points.len() as i32);
    for (i, (x, y)) in points.iter().enumerate() {
        fields::set_length(params, &format!("X{}", i + 1), *x);
        fields::set_length(params, &format!("Y{}", i + 1), *y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(points: &[At]) -> Vec<At> {
        points
            .iter()
            .map(|p| (p.0 * 100_000, p.1 * 100_000))
            .collect()
    }

    #[test]
    fn wires_go_around_what_is_on_a_straight_line() {
        // A pin of another net is halfway between the wire's end and where its pin goes.
        let wire = units(&[(0, 0), (100, 0)]);
        let pin = units(&[(100, 50)])[0];
        let nets = Nets::of(&[(0, wire.clone())], &[(wire[0], true), (pin, false)]);
        let by = |at: At| (at.0 + 10_000_000, at.1 + 10_000_000);
        let net = nets.wires[0].3;
        let route = drag_end(&wire, End::Moves, by, &nets, net, WAYS[0]).unwrap();
        assert_eq!(ends(&route), [by(wire[0]), wire[1]]);
        assert!(route.len() == 4 && !on(&route, pin), "{route:?}");
        // With nothing there, it is straight.
        let nets = Nets::of(&[(0, wire.clone())], &[(wire[0], true)]);
        let route = drag_end(&wire, End::Moves, by, &nets, net, WAYS[0]).unwrap();
        assert_eq!(route, [by(wire[0]), wire[1]]);
    }

    #[test]
    fn dragged_wires_stay_straight() {
        let by = |dx: i32, dy: i32| move |at: At| (at.0 + dx * 100_000, at.1 + dy * 100_000);
        let wire = units(&[(0, 0), (100, 0)]);
        let nets = Nets::of(&[], &[]);
        let drag = |wire: Vec<At>, x: i32, y: i32| {
            drag_end(&wire, End::Moves, by(x, y), &nets, 0, WAYS[0]).unwrap()
        };
        // Along the wire only its length changes.
        assert_eq!(drag(wire.clone(), -50, 0), units(&[(-50, 0), (100, 0)]));
        // Across it a corner appears, and goes away again.
        let bent = drag(wire.clone(), 0, 50);
        assert_eq!(bent, units(&[(0, 50), (0, 0), (100, 0)]));
        assert_eq!(drag(bent, 0, -50), wire);
    }

    /// A part that is dragged with everything near it takes wires and labels along, often to where others have just
    /// been. New wires are there to keep connections, and mustn't make any.
    #[test]
    fn new_wires_connect_only_what_was_connected() {
        let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        let (mut new_wires, mut labels, mut lost, mut strays) = (0, 0, 0, 0);
        for file in [
            "more/titan/Lattice_ECP5.SchDoc",
            "more/titan/MEC8_Expansion.SchDoc",
            "more/novena-breakout/breakout.SchDoc",
            "oak/DD2090FFC_DepthAI_4-camera_FFC/PCB/DD2090_4CAM_FFC_Connector_A.SchDoc",
            "odrive/v2/FPGA.SchDoc",
            "odrive/v3/Top.SchDoc",
        ] {
            let bytes = std::fs::read(corpus.join(file)).unwrap();
            let sheet = Sheet::load(&altium_io::Package::open(bytes).unwrap()).unwrap();
            let view = View::of(&sheet);
            let is = |i: usize, kind: i32| view.kinds[i] == kind;
            let all = 0..view.records.len();
            let mut wires = view.wires();
            wires.retain(|(_, wire)| wire.len() >= 2);
            for part in all.clone().filter(|&i| is(i, kind::COMPONENT)) {
                let mut window = Box2d::of(&view.hot_spots(part));
                window.min_x = window.min_x.saturating_sub(3 * ENTRY_STEP);
                window.min_y = window.min_y.saturating_sub(3 * ENTRY_STEP);
                window.max_x = window.max_x.saturating_add(3 * ENTRY_STEP);
                window.max_y = window.max_y.saturating_add(3 * ENTRY_STEP);
                let is_near = |i: &usize| {
                    let points = match is(*i, kind::WIRE) {
                        true => path(&view.records[*i]),
                        false => view.hot_spots(*i),
                    };
                    !points.is_empty() && points.iter().all(|at| window.contains(*at))
                };
                let others = all.clone().filter(|&i| !is(i, kind::COMPONENT));
                let others = others.filter(|&i| view.owners[i].is_none_or(|owner| owner == 0));
                let mut moving: BTreeSet<usize> = others.filter(is_near).collect();
                moving.insert(part);
                let moves = |i: usize| {
                    moving.contains(&i) || view.owners[i].is_some_and(|o| moving.contains(&o))
                };
                let spots = all.clone().filter(|&i| !is(i, kind::WIRE)).flat_map(|i| {
                    let (moves, mark) = (moves(i), is_mark(view.kinds[i]));
                    let spots = view.hot_spots(i).into_iter();
                    spots.map(move |at| (at, moves, mark))
                });
                let spots: Vec<_> = spots.collect();
                let places: Vec<_> = spots.iter().map(|(at, moves, _)| (*at, *moves)).collect();
                let before = Nets::of(&wires, &places);
                for by in [[0.0, 100.0], [0.0, -100.0], [100.0, 0.0], [250.0, 130.0]] {
                    let motion = Motion::Move { by };
                    let moved = |at: &At| motion.point(*at);
                    let followed = Sheet::follow_paths(sheet.ties(&moving), &[motion]);
                    let (updated, new) = (followed.wires, followed.new_wires);
                    let placed = followed.marks;
                    let updated: HashMap<_, _> = updated.into_iter().collect();
                    let now = wires
                        .iter()
                        .map(|(record, wire)| match updated.get(record) {
                            Some(wire) => (*record, wire.clone()),
                            None if moving.contains(record) => {
                                (*record, wire.iter().map(moved).collect())
                            }
                            None => (*record, wire.clone()),
                        });
                    let mut now: Vec<_> = now.collect();
                    let places = places.iter();
                    let places = places.map(|(at, moves)| match moves {
                        true => (moved(at), true),
                        false => (*at, false),
                    });
                    let places: Vec<_> = places.collect();
                    // How often two nets became one. Pins may have landed on something.
                    let joined = |wires: &[(usize, Vec<At>)]| {
                        let after = Nets::of(wires, &places);
                        let nets = after.wires.iter().zip(&before.wires);
                        let nets = nets.map(|((.., now), (.., net))| (*now, *net));
                        let spots = after.spots.iter().zip(&before.spots);
                        let spots = spots.map(|((_, now, _), (_, net, _))| (*now, *net));
                        let nets: BTreeSet<_> = nets.chain(spots).collect();
                        let now: BTreeSet<_> = nets.iter().map(|(now, _)| *now).collect();
                        nets.len() - now.len()
                    };
                    let landed = joined(&now);
                    now.extend(new.iter().map(|wire| (usize::MAX, wire.clone())));
                    assert_eq!(joined(&now), landed, "{file}: {part} by {by:?}");
                    new_wires += new.len();
                    let is_on = |wires: &[(usize, Vec<At>)], at: At| {
                        wires.iter().any(|(_, wire)| on(wire, at))
                    };
                    let marks = spots.iter().filter(|(_, moves, mark)| *moves && *mark);
                    for (at, ..) in marks.filter(|(at, ..)| is_on(&wires, *at)) {
                        labels += 1;
                        let place = placed.iter().find(|(_, from, _)| *from == moved(at));
                        let place = place.map_or(moved(at), |(.., to)| *to);
                        lost += usize::from(!is_on(&now, place));
                        let own = before.spots.iter().find(|(spot, ..)| spot == at).unwrap().1;
                        let nets = now.iter().zip(
                            before
                                .wires
                                .iter()
                                .map(|(.., net)| Some(*net))
                                .chain(std::iter::repeat(None)),
                        );
                        let mut others = nets.filter(|(_, net)| net.is_some_and(|net| net != own));
                        strays += usize::from(others.any(|((_, wire), _)| on(wire, place)));
                    }
                }
            }
        }
        println!(
            "{new_wires} new wires, {lost} of {labels} labels lost theirs, {strays} are on others"
        );
        assert!(new_wires > 400 && labels > 1000);
        // There isn't always a way.
        assert!(lost * 50 < labels);
        // Where they would name another net, they go elsewhere on their own wire.
        assert_eq!(strays, 0);
    }

    /// Where a corner of one wire is on another, a dot connects them. Wires that follow a part mustn't do that, except
    /// where the part itself was put on something.
    #[test]
    fn wires_that_follow_have_no_corners_on_others() {
        let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        let (mut drags, mut followed, mut loose) = (0, 0, 0);
        for file in [
            "altiumsharp/TestData/DAC.SchDoc",
            "altiumsharp/TestData/Level Shifter.SchDoc",
            "lorabug/FTDIUSB.SchDoc",
            "odrive/v2/Analouge.SchDoc",
        ] {
            let bytes = std::fs::read(corpus.join(file)).unwrap();
            let sheet = Sheet::load(&altium_io::Package::open(bytes).unwrap()).unwrap();
            let view = View::of(&sheet);
            let parts = (0..view.records.len()).filter(|&i| view.kinds[i] == kind::COMPONENT);
            for part in parts {
                let pins = view.hot_spots(part);
                let Some(pin) = pins.first() else { continue };
                let around = [pin.0, pin.1].map(|v| f64::from(v) / 10_000.0);
                let ties = sheet.ties(&BTreeSet::from([part]));
                for first in [
                    Motion::Move { by: [0.0, 0.0] },
                    Motion::Turn {
                        quarters: 1,
                        around,
                    },
                    Motion::Turn {
                        quarters: 2,
                        around,
                    },
                    Motion::FlipX { around },
                    Motion::FlipY { around },
                ] {
                    for by in [[0.0, 0.0], [300.0, -500.0], [-1000.0, 200.0]] {
                        let motions = [first, Motion::Move { by }];
                        let moved = |at: At| motions.iter().fold(at, |at, m| m.point(at));
                        let updated = Sheet::follow_paths(ties.clone(), &motions).wires;
                        let updated: HashMap<_, _> = updated.into_iter().collect();
                        let wires = ties.nets.wires.iter().map(|(record, old, _, net)| {
                            (updated.get(record).unwrap_or(old), old, *net)
                        });
                        let wires: Vec<_> = wires.collect();
                        let is_pin = |at: At| pins.iter().any(|pin| near(moved(*pin), at));
                        drags += 1;
                        followed += updated.len();
                        for (record, now) in &updated {
                            let (_, first, last) =
                                ties.wires.iter().find(|w| w.0 == *record).unwrap();
                            let tied = [(first, now[0]), (last, now[now.len() - 1])];
                            let mut tied = tied.iter().filter(|(end, _)| **end != End::Stays);
                            loose += usize::from(tied.any(|(_, at)| !is_pin(*at)));
                        }
                        for (a, old_a, net) in &wires {
                            for (b, old_b, other) in &wires {
                                if net == other || (a == old_a && b == old_b) {
                                    continue;
                                }
                                let touch = a.iter().find(|at| {
                                    let was = old_a.contains(at) && on(old_b, **at);
                                    on(b, **at) && !is_pin(**at) && !was
                                });
                                assert_eq!(
                                    touch, None,
                                    "{file}: {part}, {motions:?}: {a:?} on {b:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
        println!("{drags} drags, {followed} wires, {loose} came loose");
        assert!(drags > 800 && followed > 1500);
        // Where there is no way at all, a loose end is better, because it can be seen.
        assert!(loose * 200 < followed);
    }
}
