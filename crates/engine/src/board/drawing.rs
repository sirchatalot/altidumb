//! What a drawing of a board has to know about it, for Draftsman documents.

use std::collections::BTreeMap;

use super::fabrication::{Plotter, TEXT};
use super::gerber::{Form, Mark};
use super::{Board, Item, layers, solid};
use crate::copper::{At, Outline};
use crate::draftsman::{
    Art, Contour, Drawn, Facts, Hole, MIL, Pad, Part, PartKind, Placement, Shape, StackRow, arc,
    around, placing,
};
use crate::pcb::{LayerKind, StackLayer};
use crate::{Page, Variant};

/// Turns positions on a board into those of a drawing.
#[derive(Clone, Copy)]
struct Frame {
    datum: At,
}

impl Frame {
    fn at(self, p: At) -> At {
        [0, 1].map(|i| (p[i] - self.datum[i]) / MIL)
    }

    fn all(self, points: &[At]) -> Vec<At> {
        points.iter().map(|p| self.at(*p)).collect()
    }

    fn shape(self, outline: &Outline) -> Shape {
        let width = 2.0 * outline.radius / MIL;
        let points = self.all(&outline.points);
        let mut shape = Shape::default();
        if let ([at], false) = (&points[..], outline.filled) {
            shape.boxes.push((*at, [width; 2], [1.0, 0.0], width / 2.0));
            return shape;
        }
        if !outline.filled {
            shape.lines.push(Contour { points, width });
            return shape;
        }
        if width > 0.0 {
            // An area with round corners: its middle, and a line all around.
            let mut ring = points.clone();
            ring.extend(points.first());
            shape.lines.push(Contour {
                points: ring,
                width,
            });
        }
        let holes = outline.holes.iter().map(|h| self.all(h));
        shape
            .areas
            .push(std::iter::once(points).chain(holes).collect());
        shape
    }

    fn drawn(self, mark: &Mark) -> Drawn {
        let (kind, shape) = match &mark.form {
            Form::Flash(_, outline) => ("Pad", self.shape(outline)),
            Form::Drawn(outline) if mark.function == TEXT => ("Text", self.shape(outline)),
            Form::Drawn(outline) if outline.filled => ("Region", self.shape(outline)),
            Form::Drawn(outline) => ("Track", self.shape(outline)),
            Form::Arc(center, radius, [from, to], width) => {
                let points = arc(self.at(*center), radius / MIL, *from, *to);
                let line = Contour {
                    points,
                    width: width / MIL,
                };
                (
                    "Arc",
                    Shape {
                        lines: vec![line],
                        ..Shape::default()
                    },
                )
            }
        };
        let (copper, gaps) = if mark.clear {
            (Vec::new(), vec![shape])
        } else {
            (vec![shape], Vec::new())
        };
        Drawn {
            kind: kind.to_owned(),
            in_component: mark.in_part,
            copper,
            gaps,
        }
    }
}

fn goal(kind: LayerKind) -> (&'static str, i64) {
    match kind {
        LayerKind::Signal => ("Signal", 0),
        LayerKind::Plane => ("InternalPlane", 0),
        LayerKind::Dielectric => ("Dielectric", 0),
        LayerKind::Core => ("Dielectric", 1),
        LayerKind::Prepreg => ("Dielectric", 2),
        LayerKind::SolderMask => ("SolderMask", 3),
        LayerKind::Overlay => ("Legend", 0),
        LayerKind::Paste => ("PasteMask", 0),
    }
}

/// The endings that Altium gives to Gerber files.
fn ending(layer: i32, name: &str) -> String {
    match layer {
        layers::TOP => "GTL".to_owned(),
        layers::BOTTOM => "GBL".to_owned(),
        2..=31 => format!("G{}", layer - 1),
        39..=54 => format!("GP{}", layer - 38),
        layers::TOP_OVERLAY => "GTO".to_owned(),
        layers::BOTTOM_OVERLAY => "GBO".to_owned(),
        layers::TOP_PASTE => "GTP".to_owned(),
        layers::BOTTOM_PASTE => "GBP".to_owned(),
        layers::TOP_SOLDER => "GTS".to_owned(),
        layers::BOTTOM_SOLDER => "GBS".to_owned(),
        _ if name.is_empty() => String::new(),
        57..=72 => format!("GM{}", layer - 56),
        _ => String::new(),
    }
}

