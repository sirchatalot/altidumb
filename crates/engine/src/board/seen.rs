//! What 3D shapes look like from a side, as lines: their edges without those that something else hides, and the outline
//! of all of it. Drawings of a board have no other pictures of its parts.
//!
//! What hides what is found with a picture of how near everything is, as graphics cards do it. Lines are then cut where
//! they go behind something, to within a pixel of that picture.

use std::collections::{HashMap, HashSet};

use crate::step::{Point, cross, dot, minus, unit};

type At = [f64; 2];
/// A line on the paper.
pub type Line = [At; 2];

/// Models with more triangles than this take longer than anyone waits. Their box is drawn instead.
pub const MOST_TRIANGLES: usize = 600_000;
/// Points nearer to each other than this are the same, in units of the model.
const SAME: f64 = 1e-3;
/// Edges whose faces turn more than this, in degrees, can be seen as lines.
const CREASE: f64 = 25.0;
/// How large the picture of depths is at most, and how many of its pixels there are for a unit.
const MOST_PIXELS: f64 = 2400.0;
const FINEST: f64 = 30.0;
/// No face on that side of an edge.
const NONE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy)]
struct Rim {
    ends: [u32; 2],
    faces: [u32; 2],
}

/// Triangles that know their neighbors.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    points: Vec<Point>,
    faces: Vec<[u32; 3]>,
    rims: Vec<Rim>,
    /// Lines that are on a surface, such as the edge of a hole.
    marks: Vec<[Point; 2]>,
}

impl Mesh {
    /// Nothing if there are too many triangles.
    pub fn new(triangles: impl Iterator<Item = [Point; 3]>) -> Option<Self> {
        let mut mesh = Self::default();
        let mut known: HashMap<[i64; 3], u32> = HashMap::new();
        let mut rims: HashMap<[u32; 2], usize> = HashMap::new();
        for triangle in triangles {
            if mesh.faces.len() >= MOST_TRIANGLES {
                return None;
            }
            if !triangle.iter().flatten().all(|v| v.is_finite()) {
                continue;
            }
            let corners = triangle.map(|p| {
                let key = p.map(|v| (v / SAME).round() as i64);
                *known.entry(key).or_insert_with(|| {
                    mesh.points.push(p);
                    mesh.points.len() as u32 - 1
                })
            });
            let [a, b, c] = corners;
            if a == b || b == c || a == c {
                continue;
            }
            let face = mesh.faces.len() as u32;
            mesh.faces.push(corners);
            for [from, to] in [[a, b], [b, c], [c, a]] {
                let key = [from.min(to), from.max(to)];
                match rims.get(&key) {
                    Some(&i) if mesh.rims[i].faces[1] == NONE => mesh.rims[i].faces[1] = face,
                    Some(_) => {}
                    None => {
                        rims.insert(key, mesh.rims.len());
                        mesh.rims.push(Rim {
                            ends: key,
                            faces: [face, NONE],
                        });
                    }
                }
            }
        }
        Some(mesh)
    }

    /// An area with a height, given the triangles that it consists of.
    pub fn prism(rings: &[Vec<At>], triangles: &[[At; 3]], [low, high]: [f64; 2]) -> Self {
        let at = |[x, y]: At, z: f64| [x, y, z];
        let flat = triangles.iter().flat_map(|t| {
            let area = (t[1][0] - t[0][0]) * (t[2][1] - t[0][1])
                - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0]);
            let [a, b, c] = if area < 0.0 { [t[0], t[2], t[1]] } else { *t };
            [
                [at(a, high), at(b, high), at(c, high)],
                [at(a, low), at(c, low), at(b, low)],
            ]
        });
        let walls = rings.iter().flat_map(|ring| {
            let next = ring.iter().cycle().skip(1);
            ring.iter().zip(next).flat_map(|(a, b)| {
                [
                    [at(*a, low), at(*b, low), at(*b, high)],
                    [at(*a, low), at(*b, high), at(*a, high)],
                ]
            })
        });
        Self::new(flat.chain(walls)).unwrap_or_default()
    }

    /// Draws a line on a surface.
    pub fn mark(&mut self, ring: &[Point]) {
        self.marks.extend(ring.array_windows().copied());
    }

    /// The same at another place.
    pub fn placed(&self, place: impl Fn(Point) -> Point) -> Self {
        Self {
            points: self.points.iter().map(|p| place(*p)).collect(),
            faces: self.faces.clone(),
            rims: self.rims.clone(),
            marks: self.marks.iter().map(|l| l.map(&place)).collect(),
        }
    }
}

