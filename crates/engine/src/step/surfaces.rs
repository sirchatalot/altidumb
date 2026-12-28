//! The surfaces that faces are parts of. Each has two coordinates of its own, in which its faces are flat.

use std::f64::consts::{FRAC_PI_2, TAU};

use super::curves::{Curve, DEEPEST, Geometry, turn};
use super::records::{Record, Value};
use super::space::{Frame, Point, add, cross, distance, dot, minus, times, unit};
use super::spline::{Basis, SplineSurface, slope_of};

pub type Place = [f64; 2];

#[derive(Debug, Clone)]
pub enum Surface {
    Plane(Frame),
    Cylinder(Frame, f64),
    /// The radius at the frame, and how much it grows with height.
    Cone(Frame, f64, f64),
    Sphere(Frame, f64),
    /// The radius of the ring, and that of what goes around.
    Torus(Frame, f64, f64),
    Spline(Box<Net>),
    /// A curve that is moved along a direction.
    Drawn(Curve, Point),
    /// A curve that is turned around an axis.
    Turned(Curve, Frame),
}

/// A free surface, with some of its points for finding others.
#[derive(Debug, Clone)]
pub struct Net {
    spline: SplineSurface,
    samples: Vec<(Place, Point)>,
    is_closed: [bool; 2],
    steps: Place,
}

impl Geometry<'_> {
    pub fn surface(&self, value: &Value, depth: usize) -> Option<Surface> {
        if depth > DEEPEST {
            return None;
        }
        let record = self.records.get(value.reference()?)?;
        if let Some(spline) = self.spline_surface(&record) {
            return Some(Surface::Spline(Box::new(Net::new(spline))));
        }
        let frame = || self.frame(record.value(1));
        let number = |i: usize| record.value(i).number().filter(|n| n.is_finite());
        Some(match record.name() {
            "PLANE" => Surface::Plane(frame()?),
            "CYLINDRICAL_SURFACE" => Surface::Cylinder(frame()?, number(2)?),
            "CONICAL_SURFACE" => {
                let grows = (number(3)? * self.angle).tan();
                Surface::Cone(frame()?, number(2)?, grows)
            }
            "SPHERICAL_SURFACE" => Surface::Sphere(frame()?, number(2)?),
            "TOROIDAL_SURFACE" | "DEGENERATE_TOROIDAL_SURFACE" => {
                Surface::Torus(frame()?, number(2)?, number(3)?)
            }
            "SURFACE_OF_LINEAR_EXTRUSION" => {
                let vector = self.records.get(record.value(2).reference()?)?;
                let along = unit(self.direction(vector.value(1))?)?;
                match self.curve(record.value(1), depth + 1)? {
                    Curve::Line { at, along: x } => {
                        Surface::Plane(Frame::new(at, Some(cross(x, along)), Some(x)))
                    }
                    curve => Surface::Drawn(curve, along),
                }
            }
            "SURFACE_OF_REVOLUTION" => {
                let curve = self.curve(record.value(1), depth + 1)?;
                curve.domain()?;
                Surface::Turned(curve, self.frame(record.value(2))?)
            }
            "RECTANGULAR_TRIMMED_SURFACE" => self.surface(record.value(1), depth + 1)?,
            _ => return None,
        })
    }

    fn spline_surface(&self, record: &Record) -> Option<SplineSurface> {
        let (degrees, points, times, knots);
        let mut weights = None;
        if record.name() == "B_SPLINE_SURFACE_WITH_KNOTS" && record.parts.len() == 1 {
            degrees = [record.value(1).number()?, record.value(2).number()?];
            points = record.value(3).clone();
            times = [record.value(8).numbers(), record.value(9).numbers()];
            knots = [record.value(10).numbers(), record.value(11).numbers()];
        } else {
            let shape = record.part("B_SPLINE_SURFACE")?;
            let own = record.part("B_SPLINE_SURFACE_WITH_KNOTS")?;
            degrees = [shape.first()?.number()?, shape.get(1)?.number()?];
            points = shape.get(2)?.clone();
            times = [own.first()?.numbers(), own.get(1)?.numbers()];
            knots = [own.get(2)?.numbers(), own.get(3)?.numbers()];
            let rational = record.part("RATIONAL_B_SPLINE_SURFACE");
            weights = rational.and_then(|r| {
                let rows = r.first()?.list().iter();
                Some(rows.flat_map(Value::numbers).collect())
            });
        }
        let rows = points.list().len();
        let columns = points.list().first()?.list().len();
        let u = Basis::new(degrees[0], &times[0], &knots[0], rows)?;
        let v = Basis::new(degrees[1], &times[1], &knots[1], columns)?;
        SplineSurface::new(u, v, self.net(&points)?, weights)
    }
}

