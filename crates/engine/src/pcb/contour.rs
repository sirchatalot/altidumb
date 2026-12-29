//! The outline of a polygon: corners, and sides that are straight or arcs. Moving a corner or a side
//! keeps how far arcs turn.

use altium_io::Params;

use super::mils_of;
use super::place::number;
use crate::edit::Fault;
use crate::footprint::{mil, scientific};
use crate::library::Outcomes;
use crate::symbol::Motion;

type At = [f64; 2];

/// A corner, and the side that follows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    pub at: At,
    /// How many degrees the side turns, counterclockwise. 0 if it is straight.
    pub sweep: f64,
}

/// A side, with an arc going counterclockwise from its first end to its second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Line(At, At),
    Arc { center: At, from: At, to: At },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    pub corners: Vec<Corner>,
}

/// Sides shorter than this are corners that are there twice, in mils.
const SHORT: f64 = 0.01;

const FIELDS: [&str; 8] = ["KIND", "VX", "VY", "CX", "CY", "SA", "EA", "R"];

fn away(a: At, b: At) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Center, radius, and start and end angle counterclockwise, for an arc between two points.
fn arc(from: At, to: At, sweep: f64) -> (At, f64, f64, f64) {
    let half = sweep.to_radians() / 2.0;
    let chord = [to[0] - from[0], to[1] - from[1]];
    // From the middle of the chord to its left, if it turns left by less than half a turn.
    let by = 0.5 / half.tan();
    let center = [
        (from[0] + to[0]) / 2.0 - chord[1] * by,
        (from[1] + to[1]) / 2.0 + chord[0] * by,
    ];
    let angle = |p: At| {
        let degrees = (p[1] - center[1]).atan2(p[0] - center[0]).to_degrees();
        degrees.rem_euclid(360.0)
    };
    let (start, end) = match sweep > 0.0 {
        true => (angle(from), angle(to)),
        false => (angle(to), angle(from)),
    };
    (center, away(from, center), start, end)
}

/// Where two lines cross, each given by a point and a direction. `None` if they hardly do.
fn crossing(p: At, d: At, q: At, e: At) -> Option<At> {
    let turn = d[0] * e[1] - d[1] * e[0];
    // Some outlines have a corner twice, and no direction between the two.
    if turn.abs() <= 0.05 * d[0].hypot(d[1]) * e[0].hypot(e[1]) {
        return None;
    }
    let t = ((q[0] - p[0]) * e[1] - (q[1] - p[1]) * e[0]) / turn;
    Some([p[0] + d[0] * t, p[1] + d[1] * t])
}

impl Contour {
    pub fn read(fields: &Params) -> Self {
        let count = (0..).take_while(|n| fields.has(&format!("VX{n}"))).count();
        let corner = |n: usize| {
            let key = |name: &str| format!("{name}{n}");
            let at = [mils_of(fields, &key("VX")), mils_of(fields, &key("VY"))];
            if number(fields, &key("KIND")) == 0.0 {
                return Corner { at, sweep: 0.0 };
            }
            let (start, end) = (number(fields, &key("SA")), number(fields, &key("EA")));
            let turn = (end - start).rem_euclid(360.0);
            let turn = if turn < 1e-6 { 360.0 } else { turn };
            let center = [mils_of(fields, &key("CX")), mils_of(fields, &key("CY"))];
            let radius = mils_of(fields, &key("R"));
            // Angles always run counterclockwise, but the outline may go the other way.
            let point = |angle: f64| {
                let (sin, cos) = angle.to_radians().sin_cos();
                [center[0] + radius * cos, center[1] + radius * sin]
            };
            let is_forward = away(point(start), at) <= away(point(end), at);
            Corner {
                at,
                sweep: if is_forward { turn } else { -turn },
            }
        };
        let mut corners: Vec<_> = (0..count).map(corner).collect();
        // The first corner is there again at the end.
        if let [first, .., last] = corners[..]
            && away(first.at, last.at) < 0.001
        {
            corners.pop();
        }
        Self { corners }
    }