/// Where somebody looks from: which way is right and up on the paper, and which way is toward them.
#[derive(Debug, Clone, Copy)]
pub struct Eye {
    right: Point,
    up: Point,
    near: Point,
}

impl Eye {
    pub fn new(right: Point, up: Point, near: Point) -> Self {
        Self { right, up, near }
    }

    /// The four directions of Altium's isometric views. Corners of boards in its files are where these put them.
    pub fn isometric(name: &str) -> Option<Self> {
        let (half, third, sixth) = (0.5f64.sqrt(), (1.0f64 / 3.0).sqrt(), (1.0f64 / 6.0).sqrt());
        let long = (2.0f64 / 3.0).sqrt();
        let [right, up, near] = match name {
            "ISOTop" => [[half, 0.0, -half], [-sixth, long, -sixth], [third; 3]],
            "ISOBottom" => [
                [half, 0.0, half],
                [-sixth, -long, sixth],
                [third, -third, -third],
            ],
            "ISOFront" => [
                [half, half, 0.0],
                [-sixth, sixth, long],
                [third, -third, third],
            ],
            "ISOBack" => [
                [half, -half, 0.0],
                [-sixth, -sixth, -long],
                [third, third, -third],
            ],
            _ => return None,
        };
        Some(Self { right, up, near })
    }

    fn see(&self, p: Point) -> Point {
        [dot(p, self.right), dot(p, self.up), dot(p, self.near)]
    }
}

/// How near the nearest surface is, for each pixel.
struct Depths {
    low: At,
    /// Pixels in a unit.
    fine: f64,
    size: [usize; 2],
    near: Vec<f32>,
}

impl Depths {
    fn new([l, b, r, t]: [f64; 4]) -> Self {
        let longest = (r - l).max(t - b).max(1e-3);
        let fine = (MOST_PIXELS / longest).min(FINEST);
        let size = [r - l, t - b].map(|v| (v * fine).ceil() as usize + 3);
        Self {
            low: [l - 1.0 / fine, b - 1.0 / fine],
            fine,
            size,
            near: vec![f32::NEG_INFINITY; size[0] * size[1]],
        }
    }

    fn pixel(&self, [x, y, z]: Point) -> Point {
        [
            (x - self.low[0]) * self.fine,
            (y - self.low[1]) * self.fine,
            z,
        ]
    }

