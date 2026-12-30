//! Follows copper from object to object, for the commands that select what is connected.

use std::collections::{BTreeSet, HashMap};

use serde::Deserialize;

use crate::Page;
use crate::copper::{Copper, Index, TOUCH};

/// How far to follow a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    /// Everything that is connected by copper.
    Copper,
    /// Tracks and the like as far as the next pads. The pads and poured copper aren't part of it.
    Physical,
    /// The same, but vias end it too.
    PhysicalOnLayer,
    /// The same as `Physical`, with the pads where it ends.
    PhysicalWithPads,
    /// The physical connections of all pads of the component.
    Component,
    /// Everything on the nets of the component, connected or not.
    ComponentNets,
}

/// What is connected to some objects.
pub(crate) fn connected(page: &Page, objects: &[u32], reach: Reach) -> Vec<u32> {
    let owner = |object: u32| page.object(object).and_then(|o| o.owner);
    let mut starts: BTreeSet<u32> = objects.iter().copied().collect();
    if matches!(reach, Reach::Component | Reach::ComponentNets) {
        starts = objects.iter().map(|&o| owner(o).unwrap_or(o)).collect();
    }
    // A component stands for its pads.
    let is_pad = |o: &u32| page.objects[*o as usize].kind == "Pad";
    let pads = |o: u32| match page.object(o).map(|o| o.kind) {
        Some("Component") => page.members(o).into_iter().filter(is_pad).collect(),
        _ => vec![o],
    };
    let starts: BTreeSet<_> = starts.into_iter().flat_map(pads).collect();
    if reach == Reach::ComponentNets {
        let nets: BTreeSet<_> = starts.iter().filter_map(|&o| page.object(o)?.net).collect();
        let on_net = |o: &crate::Object| o.net.is_some_and(|n| nets.contains(&n));
        let all = page.objects.iter().enumerate();
        return all
            .filter(|(_, o)| on_net(o))
            .map(|(i, _)| i as u32)
            .collect();
    }

    let mut pieces = page.copper().to_vec();
    let is_whole = reach == Reach::Copper;
    pieces.retain(|p| is_whole || page.polygon_of(p.object).is_none());
    let kind = |piece: &Copper| page.objects[piece.object as usize].kind;
    let ends = |piece: &Copper| match kind(piece) {
        "Pad" => !is_whole,
        "Via" => reach == Reach::PhysicalOnLayer,
        _ => false,
    };
    let index = Index::new(&pieces);
    let mut of_object: HashMap<u32, Vec<usize>> = HashMap::new();
    for (at, piece) in pieces.iter().enumerate() {
        of_object.entry(piece.object).or_default().push(at);
    }
    let start = |o: &u32| of_object.get(o).into_iter().flatten().copied();
    let mut open: Vec<usize> = starts.iter().flat_map(start).collect();
    let mut seen: BTreeSet<usize> = open.iter().copied().collect();
    let mut found = BTreeSet::new();
    let mut close = Vec::new();
    while let Some(at) = open.pop() {
        let piece = &pieces[at];
        if !ends(piece) {
            found.insert(piece.object);
        }
        index.near(piece.bounds, TOUCH, &mut close);
        if reach == Reach::PhysicalWithPads && !ends(piece) {
            let near = close.iter().map(|&i| &pieces[i as usize]);
            let pads = near.filter(|p| ends(p) && p.net == piece.net && piece.touches(p));
            found.extend(pads.map(|p| p.object));
        }
        // The other pieces of a pad are joined by its hole.
        let own = of_object[&piece.object].iter().copied();
        let touching = close.iter().map(|&i| i as usize).filter(|&i| {
            let other = &pieces[i];
            other.net == piece.net && !ends(other) && piece.touches(other)
        });
        let next: Vec<_> = touching.chain(own).filter(|i| seen.insert(*i)).collect();
        open.extend(next);
    }
    found.into_iter().collect()
}
