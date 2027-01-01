//! Wires that are dragged while something they are attached to stays.
//!
//! Such a wire keeps its connections and changes its shape: its ends stay where they are attached, and what is
//! between them moves. If that isn't possible without touching another net, the drag is refused, because a net
//! that changes by itself ends up on the board.

use std::collections::{BTreeMap, BTreeSet};

use super::links::{
    Box2d, End, Mark, MarkWay, Nets, View, WAYS, Way, away, ends, inside, is_mark, near, nearest,
    on, path, routes, simplify,
};
use super::{Sheet, is_automatic_junction, kind};
use crate::handles::At;
use crate::symbol::{Motion, fields};

/// A wire that is moved, and where it is attached to what stays.
#[derive(Clone)]
pub(super) struct Held {
    record: usize,
    points: Vec<At>,
    /// For its first and last point.
    ends: [Option<Hold>; 2],
    /// Away from its ends.
    between: Vec<Hold>,
}

/// A place where a moving wire is attached to what stays.
#[derive(Clone)]
struct Hold {
    at: At,
    /// The lines of wires that it is on, along which the end of the moving wire can go.
    lines: Vec<(At, At)>,
    /// A wire that ends there, if nothing else is there. It can become longer or shorter instead.
    slides: Option<Slide>,
}

#[derive(Clone)]
struct Slide {
    record: usize,
    /// Whether it is the first point that is there, and not the last.
    is_first: bool,
    /// The point before that.
    from: At,
    /// What else is on the wire.
    others: Vec<At>,
}

type Wires = [(usize, Vec<At>)];

/// Finds the wires among those that move which are attached to something that stays. `tied` says whether something
/// else that moves is at a place, which then brings the wires there along. Labels on the wires come along too.
pub(super) fn find(
    view: &View,
    moving: &BTreeSet<usize>,
    wires: &Wires,
    carried: &Wires,
    tied: &impl Fn(At) -> bool,
    changing: &[(usize, End, End)],
    marks: &mut Vec<Mark>,
) -> Vec<Held> {
    if carried.is_empty() {
        return Vec::new();
    }
    let staying = || {
        (0..view.records.len()).filter(|i| {
            let owner = view.owners[*i];
            !moving.contains(i) && owner.is_none_or(|o| !moving.contains(&o))
        })
    };
    let (labels, others): (Vec<_>, Vec<_>) = staying().partition(|i| is_mark(view.kinds[*i]));
    let labels = labels
        .into_iter()
        .flat_map(|i| view.hot_spots(i).into_iter().map(move |at| (i, at)));
    let labels: Vec<_> = labels.collect();
    let firm: Vec<_> = others.iter().flat_map(|i| view.hot_spots(*i)).collect();
    let dots: Vec<_> = staying()
        .filter(|i| view.kinds[*i] == kind::JUNCTION)
        .map(|i| location(view, i))
        .collect();
    let on_any = |wires: &Wires, at: At| wires.iter().any(|(_, wire)| on(wire, at));
    for &(record, at) in &labels {
        let below = carried.iter().filter(|(_, wire)| on(wire, at));
        let below: Vec<_> = below.map(|(record, _)| *record).collect();
        if !below.is_empty() && !on_any(wires, at) {
            marks.push(Mark {
                record,
                at,
                wires: below,
                way: MarkWay::Along,
            });
        }
    }
    let hold = |at: At| {
        let here: Vec<_> = wires.iter().filter(|(_, wire)| on(wire, at)).collect();
        let is_firm = firm.iter().any(|f| near(*f, at));
        let slides = match here[..] {
            [(record, wire)] if !is_firm && !changing.iter().any(|(r, ..)| r == record) => {
                let [first, last] = ends(wire);
                let is_first = near(first, at);
                let from = wire[if is_first { 1 } else { wire.len() - 2 }];
                let places = labels.iter().map(|(_, at)| *at);
                let places = places.chain(firm.iter().copied());
                let tips = wires.iter().filter(|(r, _)| r != record);
                let places = places.chain(tips.flat_map(|(_, w)| ends(w)));
                let places = places.chain(carried.iter().flat_map(|(_, w)| ends(w)));
                // Dots may join it to wires that cross it.
                let places = places.chain(dots.iter().copied());
                (is_first || near(last, at)).then(|| Slide {
                    record: *record,
                    is_first,
                    from,
                    others: places.filter(|p| !near(*p, at) && on(wire, *p)).collect(),
                })
            }
            _ => None,
        };
        let lines = here.iter().flat_map(|(_, wire)| wire.windows(2));
        let lines = lines.map(|l| (l[0], l[1]));
        let lines = lines.filter(|(a, b)| near(*a, at) || near(*b, at) || inside(at, *a, *b));
        Hold {
            at,
            lines: lines.collect(),
            slides,
        }
    };
    let held = carried.iter().map(|(record, points)| {
        let [first, last] = ends(points);
        let is_end = |at: At| near(at, first) || near(at, last);
        let attached = [first, last].map(|at| {
            let stays = firm.iter().any(|f| near(*f, at)) || on_any(wires, at);
            (stays && !tied(at)).then(|| hold(at))
        });
        // What is connected there: a pin, the end of a wire, or a wire that a dot joins. Others only cross.
        let tips = wires.iter().flat_map(|(_, wire)| ends(wire));
        let joined = dots.iter().filter(|at| on_any(wires, **at));
        let mut between: Vec<_> = tips
            .chain(firm.iter().copied())
            .chain(joined.copied())
            .filter(|at| !is_end(*at) && !tied(*at) && on(points, *at))
            .collect();
        between.sort_unstable();
        between.dedup_by(|a, b| near(*a, *b));
        Held {
            record: *record,
            points: points.clone(),
            ends: attached,
            between: between.into_iter().map(hold).collect(),
        }
    });
    held.filter(|h| h.ends.iter().any(Option::is_some) || !h.between.is_empty())
        .collect()
}

