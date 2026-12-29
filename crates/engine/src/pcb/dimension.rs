//! Dimensions. Files have only what they measure and how they look, so their lines, arrows and text are worked
//! out here. Each record also has the box that its drawing fills, which `tests/dimensions.rs` compares with.

use std::collections::BTreeSet;

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::place::move_point;
use super::{Board, DIMENSION, Id, kind_named, mils_of, position_after, set_mils};
use crate::edit::{Fault, FieldValue};
use crate::footprint::{Shape, kind, mil, region_layer_name, scientific};
use crate::library::Outcomes;
use crate::symbol::Motion;

pub(crate) const DIMENSIONS: &str = "Dimensions6";
type At = [f64; 2];

/// The kind with one direction, which nearly all in the samples are.
const LINEAR: &str = "1";
/// Several from one starting point. With two points it looks like a linear one.
const BASELINE: &str = "6";
/// What Altium calls the units.
pub(crate) const UNITS: [(i32, &str); 4] = [
    (0, "Mils"),
    (1, "Inches"),
    (2, "Millimeters"),
    (3, "Centimeters"),
];
/// How far text reaches past its letters, in the boxes of files.
const MARGIN: f64 = 6.0;

/// A linear dimension to add: level or upright, whichever way the line is farther from what it measures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewDimension {
    pub from: At,
    pub to: At,
    /// Where the line with the arrows goes.
    pub line: At,
    pub layer: i32,
    /// Whether it is in millimeters, or in mils.
    pub metric: bool,
}

/// What a dimension measures from or to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    Nothing,
    Track(usize),
    Pad(usize),
    /// Something that has no width, such as the edge of the board.
    Other,
}

impl Anchor {
    fn id(self) -> Option<Id> {
        match self {
            Self::Track(at) => Some(Id(kind::TRACK, at)),
            Self::Pad(at) => Some(Id(kind::PAD, at)),
            Self::Nothing | Self::Other => None,
        }
    }
}

/// A reference of a dimension to something that is about to move.
pub(super) struct Measured {
    id: Id,
    at: usize,
    i: usize,
    point: At,
}

