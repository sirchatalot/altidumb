//! What manufacturers need: a plot of each layer, drill files, and where the parts go.

use std::collections::BTreeMap;
use std::fmt::Write;

use altium::pcb::Pad;
use altium::{Coord, CoordPoint, MaskExpansionMode, PadHoleType};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::float::simplify::SimplifyShape;

use super::drc::Check;
use super::gerber::{self, Form, Function, Mark};
use super::{Board, Item, Link};
use crate::copper::{At, Outline};
use crate::{Page, layers};

/// A file to write, by the end of its name.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputFile {
    /// What follows the name of the board, such as `_Copper_Signal_Top.gbr`.
    pub ending: String,
    pub contents: String,
}

/// Files for making a board, and what is missing from them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    pub files: Vec<OutputFile>,
    pub warnings: Vec<String>,
}

fn at(p: CoordPoint) -> At {
    [p.x.to_mils(), p.y.to_mils()]
}

fn grown(mut outline: Outline, by: f64) -> Option<Outline> {
    outline.radius += by;
    if outline.radius >= 0.0 {
        return Some(outline);
    }
    // Smaller than what is left when the corners are gone: move the sides inwards.
    let inset = -outline.radius;
    outline.radius = 0.0;
    let [a, b, c, d] = outline.points[..] else {
        return None;
    };
    let side = |from: At, to: At| {
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        (
            [(to[0] - from[0]) / length, (to[1] - from[1]) / length],
            length,
        )
    };
    let ((along, width), (up, height)) = (side(a, b), side(b, c));
    if width <= 2.0 * inset || height <= 2.0 * inset {
        return None;
    }
    let shift = |p: At, x: f64, y: f64| {
        [
            p[0] + inset * (along[0] * x + up[0] * y),
            p[1] + inset * (along[1] * x + up[1] * y),
        ]
    };
    outline.points = vec![
        shift(a, 1.0, 1.0),
        shift(b, -1.0, 1.0),
        shift(c, -1.0, -1.0),
        shift(d, 1.0, -1.0),
    ];
    Some(outline)
}

pub(super) struct Plotter<'a> {
    pub board: &'a Board,
    pub page: &'a Page,
    pub check: Check<'a>,
}