    fn fill(&mut self, triangle: [Point; 3]) {
        let [a, b, c] = triangle.map(|p| self.pixel(p));
        let whole = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if whole.abs() < 1e-9 {
            return;
        }
        let range = |i: usize| {
            let low = a[i].min(b[i]).min(c[i]).ceil().max(0.0) as usize;
            let high = a[i].max(b[i]).max(c[i]).floor().max(0.0) as usize;
            (low, high.min(self.size[i] - 1))
        };
        let ((left, right), (bottom, top)) = (range(0), range(1));
        for y in bottom..=top {
            for x in left..=right {
                let (px, py) = (x as f64, y as f64);
                let v = ((px - a[0]) * (c[1] - a[1]) - (py - a[1]) * (c[0] - a[0])) / whole;
                let w = ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) / whole;
                if v < -1e-9 || w < -1e-9 || v + w > 1.0 + 1e-9 {
                    continue;
                }
                let z = (a[2] + v * (b[2] - a[2]) + w * (c[2] - a[2])) as f32;
                let near = &mut self.near[y * self.size[0] + x];
                *near = near.max(z);
            }
        }
    }

    /// Whether a point can be seen. Next to it is enough, because surfaces that turn away are nearer just beside
    /// their own edge.
    fn is_seen(&self, p: Point) -> bool {
        let close = 0.05 + 2.0 / self.fine;
        let [x, y, z] = self.pixel(p);
        let (x, y) = (x.round() as i64, y.round() as i64);
        let around = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (x + i, y + j)));
        around
            .filter_map(|(x, y)| {
                let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
                (x < self.size[0] && y < self.size[1]).then(|| self.near[y * self.size[0] + x])
            })
            .any(|near| f64::from(near) <= z + close)
    }

    /// The parts of a line that can be seen.
    fn cut(&self, a: Point, b: Point, into: &mut Vec<Line>) {
        /// Shorter pieces of a longer line are only where something else ends.
        const LEAST: usize = 2;
        let long = (b[0] - a[0]).hypot(b[1] - a[1]) * self.fine;
        let steps = (long.ceil() as usize).clamp(1, 10_000);
        let at = |t: f64| [0, 1, 2].map(|i| a[i] + t * (b[i] - a[i]));
        let flat = |i: usize| {
            let [x, y, _] = at(i as f64 / steps as f64);
            [x, y]
        };
        let mut from = None;
        for i in 0..=steps {
            let is_seen = i < steps && self.is_seen(at((i as f64 + 0.5) / steps as f64));
            match (is_seen, from) {
                (true, None) => from = Some(i),
                (false, Some(start)) => {
                    if i - start >= LEAST || i - start == steps {
                        into.push([flat(start), flat(i)]);
                    }
                    from = None;
                }
                _ => {}
            }
        }
    }
}

/// What one sees of some shapes.
pub struct Seen {
    pub lines: Vec<Line>,
    /// Left, bottom, right and top.
    pub area: [f64; 4],
    /// The outlines of everything together, if they were asked for.
    pub outlines: Vec<Vec<At>>,
}

pub fn look(meshes: &[&Mesh], eye: &Eye, with_outlines: bool) -> Option<Seen> {
    let seen: Vec<Vec<Point>> = meshes
        .iter()
        .map(|m| m.points.iter().map(|p| eye.see(*p)).collect())
        .collect();
    let mut area = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for [x, y, _] in seen.iter().flatten() {
        area = [
            area[0].min(*x),
            area[1].min(*y),
            area[2].max(*x),
            area[3].max(*y),
        ];
    }
    if area[0] > area[2] {
        return None;
    }
    let mut depths = Depths::new(area);
    for (mesh, points) in meshes.iter().zip(&seen) {
        for face in &mesh.faces {
            depths.fill(face.map(|i| points[i as usize]));
        }
    }
    let crease = CREASE.to_radians().cos();
    let mut found = Vec::new();
    for (mesh, points) in meshes.iter().zip(&seen) {
        let normal = |face: u32| {
            let [a, b, c] = mesh.faces.get(face as usize)?.map(|i| points[i as usize]);
            unit(cross(minus(b, a), minus(c, a)))
        };
        for rim in &mesh.rims {
            let is_drawn = match rim.faces.map(normal) {
                [Some(a), Some(b)] => {
                    // Where a round surface turns away, and where two faces meet.
                    let turns = (a[2] > 1e-6) != (b[2] > 1e-6);
                    (turns && (a[2] - b[2]).abs() > 1e-6) || dot(a, b) < crease
                }
                _ => true,
            };
            if is_drawn {
                let [a, b] = rim.ends.map(|i| points[i as usize]);
                depths.cut(a, b, &mut found);
            }
        }
        for mark in &mesh.marks {
            let [a, b] = mark.map(|p| eye.see(p));
            depths.cut(a, b, &mut found);
        }
    }
    // Edges behind each other are one line on the paper.
    let mut known = HashSet::new();
    found.retain(|line| {
        let [a, b] = line.map(|p| p.map(|v| (v * 100.0).round() as i64));
        a != b && known.insert([a.min(b), a.max(b)])
    });
    let outlines = if with_outlines {
        outlines(meshes, &seen, &depths)
    } else {
        Vec::new()
    };
    Some(Seen {
        lines: found,
        area,
        outlines,
    })
}

