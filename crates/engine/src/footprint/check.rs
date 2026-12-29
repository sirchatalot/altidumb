//! What the Component Rule Check finds in a footprint.

use std::collections::{BTreeMap, BTreeSet};

use super::{Footprint, kind};
use crate::copper::{Outline, gap};
use crate::layers;

/// Farther from the middle of its pads than this many times their extent, the origin is most likely a mistake.
const FAR: f64 = 1.0;

struct Pad {
    number: String,
    outline: Outline,
    layer: i32,
    middle: [f64; 2],
}

impl Footprint {
    pub fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        let is_empty = |key: &str| self.param(key).is_none_or(|v| v.trim().is_empty());
        if is_empty("DESCRIPTION") {
            found.push("Missing description".to_owned());
        }
        let shapes = self.objects.iter().map(|o| &o.shape);
        let pads: Vec<Pad> = shapes
            .filter(|s| s.kind() == kind::PAD)
            .map(|shape| {
                let middle = shape.middle();
                let size = shape.size().map(|v| f64::from(v) / 10_000.0);
                Pad {
                    number: shape.number().trim().to_owned(),
                    outline: Outline::cut(middle, size, shape.angle(), 0.0),
                    layer: shape.layer(),
                    middle,
                }
            })
            .collect();
        if pads.is_empty() {
            found.push("No pads".to_owned());
            return found;
        }
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        for pad in &pads {
            *seen.entry(&pad.number).or_default() += 1;
        }
        // A pad without a number is a hole for a peg or a screw, unless there is no other.
        let twice = seen
            .iter()
            .filter(|(number, n)| !number.is_empty() && **n > 1);
        let twice: Vec<_> = twice.map(|(number, _)| *number).collect();
        if !twice.is_empty() {
            found.push(format!("Duplicate pads: {}", twice.join(", ")));
        }
        if seen.keys().all(|number| number.is_empty()) {
            found.push("No pad has a designator".to_owned());
        }
        // Copper of pads with different numbers that touches connects their nets.
        let mut shorted = BTreeSet::new();
        for (i, a) in pads.iter().enumerate() {
            for b in &pads[i + 1..] {
                let is_near = a.layer == b.layer || [a.layer, b.layer].contains(&layers::MULTI);
                let are_two = a.number != b.number && !a.number.is_empty() && !b.number.is_empty();
                if is_near && are_two && a.outline.distance(&b.outline, 1.0) < 1e-6 {
                    shorted.insert(format!("{} and {}", a.number, b.number));
                }
            }
        }
        if !shorted.is_empty() {
            let all: Vec<_> = shorted.into_iter().take(10).collect();
            found.push(format!("Pads touch each other: {}", all.join(", ")));
        }
        let ends = |axis: usize| {
            let along = pads.iter().map(|p| p.middle[axis]);
            along.fold([f64::MAX, f64::MIN], |e, v| [e[0].min(v), e[1].max(v)])
        };
        let ([left, right], [bottom, top]) = (ends(0), ends(1));
        let extent = (right - left).hypot(top - bottom).max(100.0);
        let away = gap([(left + right) / 2.0, (bottom + top) / 2.0], [0.0; 2]);
        if away > extent * FAR {
            found.push(format!(
                "The origin is {away:.0} mil away from the middle of the pads"
            ));
        }
        found
    }
}