/// The text of a dimension, from its bottom left.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Label {
    pub text: String,
    pub at: At,
    /// In degrees.
    pub angle: f64,
    pub height: f64,
    pub stroke: f64,
    /// The name of a TrueType font, or `None` for strokes.
    pub font: Option<String>,
    /// How far its box goes below the letters, and above their bottom.
    room: [f64; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Drawing {
    /// Each with its width.
    pub lines: Vec<([At; 2], f64)>,
    pub label: Label,
}

/// How wide text is in Altium's own font, as measured in the boxes of files.
fn width(text: &str, height: f64) -> f64 {
    let units = text.chars().map(|letter| match letter {
        '1' | '.' => 40.0,
        '4' => 50.0,
        '7' => 70.0,
        _ => 60.0,
    });
    units.sum::<f64>() * height / 60.0
}

fn is_on(fields: &Params, key: &str) -> bool {
    fields
        .get(key)
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
}

fn number(fields: &Params, key: &str) -> Option<f64> {
    fields
        .get(key)?
        .trim()
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

/// Whether we know how to draw it.
pub(crate) fn is_known(fields: &Params) -> bool {
    let kind = fields.get("DIMENSIONKIND").unwrap_or_default();
    [LINEAR, BASELINE].contains(&kind.trim())
        && fields
            .get("REFERENCES_COUNT")
            .is_some_and(|c| c.trim() == "2")
}

pub(crate) fn anchors(fields: &Params) -> [Anchor; 2] {
    [0, 1].map(|i| {
        let at = number(fields, &format!("REFERENCE{i}PRIM")).filter(|n| *n >= 0.0);
        let kind = fields
            .get(&format!("REFERENCE{i}OBJECTSTRING"))
            .unwrap_or_default();
        match (kind.trim(), at) {
            ("Track", Some(at)) => Anchor::Track(at as usize),
            ("Pad", Some(at)) => Anchor::Pad(at as usize),
            ("NoObject" | "", _) => Anchor::Nothing,
            _ => Anchor::Other,
        }
    })
}

/// What is measured, in mils.
pub(crate) fn value(fields: &Params) -> f64 {
    let frame = Frame::of(fields);
    (frame.ends[1] - frame.ends[0]).abs()
}

/// The number as it is written, in the units and with the digits of the dimension.
pub(crate) fn text(fields: &Params) -> String {
    let get = |key: &str| fields.get(key).unwrap_or_default();
    let (per_mil, unit) = match get("TEXTDIMENSIONUNIT").trim() {
        "Millimeters" => (0.0254, "mm"),
        "Centimeters" => (0.00254, "cm"),
        "Inches" => (0.001, "in"),
        _ => (1.0, "mil"),
    };
    let digits = number(fields, "TEXTPRECISION")
        .unwrap_or(2.0)
        .clamp(0.0, 6.0) as usize;
    let number = format!("{:.digits$}", value(fields) * per_mil);
    // The format is an example, such as "10 (mil)", with units that follow the setting.
    let format = get("TEXTFORMAT");
    let written = match format.trim() {
        "None" => return String::new(),
        f if f.contains("(mil)") => format!("{number} ({unit})"),
        f if f.contains("mil") => format!("{number}{unit}"),
        _ => number,
    };
    format!("{}{written}{}", get("TEXTPREFIX"), get("TEXTSUFFIX"))
}

/// The directions along a dimension and across it, and where its parts are in those.
struct Frame {
    along: At,
    across: At,
    /// Where the two references are along it.
    ends: [f64; 2],
    /// How far across the references are.
    refs: [f64; 2],
    /// How far across the line with the arrows is.
    line: f64,
}

fn dot(a: At, b: At) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

impl Frame {
    fn of(fields: &Params) -> Self {
        // Turned by half, a dimension is the same.
        let angle = number(fields, "ANGLE").unwrap_or(0.0).rem_euclid(180.0);
        let (sin, cos) = match angle {
            a if (a - 90.0).abs() < 1e-6 => (1.0, 0.0),
            a => a.to_radians().sin_cos(),
        };
        let (along, across) = ([cos, sin], [-sin, cos]);
        let point = |x: &str, y: &str| [mils_of(fields, x), mils_of(fields, y)];
        let refs = [0, 1].map(|i| {
            point(
                &format!("REFERENCE{i}POINTX"),
                &format!("REFERENCE{i}POINTY"),
            )
        });
        let is_baseline = fields
            .get("DIMENSIONKIND")
            .is_some_and(|k| k.trim() == BASELINE);
        let line = if is_baseline {
            point("TEXTLOCATIONSX0", "TEXTLOCATIONSY0")
        } else {
            point("X1", "Y1")
        };
        Self {
            along,
            across,
            ends: refs.map(|r| dot(r, along)),
            refs: refs.map(|r| dot(r, across)),
            line: dot(line, across),
        }
    }

    fn at(&self, along: f64, across: f64) -> At {
        [
            self.along[0] * along + self.across[0] * across,
            self.along[1] * along + self.across[1] * across,
        ]
    }
}

/// The lines, arrows and text. `reach` is how far the two things that are measured go past the points.
pub(crate) fn drawing(fields: &Params, reach: [f64; 2]) -> Drawing {
    let frame = Frame::of(fields);
    let size = |key: &str| mils_of(fields, key);
    let is_free = anchors(fields).map(|a| a == Anchor::Nothing);
    let text = text(fields);
    let (height, is_drawn) = (size("TEXTHEIGHT"), !is_on(fields, "USETTFONTS"));
    let label = Label {
        // Newer files leave room for the tails of letters. The height of TrueType text includes that.
        room: match (is_drawn, fields.has("TEXTPREFIXUNIV")) {
            (true, true) => [MARGIN + height / 3.0, height + MARGIN],
            (true, false) => [MARGIN, height + MARGIN],
            (false, _) => [height * 0.19, height * 0.73],
        },
        at: [size("TEXT1X"), size("TEXT1Y")],
        angle: number(fields, "TEXT1ANGLE").unwrap_or(0.0),
        height,
        stroke: size("TEXTLINEWIDTH"),
        font: is_on(fields, "USETTFONTS").then(|| fields.get("FONTNAME").unwrap_or_default()),
        text,
    };
    let mut lines = Vec::new();
    for i in 0..2 {
        let way = (frame.line - frame.refs[i]).signum();
        let gap = if is_free[i] {
            0.0
        } else {
            reach[i] + size("EXTENSIONPICKGAP")
        };
        // Nothing is left of it if the line is right at what is measured.
        if (frame.line - frame.refs[i]).abs() > gap {
            let from = frame.at(frame.ends[i], frame.refs[i] + way * gap);
            let to = frame.at(frame.ends[i], frame.line + way * size("EXTENSIONOFFSET"));
            lines.push(([from, to], size("EXTENSIONLINEWIDTH")));
        }
    }
    let [low, high] = [
        frame.ends[0].min(frame.ends[1]),
        frame.ends[0].max(frame.ends[1]),
    ];
    let arrow = size("ARROWSIZE");
    let is_outside = arrows_are_outside(fields);
    let thick = size("ARROWLINEWIDTH");
    for (end, inward) in [(low, 1.0), (high, -1.0)] {
        let way = if is_outside { -inward } else { inward };
        for side in [-1.0, 1.0] {
            let back = frame.at(end + way * arrow, frame.line + side * arrow / 3.0);
            lines.push(([frame.at(end, frame.line), back], thick));
        }
        if is_outside {
            let far = frame.at(end + way * size("ARROWLENGTH"), frame.line);
            lines.push(([frame.at(end, frame.line), far], thick));
        }
    }
    if !is_outside {
        let line = size("LINEWIDTH");
        for [from, to] in around_text(&frame, &label, [low, high], size("TEXTGAP")) {
            lines.push(([frame.at(from, frame.line), frame.at(to, frame.line)], line));
        }
    }
    Drawing { lines, label }
}

/// Arrows go outside where there is no room for both between the ends, unless somebody has put the text
/// somewhere.
fn arrows_are_outside(fields: &Params) -> bool {
    let is_manual = fields
        .get("TEXTPOSITION")
        .is_some_and(|p| p.trim() == "Manual");
    !is_manual && value(fields) < 2.0 * mils_of(fields, "ARROWSIZE")
}

/// The parts of the line that the text leaves.
fn around_text(frame: &Frame, label: &Label, [low, high]: At, gap: f64) -> Vec<At> {
    let corners = corners(label);
    let range = |of: &dyn Fn(At) -> f64| {
        corners
            .iter()
            .map(|c| of(*c))
            .fold([f64::MAX, f64::MIN], |r, v| [r[0].min(v), r[1].max(v)])
    };
    let along = range(&|c| dot(c, frame.along));
    let across = range(&|c| dot(c, frame.across));
    let is_over = across[0] < frame.line && frame.line < across[1];
    if label.text.is_empty() || !is_over {
        return vec![[low, high]];
    }
    let gap = gap.max(0.0);
    let parts = [[low, along[0] - gap], [along[1] + gap, high]];
    let parts = parts.map(|[a, b]| [a.max(low), b.min(high)]);
    parts.into_iter().filter(|[a, b]| b > a).collect()
}

/// The corners of the box around a text.
fn corners(label: &Label) -> [At; 4] {
    let (sin, cos) = label.angle.to_radians().sin_cos();
    let [low, high] = [-label.room[0], label.room[1]];
    let ends = [-MARGIN, width(&label.text, label.height) + MARGIN];
    [
        [ends[0], low],
        [ends[1], low],
        [ends[1], high],
        [ends[0], high],
    ]
    .map(|[x, y]| {
        [
            label.at[0] + x * cos - y * sin,
            label.at[1] + x * sin + y * cos,
        ]
    })
}

impl Drawing {
    /// Left, bottom, right and top, as files have them.
    pub fn bounds(&self) -> [f64; 4] {
        let ends = self
            .lines
            .iter()
            .flat_map(|(ends, width)| ends.map(|e| (e, width / 2.0)));
        let text = corners(&self.label).map(|c| (c, 0.0));
        let text = text.into_iter().filter(|_| !self.label.text.is_empty());
        ends.chain(text).fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |b, ([x, y], r)| {
                [
                    b[0].min(x - r),
                    b[1].min(y - r),
                    b[2].max(x + r),
                    b[3].max(y + r),
                ]
            },
        )
    }
}

/// Pairs of fields that are a point on the board.
fn points(fields: &Params) -> Vec<[String; 2]> {
    let mut found: Vec<_> = ["1", "2"]
        .map(|n| [format!("X{n}"), format!("Y{n}")])
        .into();
    found.push(["TEXTX".into(), "TEXTY".into()]);
    found.push(["TEXT1X".into(), "TEXT1Y".into()]);
    for i in 0.. {
        let reference = [format!("REFERENCE{i}POINTX"), format!("REFERENCE{i}POINTY")];
        let text = [format!("TEXTLOCATIONSX{i}"), format!("TEXTLOCATIONSY{i}")];
        let before = found.len();
        found.extend([reference, text].into_iter().filter(|[x, _]| fields.has(x)));
        if found.len() == before {
            break;
        }
    }
    found.retain(|[x, y]| fields.has(x) && fields.has(y));
    found
}

/// A dimension that was moved by itself doesn't measure from the same objects any more, only from points.
fn let_go(fields: &mut Params, i: usize) {
    let key = |name: &str| format!("REFERENCE{i}{name}");
    fields.set(&key("PRIM"), "-1");
    fields.set(&key("OBJECTID"), "-1");
    fields.set(&key("OBJECTSTRING"), "NoObject");
    fields.set(&key("ANCHOR"), "-1");
}

fn reference(fields: &Params, i: usize) -> At {
    ["X", "Y"].map(|axis| mils_of(fields, &format!("REFERENCE{i}POINT{axis}")))
}

fn set_reference(fields: &mut Params, i: usize, to: At) {
    for (axis, to) in ["X", "Y"].into_iter().zip(to) {
        set_mils(fields, &format!("REFERENCE{i}POINT{axis}"), to);
    }
}

/// Where a record says how far away the line is.
fn line_keys(fields: &Params) -> [&'static str; 2] {
    if fields.has("TEXTLOCATIONSX0") {
        ["TEXTLOCATIONSX0", "TEXTLOCATIONSY0"]
    } else {
        ["X1", "Y1"]
    }
}

fn references(fields: &Params) -> usize {
    (0..)
        .take_while(|i| fields.has(&format!("REFERENCE{i}PRIM")))
        .count()
}

/// Puts the text where Altium does, unless somebody has put it somewhere, and works out the box around it all.
fn arrange(fields: &mut Params, reach: [f64; 2]) {
    let is_manual = fields
        .get("TEXTPOSITION")
        .is_some_and(|p| p.trim() == "Manual");
    if !is_manual {
        let frame = Frame::of(fields);
        let height = mils_of(fields, "TEXTHEIGHT");
        let middle = (frame.ends[0] + frame.ends[1]) / 2.0;
        // In the middle of the line, or above it where the arrows leave no room.
        let below = if arrows_are_outside(fields) {
            1.2
        } else {
            -0.6
        };
        let start = middle - width(&text(fields), height) / 2.0;
        let at = frame.at(start, frame.line + below * height);
        let angle = frame.along[1].atan2(frame.along[0]).to_degrees();
        let center = frame.at(middle, frame.line);
        for (key, value) in [
            ("TEXT1X", at[0]),
            ("TEXT1Y", at[1]),
            ("TEXTX", center[0]),
            ("TEXTY", center[1]),
        ] {
            set_mils(fields, key, value);
        }
        fields.set("TEXT1ANGLE", &scientific(angle));
    }
    let bounds = drawing(fields, reach).bounds();
    for (key, value) in ["LX", "LY", "HX", "HY"].into_iter().zip(bounds) {
        set_mils(fields, key, value);
    }
}

fn layer_name(layer: i32) -> String {
    match u8::try_from(layer) {
        Ok(number) => region_layer_name(number),
        // Newer mechanical layers have numbers from 1017.
        Err(_) => format!("MECHANICAL{}", layer - 1000),
    }
}

impl Board<'_> {
    /// How far the things that a dimension measures go past its points. The solder mask counts as 4 mil here,
    /// which only matters for the box in the file.
    fn reach(&mut self, fields: &Params) -> Outcomes<[f64; 2]> {
        let mut found = [0.0; 2];
        for (reach, anchor) in found.iter_mut().zip(anchors(fields)) {
            let id = match anchor {
                Anchor::Track(at) => Id(kind::TRACK, at),
                Anchor::Pad(at) => Id(kind::PAD, at),
                Anchor::Nothing | Anchor::Other => continue,
            };
            let Ok(thing) = self.thing(id) else { continue };
            *reach = match anchor {
                Anchor::Track(_) => thing.shape.track_width() / 2.0,
                _ => {
                    let [x, y] = thing.shape.size().map(|v| f64::from(v) / 10_000.0);
                    x.max(y) / 2.0 + 4.0
                }
            };
        }
        Ok(found)
    }

    pub fn add_dimension(&mut self, new: &NewDimension) -> Outcomes<Id> {
        let NewDimension {
            from,
            to,
            line,
            layer,
            metric,
        } = new;
        // Level if the line is above or below what is measured, and upright if it is beside that.
        let outside = |axis: usize| {
            let (low, high) = (from[axis].min(to[axis]), from[axis].max(to[axis]));
            (low - line[axis]).max(line[axis] - high)
        };
        let is_upright = outside(0) > outside(1);
        let axis = usize::from(is_upright);
        if (from[axis] - to[axis]).abs() < 0.01 {
            return Err(Fault::Points);
        }
        let start = if is_upright {
            [line[0], from[1]]
        } else {
            [from[0], line[1]]
        };
        let layer = layer_name(*layer);
        let is_newer = self.is_newer()?;
        let newer = |text: &'static str| if is_newer { text } else { "" };
        let (units, digits) = if *metric {
            ("Millimeters", 2)
        } else {
            ("Mils", 0)
        };
        // The sizes that all samples have.
        let mut text = format!(
            "|SELECTION=FALSE|LAYER={layer}|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE{}|UNIONINDEX=0\
             |PRIMITIVELOCK=TRUE|DIMENSIONLAYER={layer}|DIMENSIONLOCKED=FALSE|OBJECTID=13|DIMENSIONKIND=1\
             |DRCERROR=FALSE|VINDEXFORSAVE=0|LX=0mil|LY=0mil|HX=0mil|HY=0mil|X1={}|Y1={}|X2={}|Y2={}|TEXTX=0mil\
             |TEXTY=0mil|HEIGHT=10mil|LINEWIDTH=10mil|TEXTHEIGHT=60mil|TEXTWIDTH=6mil|FONT=DEFAULT|STYLE=None\
             |TEXTLINEWIDTH=6mil|TEXTPOSITION=Auto|TEXTGAP=10mil|TEXTFORMAT=10|TEXTDIMENSIONUNIT={units}\
             |TEXTPRECISION={digits}|TEXTPREFIX=|TEXTSUFFIX={}|ARROWSIZE=60mil|ARROWLINEWIDTH=10mil\
             |ARROWLENGTH=100mil|ARROWPOSITION=Inside|EXTENSIONOFFSET=10mil|EXTENSIONLINEWIDTH=10mil\
             |EXTENSIONPICKGAP=10mil|REFERENCES_COUNT=2",
            newer("|KEEPOUT=FALSE"),
            mil(start[0]),
            mil(start[1]),
            mil(to[0]),
            mil(to[1]),
            newer("|TEXTPREFIXUNIV=|TEXTSUFFIXUNIV="),
        );
        for (i, [x, y]) in [from, to].into_iter().enumerate() {
            text += &format!(
                "|REFERENCE{i}PRIM=-1|REFERENCE{i}OBJECTID=-1|REFERENCE{i}OBJECTSTRING=NoObject\
                 |REFERENCE{i}POINTX={}|REFERENCE{i}POINTY={}|REFERENCE{i}ANCHOR=-1",
                mil(*x),
                mil(*y)
            );
        }
        text += &format!(
            "|TEXT1X=0mil|TEXT1Y=0mil|TEXT1ANGLE={}|TEXT1MIRROR=FALSE|USETTFONTS=FALSE|BOLD=FALSE|ITALIC=FALSE\
             |FONTNAME=Arial|ANGLE={}\0",
            scientific(0.0),
            scientific(if is_upright { 90.0 } else { 0.0 })
        );
        let mut fields = Params::parse(text.as_bytes());
        self.hold(&mut fields, 0)?;
        self.hold(&mut fields, 1)?;
        let reach = self.reach(&fields)?;
        arrange(&mut fields, reach);
        self.measured = None;
        let mut record = Record::from_params(&fields);
        // The kind once more, as a number of two bytes.
        record.head = vec![1, 0];
        let list = self.list(DIMENSIONS)?;
        list.items.push(record);
        Ok(Id(DIMENSION, list.items.len() - 1))
    }

    /// The points of a track or pad that a dimension can measure from, if one measures from this: both ends,
    /// or the middle. They are numbered from 1 in files.
    pub(super) fn measured_points(&mut self, id: Id) -> Outcomes<Vec<At>> {
        if ![kind::TRACK, kind::PAD].contains(&id.0) || !self.has(DIMENSIONS) {
            return Ok(Vec::new());
        }
        if self.measured.is_none() {
            let list = self.list(DIMENSIONS)?.items.iter();
            let ids = list.filter_map(Record::params).flat_map(|f| anchors(&f));
            self.measured = Some(ids.filter_map(Anchor::id).collect());
        }
        if !self.measured.as_ref().is_some_and(|m| m.contains(&id)) {
            return Ok(Vec::new());
        }
        self.ends_of(id)
    }

    fn ends_of(&mut self, id: Id) -> Outcomes<Vec<At>> {
        let shape = self.thing_without_text(id)?.shape;
        Ok(match id.0 {
            kind::TRACK => shape.ends().into(),
            _ => vec![shape.middle()],
        })
    }

    /// The dimensions that measure from an object, with which of their references does.
    fn measuring(&mut self, id: Id) -> Outcomes<Vec<(usize, usize)>> {
        let list = self.list(DIMENSIONS)?.items.iter().enumerate();
        let all = list.filter_map(|(at, r)| Some((at, anchors(&r.params()?))));
        let own = all.flat_map(|(at, anchors)| {
            let found = (0..2).filter(move |i| anchors[*i].id() == Some(id));
            found.map(move |i| (at, i))
        });
        Ok(own.collect())
    }

    /// Takes dimensions along with something that they measure from, given where its points were.
    pub(super) fn pull_dimensions(&mut self, id: Id, before: &[At]) -> Outcomes<()> {
        let after = self.ends_of(id)?;
        for (at, i) in self.measuring(id)? {
            let mut fields = self.fields(DIMENSIONS, at)?;
            let point = number(&fields, &format!("REFERENCE{i}ANCHOR")).unwrap_or(1.0);
            let point = (point.max(1.0) as usize - 1).min(before.len() - 1);
            let by = [0, 1].map(|axis| after[point][axis] - before[point][axis]);
            if by == [0.0; 2] {
                continue;
            }
            let old = reference(&fields, i);
            set_reference(&mut fields, i, [old[0] + by[0], old[1] + by[1]]);
            self.settle(at, fields)?;
        }
        Ok(())
    }

    /// Before things are moved: which references go along, and where they are. Those of dimensions that are
    /// moved themselves aren't among them.
    pub(super) fn leave_dimensions(&mut self, moved: &[Id], ids: &[Id]) -> Outcomes<Vec<Measured>> {
        let mut found = Vec::new();
        for &id in moved {
            if self.measured_points(id)?.is_empty() {
                continue;
            }
            for (at, i) in self.measuring(id)? {
                if !ids.contains(&Id(DIMENSION, at)) {
                    let point = reference(&self.fields(DIMENSIONS, at)?, i);
                    found.push(Measured { id, at, i, point });
                }
            }
        }
        // They are moved exactly afterwards, and not with each change to a thing.
        if self.has(DIMENSIONS) {
            self.measured = Some(BTreeSet::new());
        }
        Ok(found)
    }

    pub(super) fn move_measured(&mut self, all: &[Measured], motions: &[Motion]) -> Outcomes<()> {
        for &Measured { id, at, i, point } in all {
            let mut fields = self.fields(DIMENSIONS, at)?;
            let (x, y) = (point[0] * 10_000.0, point[1] * 10_000.0);
            let (x, y) = motions.iter().fold((x, y), |p, m| m.exact(p));
            set_reference(&mut fields, i, [x / 10_000.0, y / 10_000.0]);
            self.find_anchor(&mut fields, i, id)?;
            self.settle(at, fields)?;
        }
        self.measured = None;
        Ok(())
    }

    /// Lets a reference take hold of the pad or the end of a track that is right at its point, if there is one.
    fn hold(&mut self, fields: &mut Params, i: usize) -> Outcomes<()> {
        let at = reference(fields, i);
        let is_there = |p: &At| (p[0] - at[0]).abs() < 0.01 && (p[1] - at[1]).abs() < 0.01;
        for (kind, name) in [(kind::PAD, "Pad"), (kind::TRACK, "Track")] {
            let shapes = self.list(super::storage(kind))?.items.iter().cloned();
            let found = shapes.map(Shape).enumerate().find_map(|(place, shape)| {
                let point = match kind {
                    kind::PAD => is_there(&shape.middle()).then_some(0),
                    _ => shape.ends().iter().position(is_there),
                };
                point.map(|point| (place, point))
            });
            if let Some((place, point)) = found {
                let key = |name: &str| format!("REFERENCE{i}{name}");
                fields.set(&key("PRIM"), &place.to_string());
                fields.set(&key("OBJECTID"), &kind.to_string());
                fields.set(&key("OBJECTSTRING"), name);
                fields.set(&key("ANCHOR"), &(point + 1).to_string());
                return Ok(());
            }
        }
        Ok(())
    }

    /// A track that was turned may have its ends the other way around.
    fn find_anchor(&mut self, fields: &mut Params, i: usize, id: Id) -> Outcomes<()> {
        let at = reference(fields, i);
        let away = |p: &At| (p[0] - at[0]).hypot(p[1] - at[1]);
        let points = self.ends_of(id)?;
        if let Some(own) = points.iter().position(|p| away(p) < 0.01) {
            fields.set(&format!("REFERENCE{i}ANCHOR"), &(own + 1).to_string());
        }
        Ok(())
    }

    /// Lets the line of a dimension begin across from its first reference again.
    fn settle(&mut self, at: usize, mut fields: Params) -> Outcomes<()> {
        let frame = Frame::of(&fields);
        let start = frame.at(frame.ends[0], frame.line);
        let [x, y] = line_keys(&fields);
        set_mils(&mut fields, x, start[0]);
        set_mils(&mut fields, y, start[1]);
        self.put_dimension(at, fields)
    }

    fn put_dimension(&mut self, at: usize, mut fields: Params) -> Outcomes<()> {
        if is_known(&fields) {
            let reach = self.reach(&fields)?;
            arrange(&mut fields, reach);
        }
        self.list(DIMENSIONS)?.items[at].set_params(&fields);
        self.measured = None;
        Ok(())
    }

    /// Moves and turns a dimension. It lets go of what it measured from, unless that moves along.
    pub(super) fn move_dimension(
        &mut self,
        at: usize,
        motions: &[Motion],
        moved: &[Id],
    ) -> Outcomes<()> {
        let mut fields = self.fields(DIMENSIONS, at)?;
        let is_moved = |m: &Motion| matches!(m, Motion::Move { .. });
        // How others would look after a turn isn't known.
        if !is_known(&fields) && !motions.iter().all(is_moved) {
            return Err(Fault::ReadOnly);
        }
        let boxes = [["LX", "LY"], ["HX", "HY"]].map(|pair| pair.map(str::to_owned));
        let points: Vec<_> = points(&fields).into_iter().chain(boxes).collect();
        for motion in motions {
            for [x, y] in &points {
                move_point(&mut fields, x, y, *motion);
            }
            for key in ["ANGLE", "TEXT1ANGLE"] {
                let old = number(&fields, key).unwrap_or(0.0);
                let new = match motion {
                    Motion::FlipX { .. } | Motion::FlipY { .. } => -old,
                    _ => old + motion.degrees(),
                };
                if new != old {
                    fields.set(key, &scientific(new.rem_euclid(360.0)));
                }
            }
        }
        for i in 0..references(&fields) {
            let anchor = anchors(&fields).get(i).and_then(|a| a.id());
            match anchor.filter(|id| moved.contains(id)) {
                Some(id) => self.find_anchor(&mut fields, i, id)?,
                None => let_go(&mut fields, i),
            }
        }
        self.put_dimension(at, fields)
    }

    /// The two points that are measured, and one on the line beside its text, in mils.
    pub fn dimension_handles(&mut self, at: usize) -> Outcomes<Vec<At>> {
        let fields = self.fields(DIMENSIONS, at)?;
        if !is_known(&fields) {
            return Ok(Vec::new());
        }
        let frame = Frame::of(&fields);
        let beside = frame.ends[0] + (frame.ends[1] - frame.ends[0]) / 5.0;
        let mut handles: Vec<_> = (0..2)
            .map(|i| frame.at(frame.ends[i], frame.refs[i]))
            .collect();
        handles.push(frame.at(beside, frame.line));
        Ok(handles)
    }

    pub fn reshape_dimension(&mut self, at: usize, handle: usize, to: At) -> Outcomes<()> {
        let mut fields = self.fields(DIMENSIONS, at)?;
        if !is_known(&fields) {
            return Err(Fault::ReadOnly);
        }
        if handle < 2 {
            let_go(&mut fields, handle);
            set_reference(&mut fields, handle, to);
            self.hold(&mut fields, handle)?;
        }
        let frame = Frame::of(&fields);
        if (frame.ends[0] - frame.ends[1]).abs() < 0.01 {
            return Err(Fault::Points);
        }
        let line = if handle < 2 {
            frame.line
        } else {
            dot(to, frame.across)
        };
        let start = frame.at(frame.ends[0], line);
        let keys = line_keys(&fields);
        // Text that somebody has put somewhere goes along with the line.
        let by = frame.at(0.0, line - frame.line);
        for (key, by) in [("TEXT1X", by[0]), ("TEXT1Y", by[1])] {
            let old = mils_of(&fields, key);
            set_mils(&mut fields, key, old + by);
        }
        set_mils(&mut fields, keys[0], start[0]);
        set_mils(&mut fields, keys[1], start[1]);
        self.put_dimension(at, fields)
    }

    pub(super) fn set_dimension_field(
        &mut self,
        at: usize,
        key: &str,
        value: &FieldValue,
    ) -> Outcomes<()> {
        let mut fields = self.fields(DIMENSIONS, at)?;
        let wrong = || Fault::Field(key.to_owned());
        // A bar would end the field.
        let clean = |text: &str| text.replace(['|', '\0'], "");
        match (key, value) {
            ("Layer", FieldValue::Choice(layer)) => {
                let name = layer_name(*layer);
                fields.set("LAYER", &name);
                fields.set("DIMENSIONLAYER", &name);
            }
            ("Units", FieldValue::Choice(unit)) => {
                let found = UNITS.iter().find(|(i, _)| i == unit).ok_or_else(wrong)?;
                fields.set("TEXTDIMENSIONUNIT", found.1);
            }
            ("Precision", FieldValue::Text(digits)) => {
                let digits: u8 = digits.trim().parse().map_err(|_| wrong())?;
                fields.set("TEXTPRECISION", &digits.min(6).to_string());
            }
            ("Prefix", FieldValue::Text(text)) => fields.set("TEXTPREFIX", &clean(text)),
            ("Suffix", FieldValue::Text(text)) => fields.set("TEXTSUFFIX", &clean(text)),
            ("TextHeight" | "LineWidth" | "ArrowSize", FieldValue::Length(size)) if *size > 0.0 => {
                let own = match key {
                    "TextHeight" => "TEXTHEIGHT",
                    "LineWidth" => "LINEWIDTH",
                    _ => "ARROWSIZE",
                };
                set_mils(&mut fields, own, *size);
            }
            ("Locked", FieldValue::Flag(on)) => {
                fields.set("LOCKED", if *on { "TRUE" } else { "FALSE" });
            }
            _ => return Err(wrong()),
        }
        self.put_dimension(at, fields)
    }

    /// Dimensions name what they measure by its position, which changes when others go.
    pub(super) fn follow_in_dimensions(
        &mut self,
        kind: u8,
        gone: &BTreeSet<usize>,
    ) -> Outcomes<()> {
        if !self.has(DIMENSIONS) {
            return Ok(());
        }
        self.measured = None;
        for record in &mut self.list(DIMENSIONS)?.items {
            let Some(mut fields) = record.params() else {
                continue;
            };
            let mut is_changed = false;
            for i in 0..references(&fields) {
                let name = fields
                    .get(&format!("REFERENCE{i}OBJECTSTRING"))
                    .unwrap_or_default();
                let about = match name.trim() {
                    "Poly" => Some(super::POLYGON),
                    name => kind_named(name),
                };
                let key = format!("REFERENCE{i}PRIM");
                let place = fields
                    .get(&key)
                    .and_then(|p| p.trim().parse::<usize>().ok());
                let Some(place) = place.filter(|_| about == Some(kind)) else {
                    continue;
                };
                match position_after(gone, place) {
                    Some(new) if new == place => continue,
                    Some(new) => fields.set(&key, &new.to_string()),
                    // It still measures from the same point.
                    None => let_go(&mut fields, i),
                }
                is_changed = true;
            }
            if is_changed {
                record.set_params(&fields);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(extra: &str) -> Params {
        let text = format!(
            "|DIMENSIONKIND=1|TEXTFORMAT=10|TEXTDIMENSIONUNIT=Millimeters|TEXTPRECISION=2|TEXTHEIGHT=60mil\
             |REFERENCES_COUNT=2|REFERENCE0PRIM=-1|REFERENCE1PRIM=7|REFERENCE1OBJECTSTRING=Pad|ARROWSIZE=60mil\
             |REFERENCE0POINTX=0mil|REFERENCE0POINTY=0mil|REFERENCE1POINTX=1000mil|REFERENCE1POINTY=300mil\
             |ANGLE= 1.80000000000000E+0002{extra}\0"
        );
        Params::parse(text.as_bytes())
    }

    #[test]
    fn numbers_are_written_as_the_format_says() {
        assert_eq!(text(&record("")), "25.40");
        let with = |format: &str, unit: &str, digits: u8| {
            let mut fields = record("|TEXTSUFFIX= max");
            fields.set("TEXTFORMAT", format);
            fields.set("TEXTDIMENSIONUNIT", unit);
            fields.set("TEXTPRECISION", &digits.to_string());
            text(&fields)
        };
        assert_eq!(with("10 (mil)", "Millimeters", 1), "25.4 (mm) max");
        assert_eq!(with("10mil", "Mils", 0), "1000mil max");
        assert_eq!(with("10", "Inches", 3), "1.000 max");
        assert_eq!(anchors(&record("")), [Anchor::Nothing, Anchor::Pad(7)]);
    }
}
