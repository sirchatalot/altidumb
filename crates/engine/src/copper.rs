//! The copper of a board as plain geometry: what touches what, and how far apart things are.
//!
//! Every shape is a line or an area, made thicker by a radius. A track is a line, a round pad a
//! point, a rounded rectangle a smaller rectangle. Everything is in mils.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Arc, OnceLock};

pub type At = [f64; 2];

/// Less than this apart counts as touching, because files round to 0.0001 mil.
pub(crate) const TOUCH: f64 = 0.001;

#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub points: Vec<At>,
    /// Whether the points go around an area. Otherwise they are a line.
    pub filled: bool,
    pub holes: Vec<Vec<At>>,
    pub radius: f64,
}

/// One piece of copper.
#[derive(Debug, Clone)]
pub struct Copper {
    /// Its object number on the page.
    pub object: u32,
    pub net: Option<u32>,
    /// A bit for each copper layer, from the top.
    pub layers: u32,
    /// Separate faces of an undrilled or unplated pad share an object, not a barrel.
    pub(crate) joins_layers: bool,
    pub outline: Outline,
    /// Where connection lines can start: the middle of a pad, the ends of a track.
    pub anchors: Vec<At>,
    /// Left, bottom, right and top.
    pub bounds: [f64; 4],
    /// The sides by where they are, once they are needed. Only for outlines with many of them.
    strips: OnceLock<Arc<Strips>>,
}

type Side = (At, At);

/// The sides of a large outline, sorted into level strips, so that only a few have to be looked at.
#[derive(Debug)]
struct Strips {
    bottom: f64,
    height: f64,
    /// The sides with the number of their ring: 0 is the outer one, and the others are holes.
    sides: Vec<(usize, Side)>,
    /// The sides in each strip, by their numbers, in order.
    strips: Vec<Vec<u32>>,
}

impl Strips {
    /// With fewer sides it is quicker to look at all of them.
    const MANY: usize = 64;

    fn new(outline: &Outline, bounds: [f64; 4]) -> Self {
        let outer = ring_sides(&outline.points, outline.filled).map(|side| (0, side));
        let holes = outline.holes.iter().enumerate();
        let holes = holes.flat_map(|(i, h)| ring_sides(h, true).map(move |side| (i + 1, side)));
        let sides: Vec<_> = outer.chain(holes).collect();
        let count = (sides.len() / 8).clamp(1, 4096);
        let height = ((bounds[3] - bounds[1]) / count as f64).max(1e-6);
        let mut found = Self {
            bottom: bounds[1],
            height,
            strips: vec![Vec::new(); count],
            sides,
        };
        for (i, (_, (a, b))) in found.sides.iter().enumerate() {
            let (low, high) = (a[1].min(b[1]), a[1].max(b[1]));
            for strip in found.strip(low)..=found.strip(high) {
                found.strips[strip].push(i as u32);
            }
        }
        found
    }

    fn strip(&self, y: f64) -> usize {
        // Numbers below 0 become 0.
        (((y - self.bottom) / self.height) as usize).min(self.strips.len() - 1)
    }

    /// Whether a point is on the area: the same as `Outline::covers`.
    fn covers(&self, at: At) -> bool {
        let (mut ring, mut is_inside, mut is_covered) = (0, false, false);
        for &i in &self.strips[self.strip(at[1])] {
            let (own, side) = self.sides[i as usize];
            if own != ring {
                match ring {
                    0 => is_covered = is_inside,
                    _ if is_inside => return false,
                    _ => {}
                }
                (ring, is_inside) = (own, false);
            }
            if is_right_of(side, at) {
                is_inside = !is_inside;
            }
        }
        match ring {
            0 => is_inside,
            _ => is_covered && !is_inside,
        }
    }

