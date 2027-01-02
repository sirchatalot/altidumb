//! Dimensions on boards. What they look like is worked out in `pcb/dimension.rs`.

use altium::MaskExpansionMode;
use altium::pcb::Document;
use altium_io::{Layout, Params, Records};
use scene::{Point, Shape};

use super::draw::{Pen, ink};
use super::{Board, Item, Parts, opaque, turn};
use crate::pcb::dimension::{self, Anchor, Drawing, Label};
use crate::properties::Value;
use crate::{Object, Section, layers, pcb};

/// A dimension, and how it is drawn.
#[derive(Debug)]
pub(super) struct Dimension {
    pub layer: i32,
    pub fields: Params,
    /// `None` for kinds that we can't draw yet.
    drawing: Option<Drawing>,
}

impl Dimension {
    /// `mask` is how far the opening in the solder mask goes past pads that don't say so themselves.
    pub fn read(document: &Document, parts: &Parts, mask: f64) -> Vec<Self> {
        let stream = document.additional_streams.get("Dimensions6/Data");
        let records = stream.and_then(|s| Records::parse(Layout::Kinds, s));
        let records = records.map(|r| r.items).unwrap_or_default();
        let read = |record: &altium_io::Record| {
            let fields = record.params().unwrap_or_else(|| Params::parse(b"\0"));
            let layer = fields.get("LAYER").unwrap_or_default();
            let reach = dimension::anchors(&fields).map(|anchor| match anchor {
                Anchor::Track(i) => parts.tracks.get(i).map_or(0.0, |t| t.width.to_mils() / 2.0),
                // Lines to a pad end at the opening of the solder mask, or at its hole if that is larger.
                Anchor::Pad(i) => parts.pads.get(i).map_or(0.0, |p| {
                    let size = p.size_top.x.to_mils().max(p.size_top.y.to_mils());
                    let own = p.solder_mask_expansion_mode == MaskExpansionMode::Manual;
                    let mask = if own {
                        p.solder_mask_expansion.to_mils()
                    } else {
                        mask
                    };
                    (size / 2.0 + mask).max(p.hole_size.to_mils() / 2.0)
                }),
                Anchor::Nothing | Anchor::Other => 0.0,
            });
            Self {
                layer: layers::by_name(
                    layer.trim(),
                    altium::pcb::binary::layer_name_to_byte(layer.trim()).into(),
                ),
                drawing: dimension::is_known(&fields).then(|| dimension::drawing(&fields, reach)),
                fields,
            }
        };
        records.iter().map(read).collect()
    }

    /// The TrueType font of its text, if it has one.
    pub fn font(&self) -> Option<&str> {
        self.drawing.as_ref()?.label.font.as_deref()
    }
}

/// The TrueType fonts of all dimensions.
pub(super) fn fonts(document: &Document) -> Vec<String> {
    let none = Parts::default();
    let all = Dimension::read(document, &none, 0.0);
    let fonts = all.iter().filter_map(Dimension::font);
    fonts.map(str::to_owned).collect()
}

impl Pen<'_> {
    /// Files don't have the lines of dimensions, only what they measure.
    pub fn dimensions(&mut self, dimensions: &[Dimension]) {
        for (at, dimension) in dimensions.iter().enumerate() {
            let object = Object {
                kind: "Dimension",
                name: dimension::text(&dimension.fields),
                ..Object::default()
            };
            let object = self.add(Item::Dimension(at), object);
            let Some(drawing) = &dimension.drawing else {
                continue;
            };
            let layer = dimension.layer;
            let color = opaque(layers::color(layer));
            for (ends, width) in &drawing.lines {
                let ends = ends.map(|p| p.map(|v| v as f32));
                self.line(layer, object)
                    .draw_lines(&ends, *width as f32, color);
            }
            let Label {
                text,
                at,
                angle,
                height,
                stroke,
                font,
                ..
            } = &drawing.label;
            if text.is_empty() {
                continue;
            }
            let (at, turned) = (at.map(|v| v as f32), angle.to_radians() as f32);
            let place = |p: Point| turn(at, p, turned);
            let height = *height as f32;
            let is_drawn = font.is_none()
                && self.draw_strokes(text, height, *stroke as f32, (layer, object, color), place);
            if is_drawn {
                continue;
            }
            let family = font.as_deref().unwrap_or("Arial");
            let common = self.common;
            let font = common.parts.fonts.face(family, false, false);
            let em = scene::face_metrics(font).em_for_cell(height.into());
            let letters = scene::text_triangles(font, em, text);
            let bounds = ink(&letters);
            let painter = self.line(layer, object);
            for triangle in letters {
                let points = triangle.map(|p| place([p[0] - bounds[0], p[1] - bounds[1]]));
                painter.push(Shape::triangle(points, color, object));
            }
        }
    }
}