fn location(view: &View, record: usize) -> At {
    let of = |key: &str| fields::length(&view.records[record], key);
    (of("Location.X"), of("Location.Y"))
}

/// Where a point of a line goes if the line only moves sideways. `None` for slanted lines.
fn sideways((a, b): (At, At), at: At, by: At) -> Option<At> {
    if a.0 == b.0 {
        Some((at.0 + by.0, at.1))
    } else if a.1 == b.1 {
        Some((at.0, at.1 + by.1))
    } else {
        None
    }
}

impl Slide {
    /// Whether the wire can end somewhere else without changing its direction or leaving something behind.
    fn reaches(&self, at: At, to: At) -> bool {
        let (from, others) = (self.from, &self.others);
        let is_level = from.1 == at.1 && at.1 == to.1;
        let is_upright = from.0 == at.0 && at.0 == to.0;
        let way = |to: At| (to.0 - from.0).signum() + (to.1 - from.1).signum();
        (is_level || is_upright)
            && way(to) == way(at)
            && !others.iter().any(|p| near(*p, to) || inside(*p, to, at))
    }

    /// Moves its end. Another wire may have done that already.
    fn slide(&self, at: At, to: At, nets: &mut Nets, changed: &mut Vec<usize>) -> bool {
        let Some(place) = nets.wires.iter().position(|(r, ..)| *r == self.record) else {
            return false;
        };
        let wire = &mut nets.wires[place].1;
        let last = wire.len() - 1;
        let end = &mut wire[if self.is_first { 0 } else { last }];
        if *end == to {
            return true;
        }
        if !near(*end, at) || !self.reaches(at, to) {
            return false;
        }
        *end = to;
        nets.wires[place].2 = Box2d::of(&nets.wires[place].1);
        if !changed.contains(&place) {
            changed.push(place);
        }
        true
    }
}

impl Hold {
    /// The place to leave from: as far along what it is attached to as that goes.
    fn toward(&self, to: At) -> At {
        let places = self.lines.iter().map(|(a, b)| nearest(&[*a, *b], to));
        let places = places.filter(|at| near(*at, to) || inside(*at, self.at, to));
        places.min_by_key(|at| away(*at, to)).unwrap_or(self.at)
    }
}

impl Held {
    /// The wires that may change.
    pub fn records(&self) -> Vec<usize> {
        let holds = self.ends.iter().flatten().chain(&self.between);
        let sliding = holds.filter_map(|hold| Some(hold.slides.as_ref()?.record));
        std::iter::once(self.record).chain(sliding).collect()
    }

