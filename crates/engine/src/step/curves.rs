//! Where edges run, and the simple things that curves and surfaces are made of.

use std::f64::consts::{PI, TAU};

use super::records::{Record, Records, Value};
use super::space::{Frame, Point, add, distance, dot, length, minus, times, unit};
use super::spline::{Basis, SplineCurve};

/// What the records say, with the units they say it in.
pub struct Geometry<'a> {
    pub records: Records<'a>,
    /// How far a drawing may be from the real shape, in the units of the file.
    pub tolerance: f64,
    /// Radians in the file's unit of angle.
    pub angle: f64,
}

/// Curves and surfaces can be made from others. No real one goes deeper.
pub const DEEPEST: usize = 6;

/// The angle between the corners of something drawn instead of an arc.
pub fn turn(radius: f64, tolerance: f64) -> f64 {
    let most = 2.0 * (1.0 - tolerance / radius.abs().max(tolerance)).acos();
    most.clamp(PI / 18.0, PI / 5.0)
}

impl<'a> Geometry<'a> {
    pub fn point(&self, value: &Value) -> Option<Point> {
        let record = self.records.get(value.reference()?)?;
        match record.name() {
            "CARTESIAN_POINT" => three(record.value(1)),
            "VERTEX_POINT" => self.point(&three_or_point(&record)?),
            _ => None,
        }
    }

    pub fn direction(&self, value: &Value) -> Option<Point> {
        three(self.records.get(value.reference()?)?.value(1))
    }

    /// Axes, from AXIS2_PLACEMENT_3D or AXIS1_PLACEMENT.
    pub fn frame(&self, value: &Value) -> Option<Frame> {
        let record = self.records.get(value.reference()?)?;
        let at = self.point(record.value(1))?;
        let [z, x] = [2, 3].map(|i| self.direction(record.value(i)));
        Some(Frame::new(at, z, x))
    }

    fn points(&self, value: &Value) -> Option<Vec<Point>> {
        value.list().iter().map(|p| self.point(p)).collect()
    }

    /// The points of a surface, which are a list of lists.
    pub fn net(&self, value: &Value) -> Option<Vec<Point>> {
        let rows = value.list().iter().map(|row| self.points(row));
        Some(rows.collect::<Option<Vec<_>>>()?.concat())
    }

    pub fn curve(&self, value: &Value, depth: usize) -> Option<Curve> {
        if depth > DEEPEST {
            return None;
        }
        let record = self.records.get(value.reference()?)?;
        if let Some(spline) = self.spline_curve(&record) {
            return Some(spline);
        }
        Some(match record.name() {
            "LINE" => {
                let vector = self.records.get(record.value(2).reference()?)?;
                Curve::Line {
                    at: self.point(record.value(1))?,
                    along: unit(self.direction(vector.value(1))?)?,
                }
            }
            "CIRCLE" => {
                let radius = record.value(2).number()?;
                Curve::Ellipse {
                    frame: self.frame(record.value(1))?,
                    radii: [radius, radius],
                }
            }
            "ELLIPSE" => Curve::Ellipse {
                frame: self.frame(record.value(1))?,
                radii: [record.value(2).number()?, record.value(3).number()?],
            },
            // The curve itself, before how it looks on the surfaces next to it.
            "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" | "TRIMMED_CURVE" => {
                self.curve(record.value(1), depth + 1)?
            }
            _ => return None,
        })
    }

    fn spline_curve(&self, record: &Record) -> Option<Curve> {
        let (degree, points, times, knots);
        let mut weights = None;
        if record.name() == "B_SPLINE_CURVE_WITH_KNOTS" && record.parts.len() == 1 {
            (degree, points) = (record.value(1).number()?, record.value(2).clone());
            (times, knots) = (record.value(6).numbers(), record.value(7).numbers());
        } else {
            let shape = record.part("B_SPLINE_CURVE")?;
            let own = record.part("B_SPLINE_CURVE_WITH_KNOTS")?;
            (degree, points) = (shape.first()?.number()?, shape.get(1)?.clone());
            (times, knots) = (own.first()?.numbers(), own.get(1)?.numbers());
            let rational = record.part("RATIONAL_B_SPLINE_CURVE");
            weights = rational.and_then(|r| Some(r.first()?.numbers()));
        }
        let points = self.points(&points)?;
        let basis = Basis::new(degree, &times, &knots, points.len())?;
        Some(Curve::Spline(SplineCurve::new(basis, points, weights)?))
    }
}

fn three(value: &Value) -> Option<Point> {
    let numbers = value.numbers();
    let point = [*numbers.first()?, *numbers.get(1)?, *numbers.get(2)?];
    point.iter().all(|v| v.is_finite()).then_some(point)
}

fn three_or_point<'a>(record: &Record<'a>) -> Option<Value<'a>> {
    Some(Value::Ref(record.value(1).reference()?))
}

#[derive(Debug, Clone)]
pub enum Curve {
    Line { at: Point, along: Point },
    Ellipse { frame: Frame, radii: [f64; 2] },
    Spline(SplineCurve),
}

impl Curve {
    pub fn at(&self, t: f64) -> Point {
        match self {
            Self::Line { at, along } => add(*at, times(*along, t)),
            Self::Ellipse { frame, radii } => {
                frame.out([radii[0] * t.cos(), radii[1] * t.sin(), 0.0])
            }
            Self::Spline(spline) => spline.at(t),
        }
    }

