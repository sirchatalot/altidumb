//! Lining objects up, spreading them evenly, and putting them back on the grid.
//!
//! Each kind of file says which units move as a whole, such as components. Here it is decided how
//! far each goes.

use serde::{Deserialize, Serialize};

use crate::{Page, handles, layers};

/// Where objects go along one direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Along {
    /// To the leftmost or lowest edge.
    Low,
    Center,
    /// To the rightmost or highest edge.
    High,
    /// With the same gap between neighbours. The outermost two stay.
    Distribute,
}

/// How to arrange objects. What isn't given stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub horizontal: Option<Along>,
    pub vertical: Option<Along>,
    /// The object that the others are lined up with, instead of the outermost ones.
    #[serde(default)]
    pub reference: Option<u32>,
    /// Puts objects on a grid with this many mils between its points, after lining them up.
    #[serde(default)]
    pub grid: Option<f64>,
}

/// Something that moves as a whole.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Unit {
    /// Left, bottom, right and top, in mils. `None` if it isn't drawn.
    pub bounds: Option<[f64; 4]>,
    /// The point that goes on the grid.
    pub anchor: Option<[f64; 2]>,
    /// Whether it is locked. The others can still be lined up with it.
    pub locked: bool,
}

impl Unit {
    pub fn at(anchor: handles::At, locked: bool) -> Self {
        Self {
            bounds: None,
            anchor: handles::in_mils(vec![anchor]).first().copied(),
            locked,
        }
    }
}

/// The smallest bounds around some points.
pub(crate) fn around(points: &[[f64; 2]]) -> Option<[f64; 4]> {
    let boxes = points.iter().map(|&[x, y]| [x, y, x, y]);
    boxes.reduce(join)
}

