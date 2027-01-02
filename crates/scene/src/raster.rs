//! Draws a scene to a PNG without a window, for tests and for looking at files.

use tiny_skia::{
    FillRule, FilterQuality, IntSize, Paint, PathBuilder, Pixmap, PixmapPaint, Transform,
};

use crate::{Picture, Scene, Shape};

/// Draws the part of `scene` inside `bounds` (left, bottom, right, top), `width` pixels wide.
/// Layers are drawn in the order `layers` gives. Returns `None` for an empty area.
pub fn render_png(
    scene: &Scene,
    bounds: [f32; 4],
    width: u32,
    background: [u8; 3],
    layers: impl IntoIterator<Item = usize>,
) -> Option<Vec<u8>> {
    let scale = width as f32 / (bounds[2] - bounds[0]);
    let height = ((bounds[3] - bounds[1]) * scale).ceil();
    if !(scale.is_finite() && scale > 0.0 && (1.0..20_000.0).contains(&height)) {
        return None;
    }
    let mut image = Pixmap::new(width, height as u32)?;
    let [r, g, b] = background;
    image.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
    let view = Transform::from_row(
        scale,
        0.0,
        0.0,
        -scale,
        -bounds[0] * scale,
        bounds[3] * scale,
    );

    for index in layers {
        for picture in scene.pictures.iter().filter(|p| p.before == index) {
            draw_picture(&mut image, picture, view);
        }
        let Some(layer) = scene.layers.get(index) else {
            continue;
        };
        for shape in &layer.shapes {
            draw_shape(&mut image, shape, view, scale);
        }
    }
    image.encode_png().ok()
}

fn draw_picture(image: &mut Pixmap, source: &Picture, view: Transform) {
    // Only PNG here; the canvas can show every kind.
    let Ok(picture) = Pixmap::decode_png(&source.data) else {
        return;
    };
    let Some(size) = IntSize::from_wh(picture.width(), picture.height()) else {
        return;
    };
    let [a, b, c, d, e, f] = source.placement();
    // Its lines of points go down.
    let (sx, sy) = (1.0 / size.width() as f32, -1.0 / size.height() as f32);
    let place = view
        .pre_concat(Transform::from_row(a, b, c, d, e, f))
        .pre_concat(Transform::from_row(sx, 0.0, 0.0, sy, 0.0, 1.0));
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    image.draw_pixmap(0, 0, picture.as_ref(), &paint, place, None);
}

fn draw_shape(image: &mut Pixmap, shape: &Shape, view: Transform, scale: f32) {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    let [r, g, b, a] = shape.color;
    paint.set_color_rgba8(r, g, b, a);
    let mut path = PathBuilder::new();
    if let Some([a, b, c]) = shape.as_triangle() {
        path.move_to(a[0], a[1]);
        path.line_to(b[0], b[1]);
        path.line_to(c[0], c[1]);
        path.close();
        // Without smoothing, so that neighboring triangles don't leave seams.
        paint.anti_alias = false;
        if let Some(path) = path.finish() {
            image.fill_path(&path, &paint, FillRule::Winding, view, None);
        }
        return;
    }
    let ([x, y], [cos, sin], length, width) = shape.frame();
    // Keep thin lines at least a pixel wide, as the canvas does.
    let (length, width) = (length.max(0.5 / scale), width.max(0.5 / scale));
    let corner = shape.corner_radius().min(length).min(width);
    // A quarter circle as a cubic curve.
    let k = corner * 0.447_715;
    path.move_to(corner - length, -width);
    path.line_to(length - corner, -width);
    path.cubic_to(
        length - k,
        -width,
        length,
        k - width,
        length,
        corner - width,
    );
    path.line_to(length, width - corner);
    path.cubic_to(length, width - k, length - k, width, length - corner, width);
    path.line_to(corner - length, width);
    path.cubic_to(
        k - length,
        width,
        -length,
        width - k,
        -length,
        width - corner,
    );
    path.line_to(-length, corner - width);
    path.cubic_to(
        -length,
        k - width,
        k - length,
        -width,
        corner - length,
        -width,
    );
    path.close();
    if shape.hole_radius() > 0.0 {
        path.push_circle(0.0, 0.0, shape.hole_radius());
    }
    if let Some(path) = path.finish() {
        let place = view.pre_concat(Transform::from_row(cos, sin, -sin, cos, x, y));
        image.fill_path(&path, &paint, FillRule::EvenOdd, place, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layer;

    #[test]
    fn draws_shapes_where_they_are() {
        let shapes = vec![Shape::disc([10.0, 10.0], 10.0, [255, 0, 0, 255], 0).with_hole(4.0)];
        let scene = Scene {
            layers: vec![Layer { id: 0, shapes }],
            words: Vec::new(),
            ..Scene::default()
        };
        let png = render_png(&scene, [0.0, 0.0, 40.0, 20.0], 40, [0, 0, 0], [0]).unwrap();
        let image = Pixmap::decode_png(&png).unwrap();
        let red = |x, y| image.pixel(x, y).unwrap().red();
        assert_eq!((image.width(), image.height()), (40, 20));
        assert_eq!(red(10, 6), 255);
        assert_eq!(red(10, 10), 0, "hole");
        assert_eq!(red(30, 10), 0);
    }
}
