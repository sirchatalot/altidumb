//! STEP models of 3D bodies: adding them to a file, and what a body says about the one it has.
//!
//! In every sample whose model can be read, a body's outline is the box around the model as it stands
//! there, and its heights are those of the model's lowest and highest points.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;

use altium_io::{Layout, Params, Record, Records};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};

use super::shape::{Shape, mil};
use super::{Object, guid_text, new};
use crate::edit::{Fault, FieldValue};
use crate::library::Outcomes;
use crate::step;
use crate::symbol::raw;

/// The fields of a body that say how its model stands. The outline and the heights follow from them.
pub(crate) const STANCE: [&str; 4] = [
    "MODEL.3D.ROTX",
    "MODEL.3D.ROTY",
    "MODEL.3D.ROTZ",
    "STANDOFFHEIGHT",
];

/// A STEP file that was chosen, to be placed.
#[derive(Clone)]
pub struct StepModel {
    /// The file's name.
    pub name: String,
    pub(crate) id: String,
    pub(crate) packed: Arc<Vec<u8>>,
    pub(crate) points: Points,
    checksum: i32,
}

/// Where the surfaces of a model are, in mils.
pub(crate) type Points = Arc<Vec<[f32; 3]>>;

impl fmt::Debug for StepModel {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "StepModel({}, {})", self.name, self.id)
    }
}

/// How a model stands when it is placed.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stance {
    /// Degrees around X, Y and Z, one after the other.
    pub rotation: [f64; 3],
    /// How far above the board its lowest point is, in mils. Without it, the board is where the file has
    /// height 0.
    pub standoff: Option<f64>,
}

fn points_of(text: &[u8]) -> Option<Points> {
    Some(all_points(step::read(text)?))
}

fn all_points(model: step::Model) -> Points {
    let mut points: Vec<[f32; 3]> = model.patches.into_iter().flat_map(|p| p.points).collect();
    // Triangles share most of their corners.
    points.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    points.dedup();
    Arc::new(points)
}

impl StepModel {
    /// `None` if there is nothing in it that can be drawn.
    pub fn read(name: &str, text: &[u8]) -> Option<Self> {
        let points = points_of(text)?;
        let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
        packed.write_all(text).ok()?;
        Some(Self {
            // Fields end at a bar.
            name: name.replace(['|', '\0'], "_"),
            id: guid_text(),
            packed: Arc::new(packed.finish().ok()?),
            checksum: altium::pcb::lint::step_checksum(text),
            points,
        })
    }

    /// Its line in the list of models.
    pub(crate) fn fields(&self) -> Params {
        let mut fields = Params::parse(b"EMBED=TRUE|MODELSOURCE=Undefined\0");
        for (key, value) in [
            ("ID", self.id.as_str()),
            ("ROTX", "0.000"),
            ("ROTY", "0.000"),
            ("ROTZ", "0.000"),
            ("DZ", "0"),
            ("CHECKSUM", &self.checksum.to_string()),
            // Letters that the old encoding doesn't have are written in both.
            ("NAME", self.name.as_str()),
        ] {
            fields.set(key, value);
        }
        fields
    }

    /// A body with this model, whose origin is at the origin.
    pub(crate) fn body(&self, stance: &Stance) -> Outcomes<Object> {
        let [x, y, z] = stance.rotation;
        let tail = format!(
            "MODELID={}|MODEL.CHECKSUM={}|MODEL.EMBED=TRUE|MODEL.NAME=|MODEL.2D.X=0mil|MODEL.2D.Y=0mil\
             |MODEL.2D.ROTATION=0.000|MODEL.3D.ROTX={x:.3}|MODEL.3D.ROTY={y:.3}|MODEL.3D.ROTZ={z:.3}\
             |MODEL.3D.DZ=0mil|MODEL.MODELTYPE=1|MODEL.MODELSOURCE=Undefined",
            self.id,
            // Without a sign, unlike in the list of models.
            self.checksum as u32
        );
        let mut body = new::body(&[[0.0; 2]; 4], [0.0; 2], 8_421_504, &tail);
        body.shape
            .change_params(|p| p.set("MODEL.NAME", &self.name));
        if !body.shape.settle(&self.points, stance.standoff) {
            return Err(Fault::Unreadable);
        }
        Ok(body)
    }
}

/// A list of models with one more, and its number. `None` if the list has it already.
pub(crate) fn listed(list: &[u8], id: &str, fields: &Params) -> Outcomes<Option<(Vec<u8>, usize)>> {
    let mut records = Records::parse(Layout::Blocks, list).ok_or(Fault::Unreadable)?;
    let is_same = |r: &Record| {
        let own = r.params().and_then(|p| p.get("ID"));
        own.is_some_and(|own| own.eq_ignore_ascii_case(id))
    };
    if records.items.iter().any(is_same) {
        return Ok(None);
    }
    let number = records.items.len();
    records.items.push(Record::from_params(fields));
    Ok(Some((records.to_bytes(), number)))
}