    /// All sides that may be within some bounds, each once.
    fn near(&self, [left, bottom, right, top]: [f64; 4]) -> Vec<Side> {
        let (first, last) = (self.strip(bottom), self.strip(top));
        let mut found = Vec::new();
        for strip in first..=last {
            for &i in &self.strips[strip] {
                let (a, b) = self.sides[i as usize].1;
                let low = a[1].min(b[1]);
                let is_near = a[0].max(b[0]) >= left
                    && a[0].min(b[0]) <= right
                    && a[1].max(b[1]) >= bottom
                    && low <= top;
                // It is in all strips that it goes through, and counts in the first of these.
                if is_near && self.strip(low).max(first) == strip {
                    found.push((a, b));
                }
            }
        }
        found
    }
}

impl Outline {
    pub fn line(points: Vec<At>, width: f64) -> Self {
        Self {
            points,
            filled: false,
            holes: Vec::new(),
            radius: width / 2.0,
        }
    }

    pub fn area(points: Vec<At>, holes: Vec<Vec<At>>) -> Self {
        Self {
            points,
            filled: true,
            holes,
            radius: 0.0,
        }
    }

    /// A turned rectangle with rounded corners.
    pub fn rounded(center: At, size: At, degrees: f64, corner: f64) -> Self {
        // Sizes in damaged files can be below zero.
        let size = size.map(|v| v.max(0.0));
        let corner = corner.clamp(0.0, size[0].min(size[1]) / 2.0);
        let half = [size[0] / 2.0 - corner, size[1] / 2.0 - corner];
        let (sin, cos) = degrees.to_radians().sin_cos();
        let place = |x: f64, y: f64| [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos];
        let [x, y] = half;
        // Without a width or height it is a line or a point.
        let (points, filled) = if x < 1e-6 && y < 1e-6 {
            (vec![center], false)
        } else if x < 1e-6 || y < 1e-6 {
            (vec![place(-x, -y), place(x, y)], false)
        } else {
            let corners = [[-x, -y], [x, -y], [x, y], [-x, y]];
            (corners.map(|[x, y]| place(x, y)).to_vec(), true)
        };
        Self {
            points,
            filled,
            holes: Vec::new(),
            radius: corner,
        }
    }

    /// A turned rectangle without its corners.
    pub fn cut(center: At, size: At, degrees: f64, cut: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (x, y) = (size[0] / 2.0, size[1] / 2.0);
        let corners = [
            [x - cut, y],
            [cut - x, y],
            [-x, y - cut],
            [-x, cut - y],
            [cut - x, -y],
            [x - cut, -y],
            [x, cut - y],
            [x, y - cut],
        ];
        let place = |[x, y]: At| [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos];
        Self::area(corners.map(place).to_vec(), Vec::new())
    }

    pub fn bounds(&self) -> [f64; 4] {
        let r = self.radius;
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let points = self.points.iter();
        points.fold(start, |b, p| {
            [
                b[0].min(p[0] - r),
                b[1].min(p[1] - r),
                b[2].max(p[0] + r),
                b[3].max(p[1] + r),
            ]
        })
    }

    /// The middle of its bounds.
    pub fn middle(&self) -> At {
        let [left, bottom, right, top] = self.bounds();
        [(left + right) / 2.0, (bottom + top) / 2.0]
    }