fn join(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// The space that units take up as they are drawn. `unit_of` says which unit an object is part of.
/// Openings in the solder mask and paste don't count, because they stick out of what they are for.
pub(crate) fn drawn(
    page: &Page,
    count: usize,
    unit_of: impl Fn(u32) -> Option<usize>,
) -> Vec<Option<[f64; 4]>> {
    let mut found: Vec<Option<[f64; 4]>> = vec![None; count];
    let units: Vec<_> = (0..page.objects.len() as u32).map(unit_of).collect();
    let mut add = |object: u32, bounds: [f32; 4]| {
        let unit = units.get(object as usize).copied().flatten();
        if let Some(place) = unit.and_then(|u| found.get_mut(u)) {
            let bounds = page.in_mils(bounds);
            *place = Some(place.map_or(bounds, |b| join(b, bounds)));
        }
    };
    // Sheets have layers too, but only for the order of drawing.
    let has_layers = !page.layers.is_empty();
    let layers = page.scene.layers.iter();
    for shape in layers
        .filter(|l| !has_layers || !layers::is_mask(l.id))
        .flat_map(|l| &l.shapes)
    {
        add(shape.object, shape.bounds());
    }
    for picture in &page.scene.pictures {
        add(picture.object, picture.bounds);
    }
    found
}

/// How far each unit of a page goes.
pub(crate) fn arrange(
    page: &Page,
    units: &[Unit],
    wanted: &Arrangement,
    reference: Option<usize>,
) -> Vec<[f64; 2]> {
    // Schematics have a coarse grid, and pins that are off it can't be wired.
    let step = if page.layers.is_empty() { 0.01 } else { 0.001 };
    moves(units, wanted, reference, page.datum, step)
}

/// Distances are multiples of `step`, because drawings are less exact than files, and dust in
/// positions would take things off their grid.
fn moves(
    units: &[Unit],
    wanted: &Arrangement,
    reference: Option<usize>,
    datum: [f64; 2],
    step: f64,
) -> Vec<[f64; 2]> {
    let mut moves = vec![[0.0; 2]; units.len()];
    for (axis, along) in [wanted.horizontal, wanted.vertical].into_iter().enumerate() {
        let Some(along) = along else { continue };
        let spans = units.iter().enumerate();
        let spans = spans.filter_map(|(i, u)| Some((i, u.bounds?[axis], u.bounds?[axis + 2])));
        let mut spans: Vec<_> = spans.collect();
        let targets = match along {
            Along::Distribute => spread(&mut spans),
            _ => line_up(&spans, along, reference),
        };
        for (unit, by) in targets {
            let steps = (by / step).round();
            // Close enough, or lining up twice would move things by less than anyone can see.
            moves[unit][axis] = if steps.abs() < 5.0 { 0.0 } else { steps * step };
        }
    }
    for (unit, by) in units.iter().zip(&mut moves) {
        if unit.locked {
            *by = [0.0; 2];
        } else if let (Some(pitch), Some(anchor)) = (wanted.grid.filter(|p| *p > 0.0), unit.anchor)
        {
            for axis in 0..2 {
                let at = anchor[axis] + by[axis] - datum[axis];
                by[axis] += (at / pitch).round() * pitch - at;
            }
        }
    }
    moves
}

/// A unit with where it begins and ends.
type Span = (usize, f64, f64);

fn line_up(spans: &[Span], along: Along, reference: Option<usize>) -> Vec<(usize, f64)> {
    let like: Vec<_> = match reference {
        Some(unit) => spans.iter().filter(|s| s.0 == unit).collect(),
        None => spans.iter().collect(),
    };
    if like.is_empty() {
        return Vec::new();
    }
    let low = like.iter().map(|s| s.1).fold(f64::MAX, f64::min);
    let high = like.iter().map(|s| s.2).fold(f64::MIN, f64::max);
    let by = |&(unit, from, to): &Span| {
        let by = match along {
            Along::Low => low - from,
            Along::High => high - to,
            _ => (low + high) / 2.0 - (from + to) / 2.0,
        };
        (unit, by)
    };
    spans.iter().map(by).collect()
}

fn spread(spans: &mut [Span]) -> Vec<(usize, f64)> {
    spans.sort_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)));
    let [first, inner @ .., last] = &*spans else {
        return Vec::new();
    };
    let taken: f64 = inner.iter().map(|s| s.2 - s.1).sum();
    let gap = (last.1 - first.2 - taken) / (inner.len() + 1) as f64;
    let mut next = first.2 + gap;
    let places = inner.iter().map(|&(unit, from, to)| {
        let by = next - from;
        next += to - from + gap;
        (unit, by)
    });
    places.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(spans: &[[f64; 2]]) -> Vec<Unit> {
        let unit = |&[from, to]: &[f64; 2]| Unit {
            bounds: Some([from, 0.0, to, 10.0]),
            anchor: Some([from, 3.0]),
            locked: false,
        };
        spans.iter().map(unit).collect()
    }

    fn across(units: &[Unit], along: Along, reference: Option<usize>) -> Vec<f64> {
        let wanted = Arrangement {
            horizontal: Some(along),
            ..Arrangement::default()
        };
        let moves = moves(units, &wanted, reference, [0.0; 2], 0.01);
        assert!(moves.iter().all(|m| m[1] == 0.0));
        moves.iter().map(|m| m[0]).collect()
    }

    #[test]
    fn edges_and_centers_meet() {
        let units = units(&[[10.0, 20.0], [0.0, 40.0], [30.0, 60.0]]);
        assert_eq!(across(&units, Along::Low, None), [-10.0, 0.0, -30.0]);
        assert_eq!(across(&units, Along::High, None), [40.0, 20.0, 0.0]);
        // Halfway between the outermost edges, or where the reference is.
        assert_eq!(across(&units, Along::Center, None), [15.0, 10.0, -15.0]);
        assert_eq!(across(&units, Along::Center, Some(0)), [0.0, -5.0, -30.0]);
    }

    #[test]
    fn gaps_become_the_same_and_the_outermost_stay() {
        // In any order.
        let units = units(&[[95.0, 105.0], [0.0, 10.0], [74.0, 84.0], [12.0, 42.0]]);
        let moved = across(&units, Along::Distribute, None);
        assert_eq!(moved, [0.0, 0.0, -4.0, 13.0]);
        assert_eq!(across(&units[..2], Along::Distribute, None), [0.0, 0.0]);
        assert_eq!(across(&[], Along::Distribute, None), [0.0; 0]);
    }

    #[test]
    fn locked_objects_stay_but_count() {
        let mut units = units(&[[10.0, 20.0], [0.0, 40.0]]);
        units[1].locked = true;
        assert_eq!(across(&units, Along::Low, None), [-10.0, 0.0]);
        assert_eq!(across(&units, Along::High, None), [20.0, 0.0]);
        units.swap(0, 1);
        assert_eq!(across(&units, Along::High, Some(1)), [0.0, 0.0]);
    }

    #[test]
    fn the_grid_starts_at_the_datum() {
        let units = units(&[[13.0, 20.0]]);
        let wanted = Arrangement {
            grid: Some(5.0),
            ..Arrangement::default()
        };
        assert_eq!(
            moves(&units, &wanted, None, [1.0, 0.0], 0.01),
            [[-2.0, 2.0]]
        );
    }
}
