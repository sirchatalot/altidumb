//! Cuts a face into triangles: its edges are put in the flat coordinates of its surface, what is between them
//! is filled there, and split until it follows the surface.
//!
//! Points on edges are the same for both faces next to an edge, so that there are no gaps.

use std::collections::{HashMap, HashSet};

use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers};

use super::space::{Point, cross, distance, dot, minus};
use super::surfaces::{Place, Surface};

/// A corner of a triangle, and which way the face looks there.
pub type Corner = (Point, Point);

#[derive(Debug, Clone, Copy)]
struct Spot {
    place: Place,
    at: Point,
    /// Whether the line from here to the next spot was added, and isn't an edge of the face.
    is_cut: bool,
}

impl Spot {
    fn new(place: Place, at: Point) -> Self {
        Self {
            place,
            at,
            is_cut: false,
        }
    }

    /// One on a line that isn't an edge.
    fn cut(surface: &Surface, place: Place) -> Self {
        Self {
            place,
            at: surface.at(place),
            is_cut: true,
        }
    }
}

/// A line around a part of the face, in the coordinates of the surface.
#[derive(Debug, Clone)]
struct Ring {
    spots: Vec<Spot>,
    /// How often it goes around in each direction before it is back.
    turns: [i32; 2],
}

/// More would be a mistake, or not seen.
const MOST_TRIANGLES: usize = 60_000;

/// The triangles of a face. `rings` go around it with the face on their left, as seen from outside.
/// `outwards` tells whether the face looks the same way as its surface. `None` if it can't be drawn.
pub fn fill(
    surface: &Surface,
    rings: &[Vec<Point>],
    outwards: bool,
    tolerance: f64,
) -> Option<Vec<[Corner; 3]>> {
    if rings.iter().any(Vec::is_empty) {
        return None;
    }
    let rings: Vec<_> = rings.iter().map(|r| flatten(surface, r)).collect();
    let polygons = close(surface, rings, outwards)?;
    let mut mesh = Mesh::fill(surface, &polygons)?;
    let steps = surface.steps(tolerance);
    mesh.turn_lines(steps);
    mesh.split(surface, steps);
    let normal = |place: Place| {
        let normal = surface.normal(place);
        if outwards { normal } else { normal.map(|v| -v) }
    };
    let triangles = mesh.triangles.iter().filter_map(|t| {
        let [a, b, c] = t.map(|i| mesh.spots[i]);
        // They all go the same way around in the coordinates of the surface.
        let [b, c] = if outwards { [b, c] } else { [c, b] };
        let across = cross(minus(b.at, a.at), minus(c.at, a.at));
        let sides = [minus(b.at, a.at), minus(c.at, a.at), minus(c.at, b.at)];
        let longest = sides.map(|s| dot(s, s)).into_iter().fold(0.0, f64::max);
        // One without any area shows nothing, and looks anywhere.
        if dot(across, across) <= 1e-12 * longest * longest {
            return None;
        }
        Some([a, b, c].map(|s| (s.at, normal(s.place))))
    });
    Some(triangles.collect())
}

/// Puts a ring in the coordinates of a surface, so that neighbours there are neighbours on the surface.
fn flatten(surface: &Surface, ring: &[Point]) -> Ring {
    let periods = surface.periods();
    let poles = surface.poles();
    let pole = |place: Place, at: Point| {
        let is_there =
            |v: &&f64| distance(surface.at([place[0], **v]), at) < 1e-7 * (1.0 + v.abs());
        poles.iter().find(is_there).copied()
    };
    let mut last: Option<Place> = None;
    let places: Vec<_> = ring
        .iter()
        .map(|at| {
            let place = surface.place(*at, last);
            last = Some(place);
            (place, pole(place, *at), *at)
        })
        .collect();
    // Where the first coordinate means something.
    let start = places.iter().position(|p| p.1.is_none()).unwrap_or(0);
    let next_to = |place: Place, near: Place| {
        [0, 1].map(|i| match periods[i] {
            Some(period) => place[i] + ((near[i] - place[i]) / period).round() * period,
            None => place[i],
        })
    };
    let mut spots: Vec<Spot> = Vec::with_capacity(places.len() + 2);
    let mut at_pole = None;
    let mut end = None;
    for i in 0..=places.len() {
        let (place, pole, at) = places[(start + i) % places.len()];
        let before = spots.last().map_or(place, |s| s.place);
        if let Some(v) = pole {
            if at_pole.is_none() {
                let place = [before[0], v];
                spots.push(Spot::new(place, at));
            }
            at_pole = Some((v, at));
            continue;
        }
        let place = next_to(place, before);
        if let Some((v, at)) = at_pole.take() {
            let place = [place[0], v];
            spots.push(Spot::new(place, at));
        }
        if i == places.len() {
            end = Some(place);
        } else {
            spots.push(Spot::new(place, at));
        }
    }
    let begin = spots.first().map_or([0.0; 2], |s| s.place);
    let turns = [0, 1].map(|i| match (periods[i], end) {
        (Some(period), Some(end)) => ((end[i] - begin[i]) / period).round() as i32,
        _ => 0,
    });
    Ring { spots, turns }
}

