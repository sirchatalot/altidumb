//! Edit, Break Wire: takes the piece of a wire away that somebody clicks on.

use super::{Sheet, kind, links};
use crate::edit::Fault;
use crate::handles::At;
use crate::library::Outcomes;

fn away(at: At, from: At, to: At) -> f64 {
    let point = |p: At| [f64::from(p.0), f64::from(p.1)];
    let (at, from, to) = (point(at), point(from), point(to));
    crate::copper::gap(at, crate::copper::nearest((from, to), at))
}

impl Sheet {
    /// Takes out the side that is nearest to a point. What is left on both ends stays, as two wires if need be.
    /// Returns the wires that are left.
    pub fn break_wire(&mut self, record: usize, at: At) -> Outcomes<Vec<usize>> {
        let item = self.items.get(record).ok_or(Fault::Missing)?;
        if ![kind::WIRE, kind::BUS, kind::SIGNAL_HARNESS].contains(&item.kind()) {
            return Err(Fault::NoWire);
        }
        let params = item.params().ok_or(Fault::Unreadable)?;
        let points = links::path(&params);
        let sides = points.windows(2).enumerate();
        let nearest =
            sides.min_by(|(_, a), (_, b)| away(at, a[0], a[1]).total_cmp(&away(at, b[0], b[1])));
        let (side, _) = nearest.ok_or(Fault::NoWire)?;
        let pieces = [&points[..=side], &points[side + 1..]];
        let mut pieces = pieces.into_iter().filter(|p| p.len() > 1);
        let Some(first) = pieces.next() else {
            self.remove(&[record])?;
            return Ok(Vec::new());
        };
        let second = pieces.next().map(|points| {
            let mut group = self.copy(&[record]);
            for item in group.iter_mut().flatten().take(1) {
                item.change(|p| links::set_path(p, points));
            }
            group
        });
        self.items[record].change(|p| links::set_path(p, first));
        let mut left = vec![record];
        left.extend(second.map(|group| self.add(group)).unwrap_or_default());
        Ok(left)
    }
}
