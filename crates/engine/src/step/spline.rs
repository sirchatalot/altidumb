//! B-splines, with or without weights.

use super::space::{Point, cross, minus, times, unit};

/// One direction of a spline.
#[derive(Debug, Clone)]
pub struct Basis {
    degree: usize,
    knots: Vec<f64>,
    count: usize,
}

/// More than any real curve has.
const HIGHEST: usize = 16;

impl Basis {
    /// `knots` are given once each, with how often they count.
    pub fn new(degree: f64, times: &[f64], knots: &[f64], count: usize) -> Option<Self> {
        let degree = degree as usize;
        let total: f64 = times.iter().sum();
        let is_fine = (1..=HIGHEST).contains(&degree)
            && count > degree
            && times.len() == knots.len()
            // Their sum alone could hide one that fills the memory.
            && times.iter().all(|n| *n >= 0.0 && n.fract() == 0.0)
            && total as usize == count + degree + 1
            && knots.is_sorted();
        let each = times.iter().zip(knots);
        let knots = is_fine.then(|| each.flat_map(|(n, k)| vec![*k; *n as usize]).collect())?;
        let basis = Self {
            degree,
            knots,
            count,
        };
        let [first, last] = basis.domain();
        (last > first).then_some(basis)
    }

    pub fn domain(&self) -> [f64; 2] {
        [self.knots[self.degree], self.knots[self.count]]
    }

    /// How many pieces of a different shape there are.
    pub fn pieces(&self) -> usize {
        let inner = &self.knots[self.degree..=self.count];
        inner.windows(2).filter(|k| k[1] > k[0]).count()
    }

    pub fn degree(&self) -> usize {
        self.degree
    }

    /// The first point that counts at `t`, and how much each does, and how fast that changes.
    fn weights(&self, t: f64) -> (usize, [f64; HIGHEST + 1], [f64; HIGHEST + 1]) {
        let (p, u) = (self.degree, &self.knots);
        let [first, last] = self.domain();
        let t = t.clamp(first, last);
        let span = u.partition_point(|k| *k <= t).clamp(p + 1, self.count) - 1;
        // At the end, the last piece that isn't empty.
        let span = (p..=span).rev().find(|i| u[i + 1] > u[*i]).unwrap_or(p);
        let mut n = [0.0; HIGHEST + 1];
        let mut slopes = [0.0; HIGHEST + 1];
        n[0] = 1.0;
        for d in 1..=p {
            if d == p {
                // Slopes come from the weights of one degree less.
                for i in 0..=p {
                    let low = span + i - p;
                    let part = |weight: f64, from: usize| {
                        let width = u[from + p] - u[from];
                        if width > 0.0 { weight / width } else { 0.0 }
                    };
                    let before = if i > 0 { part(n[i - 1], low) } else { 0.0 };
                    let after = if i < p { part(n[i], low + 1) } else { 0.0 };
                    slopes[i] = p as f64 * (before - after);
                }
            }
            let mut saved = 0.0;
            for r in 0..d {
                let (right, left) = (u[span + r + 1], u[span + 1 + r - d]);
                let width = right - left;
                let share = if width > 0.0 { n[r] / width } else { 0.0 };
                n[r] = saved + (right - t) * share;
                saved = (t - left) * share;
            }
            n[d] = saved;
        }
        (span - p, n, slopes)
    }
}

/// A point with its weight.
type Heavy = [f64; 4];

fn heavy(p: Point, weight: f64) -> Heavy {
    [p[0] * weight, p[1] * weight, p[2] * weight, weight]
}

fn light(sum: Heavy) -> Point {
    [sum[0] / sum[3], sum[1] / sum[3], sum[2] / sum[3]]
}

/// How fast a point moves, given the sums for it and for its slope.
fn slope(sum: Heavy, change: Heavy) -> Point {
    let at = light(sum);
    [0, 1, 2].map(|i| (change[i] - at[i] * change[3]) / sum[3])
}

fn gather(into: &mut Heavy, point: &Heavy, by: f64) {
    into.iter_mut().zip(point).for_each(|(a, b)| *a += b * by);
}