    /// Writes corners and sides that changed, so that all others keep their digits.
    pub fn write(&self, fields: &mut Params) {
        let old = Self::read(fields);
        let is_as_long = old.corners.len() == self.corners.len();
        let last = self.corners.len();
        let side = |c: &[Corner], n: usize| {
            let (own, next) = (c[n % c.len()], c[(n + 1) % c.len()]);
            (own, next.at)
        };
        // What comes after the outline in the record.
        let keys: Vec<String> = fields.keys().map(|k| k.to_string()).collect();
        let is_own = |key: &String| {
            let name = key.trim_end_matches(|c: char| c.is_ascii_digit());
            name.len() < key.len() && FIELDS.contains(&name)
        };
        let next = keys.iter().rposition(is_own).and_then(|i| keys.get(i + 1));
        if !is_as_long {
            let mut n = 0;
            while fields.has(&format!("VX{n}")) {
                for name in FIELDS {
                    fields.remove(&format!("{name}{n}"));
                }
                n += 1;
            }
        }
        for n in 0..=last {
            let (corner, to) = side(&self.corners, n);
            // The one that closes the outline has no side of its own.
            let is_end = n == last;
            if is_as_long && (side(&old.corners, n) == (corner, to)) {
                continue;
            }
            let is_round = corner.sweep != 0.0 && !is_end;
            let (center, radius, start, end) = match is_round {
                true => arc(corner.at, to, corner.sweep),
                false => ([0.0; 2], 0.0, 0.0, 0.0),
            };
            let values = [
                u8::from(is_round).to_string(),
                mil(corner.at[0]),
                mil(corner.at[1]),
                mil(center[0]),
                mil(center[1]),
                scientific(start),
                scientific(end),
                mil(radius),
            ];
            for (name, value) in FIELDS.iter().zip(values) {
                let key = format!("{name}{n}");
                match next.filter(|_| !is_as_long) {
                    Some(next) => fields.insert_before(next, &key, &value),
                    None => fields.set(&key, &value),
                }
            }
        }
    }

    /// Points along the outline, with curves as short lines.
    pub fn points(&self) -> Vec<At> {
        let mut points = Vec::new();
        let count = self.corners.len();
        for (n, corner) in self.corners.iter().enumerate() {
            points.push(corner.at);
            if corner.sweep != 0.0 {
                let to = self.corners[(n + 1) % count].at;
                let (center, radius, ..) = arc(corner.at, to, corner.sweep);
                let from = (corner.at[1] - center[1]).atan2(corner.at[0] - center[0]);
                let steps = (corner.sweep.abs() / 5.0).ceil().max(2.0) as usize;
                points.extend((1..steps).map(|i| {
                    let angle = from + corner.sweep.to_radians() * i as f64 / steps as f64;
                    let (sin, cos) = angle.sin_cos();
                    [center[0] + radius * cos, center[1] + radius * sin]
                }));
            }
        }
        points
    }

    pub fn sides(&self) -> Vec<Side> {
        let count = self.corners.len();
        let side = |n: usize| {
            let (corner, to) = (self.corners[n], self.corners[(n + 1) % count].at);
            if corner.sweep == 0.0 {
                return Side::Line(corner.at, to);
            }
            let (center, ..) = arc(corner.at, to, corner.sweep);
            let (from, to) = match corner.sweep > 0.0 {
                true => (corner.at, to),
                false => (to, corner.at),
            };
            Side::Arc { center, from, to }
        };
        (0..count).map(side).collect()
    }

    /// The corners, and then the middle of each side.
    pub fn handles(&self) -> Vec<At> {
        let count = self.corners.len();
        let corners = self.corners.iter().map(|c| c.at);
        let middle = |n: usize| {
            let (corner, to) = (self.corners[n], self.corners[(n + 1) % count].at);
            if corner.sweep == 0.0 {
                return [(corner.at[0] + to[0]) / 2.0, (corner.at[1] + to[1]) / 2.0];
            }
            let (center, radius, start, end) = arc(corner.at, to, corner.sweep);
            let half = start + (end - start).rem_euclid(360.0) / 2.0;
            let (sin, cos) = half.to_radians().sin_cos();
            [center[0] + radius * cos, center[1] + radius * sin]
        };
        corners.chain((0..count).map(middle)).collect()
    }

