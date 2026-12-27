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
    let along = fields::int(entry, "DistanceFromTop").checked_mul(ENTRY_STEP)?;
    Some(match fields::int(entry, "Side") {
        1 => (x + of("XSize"), y - along),
        2 => (x + along, y),
        3 => (x + along, y - of("YSize")),
        _ => (x, y - along),
    })
}

/// The points of a wire or bus.
fn path(params: &Params) -> Vec<At> {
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Stays,
    /// Nothing else is on the line up to the next corner, so it can move as well.
    Moves,
    /// Something else is, so the line stays and the wire gets longer.
    Extends,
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
            let on = |at: At| near(at, from) || inside(at, from, next);
            // Ends of other wires count unless they follow as well.
            let others = wires.iter().filter(|(i, _)| *i != wire);
            let mut ends = others.flat_map(|(_, w)| [w[0], w[w.len() - 1]]);
            let shared = fixed.iter().any(|&at| on(at))
                || ends.any(|at| on(at) && !tied(at))
                || crossing(from, wire);
            if shared { End::Extends } else { End::Moves }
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
        }
    }

    /// Brings wires along with what they were attached to.
    pub(super) fn follow(&mut self, ties: &Ties, motions: &[Motion]) {
        let moved = |at: At| motions.iter().fold(at, |at, m| m.point(at));
        let only_moved = motions.iter().all(|m| matches!(m, Motion::Move { .. }));
        for &(record, first, last) in &ties.wires {
            let mut points = self.items[record].handles();
            let whole = only_moved && ties.free.contains(&record);
            if whole && (first, last) == (End::Moves, End::Moves) {
                points.iter_mut().for_each(|p| *p = moved(*p));
            } else {
                points = drag_end(points, first, moved);
                points.reverse();
                points = drag_end(points, last, moved);
                points.reverse();
            }
            self.items[record].change(|p| set_path(p, &points));
        }
        let bridges: Vec<_> = ties
            .gaps
            .iter()
            .filter(|&&at| moved(at) != at)
            .filter_map(|&at| super::new::wire(&bridge(moved(at), at)))
            .collect();
        self.add(bridges);
    }
}

/// The points from one place to another, going straight up or across.
fn bridge(from: At, to: At) -> Vec<At> {
    if from.0 == to.0 || from.1 == to.1 {
        vec![from, to]
    } else {
        vec![from, (from.0, to.1), to]
    }
}

/// Moves the first point of a wire and keeps its lines straight up or across.
fn drag_end(mut points: Vec<At>, end: End, moved: impl Fn(At) -> At) -> Vec<At> {
    let (from, next) = (points[0], points[1]);
    let to = moved(from);
    match end {
        End::Stays => return points,
        End::Extends => {
            let mut extended = bridge(to, from);
            extended.extend(&points[1..]);
            return simplify(extended);
        }
        End::Moves => {}
    }
    let across = from.1 == next.1;
    let up = from.0 == next.0;
    let straight = to.1 == next.1 || to.0 == next.0;
    if across == up || straight {
        points[0] = to;
    } else {
        // Go straight on from where it was, then turn the corner.
        let corner = if across {
            (to.0, next.1)
        } else {
            (next.0, to.1)
        };
        points[0] = corner;
        points.insert(0, to);
    }
    simplify(points)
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

    #[test]
    fn dragged_wires_stay_straight() {
        let by = |dx: i32, dy: i32| move |at: At| (at.0 + dx, at.1 + dy);
        let units = |points: &[At]| -> Vec<At> {
            points
                .iter()
                .map(|p| (p.0 * 100_000, p.1 * 100_000))
                .collect()
        };
        let wire = units(&[(0, 0), (10, 0)]);
        // Along the wire only its length changes.
        let longer = drag_end(wire.clone(), End::Moves, by(-500_000, 0));
        assert_eq!(longer, units(&[(-5, 0), (10, 0)]));
        // Across it a corner appears.
        let bent = drag_end(wire, End::Moves, by(0, 500_000));
        assert_eq!(bent, units(&[(0, 5), (0, 0), (10, 0)]));
        // And goes away again.
        let back = drag_end(bent, End::Moves, by(0, -500_000));
        assert_eq!(back, units(&[(0, 0), (10, 0)]));
    }
}
