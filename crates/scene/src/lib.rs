//! Drawing data for the canvas.
//!
//! Everything flat is made of [`Shape`]s: rounded boxes and triangles in one list, drawn in
//! order by one shader. Clicks are tested against the same shapes ([`Scene::hit`]), so what can be
//! clicked is exactly what can be seen.
//!
//! Units are mils with Y pointing up. Coordinates are relative to [`Scene::origin`], which keeps
//! the numbers small enough for 32-bit floats to resolve about 1/1000 mil.

mod changes;
mod glyphs;
mod hit;
mod painter;
mod pdf;
mod raster;
mod shape;
mod svg;

pub use altium::render::text::face_metrics;
pub use glyphs::{Font, text_triangles, text_width};
pub use hit::{Hit, HitIndex};
pub use painter::{Painter, arc_steps, triangles};
pub use pdf::{Bookmark, Colors, Paper, Sheet, write_pdf};
pub use raster::render_png;
pub use shape::{Color, Point, Shape, is_within};
pub use svg::{svg_paths, svg_point};

/// Marks shapes that belong to no object: paper, grids and other scenery.
pub const NO_OBJECT: u32 = u32::MAX;

/// Shapes that are shown, hidden and ordered together.
#[derive(Debug, Clone, Default)]
pub struct Layer {
    /// What the layer is. Board layers use their own numbering; schematics count up from 0.
    pub id: i32,
    pub shapes: Vec<Shape>,
}

/// A picture, drawn just before layer `before`.
#[derive(Debug, Clone)]
pub struct Picture {
    pub before: usize,
    pub object: u32,
    /// Left, bottom, right and top.
    pub bounds: [f32; 4],
    /// How many quarters of a turn it was turned counterclockwise, within those bounds.
    pub turns: u32,
    /// The contents of a PNG, JPEG or BMP file.
    pub data: Vec<u8>,
}

/// What some of the letters say. They are drawn as shapes, which can't be searched.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// The id of the layer it is on.
    pub layer: i32,
    pub text: String,
    /// Where the line that the letters stand on begins.
    pub at: Point,
    /// From there to its end.
    pub along: Point,
    /// The size of the font.
    pub height: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// Where the scene's (0, 0) is in the document, in mils.
    pub origin: [f64; 2],
    /// Bottom layer first.
    pub layers: Vec<Layer>,
    pub pictures: Vec<Picture>,
    pub words: Vec<Word>,
}

impl Picture {
    /// Turns the square from (0, 0) to (1, 1), with the picture upright in it, into where the picture is: (x, y)
    /// becomes (a x + c y + e, b x + d y + f).
    pub fn placement(&self) -> [f32; 6] {
        let [l, b, r, t] = self.bounds;
        let (w, h) = (r - l, t - b);
        match self.turns % 4 {
            0 => [w, 0.0, 0.0, h, l, b],
            1 => [0.0, h, -w, 0.0, r, b],
            2 => [-w, 0.0, 0.0, -h, r, t],
            _ => [0.0, -h, w, 0.0, l, t],
        }
    }
}

impl Scene {
    /// Left, bottom, right and top of everything drawn, or `None` if that is nothing.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let shapes = self
            .layers
            .iter()
            .flat_map(|l| &l.shapes)
            .map(Shape::bounds);
        shapes
            .chain(self.pictures.iter().map(|p| p.bounds))
            .reduce(join)
    }

    /// The bounds of the shapes of some objects.
    pub fn bounds_of(&self, wanted: impl Fn(u32) -> bool) -> Option<[f32; 4]> {
        let shapes = self.layers.iter().flat_map(|l| &l.shapes);
        let shapes = shapes
            .filter(|s| s.object != NO_OBJECT && wanted(s.object))
            .map(Shape::bounds);
        let pictures = self
            .pictures
            .iter()
            .filter(|p| wanted(p.object))
            .map(|p| p.bounds);
        shapes.chain(pictures).reduce(join)
    }

    /// Shifts all shapes and pictures in this scene by `(dx, dy)`.
    pub fn translate(&mut self, dx: f32, dy: f32) {
        for layer in &mut self.layers {
            for shape in &mut layer.shapes {
                shape.translate(dx, dy);
            }
        }
        for picture in &mut self.pictures {
            picture.bounds[0] += dx;
            picture.bounds[1] += dy;
            picture.bounds[2] += dx;
            picture.bounds[3] += dy;
        }
    }

    /// Appends the shapes and pictures of another scene into matching layers.
    pub fn extend_from(&mut self, other: Scene) {
        for layer in other.layers {
            if let Some(existing) = self.layers.iter_mut().find(|l| l.id == layer.id) {
                existing.shapes.extend(layer.shapes);
            } else if !layer.shapes.is_empty() {
                self.layers.push(layer);
            }
        }
        self.pictures.extend(other.pictures);
    }

    /// Packs the scene for the canvas. All numbers are little-endian and 32 bits wide:
    ///
    /// - layer count, then for each layer: id, shape count, shapes ([`Shape::SIZE`] bytes each)
    /// - picture count, then for each picture: before, object, bounds, turns, data length, data
    ///   (padded to a multiple of 4)
    pub fn encode(&self) -> Vec<u8> {
        let shapes: usize = self.layers.iter().map(|l| l.shapes.len()).sum();
        let mut out = Vec::with_capacity(shapes * Shape::SIZE + 1024);
        let word = |out: &mut Vec<u8>, value: u32| out.extend_from_slice(&value.to_le_bytes());
        word(&mut out, self.layers.len() as u32);
        for layer in &self.layers {
            word(&mut out, layer.id as u32);
            word(&mut out, layer.shapes.len() as u32);
            for shape in &layer.shapes {
                shape.write(&mut out);
            }
        }
        self.encode_pictures(&mut out);
        out
    }

    fn encode_pictures(&self, out: &mut Vec<u8>) {
        let word = |out: &mut Vec<u8>, value: u32| out.extend_from_slice(&value.to_le_bytes());
        word(out, self.pictures.len() as u32);
        for picture in &self.pictures {
            word(out, picture.before as u32);
            word(out, picture.object);
            for value in picture.bounds {
                word(out, value.to_bits());
            }
            word(out, picture.turns);
            word(out, picture.data.len() as u32);
            out.extend_from_slice(&picture.data);
            out.resize(out.len().next_multiple_of(4), 0);
        }
    }
}

/// The smallest bounds around both.
pub fn join(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_shifts_boxes_triangles_and_pictures() {
        let scene = Scene {
            origin: [0.0, 0.0],
            layers: vec![Layer {
                id: 0,
                shapes: vec![
                    Shape::line([1.0, 2.0], [5.0, 2.0], 1.0, [0; 4], 1),
                    Shape::triangle([[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]], [0; 4], 2),
                ],
            }],
            pictures: vec![Picture {
                before: 0,
                object: 3,
                bounds: [10.0, 20.0, 30.0, 40.0],
                turns: 0,
                data: Vec::new(),
            }],
            words: Vec::new(),
        };
        let before = scene.bounds().unwrap();
        let mut shifted = scene.clone();
        shifted.translate(100.0, -50.0);
        let after = shifted.bounds().unwrap();
        assert!((after[0] - (before[0] + 100.0)).abs() < 1e-4);
        assert!((after[1] - (before[1] - 50.0)).abs() < 1e-4);
        assert!((after[2] - (before[2] + 100.0)).abs() < 1e-4);
        assert!((after[3] - (before[3] - 50.0)).abs() < 1e-4);
    }
}
