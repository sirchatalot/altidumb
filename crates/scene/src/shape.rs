pub type Point = [f32; 2];

/// Red, green, blue and opacity.
pub type Color = [u8; 4];

/// A rounded box at any angle, or a triangle.
///
/// A track is a box as round as it is wide, a round pad is a box as round as it is long, and
/// filled areas and letters are cut into triangles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// For a box: center (2), axis (2), half width, corner radius, hole radius. The axis runs
    /// from the center to the middle of one end.
    /// For a triangle: three points (6), then [`Shape::TRIANGLE`].
    values: [f32; 7],
    pub color: Color,
    /// The object this is part of, or [`crate::NO_OBJECT`].
    pub object: u32,
}

impl Shape {
    /// Bytes per shape when packed.
    pub const SIZE: usize = 36;
    /// Takes the place of a hole radius, which is never negative.
    const TRIANGLE: f32 = -1.0;

    pub fn triangle(points: [Point; 3], color: Color, object: u32) -> Self {
        let [[ax, ay], [bx, by], [cx, cy]] = points;
        Self {
            values: [ax, ay, bx, by, cx, cy, Self::TRIANGLE],
            color,
            object,
        }
    }

    /// A box around `center`, turned by `angle` radians.
    pub fn rounded_box(
        center: Point,
        size: [f32; 2],
        angle: f32,
        corner_radius: f32,
        color: Color,
        object: u32,
    ) -> Self {
        let (half_length, half_width) = (size[0] / 2.0, size[1] / 2.0);
        let axis = [angle.cos() * half_length, angle.sin() * half_length];
        let corner = corner_radius.min(half_length).min(half_width);
        Self {
            values: [
                center[0], center[1], axis[0], axis[1], half_width, corner, 0.0,
            ],
            color,
            object,
        }
    }

    /// A line with round ends.
    pub fn line(from: Point, to: Point, width: f32, color: Color, object: u32) -> Self {
        let half = width / 2.0;
        let (dx, dy) = ((to[0] - from[0]) / 2.0, (to[1] - from[1]) / 2.0);
        let length = dx.hypot(dy);
        let axis = if length > 0.0 {
            // The round ends reach past the end points.
            let grow = (length + half) / length;
            [dx * grow, dy * grow]
        } else {
            [half, 0.0]
        };
        let (x, y) = ((from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0);
        Self {
            values: [x, y, axis[0], axis[1], half, half, 0.0],
            color,
            object,
        }
    }

    pub fn disc(center: Point, diameter: f32, color: Color, object: u32) -> Self {
        Self::line(center, center, diameter, color, object)
    }

    /// Cuts a round hole in the middle of a box.
    pub fn with_hole(mut self, diameter: f32) -> Self {
        debug_assert!(self.as_triangle().is_none());
        self.values[6] = diameter / 2.0;
        self
    }

    /// Numbers that are the same for shapes that are at the same place and look the same, but for their colors.
    pub fn form(&self) -> [u32; 7] {
        // So that -0 is 0.
        self.values.map(|v| (v + 0.0).to_bits())
    }

    /// Shifts this shape by `(dx, dy)` in scene coordinates.
    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.values[0] += dx;
        self.values[1] += dy;
        if self.values[6] == Self::TRIANGLE {
            self.values[2] += dx;
            self.values[3] += dy;
            self.values[4] += dx;
            self.values[5] += dy;
        }
    }

    pub fn as_triangle(&self) -> Option<[Point; 3]> {
        let [ax, ay, bx, by, cx, cy, tag] = self.values;
        (tag < 0.0).then_some([[ax, ay], [bx, by], [cx, cy]])
    }

    /// The ends and the width of a line with round ends, or of a dot.
    pub fn as_line(&self) -> Option<(Point, Point, f32)> {
        let is_box = self.as_triangle().is_none() && self.hole_radius() == 0.0;
        let ([x, y], [ax, ay], half_length, half_width) = self.frame();
        if !is_box || (self.corner_radius() - half_width).abs() > half_width * 1e-3 {
            return None;
        }
        let reach = (half_length - half_width).max(0.0);
        let end = |by: f32| [x + ax * by, y + ay * by];
        Some((end(-reach), end(reach), 2.0 * half_width))
    }

    /// Center, unit vector along the length, half length and half width.
    pub(crate) fn frame(&self) -> (Point, Point, f32, f32) {
        let [x, y, ax, ay, half_width, ..] = self.values;
        let half_length = ax.hypot(ay);
        let along = if half_length > 0.0 {
            [ax / half_length, ay / half_length]
        } else {
            [1.0, 0.0]
        };
        ([x, y], along, half_length, half_width)
    }

    pub(crate) fn corner_radius(&self) -> f32 {
        self.values[5]
    }

    pub fn hole_radius(&self) -> f32 {
        self.values[6]
    }

    pub fn shift(&mut self, by: Point) {
        let points = if self.as_triangle().is_some() { 6 } else { 2 };
        for (value, by) in self.values[..points].iter_mut().zip(by.into_iter().cycle()) {
            *value += by;
        }
    }