    /// The sides of the outline and of its holes.
    fn sides(&self) -> impl Iterator<Item = (At, At)> + '_ {
        ring_sides(&self.points, self.filled)
            .chain(self.holes.iter().flat_map(|h| ring_sides(h, true)))
    }

    /// The side of what has only one, which can be a point.
    fn only_side(&self) -> Option<Side> {
        match self.points[..] {
            [from, to] if !self.filled => Some((from, to)),
            [at] if !self.filled => Some((at, at)),
            _ => None,
        }
    }

    /// Whether a point is on the area, not counting the radius.
    fn covers(&self, at: At) -> bool {
        self.filled && inside(&self.points, at) && !self.holes.iter().any(|h| inside(h, at))
    }

    /// How far apart two shapes are, and 0 if they touch. More than `limit` may be too much.
    pub fn distance(&self, other: &Self, limit: f64) -> f64 {
        self.distance_within(other, limit, self.bounds(), other.bounds())
    }

    /// Signed margin around a convex hole in a convex pad. Negative means the
    /// hole cuts through the edge. A slot is the
    /// segment between its two end centres, widened by the drill radius. Checking
    /// both centres also works for rotated slots and pads with rounded corners.
    pub(crate) fn ring_around(&self, hole: &Self) -> f64 {
        let margin = |&point: &At| {
            let distance = self
                .sides()
                .map(|side| gap(point, nearest(side, point)))
                .fold(f64::INFINITY, f64::min);
            let inset = if self.covers(point) {
                distance
            } else {
                -distance
            };
            inset + self.radius - hole.radius
        };
        hole.points.iter().map(margin).fold(f64::INFINITY, f64::min)
    }

    /// The nearest points of two shapes. If they touch, it is one point that both have.
    pub fn nearest_points(&self, other: &Self) -> (At, At) {
        let first = |o: &Self| o.points.first().copied();
        for (one, two) in [(self, other), (other, self)] {
            if let Some(at) = first(two).filter(|p| one.covers(*p)) {
                return (at, at);
            }
        }
        let mut best = (f64::MAX, [0.0; 2], [0.0; 2]);
        for own in self.sides() {
            for side in other.sides() {
                let found = nearest_of(own, side);
                if found.0 < best.0 {
                    best = found;
                }
            }
        }
        let (distance, from, to) = best;
        if distance <= self.radius + other.radius {
            // Somewhere in both.
            let part = if distance > 0.0 {
                self.radius / (self.radius + other.radius)
            } else {
                0.0
            };
            let at = [
                from[0] + (to[0] - from[0]) * part,
                from[1] + (to[1] - from[1]) * part,
            ];
            return (at, at);
        }
        let along = [(to[0] - from[0]) / distance, (to[1] - from[1]) / distance];
        let (r, s) = (self.radius, other.radius);
        (
            [from[0] + along[0] * r, from[1] + along[1] * r],
            [to[0] - along[0] * s, to[1] - along[1] * s],
        )
    }

    /// The same, for shapes whose bounds are known.
    fn distance_within(
        &self,
        other: &Self,
        limit: f64,
        own_bounds: [f64; 4],
        other_bounds: [f64; 4],
    ) -> f64 {
        let reach = self.radius + other.radius;
        // Most are tracks, vias and round pads.
        if let (Some(own), Some(side)) = (self.only_side(), other.only_side()) {
            return (between(own, side) - reach).max(0.0);
        }
        let first = |o: &Self| o.points.first().copied();
        if first(other).is_some_and(|p| self.covers(p))
            || first(self).is_some_and(|p| other.covers(p))
        {
            return 0.0;
        }
        let margin = limit + reach;
        let own = self.sides_near(wider(other_bounds, margin));
        let others = other.sides_near(wider(own_bounds, margin));
        apart(&own, others, limit, reach)
    }

    /// Only sides near the other shape can matter.
    fn sides_near(&self, [left, bottom, right, top]: [f64; 4]) -> Vec<Side> {
        let near = |(a, b): &Side| {
            a[0].max(b[0]) >= left
                && a[0].min(b[0]) <= right
                && a[1].max(b[1]) >= bottom
                && a[1].min(b[1]) <= top
        };
        self.sides().filter(near).collect()
    }
}

fn wider([left, bottom, right, top]: [f64; 4], by: f64) -> [f64; 4] {
    [left - by, bottom - by, right + by, top + by]
}

/// How far apart sides are, less the `reach` around both, and 0 if that touches. More than `limit` may be too much.
fn apart(own: &[Side], mut others: Vec<Side>, limit: f64, reach: f64) -> f64 {
    // Of many sides, only those that begin near one's own have to be looked at, from left to right.
    const MANY: usize = 32;
    let left = |(a, b): &Side| a[0].min(b[0]);
    let mut widest = f64::INFINITY;
    if others.len() > MANY {
        others.sort_unstable_by(|a, b| left(a).total_cmp(&left(b)));
        let widths = others.iter().map(|(a, b)| (a[0] - b[0]).abs());
        widest = widths.fold(0.0, f64::max);
    }
    let margin = limit + reach;
    let mut least = f64::MAX;
    for &side in own {
        let first = left(&side) - margin - widest;
        let last = side.0[0].max(side.1[0]) + margin;
        let start = others.partition_point(|s| left(s) < first);
        for other in &others[start..] {
            if left(other) > last {
                // Without an order, there may be more.
                if widest.is_finite() {
                    break;
                }
                continue;
            }
            least = least.min(between(side, *other));
            if least <= reach {
                return 0.0;
            }
        }
    }
    (least - reach).max(0.0)
}