impl Net {
    fn new(spline: SplineSurface) -> Self {
        let domains = [spline.u.domain(), spline.v.domain()];
        let count = [&spline.u, &spline.v].map(|b| (b.pieces() * b.degree() * 2).clamp(6, 160));
        let place = |axis: usize, i: usize| {
            let [first, last] = domains[axis];
            first + (last - first) * i as f64 / count[axis] as f64
        };
        let all = (0..=count[0]).flat_map(|i| (0..=count[1]).map(move |j| (i, j)));
        let samples: Vec<_> = all
            .map(|(i, j)| {
                let at = [place(0, i), place(1, j)];
                (at, spline.at(at).0)
            })
            .collect();
        let row = count[1] + 1;
        let sample = |i: usize, j: usize| samples[i * row + j].1;
        // How much each line of samples bends decides how finely faces are drawn.
        let bend = |line: Vec<Point>| {
            let ways = line.windows(2).filter_map(|w| unit(minus(w[1], w[0])));
            let ways: Vec<_> = ways.collect();
            let turns = ways
                .windows(2)
                .map(|w| dot(w[0], w[1]).clamp(-1.0, 1.0).acos());
            turns.sum::<f64>()
        };
        let along_u = (0..=count[1]).map(|j| bend((0..=count[0]).map(|i| sample(i, j)).collect()));
        let along_v = (0..=count[0]).map(|i| bend((0..=count[1]).map(|j| sample(i, j)).collect()));
        let bends = [along_u.fold(0.0, f64::max), along_v.fold(0.0, f64::max)];
        let steps = [0, 1].map(|axis| {
            let [first, last] = domains[axis];
            // Threads go around many times.
            match (bends[axis] / 0.35).ceil() {
                _ if bends[axis] < 0.03 => f64::INFINITY,
                pieces => (last - first) / pieces.clamp(1.0, 400.0),
            }
        });
        let size = samples
            .iter()
            .map(|s| distance(s.1, samples[0].1))
            .fold(0.0, f64::max);
        let same = |a: Point, b: Point| distance(a, b) < 1e-5 * size;
        let is_closed = [
            (0..=count[1]).all(|j| same(sample(0, j), sample(count[0], j))),
            (0..=count[0]).all(|i| same(sample(i, 0), sample(i, count[1]))),
        ];
        Self {
            spline,
            samples,
            is_closed,
            steps,
        }
    }

    fn domains(&self) -> [[f64; 2]; 2] {
        [self.spline.u.domain(), self.spline.v.domain()]
    }

    /// Brings a place back between the ends: around if the surface is closed, or to the nearest one.
    fn within(&self, at: Place) -> Place {
        let domains = self.domains();
        [0, 1].map(|i| {
            let [first, last] = domains[i];
            if self.is_closed[i] && !(first..=last).contains(&at[i]) {
                first + (at[i] - first).rem_euclid(last - first)
            } else {
                at[i].clamp(first, last)
            }
        })
    }

    /// Goes to the place on the surface that is nearest to a point, from another place.
    fn approach(&self, point: Point, from: Place) -> (Place, f64) {
        let mut best = (from, f64::INFINITY);
        let mut at = self.within(from);
        for _ in 0..12 {
            let (here, by_u, by_v) = self.spline.at(at);
            let away = minus(point, here);
            let miss = distance(point, here);
            if miss < best.1 {
                best = (at, miss);
            }
            let (uu, uv, vv) = (dot(by_u, by_u), dot(by_u, by_v), dot(by_v, by_v));
            let (u, v) = (dot(by_u, away), dot(by_v, away));
            let size = uu * vv - uv * uv;
            if size <= 1e-14 * (uu * vv).max(1e-300) {
                break;
            }
            let step = [(u * vv - v * uv) / size, (v * uu - u * uv) / size];
            let next = self.within([at[0] + step[0], at[1] + step[1]]);
            if next == at {
                break;
            }
            at = next;
        }
        best
    }

