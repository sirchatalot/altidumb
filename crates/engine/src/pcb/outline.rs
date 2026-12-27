//! The second record of regions and bodies, whose outline has its arcs as arcs.
//!
//! After the fields come the number of corners, then the corners and once more the first. Each is
//! a mark for arcs, the corner, the arc's center, radius and angles. Holes have straight sides.

use crate::footprint::{Shape, kind};
use crate::symbol::Motion;

const CORNER: usize = 37;

fn int(data: &[u8], at: usize) -> i32 {
    let bytes = data.get(at..at + 4).and_then(|b| b.try_into().ok());
    bytes.map_or(0, i32::from_le_bytes)
}

fn double(data: &[u8], at: usize) -> f64 {
    let bytes = data.get(at..at + 8).and_then(|b| b.try_into().ok());
    bytes.map_or(0.0, f64::from_le_bytes)
}

fn put(data: &mut [u8], at: usize, bytes: &[u8]) {
    if let Some(place) = data.get_mut(at..at + bytes.len()) {
        place.copy_from_slice(bytes);
    }
}

/// Where the corners start and how many there are, with the one that repeats.
fn corners(shape: &Shape) -> Option<(usize, usize)> {
    let start = shape.after_fields()?;
    let count = usize::try_from(int(shape.main(), start))
        .ok()?
        .checked_add(1)?;
    let end = count.checked_mul(CORNER)?.checked_add(start + 4)?;
    (end <= shape.main().len()).then_some((start + 4, count))
}

pub(super) fn apply(shape: &mut Shape, motion: Motion) {
    let Some((start, count)) = corners(shape) else {
        return;
    };
    let quarters = match motion {
        Motion::Turn { quarters, .. } => f64::from(quarters % 4) * 90.0,
        _ => 0.0,
    };
    let data = shape.main_mut();
    for corner in 0..count {
        let at = start + corner * CORNER;
        let is_arc = data[at] != 0;
        for point in [at + 1, at + 9] {
            // Straight sides have no center.
            if point == at + 9 && !is_arc {
                continue;
            }
            let (x, y) = motion.point((int(data, point), int(data, point + 4)));
            put(data, point, &x.to_le_bytes());
            put(data, point + 4, &y.to_le_bytes());
        }
        if !is_arc || matches!(motion, Motion::Move { .. }) {
            continue;
        }
        let (from, to) = (double(data, at + 21), double(data, at + 29));
        let (from, to) = match motion {
            Motion::FlipX { .. } => (180.0 - to, 180.0 - from),
            Motion::FlipY { .. } => (-to, -from),
            _ => (from + quarters, to + quarters),
        };
        put(data, at + 21, &from.rem_euclid(360.0).to_le_bytes());
        put(data, at + 29, &to.rem_euclid(360.0).to_le_bytes());
    }
    let mut at = start + count * CORNER;
    while at + 4 <= data.len() {
        let points = usize::try_from(int(data, at)).unwrap_or(0);
        at += 4;
        for _ in 0..points {
            if at + 16 > data.len() {
                return;
            }
            let (x, y) = motion.exact((double(data, at), double(data, at + 8)));
            put(data, at, &x.to_le_bytes());
            put(data, at + 8, &y.to_le_bytes());
            at += 16;
        }
    }
    if shape.kind() == kind::BODY {
        shape.move_model(motion);
    }
}

/// Makes the second record from the first, with straight sides.
pub(super) fn twin_of(shape: &Shape) -> Option<Shape> {
    let start = shape.after_fields()?;
    let data = shape.main();
    let count = usize::try_from(int(data, start)).ok()?;
    let points: Vec<_> = (0..count)
        .map(|i| start + 4 + 16 * i)
        .map(|at| {
            (
                double(data, at).round() as i32,
                double(data, at + 8).round() as i32,
            )
        })
        .collect();
    let holes = data.get(start + 4 + 16 * count..)?.to_vec();
    // The corner that closes the outline isn't counted.
    let mut corners = points.clone();
    if corners.len() > 1 && corners.first() == corners.last() {
        corners.pop();
    }
    let mut out = data[..start].to_vec();
    out.extend((corners.len() as u32).to_le_bytes());
    for (x, y) in corners.iter().chain(corners.first()) {
        out.push(0);
        out.extend(x.to_le_bytes());
        out.extend(y.to_le_bytes());
        out.extend([0; CORNER - 9]);
    }
    out.extend(holes);
    let mut twin = shape.clone();
    *twin.main_mut() = out;
    Some(twin)
}