    /// Moves a corner, or a whole side with the sides beside it keeping their directions.
    pub fn reshape(&mut self, handle: usize, to: At) -> Outcomes<()> {
        let count = self.corners.len();
        if handle < count {
            self.corners[handle].at = to;
            return Ok(());
        }
        let first = handle - count;
        if first >= count {
            return Err(Fault::Missing);
        }
        let second = (first + 1) % count;
        let from = self.handles()[handle];
        let (a, b) = (self.corners[first], self.corners[second]);
        let along = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
        let length = along[0].hypot(along[1]);
        if length < 1e-6 {
            return Err(Fault::Points);
        }
        // Only away from itself: along itself, nothing would change.
        let across = [-along[1] / length, along[0] / length];
        let by = (to[0] - from[0]) * across[0] + (to[1] - from[1]) * across[1];
        let moved = |p: At| [p[0] + across[0] * by, p[1] + across[1] * by];
        // Each end slides along the next straight side. What is between goes along as it is: rounded
        // corners, and the second one where a corner is there twice.
        let corners = self.corners.clone();
        let place = |n: usize| corners[n % count];
        for (own, step) in [(first, count - 1), (second, 1)] {
            let mut group = vec![own];
            let mut last = own;
            let direction = loop {
                let next = last + step;
                let side = if step == 1 { last } else { next };
                let (from, to) = (place(last).at, place(next).at);
                if place(side).sweep == 0.0 && away(from, to) > SHORT {
                    break Some([to[0] - from[0], to[1] - from[1]]);
                }
                if group.len() + 2 >= count {
                    break None;
                }
                group.push(next);
                last = next;
            };
            let from = place(last).at;
            let slid = direction.and_then(|d| crossing(moved(from), along, from, d));
            let slid = slid.unwrap_or_else(|| moved(from));
            for n in group {
                let at = place(n).at;
                let new = [at[0] + slid[0] - from[0], at[1] + slid[1] - from[1]];
                self.corners[n % count].at = new;
            }
        }
        Ok(())
    }

    /// Moves, turns or mirrors all of it.
    pub fn transform(&mut self, motions: &[Motion]) {
        const UNITS: f64 = 10_000.0;
        for motion in motions {
            for corner in &mut self.corners {
                let (x, y) = motion.exact((corner.at[0] * UNITS, corner.at[1] * UNITS));
                corner.at = [x / UNITS, y / UNITS];
                // In a mirror, everything goes around the other way.
                if matches!(motion, Motion::FlipX { .. } | Motion::FlipY { .. }) {
                    corner.sweep = -corner.sweep;
                }
            }
        }
    }

    /// Puts a corner into a side, given by its handle. Both parts are straight.
    pub fn split(&mut self, handle: usize, to: At) -> Outcomes<()> {
        let count = self.corners.len();
        let side = handle.checked_sub(count).filter(|n| *n < count);
        let side = side.ok_or(Fault::Missing)?;
        self.corners[side].sweep = 0.0;
        let new = Corner { at: to, sweep: 0.0 };
        self.corners.insert(side + 1, new);
        Ok(())
    }

