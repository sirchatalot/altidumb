//! A made-up board for measuring drawing speed. The viewer will replace it with real files.

use std::collections::HashMap;

use scene::{Layer, Shape};

const WIDTH: f32 = 10_000.0;
const HEIGHT: f32 = 8_000.0;
const CELL: f32 = 100.0;
const COLORS: [[f32; 4]; 8] = [
    [0.0, 0.0, 1.0, 1.0],
    [0.5, 0.5, 0.0, 1.0],
    [0.0, 0.5, 0.5, 1.0],
    [0.5, 0.0, 0.5, 1.0],
    [0.0, 0.5, 0.0, 1.0],
    [0.6, 0.35, 0.1, 1.0],
    [1.0, 0.0, 0.0, 1.0],
    [0.6, 0.6, 0.6, 1.0],
];

pub struct Board {
    layers: Vec<Layer>,
    /// Shapes near each grid square, as layer and index.
    grid: HashMap<(i32, i32), Vec<(usize, usize)>>,
}

impl Board {
    /// Mostly tracks, with some vias and pads, spread over eight layers.
    pub fn synthetic(count: usize) -> Self {
        let mut random = Random(0x2545_F491_4F6C_DD1D);
        let mut layers: Vec<_> = COLORS
            .iter()
            .map(|&color| Layer {
                color,
                shapes: Vec::new(),
            })
            .collect();
        let shared = layers.len() - 1;
        while layers.iter().map(|l| l.shapes.len()).sum::<usize>() < count {
            let mut at = [
                (random.next() - 0.5) * WIDTH,
                (random.next() - 0.5) * HEIGHT,
            ];
            let layer = (random.next() * shared as f32) as usize;
            layers[shared].shapes.push(Shape::round(at, 24.0, 12.0));
            for _ in 0..5 {
                let angle = (random.next() * 8.0).floor() * std::f32::consts::FRAC_PI_4;
                let length = 20.0 + random.next() * 180.0;
                let to = [at[0] + angle.cos() * length, at[1] + angle.sin() * length];
                layers[layer]
                    .shapes
                    .push(Shape::track(at, to, 5.0 + random.next() * 5.0));
                at = to;
            }
            let pad = Shape {
                corner_radius: 4.0,
                ..Shape::track(at, at, 0.0)
            };
            layers[layer].shapes.push(Shape {
                axis: [15.0, 0.0],
                half_width: 10.0,
                ..pad
            });
        }

        let mut grid: HashMap<_, Vec<_>> = HashMap::new();
        for (l, layer) in layers.iter().enumerate() {
            for (i, shape) in layer.shapes.iter().enumerate() {
                grid.entry(cell(shape.center)).or_default().push((l, i));
            }
        }
        Self { layers, grid }
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Stands in for a routing preview: finds everything near the pointer and outlines it with
    /// its clearance, which is similar in cost to one step of walking around obstacles.
    pub fn preview(&self, at: [f32; 2]) -> Vec<Layer> {
        let (cx, cy) = cell(at);
        let mut near = Layer {
            color: [1.0, 1.0, 1.0, 0.35],
            shapes: Vec::new(),
        };
        for key in (-3..=3).flat_map(|dx| (-3..=3).map(move |dy| (cx + dx, cy + dy))) {
            for &(l, i) in self.grid.get(&key).into_iter().flatten() {
                let mut shape = self.layers[l].shapes[i];
                let distance = (shape.center[0] - at[0]).hypot(shape.center[1] - at[1]);
                if distance < 300.0 {
                    let length = shape.axis[0].hypot(shape.axis[1]).max(1.0);
                    shape.axis = shape.axis.map(|v| v * (length + 8.0) / length);
                    shape.half_width += 8.0;
                    shape.corner_radius += 8.0;
                    near.shapes.push(shape);
                }
            }
        }
        let route = Layer {
            color: [1.0, 1.0, 0.2, 1.0],
            shapes: vec![
                Shape::track([0.0, 0.0], [at[0], 0.0], 10.0),
                Shape::track([at[0], 0.0], at, 10.0),
            ],
        };
        vec![near, route]
    }
}

fn cell(at: [f32; 2]) -> (i32, i32) {
    ((at[0] / CELL).floor() as i32, (at[1] / CELL).floor() as i32)
}

/// Xorshift: the same board every time, without a dependency.
struct Random(u64);

impl Random {
    /// From 0 up to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}
