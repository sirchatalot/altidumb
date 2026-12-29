//! New footprint objects, with the bytes that Altium gives them.

use std::hash::{BuildHasher, RandomState};

use altium_io::{Block, Record};

use super::{Object, Shape, kind, shape};
use crate::edit::{Fault, FieldValue};
use crate::layers;
use crate::library::Outcomes;
use crate::symbol::{ItemKind, NewItem, raw};

/// A random id.
pub(crate) fn guid() -> [u8; 16] {
    let half = |i: u8| RandomState::new().hash_one((i, std::time::SystemTime::now()));
    let mut guid = [0; 16];
    guid[..8].copy_from_slice(&half(0).to_le_bytes());
    guid[8..].copy_from_slice(&half(1).to_le_bytes());
    // Marked as random, in the byte order that Windows uses.
    guid[7] = guid[7] & 0x0F | 0x40;
    guid[8] = guid[8] & 0x3F | 0x80;
    guid
}

/// A random id as Windows writes them.
pub(crate) fn guid_text() -> String {
    let hex = guid().map(|b| format!("{b:02X}")).concat();
    let part = |from: usize, to: usize| &hex[from..to];
    format!(
        "{{{}-{}-4{}-A{}-{}}}",
        part(0, 8),
        part(8, 12),
        part(13, 16),
        part(17, 20),
        part(20, 32)
    )
}

/// What every object starts with: its layer, that it isn't locked, and no net or component.
fn start(layer: i32) -> Vec<u8> {
    let mut data = vec![layer as u8, 0x0C, 0];
    data.resize(13, 0xFF);
    data
}

/// Collects the bytes of a record.
struct Bytes(Vec<u8>);

impl Bytes {
    fn ints(&mut self, values: &[i32]) -> &mut Self {
        self.0.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        self
    }

    fn point(&mut self, [x, y]: [f64; 2]) -> &mut Self {
        self.ints(&[raw(x), raw(y)])
    }

    fn double(&mut self, value: f64) -> &mut Self {
        self.0.extend(value.to_le_bytes());
        self
    }

    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend(bytes);
        self
    }

    /// Zeros up to a position.
    fn until(&mut self, end: usize) -> &mut Self {
        self.0.resize(end, 0);
        self
    }
}

fn record(kind: u8, blocks: Vec<Vec<u8>>) -> Object {
    let mut record = Record::binary(Vec::new());
    record.head = vec![kind];
    let blocks = blocks.into_iter();
    record.blocks = blocks.map(|data| Block { flag: 0, data }).collect();
    Object::new(Shape(record))
}

const MIL: i32 = 10_000;

pub(crate) fn build(item: &NewItem) -> Outcomes<Object> {
    let mut object = draw(item)?;
    for (key, value) in &item.fields {
        object.set_field(key, value)?;
    }
    for motion in &item.motions {
        object.shape.apply(*motion);
    }
    Ok(object)
}

/// A 3D body on Mechanical 13, where the footprints of most libraries have theirs. `tail` says what kind it
/// is. The fields are in the order of 3199 bodies on the boards that this was compared with.
pub(super) fn body(outline: &[[f64; 2]], [low, high]: [f64; 2], color: u32, tail: &str) -> Object {
    let layer = 69;
    let fields = format!(
        "V7_LAYER=MECHANICAL13|NAME= |KIND=0|SUBPOLYINDEX=-1|UNIONINDEX=0|ARCRESOLUTION=0.5mil\
         |ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil|STANDOFFHEIGHT={low}mil|OVERALLHEIGHT={high}mil\
         |BODYPROJECTION=0|ARCRESOLUTION=0.5mil|BODYCOLOR3D={color}|BODYOPACITY3D=1.000|IDENTIFIER=\
         |TEXTURE=|TEXTURECENTERX=0mil|TEXTURECENTERY=0mil|TEXTURESIZEX=0mil|TEXTURESIZEY=0mil\
         |TEXTUREROTATION= 0.00000000000000E+0000|{tail}\0"
    );
    let fields = altium::encoding::encode_local(&fields);
    let mut out = Bytes(start(layer));
    out.until(18).ints(&[fields.len() as i32]);
    out.bytes(&fields).ints(&[outline.len() as i32]);
    for [x, y] in outline {
        out.double(f64::from(raw(*x))).double(f64::from(raw(*y)));
    }
    record(kind::BODY, vec![out.0])
}

