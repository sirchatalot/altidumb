//! Checks what is printed on a board: openings in the solder mask, and the silkscreen. The openings are
//! also what Gerber files have.

use std::collections::BTreeMap;

use altium::pcb::{Pad, RegionKind};
use altium::render::text::is_reliable;
use altium::{CoordPoint, MaskExpansionMode, PcbTextKind};

use super::drc::{Check, SLACK, mil};
use super::{Item, Link, arc_line, place};
use crate::check::Mark;
use crate::copper::{At, Copper, Index, Outline};
use crate::layers;

/// Makes a shape larger on all sides, or smaller. `None` if nothing is left. Rectangles keep their
/// sharp corners, as in Altium.
fn grown(mut outline: Outline, by: f64) -> Option<Outline> {
    let is_sharp = outline.radius == 0.0 && outline.holes.is_empty();
    if outline.radius + by >= 0.0 && !(is_sharp && outline.filled && outline.points.len() == 4) {
        outline.radius += by;
        return Some(outline);
    }
    // Move the sides, by what is left when the corners are gone.
    let by = by + outline.radius;
    outline.radius = 0.0;
    let [a, b, c, d] = outline.points[..] else {
        return None;
    };
    let side = |from: At, to: At| {
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        let along = [(to[0] - from[0]) / length, (to[1] - from[1]) / length];
        (along, length)
    };
    let ((along, width), (up, height)) = (side(a, b), side(b, c));
    if width <= -2.0 * by || height <= -2.0 * by {
        return None;
    }
    let shift = |p: At, x: f64, y: f64| {
        [
            p[0] + by * (along[0] * x + up[0] * y),
            p[1] + by * (along[1] * x + up[1] * y),
        ]
    };
    outline.points = vec![
        shift(a, -1.0, -1.0),
        shift(b, 1.0, -1.0),
        shift(c, 1.0, 1.0),
        shift(d, -1.0, 1.0),
    ];
    Some(outline)
}

