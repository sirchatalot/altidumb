//! Shapes as paths of an SVG, for pages that a browser shows. Y points down there.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::{Point, Shape};

/// A tenth of a mil is finer than any screen shows.
fn number(value: f32) -> String {
    let text = format!("{value:.1}");
    match text.trim_end_matches(".0") {
        "-0" => "0".to_owned(),
        text => text.to_owned(),
    }
}

/// A point the way paths have it.
pub fn svg_point([x, y]: Point) -> String {
    format!("{} {}", number(x), number(-y))
}

/// Draws shapes in the color of what they are put in: areas as one path, and lines as one for each width.
pub fn svg_paths<'a>(shapes: impl IntoIterator<Item = &'a Shape>) -> String {
    let mut areas = String::new();
    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    for shape in shapes {
        if shape.color[3] == 0 {
            continue;
        }
        if let Some([a, b, c]) = shape.as_triangle() {
            // All the same way around, so that none of them cancels another.
            let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            let (b, c) = if turn < 0.0 { (c, b) } else { (b, c) };
            let [a, b, c] = [a, b, c].map(svg_point);
            let _ = write!(areas, "M{a}L{b} {c}Z");
        } else if let Some((from, to, width)) = shape.as_line() {
            let line = lines.entry(number(width)).or_default();
            let _ = write!(line, "M{}L{}", svg_point(from), svg_point(to));
        } else {
            let ([x, y], [cos, sin], length, width) = shape.frame();
            let place = |along: f32, across: f32| {
                svg_point([
                    x + along * cos - across * sin,
                    y + along * sin + across * cos,
                ])
            };
            rounded(&mut areas, &place, [length, width], shape.corner_radius());
            let hole = shape.hole_radius();
            if hole > 0.0 {
                // The other way around, which leaves it open.
                let back = |along: f32, across: f32| place(along, -across);
                let (from, to, size) = (back(-hole, 0.0), back(hole, 0.0), number(hole));
                let _ = write!(
                    areas,
                    "M{from}A{size} {size} 0 0 1 {to}A{size} {size} 0 0 1 {from}Z"
                );
            }
        }
    }
    let mut out = String::new();
    if !areas.is_empty() {
        let _ = write!(out, "<path d=\"{areas}\"/>");
    }
    for (width, line) in lines {
        let _ = write!(
            out,
            "<path class=\"l\" stroke-width=\"{width}\" d=\"{line}\"/>"
        );
    }
    out
}

/// A box with round corners, counterclockwise when Y points up.
fn rounded(out: &mut String, place: &impl Fn(f32, f32) -> String, half: [f32; 2], corner: f32) {
    let [length, width] = half;
    let corner = corner.min(length).min(width);
    let (inner, outer) = (length - corner, width - corner);
    let size = number(corner);
    let sides = [
        ([inner, -width], [length, -outer]),
        ([length, outer], [inner, width]),
        ([-inner, width], [-length, outer]),
        ([-length, -outer], [-inner, -width]),
    ];
    let _ = write!(out, "M{}", place(-inner, -width));
    for ([a, b], [c, d]) in sides {
        let _ = write!(out, "L{}", place(a, b));
        if corner > 0.0 {
            let _ = write!(out, "A{size} {size} 0 0 0 {}", place(c, d));
        }
    }
    out.push('Z');
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];

    #[test]
    fn each_kind_of_shape() {
        let line = Shape::line([0.0, 0.0], [10.0, 20.0], 4.0, RED, 0);
        assert_eq!(
            svg_paths([&line]),
            "<path class=\"l\" stroke-width=\"4\" d=\"M0 0L10 -20\"/>"
        );
        // Both ways around give the same.
        let corners = [[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]];
        let there = Shape::triangle(corners, RED, 0);
        let back = Shape::triangle([corners[0], corners[2], corners[1]], RED, 0);
        assert_eq!(svg_paths([&there]), "<path d=\"M0 0L10 0 0 -10Z\"/>");
        assert_eq!(svg_paths([&there]), svg_paths([&back]));
        let square = Shape::rounded_box([5.0, 5.0], [10.0, 6.0], 0.0, 0.0, RED, 0);
        assert_eq!(
            svg_paths([&square]),
            "<path d=\"M0 -2L10 -2L10 -8L0 -8L0 -2Z\"/>"
        );
        let round = Shape::rounded_box([0.0, 0.0], [10.0, 6.0], 0.0, 1.0, RED, 0);
        let expected = "<path d=\"M-4 3L4 3A1 1 0 0 0 5 2L5 -2A1 1 0 0 0 4 -3L-4 -3A1 1 0 0 0 -5 -2L-5 2A1 1 0 0 0 -4 3Z\"/>";
        assert_eq!(svg_paths([&round]), expected);
        let clear = Shape::disc([0.0, 0.0], 5.0, [0; 4], 0);
        assert_eq!(svg_paths([&clear]), "");
    }
}
