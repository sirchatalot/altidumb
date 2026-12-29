//! Where things on a sheet connect, for keeping wires attached and for the dots where they meet.

use std::collections::BTreeSet;

use altium_io::Params;

use super::{Sheet, is_automatic_junction, kind};
use crate::handles::At;
use crate::symbol::{Item, Motion, TextPin, fields};

/// The distance between places for sheet entries.
pub(super) const ENTRY_STEP: i32 = 1_000_000;
/// Positions with a fraction can be off by a rounding step.
const SLACK: i32 = 1_000;

fn near(a: At, b: At) -> bool {
    (a.0 - b.0).abs() <= SLACK && (a.1 - b.1).abs() <= SLACK
}

/// Whether a point is on a line, away from its ends.
fn inside(at: At, from: At, to: At) -> bool {
    let (dx, dy) = (f64::from(to.0 - from.0), f64::from(to.1 - from.1));
    let (px, py) = (f64::from(at.0 - from.0), f64::from(at.1 - from.1));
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
    let count = fields::int(params, "LocationCount");
    (1..=count)
        .map(|i| (at(format!("X{i}")), at(format!("Y{i}"))))
        .collect()
}

/// What has to follow when something moves.
pub(super) struct Ties {
    /// Wires by record, and for each end whether it follows and how.
    wires: Vec<(usize, End, End)>,
    /// Wires that nothing else is on, so that they can move as a whole.
    free: BTreeSet<usize>,
    /// Places where something that moves touches something that doesn't, without a wire end.
    gaps: Vec<At>,
    /// What was connected before, so that new routes don't connect anything else.
    nets: Nets,
}

/// What is connected on a sheet, by position alone.
#[derive(Clone)]
struct Nets {
    /// Wires by record, with their points and a number for their net.
    wires: Vec<(usize, Vec<At>, usize)>,
    /// Pins, ports and so on, their net, and whether they move.
    spots: Vec<(At, usize, bool)>,
}

/// Whether a wire touches a point.
fn on(wire: &[At], at: At) -> bool {
    wire.iter().any(|p| near(*p, at)) || wire.windows(2).any(|l| inside(at, l[0], l[1]))
}

fn ends(wire: &[At]) -> [At; 2] {
    [wire[0], wire[wire.len() - 1]]
}

impl Nets {
    fn of(wires: &[(usize, Vec<At>)], spots: &[(At, bool)]) -> Self {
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
        for (i, (_, wire)) in wires.iter().enumerate() {
            for (j, (_, other)) in wires.iter().enumerate().filter(|(j, _)| *j != i) {
                if ends(other).iter().any(|end| on(wire, *end)) {
                    join(i, j);
                }
            }
            for (j, (spot, _)) in spots.iter().enumerate() {
                if on(wire, *spot) {
                    join(i, wires.len() + j);
                }
            }
        }
        for (i, (a, _)) in spots.iter().enumerate() {
            for (j, (b, _)) in spots.iter().enumerate().take(i) {
                if near(*a, *b) {
                    join(wires.len() + i, wires.len() + j);
                }
            }
        }
        let numbers: Vec<_> = (0..root.len()).map(|i| find(&mut root, i)).collect();
        let (of_wires, of_spots) = numbers.split_at(wires.len());
        let wires = wires.iter().zip(of_wires);
        let spots = spots.iter().zip(of_spots);
        Self {
            wires: wires.map(|((r, w), n)| (*r, w.clone(), *n)).collect(),
            spots: spots.map(|((at, moves), n)| (*at, *n, *moves)).collect(),
        }
    }

    /// The first route that touches nothing of another net. Routes that only cross others are
    /// preferred to those with a corner on them, which would be hard to read.
    fn choose(&self, net: usize, routes: Vec<Vec<At>>) -> Option<Vec<At>> {
        let others = || {
            self.wires
                .iter()
                .filter(|(_, w, n)| *n != net && !w.is_empty())
        };
        // What is at either end is there whatever the route: where the user put a pin, and what
        // the rest of the wire was connected to before.
        let new =
            |route: &[At], at: At| on(route, at) && !ends(route).iter().any(|end| near(*end, at));
        let clear = |route: &&Vec<At>| {
            let mut spots = self.spots.iter().filter(|(_, n, _)| *n != net);
            !spots.any(|(at, ..)| new(route, *at))
                && !others().any(|(_, wire, _)| ends(wire).iter().any(|end| new(route, *end)))
        };
        let tidy = |route: &&Vec<At>| {
            !others().any(|(_, wire, _)| {
                wire.iter().any(|p| on(route, *p)) || route.iter().any(|p| on(wire, *p))
            })
        };
        let clear: Vec<_> = routes.iter().filter(clear).collect();
        let best = clear.iter().find(|r| tidy(r)).or(clear.first())?;
        Some((*best).clone())
    }
}