/// The sides of a ring, or of a line that isn't closed. A single point is a side without length.
fn ring_sides(points: &[At], closed: bool) -> impl Iterator<Item = (At, At)> + '_ {
    let sides = match points.len() {
        count @ (0 | 1) => count,
        count if closed => count,
        count => count - 1,
    };
    (0..sides).map(move |i| (points[i], points[(i + 1) % points.len()]))
}

/// Whether a point is inside a ring, by counting the sides to its right.
pub fn inside(ring: &[At], at: At) -> bool {
    let sides = ring_sides(ring, true);
    sides.filter(|side| is_right_of(*side, at)).count() % 2 == 1
}

/// Whether a level line from a point to the right goes through a side.
fn is_right_of((from, to): Side, [x, y]: At) -> bool {
    (from[1] > y) != (to[1] > y)
        && x < from[0] + (y - from[1]) / (to[1] - from[1]) * (to[0] - from[0])
}

/// The nearest point of a side to a point.
pub fn nearest((a, b): (At, At), p: At) -> At {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    if length == 0.0 {
        return a;
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0);
    [a[0] + t * dx, a[1] + t * dy]
}

pub fn gap(a: At, b: At) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far apart two sides are.
pub fn between(a: (At, At), b: (At, At)) -> f64 {
    let turn = |p: At, q: At, r: At| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    let (d1, d2) = (turn(a.0, a.1, b.0), turn(a.0, a.1, b.1));
    let (d3, d4) = (turn(b.0, b.1, a.0), turn(b.0, b.1, a.1));
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        return 0.0;
    }
    let ends = [
        gap(b.0, nearest(a, b.0)),
        gap(b.1, nearest(a, b.1)),
        gap(a.0, nearest(b, a.0)),
        gap(a.1, nearest(b, a.1)),
    ];
    ends.into_iter().fold(f64::MAX, f64::min)
}

/// How far apart two sides are, and where.
fn nearest_of(a: (At, At), b: (At, At)) -> (f64, At, At) {
    let pairs = [
        (nearest(a, b.0), b.0),
        (nearest(a, b.1), b.1),
        (a.0, nearest(b, a.0)),
        (a.1, nearest(b, a.1)),
    ];
    let pairs = pairs.map(|(p, q)| (gap(p, q), p, q));
    let best = pairs
        .into_iter()
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .unwrap_or(pairs[0]);
    if best.0 > 0.0 && between(a, b) == 0.0 {
        // They cross.
        let (d, f) = (
            [a.1[0] - a.0[0], a.1[1] - a.0[1]],
            [b.1[0] - b.0[0], b.1[1] - b.0[1]],
        );
        let turn = d[0] * f[1] - d[1] * f[0];
        let t = ((b.0[0] - a.0[0]) * f[1] - (b.0[1] - a.0[1]) * f[0]) / turn;
        let at = [a.0[0] + d[0] * t, a.0[1] + d[1] * t];
        return (0.0, at, at);
    }
    best
}

impl Copper {
    pub fn new(
        object: u32,
        net: Option<u32>,
        layers: u32,
        outline: Outline,
        anchors: Vec<At>,
    ) -> Self {
        Self {
            object,
            net,
            layers,
            joins_layers: true,
            bounds: outline.bounds(),
            outline,
            anchors,
            strips: OnceLock::new(),
        }
    }

    /// Sorts the sides if there are many, so that copies of this don't have to.
    pub fn sort_sides(&self) {
        self.strips();
    }