fn stack_rows(stack: &[StackLayer]) -> Vec<StackRow> {
    /// What the numbers of insulating layers start from in drawings.
    const DIELECTRIC: i64 = 0x0201_0000;
    let (mut number, mut dielectrics) = (0, 0);
    let mut row = |layer: &StackLayer| {
        let known = layer
            .id
            .and_then(|id| layers::from_v7(id.into()))
            .unwrap_or(0);
        let id = if layer.kind.is_dielectric() {
            dielectrics += 1;
            DIELECTRIC + dielectrics
        } else {
            known.into()
        };
        let (goal, dielectric) = goal(layer.kind);
        if layer.kind.is_copper() {
            number += 1;
        }
        StackRow {
            id,
            name: layer.name.clone(),
            material: layer.material.clone().unwrap_or_default(),
            thickness: layer.thickness.unwrap_or(0.0) / MIL,
            goal: goal.to_owned(),
            dielectric,
            constant: layer.constant.unwrap_or(0.0),
            loss: layer.loss.unwrap_or(0.0),
            gerber: ending(known, &layer.name),
            number: if layer.kind.is_copper() { number } else { 0 },
            more: Vec::new(),
        }
    };
    stack.iter().map(&mut row).collect()
}

impl Board {
    pub(super) fn drawing(
        &self,
        page: &Page,
        stack: &[StackLayer],
        variant: Option<&Variant>,
    ) -> Facts {
        let frame = Frame { datum: page.datum };
        let plotter = Plotter { board: self, page };
        let rings: Vec<Vec<At>> = self.edges.iter().map(|ring| frame.all(ring)).collect();
        let outline = rings.first().cloned().unwrap_or_default();
        // The finish that protects the copper doesn't count, as in Altium's own numbers.
        let counts = |l: &&StackLayer| {
            l.kind.is_copper() || l.kind.is_dielectric() || l.kind == LayerKind::SolderMask
        };
        let thickness: f64 = stack
            .iter()
            .filter(counts)
            .filter_map(|l| l.thickness)
            .sum();
        let thickness = if thickness > 1.0 { thickness } else { 62.0 } / MIL;
        let mut facts = Facts {
            area: around(outline.iter().copied()).unwrap_or_default(),
            heights: [-thickness, 0.0],
            cutouts: rings.into_iter().skip(1).collect(),
            outline,
            thickness,
            stack: stack_rows(stack),
            holes: self.drilled(page, frame, stack),
            ..Facts::default()
        };
        self.place_parts(page, frame, &mut facts);
        for (number, item) in self.items.iter().enumerate() {
            let Item::Component(i) = *item else { continue };
            let name = &page.objects[number].name;
            if variant.is_some_and(|v| v.leaves_out(name, &self.parts.components[i])) {
                facts.left_out.insert(name.clone());
            }
        }
        for kind in &facts.kinds {
            for part in &kind.parts {
                let height = |v: f64| if part.is_bottom { -thickness - v } else { v };
                for v in [kind.top, kind.bottom].map(height) {
                    facts.heights = [facts.heights[0].min(v), facts.heights[1].max(v)];
                }
                let points = kind
                    .bodies
                    .iter()
                    .chain(&kind.assembly)
                    .flat_map(|c| &c.points);
                if let Some(space) = around(points.copied()) {
                    let [l, b, r, t] = placing(part).bounds(space);
                    let all = facts.area;
                    facts.area = [all[0].min(l), all[1].min(b), all[2].max(r), all[3].max(t)];
                }
            }
        }
        let mut pairs: Vec<[i64; 2]> = facts.holes.iter().map(|h| h.layer_ids).collect();
        pairs.sort_unstable();
        pairs.dedup();
        facts.pairs = pairs;
        // From the top of the board to its bottom, and then what has no place in it.
        let mut listed: Vec<_> = page.layers.iter().collect();
        let place = |id: i32| {
            facts
                .stack
                .iter()
                .position(|r| r.id == i64::from(id))
                .unwrap_or(usize::MAX)
        };
        listed.sort_by_key(|l| place(l.id));
        for layer in listed {
            let is_copper =
                (layers::TOP..=layers::BOTTOM).contains(&layer.id) || (39..=54).contains(&layer.id);
            let marks = match layer.id {
                39..=54 => plotter.plane(layer.id),
                layers::TOP..=layers::BOTTOM => plotter.copper(layer.id),
                id if layers::is_mask(id) || (35..=36).contains(&id) => {
                    let mut marks = plotter.drawn(id);
                    marks.extend(plotter.openings(id));
                    marks
                }
                33..=34 | 57..=72 => plotter.drawn(layer.id),
                id if id > layers::HIGH_MECHANICAL => plotter.drawn(id),
                _ => continue,
            };
            let row = facts.stack.iter().find(|r| r.id == i64::from(layer.id));
            let [r, g, b] = layer.color[..3] else {
                continue;
            };
            facts.art.push(Art {
                id: layer.id.into(),
                name: layer.name.clone(),
                color: [r, g, b, 255],
                thickness: row.map_or(0.0, |r| r.thickness),
                is_copper,
                things: marks.iter().map(|m| frame.drawn(m)).collect(),
            });
        }
        let sizes = around(facts.outline.iter().copied()).unwrap_or_default();
        let count = |is: fn(&Item) -> bool| self.items.iter().filter(|i| is(i)).count().to_string();
        let file = page.name.clone();
        let parameters = [
            ("Arc_Count", count(|i| matches!(i, Item::Arc(_)))),
            ("BoardHeight", (sizes[3] - sizes[1]).to_string()),
            ("BoardWidth", (sizes[2] - sizes[0]).to_string()),
            (
                "Component_Count",
                count(|i| matches!(i, Item::Component(_))),
            ),
            ("Fill_Count", count(|i| matches!(i, Item::Fill(_)))),
            ("Hole_Count", facts.holes.len().to_string()),
            ("Net_Count", page.nets.len().to_string()),
            ("Pad_Count", count(|i| matches!(i, Item::Pad(_)))),
            ("Pcb_File_Name_No_Path", file),
            ("Poly_Count", self.parts.polygons.len().to_string()),
            ("String_Count", count(|i| matches!(i, Item::Text(_)))),
            ("Track_Count", count(|i| matches!(i, Item::Track(_)))),
            (
                "VariantName",
                variant.map(|v| v.name.clone()).unwrap_or_default(),
            ),
            ("Via_Count", count(|i| matches!(i, Item::Via(_)))),
        ];
        facts.parameters = parameters.map(|(n, v)| (n.to_owned(), v)).to_vec();
        facts
    }