    pub fn remove(&mut self, corner: usize) -> Outcomes<()> {
        let count = self.corners.len();
        if corner >= count {
            return Err(Fault::Missing);
        }
        if count <= 3 {
            return Err(Fault::Points);
        }
        // The two sides become one that is straight.
        self.corners[(corner + count - 1) % count].sweep = 0.0;
        self.corners.remove(corner);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contour(points: &[(f64, f64, f64)]) -> Contour {
        let corner = |&(x, y, sweep): &(f64, f64, f64)| Corner { at: [x, y], sweep };
        Contour {
            corners: points.iter().map(corner).collect(),
        }
    }

    #[test]
    fn arcs_go_through_their_ends() {
        for sweep in [90.0, -90.0, 200.0, -300.0, 180.0] {
            let (from, to) = ([10.0, 20.0], [50.0, -10.0]);
            let (center, radius, start, end) = arc(from, to, sweep);
            let turn = (end - start).rem_euclid(360.0);
            assert!((turn - f64::abs(sweep)).abs() < 1e-9, "{sweep}: {turn}");
            assert!((away(to, center) - radius).abs() < 1e-9);
        }
    }

    #[test]
    fn a_side_keeps_the_directions_beside_it() {
        // Its left side is slanted.
        let mut shape = contour(&[
            (0.0, 0.0, 0.0),
            (100.0, 0.0, 0.0),
            (100.0, 50.0, 0.0),
            (50.0, 50.0, 0.0),
        ]);
        let top = shape.corners.len() + 2;
        assert_eq!(shape.handles()[top], [75.0, 50.0]);
        // How far the pointer goes along the side doesn't matter.
        shape.reshape(top, [20.0, 80.0]).unwrap();
        let corners: Vec<_> = shape.corners.iter().map(|c| c.at).collect();
        assert_eq!(
            corners,
            [[0.0, 0.0], [100.0, 0.0], [100.0, 80.0], [80.0, 80.0]]
        );
    }

    #[test]
    fn rounded_corners_go_along_with_a_side() {
        // A rectangle of 100 by 60 with round corners of 10.
        let mut shape = contour(&[
            (10.0, 0.0, 0.0),
            (90.0, 0.0, 90.0),
            (100.0, 10.0, 0.0),
            (100.0, 50.0, 90.0),
            (90.0, 60.0, 0.0),
            (10.0, 60.0, 90.0),
            (0.0, 50.0, 0.0),
            (0.0, 10.0, 90.0),
        ]);
        // Its right side.
        shape.reshape(8 + 2, [130.0, 20.0]).unwrap();
        let corners: Vec<_> = shape.corners.iter().map(|c| c.at).collect();
        let expected = [
            [10.0, 0.0],
            [120.0, 0.0],
            [130.0, 10.0],
            [130.0, 50.0],
            [120.0, 60.0],
            [10.0, 60.0],
            [0.0, 50.0],
            [0.0, 10.0],
        ];
        for (own, wanted) in corners.iter().zip(expected) {
            assert!(away(*own, wanted) < 1e-9, "{corners:?}");
        }
    }

    #[test]
    fn a_corner_that_is_there_twice_does_no_harm() {
        let mut shape = contour(&[
            (0.0, 0.0, 0.0),
            (0.0, 0.0, 0.0),
            (100.0, 0.0, 0.0),
            (100.0, 50.0, 0.0),
        ]);
        shape.reshape(4 + 1, [50.0, 10.0]).unwrap();
        // Both slide along the slanted side.
        assert_eq!(shape.corners[0].at, [20.0, 10.0]);
        assert_eq!(shape.corners[1].at, [20.0, 10.0]);
        assert_eq!(shape.corners[2].at, [100.0, 10.0]);
    }

    #[test]
    fn corners_come_and_go() {
        let mut shape = contour(&[(0.0, 0.0, 0.0), (100.0, 0.0, 90.0), (0.0, 100.0, 0.0)]);
        shape.split(3 + 1, [90.0, 90.0]).unwrap();
        assert_eq!(shape.corners.len(), 4);
        assert!(shape.corners.iter().all(|c| c.sweep == 0.0));
        shape.remove(2).unwrap();
        assert_eq!(shape.corners.len(), 3);
        assert!(matches!(shape.remove(0), Err(Fault::Points)));
    }

    #[test]
    fn what_was_written_is_read_again() {
        let mut fields =
            Params::parse(b"LAYER=TOP|MINPRIMLENGTH=3mil|VX0=0mil|VY0=0mil|SHELVED=FALSE|NAME=1");
        let shape = contour(&[(0.0, 0.0, 0.0), (100.0, 0.0, 90.0), (0.0, 100.0, -120.0)]);
        shape.write(&mut fields);
        let text = String::from_utf8(fields.to_bytes()).unwrap();
        assert!(
            text.contains("MINPRIMLENGTH=3mil|KIND0=0|VX0=0mil"),
            "{text}"
        );
        assert!(text.contains("|R3=0mil|SHELVED=FALSE"), "{text}");
        let read = Contour::read(&fields);
        assert_eq!(read.corners.len(), 3);
        for (a, b) in read.corners.iter().zip(&shape.corners) {
            assert!(away(a.at, b.at) < 1e-3 && (a.sweep - b.sweep).abs() < 1e-3);
        }
        // Writing the same again changes nothing.
        read.write(&mut fields);
        assert_eq!(String::from_utf8(fields.to_bytes()).unwrap(), text);
    }
}