    /// The sides sorted by place, if there are many.
    fn strips(&self) -> Option<&Strips> {
        let holes = self.outline.holes.iter().map(Vec::len);
        let count = self.outline.points.len() + holes.sum::<usize>();
        let new = || Arc::new(Strips::new(&self.outline, self.bounds));
        (count > Strips::MANY).then(|| &**self.strips.get_or_init(new))
    }

    fn covers(&self, at: At) -> bool {
        match self.strips() {
            Some(strips) => self.outline.filled && strips.covers(at),
            None => self.outline.covers(at),
        }
    }

    /// How far apart two pieces are on a layer they share. `None` if there is no such layer, or
    /// they are further apart than `limit`.
    pub fn distance(&self, other: &Self, limit: f64) -> Option<f64> {
        if self.layers & other.layers == 0 || !near(self.bounds, other.bounds, limit) {
            return None;
        }
        if self.strips().is_none() && other.strips().is_none() {
            let (own, its) = (&self.outline, &other.outline);
            let distance = own.distance_within(its, limit, self.bounds, other.bounds);
            return (distance <= limit).then_some(distance);
        }
        let first = |piece: &Self| piece.outline.points.first().copied();
        if first(other).is_some_and(|p| self.covers(p))
            || first(self).is_some_and(|p| other.covers(p))
        {
            return Some(0.0);
        }
        let reach = self.outline.radius + other.outline.radius;
        let own = self.sides_near(other.bounds, limit + reach);
        let others = other.sides_near(self.bounds, limit + reach);
        let distance = apart(&own, others, limit, reach);
        (distance <= limit).then_some(distance)
    }

    /// All sides that may be within a distance of some bounds.
    fn sides_near(&self, bounds: [f64; 4], distance: f64) -> Vec<Side> {
        let bounds = wider(bounds, distance);
        match self.strips() {
            Some(strips) => strips.near(bounds),
            None => self.outline.sides_near(bounds),
        }
    }

    /// Where two areas are `distance` apart, which has to be what [`Self::distance`] found. Quicker than
    /// [`Outline::nearest_points`] for areas with many corners, such as planes.
    pub(crate) fn place_apart(&self, other: &Self, distance: f64) -> Option<(At, At)> {
        // Less than this is rounding.
        let limit = distance + 1e-6;
        let own = self.sides_near(other.bounds, limit);
        let mut others = other.sides_near(self.bounds, limit);
        let left = |(a, b): &Side| a[0].min(b[0]);
        let right = |(a, b): &Side| a[0].max(b[0]);
        others.sort_unstable_by(|a, b| left(a).total_cmp(&left(b)));
        let widest = others.iter().map(|s| right(s) - left(s));
        let widest = widest.fold(0.0, f64::max);
        own.iter().find_map(|side| {
            let first = left(side) - limit - widest;
            let start = others.partition_point(|s| left(s) < first);
            let close = others[start..].iter();
            let mut close = close.take_while(|s| left(s) <= right(side) + limit);
            close.find_map(|s| {
                let (gap, from, to) = nearest_of(*side, *s);
                (gap <= limit).then_some((from, to))
            })
        })
    }

    pub fn touches(&self, other: &Self) -> bool {
        self.distance(other, TOUCH).is_some()
    }
}

fn near(a: [f64; 4], b: [f64; 4], limit: f64) -> bool {
    a[0] - limit <= b[2] && b[0] - limit <= a[2] && a[1] - limit <= b[3] && b[1] - limit <= a[3]
}

/// Quicker than the usual one, which is made for names that strangers choose.
#[derive(Default)]
struct CellHasher(u64);