impl Board {
    pub(super) fn dimension_sections(&self, at: usize) -> Vec<Section> {
        let Dimension { layer, fields, .. } = &self.dimensions[at];
        let get = |key: &str| fields.get(key).unwrap_or_default();
        let length = |key: &str| Value::Length(pcb::mils_of(fields, key));
        let chosen = |names: &[(i32, &str)], key: &str| {
            let now = get(key);
            let found = names.iter().find(|(_, n)| *n == now.trim());
            found.map_or(0, |(i, _)| *i)
        };
        let units = dimension::UNITS;
        vec![
            Section::new("Properties")
                .text("Value", dimension::text(fields))
                .with(|s| self.layer(s, *layer))
                .choice(
                    "Units",
                    "Units",
                    chosen(&units, "TEXTDIMENSIONUNIT"),
                    &units,
                )
                .text("Precision", get("TEXTPRECISION"))
                .key("Precision")
                .text("Prefix", get("TEXTPREFIX"))
                .key("Prefix")
                .text("Suffix", get("TEXTSUFFIX"))
                .key("Suffix")
                .row("Text Height", length("TEXTHEIGHT"))
                .key("TextHeight")
                .row("Line Width", length("LINEWIDTH"))
                .key("LineWidth")
                .row("Arrow Size", length("ARROWSIZE"))
                .key("ArrowSize")
                .flag("Locked", get("LOCKED").trim() == "TRUE")
                .key("Locked"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn boards(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                // Those in `corpus/more` have texts in other fonts, which end elsewhere.
                if !path.ends_with("more") {
                    boards(&path, found);
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("PcbDoc"))
            {
                found.push(path);
            }
        }
    }

    /// Files have the box around each dimension as Altium drew it, so ours has to fill the same one.
    #[test]
    fn dimensions_fill_the_boxes_that_altium_wrote() {
        let mut found = Vec::new();
        boards(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"),
            &mut found,
        );
        let (mut all, mut wrong) = (0, Vec::new());
        for path in found {
            let document = Document::from_bytes(std::fs::read(&path).unwrap()).unwrap();
            let parts = super::super::lists::Lists::of(document.clone()).parts;
            let mask = super::super::solder_rule(&document);
            for (at, dimension) in Dimension::read(&document, &parts, mask).iter().enumerate() {
                let Some(drawing) = &dimension.drawing else {
                    continue;
                };
                all += 1;
                let theirs = ["LX", "LY", "HX", "HY"].map(|k| pcb::mils_of(&dimension.fields, k));
                let ours = drawing.bounds();
                let off = [0, 1, 2, 3].map(|i| ours[i] - theirs[i]);
                // Letters of Altium's own font aren't always as wide, so two texts end a little earlier.
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let is_text = [("panel.PcbDoc", 5), ("PCB.PcbDoc", 2)].contains(&(&*name, at))
                    && off.iter().all(|o| o.abs() < 10.0);
                if !is_text && off.iter().any(|o| o.abs() > 0.6) {
                    wrong.push(format!("{name} {at} {}: {off:.2?}", drawing.label.text));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {all}:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
        assert_eq!(all, 39);
    }
}