    fn place(&self, point: Point, near: Option<Place>) -> Place {
        let size = distance(self.samples[0].1, self.samples[self.samples.len() - 1].1);
        let near = near.map(|from| self.approach(point, from));
        if let Some((at, miss)) = near
            && miss < 1e-5 * size
        {
            return at;
        }
        let nearest = self.samples.iter().min_by(|a, b| {
            let [a, b] = [a, b].map(|s| distance(s.1, point));
            a.total_cmp(&b)
        });
        let fresh = nearest.map(|s| self.approach(point, s.0));
        let both = near.into_iter().chain(fresh);
        let best = both.min_by(|a, b| a.1.total_cmp(&b.1));
        best.map_or([0.0; 2], |b| b.0)
    }
}

impl Surface {
    /// The place of a point that is on the surface. If there are several, `near` can decide.
    pub fn place(&self, point: Point, near: Option<Place>) -> Place {
        match self {
            Self::Plane(frame) => {
                let [x, y, _] = frame.within(point);
                [x, y]
            }
            Self::Cylinder(frame, _) | Self::Cone(frame, ..) => {
                let [x, y, z] = frame.within(point);
                [y.atan2(x), z]
            }
            Self::Sphere(frame, _) => {
                let [x, y, z] = frame.within(point);
                [y.atan2(x), z.atan2(x.hypot(y))]
            }
            Self::Torus(frame, ring, _) => {
                let [x, y, z] = frame.within(point);
                [y.atan2(x), z.atan2(x.hypot(y) - ring)]
            }
            Self::Spline(net) => net.place(point, near),
            Self::Drawn(curve, along) => {
                let across = |p: Point| {
                    let away = minus(p, point);
                    distance(away, times(*along, dot(away, *along)))
                };
                let u = curve.best(across).unwrap_or(0.0);
                [u, dot(minus(point, curve.at(u)), *along)]
            }
            Self::Turned(curve, axis) => {
                let flat = |p: Point| {
                    let [x, y, z] = axis.within(p);
                    [x.hypot(y), z, 0.0]
                };
                let v = curve
                    .best(|p| distance(flat(p), flat(point)))
                    .unwrap_or(0.0);
                let angle = |p: Point| {
                    let [x, y, _] = axis.within(p);
                    y.atan2(x)
                };
                [angle(point) - angle(curve.at(v)), v]
            }
        }
    }

    pub fn at(&self, [u, v]: Place) -> Point {
        let around = |radius: f64, z: f64| [radius * u.cos(), radius * u.sin(), z];
        match self {
            Self::Plane(frame) => frame.out([u, v, 0.0]),
            Self::Cylinder(frame, radius) => frame.out(around(*radius, v)),
            Self::Cone(frame, radius, grows) => frame.out(around(radius + v * grows, v)),
            Self::Sphere(frame, radius) => frame.out(around(radius * v.cos(), radius * v.sin())),
            Self::Torus(frame, ring, radius) => {
                frame.out(around(ring + radius * v.cos(), radius * v.sin()))
            }
            Self::Spline(net) => net.spline.at(net.within([u, v])).0,
            Self::Drawn(curve, along) => add(curve.at(wrapped(curve, u)), times(*along, v)),
            Self::Turned(curve, axis) => turned(axis, curve.at(wrapped(curve, v)), u),
        }
    }