impl Hasher for CellHasher {
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_i32((*byte).into());
        }
    }

    fn write_i32(&mut self, value: i32) {
        let mixed = self.0.rotate_left(5) ^ u64::from(value.cast_unsigned());
        self.0 = mixed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

/// Finds the pieces near a place without looking at all of them.
pub struct Index {
    cell: f64,
    cells: HashMap<(i32, i32), Vec<u32>, BuildHasherDefault<CellHasher>>,
    /// Pieces that are in very many cells, such as poured copper.
    big: Vec<u32>,
}

impl Index {
    pub fn new(pieces: &[Copper]) -> Self {
        let mut index = Self {
            cell: 100.0,
            cells: HashMap::default(),
            big: Vec::new(),
        };
        for (i, piece) in pieces.iter().enumerate() {
            index.add(i as u32, piece.bounds);
        }
        index
    }

    fn cells(&self, b: [f64; 4]) -> [i32; 4] {
        b.map(|v| (v / self.cell).floor() as i32)
    }

    fn add(&mut self, piece: u32, bounds: [f64; 4]) {
        let [left, bottom, right, top] = self.cells(bounds);
        let count = i64::from(right - left + 1) * i64::from(top - bottom + 1);
        if count > 400 {
            self.big.push(piece);
            return;
        }
        for x in left..=right {
            for y in bottom..=top {
                self.cells.entry((x, y)).or_default().push(piece);
            }
        }
    }

    /// Everything that may be within `limit` of some bounds, each once and in order.
    pub fn near(&self, bounds: [f64; 4], limit: f64, found: &mut Vec<u32>) {
        self.near_among(bounds, limit, found, |_| true);
    }

    /// The same, for only some of the pieces. Leaving out the others here is quicker than doing it afterwards.
    pub fn near_among(
        &self,
        bounds: [f64; 4],
        limit: f64,
        found: &mut Vec<u32>,
        counts: impl Fn(u32) -> bool,
    ) {
        let grown = [
            bounds[0] - limit,
            bounds[1] - limit,
            bounds[2] + limit,
            bounds[3] + limit,
        ];
        let [left, bottom, right, top] = self.cells(grown);
        found.clear();
        found.extend(&self.big);
        let count = i64::from(right - left + 1) * i64::from(top - bottom + 1);
        if count > self.cells.len() as i64 {
            let within =
                |(x, y): &(i32, i32)| (left..=right).contains(x) && (bottom..=top).contains(y);
            let cells = self.cells.iter().filter(|(at, _)| within(at));
            found.extend(cells.flat_map(|(_, pieces)| pieces));
        } else {
            for x in left..=right {
                for y in bottom..=top {
                    found.extend(self.cells.get(&(x, y)).into_iter().flatten());
                }
            }
        }
        found.retain(|piece| counts(*piece));
        found.sort_unstable();
        found.dedup();
    }
}

/// The bounds of some points.
pub(crate) fn bounds(points: &[At]) -> [f64; 4] {
    Outline::line(points.to_vec(), 0.0).bounds()
}

/// Pieces on a board page are in object order, with pad layers together.
pub(crate) fn of_object(pieces: &[Copper], object: u32) -> impl Iterator<Item = &Copper> {
    let first = pieces.partition_point(|p| p.object < object);
    pieces[first..]
        .iter()
        .take_while(move |p| p.object == object)
}

/// Which pieces of each net are connected: a number for each piece, the same for those that are.
pub fn groups(pieces: &[Copper], index: &Index) -> Vec<usize> {
    let alone = || crate::nets::Groups((0..pieces.len()).collect());
    // Each thread joins what it finds for its own pieces, which is put together afterwards.
    let joined = crate::in_parallel(pieces.len(), |range| {
        let mut groups = alone();
        let mut close = Vec::new();
        let mut joined = Vec::new();
        for i in range {
            let piece = &pieces[i];
            if piece.net.is_none() {
                continue;
            }
            // Only a plated hole joins separate shapes of one pad across layers.
            if piece.joins_layers && i > 0 && pieces[i - 1].object == piece.object {
                groups.join(i, i - 1);
                joined.push((i, i - 1));
            }
            index.near_among(piece.bounds, TOUCH, &mut close, |j| {
                (j as usize) < i && pieces[j as usize].net == piece.net
            });
            for j in close.iter().map(|j| *j as usize) {
                if groups.root(i) != groups.root(j) && piece.touches(&pieces[j]) {
                    groups.join(i, j);
                    joined.push((i, j));
                }
            }
        }
        joined
    });
    let mut groups = alone();
    for (a, b) in joined {
        groups.join(a, b);
    }
    (0..pieces.len()).map(|i| groups.root(i)).collect()
}

/// A connection that isn't routed yet, as a line between two pieces of a net.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Missing {
    pub net: u32,
    pub from: At,
    pub to: At,
}

