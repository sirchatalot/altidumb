//! The flat faces of a 3D model, for giving a board the shape of one.

use std::collections::BTreeMap;

use super::pour;
use crate::copper::At;

/// Points of a face are at the same height to this, in mils.
const FLAT: f64 = 0.02;

/// The outline of the largest flat face that is level, given all triangles of a model as it stands on the board. Holes in
/// it aren't part of the outline. Of two that are as large, such as both sides of a plate, the upper one counts.
pub(crate) fn largest_level(triangles: impl Iterator<Item = [[f64; 3]; 3]>) -> Option<Vec<At>> {
    let mut faces: BTreeMap<i64, Vec<Vec<At>>> = BTreeMap::new();
    for triangle in triangles {
        let heights = triangle.map(|p| p[2]);
        let low = heights.into_iter().fold(f64::INFINITY, f64::min);
        let high = heights.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let ring = triangle.map(|p| [p[0], p[1]]).to_vec();
        if high - low < FLAT && pour::area_of(&ring) != 0.0 {
            let level = ((low + high) / 2.0 / (5.0 * FLAT)).round() as i64;
            let ring = pour::turned(ring, true);
            faces.entry(level).or_default().push(ring);
        }
    }
    let outlines = faces.into_values().flat_map(|rings| {
        let areas = pour::merged(&rings);
        areas.into_iter().filter_map(|area| area.into_iter().next())
    });
    // Rounding makes one of them a tiny bit larger.
    let size = |ring: &Vec<At>| pour::area_of(ring).abs();
    outlines.reduce(|best, next| match size(&next) > size(&best) * 0.9999 {
        true => next,
        false => best,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two triangles for a rectangle at a height.
    fn plate([left, bottom, right, top]: [f64; 4], z: f64) -> [[[f64; 3]; 3]; 2] {
        let [a, b, c, d] = [[left, bottom], [right, bottom], [right, top], [left, top]];
        let at = |p: At| [p[0], p[1], z];
        [[at(a), at(b), at(c)], [at(a), at(c), at(d)]]
    }

    #[test]
    fn the_largest_face_counts() {
        let upright = [[0.0, 0.0, 0.0], [900.0, 0.0, 0.0], [900.0, 0.0, 900.0]];
        let all = [
            plate([0.0, 0.0, 100.0, 50.0], 10.0),
            // This one is in two parts, which belong together.
            plate([0.0, 0.0, 100.0, 100.0], 20.0),
            plate([100.0, 0.0, 150.0, 100.0], 20.0),
            plate([0.0, 0.0, 100.0, 100.0], 30.0),
        ];
        let all = all.into_iter().flatten().chain([upright]);
        let ring = largest_level(all).unwrap();
        assert_eq!(pour::area_of(&ring).abs(), 15_000.0);
        assert_eq!(largest_level([upright].into_iter()), None);
    }
}
