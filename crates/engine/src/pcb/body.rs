//! The shape of a board from a 3D body.

use super::shape::{Arc, Side, corners_of, gap, points};
use super::{Board, IN_COMPONENT, Id, kind};
use crate::board::{largest_level, pour::area_of};
use crate::edit::Fault;
use crate::footprint::model;
use crate::library::Outcomes;

type At = [f64; 2];

/// Models are read with curves as short sides, which are this close to them at most, in mils. Longer ones are straight.
const SAGITTA: f64 = 0.8;
/// How exactly the corners of short sides are on their curve, in mils.
const EXACT: f64 = 0.05;
/// Fewer short sides than this could be meant to be straight.
const LEAST: usize = 4;

impl Board<'_> {
    /// The outline of the largest body of a component.
    pub(super) fn sides_of_component(&mut self, component: usize) -> Outcomes<Vec<Side>> {
        let own = self.members(IN_COMPONENT, component)?;
        let mut largest: Option<(f64, Vec<Side>)> = None;
        for body in own.into_iter().filter(|id| id.0 == kind::BODY) {
            // Another body may have a face when this one has none.
            let Ok(sides) = self.sides_of_body(body) else {
                continue;
            };
            let area = area_of(&points(&sides)).abs();
            if largest.as_ref().is_none_or(|(most, _)| area > *most) {
                largest = Some((area, sides));
            }
        }
        largest.map(|(_, sides)| sides).ok_or(Fault::Face)
    }

    /// The outline of a body. One with a model has that of the model's largest flat face that is level, because its own
    /// outline is only a box around it.
    pub(super) fn sides_of_body(&mut self, id: Id) -> Outcomes<Vec<Side>> {
        let thing = self.thing(id)?;
        if !thing.shape.has_step() {
            let sides = thing.twin.as_ref().and_then(corners_of);
            let mut sides = sides.ok_or(Fault::Unreadable)?;
            sides.retain(|s| s.arc.is_some() || gap(s.from, s.to) > EXACT);
            // Some libraries have bodies that are only a line.
            let is_area = sides.len() > 2 || sides.iter().any(|s| s.arc.is_some());
            return is_area.then_some(sides).ok_or(Fault::Face);
        }
        let stand = thing.shape.stand().ok_or(Fault::NoModel)?;
        let streams = &self.package.contents().streams;
        let stream = |path: &str| {
            let bytes = self.streams.get(path).or_else(|| streams.get(path));
            bytes.map(Vec::as_slice)
        };
        let model = model::model_in(stream, "/Models", &stand.id).ok_or(Fault::NoModel)?;
        let patches = model.patches.iter();
        let triangles = patches.flat_map(|p| p.points.as_chunks::<3>().0);
        let placed = triangles.map(|t| t.map(|p| stand.place(p)));
        let ring = largest_level(placed).ok_or(Fault::Face)?;
        Ok(with_arcs(&without_needless(&ring)))
    }
}

/// How far a point is from the way from one to another.
fn off(from: At, to: At, at: At) -> f64 {
    let length = gap(from, to);
    if length < 1e-9 {
        return gap(from, at);
    }
    let turn = (to[0] - from[0]) * (at[1] - from[1]) - (to[1] - from[1]) * (at[0] - from[0]);
    turn.abs() / length
}

/// Leaves out points in the middle of straight sides, where triangles met.
fn without_needless(ring: &[At]) -> Vec<At> {
    let mut points: Vec<At> = Vec::new();
    for &at in ring {
        if points.last().is_none_or(|last| gap(*last, at) > 1e-3) {
            points.push(at);
        }
    }
    let mut at = 0;
    while points.len() > 3 && at < points.len() {
        let count = points.len();
        let (before, after) = (points[(at + count - 1) % count], points[(at + 1) % count]);
        match off(before, after, points[at]) < 1e-3 {
            true => {
                points.remove(at);
            }
            false => at += 1,
        }
    }
    points
}

/// The center of the circle through three points. `None` if they are on a line.
fn center_of(a: At, b: At, c: At) -> Option<At> {
    let (p, q) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
    let turn = 2.0 * (p[0] * q[1] - p[1] * q[0]);
    if turn.abs() < 1e-9 {
        return None;
    }
    let (one, other) = (p[0] * p[0] + p[1] * p[1], q[0] * q[0] + q[1] * q[1]);
    Some([
        a[0] + (q[1] * one - p[1] * other) / turn,
        a[1] + (p[0] * other - q[0] * one) / turn,
    ])
}