/// The shortest set of lines that would connect every net.
pub fn missing(pieces: &[Copper], groups: &[usize]) -> Vec<Missing> {
    let mut nets: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, piece) in pieces.iter().enumerate() {
        if let Some(net) = piece.net {
            nets.entry(net).or_default().push(i);
        }
    }
    let mut nets: Vec<_> = nets.into_iter().collect();
    nets.sort_unstable_by_key(|(net, _)| *net);
    let mut found = Vec::new();
    for (net, own) in nets {
        let first = groups[own[0]];
        if own.iter().all(|&i| groups[i] == first) {
            continue;
        }
        let anchors = own
            .iter()
            .flat_map(|&i| pieces[i].anchors.iter().map(move |a| (*a, groups[i])));
        let anchors: Vec<(At, usize)> = anchors.collect();
        if let Some(lines) = tree(&anchors) {
            found.extend(
                lines
                    .into_iter()
                    .map(|(from, to)| Missing { net, from, to }),
            );
        }
    }
    found
}

/// Grows a tree from one group of points, always taking in the nearest group that is left.
fn tree(anchors: &[(At, usize)]) -> Option<Vec<(At, At)>> {
    let mut lines = Vec::new();
    // For each point outside the tree, the nearest one inside, and how far that is.
    let mut best = vec![(f64::MAX, [0.0; 2]); anchors.len()];
    let mut done = vec![false; anchors.len()];
    let mut joining = anchors.first()?.1;
    loop {
        for i in 0..anchors.len() {
            if anchors[i].1 != joining || done[i] {
                continue;
            }
            done[i] = true;
            let from = anchors[i].0;
            for (j, (at, group)) in anchors.iter().enumerate() {
                if !done[j] && *group != joining {
                    let distance = gap(from, *at);
                    if distance < best[j].0 {
                        best[j] = (distance, from);
                    }
                }
            }
        }
        let left = (0..anchors.len()).filter(|&i| !done[i]);
        let Some(next) = left.min_by(|&a, &b| best[a].0.total_cmp(&best[b].0)) else {
            return Some(lines);
        };
        lines.push((best[next].1, anchors[next].0));
        joining = anchors[next].1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(object: u32, net: u32, from: At, to: At) -> Copper {
        Copper::new(
            object,
            Some(net),
            1,
            Outline::line(vec![from, to], 10.0),
            vec![from, to],
        )
    }

    /// Large outlines have their sides sorted, which must not change any answer.
    #[test]
    fn sorted_sides_give_the_same_distances() {
        let mut state = 7u64;
        let mut dice = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as f64 / f64::from(1u32 << 31)
        };
        let mut star = |x: f64, y: f64, size: f64, corners: usize| -> Vec<At> {
            let corner = |i: usize| {
                let (sin, cos) = (i as f64 / corners as f64 * std::f64::consts::TAU).sin_cos();
                let far = size * (0.6 + 0.4 * dice());
                [x + far * cos, y + far * sin]
            };
            (0..corners).map(corner).collect()
        };
        let holes = vec![star(-300.0, 0.0, 200.0, 50), star(350.0, 100.0, 250.0, 90)];
        let large = Outline::area(star(0.0, 0.0, 1000.0, 700), holes);
        let other = Outline::area(star(1700.0, 0.0, 900.0, 300), Vec::new());
        let new = |outline: &Outline| Copper::new(0, None, 1, outline.clone(), Vec::new());
        let (large, other) = (new(&large), new(&other));
        assert!(large.strips().is_some() && other.strips().is_some());
        let (mut inside, mut near, mut far) = (0, 0, 0);
        for i in 0..4000 {
            let [x, y] = [2600.0 * dice() - 1300.0, 2600.0 * dice() - 1300.0];
            let ends = vec![[x, y], [x + 60.0 * dice(), y - 60.0 * dice()]];
            let small = new(&Outline::line(ends, 10.0 * dice()));
            assert_eq!(large.covers([x, y]), large.outline.covers([x, y]), "{i}");
            let limit = 100.0 * dice();
            let plain = large.outline.distance(&small.outline, limit);
            let sorted = large.distance(&small, limit);
            assert_eq!(sorted, small.distance(&large, limit), "{i}");
            match sorted {
                Some(distance) => assert_eq!(distance, plain, "{i}"),
                None => assert!(plain > limit, "{i}: {plain}"),
            }
            inside += usize::from(sorted == Some(0.0));
            near += usize::from(sorted.is_some_and(|d| d > 0.0));
            far += usize::from(sorted.is_none());
        }
        assert!(
            inside > 500 && near > 100 && far > 500,
            "{inside} {near} {far}"
        );
        let plain = large.outline.distance(&other.outline, 500.0);
        assert_eq!(large.distance(&other, 500.0), Some(plain));
    }

    #[test]
    fn distances_go_from_edge_to_edge() {
        let a = Outline::line(vec![[0.0, 0.0], [100.0, 0.0]], 10.0);
        let b = Outline::line(vec![[0.0, 30.0], [100.0, 30.0]], 20.0);
        assert!((a.distance(&b, 100.0) - 15.0).abs() < 1e-9);
        let crossing = Outline::line(vec![[50.0, -50.0], [50.0, 50.0]], 1.0);
        assert_eq!(a.distance(&crossing, 100.0), 0.0);
        // A pad of 40 by 20, turned upright, and one with round ends.
        let pad = Outline::rounded([0.0, 50.0], [40.0, 20.0], 90.0, 0.0);
        assert!((a.distance(&pad, 100.0) - 25.0).abs() < 1e-9);
        let round = Outline::rounded([0.0, 50.0], [40.0, 40.0], 0.0, 20.0);
        assert!((a.distance(&round, 100.0) - 25.0).abs() < 1e-9);
    }

    #[test]
    fn areas_have_holes() {
        let square = |r: f64| vec![[-r, -r], [r, -r], [r, r], [-r, r]];
        let ring = Outline::area(square(100.0), vec![square(50.0)]);
        let dot = |x: f64| Outline::rounded([x, 0.0], [20.0, 20.0], 0.0, 10.0);
        assert_eq!(ring.distance(&dot(75.0), 100.0), 0.0);
        assert!((ring.distance(&dot(0.0), 100.0) - 40.0).abs() < 1e-9);
        assert!((ring.distance(&dot(130.0), 100.0) - 20.0).abs() < 1e-9);
    }

    #[test]
    fn missing_lines_are_the_shortest() {
        let pieces = [
            track(0, 0, [0.0, 0.0], [100.0, 0.0]),
            track(1, 0, [100.0, 0.0], [100.0, 100.0]),
            track(2, 0, [300.0, 100.0], [400.0, 100.0]),
            track(3, 0, [350.0, 400.0], [400.0, 400.0]),
            track(4, 1, [0.0, 50.0], [50.0, 50.0]),
        ];
        let groups = groups(&pieces, &Index::new(&pieces));
        assert_eq!(groups[0], groups[1]);
        let found = missing(&pieces, &groups);
        let lines: Vec<_> = found.iter().map(|m| (m.from, m.to)).collect();
        assert_eq!(
            lines,
            [
                ([100.0, 100.0], [300.0, 100.0]),
                ([400.0, 100.0], [400.0, 400.0])
            ]
        );
    }

    /// A pad with another shape on each layer is in several pieces, but it is one thing.
    #[test]
    fn a_pad_joins_what_is_on_its_layers() {
        let on = |object, layers, from, to| Copper {
            layers,
            ..track(object, 0, from, to)
        };
        let pad = |layers| on(1, layers, [100.0, 0.0], [100.0, 0.0]);
        let pieces = [
            on(0, 1, [0.0, 0.0], [100.0, 0.0]),
            pad(1),
            pad(2),
            on(2, 2, [100.0, 0.0], [200.0, 0.0]),
        ];
        let groups = groups(&pieces, &Index::new(&pieces));
        assert_eq!(groups, [groups[0]; 4]);
    }
}
