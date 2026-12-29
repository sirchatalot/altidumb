//! Edit, Slice Tracks: cuts tracks in two where a line crosses them.

use super::{Board, Id, link};
use crate::edit::Fault;
use crate::footprint::kind;
use crate::library::Outcomes;

/// Shorter pieces than this aren't cut off, in mils.
const LEAST: f64 = 0.5;

/// Where two lines cross, if they do.
fn crossing(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> Option<[f64; 2]> {
    let way = |l: [[f64; 2]; 2]| [l[1][0] - l[0][0], l[1][1] - l[0][1]];
    let (d, f) = (way(a), way(b));
    let turn = d[0] * f[1] - d[1] * f[0];
    if turn.abs() < 1e-9 {
        return None;
    }
    let from = [b[0][0] - a[0][0], b[0][1] - a[0][1]];
    let t = (from[0] * f[1] - from[1] * f[0]) / turn;
    let u = (from[0] * d[1] - from[1] * d[0]) / turn;
    let is_on = |v: f64| (0.0..=1.0).contains(&v);
    (is_on(t) && is_on(u)).then(|| [a[0][0] + d[0] * t, a[0][1] + d[1] * t])
}

impl Board<'_> {
    /// Tracks of components and of polygons stay whole, and so do those that are locked. Returns all pieces.
    pub fn slice(&mut self, from: [f64; 2], to: [f64; 2], layer: Option<i32>) -> Outcomes<Vec<Id>> {
        let count = self.list(super::storage(kind::TRACK))?.items.len();
        let mut pieces = Vec::new();
        let mut new = Vec::new();
        for at in 0..count {
            let id = Id(kind::TRACK, at);
            let mut thing = self.thing(id)?;
            let shape = &thing.shape;
            let is_part = link(shape, super::IN_COMPONENT).is_some()
                || link(shape, super::IN_POLYGON).is_some();
            // Lines on internal planes are gaps, and belong together.
            let is_gap = (39..=54).contains(&shape.layer());
            if is_part || is_gap || shape.is_locked() || layer.is_some_and(|l| l != shape.layer()) {
                continue;
            }
            let ends = shape.ends();
            let Some(cut) = crossing(ends, [from, to]) else {
                continue;
            };
            if ends.iter().any(|e| crate::copper::gap(*e, cut) < LEAST) {
                continue;
            }
            let mut other = thing.clone();
            thing.shape.set_end(1, cut);
            other.shape.set_end(0, cut);
            self.put_thing(id, thing)?;
            pieces.push(id);
            new.push(other);
        }
        if new.is_empty() {
            return Err(Fault::NoTrack);
        }
        pieces.extend(self.add(new)?);
        Ok(pieces)
    }
}