fn all_heavy(points: Vec<Point>, weights: Option<Vec<f64>>) -> Option<Vec<Heavy>> {
    let weights = weights.unwrap_or_else(|| vec![1.0; points.len()]);
    if weights.len() != points.len() || weights.iter().any(|w| *w <= 0.0) {
        return None;
    }
    let both = points.into_iter().zip(weights);
    Some(both.map(|(p, w)| heavy(p, w)).collect())
}

#[derive(Debug, Clone)]
pub struct SplineCurve {
    pub basis: Basis,
    points: Vec<Heavy>,
}

impl SplineCurve {
    pub fn new(basis: Basis, points: Vec<Point>, weights: Option<Vec<f64>>) -> Option<Self> {
        let points = all_heavy(points, weights).filter(|p| p.len() == basis.count)?;
        Some(Self { basis, points })
    }

    pub fn at(&self, t: f64) -> Point {
        let (first, n, _) = self.basis.weights(t);
        let mut sum = [0.0; 4];
        for (point, n) in self.points[first..].iter().zip(&n[..=self.basis.degree]) {
            gather(&mut sum, point, *n);
        }
        light(sum)
    }
}

#[derive(Debug, Clone)]
pub struct SplineSurface {
    pub u: Basis,
    pub v: Basis,
    /// All of the first `u`, then all of the second, and so on.
    points: Vec<Heavy>,
}

impl SplineSurface {
    pub fn new(u: Basis, v: Basis, points: Vec<Point>, weights: Option<Vec<f64>>) -> Option<Self> {
        let points = all_heavy(points, weights).filter(|p| p.len() == u.count * v.count)?;
        Some(Self { u, v, points })
    }

    /// The point at a place, and which way it moves with `u` and with `v`.
    pub fn at(&self, [u, v]: [f64; 2]) -> (Point, Point, Point) {
        let (first_u, nu, su) = self.u.weights(u);
        let (first_v, nv, sv) = self.v.weights(v);
        let [mut sum, mut by_u, mut by_v] = [[0.0; 4]; 3];
        for i in 0..=self.u.degree {
            let row = &self.points[(first_u + i) * self.v.count + first_v..];
            for (j, point) in row.iter().take(self.v.degree + 1).enumerate() {
                gather(&mut sum, point, nu[i] * nv[j]);
                gather(&mut by_u, point, su[i] * nv[j]);
                gather(&mut by_v, point, nu[i] * sv[j]);
            }
        }
        (light(sum), slope(sum, by_u), slope(sum, by_v))
    }

    pub fn normal(&self, at: [f64; 2]) -> Option<Point> {
        let direct = |at: [f64; 2]| {
            let (_, u, v) = self.at(at);
            unit(cross(unit(u)?, unit(v)?))
        };
        // Where one side has shrunk to a point, that of a place nearby will do.
        direct(at).or_else(|| {
            let middle = [self.u.domain(), self.v.domain()].map(|d| (d[0] + d[1]) / 2.0);
            direct([0, 1].map(|i| at[i] + (middle[i] - at[i]) * 0.01))
        })
    }
}

/// How fast something moves, by trying.
pub fn slope_of(at: impl Fn(f64) -> Point, t: f64, step: f64) -> Point {
    times(minus(at(t + step), at(t - step)), 0.5 / step)
}

#[cfg(test)]
mod tests {
    use super::Basis;

    /// The sum is right each time, but one of them asks for more than fits in the memory (#75).
    #[test]
    fn each_knot_counts_a_whole_number_of_times() {
        let of = |times: [f64; 3]| Basis::new(3.0, &times, &[0.0, 0.5, 1.0], 5);
        assert!(of([4.0, 1.0, 4.0]).is_some());
        for times in [
            [1e15, 9.0 - 1e15, 0.0],
            [3.5, 2.0, 3.5],
            [f64::NAN, 1.0, 4.0],
        ] {
            assert!(of(times).is_none(), "{times:?}");
        }
    }
}