fn area(spots: &[Spot]) -> f64 {
    let next = spots.iter().cycle().skip(1);
    let twice = spots.iter().zip(next).map(|(a, b)| {
        let (a, b) = (a.place, b.place);
        a[0] * b[1] - b[0] * a[1]
    });
    twice.sum::<f64>() / 2.0
}

fn moved(spots: &[Spot], axis: usize, by: f64) -> Vec<Spot> {
    let mut spots = spots.to_vec();
    spots.iter_mut().for_each(|s| s.place[axis] += by);
    spots
}

fn middle(spots: &[Spot], axis: usize) -> f64 {
    let places = spots.iter().map(|s| s.place[axis]);
    let [low, high] = places.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| {
        [a.min(v), b.max(v)]
    });
    (low + high) / 2.0
}

/// Makes polygons of rings. Those that go around a cylinder and the like are cut open.
fn close(surface: &Surface, rings: Vec<Ring>, outwards: bool) -> Option<Vec<Vec<Spot>>> {
    let periods = surface.periods();
    let (mut plain, around): (Vec<_>, Vec<_>) = rings
        .into_iter()
        .filter(|r| r.spots.len() > 1)
        .partition(|r| r.turns == [0, 0]);
    let mut polygons = Vec::new();
    if let Some(first) = around.first() {
        let axis = usize::from(first.turns[0] == 0);
        let period = periods[axis]?;
        let mut around: Vec<_> = around
            .into_iter()
            .map(|r| (middle(&r.spots, 1 - axis), r))
            .collect();
        around.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut around = around.into_iter().map(|r| r.1);
        while let Some(one) = around.next() {
            polygons.push(match around.next() {
                Some(other) => {
                    // What is between them on a torus depends on which way they go: it is on their left.
                    let is_below = |r: &Ring| (r.turns[axis] > 0) == ((axis == 0) == outwards);
                    let (one, mut other) = match periods[1 - axis] {
                        Some(_) if !is_below(&one) => (other, one),
                        _ => (one, other),
                    };
                    if let Some(all) = periods[1 - axis] {
                        let up = middle(&other.spots, 1 - axis) - middle(&one.spots, 1 - axis);
                        other.spots = moved(&other.spots, 1 - axis, up.rem_euclid(all) - up);
                    }
                    join(one, other, axis, period)
                }
                None => {
                    // On the side of the ring that is on its left as the surface looks.
                    let is_up = (one.turns[axis] > 0) == outwards;
                    let poles = surface.poles();
                    let at = middle(&one.spots, 1);
                    let beyond = |v: &&f64| (**v > at) == is_up;
                    let v = *poles.iter().find(beyond).or(poles.first())?;
                    let mut spots = one.spots;
                    let [begin, end] = [spots[0], closing(&spots, axis, one.turns[axis], period)];
                    spots.push(end);
                    for u in [end.place[0], begin.place[0]] {
                        spots.push(Spot::cut(surface, [u, v]));
                    }
                    spots
                }
            });
        }
    } else {
        let size = |r: &Ring| area(&r.spots).abs();
        let outer = (0..plain.len()).max_by(|a, b| size(&plain[*a]).total_cmp(&size(&plain[*b])));
        match (surface.whole(), outer) {
            // Around nothing, or around what isn't part of the face: then it is all the rest.
            (Some([low, high]), outer)
                if outer.is_none_or(|o| {
                    let all = (high[0] - low[0]) * (high[1] - low[1]);
                    let own = area(&plain[o].spots);
                    own.abs() < 1e-6 * all || (own > 0.0) != outwards
                }) =>
            {
                let corners = [low, [high[0], low[1]], high, [low[0], high[1]]];
                let spots = corners.map(|place| Spot::cut(surface, place));
                polygons.push(spots.to_vec());
                plain.retain(|r| size(r) > 1e-9);
            }
            (_, Some(outer)) => polygons.push(plain.swap_remove(outer).spots),
            _ => return None,
        }
    }
    // Holes can have been put on another turn than what they are in.
    for ring in plain {
        let mut spots = ring.spots;
        for axis in [0, 1] {
            let Some(period) = periods[axis] else {
                continue;
            };
            let own = middle(&spots, axis);
            let around = polygons.iter().map(|p| middle(p, axis));
            let nearest = around.min_by(|a, b| (a - own).abs().total_cmp(&(b - own).abs()))?;
            spots = moved(&spots, axis, ((nearest - own) / period).round() * period);
        }
        polygons.push(spots);
    }
    Some(polygons)
}