impl Check<'_> {
    /// Openings in a solder or paste mask for pads and vias, by their objects.
    pub fn openings(&mut self, pieces: &[Copper], layer: i32) -> Vec<(u32, Outline)> {
        let is_solder = matches!(layer, layers::TOP_SOLDER | layers::BOTTOM_SOLDER);
        let is_top = matches!(layer, layers::TOP_SOLDER | layers::TOP_PASTE);
        let side = if is_top { layers::TOP } else { layers::BOTTOM };
        let bit = 1u32 << (side - layers::TOP);
        let kind = if is_solder {
            "SolderMaskExpansion"
        } else {
            "PasteMaskExpansion"
        };
        let parts = &self.board.parts;
        let mut openings = Vec::new();
        for piece in pieces.iter().filter(|p| p.layers & bit != 0) {
            let item = &self.board.items[piece.object as usize];
            // The shape of a pad that has one of its own.
            let pad = match *item {
                Item::Pad(i) => Some(&parts.pads[i]),
                Item::Region(i) if Link::of(&parts.regions[i]).polygon.is_none() => {
                    let fields = parts.regions[i].additional_parameters.as_ref();
                    let number =
                        fields.and_then(|p| p.get("PADINDEX")?.trim().parse::<usize>().ok());
                    number.and_then(|n| parts.pads.get(n.checked_sub(1)?))
                }
                _ => None,
            };
            let rule = self.rule_for(kind, piece.object);
            let by_rule = rule.and_then(|r| r.length("EXPANSION")).unwrap_or(0.0);
            let by = match (item, pad) {
                (_, Some(pad)) => pad_opening(pad, is_solder, is_top, by_rule),
                (Item::Via(i), _) if is_solder => {
                    let via = &parts.vias[*i];
                    let (own, key) = if is_top {
                        (via.is_tenting_top, "ISTENTINGTOP")
                    } else {
                        (via.is_tenting_bottom, "ISTENTINGBOTTOM")
                    };
                    let is_manual = via.solder_mask_expansion_manual;
                    let by_rule_too = !is_manual && rule.is_some_and(|r| r.flag(key));
                    match (own || via.is_tented || by_rule_too, is_manual) {
                        (true, _) => None,
                        (false, true) => Some(via.solder_mask_expansion.to_mils()),
                        (false, false) => Some(by_rule),
                    }
                }
                _ => None,
            };
            let outline = by.and_then(|by| grown(piece.outline.clone(), by));
            openings.extend(outline.map(|o| (piece.object, o)));
        }
        openings
    }

    /// Tracks, arcs, fills and regions on a layer without copper, by their objects.
    pub fn drawn(&self, layer: i32) -> Vec<(u32, Outline)> {
        let parts = &self.board.parts;
        let mut found = Vec::new();
        for (object, item) in self.board.items.iter().enumerate() {
            if self.page.objects[object].record.is_none() {
                continue;
            }
            let (own, outline) = match *item {
                Item::Track(i) => {
                    let track = &parts.tracks[i];
                    let ends = vec![place(track.start), place(track.end)];
                    let own = layers::of_object(track.layer, track.layer_v7);
                    (own, Outline::line(ends, track.width.to_mils()))
                }
                Item::Arc(i) => {
                    let arc = &parts.arcs[i];
                    let own = layers::of_object(arc.layer, arc.layer_v7);
                    (own, Outline::line(arc_line(arc), arc.width.to_mils()))
                }
                Item::Fill(i) => {
                    let fill = &parts.fills[i];
                    let ([ax, ay], [bx, by]) = (place(fill.corner1), place(fill.corner2));
                    let middle = [(ax + bx) / 2.0, (ay + by) / 2.0];
                    let size = [(bx - ax).abs(), (by - ay).abs()];
                    (
                        fill.layer,
                        Outline::rounded(middle, size, fill.rotation, 0.0),
                    )
                }
                Item::Region(i) => {
                    let region = &parts.regions[i];
                    if region.kind != RegionKind::Copper || region.is_board_cutout {
                        continue;
                    }
                    let fields = region.additional_parameters.as_ref();
                    let name = fields.and_then(|p| p.get("V7_LAYER"));
                    let own = name.map_or(region.layer, |n| layers::by_name(n, region.layer));
                    let ring = |points: &[CoordPoint]| points.iter().map(|p| place(*p)).collect();
                    let holes = region.holes.iter().map(|h| ring(h)).collect();
                    (own, Outline::area(ring(&region.outline), holes))
                }
                _ => continue,
            };
            if own == layer {
                found.push((object as u32, outline));
            }
        }
        found
    }

    /// The strokes and letters of texts on a layer, by their objects.
    pub fn letters(&self, layer: i32) -> Vec<(u32, Outline)> {
        let shapes = self.page.scene.layers.iter().filter(|l| l.id == layer);
        let shapes = shapes.flat_map(|l| &l.shapes).filter(|shape| {
            let object = shape.object as usize;
            let is_own = |o: &crate::Object| o.record.is_some();
            let Some(&Item::Text(i)) = self.board.items.get(object) else {
                return false;
            };
            // Without its font, a text is drawn with another one, and nobody knows how large it really is.
            let text = &self.board.parts.texts[i];
            let font = text
                .font_name
                .as_deref()
                .unwrap_or("Arial")
                .trim_matches('"');
            let is_known = text.text_kind != PcbTextKind::TrueType || is_reliable(font);
            is_known && self.page.objects.get(object).is_some_and(is_own)
        });
        let at = |p: [f32; 2]| p.map(f64::from);
        let outline = |shape: &scene::Shape| match shape.as_triangle() {
            Some(corners) => Some(Outline::area(corners.map(at).to_vec(), Vec::new())),
            None => {
                let (from, to, width) = shape.as_line()?;
                Some(Outline::line(vec![at(from), at(to)], width.into()))
            }
        };
        shapes
            .filter_map(|s| Some((s.object, outline(s)?)))
            .collect()
    }

    fn mask_artwork(&self, layer: i32) -> Vec<(u32, Outline)> {
        let mut drawn = self.drawn(layer);
        for own in self.page.scene.layers.iter().filter(|l| l.id == layer) {
            drawn.extend(super::outlines::lettering(
                &own.shapes,
                &self.board.items,
                &self.page.objects,
            ));
        }
        drawn
    }

    /// Checks that the mask between two openings isn't too thin.
    pub fn slivers(&mut self, pieces: &[Copper]) {
        const KIND: &str = "MinimumSolderMaskSliver";
        let limit = self.largest(KIND, "MINSOLDERMASKWIDTH");
        if limit <= 0.0 || !self.is_on(KIND) {
            return;
        }
        // Both sides, by the pair of objects.
        let mut found: BTreeMap<(u32, u32), [Option<Near>; 2]> = BTreeMap::new();
        for (side, layer) in [layers::TOP_SOLDER, layers::BOTTOM_SOLDER]
            .into_iter()
            .enumerate()
        {
            let mut openings = self.openings(pieces, layer);
            openings.extend(self.mask_artwork(layer));
            let openings = flat(openings);
            for (pair, near) in nearest_pairs(&openings, None, limit) {
                // Where openings touch, there is no mask between them.
                if near.distance > SLACK {
                    found.entry(pair).or_default()[side] = Some(near);
                }
            }
        }
        for ((a, b), sides) in found {
            let rule = self.rule_between(KIND, a, b);
            let Some(wanted) = rule.and_then(|r| r.length("MINSOLDERMASKWIDTH")) else {
                continue;
            };
            let sides = sides.map(|s| s.filter(|near| near.distance < wanted - SLACK));
            let Some(first) = sides.iter().flatten().next() else {
                continue;
            };
            let texts = ["Top Solder", "Bottom Solder"].iter().zip(&sides);
            let texts = texts.filter_map(|(name, side)| {
                let size = mil(side.as_ref()?.distance);
                Some(format!("[{name}] Mask Sliver [{size}]"))
            });
            let least = sides.iter().flatten().map(|s| s.distance);
            let text = format!(
                "Minimum Solder Mask Sliver Constraint: ({} < {}) Between {} And {} {}",
                mil(least.fold(f64::MAX, f64::min)),
                mil(wanted),
                self.name(a),
                self.name(b),
                texts.collect::<Vec<_>>().join(" / ")
            );
            let layer = match sides[0] {
                Some(_) => layers::TOP_SOLDER,
                None => layers::BOTTOM_SOLDER,
            };
            let mark = first.mark(layer, wanted);
            self.add(KIND, text, vec![a, b], Some(mark));
        }
    }

    /// Checks that the silkscreen stays away from pads or openings, and texts from the rest of it.
    pub fn silkscreen(&mut self, pieces: &[Copper]) {
        const TO_MASK: &str = "SilkToSolderMaskClearance";
        const TO_SILK: &str = "SilkToSilkClearance";
        let reach = |check: &Self, kind, field| match check.is_on(kind) {
            true => check.largest(kind, field),
            false => 0.0,
        };
        let to_mask = reach(self, TO_MASK, "MINSILKSCREENTOMASKGAP");
        let to_silk = reach(self, TO_SILK, "SILKTOSILKCLEARANCE");
        if to_mask <= 0.0 && to_silk <= 0.0 {
            return;
        }
        for (overlay, mask) in [
            (layers::TOP_OVERLAY, layers::TOP_SOLDER),
            (layers::BOTTOM_OVERLAY, layers::BOTTOM_SOLDER),
        ] {
            let texts = flat(self.letters(overlay));
            let mut all = flat(self.drawn(overlay));
            all.extend(texts.iter().cloned());
            if to_silk > 0.0 {
                for ((a, b), near) in nearest_pairs(&texts, Some(&all), to_silk) {
                    let rule = self.rule_between(TO_SILK, a, b);
                    let wanted = rule.and_then(|r| r.length("SILKTOSILKCLEARANCE"));
                    let Some(wanted) = wanted.filter(|w| near.distance < w - SLACK) else {
                        continue;
                    };
                    let text = format!(
                        "Silk To Silk Clearance Constraint: ({} < {}) Between {} And {} \
                         Silk Text to Silk Clearance [{0}]",
                        mil(near.distance),
                        mil(wanted),
                        self.name(a),
                        self.name(b)
                    );
                    let mark = near.mark(overlay, wanted);
                    self.add(TO_SILK, text, vec![a, b], Some(mark));
                }
            }
            if to_mask > 0.0 {
                let mut openings = self.openings(pieces, mask);
                openings.extend(self.mask_artwork(mask));
                let openings = flat(openings);
                let exposed = self
                    .board
                    .design
                    .rules
                    .iter()
                    .any(|r| r.kind == TO_MASK && r.flag("CLEARANCETOEXPOSEDCOPPER"));
                let bare = if exposed && !all.is_empty() {
                    let side = if mask == layers::TOP_SOLDER {
                        1
                    } else {
                        1 << 31
                    };
                    exposed_copper(&all, &openings, pieces, side, to_mask)
                } else {
                    Vec::new()
                };
                for (goals, is_bare) in [(bare, true), (openings, false)] {
                    for ((a, b), near) in nearest_pairs(&all, Some(&goals), to_mask) {
                        let rule = self.rule_between(TO_MASK, a, b);
                        let rule = rule.filter(|r| r.flag("CLEARANCETOEXPOSEDCOPPER") == is_bare);
                        let wanted = rule.and_then(|r| r.length("MINSILKSCREENTOMASKGAP"));
                        let Some(wanted) = wanted.filter(|w| near.distance < w - SLACK) else {
                            continue;
                        };
                        let text = format!(
                            "Silk To Solder Mask Clearance Constraint: ({} < {}) Between {} And {} \
                             [{}] to [{}] clearance [{0}]",
                            mil(near.distance),
                            mil(wanted),
                            self.name(a),
                            self.name(b),
                            self.layer_name(overlay),
                            self.layer_name(mask),
                        );
                        let mark = near.mark(overlay, wanted);
                        self.add(TO_MASK, text, vec![a, b], Some(mark));
                    }
                }
            }
        }
    }
}