/// The points of a model in a file. See `model_in`.
pub(crate) fn points_in<'a>(
    stream: impl Fn(&str) -> Option<&'a [u8]>,
    folder: &str,
    id: &str,
) -> Option<Points> {
    model_in(stream, folder, id).map(all_points)
}

/// A model in a file, given its streams and the folder that its models are in.
pub(crate) fn model_in<'a>(
    stream: impl Fn(&str) -> Option<&'a [u8]>,
    folder: &str,
    id: &str,
) -> Option<step::Model> {
    let records = Records::parse(Layout::Blocks, stream(&format!("{folder}/Data"))?)?;
    let is_wanted = |r: &Record| {
        let own = r.params().and_then(|p| p.get("ID"));
        own.is_some_and(|own| own.eq_ignore_ascii_case(id))
    };
    let number = records.items.iter().position(is_wanted)?;
    let packed = stream(&format!("{folder}/{number}"))?;
    let mut text = Vec::new();
    ZlibDecoder::new(packed).read_to_end(&mut text).ok()?;
    step::read(&text)
}

/// Where a model has to begin after a field of its body was set, if that is what was set.
pub(crate) fn standoff(key: &str, value: &FieldValue) -> Option<f64> {
    match (key, value) {
        ("STANDOFFHEIGHT", FieldValue::Length(mils)) => Some(*mils),
        _ => None,
    }
}

/// Turns a point around X, Y and then Z.
pub(crate) fn turned(point: [f64; 3], around: [f64; 3]) -> [f64; 3] {
    (0..3).fold(point, |p, axis| turn(axis, around[axis], p))
}

/// Turns a point around one axis.
pub(crate) fn turn(axis: usize, degrees: f64, p: [f64; 3]) -> [f64; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut turned = p;
    turned[a] = p[a] * cos - p[b] * sin;
    turned[b] = p[a] * sin + p[b] * cos;
    turned
}

/// How the model of a body stands on the board, or on the footprint.
pub(crate) struct Stand {
    pub id: String,
    around: [f64; 3],
    at: [f64; 2],
    /// How far it is turned with its part.
    with_part: f64,
    is_bottom: bool,
}

impl Stand {
    fn read(params: &Params) -> Self {
        let number = |key: &str| number(params, key);
        Self {
            id: params.get("MODELID").unwrap_or_default(),
            around: ["MODEL.3D.ROTX", "MODEL.3D.ROTY", "MODEL.3D.ROTZ"].map(number),
            at: [number("MODEL.2D.X"), number("MODEL.2D.Y")],
            with_part: number("MODEL.2D.ROTATION"),
            is_bottom: number("BODYPROJECTION") == 1.0,
        }
    }

    /// Where a point of the model is, and how high above its origin.
    pub fn place(&self, point: [f32; 3]) -> [f64; 3] {
        let [x, y, height] = turned(point.map(f64::from), self.around);
        // On the bottom side it is turned over around X.
        let y = if self.is_bottom { -y } else { y };
        let [x, y, _] = turn(2, self.with_part, [x, y, 0.0]);
        [x + self.at[0], y + self.at[1], height]
    }
}

fn number(params: &Params, key: &str) -> f64 {
    let text = params.get(key).unwrap_or_default();
    let text = text.trim().trim_end_matches("mil");
    text.parse::<f64>().unwrap_or(0.0)
}

impl Shape {
    /// How the model of a body stands.
    pub(crate) fn stand(&self) -> Option<Stand> {
        self.fields().map(|fields| Stand::read(&fields))
    }

    /// Whether it is a body with a model from a STEP file.
    pub(crate) fn has_step(&self) -> bool {
        let field = |key: &str| self.params()?.0.get(key);
        self.model().is_some() && field("MODEL.MODELTYPE").as_deref() == Some("1")
    }

    /// Gives a body the outline and the heights of its model. With `standoff`, the model is raised or
    /// lowered until it begins there. Returns whether it could be done.
    pub(crate) fn settle(&mut self, points: &[[f32; 3]], standoff: Option<f64>) -> bool {
        let Some((params, _)) = self.params() else {
            return false;
        };
        let stand = Stand::read(&params);
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for point in points {
            for (axis, value) in stand.place(*point).into_iter().enumerate() {
                low[axis] = low[axis].min(value);
                high[axis] = high[axis].max(value);
            }
        }
        if !low.iter().chain(&high).all(|v| v.is_finite()) {
            return false;
        }
        let raised = standoff.map_or(number(&params, "MODEL.3D.DZ"), |standoff| standoff - low[2]);
        self.change_params(|p| {
            p.set("STANDOFFHEIGHT", &mil(low[2] + raised));
            p.set("OVERALLHEIGHT", &mil(high[2] + raised));
            p.set("MODEL.3D.DZ", &mil(raised));
        });
        let corners = [
            [low[0], low[1]],
            [high[0], low[1]],
            [high[0], high[1]],
            [low[0], high[1]],
        ];
        self.set_outline(&corners.map(|[x, y]| [f64::from(raw(x)), f64::from(raw(y))]));
        true
    }
}
