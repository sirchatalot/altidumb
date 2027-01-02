//! Builds shapes from drawing commands.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use altium::Color as AltiumColor;
use altium::render::{FontFace, RenderContext, SchItem, TextAnchorH, TextAnchorV, TextStyle, text};
use lyon_tessellation::FillOptions;
use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;

use crate::{Color, Layer, NO_OBJECT, Picture, Point, Scene, Shape, Word, glyphs};

/// How far a curve may stray from its true shape, in mils.
const TOLERANCE: f64 = 0.05;

/// Collects shapes, in order, into a [`Scene`].
///
/// Used directly for boards, with Y up. The schematic renderer in the `altium` crate draws with Y
/// down through [`RenderContext`], so those methods flip Y.
pub struct Painter<F = fn(SchItem) -> u32> {
    layer: Layer,
    scene: Scene,
    object: u32,
    /// Alternating lengths of dash and gap. Empty means solid.
    dash: Vec<f64>,
    transform: Transform,
    saved: Vec<Transform>,
    /// Gives each schematic item its object number.
    number: F,
}

/// Maps (x, y) to (a x + c y + e, b x + d y + f).
#[derive(Debug, Clone, Copy)]
struct Transform([f64; 6]);

impl Transform {
    const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn apply(self, (x, y): (f64, f64)) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// Does `first`, then `self`.
    fn after(self, first: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = first.0;
        Self([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }
}

type Triangles = Arc<Vec<[Point; 3]>>;

/// The triangles of areas with many corners, from the last time they were drawn. Pages are drawn again after each
/// change, and most of their areas are the same then.
#[derive(Default)]
struct Areas {
    known: HashMap<Vec<u32>, Triangles>,
    /// How many triangles that is.
    size: usize,
}

fn fill<'a>(rings: impl Iterator<Item = &'a [Point]>) -> Triangles {
    static AREAS: OnceLock<Mutex<Areas>> = OnceLock::new();
    // About 24 MB. Once it is full, it starts again with what is still drawn.
    const MOST: usize = 1_000_000;
    // Others are cut up as quickly as they are found.
    const FEW: usize = 8;
    let rings: Vec<_> = rings.collect();
    let corners = rings.iter().map(|r| r.len()).sum::<usize>();
    if corners < FEW {
        return Arc::new(cut(&rings));
    }
    let mut key = Vec::with_capacity(2 * corners + rings.len());
    for ring in &rings {
        key.push(ring.len() as u32);
        key.extend(ring.iter().flatten().map(|v| v.to_bits()));
    }
    let areas = AREAS.get_or_init(Mutex::default);
    let known = areas.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(triangles) = known.known.get(&key) {
        return Arc::clone(triangles);
    }
    drop(known);
    let triangles = Arc::new(cut(&rings));
    let mut areas = areas.lock().unwrap_or_else(PoisonError::into_inner);
    if areas.size > MOST {
        *areas = Areas::default();
    }
    areas.size += triangles.len();
    areas.known.insert(key, Arc::clone(&triangles));
    triangles
}

fn cut(rings: &[&[Point]]) -> Vec<[Point; 3]> {
    let mut path = Path::builder();
    for ring in rings {
        if ring.len() < 3 || ring.iter().flatten().any(|v| !v.is_finite()) {
            continue;
        }
        path.begin(point(ring[0][0], ring[0][1]));
        for p in &ring[1..] {
            path.line_to(point(p[0], p[1]));
        }
        path.end(true);
    }
    glyphs::fill(&path.build(), FillOptions::even_odd())
}

/// The area inside the first ring and outside the others, as triangles.
pub fn triangles(rings: &[Vec<Point>]) -> Vec<[Point; 3]> {
    let triangles = fill(rings.iter().map(Vec::as_slice));
    Arc::unwrap_or_clone(triangles)
}

impl Painter {
    /// For boards. Call [`Painter::finish_layer`] after drawing each layer.
    pub fn new() -> Self {
        Self::numbered(|_| NO_OBJECT)
    }
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: FnMut(SchItem) -> u32> Painter<F> {
    /// For schematics: `number` gives each item its object number.
    pub fn numbered(number: F) -> Self {
        Self {
            layer: Layer::default(),
            scene: Scene::default(),
            object: NO_OBJECT,
            dash: Vec::new(),
            transform: Transform::IDENTITY,
            saved: Vec::new(),
            number,
        }
    }

    pub fn finish(mut self) -> Scene {
        if !self.layer.shapes.is_empty() {
            self.finish_layer(self.scene.layers.len() as i32);
        }
        self.scene
    }

    /// Files everything drawn since the last call under `id`.
    pub fn finish_layer(&mut self, id: i32) {
        let mut layer = std::mem::take(&mut self.layer);
        layer.id = id;
        self.scene.layers.push(layer);
    }

    /// Everything drawn after this belongs to `object`.
    pub fn set_object(&mut self, object: u32) {
        self.object = object;
    }

    /// How many shapes the current layer has.
    pub fn count(&self) -> usize {
        self.layer.shapes.len()
    }

    /// Cuts the shapes of the current layer from a number on at the edge of a ring: see [`Shape::within`].
    pub fn cut_since(&mut self, first: usize, edge: &[Point]) {
        let first = first.min(self.layer.shapes.len());
        let shapes = self.layer.shapes.split_off(first);
        let kept = shapes.iter().flat_map(|shape| shape.within(edge));
        self.layer.shapes.extend(kept);
    }

    pub fn push(&mut self, shape: Shape) {
        self.layer.shapes.push(shape);
    }

    // Board drawing, with Y up.

    pub fn draw_line(&mut self, from: Point, to: Point, width: f32, color: Color) {
        self.push(Shape::line(from, to, width, color, self.object));
    }

    /// Joins `points` with lines.
    pub fn draw_lines(&mut self, points: &[Point], width: f32, color: Color) {
        for pair in points.windows(2) {
            self.draw_line(pair[0], pair[1], width, color);
        }
    }

    /// Fills the area inside `outline` and outside `holes`.
    pub fn draw_area(&mut self, outline: &[Point], holes: &[Vec<Point>], color: Color) {
        let rings = std::iter::once(outline).chain(holes.iter().map(Vec::as_slice));
        for triangle in fill(rings).iter() {
            self.push(Shape::triangle(*triangle, color, self.object));
        }
    }

    /// Everything drawn, without filing it under a layer.
    pub fn into_shapes(self) -> Vec<Shape> {
        self.layer.shapes
    }

    // Schematic drawing helpers. Positions are in the renderer's coordinates.

    fn place(&self, x: f64, y: f64) -> Point {
        let (x, y) = self.transform.apply((x, y));
        [x as f32, -y as f32]
    }

    fn stroke(&mut self, points: &[(f64, f64)], width: f64, color: AltiumColor) {
        let color = convert(color);
        let dashes = std::mem::take(&mut self.dash);
        if dashes.iter().sum::<f64>() <= 0.0 {
            for pair in points.windows(2) {
                let (a, b) = (
                    self.place(pair[0].0, pair[0].1),
                    self.place(pair[1].0, pair[1].1),
                );
                self.push(Shape::line(a, b, width as f32, color, self.object));
            }
        } else {
            for (a, b) in dash(points, &dashes, width) {
                let (a, b) = (self.place(a.0, a.1), self.place(b.0, b.1));
                self.push(Shape::line(a, b, width as f32, color, self.object));
            }
        }
        self.dash = dashes;
    }

    fn area(&mut self, points: &[(f64, f64)], color: AltiumColor) {
        let points: Vec<_> = points.iter().map(|p| self.place(p.0, p.1)).collect();
        self.draw_area(&points, &[], convert(color));
    }

    fn closed(
        &mut self,
        mut points: Vec<(f64, f64)>,
        width: f64,
        stroke: Option<AltiumColor>,
        fill: Option<AltiumColor>,
    ) {
        if let Some(color) = fill {
            self.area(&points, color);
        }
        if let (Some(color), Some(&first)) = (stroke, points.first()) {
            points.push(first);
            self.stroke(&points, width, color);
        }
    }
}

fn convert(color: AltiumColor) -> Color {
    [color.r, color.g, color.b, color.a]
}

/// Cuts a line through `points` into its dashes.
fn dash(points: &[(f64, f64)], pattern: &[f64], width: f64) -> Vec<((f64, f64), (f64, f64))> {
    let mut dashes = Vec::new();
    let (mut index, mut left) = (0, pattern[0]);
    for pair in points.windows(2) {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let length = (bx - ax).hypot(by - ay);
        let at = |d: f64| (ax + (bx - ax) * d / length, ay + (by - ay) * d / length);
        let mut done = 0.0;
        while done < length {
            let step = left.min(length - done).max(1e-3);
            if index % 2 == 0 {
                // Round ends add to a dash's length, so take that much off the line itself.
                let trim = (width / 2.0).min(step / 2.0);
                dashes.push((at(done + trim), at((done + step - trim).min(length))));
            }
            done += step;
            left -= step;
            if left <= 1e-6 {
                index = (index + 1) % (pattern.len() * 2);
                left = pattern[index % pattern.len()].max(1e-3);
            }
        }
    }
    dashes
}

/// Points along an elliptical arc. Angles are in degrees, counterclockwise, with Y down.
fn arc_points(
    (cx, cy): (f64, f64),
    (rx, ry): (f64, f64),
    start: f64,
    sweep: f64,
) -> Vec<(f64, f64)> {
    let steps = arc_steps(rx.max(ry), sweep.to_radians());
    (0..=steps)
        .map(|i| {
            let angle = (start + sweep * i as f64 / steps as f64).to_radians();
            (cx + rx * angle.cos(), cy - ry * angle.sin())
        })
        .collect()
}

/// How many straight pieces draw an arc closely enough. `sweep` is in radians.
pub fn arc_steps(radius: f64, sweep: f64) -> usize {
    if radius <= TOLERANCE {
        return 4;
    }
    let step = 2.0 * (1.0 - TOLERANCE / radius).acos();
    ((sweep.abs() / step).ceil() as usize).clamp(4, 360)
}

impl<F: FnMut(SchItem) -> u32> RenderContext for Painter<F> {
    fn set_item(&mut self, item: SchItem) {
        let object = (self.number)(item);
        // The sheet gets a layer of its own, so that a grid can go between it and the design.
        if self.object == NO_OBJECT && object != NO_OBJECT && !self.layer.shapes.is_empty() {
            self.finish_layer(self.scene.layers.len() as i32);
        }
        self.object = object;
    }

    fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, width: f64, color: AltiumColor) {
        self.stroke(&[(x1, y1), (x2, y2)], width, color);
    }

    fn rectangle(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        stroke_width: f64,
        stroke: Option<AltiumColor>,
        fill: Option<AltiumColor>,
    ) {
        let corners = vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        self.closed(corners, stroke_width, stroke, fill);
    }

    fn rounded_rectangle(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        rx: f64,
        ry: f64,
        stroke_width: f64,
        stroke: Option<AltiumColor>,
        fill: Option<AltiumColor>,
    ) {
        let (rx, ry) = (rx.min(w / 2.0).max(0.0), ry.min(h / 2.0).max(0.0));
        let corners = [
            ((x + w - rx, y + ry), 0.0),
            ((x + rx, y + ry), 90.0),
            ((x + rx, y + h - ry), 180.0),
            ((x + w - rx, y + h - ry), 270.0),
        ];
        let points = corners
            .iter()
            .flat_map(|&(at, start)| arc_points(at, (rx, ry), start, 90.0))
            .collect();
        self.closed(points, stroke_width, stroke, fill);
    }

    fn circle(
        &mut self,
        cx: f64,
        cy: f64,
        radius: f64,
        stroke_width: f64,
        stroke: Option<AltiumColor>,
        fill: Option<AltiumColor>,
    ) {
        self.ellipse(cx, cy, radius, radius, stroke_width, stroke, fill);
    }