    /// Changes the shape of the wire, so that it stays attached. `changed` gets the places in `nets` of wires with
    /// another shape, and `bridges` new wires.
    pub fn follow(
        &self,
        motions: &[Motion],
        nets: &mut Nets,
        changed: &mut Vec<usize>,
        bridges: &mut Vec<Vec<At>>,
    ) {
        let moved = |at: At| motions.iter().fold(at, |at, m| m.point(at));
        let Some(place) = nets.wires.iter().position(|(r, ..)| *r == self.record) else {
            return;
        };
        let net = nets.wires[place].3;
        let first = self.points[0];
        let is_shifted = motions.iter().all(|m| matches!(m, Motion::Move { .. }));
        let by = (moved(first).0 - first.0, moved(first).1 - first.1);
        let by = is_shifted.then_some(by);

        let neat = by.and_then(|by| self.stretched(by));
        let neat = neat.filter(|path| nets.choose(net, vec![path.clone()]).is_some());
        let is_neat = neat.is_some();
        // Its other end may have got to what it is attached to.
        let as_moved: Vec<_> = self.points.iter().map(|at| moved(*at)).collect();
        let touches = |hold: &Hold| {
            let mut lines = hold.lines.iter();
            lines.any(|(a, b)| ends(&as_moved).iter().any(|end| on(&[*a, *b], *end)))
        };
        let is_attached = || self.ends.iter().flatten().all(touches);
        let same = || is_attached().then(|| as_moved.clone());
        let same = || same().filter(|path| nets.choose(net, vec![path.clone()]).is_some());
        let other = || {
            let mut ways = WAYS.iter();
            ways.find_map(|way| {
                let path = self.led(&moved, nets, net, *way)?;
                nets.choose(net, vec![path])
            })
        };
        // Without a way, it goes where it is moved to. That isn't accepted in the end.
        let path = neat.or_else(same).or_else(other);
        let mut path = path.unwrap_or_else(|| as_moved.clone());
        for (i, hold) in self.ends.iter().enumerate() {
            let Some(hold) = hold.as_ref().filter(|_| is_neat && path.len() > 2) else {
                continue;
            };
            let (end, corner) = match i {
                0 => (0, 1),
                _ => (path.len() - 1, path.len() - 2),
            };
            let to = path[corner];
            let slide = hold.slides.as_ref();
            // Where a wire ends, the line beside it can belong to either.
            let is_at_end = slide.is_some_and(|slide| on(&[slide.from, hold.at], path[end]));
            if is_at_end && slide.is_some_and(|slide| slide.slide(hold.at, to, nets, changed)) {
                path.remove(end);
            }
        }
        nets.wires[place].2 = Box2d::of(&path);
        nets.wires[place].1 = path.clone();
        if !changed.contains(&place) {
            changed.push(place);
        }

        for Hold { at, slides, .. } in &self.between {
            if on(&path, *at) {
                continue;
            }
            let lines = self.points.windows(2).map(|l| (l[0], l[1]));
            let mut lines = lines.filter(|(a, b)| near(*a, *at) || inside(*at, *a, *b));
            let beside = by.and_then(|by| lines.find_map(|line| sideways(line, *at, by)));
            let beside = beside.filter(|to| on(&path, *to));
            let is_free = |to: &At| nets.choose(net, vec![vec![*at, *to]]).is_some();
            if let Some((to, slide)) = beside.filter(is_free).zip(slides.as_ref())
                && slide.slide(*at, to, nets, changed)
            {
                continue;
            }
            let mut goals: Vec<_> = beside.into_iter().chain([moved(*at)]).collect();
            goals.retain(|goal| on(&path, *goal));
            goals.extend(path.windows(2).map(|line| nearest(line, *at)));
            let route = WAYS.iter().find_map(|way| {
                let mut goals = goals.iter();
                goals.find_map(|to| nets.route(net, *at, *to, *way, routes(*at, *to, *way)))
            });
            if let Some(route) = route {
                let bounds = Box2d::of(&route);
                bridges.push(route.clone());
                nets.wires.push((usize::MAX, route, bounds, net));
            }
        }
    }

    /// The wire with its attached ends where they were. The lines there become longer or shorter, or get a corner.
    fn stretched(&self, by: At) -> Option<Vec<At>> {
        let count = self.points.len();
        let (first, last) = (
            (self.points[0], self.points[1]),
            (self.points[count - 2], self.points[count - 1]),
        );
        let moved = |at: At| (at.0 + by.0, at.1 + by.1);
        let mut path = Vec::new();
        match &self.ends[0] {
            Some(hold) => {
                let to = sideways(first, first.0, by)?;
                path.extend([hold.toward(to), to]);
            }
            None => path.push(moved(first.0)),
        }
        path.extend(self.points[1..count - 1].iter().map(|at| moved(*at)));
        match &self.ends[1] {
            Some(hold) => {
                let to = sideways(last, last.1, by)?;
                path.extend([to, hold.toward(to)]);
            }
            None => path.push(moved(last.1)),
        }
        let path = simplify(path);
        // Nothing would be left of it.
        (path.first() != path.last()).then_some(path)
    }