    /// Which way the surface faces at a place, before a face says that it is the other way.
    pub fn normal(&self, at: Place) -> Point {
        let [u, v] = at;
        let around = |out: f64, z: f64| [out * u.cos(), out * u.sin(), z];
        let found = match self {
            Self::Plane(frame) => Some(frame.z),
            Self::Cylinder(frame, _) => Some(frame.turn(around(1.0, 0.0))),
            Self::Cone(frame, _, grows) => unit(frame.turn(around(1.0, -grows))),
            Self::Sphere(frame, _) | Self::Torus(frame, ..) => {
                Some(frame.turn(around(v.cos(), v.sin())))
            }
            Self::Spline(net) => net.spline.normal(net.within(at)),
            Self::Drawn(curve, _) => {
                let step = curve.domain().map_or(1e-3, |[a, b]| (b - a) * 1e-5);
                let by_u = slope_of(|t| self.at([t, v]), u, step);
                let by_v = slope_of(|t| self.at([u, t]), v, 1e-3);
                unit(cross(by_u, by_v))
            }
            Self::Turned(curve, _) => {
                let step = curve.domain().map_or(1e-3, |[a, b]| (b - a) * 1e-5);
                let by_u = slope_of(|t| self.at([t, v]), u, 1e-4);
                let by_v = slope_of(|t| self.at([u, t]), v, step);
                unit(cross(by_u, by_v))
            }
        };
        found.unwrap_or([0.0, 0.0, 1.0])
    }

    /// After how much each coordinate comes back to the same place, if it does.
    pub fn periods(&self) -> [Option<f64>; 2] {
        let whole = |curve: &Curve| {
            let [first, last] = curve.domain()?;
            curve.is_closed().then_some(last - first)
        };
        match self {
            Self::Plane(_) => [None, None],
            Self::Cylinder(..) | Self::Cone(..) | Self::Sphere(..) => [Some(TAU), None],
            Self::Torus(..) => [Some(TAU), Some(TAU)],
            Self::Spline(net) => {
                let domains = net.domains();
                [0, 1].map(|i| net.is_closed[i].then(|| domains[i][1] - domains[i][0]))
            }
            Self::Drawn(curve, _) => [whole(curve), None],
            Self::Turned(curve, _) => [Some(TAU), whole(curve)],
        }
    }

    /// The second coordinates of points where the first means nothing.
    pub fn poles(&self) -> Vec<f64> {
        match self {
            Self::Sphere(..) => vec![-FRAC_PI_2, FRAC_PI_2],
            Self::Cone(_, radius, grows) if grows.abs() > 1e-9 => vec![-radius / grows],
            _ => Vec::new(),
        }
    }

    /// All of it, if it has an end everywhere.
    pub fn whole(&self) -> Option<[Place; 2]> {
        match self {
            Self::Sphere(..) => Some([[0.0, -FRAC_PI_2], [TAU, FRAC_PI_2]]),
            Self::Torus(..) => Some([[0.0; 2], [TAU; 2]]),
            _ => None,
        }
    }

    /// How far apart corners can be in each direction for the drawing to look round.
    pub fn steps(&self, tolerance: f64) -> Place {
        let of = |radius: f64| turn(radius, tolerance);
        let along = |curve: &Curve| {
            curve
                .domain()
                .map_or(f64::INFINITY, |[a, b]| (b - a) / 24.0)
        };
        match self {
            Self::Plane(_) => [f64::INFINITY; 2],
            Self::Cylinder(_, radius) => [of(*radius), f64::INFINITY],
            Self::Cone(_, radius, _) => [of(*radius), f64::INFINITY],
            Self::Sphere(_, radius) => [of(*radius); 2],
            Self::Torus(_, ring, radius) => [of(ring + radius), of(*radius)],
            Self::Spline(net) => net.steps,
            Self::Drawn(curve, _) => [along(curve), f64::INFINITY],
            Self::Turned(curve, _) => [0.35, along(curve)],
        }
    }
}

fn wrapped(curve: &Curve, t: f64) -> f64 {
    match curve.domain() {
        Some([first, last]) if curve.is_closed() => first + (t - first).rem_euclid(last - first),
        Some([first, last]) => t.clamp(first, last),
        None => t,
    }
}

fn turned(axis: &Frame, point: Point, angle: f64) -> Point {
    let [x, y, z] = axis.within(point);
    let (sin, cos) = angle.sin_cos();
    axis.out([x * cos - y * sin, x * sin + y * cos, z])
}