    fn ellipse(
        &mut self,
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        stroke_width: f64,
        stroke: Option<AltiumColor>,
        fill: Option<AltiumColor>,
    ) {
        let mut points = arc_points((cx, cy), (rx, ry), 0.0, 360.0);
        points.pop();
        self.closed(points, stroke_width, stroke, fill);
    }

    fn arc(
        &mut self,
        cx: f64,
        cy: f64,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        stroke_width: f64,
        color: AltiumColor,
    ) {
        self.elliptical_arc(
            cx,
            cy,
            radius,
            radius,
            start_angle,
            end_angle,
            stroke_width,
            color,
        );
    }

    fn elliptical_arc(
        &mut self,
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        start_angle: f64,
        end_angle: f64,
        stroke_width: f64,
        color: AltiumColor,
    ) {
        let mut sweep = (end_angle - start_angle).rem_euclid(360.0);
        if sweep == 0.0 && start_angle != end_angle {
            sweep = 360.0;
        }
        self.stroke(
            &arc_points((cx, cy), (rx, ry), start_angle, sweep),
            stroke_width,
            color,
        );
    }

    fn polyline(&mut self, points: &[(f64, f64)], stroke_width: f64, color: AltiumColor) {
        self.stroke(points, stroke_width, color);
    }

    fn polygon(
        &mut self,
        points: &[(f64, f64)],
        stroke_width: f64,
        stroke: Option<AltiumColor>,
        fill: Option<AltiumColor>,
    ) {
        self.closed(points.to_vec(), stroke_width, stroke, fill);
    }

