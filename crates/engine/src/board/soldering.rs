//! A page for soldering a board by hand: both sides, and a list of what goes where. It is one HTML file that needs
//! nothing else, so it works without a network and on a telephone. It has the name of the board, and says nothing about
//! who made it.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use scene::{Shape, svg_paths, svg_point};

use super::Item;
use super::fabrication::{Output, OutputFile, Plotter};
use crate::bom::NOT_IN_BOM;
use crate::compile::natural;
use crate::{Variant, layers};

const PAGE: &str = include_str!("soldering.html");

/// A part to solder.
struct Part {
    object: u32,
    designator: String,
    is_bottom: bool,
    /// What it shares with others of its kind.
    comment: String,
    footprint: String,
}

/// Text that can be anywhere in a page. Names come from files, and could have anything in them.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

impl Plotter<'_> {
    pub fn soldering(&self, variant: Option<&Variant>) -> Output {
        let parts = self.parts_to_solder(variant);
        if parts.is_empty() {
            return Output {
                files: Vec::new(),
                warnings: vec!["No part has pads".to_owned()],
            };
        }
        let mut groups: BTreeMap<_, Vec<&Part>> = BTreeMap::new();
        for part in &parts {
            let key = (part.is_bottom, &part.comment, &part.footprint);
            groups.entry(key).or_default().push(part);
        }
        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_by_cached_key(|g| (g[0].is_bottom, natural(&g[0].designator)));
        let numbers = groups.iter().enumerate();
        let group_of: HashMap<u32, usize> = numbers
            .flat_map(|(i, group)| group.iter().map(move |p| (p.object, i)))
            .collect();

        let sides = [false, true].map(|b| self.side(b, &parts, &group_of));
        // Names come last, so that one that looks like a place in the page isn't taken for it.
        let name = &self.page.name;
        let title = plain(name.rsplit_once('.').map_or(name, |(name, _)| name));
        let mut contents = String::new();
        for piece in PAGE.split("{{") {
            let Some((name, rest)) = piece.split_once("}}") else {
                contents += piece;
                continue;
            };
            match name {
                "title" => contents += &title,
                "rows" => contents += &rows(&groups),
                _ => contents += &sides.concat(),
            }
            contents += rest;
        }
        Output {
            files: vec![OutputFile {
                ending: "_Soldering.html".to_owned(),
                contents,
            }],
            warnings: Vec::new(),
        }
    }

    /// Parts that have pads and are fitted, by their designators.
    fn parts_to_solder(&self, variant: Option<&Variant>) -> Vec<Part> {
        let mut parts = Vec::new();
        for (number, item) in (0u32..).zip(&self.board.items) {
            let Item::Component(i) = *item else { continue };
            let part = &self.board.parts.components[i];
            let name = &self.page.objects[number as usize].name;
            let is_left_out = variant.is_some_and(|v| v.leaves_out(name, part));
            if is_left_out
                || NOT_IN_BOM.contains(&part.component_kind)
                || self.middle_of(number).is_none()
            {
                continue;
            }
            parts.push(Part {
                object: number,
                designator: name.clone(),
                is_bottom: part.layer == layers::BOTTOM,
                comment: self.comment(i, name, variant),
                footprint: part.pattern.clone().unwrap_or_default(),
            });
        }
        parts.sort_by_cached_key(|p| natural(&p.designator));
        parts
    }

    /// One side of the board. The bottom is seen from below.
    fn side(&self, is_bottom: bool, parts: &[Part], group_of: &HashMap<u32, usize>) -> String {
        let (copper, print, title) = match is_bottom {
            false => (layers::TOP, layers::TOP_OVERLAY, "Top side"),
            true => (layers::BOTTOM, layers::BOTTOM_OVERLAY, "Bottom side"),
        };
        let on = |wanted: i32| {
            let layers = self.page.layers.iter().zip(&self.page.scene.layers);
            layers
                .filter(move |(info, _)| info.id == wanted)
                .flat_map(|(_, layer)| &layer.shapes)
        };
        // Pads by the part they belong to, and those of no part.
        let mut pads: BTreeMap<Option<u32>, [Vec<&Shape>; 2]> = BTreeMap::new();
        for shape in on(copper).chain(on(layers::MULTI)) {
            let Some(Item::Pad(i)) = self.board.items.get(shape.object as usize) else {
                continue;
            };
            let owner = self.page.object(shape.object).and_then(|o| o.owner);
            let owner = owner.filter(|o| group_of.contains_key(o));
            let designator = self.board.parts.pads[*i]
                .designator
                .as_deref()
                .unwrap_or_default();
            let is_first = matches!(designator, "1" | "A1");
            pads.entry(owner).or_default()[usize::from(is_first)].push(shape);
        }

        let mut out = String::new();
        let mut outline = String::new();
        for ring in self.page.edges() {
            for (i, point) in ring.iter().enumerate() {
                outline.push(if i == 0 { 'M' } else { 'L' });
                outline += &svg_point(point.map(|v| v as f32));
            }
            outline.push('Z');
        }
        let _ = write!(out, "<g class=\"b\"><path d=\"{outline}\"/></g>");
        let _ = write!(out, "<g class=\"s\">{}</g>", svg_paths(on(print)));
        if let Some([others, first]) = pads.get(&None) {
            let shapes = others.iter().chain(first).copied();
            let _ = write!(out, "<g class=\"p\">{}</g>", svg_paths(shapes));
        }
        for part in parts {
            let own = pads.get(&Some(part.object));
            if own.is_none() && part.is_bottom != is_bottom {
                continue;
            }
            let _ = write!(out, "<g class=\"p\" data-g=\"{}\">", group_of[&part.object]);
            // On the other side there are only the pads of parts that go through the board.
            if part.is_bottom == is_bottom {
                out += &self.frame(part, own);
            }
            if let Some([others, first]) = own {
                out += &svg_paths(others.iter().copied());
                if !first.is_empty() {
                    let _ = write!(
                        out,
                        "<g class=\"one\">{}</g>",
                        svg_paths(first.iter().copied())
                    );
                }
            }
            if part.is_bottom == is_bottom {
                out += &self.label(part, own);
            }
            out += "</g>";
        }
        let holes = on(layers::PAD_HOLES).chain(on(layers::VIA_HOLES));
        let _ = write!(out, "<g class=\"h\">{}</g>", svg_paths(holes));

        const MARGIN: f64 = 50.0;
        let [left, bottom, right, top] = self.page.board_bounds().unwrap_or_default();
        let (wide, high) = (right - left + 2.0 * MARGIN, top - bottom + 2.0 * MARGIN);
        let (x, y) = match is_bottom {
            false => (left - MARGIN, -top - MARGIN),
            true => (-right - MARGIN, -top - MARGIN),
        };
        let flip = if is_bottom { "scale(-1 1)" } else { "" };
        // A side without parts would only take room.
        let is_empty = parts.iter().all(|p| p.is_bottom != is_bottom)
            && pads.keys().all(|owner| owner.is_none());
        let class = if is_empty { " class=\"away\"" } else { "" };
        format!(
            "<div{class}><svg viewBox=\"{x:.0} {y:.0} {wide:.0} {high:.0}\"><g transform=\"{flip}\">{out}</g></svg>\
             <span>{title}</span></div>"
        )
    }

    /// The space of a part: its pads, and what is drawn of it.
    fn bounds(&self, part: &Part, pads: Option<&[Vec<&Shape>; 2]>) -> [f32; 4] {
        let zone = self.page.zones.iter().find(|z| z.object == part.object);
        let shapes = pads.into_iter().flatten().flatten().map(|s| s.bounds());
        let all = shapes.chain(zone.map(|z| z.bounds));
        all.reduce(scene::join).unwrap_or_default()
    }

    fn frame(&self, part: &Part, pads: Option<&[Vec<&Shape>; 2]>) -> String {
        let [left, bottom, right, top] = self.bounds(part, pads);
        format!(
            "<rect x=\"{left:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\"/>",
            -top,
            right - left,
            top - bottom
        )
    }

    /// Its designator, which shows while it is lit.
    fn label(&self, part: &Part, pads: Option<&[Vec<&Shape>; 2]>) -> String {
        let [left, bottom, right, top] = self.bounds(part, pads);
        const SMALL: f32 = 80.0;
        let room = (right - left).min(top - bottom);
        let size = (room * 0.6).clamp(30.0, 80.0);
        // Above small parts, whose pads it would hide.
        let y = if room < SMALL {
            -top - size * 0.6
        } else {
            -(bottom + top) / 2.0
        };
        let x = (left + right) / 2.0;
        // Letters are turned back on the bottom, which is drawn the other way around.
        let (x, flip) = match part.is_bottom {
            false => (x, ""),
            true => (-x, " transform=\"scale(-1 1)\""),
        };
        let text = plain(&part.designator);
        format!("<text x=\"{x:.1}\" y=\"{y:.1}\" font-size=\"{size:.0}\"{flip}>{text}</text>")
    }
}

fn rows(groups: &[Vec<&Part>]) -> String {
    let mut out = String::new();
    let mut side = None;
    for (i, group) in groups.iter().enumerate() {
        let first = group[0];
        if side != Some(first.is_bottom) {
            side = Some(first.is_bottom);
            let title = if first.is_bottom {
                "Bottom side"
            } else {
                "Top side"
            };
            let _ = write!(out, "<tr><th colspan=\"3\">{title}</th></tr>");
        }
        let names: Vec<_> = group.iter().map(|p| plain(&p.designator)).collect();
        let (count, comment) = (group.len(), plain(&first.comment));
        let _ = write!(
            out,
            "<tr data-g=\"{i}\" data-n=\"{count}\"><td><input type=\"checkbox\" aria-label=\"Placed\"></td>\
             <td><b>{comment}</b> {}<small>{}</small></td><td>{count}</td></tr>",
            names.join(", "),
            plain(&first.footprint)
        );
    }
    out
}
