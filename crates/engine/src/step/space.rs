//! Points and directions, and where things are put.

pub type Point = [f64; 3];

pub fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn times(a: Point, by: f64) -> Point {
    a.map(|v| v * by)
}

pub fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: Point) -> f64 {
    dot(a, a).sqrt()
}

pub fn distance(a: Point, b: Point) -> f64 {
    length(minus(a, b))
}

pub fn unit(a: Point) -> Option<Point> {
    let length = length(a);
    (length > 1e-12 && length.is_finite()).then(|| times(a, 1.0 / length))
}

/// Axes at right angles, and where they meet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub at: Point,
    pub x: Point,
    pub y: Point,
    pub z: Point,
}

impl Frame {
    pub const HOME: Self = Self {
        at: [0.0; 3],
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
        z: [0.0, 0.0, 1.0],
    };

    /// Axes with this Z, and an X as near as possible to the one given.
    pub fn new(at: Point, z: Option<Point>, x: Option<Point>) -> Self {
        let z = z.and_then(unit).unwrap_or(Self::HOME.z);
        let across = |x: Point| unit(minus(x, times(z, dot(x, z)))).filter(|_| unit(x).is_some());
        let x = x.and_then(across).or_else(|| across(Self::HOME.x));
        let x = x.or_else(|| across(Self::HOME.y)).unwrap_or(Self::HOME.x);
        Self {
            at,
            x,
            y: cross(z, x),
            z,
        }
    }

    /// From positions along these axes to those that the axes are given in.
    pub fn out(&self, [x, y, z]: Point) -> Point {
        add(self.at, self.turn([x, y, z]))
    }

    pub fn turn(&self, [x, y, z]: Point) -> Point {
        add(add(times(self.x, x), times(self.y, y)), times(self.z, z))
    }

    /// The other way.
    pub fn within(&self, point: Point) -> Point {
        let away = minus(point, self.at);
        [dot(away, self.x), dot(away, self.y), dot(away, self.z)]
    }

    /// What `other` is after it is put into these axes.
    pub fn holding(&self, other: &Self) -> Self {
        Self {
            at: self.out(other.at),
            x: self.turn(other.x),
            y: self.turn(other.y),
            z: self.turn(other.z),
        }
    }

    pub fn inverse(&self) -> Self {
        let row = |i: usize| [self.x[i], self.y[i], self.z[i]];
        let turned = Self {
            at: [0.0; 3],
            x: row(0),
            y: row(1),
            z: row(2),
        };
        Self {
            at: times(turned.turn(self.at), -1.0),
            ..turned
        }
    }
}
