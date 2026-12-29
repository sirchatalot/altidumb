//! Footprints from a drawing with dimensions, such as the land pattern in a datasheet. This is what AI agents
//! use: they read the drawing, and give the center and size of each pad.

use serde::{Deserialize, Serialize};

use super::ipc::{Goals, Range};
use super::package::{Family, Package, Pad, smallest_gap};
use super::{Design, place};
use crate::edit::{Edit, FieldValue};
use crate::layers;
use crate::symbol::{ItemKind, Motion};

const MM: f64 = 1.0 / 0.0254;
const COURTYARD: i32 = 71; // Mechanical 15
const ASSEMBLY: i32 = 69; // Mechanical 13

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Units {
    #[default]
    Mm,
    Mil,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PadShape {
    #[default]
    Rectangle,
    /// Or an oval, if it isn't as wide as it is high.
    Round,
    RoundedRectangle,
    Octagonal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DrawnLayer {
    #[default]
    Silkscreen,
    Assembly,
    Courtyard,
}

/// A pad by its center.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DrawnPad {
    /// Empty for holes that hold the part and connect nothing.
    pub number: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub shape: PadShape,
    /// The diameter of a hole. Without one the pad is on the top only.
    pub hole: Option<f64>,
    /// Whether the hole has copper on its walls. It does, unless somebody says no.
    pub plated: Option<bool>,
    /// Degrees counterclockwise.
    pub rotation: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DrawnLine {
    pub layer: DrawnLayer,
    pub points: Vec<[f64; 2]>,
    /// 0.15 mm without it.
    pub width: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DrawnFootprint {
    pub name: String,
    pub description: String,
    pub units: Units,
    pub pads: Vec<DrawnPad>,
    /// Width and length of the body. It gives the silkscreen, the outline for assembly and the mark at the
    /// first pin.
    pub body: Option<[f64; 2]>,
    /// The middle of the body, if that isn't the origin.
    pub body_center: [f64; 2],
    /// How high the part is, for the 3D body.
    pub height: Option<f64>,
    /// How far the courtyard is from everything: 0.25 mm without it, and 0 for none.
    pub courtyard: Option<f64>,
    pub lines: Vec<DrawnLine>,
}

/// What came out, to compare with the drawing. In the units of the drawing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub pads: usize,
    /// Across all pads, from edge to edge.
    pub overall: [f64; 2],
    /// The least distance between two pads.
    pub smallest_gap: Option<f64>,
    /// Pads above each other, and those beside each other.
    pub columns: Vec<Line>,
    pub rows: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// X of a column, or Y of a row.
    pub at: f64,
    pub pads: usize,
    /// From center to center, if it is the same between all.
    pub pitch: Option<f64>,
    /// The edges of its pads, across the line.
    pub edges: [f64; 2],
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6 * a.abs().max(1.0)
}

/// Without the noise of adding decimals.
fn plain(value: f64) -> f64 {
    (value * 1e5).round() / 1e5
}

impl DrawnFootprint {
    fn scale(&self) -> f64 {
        match self.units {
            Units::Mm => 1.0,
            Units::Mil => 0.0254,
        }
    }

    /// Pads as boxes around them, with the middle of the body at the origin.
    fn boxes(&self) -> Vec<Pad> {
        let boxes = self.pads.iter().map(|pad| {
            let (sin, cos) = pad.rotation.to_radians().sin_cos();
            let size = [
                (pad.width * cos).abs() + (pad.height * sin).abs(),
                (pad.width * sin).abs() + (pad.height * cos).abs(),
            ];
            Pad {
                name: pad.number.clone(),
                at: [pad.x - self.body_center[0], pad.y - self.body_center[1]]
                    .map(|v| v * self.scale()),
                size: size.map(|v| v * self.scale()),
                hole: pad.hole,
                round: false,
            }
        });
        boxes.collect()
    }

    fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("The footprint needs a name".into());
        }
        if self.pads.is_empty() || self.pads.len() > 5000 {
            return Some("There have to be between 1 and 5000 pads".into());
        }
        let most = 500.0 / self.scale();
        for (i, pad) in self.pads.iter().enumerate() {
            let who = match pad.number.as_str() {
                "" => format!("The pad at place {i}"),
                number => format!("Pad {number}"),
            };
            let numbers = [pad.x, pad.y, pad.width, pad.height, pad.hole.unwrap_or(0.0)];
            if numbers.iter().any(|n| !n.is_finite() || n.abs() > most) {
                return Some(format!("{who} is too far away or too large"));
            }
            if pad.width <= 0.0 || pad.height <= 0.0 {
                return Some(format!("{who} needs a width and a height"));
            }
            if let Some(hole) = pad.hole {
                let has_room = hole <= pad.width.min(pad.height) + 1e-9;
                if hole <= 0.0 || !has_room {
                    return Some(format!("The hole of {who} has to fit into it"));
                }
            }
        }
        let is_size = |v: &f64| v.is_finite() && *v > 0.0 && *v <= most;
        if self.body.is_some_and(|b| !b.iter().all(is_size))
            || self.height.is_some_and(|h| !is_size(&h))
        {
            return Some("The body needs sizes above 0".into());
        }
        if self.height.is_some() && self.body.is_none() {
            return Some("A height needs the width and length of the body, too".into());
        }
        let points = self.lines.iter().flat_map(|l| &l.points).flatten();
        if points
            .chain(&self.body_center)
            .any(|v| !v.is_finite() || v.abs() > most)
            || self.lines.iter().any(|l| l.points.len() < 2)
        {
            return Some("A line needs at least two points that aren't too far away".into());
        }
        None
    }

    fn pad(&self, pad: &DrawnPad) -> Edit {
        let length = |v: f64| FieldValue::Length(v * self.scale() * MM);
        let shape = match pad.shape {
            PadShape::Round => 1,
            PadShape::Rectangle => 2,
            PadShape::Octagonal => 3,
            PadShape::RoundedRectangle => 9,
        };
        let layer = match pad.hole {
            Some(_) => layers::MULTI,
            None => layers::TOP,
        };
        let mut fields = vec![
            ("Designator", FieldValue::Text(pad.number.trim().to_owned())),
            ("Layer", FieldValue::Choice(layer)),
            ("SizeX", length(pad.width)),
            ("SizeY", length(pad.height)),
            ("Shape", FieldValue::Choice(shape)),
        ];
        if let Some(hole) = pad.hole {
            fields.push(("HoleSize", length(hole)));
            fields.push(("Plated", FieldValue::Flag(pad.plated.unwrap_or(true))));
        }
        let at = [pad.x, pad.y].map(|v| v * self.scale() * MM);
        let mut edit = place(ItemKind::Pad, vec![at], fields);
        if let (Edit::Place { item }, true) = (&mut edit, pad.rotation != 0.0) {
            item.motions.push(Motion::Rotate {
                degrees: pad.rotation,
                around: at,
            });
        }
        edit
    }

    fn track(&self, ends: [[f64; 2]; 2], layer: i32, width_mm: f64) -> Edit {
        let fields = vec![
            ("Layer", FieldValue::Choice(layer)),
            ("Width", FieldValue::Length(width_mm * MM)),
        ];
        let ends = ends.map(|p| p.map(|v| v * self.scale() * MM));
        place(ItemKind::Track, ends.to_vec(), fields)
    }

    /// The outline and the body, as the wizard draws them.
    fn body_edits(&self, body: [f64; 2], boxes: &[Pad]) -> Vec<Edit> {
        let [x, y] = body.map(|v| v * self.scale());
        let range = |v: f64| Range { min: v, max: v };
        let package = Package {
            family: Family::Sop,
            body_x: range(x),
            body_y: range(y),
            height: self.height.unwrap_or(1.0) * self.scale(),
            goals: Some(Goals::default()),
            courtyard: false,
            assembly: true,
            model: self.height.is_some(),
            silkscreen: 0.15,
            ..Package::plain()
        };
        let mut edits = package.silkscreen(boxes);
        edits.extend(package.outlines(boxes));
        let by = self.body_center.map(|v| v * self.scale() * MM);
        for edit in &mut edits {
            if let Edit::Place { item } = edit {
                for point in &mut item.points {
                    *point = [point[0] + by[0], point[1] + by[1]];
                }
            }
        }
        edits
    }

    pub fn design(&self) -> Result<Design, String> {
        if let Some(problem) = self.problem() {
            return Err(problem);
        }
        let boxes = self.boxes();
        let mut edits: Vec<_> = self.pads.iter().map(|p| self.pad(p)).collect();
        edits.extend(
            self.body
                .into_iter()
                .flat_map(|b| self.body_edits(b, &boxes)),
        );
        for line in &self.lines {
            let layer = match line.layer {
                DrawnLayer::Silkscreen => layers::TOP_OVERLAY,
                DrawnLayer::Assembly => ASSEMBLY,
                DrawnLayer::Courtyard => COURTYARD,
            };
            let width = line.width.map_or(0.15, |w| w * self.scale());
            let ends = line.points.windows(2);
            edits.extend(ends.map(|e| self.track([e[0], e[1]], layer, width)));
        }
        let away = self.courtyard.unwrap_or(0.25 / self.scale());
        if away > 0.0 {
            let half = self.body.unwrap_or_default().map(|v| v / 2.0);
            let center = self.body_center;
            let own = self.body.map(|_| {
                [
                    center[0] - half[0],
                    center[1] - half[1],
                    center[0] + half[0],
                    center[1] + half[1],
                ]
            });
            let pads = boxes.iter().map(|p| {
                let [x, y] = [0, 1].map(|i| p.at[i] / self.scale() + center[i]);
                let [w, h] = p.size.map(|v| v / self.scale() / 2.0);
                [x - w, y - h, x + w, y + h]
            });
            let around = pads.chain(own).reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
            if let Some([left, bottom, right, top]) = around {
                let (left, bottom, right, top) =
                    (left - away, bottom - away, right + away, top + away);
                let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
                edits.extend(
                    (0..4).map(|i| self.track([corners[i], corners[(i + 1) % 4]], COURTYARD, 0.05)),
                );
            }
        }
        let set = |key: &str, value| Edit::Set {
            objects: Vec::new(),
            record: Some(0),
            key: key.to_owned(),
            value,
        };
        edits.push(set(
            "Description",
            FieldValue::Text(self.description.trim().to_owned()),
        ));
        if let Some(height) = self.height {
            edits.push(set(
                "Height",
                FieldValue::Length(height * self.scale() * MM),
            ));
        }
        let mut warnings = Vec::new();
        if smallest_gap_of(&boxes).is_some_and(|gap| gap <= 1e-9) {
            warnings.push("Some pads touch each other".to_owned());
        }
        let mut numbers: Vec<_> = self.pads.iter().map(|p| p.number.trim()).collect();
        numbers.retain(|n| !n.is_empty());
        numbers.sort_unstable();
        if let Some(twice) = numbers.windows(2).find(|n| n[0] == n[1]) {
            warnings.push(format!("Several pads are called {}", twice[0]));
        }
        Ok(Design {
            name: self.name.trim().to_owned(),
            description: self.description.trim().to_owned(),
            edits,
            warnings,
        })
    }

    /// Distances that a drawing is likely to have, for finding mistakes.
    pub fn measured(&self) -> Measured {
        let boxes = self.boxes();
        let all = |pads: &[&Pad], axis: usize| {
            let ends = pads.iter().map(|p| {
                let (at, half) = (p.at[axis], p.size[axis] / 2.0);
                [at - half, at + half]
            });
            ends.reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
                .unwrap_or_default()
        };
        let own = |mm: f64, axis: usize| plain(mm / self.scale() + self.body_center[axis]);
        // Along one axis, by where they are on the other.
        let lines = |across: usize| -> Vec<Line> {
            let along = 1 - across;
            let mut sorted: Vec<&Pad> = boxes.iter().collect();
            sorted.sort_by(|a, b| {
                let (x, y) = (a.at[across], b.at[across]);
                if near(x, y) {
                    a.at[along].total_cmp(&b.at[along])
                } else {
                    x.total_cmp(&y)
                }
            });
            let groups = sorted.chunk_by(|a, b| near(a.at[across], b.at[across]));
            let groups = groups.filter(|g| g.len() > 1).map(|group| {
                let steps: Vec<_> = group
                    .windows(2)
                    .map(|p| p[1].at[along] - p[0].at[along])
                    .collect();
                let is_even = steps.iter().all(|s| near(*s, steps[0]));
                let [low, high] = all(group, across);
                Line {
                    at: own(group[0].at[across], across),
                    pads: group.len(),
                    pitch: is_even.then(|| plain(steps[0] / self.scale())),
                    edges: [own(low, across), own(high, across)],
                }
            });
            groups.collect()
        };
        let every: Vec<&Pad> = boxes.iter().collect();
        let [x, y] = [0, 1].map(|axis| all(&every, axis));
        Measured {
            pads: boxes.len(),
            overall: [x, y].map(|[low, high]| plain((high - low) / self.scale())),
            smallest_gap: smallest_gap_of(&boxes).map(|gap| plain(gap / self.scale())),
            columns: lines(0),
            rows: lines(1),
        }
    }
}

/// Of any two pads, whatever their order is.
fn smallest_gap_of(pads: &[Pad]) -> Option<f64> {
    if pads.len() > 1000 {
        return smallest_gap(pads);
    }
    let pairs = pads.iter().enumerate();
    let pairs = pairs.flat_map(|(i, a)| pads[i + 1..].iter().map(move |b| a.gap(b)));
    pairs.reduce(f64::min)
}