    /// From where to where it goes, if it ends.
    pub fn domain(&self) -> Option<[f64; 2]> {
        match self {
            Self::Line { .. } => None,
            Self::Ellipse { .. } => Some([0.0, TAU]),
            Self::Spline(spline) => Some(spline.basis.domain()),
        }
    }

    /// Whether it ends where it began.
    pub fn is_closed(&self) -> bool {
        self.domain().is_some_and(|[a, b]| {
            let size = distance(self.at(a), self.at((a + b) / 2.0));
            distance(self.at(a), self.at(b)) < 1e-6 * size.max(1e-9)
        })
    }

    /// The place on the curve where `cost` is least.
    pub fn best(&self, cost: impl Fn(Point) -> f64) -> Option<f64> {
        let [first, last] = self.domain()?;
        let pieces = match self {
            Self::Spline(s) => (s.basis.pieces() * 4).clamp(32, 256),
            _ => 32,
        };
        let step = (last - first) / pieces as f64;
        let costs = (0..=pieces).map(|i| first + step * i as f64);
        let least = costs.min_by(|a, b| cost(self.at(*a)).total_cmp(&cost(self.at(*b))))?;
        let [mut low, mut high] = [(least - step).max(first), (least + step).min(last)];
        for _ in 0..40 {
            let third = (high - low) / 3.0;
            if cost(self.at(low + third)) < cost(self.at(high - third)) {
                high -= third;
            } else {
                low += third;
            }
        }
        Some((low + high) / 2.0)
    }

    /// Points along the curve from one place on it to another, with both of them. If it doesn't go `forward`,
    /// it goes against the direction of the curve.
    pub fn between(&self, from: Point, to: Point, forward: bool, tolerance: f64) -> Vec<Point> {
        let is_whole = distance(from, to) < tolerance * 1e-3;
        let inner = match self {
            Self::Line { .. } => Vec::new(),
            Self::Ellipse { frame, radii } => {
                let angle = |p: Point| {
                    let [x, y, _] = frame.within(p);
                    (y / radii[1]).atan2(x / radii[0])
                };
                let (start, end) = (angle(from), angle(to));
                let turns = if forward { end - start } else { start - end };
                let mut by = turns.rem_euclid(TAU);
                if is_whole || by < 1e-9 {
                    by = TAU;
                }
                let count = (by / turn(radii[0].max(radii[1]), tolerance))
                    .ceil()
                    .max(1.0);
                // A whole circle needs three corners to be anything.
                let count = if by > 3.0 { count.max(6.0) } else { count };
                let step = if forward { by } else { -by } / count;
                (1..count as usize)
                    .map(|i| self.at(start + step * i as f64))
                    .collect()
            }
            Self::Spline(_) => self.along_spline(from, to, forward, is_whole, tolerance),
        };
        std::iter::once(from).chain(inner).chain([to]).collect()
    }

    fn along_spline(
        &self,
        from: Point,
        to: Point,
        forward: bool,
        is_whole: bool,
        tolerance: f64,
    ) -> Vec<Point> {
        let Self::Spline(spline) = self else {
            return Vec::new();
        };
        let [first, last] = spline.basis.domain();
        let near = |p: Point| {
            let ends = [first, last].map(|t| distance(self.at(t), p));
            match ends {
                [a, b] if a < tolerance && a <= b => first,
                [_, b] if b < tolerance => last,
                _ => self.best(|at| distance(at, p)).unwrap_or(first),
            }
        };
        let [mut start, mut end] = if is_whole {
            [first, last]
        } else {
            [near(from), near(to)]
        };
        if is_whole && !forward {
            [start, end] = [end, start];
        }
        // On a closed curve, the way that goes in the right direction passes its ends.
        let span = last - first;
        if self.is_closed() && (end > start) != forward {
            if (start - first).abs() < 1e-9 * span || (start - last).abs() < 1e-9 * span {
                start = first + last - start;
            } else {
                end += if forward { span } else { -span };
            }
        }
        let pieces = (spline.basis.pieces() * spline.basis.degree() * 3).clamp(8, 600);
        let at = |i: usize| {
            let t = start + (end - start) * i as f64 / pieces as f64;
            self.at(first + (t - first).rem_euclid(span * (1.0 + 1e-12)))
        };
        let points: Vec<_> = (0..=pieces).map(at).collect();
        let kept = thin(&points, tolerance);
        kept.get(1..kept.len() - 1).unwrap_or_default().to_vec()
    }
}

/// Leaves out points that are nearly on a line between others.
fn thin(points: &[Point], tolerance: f64) -> Vec<Point> {
    let mut keep = vec![false; points.len()];
    let mut open = vec![(0, points.len() - 1)];
    keep[0] = true;
    keep[points.len() - 1] = true;
    while let Some((a, b)) = open.pop() {
        let line = minus(points[b], points[a]);
        let size = dot(line, line);
        let away = |i: usize| {
            let from = minus(points[i], points[a]);
            let along = if size > 0.0 {
                (dot(from, line) / size).clamp(0.0, 1.0)
            } else {
                0.0
            };
            length(minus(from, times(line, along)))
        };
        let farthest = (a + 1..b).max_by(|i, j| away(*i).total_cmp(&away(*j)));
        if let Some(i) = farthest.filter(|i| away(*i) > tolerance) {
            keep[i] = true;
            open.extend([(a, i), (i, b)]);
        }
    }
    let kept = points.iter().zip(keep);
    kept.filter(|(_, keep)| *keep).map(|(p, _)| *p).collect()
}