    fn drilled(&self, page: &Page, frame: Frame, stack: &[StackLayer]) -> Vec<Hole> {
        let depth: f64 = stack.iter().filter_map(|l| l.thickness).sum();
        let (solid, _) = solid::solid(self).stacked(stack);
        let holes = solid.holes.iter().map(|hole| {
            let at = frame.at(hole.at.map(f64::from));
            let size = hole.size.map(|v| f64::from(v) / MIL);
            let (sin, cos) = f64::from(hole.angle).sin_cos();
            let between = hole.between.unwrap_or([layers::TOP, layers::BOTTOM]);
            let object = &page.objects[hole.object as usize];
            let mut made = Hole {
                at,
                size: size[1],
                shape: Shape {
                    boxes: vec![(at, size, [cos, sin], f64::from(hole.corner) / MIL)],
                    ..Shape::default()
                },
                is_plated: hole.plated,
                layers: between.map(|l| self.info.name(l)),
                layer_ids: between.map(i64::from),
                length: (hole.to.unwrap_or(depth) - hole.from).max(0.0) / MIL,
                ..Hole::default()
            };
            let place = at.map(|v| (v * MIL * 1000.0).round() / 1000.0);
            match self.items[hole.object as usize] {
                Item::Pad(i) => {
                    let pad = &self.parts.pads[i];
                    let owner = object
                        .owner
                        .and_then(|o| page.object(o))
                        .map(|o| o.name.clone());
                    made.kind = match pad.hole_type {
                        altium::PadHoleType::Round => 0,
                        altium::PadHoleType::Square => 1,
                        altium::PadHoleType::Slot => 2,
                    };
                    made.degrees = pad.hole_rotation;
                    made.designator = pad.designator.clone().unwrap_or_default();
                    made.pad_shape = i64::from(pad.shape_top != altium::PadShape::Round);
                    let allowed = [pad.hole_positive_tolerance, pad.hole_negative_tolerance];
                    // Files have the largest number there is for a tolerance that nobody gave.
                    let allowed = allowed
                        .map(|t| Some(t.to_mils()).filter(|t| *t != 0.0 && t.abs() < 1000.0));
                    made.tolerance = allowed.map(|t| t.map(|t| t / MIL));
                    let name =
                        owner.map(|o| format!("{o}-")).unwrap_or_default() + &made.designator;
                    made.description =
                        format!("Pad {name}({}mil,{}mil) on Multi-Layer", place[0], place[1]);
                }
                _ => {
                    made.is_via = true;
                    let [from, to] = &made.layers;
                    made.description =
                        format!("Via ({}mil,{}mil) from {from} to {to}", place[0], place[1]);
                }
            }
            made
        });
        holes.collect()
    }