/// Only the intersection with a mask opening is exposed. A track or pour
/// can run a long way under the mask beyond that opening.
fn exposed_copper(
    silk: &[Copper],
    openings: &[Copper],
    pieces: &[Copper],
    side: u32,
    reach: f64,
) -> Vec<Copper> {
    use super::pour;
    use i_overlay::core::overlay_rule::OverlayRule;
    let areas = |outline: &Outline| {
        let mut rings = Vec::new();
        pour::grown(outline, 0.0, SLACK / 2.0, &mut rings);
        pour::merged(&rings)
    };
    let printed = Index::new(silk);
    let index = Index::new(pieces);
    let mut near = Vec::new();
    let mut bare = Vec::new();
    for opening in openings {
        printed.near(opening.bounds, reach, &mut near);
        if !near
            .iter()
            .any(|&i| opening.distance(&silk[i as usize], reach).is_some())
        {
            continue;
        }
        let mask = std::cell::OnceCell::new();
        index.near(opening.bounds, 0., &mut near);
        for &i in &near {
            let piece = &pieces[i as usize];
            if piece.layers & side == 0 {
                continue;
            }
            let copper = &piece.outline;
            if piece.object == opening.object {
                // Openings generated by pad and via expansion are concentric.
                let smaller = if area(piece.bounds) <= area(opening.bounds) {
                    copper
                } else {
                    &opening.outline
                };
                bare.push((piece.object, smaller.clone()));
                continue;
            }
            if copper.distance(&opening.outline, SLACK) > SLACK {
                continue;
            }
            let aperture = mask.get_or_init(|| areas(&opening.outline));
            for mut region in pour::combined(aperture, &areas(copper), OverlayRule::Intersect) {
                let holes = region.split_off(1);
                bare.push((piece.object, Outline::area(region.remove(0), holes)));
            }
        }
    }
    flat(bare)
}

