//! Tracks and arcs along the shape of a board: for the tool that cuts it out, or for a keepout.

use serde::{Deserialize, Serialize};

use super::shape::{Arc, Side, corners_of, gap};
use super::{Board, Id, build, kind};
use crate::edit::{Fault, FieldValue};
use crate::footprint::Shape;
use crate::library::Outcomes;
use crate::{ItemKind, NewItem, layers};

type At = [f64; 2];

/// What Create Primitives From Board Shape asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineTracks {
    pub layer: i32,
    pub width: f64,
    /// Whether to go around the cutouts as well.
    pub cutouts: bool,
    /// Whether they are beside the edge and touch it, as a tool that cuts the board out goes. Otherwise their middle is on
    /// the edge.
    pub outside: bool,
    /// Whether tracks and arcs go that are on the layer, and belong to nothing.
    pub replace: bool,
}

/// Shorter than this is nothing, in mils.
const SHORT: f64 = 0.01;
/// How exactly the way of the tool has to keep its distance, in mils.
const EXACT: f64 = 0.05;
/// Sides that are shorter than this were left by accident, often going backwards. No tool follows them.
const CRUMB: f64 = 0.4;

/// A track or an arc on its way around.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Piece {
    Line(At, At),
    /// From an angle, by how far it turns to the left, both in degrees.
    Arc {
        center: At,
        radius: f64,
        start: f64,
        turn: f64,
    },
}

fn on_circle(center: At, radius: f64, degrees: f64) -> At {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [center[0] + radius * cos, center[1] + radius * sin]
}

fn angle(center: At, at: At) -> f64 {
    (at[1] - center[1]).atan2(at[0] - center[0]).to_degrees()
}

impl Piece {
    fn of(side: &Side) -> Self {
        let Some(Arc {
            center,
            radius,
            start,
            end,
        }) = side.arc
        else {
            return Self::Line(side.from, side.to);
        };
        let turn = (end - start).rem_euclid(360.0);
        let turn = if turn < 1e-6 { 360.0 } else { turn };
        // Angles always go counterclockwise, whichever way the side does.
        let far = |degrees: f64| gap(on_circle(center, radius, degrees), side.from);
        let (start, turn) = match far(start) <= far(end) {
            true => (start, turn),
            false => (end, -turn),
        };
        Self::Arc {
            center,
            radius,
            start,
            turn,
        }
    }

    fn ends(&self) -> [At; 2] {
        match *self {
            Self::Line(from, to) => [from, to],
            Self::Arc {
                center,
                radius,
                start,
                turn,
            } => [start, start + turn].map(|a| on_circle(center, radius, a)),
        }
    }

    /// Which way it goes at its start and at its end.
    fn directions(&self) -> [At; 2] {
        match *self {
            Self::Line(from, to) => {
                let length = gap(from, to).max(1e-12);
                [[(to[0] - from[0]) / length, (to[1] - from[1]) / length]; 2]
            }
            Self::Arc { start, turn, .. } => {
                [start, start + turn].map(|a| on_circle([0.0; 2], 1.0, a + 90.0 * turn.signum()))
            }
        }
    }

    /// The same, further to the right by a distance. `None` for an arc that would have no radius left.
    fn beside(&self, by: f64) -> Option<Self> {
        Some(match *self {
            Self::Line(from, to) => {
                let [x, y] = self.directions()[0];
                let moved = |p: At| [p[0] + y * by, p[1] - x * by];
                Self::Line(moved(from), moved(to))
            }
            Self::Arc {
                center,
                radius,
                start,
                turn,
            } => {
                let radius = radius + by * turn.signum();
                (radius > SHORT).then_some(Self::Arc {
                    center,
                    radius,
                    start,
                    turn,
                })?
            }
        })
    }

