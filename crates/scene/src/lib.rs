//! Drawing data sent to the canvas.
//!
//! Every flat shape on a board is one [`Shape`]: a box with rounded corners, at any angle, with
//! an optional round hole. A track is a box as round as it is wide, a via is a round box with a
//! hole, and pads are the cases in between. One kind of shape means one shader and one draw call
//! per layer.

/// Units are mils, relative to an origin near the middle of the board. That keeps the numbers
/// small enough for 32-bit floats to resolve about 1/1000 mil.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shape {
    pub center: [f32; 2],
    /// From the center to the middle of one end. Its length is half the shape's length.
    pub axis: [f32; 2],
    pub half_width: f32,
    pub corner_radius: f32,
    pub hole_radius: f32,
}

impl Shape {
    pub const FLOATS: usize = 7;

    /// A line with round ends, `width` wide.
    pub fn track(from: [f32; 2], to: [f32; 2], width: f32) -> Self {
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
        Self {
            center: [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
            axis,
            half_width: half,
            corner_radius: half,
            hole_radius: 0.0,
        }
    }

    /// A disc, with a hole if `hole` is more than zero.
    pub fn round(center: [f32; 2], diameter: f32, hole: f32) -> Self {
        Self {
            hole_radius: hole / 2.0,
            ..Self::track(center, center, diameter)
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        let [x, y] = self.center;
        let [ax, ay] = self.axis;
        for value in [
            x,
            y,
            ax,
            ay,
            self.half_width,
            self.corner_radius,
            self.hole_radius,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
}

/// Shapes of one color, drawn together.
#[derive(Debug, Clone, Default)]
pub struct Layer {
    /// Red, green, blue and opacity, from 0 to 1.
    pub color: [f32; 4],
    pub shapes: Vec<Shape>,
}

/// Packs layers for the canvas, bottom layer first. Everything is a little-endian 32-bit value:
/// the number of layers, then for each one its color, its shape count and its shapes.
pub fn encode(layers: &[Layer]) -> Vec<u8> {
    let shapes: usize = layers.iter().map(|l| l.shapes.len()).sum();
    let mut out = Vec::with_capacity(4 * (1 + layers.len() * 5 + shapes * Shape::FLOATS));
    out.extend_from_slice(&(layers.len() as u32).to_le_bytes());
    for layer in layers {
        for value in layer.color {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&(layer.shapes.len() as u32).to_le_bytes());
        for shape in &layer.shapes {
            shape.write(&mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_ends_reach_past_its_end_points() {
        let track = Shape::track([0.0, 0.0], [100.0, 0.0], 10.0);
        assert_eq!(track.center, [50.0, 0.0]);
        assert_eq!(track.axis, [55.0, 0.0]);
        assert_eq!(track.corner_radius, 5.0);
    }

    #[test]
    fn encoded_size_matches_the_format() {
        let layer = Layer {
            color: [1.0; 4],
            shapes: vec![Shape::default(); 3],
        };
        assert_eq!(
            encode(&[layer.clone(), layer]).len(),
            4 * (1 + 2 * (5 + 3 * Shape::FLOATS))
        );
    }
}