    /// Left, bottom, right and top.
    pub fn bounds(&self) -> [f32; 4] {
        if let Some(points) = self.as_triangle() {
            let of = |i: usize| points.map(|p| p[i]);
            let min = |v: [f32; 3]| v.into_iter().fold(f32::INFINITY, f32::min);
            let max = |v: [f32; 3]| v.into_iter().fold(f32::NEG_INFINITY, f32::max);
            return [min(of(0)), min(of(1)), max(of(0)), max(of(1))];
        }
        let ([x, y], [cos, sin], length, width) = self.frame();
        let across = (length * cos).abs() + (width * sin).abs();
        let up = (length * sin).abs() + (width * cos).abs();
        [x - across, y - up, x + across, y + up]
    }

    /// Points around the edge. Round corners have a few.
    pub fn outline(&self) -> Vec<Point> {
        if let Some(points) = self.as_triangle() {
            return points.to_vec();
        }
        let ([x, y], [cos, sin], length, width) = self.frame();
        let corner = self.corner_radius();
        const STEPS: usize = 4;
        let count = if corner > 0.0 { STEPS } else { 0 };
        let around = (0..4).flat_map(|quarter| {
            let (a, b) = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][quarter];
            (0..=count).map(move |step| {
                let part = step as f32 / STEPS as f32;
                let (s, c) = ((quarter as f32 + part) * std::f32::consts::FRAC_PI_2).sin_cos();
                (
                    a * (length - corner) + c * corner,
                    b * (width - corner) + s * corner,
                )
            })
        });
        let turned =
            around.map(|(along, up)| [x + along * cos - up * sin, y + along * sin + up * cos]);
        turned.collect()
    }

    /// Distance from the shape's edge to `at`. Negative inside.
    pub fn distance(&self, at: Point) -> f32 {
        if let Some(points) = self.as_triangle() {
            return triangle_distance(points, at);
        }
        let ([x, y], [cos, sin], length, width) = self.frame();
        let (dx, dy) = (at[0] - x, at[1] - y);
        let corner = self.corner_radius();
        let qx = (dx * cos + dy * sin).abs() - length + corner;
        let qy = (dy * cos - dx * sin).abs() - width + corner;
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner
    }

    /// Whether both look the same, whatever objects they belong to.
    pub(crate) fn looks_like(&self, other: &Self) -> bool {
        self.bits() == other.bits()
    }

    /// A number that is the same for shapes that look the same, and rarely for others.
    pub(crate) fn looks(&self) -> u64 {
        let mix = |sum: u64, value: u32| {
            (sum ^ u64::from(value))
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .rotate_left(29)
        };
        self.bits().into_iter().fold(0, mix)
    }

    fn bits(&self) -> [u32; 8] {
        let [a, b, c, d, e, f, g] = self.values.map(f32::to_bits);
        [a, b, c, d, e, f, g, u32::from_le_bytes(self.color)]
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        for value in self.values {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.color);
        out.extend_from_slice(&self.object.to_le_bytes());
    }
}

fn triangle_distance(points: [Point; 3], at: Point) -> f32 {
    let (mut nearest, mut left, mut right) = (f32::INFINITY, true, true);
    for i in 0..3 {
        let (a, b) = (points[i], points[(i + 1) % 3]);
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let (px, py) = (at[0] - a[0], at[1] - a[1]);
        let square = ex * ex + ey * ey;
        let t = if square > 0.0 {
            ((px * ex + py * ey) / square).clamp(0.0, 1.0)
        } else {
            0.0
        };
        nearest = nearest.min((px - ex * t).hypot(py - ey * t));
        let side = ex * py - ey * px;
        left &= side >= 0.0;
        right &= side <= 0.0;
    }
    if left || right { -nearest } else { nearest }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = [255, 0, 0, 255];

    #[test]
    fn line_ends_reach_past_its_end_points() {
        let line = Shape::line([0.0, 0.0], [100.0, 0.0], 10.0, RED, 0);
        assert_eq!(line.bounds(), [-5.0, -5.0, 105.0, 5.0]);
        assert!(line.distance([104.0, 0.0]) < 0.0);
        assert!(line.distance([104.0, 4.0]) > 0.0, "the end is round");
    }

    #[test]
    fn distance_to_a_turned_box() {
        let shape = Shape::rounded_box(
            [10.0, 10.0],
            [40.0, 10.0],
            std::f32::consts::FRAC_PI_2,
            0.0,
            RED,
            0,
        );
        assert!((shape.distance([10.0, 35.0]) - 5.0).abs() < 1e-4);
        assert!((shape.distance([10.0, 10.0]) + 5.0).abs() < 1e-4);
    }

    #[test]
    fn triangle_distance_is_negative_inside_either_way_round() {
        let points = [[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]];
        for order in [[0, 1, 2], [2, 1, 0]] {
            let shape = Shape::triangle(order.map(|i| points[i]), RED, 0);
            assert!(shape.distance([2.0, 2.0]) < 0.0);
            assert!((shape.distance([-3.0, 0.0]) - 3.0).abs() < 1e-4);
        }
    }

    #[test]
    fn packed_size() {
        let mut out = Vec::new();
        Shape::disc([0.0, 0.0], 1.0, RED, 0).write(&mut out);
        assert_eq!(out.len(), Shape::SIZE);
    }
}