    /// How much of it is before a point that is on its line or circle: 0 at its start and 1 at its end.
    fn part(&self, at: At) -> f64 {
        match *self {
            Self::Line(from, to) => {
                let along = [to[0] - from[0], to[1] - from[1]];
                let far = (at[0] - from[0]) * along[0] + (at[1] - from[1]) * along[1];
                far / along[0].hypot(along[1]).powi(2).max(1e-12)
            }
            Self::Arc {
                center,
                start,
                turn,
                ..
            } => {
                let far = ((angle(center, at) - start) * turn.signum()).rem_euclid(360.0);
                // A little before the start isn't nearly a whole circle after it.
                let over = far > (turn.abs() + 360.0) / 2.0;
                (if over { far - 360.0 } else { far }) / turn.abs()
            }
        }
    }

    /// Leaves only what is between two parts.
    fn cut(&self, from: f64, to: f64) -> Self {
        match *self {
            Self::Line(a, b) => {
                let at = |part: f64| [0, 1].map(|i| a[i] + (b[i] - a[i]) * part);
                Self::Line(at(from), at(to))
            }
            Self::Arc {
                center,
                radius,
                start,
                turn,
            } => Self::Arc {
                center,
                radius,
                start: start + turn * from,
                turn: turn * (to - from),
            },
        }
    }

    fn length(&self) -> f64 {
        match *self {
            Self::Line(from, to) => gap(from, to),
            Self::Arc { radius, turn, .. } => radius * turn.to_radians().abs(),
        }
    }

    fn distance(&self, at: At) -> f64 {
        let part = self.part(at);
        if let (Self::Arc { center, radius, .. }, true) = (self, (0.0..=1.0).contains(&part)) {
            return (gap(*center, at) - radius).abs();
        }
        let near = match self {
            Self::Line(..) => self.cut(0.0, part.clamp(0.0, 1.0)).ends()[1],
            Self::Arc { .. } => {
                let [from, to] = self.ends();
                if gap(from, at) < gap(to, at) {
                    from
                } else {
                    to
                }
            }
        };
        gap(near, at)
    }

    /// Points along it, with both ends.
    fn samples(&self) -> Vec<At> {
        let count = match self {
            Self::Line(..) => 4,
            Self::Arc { turn, .. } => 2 + (turn.abs() / 15.0) as usize,
        };
        let at = |i: usize| self.cut(0.0, i as f64 / count as f64).ends()[1];
        (0..=count).map(at).collect()
    }

    /// Where the lines or circles of two cross.
    fn crossings(&self, other: &Self) -> Vec<At> {
        match (*self, *other) {
            (Self::Line(a, b), Self::Line(c, d)) => {
                let (p, q) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
                let turn = p[0] * q[1] - p[1] * q[0];
                if turn.abs() < 1e-9 * p[0].hypot(p[1]) * q[0].hypot(q[1]) {
                    return Vec::new();
                }
                let part = ((c[0] - a[0]) * q[1] - (c[1] - a[1]) * q[0]) / turn;
                vec![[a[0] + p[0] * part, a[1] + p[1] * part]]
            }
            (Self::Line(a, b), Self::Arc { center, radius, .. })
            | (Self::Arc { center, radius, .. }, Self::Line(a, b)) => {
                let length = gap(a, b).max(1e-12);
                let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
                let to = [center[0] - a[0], center[1] - a[1]];
                let far = to[0] * along[0] + to[1] * along[1];
                let off = to[0] * along[1] - to[1] * along[0];
                let half = (radius * radius - off * off).max(0.0).sqrt();
                if off.abs() > radius + EXACT {
                    return Vec::new();
                }
                let at = |far: f64| [a[0] + along[0] * far, a[1] + along[1] * far];
                vec![at(far - half), at(far + half)]
            }
            (
                Self::Arc { center, radius, .. },
                Self::Arc {
                    center: other,
                    radius: far,
                    ..
                },
            ) => {
                let between = gap(center, other);
                if between < SHORT
                    || between > radius + far + EXACT
                    || between < (radius - far).abs() - EXACT
                {
                    return Vec::new();
                }
                let along = (between * between + radius * radius - far * far) / (2.0 * between);
                let half = (radius * radius - along * along).max(0.0).sqrt();
                let [x, y] = [0, 1].map(|i| (other[i] - center[i]) / between);
                let at = |half: f64| {
                    [
                        center[0] + x * along - y * half,
                        center[1] + y * along + x * half,
                    ]
                };
                vec![at(half), at(-half)]
            }
        }
    }