    /// Finds the kinds of components, and where there is one of each.
    fn place_parts(&self, page: &Page, frame: Frame, facts: &mut Facts) {
        // Everything of each component, by its object number.
        let mut members: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, object) in page.objects.iter().enumerate() {
            if let Some(owner) = object.owner {
                members.entry(owner).or_default().push(i);
            }
        }
        let bodies = solid::solid(self).bodies;
        let plotter = Plotter { board: self, page };
        let copper = super::all_copper(&self.parts, &self.items, &page.objects);
        let mut faces: BTreeMap<u32, &Outline> = BTreeMap::new();
        let mut bottom_faces: BTreeMap<u32, &Outline> = BTreeMap::new();
        for piece in &copper {
            if piece.layers & 1 != 0 {
                faces.entry(piece.object).or_insert(&piece.outline);
            }
            if piece.layers & (1 << 31) != 0 {
                bottom_faces.entry(piece.object).or_insert(&piece.outline);
            }
        }
        let assembly: Vec<i32> = page
            .layers
            .iter()
            .filter(|l| (57..=72).contains(&l.id) || l.id > layers::HIGH_MECHANICAL)
            .filter(|l| l.name.to_lowercase().contains("assembly"))
            .map(|l| l.id)
            .collect();
        for (number, item) in (0u32..).zip(&self.items) {
            let Item::Component(i) = *item else { continue };
            // Parts of other boards in an array have no place of their own here.
            if self.in_arrays.contains_key(&number) {
                continue;
            }
            let component = &self.parts.components[i];
            let name = page.objects[number as usize].name.clone();
            let mut part = Part {
                comment: plotter.comment(i, &name, None),
                designator: name,
                is_bottom: component.layer == layers::BOTTOM,
                at: frame.at([component.x.to_mils(), component.y.to_mils()]),
                degrees: component.rotation.rem_euclid(360.0),
                unique_id: component.unique_id.clone().unwrap_or_default(),
                reference: component.source_lib_reference.clone().unwrap_or_default(),
                ..Part::default()
            };
            let Some(back) = placing(&part).back() else {
                continue;
            };
            let pattern = component.pattern.clone().unwrap_or_default();
            let mut kind = PartKind {
                name: pattern,
                ..PartKind::default()
            };
            for &member in members.get(&number).into_iter().flatten() {
                let (layer, form) = match self.items[member] {
                    Item::Track(t) => {
                        let track = &self.parts.tracks[t];
                        let ends = [track.start, track.end].map(|p| [p.x.to_mils(), p.y.to_mils()]);
                        let line = Contour {
                            points: frame.all(&ends),
                            width: track.width.to_mils() / MIL,
                        };
                        (layers::of_object(track.layer, track.layer_v7), line)
                    }
                    Item::Arc(a) => {
                        let curve = &self.parts.arcs[a];
                        let center = frame.at([curve.center.x.to_mils(), curve.center.y.to_mils()]);
                        let radius = curve.radius.to_mils() / MIL;
                        let points = arc(center, radius, curve.start_angle, curve.end_angle);
                        let line = Contour {
                            points,
                            width: curve.width.to_mils() / MIL,
                        };
                        (layers::of_object(curve.layer, curve.layer_v7), line)
                    }
                    Item::Pad(p) => {
                        let faces = if part.is_bottom {
                            &bottom_faces
                        } else {
                            &faces
                        };
                        if let Some(outline) = faces.get(&(member as u32)) {
                            let pad = &self.parts.pads[p];
                            kind.pads.push(Pad {
                                name: pad.designator.clone().unwrap_or_default(),
                                is_smd: pad.layer != layers::MULTI,
                                at: back.apply(
                                    frame.at([pad.location.x.to_mils(), pad.location.y.to_mils()]),
                                ),
                                shape: moved(&frame.shape(outline), back),
                            });
                        }
                        continue;
                    }
                    _ => continue,
                };
                let form = placed(&form, back);
                if layer == layers::TOP_OVERLAY || layer == layers::BOTTOM_OVERLAY {
                    kind.silkscreen.push(form);
                } else if assembly.contains(&layer) {
                    kind.assembly.push(form);
                }
            }
            for body in bodies.iter().filter(|b| b.object == number) {
                let Some(ring) = body.shape.rings.first() else {
                    continue;
                };
                let ring: Vec<At> = ring
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| p.map(f64::from))
                    .collect();
                let ring = frame.all(&ring);
                let Some([l, b, r, t]) = around(ring.iter().copied()) else {
                    continue;
                };
                let (low, high) = (body.low / MIL, body.high / MIL);
                kind.top = kind.top.max(high);
                kind.bottom = kind.bottom.min(low);
                // From the side a body is as wide as its outline. Heights are from the side of the board that it is on,
                // and below zero at the bottom.
                let (low, high) = if part.is_bottom {
                    (-high, -low)
                } else {
                    (low, high)
                };
                let side = |from: f64, to: f64, middle: f64| {
                    let (from, to) = (from - middle, to - middle);
                    let points = vec![[from, low], [to, low], [to, high], [from, high]];
                    Contour { points, width: 0.0 }
                };
                part.sides[0].contours.push(side(l, r, part.at[0]));
                part.sides[1].contours.push(side(b, t, part.at[1]));
                kind.bodies.push(Contour {
                    points: ring.iter().map(|p| back.apply(*p)).collect(),
                    width: 0.0,
                });
            }
            tidy(&mut kind);
            let same = facts
                .kinds
                .iter_mut()
                .find(|k| k.name == kind.name && is_alike(k, &kind));
            match same {
                Some(known) => known.parts.push(part),
                None => {
                    let number = facts.kinds.iter().filter(|k| k.name == kind.name).count();
                    kind.id = if number == 0 {
                        kind.name.clone()
                    } else {
                        format!("{}_{number}", kind.name)
                    };
                    kind.parts.push(part);
                    facts.kinds.push(kind);
                }
            }
        }
    }
}

