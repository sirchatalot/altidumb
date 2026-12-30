//! Reports, Board Information, and measuring between objects.

use std::collections::HashMap;

use super::{Board, Item, layers};
use crate::copper::{At, Copper, Index, Outline, bounds, groups, missing};
use crate::{Page, Value};

/// A line of the report: what it is about, its name and its value.
pub type Fact = (&'static str, &'static str, Value);

impl Board {
    /// What is on the board. Parts of boards inside a panel don't count.
    pub(super) fn facts(&self, page: &Page) -> Vec<Fact> {
        let parts = &self.parts;
        let own = |object: usize| {
            page.objects[object].record.is_some() || page.objects[object].kind == "Component"
        };
        let items = || {
            let all = self.items.iter().enumerate();
            all.filter(|(object, _)| own(*object)).map(|(_, item)| item)
        };
        let number = |count: usize| Value::Text(count.to_string());
        let count = |is_it: &dyn Fn(&Item) -> bool| number(items().filter(|i| is_it(i)).count());
        let mut facts = Vec::new();
        if let Some(border) = self.edges.first() {
            let [left, bottom, right, top] = bounds(border);
            facts.push(("Board Size", "Horizontal", Value::Length(right - left)));
            facts.push(("Board Size", "Vertical", Value::Length(top - bottom)));
            facts.push(("Board Size", "Cutouts", number(self.edges.len() - 1)));
        }
        let on = |layer: i32| {
            count(&|i| matches!(i, Item::Component(c) if parts.components[*c].layer == layer))
        };
        facts.push((
            "Components",
            "Total",
            count(&|i| matches!(i, Item::Component(_))),
        ));
        facts.push(("Components", "Top Side", on(layers::TOP)));
        facts.push(("Components", "Bottom Side", on(layers::BOTTOM)));
        let has_hole = |pad: usize| parts.pads[pad].hole_size.to_mils() > 0.0;
        facts.extend([
            (
                "Primitives",
                "Pads, Through Hole",
                count(&|i| matches!(i, Item::Pad(p) if has_hole(*p))),
            ),
            (
                "Primitives",
                "Pads, Surface Mount",
                count(&|i| matches!(i, Item::Pad(p) if !has_hole(*p))),
            ),
            ("Primitives", "Vias", count(&|i| matches!(i, Item::Via(_)))),
            (
                "Primitives",
                "Tracks",
                count(&|i| matches!(i, Item::Track(_))),
            ),
            ("Primitives", "Arcs", count(&|i| matches!(i, Item::Arc(_)))),
            (
                "Primitives",
                "Fills",
                count(&|i| matches!(i, Item::Fill(_))),
            ),
            (
                "Primitives",
                "Strings",
                count(&|i| matches!(i, Item::Text(_))),
            ),
            ("Primitives", "Polygons", number(parts.polygons.len())),
            (
                "Primitives",
                "3D Bodies",
                count(&|i| matches!(i, Item::Body(_))),
            ),
        ]);
        let pieces = page.copper();
        let mut together = groups(pieces, &Index::new(pieces));
        super::planes::join(pieces, &mut together, &self.planes);
        let left = missing(pieces, &together);
        facts.push(("Nets", "Nets", number(page.nets.len())));
        facts.push(("Nets", "Unrouted Connections", number(left.len())));
        facts
    }
}

/// Where copper, keepouts, cutouts or the board's shape are different after a change, with their layers. The copper
/// of polygons doesn't count, because it only follows the rest.
pub(crate) fn changed(before: &Page, after: &Page) -> Vec<([f64; 4], u32)> {
    let net_of = |page: &Page, piece: &Copper| {
        let net = piece.net.and_then(|n| page.nets.get(n as usize));
        net.map(|n| n.name.clone())
    };
    let is_poured = |page: &Page, piece: &Copper| page.polygon_of(piece.object).is_some();
    let is_same = |(a, b): &(&Copper, &Copper)| {
        a.outline == b.outline
            && a.layers == b.layers
            && net_of(before, a) == net_of(after, b)
            && is_poured(before, a) == is_poured(after, b)
    };
    // Mostly only a few are different, and all before and after them are the same.
    let (old, new) = (before.copper(), after.copper());
    let first = old.iter().zip(new).take_while(is_same).count();
    let (old, new) = (&old[first..], &new[first..]);
    let ends = old.iter().rev().zip(new.iter().rev());
    let last = ends.take_while(is_same).count();
    let (old, new) = (&old[..old.len() - last], &new[..new.len() - last]);
    let list = |page: &Page, own: &[Copper]| {
        let mut found: HashMap<_, (i32, [f64; 4], u32)> = HashMap::new();
        let own = own.iter().filter(|c| !is_poured(page, c)).cloned();
        for piece in own.chain(page.pour_limits()) {
            let round = |v: f64| (v * 100.0).round() as i64;
            let points = piece.outline.points.iter().map(|p| p.map(round));
            let key = (
                points.collect::<Vec<_>>(),
                round(piece.outline.radius),
                piece.layers,
                net_of(page, &piece),
            );
            found
                .entry(key)
                .or_insert((0, piece.bounds, piece.layers))
                .0 += 1;
        }
        found
    };
    let (mut old, new) = (list(before, old), list(after, new));
    let mut changed = Vec::new();
    for (key, (count, bounds, layers)) in new {
        if old.remove(&key).is_none_or(|(n, ..)| n != count) {
            changed.push((bounds, layers));
        }
    }
    changed.extend(
        old.into_values()
            .map(|(_, bounds, layers)| (bounds, layers)),
    );
    if before.edges() != after.edges() {
        // What was outside may be inside now, so everything between the edges that moved counts.
        let sides = |page: &Page| -> Vec<_> {
            let rings = page.edges().iter();
            let sides = rings.flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)));
            sides.map(|(a, b)| [*a, *b]).collect()
        };
        let (old, new) = (sides(before), sides(after));
        let gone = old.iter().filter(|s| !new.contains(s));
        let moved = gone.chain(new.iter().filter(|s| !old.contains(s)));
        let points = moved.flatten().copied().collect();
        changed.push((Outline::line(points, 0.0).bounds(), u32::MAX));
    }
    changed
}

/// The nearest points of the copper of two objects, whatever layers they are on.
pub(crate) fn nearest(pieces: &[Copper], a: u32, b: u32) -> Option<(At, At)> {
    let of = |object: u32| pieces.iter().filter(move |p| p.object == object);
    let pairs =
        of(a).flat_map(|one| of(b).map(move |two| one.outline.nearest_points(&two.outline)));
    pairs.min_by(|x, y| {
        let gap = |(a, b): &(At, At)| crate::copper::gap(*a, *b);
        gap(x).total_cmp(&gap(y))
    })
}
