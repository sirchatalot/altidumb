//! What manufacturers need: a plot of each layer, drill files, and where the parts go.

use std::collections::BTreeMap;
use std::fmt::Write;

use altium::{Coord, CoordPoint, PadHoleType};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::float::simplify::SimplifyShape;

use super::drc::Check;
use super::gerber::{self, Form, Function, Mark};
use super::{Board, Item};
use crate::copper::{At, Outline};
use crate::{Page, Variant, layers};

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

pub(super) struct Plotter<'a> {
    pub board: &'a Board,
    pub page: &'a Page,
}

impl Plotter<'_> {
    pub fn gerbers(&self) -> Output {
        let mut output = Output::default();
        let copper = super::planes::copper_layers(self.board);
        let count = copper.len();
        for (i, &layer) in copper.iter().enumerate() {
            // Signal layers and planes are counted by themselves in names, and together in what the
            // files say about themselves.
            let is_plane = (39..=54).contains(&layer);
            let same = copper[..i]
                .iter()
                .filter(|l| (39..=54).contains(*l) == is_plane);
            let (name, place) = match i {
                0 => ("Top".to_owned(), "Top"),
                i if i + 1 == count => ("Bot".to_owned(), "Bot"),
                _ if is_plane => ((same.count() + 1).to_string(), "Inr"),
                _ => (same.count().to_string(), "Inr"),
            };
            let function = format!("Copper,L{},{place}", i + 1);
            let (kind, marks) = match is_plane {
                true => ("Plane", self.plane(layer)),
                false => ("Signal", self.copper(layer)),
            };
            self.plot(
                &mut output,
                format!("Copper_{kind}_{name}"),
                &function,
                false,
                &marks,
            );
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

    /// The copper of an internal plane. It is plotted as it is, not as what is missing from it, and
    /// the file says so.
    pub(super) fn plane(&self, layer: i32) -> Vec<Mark> {
        let parts = self.board.planes.iter().filter(|p| p.layer == layer);
        let mark_of = |part: &super::planes::Part, area: &super::pour::Area| {
            let net = part.net.and_then(|n| self.page.nets.get(n as usize));
            let outline = Outline::area(area[0].clone(), area[1..].to_vec());
            Mark {
                net: net.map(|n| n.name.clone()).unwrap_or_default(),
                ..mark(Form::Drawn(outline), "Conductor")
            }
        };
        let marks = parts.flat_map(|part| part.copper.iter().map(move |a| (part, a)));
        marks.map(|(part, area)| mark_of(part, area)).collect()
    }

    /// All copper of a layer: areas first, so that pads are plotted on top of them.
    pub(super) fn copper(&self, layer: i32) -> Vec<Mark> {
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
                in_part: self.in_part(piece.object),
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

    fn in_part(&self, object: u32) -> bool {
        let object = self.page.objects.get(object as usize);
        object.is_some_and(|o| o.owner.is_some())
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
    pub(super) fn drawn(&self, layer: i32) -> Vec<Mark> {
        let parts = &self.board.parts;
        let mut marks: Vec<Mark> = Vec::new();
        for (object, item) in (0..).zip(&self.board.items) {
            let known = marks.len();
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
            for made in &mut marks[known..] {
                made.in_part = self.in_part(object);
            }
        }
        // Inverted texts clear their letters, which must not reach what else is there.
        let mut texts = self.texts(layer);
        texts.extend(marks);
        texts
    }

    /// Texts and dimensions as they are drawn.
    fn texts(&self, layer: i32) -> Vec<Mark> {
        let shapes = self.page.scene.layers.iter().filter(|l| l.id == layer);
        let mut marks: Vec<Mark> = Vec::new();
        let mut letters: Vec<(bool, Vec<Vec<At>>)> = Vec::new();
        let mut current = None;
        let flush =
            |letters: &mut Vec<(bool, Vec<Vec<At>>)>, marks: &mut Vec<Mark>, text: Option<u32>| {
                let in_part = text.is_some_and(|t| self.in_part(t));
                for (clear, triangles) in letters.drain(..) {
                    for mut area in triangles.simplify_shape(FillRule::NonZero) {
                        let holes = area.split_off(1);
                        let outline = Outline::area(area.pop().unwrap_or_default(), holes);
                        marks.push(Mark {
                            clear,
                            in_part,
                            ..mark(Form::Drawn(outline), TEXT)
                        });
                    }
                }
            };
        for shape in shapes.flat_map(|l| &l.shapes) {
            let item = self.board.items.get(shape.object as usize);
            if !matches!(item, Some(Item::Text(_) | Item::Dimension(_))) {
                continue;
            }
            if current != Some(shape.object) {
                flush(&mut letters, &mut marks, current);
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
                    in_part: self.in_part(shape.object),
                    ..mark(Form::Drawn(line), TEXT)
                });
            }
        }
        flush(&mut letters, &mut marks, current);
        marks
    }

    /// Openings in a solder or paste mask for pads and vias.
    pub(super) fn openings(&self, layer: i32) -> Vec<Mark> {
        let pieces = super::all_copper(&self.board.parts, &self.board.items, &self.page.objects);
        let mut check = Check::new(self.board, self.page);
        let openings = check.openings(&pieces, layer).into_iter();
        let openings = openings.map(|(object, outline)| {
            let form = match outline.holes.is_empty() && outline.points.len() <= 8 {
                true => Form::Flash(outline.middle(), outline),
                false => Form::Drawn(outline),
            };
            Mark {
                in_part: self.in_part(object),
                ..mark(form, "")
            }
        });
        openings.collect()
    }

    /// Drill files: one for plated holes through the board, one for those that aren't plated, and one
    /// for each other pair of layers that vias join.
    pub fn drills(&self) -> Output {
        let copper = super::planes::copper_layers(self.board);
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
            crate::VERSION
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
    pub fn positions(&self, variant: Option<&Variant>) -> Output {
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
            let name = self.page.objects[number].name.clone();
            if variant.is_some_and(|v| v.leaves_out(&name, part)) {
                continue;
            }
            let varied = |key: &str| variant?.parameter(&name, key).map(str::to_owned);
            let comment = self.comment(i, &name, variant);
            let datum = self.page.datum;
            let middle = self
                .middle_of(number as u32)
                .unwrap_or([part.x.to_mils(), part.y.to_mils()]);
            let [x, y] = [0, 1].map(|axis| format!("{:.4}", (middle[axis] - datum[axis]) * 0.0254));
            let is_bottom = part.layer == layers::BOTTOM;
            rows.push([
                name.clone(),
                comment,
                if is_bottom { "BottomLayer" } else { "TopLayer" }.to_owned(),
                part.pattern.clone().unwrap_or_default(),
                x,
                y,
                format!("{}", part.rotation.rem_euclid(360.0)),
                varied("Description")
                    .or(part.source_description.clone())
                    .unwrap_or_default(),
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
    pub(super) fn middle_of(&self, component: u32) -> Option<At> {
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

    /// What a part says about itself, such as its value.
    pub(super) fn comment(&self, i: usize, name: &str, variant: Option<&Variant>) -> String {
        let varied = variant.and_then(|v| v.parameter(name, "Comment"));
        varied
            .map(str::to_owned)
            .or(self.comment_of(i))
            .or(self.board.parts.components[i].comment.clone())
            .unwrap_or_default()
    }

    fn comment_of(&self, component: usize) -> Option<String> {
        let texts = self.board.parts.texts.iter();
        let mut own = texts.filter(|t| t.is_comment && t.component_index == component as i32);
        own.next().map(|t| t.text.clone())
    }
}

/// Marks texts, so that copper layers can leave out what they get from elsewhere.
pub(super) const TEXT: &str = "Other,Text";

fn mark(form: Form, function: &'static str) -> Mark {
    Mark {
        form,
        function,
        net: String::new(),
        clear: false,
        in_part: false,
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