fn outlines(meshes: &[&Mesh], seen: &[Vec<Point>], depths: &Depths) -> Vec<Vec<At>> {
    /// Smaller pieces can't be seen, in square units.
    const LEAST: f64 = 0.02;
    let covered = Covered::new(depths);
    let mut shadows = Vec::new();
    let mut known = HashSet::new();
    for (mesh, points) in meshes.iter().zip(seen) {
        for face in &mesh.faces {
            let corners = face.map(|i| points[i as usize]);
            // What is well inside doesn't change the outline, and that is nearly everything.
            if covered.is_around(corners.map(|p| depths.pixel(p))) {
                continue;
            }
            let [a, b, c] = corners.map(|[x, y, _]| [x, y]);
            // Rows of pins or balls are exactly behind each other.
            let mut key = [a, b, c].map(|p| p.map(|v| (v * 1000.0).round() as i64));
            key.sort_unstable();
            if !known.insert(key) {
                continue;
            }
            let twice = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if twice > 1e-9 {
                shadows.push(vec![a, b, c]);
            } else if twice < -1e-9 {
                shadows.push(vec![a, c, b]);
            }
        }
    }
    let size = |ring: &[At]| {
        let next = ring.iter().cycle().skip(1);
        let twice = ring
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1]);
        twice.sum::<f64>().abs() / 2.0
    };
    let areas = super::pour::merged_in_order(&shadows);
    let outer = areas.into_iter().filter_map(|a| a.into_iter().next());
    outer
        .map(|ring| straight(&ring))
        .filter(|ring| ring.len() > 2 && size(ring) > LEAST)
        .collect()
}

/// How many pixels have something on them, from the lower left corner up to each.
struct Covered {
    size: [usize; 2],
    sums: Vec<u32>,
}

impl Covered {
    fn new(depths: &Depths) -> Self {
        let [wide, high] = depths.size;
        let mut sums = vec![0u32; (wide + 1) * (high + 1)];
        for y in 0..high {
            let mut row = 0;
            for x in 0..wide {
                row += u32::from(depths.near[y * wide + x] > f32::NEG_INFINITY);
                sums[(y + 1) * (wide + 1) + x + 1] = sums[y * (wide + 1) + x + 1] + row;
            }
        }
        Self {
            size: depths.size,
            sums,
        }
    }

    /// Whether there is something on all pixels near a triangle.
    fn is_around(&self, corners: [Point; 3]) -> bool {
        let range = |i: usize| {
            let all = corners.map(|p| p[i]);
            let low = all.into_iter().fold(f64::MAX, f64::min).floor() - 2.0;
            let high = all.into_iter().fold(f64::MIN, f64::max).ceil() + 3.0;
            (low >= 0.0 && high <= self.size[i] as f64).then_some((low as usize, high as usize))
        };
        let (Some((l, r)), Some((b, t))) = (range(0), range(1)) else {
            return false;
        };
        let sum = |x: usize, y: usize| u64::from(self.sums[y * (self.size[0] + 1) + x]);
        sum(r, t) + sum(l, b) - sum(l, t) - sum(r, b) == ((r - l) * (t - b)) as u64
    }
}