/// Where a ring is back at its first spot.
fn closing(spots: &[Spot], axis: usize, turns: i32, period: f64) -> Spot {
    let mut end = spots[0];
    end.place[axis] += f64::from(turns.signum()) * period;
    end.is_cut = true;
    end
}

/// Cuts what is between two rings open, along a line from one to the other.
fn join(one: Ring, other: Ring, axis: usize, period: f64) -> Vec<Spot> {
    let facing = |ring: Ring, sign: i32| {
        let mut ring = ring;
        if ring.turns[axis].signum() != sign {
            let own = ring.turns[axis];
            let end = closing(&ring.spots, axis, own, period);
            let end = Spot {
                is_cut: false,
                ..end
            };
            // Backwards from its end, which is where it began.
            ring.spots.push(end);
            ring.spots.remove(0);
            ring.spots.reverse();
        }
        ring.spots
    };
    let mut spots = facing(one, 1);
    let back = facing(other, -1);
    let end = closing(&spots, axis, 1, period);
    spots.push(end);
    let from = end.place[axis];
    let away = |s: &Spot| {
        let by = (s.place[axis] - from) / period;
        (by - by.round()).abs()
    };
    let start = (0..back.len()).min_by(|a, b| away(&back[*a]).total_cmp(&away(&back[*b])));
    let start = start.unwrap_or(0);
    let by = ((from - back[start].place[axis]) / period).round() * period;
    spots.extend(moved(&back[start..], axis, by));
    spots.extend(moved(&back[..start], axis, by - period));
    spots.push(closing(&moved(&back[start..], axis, by), axis, -1, period));
    spots
}

struct Mesh {
    spots: Vec<Spot>,
    triangles: Vec<[usize; 3]>,
    /// Lines on edges of the face, which the face on the other side has as well.
    edges: HashSet<(usize, usize)>,
}

/// Twice the area of a triangle that has none, with some rounding.
const FLAT: f64 = 1e-9;