    /// The wire where it is moved to, with lines from there to where its ends are attached.
    fn led(&self, moved: &impl Fn(At) -> At, nets: &Nets, net: usize, way: Way) -> Option<Vec<At>> {
        let lead = |hold: &Option<Hold>| {
            let Some(hold) = hold else {
                return Some(Vec::new());
            };
            let to = moved(hold.at);
            nets.route(net, hold.at, to, way, routes(hold.at, to, way))
        };
        let [start, end] = [lead(&self.ends[0])?, lead(&self.ends[1])?];
        let middle = self.points.iter().map(|at| moved(*at));
        let path = start.into_iter().chain(middle);
        let path = simplify(path.chain(end.into_iter().rev()).collect());
        (path.first() != path.last()).then_some(path)
    }
}

/// What was connected on a sheet before a drag, to compare with what is connected after it.
pub(crate) struct Before {
    nets: Nets,
    moving: BTreeSet<usize>,
    /// Where the automatic dots belong.
    dots: Vec<At>,
    /// For each wire of these, whether it moves.
    wires: Vec<bool>,
    spots: Vec<Spot>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A pin, a port and the like.
    Firm,
    Mark,
    /// Dots only join others.
    Dot,
}

struct Spot {
    record: usize,
    /// The number of the place among those of the record.
    place: usize,
    role: Role,
    moves: bool,
}

/// All places of a sheet where something other than a wire connects.
fn spots(
    sheet: &Sheet,
    view: &View,
    moving: &BTreeSet<usize>,
    automatic: &[At],
) -> Vec<(At, Spot)> {
    let mut found = Vec::new();
    for record in 0..view.records.len() {
        let (places, role) = match view.kinds[record] {
            kind::JUNCTION => (vec![location(view, record)], Role::Dot),
            // They come with their symbols.
            kind::SHEET_ENTRY => continue,
            kind if is_mark(kind) => (view.hot_spots(record), Role::Mark),
            _ => (view.hot_spots(record), Role::Firm),
        };
        let owner = view.owners[record];
        let moves = moving.contains(&record) || owner.is_some_and(|o| moving.contains(&o));
        for (place, at) in places.into_iter().enumerate() {
            // Altium's own dots follow from the wires, and change only after this.
            let follows = || is_automatic_junction(&sheet.items[record]);
            if role == Role::Dot && automatic.iter().any(|dot| near(*dot, at)) && follows() {
                continue;
            }
            let spot = Spot {
                record,
                place,
                role,
                moves,
            };
            found.push((at, spot));
        }
    }
    found
}

impl Before {
    /// `None` if only labels and markers move, which are put elsewhere on purpose.
    pub fn of(sheet: &Sheet, records: &[usize], dots: &[At]) -> Option<Self> {
        let mut moving = sheet.roots(records);
        moving.retain(|r| !is_automatic_junction(&sheet.items[*r]));
        if moving.iter().all(|r| is_mark(sheet.items[*r].kind())) {
            return None;
        }
        let view = View::of(sheet);
        let wires = view.wires();
        let found = spots(sheet, &view, &moving, dots).into_iter();
        let (places, spots): (Vec<_>, Vec<_>) = found.unzip();
        let places: Vec<_> = places.into_iter().map(|at| (at, false)).collect();
        Some(Self {
            dots: dots.to_vec(),
            nets: Nets::of(&wires, &places),
            wires: wires.iter().map(|(r, _)| moving.contains(r)).collect(),
            spots,
            moving,
        })
    }