/// Leaves out points that are on the line between their neighbors.
fn straight(ring: &[At]) -> Vec<At> {
    const OFF: f64 = 0.005;
    let mut kept: Vec<At> = Vec::new();
    for (i, p) in ring.iter().enumerate() {
        let before = kept.last().copied().unwrap_or(ring[ring.len() - 1]);
        let after = ring[(i + 1) % ring.len()];
        let (x, y) = (after[0] - before[0], after[1] - before[1]);
        let long = x.hypot(y);
        let off = if long < 1e-9 {
            (p[0] - before[0]).hypot(p[1] - before[1])
        } else {
            ((p[0] - before[0]) * y - (p[1] - before[1]) * x).abs() / long
        };
        if off > OFF {
            kept.push(*p);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(low: f64, high: f64, from: f64, to: f64) -> Mesh {
        let ring = vec![[from, from], [to, from], [to, to], [from, to]];
        let triangles = [[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]];
        Mesh::prism(&[ring], &triangles, [low, high])
    }

    fn long(lines: &[Line]) -> f64 {
        lines
            .iter()
            .map(|[a, b]| (b[0] - a[0]).hypot(b[1] - a[1]))
            .sum()
    }

    /// Nine of the twelve edges of a cube can be seen from a corner, each √⅔ as long as it is.
    #[test]
    fn a_cube_has_nine_lines() {
        let cube = cube(0.0, 10.0, 0.0, 10.0);
        for name in ["ISOTop", "ISOBottom", "ISOFront", "ISOBack"] {
            let eye = Eye::isometric(name).unwrap();
            let Seen {
                lines: found,
                outlines,
                ..
            } = look(&[&cube], &eye, true).unwrap();
            let wanted = 90.0 * (2.0f64 / 3.0).sqrt();
            assert!((long(&found) - wanted).abs() < 1.0, "{name}: {found:?}");
            assert_eq!((outlines.len(), outlines[0].len()), (1, 6), "{name}");
        }
    }

    /// From above, a low cube is hidden under a larger one, and seen beside or on top of it.
    #[test]
    fn what_is_behind_is_hidden() {
        let above = Eye::new([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let (large, small) = (cube(0.0, 10.0, 0.0, 20.0), cube(-9.0, -5.0, 5.0, 10.0));
        let found = look(&[&large, &small], &above, false).unwrap().lines;
        assert!((long(&found) - 80.0).abs() < 1.0, "{}", long(&found));
        let on_top = small.placed(|[x, y, z]| [x, y, z + 20.0]);
        let found = look(&[&large, &on_top], &above, false).unwrap().lines;
        assert!((long(&found) - 100.0).abs() < 1.0, "{}", long(&found));
        let half = small.placed(|[x, y, z]| [x + 12.5, y, z]);
        let Seen {
            lines: found, area, ..
        } = look(&[&large, &half], &above, false).unwrap();
        // Half of two sides, and the one that is outside.
        assert!((long(&found) - 90.0).abs() < 1.5, "{}", long(&found));
        assert!((area[2] - 22.5).abs() < 1e-9);
    }

    /// Triangles that are well inside are left out, and the outline has to be the same.
    #[test]
    fn many_triangles_have_one_outline() {
        let count = 40;
        let at = |i: usize, j: usize| [i as f64, j as f64, 0.0];
        let tiles = (0..count).flat_map(|i| (0..count).map(move |j| (i, j)));
        let triangles = tiles.flat_map(|(i, j)| {
            [
                [at(i, j), at(i + 1, j), at(i + 1, j + 1)],
                [at(i, j), at(i + 1, j + 1), at(i, j + 1)],
            ]
        });
        let mesh = Mesh::new(triangles).unwrap();
        let above = Eye::new([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let seen = look(&[&mesh], &above, true).unwrap();
        assert_eq!(seen.outlines.len(), 1);
        assert_eq!(seen.outlines[0].len(), 4, "{:?}", seen.outlines);
        assert!((long(&seen.lines) - 160.0).abs() < 1.0);
    }

    /// Where the points of a board are in Altium's files: along X, along Y, and up.
    #[test]
    fn isometric_views_look_from_where_altium_does() {
        let (c, s, k) = (0.5f64.sqrt(), (1.0f64 / 6.0).sqrt(), (2.0f64 / 3.0).sqrt());
        let sides = [
            ("ISOTop", [[c, -s], [0.0, k], [-c, -s]]),
            ("ISOBottom", [[c, -s], [0.0, -k], [c, s]]),
            ("ISOFront", [[c, -s], [c, s], [0.0, k]]),
            ("ISOBack", [[c, -s], [-c, -s], [0.0, -k]]),
        ];
        for (name, axes) in sides {
            let eye = Eye::isometric(name).unwrap();
            for (i, expected) in axes.into_iter().enumerate() {
                let mut axis = [0.0; 3];
                axis[i] = 1.0;
                let [x, y, _] = eye.see(axis);
                let gap = (x - expected[0]).hypot(y - expected[1]);
                assert!(gap < 1e-9, "{name} {i}: {x} {y}");
            }
        }
        assert!(Eye::isometric("Top").is_none());
    }
}