/// How many sides from a corner on are on one curve, and its center.
fn curve_from(points: &[At], first: usize) -> Option<(usize, At)> {
    let count = points.len();
    let at = |n: usize| points[(first + n) % count];
    let center = center_of(at(0), at(1), at(2))?;
    let radius = gap(center, at(0));
    let is_left = |n: usize| {
        let (a, b) = (at(n), at(n + 1));
        (a[0] - center[0]) * (b[1] - center[1]) - (a[1] - center[1]) * (b[0] - center[0]) > 0.0
    };
    let way = is_left(0);
    let is_on = |n: &usize| {
        let half = gap(at(*n), at(n + 1)) / 2.0;
        let sagitta = radius - (radius * radius - half * half).max(0.0).sqrt();
        (gap(center, at(n + 1)) - radius).abs() < EXACT && sagitta < SAGITTA && is_left(*n) == way
    };
    let sides = (0..count).take_while(is_on).count();
    (sides >= LEAST).then_some((sides, center))
}

/// Makes arcs of short sides that are on one circle.
fn with_arcs(points: &[At]) -> Vec<Side> {
    let count = points.len();
    let straight = |n: usize| Side {
        from: points[n % count],
        to: points[(n + 1) % count],
        arc: None,
    };
    // Begins at a corner that is in the middle of no curve.
    let mut is_inside = vec![false; count];
    for first in 0..count {
        let long = curve_from(points, first).map_or(0, |(long, _)| long);
        (1..long).for_each(|n| is_inside[(first + n) % count] = true);
    }
    let Some(start) = is_inside.iter().position(|inside| !inside) else {
        return circle(points);
    };
    let mut sides = Vec::new();
    let mut n = 0;
    while n < count {
        let curve = curve_from(points, (start + n) % count);
        let Some((long, center)) = curve else {
            sides.push(straight(start + n));
            n += 1;
            continue;
        };
        let long = long.min(count - n);
        let (from, to) = (
            points[(start + n) % count],
            points[(start + n + long) % count],
        );
        sides.push(arc(center, from, to, points[(start + n + 1) % count]));
        n += long;
    }
    sides
}

/// An arc from one point to another, which begins toward a third.
fn arc(center: At, from: At, to: At, toward: At) -> Side {
    let turn = (from[0] - center[0]) * (toward[1] - center[1])
        - (from[1] - center[1]) * (toward[0] - center[0]);
    let arc = match turn > 0.0 {
        true => Arc::between(center, from, to),
        false => Arc::between(center, to, from),
    };
    Side {
        from,
        to,
        arc: Some(arc),
    }
}

/// Two halves of a circle, because each side needs two ends.
fn circle(points: &[At]) -> Vec<Side> {
    let half = points.len() / 2;
    let center = center_of(points[0], points[half / 2], points[half]);
    let Some(center) = center.filter(|_| half > 1) else {
        return Vec::new();
    };
    vec![
        arc(center, points[0], points[half], points[1]),
        arc(center, points[half], points[0], points[half + 1]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points along an arc, with its start and without its end.
    fn curve(center: At, radius: f64, from: f64, to: f64, count: usize) -> Vec<At> {
        let at = |i: usize| {
            let angle = (from + (to - from) * i as f64 / count as f64).to_radians();
            [
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
            ]
        };
        (0..count).map(at).collect()
    }

    #[test]
    fn short_sides_become_arcs() {
        let mut points = vec![[0.0, 0.0], [500.0, 0.0], [1000.0, 0.0]];
        points.extend(curve([900.0, 500.0], 100.0, 0.0, 90.0, 10));
        points.extend([[900.0, 600.0], [0.0, 600.0]]);
        for turn in 0..points.len() {
            let mut turned = points.clone();
            turned.rotate_left(turn);
            let sides = with_arcs(&without_needless(&turned));
            assert_eq!(sides.len(), 5, "{turn}: {sides:?}");
            let arcs: Vec<_> = sides.iter().filter_map(|s| s.arc).collect();
            let [arc] = arcs[..] else {
                panic!("{arcs:?}");
            };
            assert!(gap(arc.center, [900.0, 500.0]) < 1e-6);
            assert!((arc.radius - 100.0).abs() < 1e-6);
            assert!(((arc.end - arc.start).rem_euclid(360.0) - 90.0).abs() < 1e-6);
        }
        points.reverse();
        let sides = with_arcs(&without_needless(&points));
        assert_eq!(sides.iter().filter(|s| s.arc.is_some()).count(), 1);
    }

    #[test]
    fn circles_are_two_arcs_and_octagons_stay() {
        let round = curve([0.0, 0.0], 100.0, 0.0, 360.0, 48);
        let sides = with_arcs(&round);
        assert_eq!(sides.len(), 2);
        assert!(
            sides
                .iter()
                .all(|s| (s.arc.unwrap().radius - 100.0).abs() < 1e-6)
        );
        let octagon = curve([0.0, 0.0], 100.0, 0.0, 360.0, 8);
        let sides = with_arcs(&octagon);
        assert!(sides.len() == 8 && sides.iter().all(|s| s.arc.is_none()));
    }
}