impl Plotter<'_> {
    pub fn gerbers(&self) -> Output {
        let mut output = Output::default();
        let copper = self.board.info.copper();
        let count = copper.len();
        for (i, &layer) in copper.iter().enumerate() {
            let (name, place) = match i {
                0 => ("Top".to_owned(), "Top"),
                i if i + 1 == count => ("Bot".to_owned(), "Bot"),
                i => (i.to_string(), "Inr"),
            };
            let function = format!("Copper,L{},{place}", i + 1);
            let marks = self.copper(layer);
            self.plot(
                &mut output,
                format!("Copper_Signal_{name}"),
                &function,
                false,
                &marks,
            );
        }
        if self.board.info.planes().next().is_some() {
            let text = "Internal planes are not plotted yet, so these files are not complete";
            output.warnings.push(text.to_owned());
        }
        let sides = [
            (layers::TOP_SOLDER, "Soldermask_Top", "Soldermask,Top", true),
            (
                layers::BOTTOM_SOLDER,
                "Soldermask_Bot",
                "Soldermask,Bot",
                true,
            ),
            (layers::TOP_PASTE, "Pastemask_Top", "Paste,Top", false),
            (layers::BOTTOM_PASTE, "Pastemask_Bot", "Paste,Bot", false),
            (layers::TOP_OVERLAY, "Legend_Top", "Legend,Top", false),
            (layers::BOTTOM_OVERLAY, "Legend_Bot", "Legend,Bot", false),
        ];
        for (layer, name, function, is_negative) in sides {
            let mut marks = self.drawn(layer);
            if layers::is_mask(layer) {
                marks.extend(self.openings(layer));
            }
            self.plot(&mut output, name.to_owned(), function, is_negative, &marks);
        }
        let profile = self.board.edges.iter().map(|ring| {
            let mut points = ring.clone();
            points.extend(ring.first());
            mark(Form::Drawn(Outline::line(points, 2.0)), "Profile")
        });
        let profile: Vec<_> = profile.collect();
        if profile.is_empty() {
            output.warnings.push("The board has no shape".to_owned());
        }
        self.plot(
            &mut output,
            "Profile".to_owned(),
            "Profile,NP",
            false,
            &profile,
        );
        for layer in &self.page.layers {
            let number = match layer.id {
                id @ 57..=72 => id - 56,
                id if id > layers::HIGH_MECHANICAL => id - layers::HIGH_MECHANICAL,
                _ => continue,
            };
            let marks = self.drawn(layer.id);
            if !marks.is_empty() {
                let function = format!("Other,Mechanical {number}");
                self.plot(
                    &mut output,
                    format!("Mechanical_{number}"),
                    &function,
                    false,
                    &marks,
                );
            }
        }
        output
    }

    fn plot(
        &self,
        output: &mut Output,
        name: String,
        file: &str,
        is_negative: bool,
        marks: &[Mark],
    ) {
        let function = Function { file, is_negative };
        output.files.push(OutputFile {
            ending: format!("_{name}.gbr"),
            contents: gerber::write(marks, &function, self.page.datum),
        });
    }

    /// All copper of a layer: areas first, so that pads are plotted on top of them.
    fn copper(&self, layer: i32) -> Vec<Mark> {
        let bit = 1u32 << (layer - layers::TOP);
        let pieces = super::all_copper(&self.board.parts, &self.board.items, &self.page.objects);
        let mut marks: Vec<_> = self
            .drawn(layer)
            .into_iter()
            .filter(|m| m.function == TEXT)
            .collect();
        let mut flashes = Vec::new();
        for piece in pieces.into_iter().filter(|p| p.layers & bit != 0) {
            let net = self
                .page
                .net_name(piece.object)
                .unwrap_or_default()
                .to_owned();
            let plain = |form, function| Mark {
                net: net.clone(),
                ..mark(form, function)
            };
            match self.board.items[piece.object as usize] {
                Item::Pad(i) => {
                    let pad = &self.board.parts.pads[i];
                    let function = match pad.layer {
                        layers::MULTI => "ComponentPad",
                        _ => "SMDPad,CuDef",
                    };
                    let middle = piece.outline.middle();
                    flashes.push(plain(Form::Flash(middle, piece.outline), function));
                }
                Item::Via(_) => {
                    let middle = piece.outline.middle();
                    flashes.push(plain(Form::Flash(middle, piece.outline), "ViaPad"));
                }
                Item::Arc(i) => marks.push(plain(self.arc(i), "Conductor")),
                _ => marks.push(plain(Form::Drawn(piece.outline), "Conductor")),
            }
        }
        marks.extend(flashes);
        marks
    }

    fn arc(&self, i: usize) -> Form {
        let arc = &self.board.parts.arcs[i];
        let angles = [arc.start_angle, arc.end_angle];
        Form::Arc(
            at(arc.center),
            arc.radius.to_mils(),
            angles,
            arc.width.to_mils(),
        )
    }

    /// What was drawn on a layer, besides pads and vias.
    fn drawn(&self, layer: i32) -> Vec<Mark> {
        let parts = &self.board.parts;
        let mut marks = Vec::new();
        for item in &self.board.items {
            match *item {
                Item::Track(i) => {
                    let track = &parts.tracks[i];
                    if layers::of_object(track.layer, track.layer_v7) == layer {
                        let ends = vec![at(track.start), at(track.end)];
                        let line = Outline::line(ends, track.width.to_mils());
                        marks.push(mark(Form::Drawn(line), ""));
                    }
                }
                Item::Arc(i) => {
                    let arc = &parts.arcs[i];
                    if layers::of_object(arc.layer, arc.layer_v7) == layer {
                        marks.push(mark(self.arc(i), ""));
                    }
                }
                Item::Fill(i) if parts.fills[i].layer == layer => {
                    let fill = &parts.fills[i];
                    let ([ax, ay], [bx, by]) = (at(fill.corner1), at(fill.corner2));
                    let middle = [(ax + bx) / 2.0, (ay + by) / 2.0];
                    let size = [(bx - ax).abs(), (by - ay).abs()];
                    let area = Outline::rounded(middle, size, fill.rotation, 0.0);
                    marks.push(mark(Form::Drawn(area), ""));
                }
                Item::Region(i) => {
                    let region = &parts.regions[i];
                    let v7 = region.additional_parameters.as_ref();
                    let v7 = v7.and_then(|p| p.get("V7_LAYER"));
                    let own = v7.map_or(region.layer, |n| layers::by_name(n, region.layer));
                    let is_solid = region.kind == altium::pcb::RegionKind::Copper;
                    if own == layer && is_solid && !region.is_board_cutout {
                        let ring = |points: &[CoordPoint]| points.iter().map(|p| at(*p)).collect();
                        let holes = region.holes.iter().map(|h| ring(h)).collect();
                        let area = Outline::area(ring(&region.outline), holes);
                        marks.push(mark(Form::Drawn(area), ""));
                    }
                }
                _ => {}
            }
        }
        // Inverted texts clear their letters, which must not reach what else is there.
        let mut texts = self.texts(layer);
        texts.extend(marks);
        texts
    }

    /// Texts as they are drawn.
    fn texts(&self, layer: i32) -> Vec<Mark> {
        let shapes = self.page.scene.layers.iter().filter(|l| l.id == layer);
        let mut marks: Vec<Mark> = Vec::new();
        let mut letters: Vec<(bool, Vec<Vec<At>>)> = Vec::new();
        let mut current = None;
        let flush = |letters: &mut Vec<(bool, Vec<Vec<At>>)>, marks: &mut Vec<Mark>| {
            for (clear, triangles) in letters.drain(..) {
                for mut area in triangles.simplify_shape(FillRule::NonZero) {
                    let holes = area.split_off(1);
                    let outline = Outline::area(area.pop().unwrap_or_default(), holes);
                    marks.push(Mark {
                        clear,
                        ..mark(Form::Drawn(outline), TEXT)
                    });
                }
            }
        };
        for shape in shapes.flat_map(|l| &l.shapes) {
            let item = self.board.items.get(shape.object as usize);
            if !matches!(item, Some(Item::Text(_))) {
                continue;
            }
            if current != Some(shape.object) {
                flush(&mut letters, &mut marks);
                current = Some(shape.object);
            }
            let clear = shape.color[..3] == [0, 0, 0];
            let place = |p: &[f32; 2]| p.map(f64::from);
            if let Some(triangle) = shape.as_triangle() {
                let mut ring: Vec<At> = triangle.iter().map(place).collect();
                let [a, b, c] = ring[..] else { continue };
                if (b[0] - a[0]) * (c[1] - a[1]) < (b[1] - a[1]) * (c[0] - a[0]) {
                    ring.reverse();
                }
                match letters.last_mut() {
                    Some((is_clear, triangles)) if *is_clear == clear => triangles.push(ring),
                    _ => letters.push((clear, vec![ring])),
                }
            } else if let Some((from, to, width)) = shape.as_line() {
                let line = Outline::line(vec![place(&from), place(&to)], width.into());
                marks.push(Mark {
                    clear,
                    ..mark(Form::Drawn(line), TEXT)
                });
            }
        }
        flush(&mut letters, &mut marks);
        marks
    }

    /// Openings in a solder or paste mask for pads and vias.
    fn openings(&self, layer: i32) -> Vec<Mark> {
        let is_solder = matches!(layer, layers::TOP_SOLDER | layers::BOTTOM_SOLDER);
        let is_top = matches!(layer, layers::TOP_SOLDER | layers::TOP_PASTE);
        let side = if is_top { layers::TOP } else { layers::BOTTOM };
        let bit = 1u32 << (side - layers::TOP);
        let kind = if is_solder {
            "SolderMaskExpansion"
        } else {
            "PasteMaskExpansion"
        };
        let pieces = super::all_copper(&self.board.parts, &self.board.items, &self.page.objects);
        let mut marks = Vec::new();
        for piece in pieces.into_iter().filter(|p| p.layers & bit != 0) {
            let subject = || self.check.describe(piece.object);
            let rule = |key: &str| {
                self.check
                    .rule_of(kind, &subject())
                    .map(|r| (r.length(key), r.flag(key)))
            };
            let by_rule = || {
                rule("EXPANSION")
                    .and_then(|(length, _)| length)
                    .unwrap_or(0.0)
            };
            let is_tented = |own: bool| {
                let key = if is_top {
                    "ISTENTINGTOP"
                } else {
                    "ISTENTINGBOTTOM"
                };
                own || rule(key).is_some_and(|(_, on)| on)
            };
            let by = match self.board.items[piece.object as usize] {
                Item::Pad(i) => {
                    let Some(by) =
                        self.pad_opening(&self.board.parts.pads[i], is_solder, is_top, by_rule)
                    else {
                        continue;
                    };
                    by
                }
                Item::Via(i) if is_solder => {
                    let via = &self.board.parts.vias[i];
                    let own = if is_top {
                        via.is_tenting_top
                    } else {
                        via.is_tenting_bottom
                    };
                    if via.solder_mask_expansion_manual {
                        if own || via.is_tented {
                            continue;
                        }
                        via.solder_mask_expansion.to_mils()
                    } else if is_tented(own || via.is_tented) {
                        continue;
                    } else {
                        by_rule()
                    }
                }
                // The shape of a pad that has one of its own.
                Item::Region(i) => {
                    let region = &self.board.parts.regions[i];
                    let fields = region.additional_parameters.as_ref();
                    let pad = fields.and_then(|p| p.get("PADINDEX")?.trim().parse::<usize>().ok());
                    let pad = pad.and_then(|n| self.board.parts.pads.get(n.checked_sub(1)?));
                    let is_poured = Link::of(region).polygon.is_some();
                    let by = pad
                        .filter(|_| !is_poured)
                        .and_then(|pad| self.pad_opening(pad, is_solder, is_top, by_rule));
                    let Some(by) = by else { continue };
                    by
                }
                _ => continue,
            };
            let Some(outline) = grown(piece.outline, by) else {
                continue;
            };
            let form = match outline.holes.is_empty() && outline.points.len() <= 8 {
                true => Form::Flash(outline.middle(), outline),
                false => Form::Drawn(outline),
            };
            marks.push(mark(form, ""));
        }
        marks
    }

    /// How far an opening reaches past its pad. `None` if there is none.
    fn pad_opening(
        &self,
        pad: &Pad,
        is_solder: bool,
        is_top: bool,
        by_rule: impl Fn() -> f64,
    ) -> Option<f64> {
        let (mode, own) = if is_solder {
            let covered = if is_top {
                pad.is_tenting_top
            } else {
                pad.is_tenting_bottom
            };
            if covered {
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
            _ => by_rule(),
        })
    }

    /// Drill files: one for plated holes through the board, one for those that aren't plated, and one
    /// for each other pair of layers that vias join.
    pub fn drills(&self) -> Output {
        let copper = self.board.info.copper();
        let place = |layer: i32| copper.iter().position(|l| *l == layer).map_or(0, |i| i + 1);
        let through = (1, copper.len());
        let mut groups: BTreeMap<(bool, usize, usize), Vec<Hole>> = BTreeMap::new();
        for item in &self.board.items {
            match *item {
                Item::Via(i) => {
                    let via = &self.board.parts.vias[i];
                    let (from, to) = (place(via.start_layer), place(via.end_layer));
                    let span = if from == 0 || to == 0 {
                        through
                    } else {
                        (from.min(to), from.max(to))
                    };
                    let hole = Hole::round(at(via.location), via.hole_size.to_mils());
                    groups
                        .entry((!via.is_plated, span.0, span.1))
                        .or_default()
                        .push(hole);
                }
                Item::Pad(i) if self.board.parts.pads[i].hole_size.to_raw() > 0 => {
                    let pad = &self.board.parts.pads[i];
                    let size = pad.hole_size.to_mils();
                    let middle = at(pad.location);
                    let mut hole = Hole::round(middle, size);
                    let long = Coord::from_raw(pad.hole_slot_length).to_mils();
                    if pad.hole_type == PadHoleType::Slot && long > size {
                        let angle = (pad.rotation + pad.hole_rotation).to_radians();
                        let (sin, cos) = angle.sin_cos();
                        let half = (long - size) / 2.0;
                        hole.from = [middle[0] - half * cos, middle[1] - half * sin];
                        hole.to = [middle[0] + half * cos, middle[1] + half * sin];
                    }
                    let key = (!pad.is_plated, through.0, through.1);
                    groups.entry(key).or_default().push(hole);
                }
                _ => {}
            }
        }
        let mut output = Output::default();
        let square = self.board.parts.pads.iter();
        let square =
            square.filter(|p| p.hole_type == PadHoleType::Square && p.hole_size.to_raw() > 0);
        if square.count() > 0 {
            output
                .warnings
                .push("Square holes are drilled round".to_owned());
        }
        for ((is_bare, from, to), holes) in groups {
            let kind = if is_bare { "NPTH" } else { "PTH" };
            let is_through = (from, to) == through;
            let ending = if is_through {
                format!("_{kind}_Drill.drl")
            } else {
                format!("_{kind}_Drill_{from}_{to}.drl")
            };
            let plating = if is_bare { "NonPlated" } else { "Plated" };
            let depth = match (is_through, is_bare) {
                (true, true) => "NPTH",
                (true, false) => "PTH",
                (false, _) if from == 1 || to == copper.len() => "Blind",
                (false, _) => "Buried",
            };
            let function = format!("{plating},{from},{to},{depth}");
            output.files.push(OutputFile {
                ending,
                contents: self.excellon(&holes, &function),
            });
        }
        output
    }

    fn excellon(&self, holes: &[Hole], function: &str) -> String {
        let mm = |mils: f64| format!("{:.4}", mils * 0.0254);
        let mut tools: BTreeMap<String, Vec<&Hole>> = BTreeMap::new();
        for hole in holes {
            // With leading zeros, so that they are in order of size.
            tools
                .entry(format!("{:08.4}", hole.size * 0.0254))
                .or_default()
                .push(hole);
        }
        let mut text = format!(
            "M48\n; GenerationSoftware,Altidumb,{}\n; #@! TF.FileFunction,{function}\n\
             FMAT,2\nMETRIC,TZ\n",
            env!("CARGO_PKG_VERSION")
        );
        for (i, size) in tools.keys().enumerate() {
            let size = size.trim_start_matches('0');
            let zero = if size.starts_with('.') { "0" } else { "" };
            let _ = writeln!(text, "T{:02}C{zero}{size}", i + 1);
        }
        text += "%\nG90\nG05\n";
        let datum = self.page.datum;
        let place = |p: At| format!("X{}Y{}", mm(p[0] - datum[0]), mm(p[1] - datum[1]));
        for (i, holes) in tools.values().enumerate() {
            let _ = writeln!(text, "T{:02}", i + 1);
            for hole in holes {
                if hole.from == hole.to {
                    let _ = writeln!(text, "{}", place(hole.from));
                } else {
                    let _ = writeln!(text, "{}G85{}", place(hole.from), place(hole.to));
                }
            }
        }
        text + "M30\n"
    }

    /// Where the parts go, as a table with commas.
    pub fn positions(&self) -> Output {
        let quoted = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
        let head = [
            "Designator",
            "Comment",
            "Layer",
            "Footprint",
            "Center-X(mm)",
            "Center-Y(mm)",
            "Rotation",
            "Description",
        ];
        let mut rows = Vec::new();
        for (number, item) in self.board.items.iter().enumerate() {
            let Item::Component(i) = *item else { continue };
            let part = &self.board.parts.components[i];
            let datum = self.page.datum;
            let middle = self
                .middle_of(number as u32)
                .unwrap_or([part.x.to_mils(), part.y.to_mils()]);
            let [x, y] = [0, 1].map(|axis| format!("{:.4}", (middle[axis] - datum[axis]) * 0.0254));
            let is_bottom = part.layer == layers::BOTTOM;
            let comment = self
                .comment_of(i)
                .or(part.comment.clone())
                .unwrap_or_default();
            rows.push([
                self.page.objects[number].name.clone(),
                comment,
                if is_bottom { "BottomLayer" } else { "TopLayer" }.to_owned(),
                part.pattern.clone().unwrap_or_default(),
                x,
                y,
                format!("{}", part.rotation.rem_euclid(360.0)),
                part.source_description.clone().unwrap_or_default(),
            ]);
        }
        rows.sort_by_key(|row| crate::compile::natural(&row[0]));
        let mut text = head.map(quoted).join(",") + "\r\n";
        for row in rows {
            text += &(row.each_ref().map(|v| quoted(v)).join(",") + "\r\n");
        }
        Output {
            files: vec![OutputFile {
                ending: "_Pick_Place.csv".to_owned(),
                contents: text,
            }],
            warnings: Vec::new(),
        }
    }

    /// The middle of a part's pads.
    fn middle_of(&self, component: u32) -> Option<At> {
        let pads = self.board.items.iter().zip(&self.page.objects);
        let own = pads.filter(|(_, o)| o.owner == Some(component));
        let places = own.filter_map(|(item, _)| match *item {
            Item::Pad(i) => Some(at(self.board.parts.pads[i].location)),
            _ => None,
        });
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut any = false;
        let [left, bottom, right, top] = places.fold(start, |b, p| {
            any = true;
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        });
        any.then_some([(left + right) / 2.0, (bottom + top) / 2.0])
    }

    fn comment_of(&self, component: usize) -> Option<String> {
        let texts = self.board.parts.texts.iter();
        let mut own = texts.filter(|t| t.is_comment && t.component_index == component as i32);
        own.next().map(|t| t.text.clone())
    }
}

/// Marks texts, so that copper layers can leave out what they get from elsewhere.
const TEXT: &str = "Other,Text";

fn mark(form: Form, function: &'static str) -> Mark {
    Mark {
        form,
        function,
        net: String::new(),
        clear: false,
    }
}

/// A hole, or a slot from one point to another.
struct Hole {
    from: At,
    to: At,
    size: f64,
}

impl Hole {
    fn round(at: At, size: f64) -> Self {
        Self {
            from: at,
            to: at,
            size,
        }
    }
}