fn area([left, bottom, right, top]: [f64; 4]) -> f64 {
    (right - left) * (top - bottom)
}

/// Shapes that are all on one layer.
fn flat(shapes: Vec<(u32, Outline)>) -> Vec<Copper> {
    let shapes = shapes.into_iter();
    shapes
        .map(|(object, outline)| Copper::new(object, None, 1, outline, Vec::new()))
        .collect()
}

/// How close two objects are, and where.
#[derive(Debug, Clone, Copy)]
struct Near {
    distance: f64,
    from: At,
    to: At,
}

impl Near {
    fn mark(&self, layer: i32, wanted: f64) -> Mark {
        Mark {
            from: self.from,
            to: self.to,
            layer,
            limit: Some((wanted, false)),
        }
    }
}

/// The pairs of objects within `limit` of each other, one from each list, or both from the first.
/// Objects can have several shapes, the nearest of which count.
fn nearest_pairs(
    ones: &[Copper],
    others: Option<&[Copper]>,
    limit: f64,
) -> BTreeMap<(u32, u32), Near> {
    let others = others.unwrap_or(ones);
    let index = Index::new(others);
    let mut best: BTreeMap<(u32, u32), (f64, usize, usize)> = BTreeMap::new();
    let mut close = Vec::new();
    for (i, one) in ones.iter().enumerate() {
        index.near(one.bounds, limit, &mut close);
        for &j in &close {
            let other = &others[j as usize];
            if one.object == other.object {
                continue;
            }
            let Some(distance) = one.distance(other, limit) else {
                continue;
            };
            let pair = (one.object.min(other.object), one.object.max(other.object));
            let found = (distance, i, j as usize);
            best.entry(pair)
                .and_modify(|b| *b = if distance < b.0 { found } else { *b })
                .or_insert(found);
        }
    }
    let place = |(distance, i, j): (f64, usize, usize)| {
        let (from, to) = ones[i].outline.nearest_points(&others[j].outline);
        Near { distance, from, to }
    };
    best.into_iter().map(|(pair, b)| (pair, place(b))).collect()
}

/// How far an opening reaches past its pad. `None` if there is none.
fn pad_opening(pad: &Pad, is_solder: bool, is_top: bool, by_rule: f64) -> Option<f64> {
    let (mode, own) = if is_solder {
        let is_covered = if is_top {
            pad.is_tenting_top
        } else {
            pad.is_tenting_bottom
        };
        if is_covered {
            return None;
        }
        (pad.solder_mask_expansion_mode, pad.solder_mask_expansion)
    } else {
        // Paste is only for pads that parts sit on.
        if pad.layer == layers::MULTI {
            return None;
        }
        (pad.paste_mask_expansion_mode, pad.paste_mask_expansion)
    };
    Some(match mode {
        MaskExpansionMode::Manual => own.to_mils(),
        _ => by_rule,
    })
}