    /// Whether what moved is still connected to all that stayed, and to nothing else.
    pub fn is_kept(&self, sheet: &Sheet) -> bool {
        let view = View::of(sheet);
        let found = spots(sheet, &view, &self.moving, &self.dots).into_iter();
        let (places, spots): (Vec<_>, Vec<_>) = found.unzip();
        let places: Vec<_> = places.into_iter().map(|at| (at, false)).collect();
        let now = Nets::of(&view.wires(), &places);

        // The nets of each thing, before and now.
        let mut pairs = Vec::new();
        // For the nets before: whether something moved, whether something stayed, and how much there was.
        let mut about = BTreeMap::<usize, (bool, bool, usize)>::new();
        for ((record, .., net), moves) in self.nets.wires.iter().zip(&self.wires) {
            let own = about.entry(*net).or_default();
            *own = (own.0 || *moves, own.1 || !*moves, own.2 + 1);
            let wire = now.wires.iter().find(|(r, ..)| r == record);
            pairs.push((*net, wire.map(|w| w.3)));
        }
        for ((_, net, _), spot) in self.nets.spots.iter().zip(&self.spots) {
            if spot.role == Role::Dot {
                continue;
            }
            let own = about.entry(*net).or_default();
            own.0 |= spot.role == Role::Firm && spot.moves;
            own.1 |= !spot.moves;
            own.2 += 1;
            let mut same = spots.iter().zip(&now.spots);
            let same = same.find(|(s, _)| (s.record, s.place) == (spot.record, spot.place));
            pairs.push((*net, same.map(|(_, (_, net, _))| *net)));
        }
        let held = about.iter().filter(|(_, own)| own.0 && own.1);
        held.into_iter().all(|(net, _)| {
            let mut own = pairs.iter().filter(|(before, _)| before == net);
            let Some((_, Some(first))) = own.next() else {
                return false;
            };
            // Something that was on its own, such as a free pin, may be connected by the drag.
            own.all(|(_, now)| *now == Some(*first))
                && !pairs.iter().any(|(before, now)| {
                    before != net && *now == Some(*first) && about[before].2 > 1
                })
        })
    }
}

/// Net labels where wires cross that nothing else joins. They would connect these without a dot to show it.
pub(crate) struct Crossings(Vec<Crossing>);

struct Crossing {
    /// The records of the label and the wires.
    records: Vec<usize>,
    /// The same by what they look like, because records get other numbers when some are removed.
    at: At,
    text: String,
}

impl Crossings {
    pub fn of(sheet: &Sheet) -> Self {
        let labels = sheet.items.iter().enumerate();
        let labels = labels.filter(|(_, item)| item.kind() == kind::NET_LABEL);
        let labels: Vec<_> = labels
            .filter_map(|(record, item)| Some((record, item.params()?)))
            .collect();
        let wires = sheet.items.iter().enumerate();
        let wires = wires.filter(|(_, item)| item.kind() == kind::WIRE);
        let wires = wires.filter_map(|(record, item)| Some((record, path(&item.params()?))));
        let wires: Vec<_> = wires.filter(|(_, wire)| wire.len() > 1).collect();
        let boxes: Vec<_> = wires.iter().map(|(_, wire)| Box2d::of(wire)).collect();
        let crossed = labels.into_iter().filter_map(|(record, label)| {
            let of = |key: &str| fields::length(&label, key);
            let at = (of("Location.X"), of("Location.Y"));
            let below = (0..wires.len()).filter(|&i| boxes[i].contains(at) && on(&wires[i].1, at));
            let below: Vec<_> = below.collect();
            let text = label.get("Text").unwrap_or_default();
            (below.len() > 1).then_some((record, at, text, below))
        });
        let crossed: Vec<_> = crossed.collect();
        if crossed.is_empty() {
            return Self(Vec::new());
        }
        let view = View::of(sheet);
        let firm = (0..view.records.len()).filter(|i| !is_mark(view.kinds[*i]));
        let mut spots: Vec<_> = firm.flat_map(|i| view.hot_spots(i)).collect();
        let dots = (0..view.records.len()).filter(|i| view.kinds[*i] == kind::JUNCTION);
        spots.extend(dots.map(|i| location(&view, i)));
        let spots: Vec<_> = spots.into_iter().map(|at| (at, false)).collect();
        let nets = Nets::of(&wires, &spots);
        let found = crossed.into_iter().filter_map(|(label, at, text, below)| {
            let apart = below
                .iter()
                .any(|i| nets.wires[*i].3 != nets.wires[below[0]].3);
            let records = std::iter::once(label).chain(below.iter().map(|i| wires[*i].0));
            let records = records.collect();
            apart.then_some(Crossing { records, at, text })
        });
        Self(found.collect())
    }

    /// The name on the first label that wasn't at such a place before.
    pub fn new_since(&self, before: &Self) -> Option<&str> {
        let is_same = |now: &Crossing, old: &Crossing| {
            now.records == old.records || near(now.at, old.at) && now.text == old.text
        };
        let mut all = self.0.iter();
        let new = all.find(|now| !before.0.iter().any(|old| is_same(now, old)))?;
        Some(&new.text)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