fn pair(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

impl Mesh {
    fn fill(surface: &Surface, polygons: &[Vec<Spot>]) -> Option<Self> {
        let mut spots = Vec::new();
        let mut edges = HashSet::new();
        // Which spot each point of the path is.
        let mut spot_of = HashMap::new();
        // Numbers of about the same size, whatever the units.
        let all = || polygons.iter().flatten().map(|s| s.place);
        let low = all().fold([f64::INFINITY; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
        let high = all().fold([f64::NEG_INFINITY; 2], |a, b| {
            [a[0].max(b[0]), a[1].max(b[1])]
        });
        let size = [0, 1].map(|i| (high[i] - low[i]).max(1e-12) / 1000.0);
        // `min` and `max` leave out what is no number.
        let is_fine = all().chain([size]).flatten().all(f64::is_finite);
        if !is_fine {
            return None;
        }
        let shown = |p: Place| {
            point(
                ((p[0] - low[0]) / size[0]) as f32,
                ((p[1] - low[1]) / size[1]) as f32,
            )
        };
        let mut path = Path::builder();
        for polygon in polygons {
            let first = spots.len();
            for (i, spot) in polygon.iter().enumerate() {
                let id = match i {
                    0 => path.begin(shown(spot.place)),
                    _ => path.line_to(shown(spot.place)),
                };
                spot_of.insert(id, spots.len());
                spots.push(*spot);
                let next = (i + 1) % polygon.len();
                // At a pole, a line is only a point.
                if !spot.is_cut && spot.at != polygon[next].at {
                    edges.insert(pair(first + i, first + next));
                }
            }
            path.end(true);
        }
        let mut buffers: VertexBuffers<_, u32> = VertexBuffers::new();
        let mut output = BuffersBuilder::new(&mut buffers, |vertex: FillVertex| {
            (vertex.as_endpoint_id(), vertex.position())
        });
        let options = FillOptions::even_odd();
        let path = path.build();
        let filled = FillTessellator::new().tessellate_with_ids(
            path.id_iter(),
            &path,
            None,
            &options,
            &mut output,
        );
        filled.ok()?;
        let corners = buffers.vertices.iter().map(|(id, at)| {
            if let Some(spot) = id.and_then(|id| spot_of.get(&id)) {
                return *spot;
            }
            // Where edges cross, which real faces don't have.
            let place = [
                low[0] + f64::from(at.x) * size[0],
                low[1] + f64::from(at.y) * size[1],
            ];
            let at = surface.at(place);
            spots.push(Spot::new(place, at));
            spots.len() - 1
        });
        let corners: Vec<_> = corners.collect();
        let corner = |i: &u32| corners[*i as usize];
        let (triangles, _) = buffers.indices.as_chunks::<3>();
        let mut triangles: Vec<[usize; 3]> = triangles
            .iter()
            .map(|t| [corner(&t[0]), corner(&t[1]), corner(&t[2])])
            .collect();
        // They all go the same way around, also those without any area along a straight edge.
        let own = |t: &[usize; 3]| side(spots[t[0]].place, spots[t[1]].place, spots[t[2]].place);
        if triangles.iter().map(own).sum::<f64>() < 0.0 {
            triangles.iter_mut().for_each(|t| t.swap(1, 2));
        }
        Some(Self {
            spots,
            triangles,
            edges,
        })
    }

    /// Turns lines between two triangles where that makes both rounder, as measured in steps. On a cylinder,
    /// lines then go along it, and need no splitting.
    fn turn_lines(&mut self, steps: Place) {
        if steps.iter().all(|s| s.is_infinite()) {
            return;
        }
        // Along what is straight, distances hardly count.
        let all = || self.spots.iter().map(|s| s.place);
        let size = [0, 1].map(|i| {
            let [low, high] = all().fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], p| {
                [a.min(p[i]), b.max(p[i])]
            });
            if steps[i].is_finite() {
                steps[i]
            } else {
                (high - low).max(1e-9) * 10.0
            }
        });
        let places: Vec<Place> = all().map(|p| [p[0] / size[0], p[1] / size[1]]).collect();
        let mut beside: HashMap<(usize, usize), [usize; 2]> = HashMap::new();
        let lines = |t: [usize; 3]| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]];
        for (i, triangle) in self.triangles.iter().enumerate() {
            for [a, b] in lines(*triangle) {
                let of = beside.entry(pair(a, b)).or_insert([usize::MAX; 2]);
                of[usize::from(of[0] != usize::MAX)] = i;
            }
        }
        let is_inner = |line: &(usize, usize)| !self.edges.contains(line);
        let mut open: Vec<_> = beside.keys().copied().filter(is_inner).collect();
        // In the same order every time.
        open.sort_unstable();
        let mut patience = open.len() * 20;
        while let Some(line) = open.pop() {
            let Some(&[one, other]) = beside.get(&line) else {
                continue;
            };
            if one == usize::MAX || other == usize::MAX || patience == 0 {
                continue;
            }
            patience -= 1;
            // The line from a to b as the first triangle has it, and the corners on both sides.
            let has = |t: [usize; 3], [a, b]: [usize; 2]| lines(t).contains(&[a, b]);
            let [a, b] = match has(self.triangles[one], [line.0, line.1]) {
                true => [line.0, line.1],
                false => [line.1, line.0],
            };
            let far = |t: usize| self.triangles[t].into_iter().find(|c| *c != a && *c != b);
            let (Some(c), Some(d)) = (far(one), far(other)) else {
                continue;
            };
            if c == d || !has(self.triangles[other], [b, a]) || beside.contains_key(&pair(c, d)) {
                continue;
            }
            let [pa, pb, pc, pd] = [a, b, c, d].map(|i| places[i]);
            let is_better = side(pa, pb, pc) <= FLAT || is_in_circle([pa, pb, pc], pd);
            if !is_better || side(pc, pa, pd) <= FLAT || side(pd, pb, pc) <= FLAT {
                continue;
            }
            beside.remove(&line);
            self.triangles[one] = [c, a, d];
            self.triangles[other] = [d, b, c];
            beside.insert(pair(c, d), [one, other]);
            for (line, from, to) in [(pair(a, d), other, one), (pair(b, c), one, other)] {
                if let Some(of) = beside.get_mut(&line) {
                    of.iter_mut().filter(|t| **t == from).for_each(|t| *t = to);
                }
            }
            let around = [pair(a, d), pair(d, b), pair(b, c), pair(c, a)];
            open.extend(around.iter().filter(|l| !self.edges.contains(l)));
        }
    }

    /// Splits lines inside the face that are longer than `steps`, until none are.
    fn split(&mut self, surface: &Surface, steps: Place) {
        if steps.iter().all(|s| s.is_infinite()) {
            return;
        }
        for _ in 0..10 {
            let mut middles: HashMap<(usize, usize), usize> = HashMap::new();
            let mut next = Vec::with_capacity(self.triangles.len() * 2);
            for triangle in std::mem::take(&mut self.triangles) {
                let [a, b, c] = triangle;
                let half = [[a, b], [b, c], [c, a]].map(|[a, b]| {
                    let line = pair(a, b);
                    let [from, to] = [self.spots[a], self.spots[b]].map(|s| s.place);
                    let is_long = (0..2).any(|i| (to[i] - from[i]).abs() > steps[i] * 1.2);
                    if !is_long || self.edges.contains(&line) {
                        return None;
                    }
                    Some(*middles.entry(line).or_insert_with(|| {
                        let place = [0, 1].map(|i| (from[i] + to[i]) / 2.0);
                        let at = surface.at(place);
                        self.spots.push(Spot::new(place, at));
                        self.spots.len() - 1
                    }))
                });
                match half {
                    [None, None, None] => next.push(triangle),
                    [Some(x), Some(y), Some(z)] => {
                        next.extend([[a, x, z], [x, b, y], [z, y, c], [x, y, z]]);
                    }
                    // Turned, so that the first line is split and the last isn't.
                    [Some(x), y, None] => cut(&mut next, [a, b, c], x, y),
                    [None, Some(x), y] => cut(&mut next, [b, c, a], x, y),
                    [y, None, Some(x)] => cut(&mut next, [c, a, b], x, y),
                }
            }
            self.triangles = next;
            self.turn_lines(steps);
            if middles.is_empty() || self.triangles.len() > MOST_TRIANGLES {
                break;
            }
        }
    }
}

/// Twice the area of a triangle, which is more than 0 if it goes counterclockwise.
fn side(a: Place, b: Place, c: Place) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

/// Whether a point is inside the circle through the corners of a triangle that goes counterclockwise.
fn is_in_circle(triangle: [Place; 3], d: Place) -> bool {
    let [a, b, c] = triangle.map(|p| [p[0] - d[0], p[1] - d[1]]);
    let far = |p: Place| p[0] * p[0] + p[1] * p[1];
    let flat = |a: Place, b: Place| a[0] * b[1] - b[0] * a[1];
    far(a) * flat(b, c) - far(b) * flat(a, c) + far(c) * flat(a, b) > 1e-12
}

/// Cuts a triangle whose first line has a new corner, and maybe its second.
fn cut(into: &mut Vec<[usize; 3]>, [a, b, c]: [usize; 3], x: usize, y: Option<usize>) {
    match y {
        None => into.extend([[a, x, c], [x, b, c]]),
        Some(y) => into.extend([[a, x, c], [x, y, c], [x, b, y]]),
    }
}