    fn text_styled(
        &mut self,
        x: f64,
        y: f64,
        size: f64,
        content: &str,
        color: AltiumColor,
        style: TextStyle,
    ) {
        let face = FontFace {
            bold: style.bold,
            italic: style.italic,
            ..FontFace::default()
        };
        let metrics = text::face_metrics(face);
        let drop = match style.v_anchor {
            TextAnchorV::Top => metrics.ascent * size,
            TextAnchorV::Middle => (metrics.ascent - metrics.descent) * size / 2.0,
            TextAnchorV::Baseline => 0.0,
            TextAnchorV::Bottom => -metrics.descent * size,
        };
        self.save_state();
        self.translate(x, y);
        self.rotate(style.rotation);
        self.text_face(0.0, drop, size, content, color, face, style.h_anchor);
        self.restore_state();
    }

    fn text_face(
        &mut self,
        x: f64,
        y: f64,
        em: f64,
        content: &str,
        color: AltiumColor,
        face: FontFace,
        h_anchor: TextAnchorH,
    ) {
        let width = match h_anchor {
            TextAnchorH::Left => 0.0,
            _ => glyphs::text_width(face, em, content),
        };
        let left = match h_anchor {
            TextAnchorH::Left => x,
            TextAnchorH::Center => x - width / 2.0,
            TextAnchorH::Right => x - width,
        };
        let (transform, object, color) = (self.transform, self.object, convert(color));
        let shapes = &mut self.layer.shapes;
        let long = glyphs::outline(face, em, content, |triangle| {
            let points = triangle.map(|[px, py]| {
                let (x, y) = transform.apply((left + f64::from(px), y - f64::from(py)));
                [x as f32, -y as f32]
            });
            shapes.push(Shape::triangle(points, color, object));
        });
        let (at, end) = (self.place(left, y), self.place(left + long, y));
        self.scene.words.push(Word {
            layer: self.scene.layers.len() as i32,
            text: content.to_owned(),
            at,
            along: [end[0] - at[0], end[1] - at[1]],
            height: em as f32,
        });
    }

    fn set_line_dash(&mut self, pattern: &[f64]) {
        self.dash = pattern.to_vec();
    }