    fn item(&self, how: &OutlineTracks) -> NewItem {
        let (kind, points) = match *self {
            Self::Line(from, to) => (ItemKind::Track, vec![from, to]),
            Self::Arc {
                center,
                radius,
                turn,
                ..
            } => {
                let [from, to] = self.ends();
                let edge = on_circle(center, radius, 0.0);
                match turn.abs() >= 360.0 - 1e-6 {
                    true => (ItemKind::FullCircle, vec![center, edge]),
                    false if turn > 0.0 => (ItemKind::Arc, vec![center, edge, from, to]),
                    false => (ItemKind::Arc, vec![center, edge, to, from]),
                }
            }
        };
        let mut fields = vec![
            ("Layer".to_owned(), FieldValue::Choice(how.layer)),
            ("Width".to_owned(), FieldValue::Length(how.width)),
        ];
        if how.layer == layers::KEEP_OUT {
            fields.push(("Keepout".to_owned(), FieldValue::Flag(true)));
        }
        NewItem {
            kind,
            points,
            motions: Vec::new(),
            fields,
        }
    }
}

/// The way around an outline.
fn way_around(sides: &[Side]) -> Vec<Piece> {
    let pieces = sides.iter().map(Piece::of);
    // Some outlines have corners twice.
    pieces.filter(|p| p.length() >= SHORT).collect()
}

/// Leaves out crumbs, by making the straight side before or after them reach as far.
fn without_crumbs(mut pieces: Vec<Piece>) -> Vec<Piece> {
    let mut at = 0;
    while pieces.len() > 3 && at < pieces.len() {
        let count = pieces.len();
        let (before, after) = ((at + count - 1) % count, (at + 1) % count);
        let [start, end] = pieces[at].ends();
        let is_crumb = |p: &Piece| p.length() < CRUMB;
        match (pieces[before], pieces[after]) {
            _ if !is_crumb(&pieces[at]) => {
                at += 1;
                continue;
            }
            (_, Piece::Line(_, to)) => pieces[after] = Piece::Line(start, to),
            (Piece::Line(from, _), _) => pieces[before] = Piece::Line(from, end),
            (_, next) if is_crumb(&next) => pieces[after] = Piece::Line(start, next.ends()[1]),
            _ if gap(start, end) < SHORT => {}
            _ => {
                at += 1;
                continue;
            }
        }
        pieces.remove(at);
        // What was before it may be one now.
        at = 0;
    }
    pieces.retain(|p| p.length() >= SHORT);
    pieces
}

/// More than 0 if it goes counterclockwise.
fn area(pieces: &[Piece]) -> f64 {
    let points: Vec<At> = pieces.iter().flat_map(Piece::samples).collect();
    let next = points.iter().cycle().skip(1);
    let twice = points.iter().zip(next);
    twice.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum()
}

