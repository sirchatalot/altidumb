//! Letters as triangles.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use altium::render::cosmic_text::fontdb;
use altium::render::cosmic_text::ttf_parser::{Face, GlyphId, OutlineBuilder};
use altium::render::{FontFace, text};
use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::path::path::Builder;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers};

use crate::Point;

pub type Font<'a> = FontFace<'a>;

/// A letter's triangles, in units of the font size, with Y up from the baseline.
type Glyph = Arc<Vec<[Point; 3]>>;

fn cache() -> &'static Mutex<HashMap<(fontdb::ID, u16), Glyph>> {
    static CACHE: OnceLock<Mutex<HashMap<(fontdb::ID, u16), Glyph>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// Text is always laid out at one size: the result scales exactly, and hinting can't distort it.
const LAYOUT: f64 = 100.0;

struct Letter {
    x: f32,
    y: f32,
    size: f32,
    glyph: Glyph,
}

/// A line of text at the size of `LAYOUT`.
#[derive(Default)]
struct Line {
    letters: Vec<Letter>,
    width: f64,
}

/// Lays out a line, or takes it from the last time. Pages are drawn again after each change, and nearly all of
/// their texts are the same then.
fn line(font: Font, content: &str) -> Arc<Line> {
    static LINES: OnceLock<Mutex<HashMap<String, Arc<Line>>>> = OnceLock::new();
    // Enough for several large boards. Once it is full, it starts again with what is still drawn.
    const MOST: usize = 50_000;
    let lines = LINES.get_or_init(Mutex::default);
    let style = [font.bold, font.italic].map(|on| if on { "1" } else { "0" });
    let key = [font.family, "\0", style[0], style[1], content].concat();
    let known = lines.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(line) = { known }.get(&key) {
        return Arc::clone(line);
    }
    let line = text::with_attrs(font, |fonts, attributes| {
        let buffer = text::shape(fonts, attributes, LAYOUT, content);
        let runs = buffer.layout_runs();
        let glyphs = runs.flat_map(|run| run.glyphs.iter());
        let letters = glyphs.map(|glyph| Letter {
            x: glyph.x,
            y: -glyph.y,
            size: glyph.font_size,
            glyph: glyph_triangles(fonts.db(), glyph.font_id, glyph.glyph_id),
        });
        Line {
            letters: letters.collect(),
            width: text::buffer_width(&buffer),
        }
    });
    let line = Arc::new(line.unwrap_or_default());
    let mut known = lines.lock().unwrap_or_else(PoisonError::into_inner);
    if known.len() >= MOST {
        known.clear();
    }
    known.insert(key, Arc::clone(&line));
    line
}

/// Width of `content` for a font size of `em`.
pub fn text_width(font: Font, em: f64, content: &str) -> f64 {
    text::measure(font, em, content)
}

/// Calls `draw` for each triangle of one line of text, and returns the line's width. The text
/// starts at (0, 0) and runs along X, with Y up.
pub(crate) fn outline(font: Font, em: f64, content: &str, mut draw: impl FnMut([Point; 3])) -> f64 {
    if content.is_empty() || em <= 0.0 {
        return 0.0;
    }
    let line = line(font, content);
    let scale = (em / LAYOUT) as f32;
    for letter in &line.letters {
        let (x, y) = (letter.x * scale, letter.y * scale);
        let size = letter.size * scale;
        for triangle in letter.glyph.iter() {
            draw(triangle.map(|p| [x + p[0] * size, y + p[1] * size]));
        }
    }
    line.width * f64::from(scale)
}

/// The triangles of one line of text, starting at (0, 0) and running along X with Y up.
pub fn text_triangles(font: Font, em: f64, content: &str) -> Vec<[Point; 3]> {
    let mut triangles = Vec::new();
    outline(font, em, content, |t| triangles.push(t));
    triangles
}

fn glyph_triangles(fonts: &fontdb::Database, font: fontdb::ID, glyph: u16) -> Glyph {
    let mut cache = cache().lock().unwrap_or_else(PoisonError::into_inner);
    let found = cache.entry((font, glyph)).or_insert_with(|| {
        let triangles = fonts.with_face_data(font, |data, index| {
            let face = Face::parse(data, index).ok()?;
            let mut outline = Outline {
                path: Path::builder(),
                open: false,
                scale: 1.0 / f32::from(face.units_per_em().max(1)),
            };
            face.outline_glyph(GlyphId(glyph), &mut outline)?;
            outline.close();
            Some(fill(
                &outline.path.build(),
                FillOptions::non_zero().with_tolerance(0.004),
            ))
        });
        Arc::new(triangles.flatten().unwrap_or_default())
    });
    Arc::clone(found)
}

/// Cuts a path into triangles.
pub(crate) fn fill(path: &Path, options: FillOptions) -> Vec<[Point; 3]> {
    let mut buffers: VertexBuffers<Point, u32> = VertexBuffers::new();
    let mut output = BuffersBuilder::new(&mut buffers, |vertex: FillVertex| {
        vertex.position().to_array()
    });
    // Fails only for coordinates that aren't numbers, which draw nothing.
    if FillTessellator::new()
        .tessellate_path(path, &options, &mut output)
        .is_err()
    {
        return Vec::new();
    }
    let at = |i: u32| buffers.vertices[i as usize];
    buffers
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|i| [at(i[0]), at(i[1]), at(i[2])])
        .collect()
}

struct Outline {
    path: Builder,
    open: bool,
    scale: f32,
}

impl Outline {
    fn at(&self, x: f32, y: f32) -> lyon_tessellation::math::Point {
        point(x * self.scale, y * self.scale)
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        let at = self.at(x, y);
        self.path.begin(at);
        self.open = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let at = self.at(x, y);
        self.path.line_to(at);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (control, to) = (self.at(x1, y1), self.at(x, y));
        self.path.quadratic_bezier_to(control, to);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (first, second, to) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.path.cubic_bezier_to(first, second, to);
    }

    fn close(&mut self) {
        if std::mem::take(&mut self.open) {
            self.path.end(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_fill_the_area_they_should() {
        let area = |content: &str| {
            let mut sum = 0.0;
            let width = outline(Font::default(), 10.0, content, |[a, b, c]| {
                sum += ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0;
            });
            (sum, width)
        };
        let (ink, width) = area("I");
        assert!(ink > 1.0 && ink < 20.0, "{ink}");
        let (more, wider) = area("II");
        assert!((more - 2.0 * ink).abs() < 0.01);
        assert!((wider - 2.0 * width).abs() < 0.01);
        assert_eq!(area(" ").0, 0.0);
    }
}