    fn image(&mut self, data: &[u8], x: f64, y: f64, w: f64, h: f64) {
        // Pictures go between layers, so what was drawn so far becomes one.
        if !self.layer.shapes.is_empty() {
            self.finish_layer(self.scene.layers.len() as i32);
        }
        let (a, b) = (self.place(x, y), self.place(x + w, y + h));
        self.scene.pictures.push(Picture {
            before: self.scene.layers.len(),
            object: self.object,
            bounds: [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[0].max(b[0]),
                a[1].max(b[1]),
            ],
            turns: 0,
            data: data.to_vec(),
        });
    }

    fn save_state(&mut self) {
        self.saved.push(self.transform);
    }

    fn restore_state(&mut self) {
        if let Some(saved) = self.saved.pop() {
            self.transform = saved;
        }
    }

    fn translate(&mut self, dx: f64, dy: f64) {
        self.transform = self
            .transform
            .after(Transform([1.0, 0.0, 0.0, 1.0, dx, dy]));
    }

    fn rotate(&mut self, degrees: f64) {
        // Counterclockwise as seen, which is the other way round with Y down.
        let (sin, cos) = (-degrees.to_radians()).sin_cos();
        self.transform = self
            .transform
            .after(Transform([cos, sin, -sin, cos, 0.0, 0.0]));
    }

    fn scale(&mut self, sx: f64, sy: f64) {
        self.transform = self
            .transform
            .after(Transform([sx, 0.0, 0.0, sy, 0.0, 0.0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_cover_only_part_of_the_line() {
        let dashes = dash(&[(0.0, 0.0), (100.0, 0.0)], &[10.0, 10.0], 0.0);
        assert_eq!(dashes.len(), 5);
        let inked: f64 = dashes.iter().map(|(a, b)| b.0 - a.0).sum();
        assert!((inked - 50.0).abs() < 1e-6);
    }

    #[test]
    fn dashes_carry_on_around_corners() {
        let dashes = dash(&[(0.0, 0.0), (5.0, 0.0), (5.0, 20.0)], &[10.0, 5.0], 0.0);
        assert_eq!(dashes.len(), 3);
        assert_eq!(dashes[1], ((5.0, 0.0), (5.0, 5.0)));
        assert_eq!(dashes[2].0, (5.0, 10.0));
    }

    #[test]
    fn rotation_turns_counterclockwise_as_seen() {
        let mut painter = Painter::new();
        painter.translate(100.0, 50.0);
        painter.rotate(90.0);
        let black = AltiumColor::rgb(0, 0, 0);
        painter.line(0.0, 0.0, 10.0, 0.0, 0.0, black);
        let bounds = painter.finish().bounds().unwrap();
        // Along +X becomes up, and up is positive in the scene.
        assert!(
            (bounds[1] + 50.0).abs() < 1e-3 && (bounds[3] + 40.0).abs() < 1e-3,
            "{bounds:?}"
        );
    }

    #[test]
    fn areas_leave_their_holes_empty() {
        let square = |a: f32, b: f32| vec![[a, a], [b, a], [b, b], [a, b]];
        let mut painter = Painter::new();
        painter.set_object(7);
        painter.draw_area(&square(0.0, 100.0), &[square(40.0, 60.0)], [255; 4]);
        painter.finish_layer(1);
        let scene = painter.finish();
        assert_eq!(scene.hit([10.0, 10.0], 0.0, |_| true).len(), 1);
        assert!(scene.hit([50.0, 50.0], 0.0, |_| true).is_empty());
    }

    #[test]
    fn pictures_split_what_is_below_from_what_is_above() {
        let mut painter = Painter::numbered(|_| 1);
        let black = AltiumColor::rgb(0, 0, 0);
        painter.line(0.0, 0.0, 10.0, 0.0, 1.0, black);
        painter.image(b"bmp", 0.0, 0.0, 10.0, 10.0);
        painter.line(0.0, 0.0, 10.0, 0.0, 1.0, black);
        let scene = painter.finish();
        assert_eq!((scene.layers.len(), scene.pictures[0].before), (2, 1));
        assert_eq!(scene.pictures[0].bounds, [0.0, -10.0, 10.0, 0.0]);
    }
}