/// The way of a tool beside an outline: outside of it, or inside. It goes around corners at the same distance. `None` if
/// it doesn't fit in somewhere.
fn beside(outline: &[Piece], by: f64, is_outside: bool) -> Option<Vec<Piece>> {
    // What is to the right is outside, if it goes counterclockwise.
    let by = if (area(outline) > 0.0) == is_outside {
        by
    } else {
        -by
    };
    let count = outline.len();
    let moved: Vec<_> = outline.iter().map(|p| p.beside(by)).collect();
    // Arcs that are left out are where the tool doesn't get into a round corner. Those beside them meet instead.
    let kept: Vec<usize> = (0..count).filter(|n| moved[*n].is_some()).collect();
    let mut pieces: Vec<Piece> = moved.iter().copied().flatten().collect();
    if let [Piece::Arc { turn, .. }] = pieces[..]
        && turn.abs() >= 360.0 - 1e-6
    {
        return Some(pieces);
    }
    if pieces.len() < 2 {
        return None;
    }
    let mut arcs = Vec::new();
    for own in 0..pieces.len() {
        let next = (own + 1) % pieces.len();
        let ([_, end], [begin, _]) = (pieces[own].ends(), pieces[next].ends());
        if gap(end, begin) < SHORT {
            continue;
        }
        let is_beside = (kept[own] + 1) % count == kept[next];
        let (a, b) = (outline[kept[own]], outline[kept[next]]);
        let turn = turn_between(&a, &b, by.abs());
        if is_beside && turn * by > 0.0 {
            let center = b.ends()[0];
            let start = angle(center, end);
            let turn = (angle(center, begin) - start) * by.signum();
            let turn = turn.rem_euclid(360.0) * by.signum();
            arcs.push((
                own,
                Piece::Arc {
                    center,
                    radius: by.abs(),
                    start,
                    turn,
                },
            ));
            continue;
        }
        let (one, other) = (pieces[own], pieces[next]);
        let is_on = |at: &At| {
            let slack = |p: &Piece| EXACT / p.length().max(EXACT);
            let (a, b) = (one.part(*at), other.part(*at));
            a > -slack(&one)
                && a < 1.0 + slack(&one)
                && b > -slack(&other)
                && b < 1.0 + slack(&other)
        };
        let corner = b.ends()[0];
        let all = one.crossings(&other).into_iter().filter(is_on);
        let at = all.min_by(|a, b| gap(*a, corner).total_cmp(&gap(*b, corner)))?;
        pieces[own] = one.cut(0.0, one.part(at));
        pieces[next] = other.cut(other.part(at), 1.0);
    }
    for (after, arc) in arcs.into_iter().rev() {
        pieces.insert(after + 1, arc);
    }
    pieces.retain(|p| p.length() >= SHORT);
    // Somewhere else, the tool may come too close: in a slot that is narrower than it.
    let is_clear = |at: &At| {
        let near = outline.iter().map(|p| p.distance(*at));
        near.fold(f64::INFINITY, f64::min) > by.abs() - EXACT
    };
    let is_right = pieces
        .iter()
        .flat_map(Piece::samples)
        .all(|at| is_clear(&at));
    is_right.then_some(pieces)
}

/// How much the way turns to the left where one piece ends and the next begins, as a sine.
fn turn_between(one: &Piece, next: &Piece, step: f64) -> f64 {
    let ([_, out], [into, _]) = (one.directions(), next.directions());
    let cross = |a: At, b: At| a[0] * b[1] - a[1] * b[0];
    if out[0] * into[0] + out[1] * into[1] > -0.99 {
        return cross(out, into);
    }
    // It goes back nearly the same way. Which side that is on only shows a little further away.
    let part = |p: &Piece| (step / p.length().max(EXACT)).min(0.5);
    let corner = next.ends()[0];
    let before = one.cut(0.0, 1.0 - part(one)).ends()[1];
    let after = next.cut(0.0, part(next)).ends()[1];
    let to = |from: At, to: At| [to[0] - from[0], to[1] - from[1]];
    cross(to(before, corner), to(corner, after)) / step
}