/// How the wires of a part get around each other when it is dragged.
#[derive(Clone, Copy)]
enum Way {
    /// Around corners, with steps this far apart.
    Steps(i32),
    /// Straight there, which always fits between other wires that do the same.
    Slanted,
}

/// In order of preference. Wires are usually on the 100 mil grid.
const WAYS: [Way; 5] = [
    Way::Steps(ENTRY_STEP),
    Way::Steps(ENTRY_STEP / 2),
    Way::Steps(ENTRY_STEP / 10),
    Way::Steps(ENTRY_STEP / 20),
    Way::Slanted,
];

/// Routes from one place to another.
fn routes(from: At, to: At, way: Way) -> Vec<Vec<At>> {
    let straight = vec![from, to];
    let Way::Steps(step) = way else {
        return vec![straight];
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
    pub fn records(&self) -> Vec<usize> {
        self.wires.iter().map(|(record, ..)| *record).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Stays,
    /// Nothing else is on the line up to the next corner, so it can move as well.
    Moves,
    /// Something else is, first at this place. The line stays from there on.
    Extends(At),
}

/// The records of a sheet taken apart once, for looking through all of them.
struct View {
    records: Vec<Params>,
    kinds: Vec<i32>,
    owners: Vec<Option<usize>>,
}

impl View {
    fn of(sheet: &Sheet) -> Self {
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
    fn hot_spots(&self, record: usize) -> Vec<At> {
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

    fn wires(&self) -> Vec<(usize, Vec<At>)> {
        let wires = (0..self.records.len()).filter(|&i| self.kinds[i] == kind::WIRE);
        wires.map(|i| (i, path(&self.records[i]))).collect()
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
        let lines: Vec<_> = wires.iter().flat_map(|(_, w)| w.windows(2)).collect();
        let reaches = |line: &[At], at: At| {
            let within = |v: i32, a: i32, b: i32| v >= a.min(b) - SLACK && v <= a.max(b) + SLACK;
            within(at.0, line[0].0, line[1].0) && within(at.1, line[0].1, line[1].1)
        };
        let ends_at = |at: At| {
            let mut ends = spots.iter().filter(|s| near(**s, at)).count();
            for line in lines.iter().filter(|l| reaches(l, at)) {
                let touching = line.iter().filter(|p| near(**p, at)).count();
                ends += match touching {
                    0 if inside(at, line[0], line[1]) => 2,
                    touching => touching,
                };
            }
            ends
        };
        places.retain(|at| ends_at(*at) >= 3);
        places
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
        let spots: Vec<_> = moving.iter().flat_map(|&r| view.hot_spots(r)).collect();
        let tied = |at: At| spots.iter().any(|s| near(*s, at));
        // Entries come with their symbols, and parts of a moving part move too.
        let staying = (0..view.records.len()).filter(|i| {
            let owner = view.owners[*i];
            !moving.contains(i) && owner.is_none_or(|o| !moving.contains(&o))
        });
        let fixed: Vec<_> = staying.flat_map(|i| view.hot_spots(i)).collect();
        let wires = view.wires().into_iter();
        let wires: Vec<_> = wires
            .filter(|(i, w)| !moving.contains(i) && w.len() >= 2)
            .collect();
        // Whether a wire goes on through a point, straight or around a corner.
        let crossing = |at: At, but: usize| {
            let others = wires.iter().filter(|(i, _)| *i != but);
            others.into_iter().any(|(_, w)| {
                w[1..w.len() - 1].iter().any(|p| near(*p, at))
                    || w.windows(2).any(|l| inside(at, l[0], l[1]))
            })
        };
        let end = |wire: usize, from: At, next: At| {
            if !tied(from) {
                return End::Stays;
            }
            let on = |at: &At| near(*at, from) || inside(*at, from, next);
            // Ends of other wires count unless they follow as well.
            let others = wires.iter().filter(|(i, _)| *i != wire);
            let others = others.flat_map(|(_, w)| ends(w)).filter(|at| !tied(*at));
            let crossed = crossing(from, wire).then_some(from);
            let shared = fixed
                .iter()
                .copied()
                .chain(others)
                .chain(crossed)
                .filter(on);
            let away = |at: &At| (at.0 - from.0).abs() + (at.1 - from.1).abs();
            shared.min_by_key(away).map_or(End::Moves, End::Extends)
        };
        let ends = wires.iter().map(|(i, w)| {
            let last = w.len() - 1;
            (*i, end(*i, w[0], w[1]), end(*i, w[last], w[last - 1]))
        });
        let ends: Vec<_> = ends
            .filter(|(_, a, b)| (*a, *b) != (End::Stays, End::Stays))
            .collect();
        let free = wires.iter().filter(|(i, w)| {
            let on = |at: At| {
                w.iter().any(|p| near(*p, at)) || w.windows(2).any(|l| inside(at, l[0], l[1]))
            };
            let others = wires.iter().filter(|(other, _)| other != i);
            let mut ends = others.flat_map(|(_, w)| [w[0], w[w.len() - 1]]);
            !fixed.iter().any(|&at| on(at))
                && !ends.any(|at| on(at) && !tied(at))
                && !w.iter().any(|&at| crossing(at, *i))
        });
        let free = free.map(|(i, _)| *i).collect();
        let has_end = |at: At| {
            let mut all = wires.iter().flat_map(|(_, w)| [w[0], w[w.len() - 1]]);
            all.any(|end| near(end, at))
        };
        let manual = (0..view.records.len()).filter(|&i| view.kinds[i] == kind::JUNCTION);
        let dots = manual.map(|i| {
            let of = |key: &str| fields::length(&view.records[i], key);
            (of("Location.X"), of("Location.Y"))
        });
        let mut all: Vec<_> = spots.iter().map(|at| (*at, true)).collect();
        all.extend(fixed.iter().copied().chain(dots).map(|at| (at, false)));
        let nets = Nets::of(&wires, &all);
        let mut gaps = spots.clone();
        gaps.retain(|&at| {
            let touches = fixed.iter().any(|f| near(*f, at)) || crossing(at, usize::MAX);
            touches && !has_end(at)
        });
        gaps.sort_unstable();
        gaps.dedup();
        Ties {
            wires: ends,
            free,
            gaps,
            nets,
        }
    }

    /// Brings wires along with what they were attached to.
    pub(super) fn follow(&mut self, ties: Ties, motions: &[Motion]) {
        let moved = |at: At| motions.iter().fold(at, |at, m| m.point(at));
        let only_moved = motions.iter().all(|m| matches!(m, Motion::Move { .. }));
        let Ties {
            wires,
            free,
            gaps,
            mut nets,
        } = ties;
        for (at, _, moves) in &mut nets.spots {
            if *moves {
                *at = moved(*at);
            }
        }
        let mut changing = Vec::new();
        for (record, first, last) in wires {
            let Some(place) = nets.wires.iter().position(|(r, ..)| *r == record) else {
                continue;
            };
            // Until its new route is known, only what stays is in the way of others.
            let points = nets.wires[place].1.clone();
            let whole = only_moved && free.contains(&record);
            let whole = whole && (first, last) == (End::Moves, End::Moves);
            nets.wires[place].1 = if whole {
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
        let plan = |way: Way| {
            let mut nets = nets.clone();
            let mut stuck = 0;
            for (place, points, first, last, whole) in &changing {
                if *whole {
                    continue;
                }
                let net = nets.wires[*place].2;
                let mut points = points.clone();
                for end in [first, last] {
                    let go = |way: Way| drag_end(&points, *end, moved, &nets, net, way);
                    // One that doesn't fit in with the others may still get through by itself.
                    let route = go(way).or_else(|| {
                        stuck += 1;
                        WAYS.iter().rev().find_map(|way| go(*way))
                    });
                    if let Some(route) = route {
                        points = route;
                    } else {
                        stuck += 100;
                    }
                    points.reverse();
                }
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
        for (place, ..) in &changing {
            let (record, points, _) = &nets.wires[*place];
            self.items[*record].change(|p| set_path(p, points));
        }
        let mut bridges = Vec::new();
        for at in gaps {
            let to = moved(at);
            let spot = nets
                .spots
                .iter()
                .find(|(p, _, moves)| *moves && near(*p, to));
            let (Some((_, net, _)), false) = (spot, to == at) else {
                continue;
            };
            let net = *net;
            let mut ways = WAYS.iter();
            let route = ways.find_map(|way| nets.choose(net, routes(to, at, *way)));
            let Some(route) = route else { continue };
            bridges.extend(super::new::wire(&route));
            nets.wires.push((usize::MAX, route, net));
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
    let route = nets.choose(net, routes)?;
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
    for i in 1..=fields::int(params, "LocationCount") {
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
        let net = nets.wires[0].2;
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
}
