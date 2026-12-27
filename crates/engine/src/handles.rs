//! The points an object can be reshaped by.

/// Lengths in Altium's units.
pub(crate) type At = (i32, i32);

pub(crate) fn in_mils(points: Vec<At>) -> Vec<[f64; 2]> {
    let mils = |v: i32| f64::from(v) / 10_000.0;
    points
        .into_iter()
        .map(|(x, y)| [mils(x), mils(y)])
        .collect()
}

/// Corners and middles of an area's sides, counterclockwise from the bottom left.
pub(crate) fn of_area(a: At, b: At) -> Vec<At> {
    let (left, right) = (a.0.min(b.0), a.0.max(b.0));
    let (bottom, top) = (a.1.min(b.1), a.1.max(b.1));
    let (across, up) = (left.midpoint(right), bottom.midpoint(top));
    vec![
        (left, bottom),
        (across, bottom),
        (right, bottom),
        (right, up),
        (right, top),
        (across, top),
        (left, top),
        (left, up),
    ]
}

/// Moves one of the handles from [`of_area`]. Returns the new bottom left and top right corners.
pub(crate) fn reshape_area(a: At, b: At, handle: usize, to: At) -> (At, At) {
    let (mut left, mut right) = (a.0.min(b.0), a.0.max(b.0));
    let (mut bottom, mut top) = (a.1.min(b.1), a.1.max(b.1));
    match handle {
        0 | 6 | 7 => left = to.0,
        2..=4 => right = to.0,
        _ => {}
    }
    match handle {
        0..=2 => bottom = to.1,
        4..=6 => top = to.1,
        _ => {}
    }
    // Dragging a side past the other turns the area over.
    (
        (left.min(right), bottom.min(top)),
        (left.max(right), bottom.max(top)),
    )
}

/// A point on a circle, at an angle in degrees.
pub(crate) fn on_circle(center: At, radius: i32, degrees: f64) -> At {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let along = |v: f64| (v * f64::from(radius)).round() as i32;
    (center.0 + along(cos), center.1 + along(sin))
}

pub(crate) fn distance(a: At, b: At) -> i32 {
    f64::from(b.0 - a.0).hypot(f64::from(b.1 - a.1)).round() as i32
}

/// The direction from one point to another, in degrees from 0 to 360.
pub(crate) fn angle(from: At, to: At) -> f64 {
    let (dx, dy) = (f64::from(to.0 - from.0), f64::from(to.1 - from.1));
    dy.atan2(dx).to_degrees().rem_euclid(360.0)
}

/// Handles of an arc: a point in its middle for the radius, then its ends if it has any.
pub(crate) fn of_arc(center: At, radius: i32, start: f64, end: f64) -> Vec<At> {
    let sweep = (end - start).rem_euclid(360.0);
    if sweep < 0.001 {
        return vec![on_circle(center, radius, 0.0)];
    }
    [start + sweep / 2.0, start, end]
        .map(|a| on_circle(center, radius, a))
        .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_and_corners_move_what_they_touch() {
        let (a, b) = ((0, 0), (10, 20));
        assert_eq!(of_area(b, a)[4], (10, 20));
        assert_eq!(reshape_area(a, b, 4, (15, 25)), ((0, 0), (15, 25)));
        assert_eq!(reshape_area(a, b, 3, (15, 99)), ((0, 0), (15, 20)));
        assert_eq!(reshape_area(a, b, 5, (99, 5)), ((0, 0), (10, 5)));
        // Past the other side.
        assert_eq!(reshape_area(a, b, 7, (30, 0)), ((10, 0), (30, 20)));
    }

    #[test]
    fn arcs_have_ends_and_circles_do_not() {
        assert_eq!(of_arc((0, 0), 100, 0.0, 360.0), [(100, 0)]);
        assert_eq!(
            of_arc((0, 0), 100, 270.0, 90.0),
            [(100, 0), (0, -100), (0, 100)]
        );
    }
}