impl Board<'_> {
    /// Puts tracks and arcs along the shape of the board. Returns the new ones.
    pub fn trace_shape(&mut self, how: &OutlineTracks) -> Outcomes<Vec<Id>> {
        if !how.width.is_finite() || how.width < 0.1 {
            return Err(Fault::Field("This width".to_owned()));
        }
        let mut outlines = vec![(without_crumbs(way_around(&self.border_sides()?)), true)];
        if how.cutouts {
            let cutouts = self.cutouts()?;
            let cutouts = cutouts
                .iter()
                .map(|sides| without_crumbs(way_around(sides)));
            // Some boards have cutouts that nobody can see.
            let cutouts = cutouts.filter(|c| c.iter().any(|p| p.length() >= CRUMB));
            outlines.extend(cutouts.map(|outline| (outline, false)));
        }
        let mut things = Vec::new();
        for (outline, is_outside) in outlines {
            let pieces = match how.outside {
                true => beside(&outline, how.width / 2.0, is_outside).ok_or(Fault::Tool)?,
                false => outline,
            };
            for piece in pieces {
                let mut thing = build(&piece.item(how))?;
                thing.set_links(None, None, None);
                things.push(thing);
            }
        }
        if how.replace {
            let old = self.free_lines(how.layer)?;
            self.remove(&old)?;
        }
        self.add(things)
    }

    /// The tracks and arcs on a layer that belong to no net, component or polygon.
    fn free_lines(&mut self, layer: i32) -> Outcomes<Vec<Id>> {
        let mut found = Vec::new();
        for (kind, storage) in [(kind::TRACK, "Tracks6"), (kind::ARC, "Arcs6")] {
            for (at, record) in self.list(storage)?.items.iter().enumerate() {
                let shape = Shape(record.clone());
                // Three links of two bytes. The lines along planes have another number in one.
                let is_free = shape.main().get(3..9) == Some(&[0xFF; 6]);
                if is_free && shape.whole_layer() == layer {
                    found.push(Id(kind, at));
                }
            }
        }
        Ok(found)
    }

    /// The outlines of the holes in the board.
    fn cutouts(&mut self) -> Outcomes<Vec<Vec<Side>>> {
        let twins: Vec<_> = self.list("ShapeBasedRegions6")?.items.clone();
        let mut found = Vec::new();
        for (at, record) in self.list("Regions6")?.items.iter().enumerate() {
            let shape = Shape(record.clone());
            let is_cutout = shape.fields().and_then(|f| f.get("ISBOARDCUTOUT"));
            if is_cutout.is_none_or(|v| v.trim() != "TRUE") {
                continue;
            }
            let twin = twins.get(at).map(|r| Shape(r.clone()));
            let sides = twin.as_ref().and_then(corners_of);
            found.push(sides.ok_or(Fault::Unreadable)?);
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: At, to: At) -> Piece {
        Piece::Line(from, to)
    }

    fn ring(points: &[At]) -> Vec<Piece> {
        let next = points.iter().cycle().skip(1);
        points.iter().zip(next).map(|(a, b)| line(*a, *b)).collect()
    }

    /// The largest and the smallest distance from the way of a tool to the outline.
    fn distances(outline: &[Piece], way: &[Piece]) -> [f64; 2] {
        let near = |at: &At| {
            let all = outline.iter().map(|p| p.distance(*at));
            all.fold(f64::INFINITY, f64::min)
        };
        let all: Vec<f64> = way
            .iter()
            .flat_map(Piece::samples)
            .map(|at| near(&at))
            .collect();
        let least = all.iter().copied().fold(f64::INFINITY, f64::min);
        [least, all.into_iter().fold(0.0, f64::max)]
    }

    fn is_closed(way: &[Piece]) -> bool {
        let next = way.iter().cycle().skip(1);
        way.iter()
            .zip(next)
            .all(|(a, b)| gap(a.ends()[1], b.ends()[0]) < 1e-6)
    }

    #[test]
    fn a_tool_keeps_its_distance() {
        // An L, whose inner corner is at 40, 40.
        let shape = ring(&[
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 40.0],
            [40.0, 40.0],
            [40.0, 100.0],
            [0.0, 100.0],
        ]);
        let turned: Vec<Piece> = ring(&[
            [0.0, 100.0],
            [40.0, 100.0],
            [40.0, 40.0],
            [100.0, 40.0],
            [100.0, 0.0],
            [0.0, 0.0],
        ]);
        for shape in [shape, turned] {
            let way = beside(&shape, 10.0, true).unwrap();
            assert!(is_closed(&way), "{way:?}");
            // Six sides, and an arc around each of the five corners that point outwards.
            assert_eq!(way.len(), 11);
            let [least, most] = distances(&shape, &way);
            // In the inner corner it is ten from both sides, and so further from the corner itself.
            assert!(
                (least - 10.0).abs() < 1e-9 && (most - 10.0).abs() < 1e-9,
                "{least} {most}"
            );
            let length: f64 = way.iter().map(Piece::length).sum();
            let wanted =
                400.0 + 10.0 * (2.0 * std::f64::consts::PI + std::f64::consts::FRAC_PI_2) - 20.0;
            assert!((length - wanted).abs() < 1e-9, "{length} {wanted}");
            // On the inside there is one arc, at the corner that points inwards there.
            let way = beside(&shape, 10.0, false).unwrap();
            assert!(is_closed(&way));
            assert_eq!(way.len(), 7);
        }
    }

    #[test]
    fn round_corners_stay_round_or_vanish() {
        let round = |radius: f64| Piece::Arc {
            center: [100.0 - radius, 100.0 - radius],
            radius,
            start: 0.0,
            turn: 90.0,
        };
        let shape = |r: f64| {
            vec![
                line([0.0, 0.0], [100.0, 0.0]),
                line([100.0, 0.0], [100.0, 100.0 - r]),
                round(r),
                line([100.0 - r, 100.0], [0.0, 100.0]),
                line([0.0, 100.0], [0.0, 0.0]),
            ]
        };
        let way = beside(&shape(20.0), 10.0, true).unwrap();
        assert!(way.contains(&Piece::Arc {
            center: [80.0, 80.0],
            radius: 30.0,
            start: 0.0,
            turn: 90.0
        }));
        assert!(is_closed(&way));
        // Inside, a tool that is larger than the corner goes past it.
        let way = beside(&shape(5.0), 10.0, false).unwrap();
        assert!(is_closed(&way) && way.len() == 4, "{way:?}");
        assert!(distances(&shape(5.0), &way)[0] > 10.0 - 1e-9);
        let way = beside(&shape(20.0), 10.0, false).unwrap();
        assert!(is_closed(&way) && way.len() == 5);
    }

    #[test]
    fn sharp_ends_are_gone_around_or_left_out() {
        // Between two lines and a round side that touches both: a corner that was cut out of a board.
        let round = Piece::Arc {
            center: [200.0, 200.0],
            radius: 200.0,
            start: 270.0,
            turn: -90.0,
        };
        let shape = [
            line([200.0, 0.0], [0.0, 0.0]),
            line([0.0, 0.0], [0.0, 200.0]),
            Piece::Arc {
                center: [200.0, 200.0],
                radius: 200.0,
                start: 180.0,
                turn: 90.0,
            },
        ];
        let way = beside(&shape, 6.0, false).unwrap();
        assert!(is_closed(&way) && way.len() == 3, "{way:?}");
        assert!(distances(&shape, &way)[0] > 6.0 - 1e-6);
        // From outside, the tool goes around all three corners.
        let way = beside(&shape, 6.0, true).unwrap();
        assert!(is_closed(&way) && way.len() == 6, "{way:?}");
        // The other way around is the same.
        let shape = [
            line([0.0, 200.0], [0.0, 0.0]),
            line([0.0, 0.0], [200.0, 0.0]),
            round,
        ];
        assert_eq!(beside(&shape, 6.0, false).unwrap().len(), 3);
        assert_eq!(beside(&shape, 6.0, true).unwrap().len(), 6);
    }

    #[test]
    fn crumbs_are_no_corners() {
        let shape = ring(&[
            [0.0, 0.0],
            [100.0, 0.0],
            // A little back, as in some real cutouts.
            [100.0, 100.0],
            [99.9, 99.8],
            [100.0, 100.1],
            [0.0, 100.1],
        ]);
        let shape = without_crumbs(shape);
        assert_eq!(shape.len(), 4, "{shape:?}");
        assert!(is_closed(&shape));
        assert_eq!(beside(&shape, 10.0, false).unwrap().len(), 4);
    }

    #[test]
    fn a_tool_that_does_not_fit_is_refused() {
        // A slot of 15 from above, down to 50.
        let shape = ring(&[
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 100.0],
            [60.0, 100.0],
            [60.0, 50.0],
            [45.0, 50.0],
            [45.0, 100.0],
            [0.0, 100.0],
        ]);
        assert!(beside(&shape, 7.0, true).is_some());
        assert_eq!(beside(&shape, 8.0, true), None);
        // A hole that is as large as the tool, and one that is larger.
        let circle = |radius: f64| Piece::Arc {
            center: [5.0, 5.0],
            radius,
            start: 0.0,
            turn: 360.0,
        };
        assert_eq!(beside(&[circle(10.0)], 10.0, false), None);
        assert_eq!(beside(&[circle(10.0)], 4.0, false), Some(vec![circle(6.0)]));
    }
}