fn draw(item: &NewItem) -> Outcomes<Object> {
    let point = |i: usize| item.points.get(i).copied().ok_or(Fault::Points);
    let newer = altium::pcb::writer::v7_layer_id;
    let overlay = layers::TOP_OVERLAY;
    let mut out = Bytes(start(overlay));
    Ok(match item.kind {
        ItemKind::Track => {
            out.point(point(0)?).point(point(1)?).ints(&[10 * MIL]);
            out.until(41).ints(&[newer(overlay) as i32, 0]);
            record(kind::TRACK, vec![out.0])
        }
        ItemKind::Arc | ItemKind::FullCircle => {
            let (center, edge) = (point(0)?, point(1)?);
            let angle = |at: [f64; 2]| {
                let degrees = (at[1] - center[1]).atan2(at[0] - center[0]).to_degrees();
                degrees.rem_euclid(360.0)
            };
            let (from, to) = match item.kind {
                ItemKind::Arc => (angle(point(2)?), angle(point(3)?)),
                _ => (0.0, 360.0),
            };
            let radius = (edge[0] - center[0]).hypot(edge[1] - center[1]);
            out.point(center).ints(&[raw(radius)]);
            out.double(from).double(to).ints(&[10 * MIL]);
            out.until(52).ints(&[newer(overlay) as i32, 0]);
            record(kind::ARC, vec![out.0])
        }
        ItemKind::Fill => {
            let (a, b) = (point(0)?, point(1)?);
            out.point([a[0].min(b[0]), a[1].min(b[1])]);
            out.point([a[0].max(b[0]), a[1].max(b[1])]);
            out.until(42).ints(&[newer(overlay) as i32, 0]);
            record(kind::FILL, vec![out.0])
        }
        ItemKind::Region | ItemKind::PolygonCutout => {
            if item.points.len() < 3 {
                return Err(Fault::Points);
            }
            let kind = i32::from(item.kind == ItemKind::PolygonCutout);
            let fields = format!(
                "V7_LAYER=TOPOVERLAY|NAME= |KIND={kind}|SUBPOLYINDEX=-1|UNIONINDEX=0\
                 |ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil\0"
            );
            out.until(18).ints(&[fields.len() as i32]);
            out.bytes(fields.as_bytes())
                .ints(&[item.points.len() as i32]);
            for [x, y] in &item.points {
                out.double(f64::from(raw(*x))).double(f64::from(raw(*y)));
            }
            record(kind::REGION, vec![out.0])
        }
        ItemKind::BoardCutout => {
            if item.points.len() < 3 {
                return Err(Fault::Points);
            }
            // As in all of the 189 cutouts in the boards that this was compared with.
            let fields = "V7_LAYER=MULTILAYER|NAME= |LAYER=KEEPOUT|KEEPOUT=TRUE|ISBOARDCUTOUT=TRUE|KIND=0\
                 |SUBPOLYINDEX=-1|UNIONINDEX=0|ARCRESOLUTION=0.5mil|ISSHAPEBASED=FALSE|CAVITYHEIGHT=0mil\0";
            let mut out = Bytes(start(layers::KEEP_OUT));
            out.until(18).ints(&[fields.len() as i32]);
            out.bytes(fields.as_bytes())
                .ints(&[item.points.len() as i32]);
            for [x, y] in &item.points {
                out.double(f64::from(raw(*x))).double(f64::from(raw(*y)));
            }
            record(kind::REGION, vec![out.0])
        }
        ItemKind::Body => {
            if item.points.len() < 3 {
                return Err(Fault::Points);
            }
            let tail = format!(
                "MODELID={}|MODEL.CHECKSUM=0|MODEL.EMBED=FALSE|MODEL.NAME=|MODEL.2D.X=0mil|MODEL.2D.Y=0mil\
                 |MODEL.2D.ROTATION=0.000|MODEL.3D.ROTX=0.000|MODEL.3D.ROTY=0.000|MODEL.3D.ROTZ=0.000\
                 |MODEL.3D.DZ=0mil|MODEL.MODELTYPE=0|MODEL.EXTRUDED.MINZ=0mil|MODEL.EXTRUDED.MAXZ=40mil",
                guid_text()
            );
            body(&item.points, [0.0, 40.0], 12_632_256, &tail)
        }
        ItemKind::PcbText => {
            out.point(point(0)?).ints(&[60 * MIL]);
            // Stroke font 1, not turned or mirrored.
            out.bytes(&[1, 0]).until(36).ints(&[10 * MIL]).until(46);
            let font = |out: &mut Bytes| {
                let start = out.0.len();
                for letter in "Arial".encode_utf16() {
                    out.bytes(&letter.to_le_bytes());
                }
                out.until(start + 64);
            };
            font(&mut out);
            // How it would look as a barcode.
            out.until(132).bytes(&[3]).until(137);
            out.ints(&[1050 * MIL, 210 * MIL, 20 * MIL, 20 * MIL]);
            out.until(158).bytes(&[1, 1]).until(161);
            font(&mut out);
            out.bytes(&[1]).ints(&[newer(overlay) as i32]).until(232);
            let mut text = record(kind::TEXT, vec![out.0, Vec::new()]);
            text.set_field("Text", &FieldValue::Text("String".to_owned()))?;
            text
        }
        ItemKind::Via => {
            let mut out = Bytes(start(layers::MULTI));
            out.point(point(0)?).ints(&[50 * MIL, 28 * MIL]);
            out.bytes(&[layers::TOP as u8, layers::BOTTOM as u8, 0]);
            // Reliefs and clearances to planes.
            out.ints(&[10 * MIL]).bytes(&[4, 0]);
            out.ints(&[10 * MIL, 20 * MIL, 20 * MIL, 0, 4 * MIL]);
            out.until(66).bytes(&[1]).until(75);
            out.ints(&[50 * MIL; 32]);
            out.ints(&[newer(layers::MULTI) as i32]).until(209);
            record(kind::VIA, vec![out.0])
        }
        ItemKind::Pad => {
            let mut out = Bytes(start(layers::MULTI));
            out.point(point(0)?).ints(&[60 * MIL; 6]).ints(&[30 * MIL]);
            // Round on every layer, not turned, plated.
            out.bytes(&[shape::ROUND as u8; 3]).until(60).bytes(&[1]);
            out.until(64).ints(&[0]);
            out.ints(&[10 * MIL]).bytes(&[4, 0]);
            out.ints(&[10 * MIL, 20 * MIL, 20 * MIL, 0, 4 * MIL]);
            // Masks follow the rules.
            out.until(101).bytes(&[1, 1]).until(114);
            out.bytes(&[15, 0, 0, 1]).until(162);
            out.ints(&[i32::MAX, i32::MAX]);
            let net = [&[4][..], b"|&|0"].concat();
            let number = shape::pascal("1");
            let blocks = vec![number, vec![0], net, vec![0], out.0, Vec::new()];
            record(kind::PAD, blocks)
        }
        _ => return Err(Fault::Field("This object".to_owned())),
    })
}
