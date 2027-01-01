//! Checks the distance to the edge of the board, and what single parts are allowed: the height of
//! components, the length of nets, and polygons without copper.

use std::collections::BTreeMap;

use super::drc::{Check, SLACK, mil};
use super::rules::Subject;
use super::{Item, SPLIT_PLANE, polygon_name};
use crate::check::Mark;
use crate::copper::{At, Copper, Outline};
use crate::layers;

const EDGE: &str = "BoardOutlineClearance";
/// Copper that is poured along a curve is made of straight pieces, which come this much closer in the samples.
/// Altium doesn't report that.
const POUR_SLACK: f64 = 0.25;
/// The edge itself is made of straight pieces where it is round.
const EDGE_SLACK: f64 = 0.05;

impl Check<'_> {
    /// Copper and silkscreen that are too close to the edge of the board or of a cutout, or across it.
    pub fn board_edge(&mut self, pieces: &[Copper]) {
        let rules = self.board.design.rules.iter();
        let reach = rules.filter(|r| r.kind == EDGE);
        let reach = reach.map(|r| r.largest_clearance()).reduce(f64::max);
        let Some(reach) = reach.filter(|_| self.is_on(EDGE)) else {
            return;
        };
        // The outline comes first, and then the cutouts, which are regions, in the order of the file.
        let regions = &self.board.parts.regions;
        let is_cutout = |item: &Item| match *item {
            Item::Region(i) => regions[i].is_board_cutout && regions[i].outline.len() > 2,
            _ => false,
        };
        let items = self.board.items.iter().enumerate();
        let cutouts = items.filter(|(_, item)| is_cutout(item));
        let cutouts = cutouts.map(|(object, _)| Some(object as u32));
        let edges: Vec<_> = std::iter::once(None)
            .chain(cutouts)
            .zip(&self.board.edges)
            .map(|(cutout, ring)| {
                let points = ring.iter().chain(ring.first()).copied().collect();
                let edge = Outline::line(points, 0.0);
                let edge = Copper::new(0, None, u32::MAX, edge, Vec::new());
                (cutout, edge)
            })
            .collect();
        let pads: Vec<_> = pieces
            .iter()
            .filter(|p| matches!(self.board.items.get(p.object as usize), Some(Item::Pad(_))))
            .collect();
        // Poured copper reaches into pads of its net. How close those may be is a matter of the pad.
        let is_in_pad = |piece: &Copper, at: At| {
            let own = pads
                .iter()
                .filter(|p| p.net == piece.net && p.layers & piece.layers != 0);
            let dot = Outline::line(vec![at], 0.0);
            piece.net.is_some()
                && own
                    .into_iter()
                    .any(|p| p.outline.distance(&dot, 1.0) <= 0.0)
        };
        let copper = pieces.iter().filter(|p| {
            // Planes keep their own distance. What is in the boards of a panel was checked there.
            let object = self.page.objects.get(p.object as usize);
            object.is_some_and(|o| o.record.is_some())
        });
        let mut shapes: Vec<_> = copper.cloned().collect();
        for layer in [layers::TOP_OVERLAY, layers::BOTTOM_OVERLAY] {
            let drawn = [self.drawn(layer), self.letters(layer)]
                .concat()
                .into_iter();
            shapes.extend(
                drawn.map(|(object, o)| Copper::new(object, None, u32::MAX, o, Vec::new())),
            );
        }
        // The nearest place for each object.
        let mut found: BTreeMap<u32, (f64, f64, Option<u32>, Mark)> = BTreeMap::new();
        for piece in &shapes {
            let (object, outline) = (piece.object, &piece.outline);
            let is_poured = self.page.polygon_of(object).is_some();
            for (cutout, edge) in &edges {
                // An entire pad or via may lie in the waste, far from the nearest edge.
                let gap = piece.distance(edge, reach);
                let off_board = gap.is_none_or(|distance| distance > SLACK)
                    && matches!(
                        self.board.items[object as usize],
                        Item::Pad(_) | Item::Via(_)
                    )
                    && edge.outline.points.len() >= 4
                    && crate::copper::inside(&edge.outline.points, outline.middle())
                        == cutout.is_some();
                let mut distance = if off_board {
                    0.0
                } else if let Some(distance) = gap {
                    distance
                } else {
                    continue;
                };
                let edge = &edge.outline;
                if found.get(&object).is_some_and(|f| f.0 <= distance) {
                    continue;
                }
                let subject = self.describe(object);
                let wanted = self.edge_clearance(&subject, cutout.is_some());
                let slack = if is_poured { POUR_SLACK } else { EDGE_SLACK };
                let Some(wanted) = wanted.filter(|w| off_board || distance < w - slack) else {
                    continue;
                };
                let mut ends = outline.nearest_points(edge);
                if is_poured && is_in_pad(piece, ends.0) {
                    // Somewhere else it may be too close by itself.
                    let sides = edge
                        .points
                        .windows(2)
                        .map(|s| Outline::line(s.to_vec(), 0.0));
                    let near =
                        sides.map(|s| (outline.distance(&s, reach), outline.nearest_points(&s)));
                    let near =
                        near.filter(|(d, at)| *d < wanted - slack && !is_in_pad(piece, at.0));
                    let Some(nearest) = near.min_by(|a, b| a.0.total_cmp(&b.0)) else {
                        continue;
                    };
                    (distance, ends) = nearest;
                }
                let mark = Mark {
                    from: ends.0,
                    to: ends.1,
                    layer: self.layer_of(object),
                    limit: Some((wanted, false)),
                };
                found.insert(object, (distance, wanted, *cutout, mark));
            }
        }
        for (object, (distance, wanted, cutout, mark)) in found {
            // In Altium's words, which have a place for cutouts.
            let (edge, what) = match cutout {
                Some(_) => ("Cutout Edge", "Board Cutout"),
                None => ("Outline Edge", "Board Edge"),
            };
            let distance = match distance <= 0.0 {
                true => "Collision".to_owned(),
                false => mil(distance),
            };
            let text = format!(
                "Board Outline Clearance({edge}): ({distance} < {}) Between {what} And {}",
                mil(wanted),
                self.name(object)
            );
            let objects = std::iter::once(object).chain(cutout).collect();
            self.add(EDGE, text, objects, Some(mark));
        }
    }

    /// Where to show something that is about a single object.
    fn layer_of(&self, object: u32) -> i32 {
        let parts = &self.board.parts;
        match self.board.items[object as usize] {
            Item::Track(i) => parts.tracks[i].layer,
            Item::Arc(i) => parts.arcs[i].layer,
            Item::Pad(i) => parts.pads[i].layer,
            Item::Fill(i) => parts.fills[i].layer,
            Item::Region(i) => parts.regions[i].layer,
            Item::Text(i) => parts.texts[i].layer,
            _ => layers::MULTI,
        }
    }

    /// Components that are higher or lower than they may be: their 3D bodies, or else the height that their
    /// footprint says.
    pub fn heights(&mut self) {
        const KIND: &str = "Height";
        if !self.is_on(KIND) {
            return;
        }
        let parts = &self.board.parts;
        let mut heights: BTreeMap<u32, f64> = BTreeMap::new();
        for (object, item) in self.board.items.iter().enumerate() {
            let Item::Body(i) = *item else { continue };
            if let Some(owner) = self.page.objects[object].owner {
                let own = heights.entry(owner).or_insert(0.0);
                *own = own.max(parts.bodies[i].overall_height.to_mils());
            }
        }
        for (object, item) in self.board.items.iter().enumerate() {
            let &Item::Component(i) = item else { continue };
            let object = object as u32;
            if self.page.objects[object as usize].record.is_none() {
                continue;
            }
            let own = parts.components[i].height.to_mils();
            let height = heights.get(&object).copied().unwrap_or(own);
            let rule = self.rule_for(KIND, object);
            let limit = |key| rule.and_then(|r| r.length(key));
            let (least, most) = (limit("MINHEIGHT"), limit("MAXHEIGHT"));
            let wrong = match (least, most) {
                (_, Some(most)) if height > most + SLACK => {
                    format!("{} > {}", mil(height), mil(most))
                }
                (Some(least), _) if height < least - SLACK => {
                    format!("{} < {}", mil(height), mil(least))
                }
                _ => continue,
            };
            let text = format!("Height Constraint: ({wrong}) {}", self.name(object));
            self.add(KIND, text, vec![object], None);
        }
    }

    /// Nets that are longer or shorter than they may be. Those without any track aren't routed yet.
    pub fn lengths(&mut self, pieces: &[Copper]) {
        const KIND: &str = "Length";
        let mut rules = self.board.design.rules.iter();
        if !self.is_on(KIND) || !rules.any(|r| r.kind == KIND) {
            return;
        }
        for (net, measure) in self.measured(pieces) {
            let name = &self.page.nets[net as usize].name;
            let subject = self.subject_of(name, layers::TOP);
            let rule = self.rule_of(KIND, &subject);
            let limit = |key| rule.and_then(|r| r.length(key));
            let length = measure.length;
            let wrong = match (limit("MINLIMIT"), limit("MAXLIMIT")) {
                (_, Some(most)) if length > most + SLACK => {
                    format!("{} > {}", mil(length), mil(most))
                }
                (Some(least), _) if length < least - SLACK => {
                    format!("{} < {}", mil(length), mil(least))
                }
                _ => continue,
            };
            let text = format!("Length Constraint: ({wrong}) Net {name}");
            let is_track = |o: &u32| {
                self.board
                    .items
                    .get(*o as usize)
                    .is_some_and(|item| matches!(item, Item::Track(_) | Item::Arc(_)))
            };
            let own = self.page.nets[net as usize].objects.iter().copied();
            self.add(KIND, text, own.filter(is_track).collect(), None);
        }
    }

    /// Polygons that are shelved, or were never poured.
    pub fn unpoured(&mut self) {
        const KIND: &str = "UnpouredPolygon";
        if !self.is_on(KIND) {
            return;
        }
        let objects = self.board.items.iter().enumerate();
        let objects: BTreeMap<usize, u32> = objects
            .filter_map(|(object, item)| match *item {
                Item::Polygon(i) => Some((i, object as u32)),
                _ => None,
            })
            .collect();
        let own = self.board.own_polygons;
        for (i, polygon) in self.board.parts.polygons.iter().enumerate().take(own) {
            // Those with copper have no object of their own.
            let object = objects.get(&i).copied();
            if polygon.polygon_type == SPLIT_PLANE || !polygon.is_hidden && object.is_none() {
                continue;
            }
            let net = polygon.net.as_deref();
            let net = net.and_then(|n| self.page.nets.get(n.trim().parse::<usize>().ok()?));
            let name = polygon_name(polygon).unwrap_or_default();
            let subject = Subject {
                kind: "Polygon",
                net: net.map(|n| n.name.clone()).unwrap_or_default(),
                layer: self.layer_name(polygon.layer),
                poured: true,
                polygon: name.clone(),
                ..Subject::default()
            };
            let (what, allowed) = match polygon.is_hidden {
                true => ("Shelved", "ALLOWSHELVED"),
                false => ("Not Poured", "ALLOWUNPOURED"),
            };
            // Older rules don't mention shelved polygons, and Altium's older lists don't have them.
            let rule = self.rule_of(KIND, &subject);
            let is_fine =
                |r: &super::rules::Rule| r.flag(allowed) || polygon.is_hidden && !r.has(allowed);
            if rule.is_none_or(is_fine) {
                continue;
            }
            let text = format!(
                "Modified Polygon: Polygon {what} ({name}) on {}",
                self.layer_name(polygon.layer)
            );
            self.add(KIND, text, object.into_iter().collect(), None);
        }
    }
}