fn placed(contour: &Contour, place: Placement) -> Contour {
    Contour {
        points: contour.points.iter().map(|p| place.apply(*p)).collect(),
        width: contour.width,
    }
}

fn moved(shape: &Shape, place: Placement) -> Shape {
    let zero = place.apply([0.0; 2]);
    Shape {
        areas: shape
            .areas
            .iter()
            .map(|a| {
                a.iter()
                    .map(|ring| ring.iter().map(|p| place.apply(*p)).collect())
                    .collect()
            })
            .collect(),
        lines: shape.lines.iter().map(|l| placed(l, place)).collect(),
        boxes: shape
            .boxes
            .iter()
            .map(|(at, size, way, radius)| {
                let way = place.apply(*way);
                (
                    place.apply(*at),
                    *size,
                    [way[0] - zero[0], way[1] - zero[1]],
                    *radius,
                )
            })
            .collect(),
    }
}

/// Every number in a kind, in a fixed order.
fn numbers(kind: &mut PartKind) -> Vec<&mut f64> {
    let contours = kind
        .assembly
        .iter_mut()
        .chain(&mut kind.silkscreen)
        .chain(&mut kind.bodies);
    let mut found: Vec<&mut f64> = contours
        .flat_map(|c| c.points.iter_mut().flatten())
        .collect();
    for pad in &mut kind.pads {
        found.extend(&mut pad.at);
        found.extend(pad.shape.areas.iter_mut().flatten().flatten().flatten());
        found.extend(
            pad.shape
                .lines
                .iter_mut()
                .flat_map(|c| c.points.iter_mut().flatten()),
        );
        found.extend(
            pad.shape
                .boxes
                .iter_mut()
                .flat_map(|(at, size, way, _)| at.iter_mut().chain(size).chain(way)),
        );
    }
    found
}

/// Takes the dust of turning out of positions.
fn tidy(kind: &mut PartKind) {
    for number in numbers(kind) {
        *number = (*number * 1e6).round() / 1e6 + 0.0;
    }
}

/// Whether two components of one footprint look the same, apart from rounding.
fn is_alike(a: &PartKind, b: &PartKind) -> bool {
    /// More than what files round by, when something is turned.
    const CLOSE: f64 = 0.01;
    let (mut a, mut b) = (a.clone(), b.clone());
    let (a, b) = (numbers(&mut a), numbers(&mut b));
    a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| (**a - **b).abs() < CLOSE)
}
