//! The binary records of footprint objects.
//!
//! Fields are changed where they are, so that everything else about an object stays as it was,
//! including what we don't know the meaning of. Lengths are in Altium's units, 10,000 to a mil.

use std::collections::HashMap;
use std::ops::Range;

use altium::encoding;
use altium_io::{Params, Record};

use super::kind;
use crate::align::Unit;
use crate::edit::{Fault, FieldValue};
use crate::handles::{self, At};
use crate::layers;
use crate::library::Outcomes;
use crate::symbol::{Motion, raw};

/// Bits that all objects have after their layer.
const UNLOCKED: u16 = 0x04;
const TENTED_TOP: u16 = 0x20;
const TENTED_BOTTOM: u16 = 0x40;
const TEARDROP: u16 = 0x10;
const KEEPOUT: u16 = 0x200;
/// Vias, tracks, copper, pads on one side and pads through the board, a bit for each.
const KEEPS_OUT_EVERYTHING: u32 = 31;

/// Where the fields of regions and bodies start.
const FIELDS: usize = 18;

/// The blocks of a pad.
const MAIN: usize = 4;
const STACK: usize = 5;

pub(crate) const ROUND: i32 = 1;
pub(crate) const ROUNDED_RECTANGLE: i32 = 9;

/// Places in a pad's stack block: sizes and shapes for each layer, then the hole's shape.
mod stack {
    use std::ops::Range;

    pub const X_SIZES: Range<usize> = 0..116;
    pub const Y_SIZES: Range<usize> = 116..232;
    pub const INNER_SHAPES: Range<usize> = 232..261;
    pub const HOLE_SHAPE: usize = 262;
    pub const HOLE_LENGTH: usize = 263;
    pub const HOLE_ROTATION: usize = 267;
    pub const X_OFFSETS: Range<usize> = 275..403;
    pub const Y_OFFSETS: Range<usize> = 403..531;
    /// Whether the shapes and corners for each layer count.
    pub const HAS_SHAPES: usize = 531;
    pub const SHAPES: Range<usize> = 532..564;
    pub const CORNERS: Range<usize> = 564..596;
    /// The number of entries for ranges of layers. Each repeats shape, size and corners.
    pub const RANGES: usize = 628;
    pub const LENGTH: usize = 651;
}

/// One record: its type, then its blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape(pub Record);

/// A text with its length in front, as records have it.
pub(super) fn pascal(text: &str) -> Vec<u8> {
    let bytes = encoding::encode_short(text);
    [&[bytes.len() as u8], &bytes[..]].concat()
}

/// The layer id of newer versions, which many records repeat at their end.
fn newer_id(layer: i32) -> u32 {
    altium::pcb::writer::v7_layer_id(layer)
}

/// What the fields of regions and bodies call a layer.
pub(crate) fn region_layer_name(number: u8) -> String {
    match i32::from(number) {
        layers::TOP => "TOP".to_owned(),
        layers::BOTTOM => "BOTTOM".to_owned(),
        _ => altium::pcb::binary::layer_byte_to_name(number),
    }
}

fn turned(degrees: f64) -> f64 {
    degrees.rem_euclid(360.0)
}

impl Shape {
    pub fn kind(&self) -> u8 {
        self.0.head[0]
    }

    /// The block with the object's position.
    pub(crate) fn main(&self) -> &Vec<u8> {
        let block = if self.kind() == kind::PAD { MAIN } else { 0 };
        &self.0.blocks[block].data
    }

    pub(crate) fn main_mut(&mut self) -> &mut Vec<u8> {
        let block = if self.kind() == kind::PAD { MAIN } else { 0 };
        &mut self.0.blocks[block].data
    }

    pub(crate) fn put(&mut self, at: usize, bytes: &[u8]) {
        put(self.main_mut(), at, bytes);
    }

    pub(crate) fn int(&self, at: usize) -> i32 {
        int(self.main(), at)
    }

    pub(crate) fn double(&self, at: usize) -> f64 {
        let bytes = self.main().get(at..at + 8);
        bytes.map_or(0.0, |b| {
            f64::from_le_bytes(b.try_into().unwrap_or_default())
        })
    }

    /// What lists of ids call the object, for those that get one.
    pub fn id_name(&self) -> Option<&'static str> {
        Self::id_name_of(self.kind())
    }

    pub fn id_name_of(kind: u8) -> Option<&'static str> {
        Some(match kind {
            kind::ARC => "Arc",
            kind::PAD => "Pad",
            kind::VIA => "Via",
            kind::TRACK => "Track",
            kind::TEXT => "Text",
            kind::FILL => "Fill",
            kind::REGION => "Region",
            kind::BODY => "ComponentBody",
            _ => return None,
        })
    }

    // On a board.

    fn main_of(record: &Record) -> Option<&Vec<u8>> {
        let block = if *record.head.first()? == kind::PAD {
            MAIN
        } else {
            0
        };
        Some(&record.blocks.get(block)?.data)
    }

    /// The net, polygon or component a record belongs to.
    pub(crate) fn link_of(record: &Record, at: usize) -> Option<u16> {
        let bytes = Self::main_of(record)?.get(at..at + 2)?;
        let number = u16::from_le_bytes([bytes[0], bytes[1]]);
        (number < crate::pcb::EDGE).then_some(number)
    }

    pub(crate) fn set_link_of(record: &mut Record, at: usize, to: Option<usize>) {
        let block = if record.head.first() == Some(&kind::PAD) {
            MAIN
        } else {
            0
        };
        let number = to.and_then(|n| u16::try_from(n).ok()).unwrap_or(u16::MAX);
        if let Some(block) = record.blocks.get_mut(block) {
            put(&mut block.data, at, &number.to_le_bytes());
        }
    }

    /// Regions that are the shape of a pad say which one, counting from 1. This finds its new
    /// position, or lets go of a pad that isn't there any more.
    pub(crate) fn follow_pad(record: &mut Record, to: impl Fn(usize) -> Option<usize>) {
        let is_one = |bytes: &[u8]| bytes.windows(9).any(|w| w == b"PADINDEX=");
        if !Self::main_of(record).is_some_and(|d| is_one(d)) {
            return;
        }
        let mut shape = Self(record.clone());
        shape.change_params(|p| {
            let pad = p
                .get("PADINDEX")
                .and_then(|n| n.trim().parse::<usize>().ok());
            if let Some(pad) = pad.and_then(|n| n.checked_sub(1)) {
                p.set("PADINDEX", &to(pad).map_or(0, |n| n + 1).to_string());
            }
        });
        *record = shape.0;
    }

    pub(crate) fn is_designator(&self) -> bool {
        self.kind() == kind::TEXT && self.main().get(41).is_some_and(|b| *b != 0)
    }

    pub(crate) fn is_comment(&self) -> bool {
        self.kind() == kind::TEXT && self.main().get(40).is_some_and(|b| *b != 0)
    }

    /// Makes a text the designator or the comment of a component, upright on the top.
    pub(crate) fn make_label(&mut self, designator: bool, at: [f64; 2]) -> Outcomes<()> {
        self.set_layer(layers::TOP_OVERLAY)?;
        self.put_point(13, at);
        self.put(27, &0f64.to_le_bytes());
        self.put(35, &[0]);
        self.put(40, &[u8::from(!designator), u8::from(designator)]);
        if self.main().len() >= 252 {
            self.put_point(244, at);
        }
        Ok(())
    }

    /// The number of a pad.
    pub(crate) fn number(&self) -> String {
        let data = &self.0.blocks[0].data;
        let length = data.first().map_or(0, |n| usize::from(*n));
        encoding::decode_utf8_or_1252(data.get(1..1 + length).unwrap_or_default())
    }

    /// The id of a body's 3D model.
    pub(crate) fn model(&self) -> Option<String> {
        (self.kind() == kind::BODY).then_some(())?;
        self.params()?.0.get("MODELID")
    }

    /// The space it takes in mils: left, bottom, right and top. Texts have none.
    pub(crate) fn bounds(&self) -> Option<[f64; 4]> {
        let point = |at: usize| (f64::from(self.int(at)), f64::from(self.int(at + 4)));
        let (points, grow) = match self.kind() {
            kind::TRACK => (vec![point(13), point(21)], f64::from(self.int(29)) / 2.0),
            kind::FILL => (vec![point(13), point(21)], 0.0),
            kind::ARC => (vec![point(13)], f64::from(self.int(21) + self.int(41) / 2)),
            kind::VIA => (vec![point(13)], f64::from(self.int(21)) / 2.0),
            kind::PAD => {
                let [x, y] = self.size();
                (vec![point(13)], f64::from(x.max(y)) / 2.0)
            }
            kind::REGION | kind::BODY => {
                let outline = self.outlines().into_iter().next()?;
                let points = outline.step_by(16);
                let points = points.map(|at| (self.double(at), self.double(at + 8)));
                (points.collect(), 0.0)
            }
            _ => return None,
        };
        let boxes = points
            .iter()
            .map(|(x, y)| [x - grow, y - grow, x + grow, y + grow]);
        let all = boxes.reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        all.map(|b| b.map(|v| v / 10_000.0))
    }

    /// Records grew longer with newer versions of Altium. This makes one end the way another of
    /// its kind does.
    pub(crate) fn match_version(&mut self, like: &Record) {
        let Some(like) = Self::main_of(like).cloned() else {
            return;
        };
        if matches!(self.kind(), kind::REGION | kind::BODY) {
            return; // These have fields, and no fixed length.
        }
        let own = self.main_mut();
        own.truncate(like.len());
        let from = own.len();
        own.extend(&like[from..]);
        if self.kind() == kind::TEXT && self.main().len() >= 252 {
            let at = self.main()[13..21].to_vec();
            self.put(244, &at);
        }
    }

    /// Puts the end at the bottom left of a level or upright track first, as Altium does on boards
    /// after turning one.
    pub(crate) fn sort_ends(&mut self) {
        if self.kind() != kind::TRACK {
            return;
        }
        let (from, to) = (self.point(13), self.point(21));
        if (from.0 == to.0 || from.1 == to.1) && from > to {
            self.put_raw_point(13, to);
            self.put_raw_point(21, from);
        }
    }

    /// Where the points start, for regions and bodies.
    pub(crate) fn after_fields(&self) -> Option<usize> {
        Some(self.params()?.1)
    }

    pub(crate) fn move_model(&mut self, motion: Motion) {
        self.change_params(|p| move_model(p, motion));
    }

    /// Swaps the layers of an object that went to the other side of the board. Its shape has to be
    /// mirrored separately.
    pub(crate) fn flip_side(&mut self, pairs: &HashMap<i32, i32>) {
        let layer = self.whole_layer();
        if self.kind() == kind::VIA {
            return; // Through both sides already.
        }
        if self.kind() == kind::PAD {
            let flags = u16::from_le_bytes([self.main()[1], self.main()[2]]);
            let top = if flags & TENTED_BOTTOM != 0 {
                TENTED_TOP
            } else {
                0
            };
            let bottom = if flags & TENTED_TOP != 0 {
                TENTED_BOTTOM
            } else {
                0
            };
            let flags = flags & !(TENTED_TOP | TENTED_BOTTOM) | top | bottom;
            self.put(1, &flags.to_le_bytes());
            if layer == layers::MULTI && !self.is_simple() {
                self.swap_sides();
            }
        }
        if self.kind() == kind::BODY {
            self.change_params(|p| {
                let is_top = p.get("BODYPROJECTION").as_deref() == Some("0");
                p.set("BODYPROJECTION", if is_top { "1" } else { "0" });
            });
        }
        if let Some(other) = pairs.get(&layer) {
            // Holes stay as they are: they belong to pads on all layers, which have no other side.
            let _ = self.set_layer(*other);
        }
    }

    /// Swaps the size and shape of the top with those of the bottom.
    fn swap_sides(&mut self) {
        let (top, bottom) = (self.main()[21..29].to_vec(), self.main()[37..45].to_vec());
        self.put(21, &bottom);
        self.put(37, &top);
        self.main_mut().swap(49, 51);
        if self.stack().is_some() {
            let stack = self.stack_mut();
            for range in [stack::X_OFFSETS, stack::Y_OFFSETS] {
                let last = range.end - 4;
                let (a, b) = (int(stack, range.start), int(stack, last));
                put(stack, range.start, &b.to_le_bytes());
                put(stack, last, &a.to_le_bytes());
            }
            for range in [stack::SHAPES, stack::CORNERS] {
                stack.swap(range.start, range.end - 1);
            }
        }
    }

    // Texts.

    /// Position of the text in the list of texts. Old records have none.
    pub fn wide_text(&self) -> Option<usize> {
        let long = self.main().len() >= 123;
        long.then(|| usize::try_from(self.int(115)).ok()).flatten()
    }

    pub fn set_wide_text(&mut self, position: i32) {
        if self.main().len() >= 123 {
            self.put(115, &position.to_le_bytes());
        }
    }

    pub fn narrow_text(&self) -> Option<String> {
        let data = &self.0.blocks.get(1)?.data;
        let length = usize::from(*data.first()?);
        Some(encoding::decode_utf8_or_1252(data.get(1..1 + length)?))
    }

    pub fn set_narrow_text(&mut self, text: &str) {
        self.0.blocks[1].data = pascal(text);
    }

    // Layers.

    pub fn layer(&self) -> i32 {
        i32::from(self.main().first().copied().unwrap_or(0))
    }

    /// Where the newer id of the layer is, in records that have it.
    fn newer_layer(&self) -> Option<usize> {
        let at = match self.kind() {
            kind::TRACK => 41,
            kind::ARC => 52,
            kind::FILL => 42,
            kind::TEXT => 226,
            _ => return None,
        };
        (self.main().len() >= at + 4).then_some(at)
    }

    /// The layer, also if it is a mechanical one above 16, which the old number can't say.
    pub fn whole_layer(&self) -> i32 {
        let old = self.layer();
        match self.kind() {
            kind::REGION | kind::BODY => {
                let name = self.params().and_then(|(p, _)| p.get("V7_LAYER"));
                name.map_or(old, |name| layers::by_name(&name, old))
            }
            _ => match self.newer_layer() {
                Some(at) => layers::of_object(old, self.int(at) as u32),
                None => old,
            },
        }
    }

    pub fn set_layer(&mut self, layer: i32) -> Outcomes<()> {
        let old = self.layer();
        // Those above 16 have the old number of the last one.
        let high = layer
            .checked_sub(layers::HIGH_MECHANICAL)
            .filter(|n| *n > 16);
        let number = high.map_or(layer, |_| 72);
        let number = u8::try_from(number).map_err(|_| Fault::Field("Layer".to_owned()))?;
        if self.main().is_empty() || self.kind() == kind::VIA {
            return Err(Fault::Field("Layer".to_owned()));
        }
        self.put(0, &[number]);
        if let Some(at) = self.newer_layer() {
            let id = high.map_or(newer_id(layer), |n| 0x0102_0000 + n as u32);
            self.put(at, &id.to_le_bytes());
        }
        match self.kind() {
            kind::PAD => {
                let side: i16 = match layer {
                    layers::TOP => 1,
                    layers::BOTTOM => -1,
                    _ => 15,
                };
                self.put(114, &side.to_le_bytes());
                // Only pads on all layers have holes.
                if layer != layers::MULTI {
                    self.put(45, &0i32.to_le_bytes());
                } else if old != layers::MULTI && self.int(45) == 0 {
                    self.put(45, &raw(30.0).to_le_bytes());
                }
            }
            kind::REGION | kind::BODY => {
                let name = match high {
                    Some(n) => format!("MECHANICAL{n}"),
                    None => region_layer_name(number),
                };
                self.change_params(|p| p.set("V7_LAYER", &name));
            }
            _ => {}
        }
        Ok(())
    }

    // Pads.

    fn stack(&self) -> Option<&[u8]> {
        let block = self.0.blocks.get(STACK)?;
        (block.data.len() >= stack::CORNERS.end).then_some(&*block.data)
    }

    /// The stack block, which simple pads don't have until something needs it.
    fn stack_mut(&mut self) -> &mut Vec<u8> {
        if self.stack().is_none() {
            let shape = self.main()[49];
            let mut data = vec![0; stack::LENGTH];
            data[stack::INNER_SHAPES].fill(shape);
            data[stack::HAS_SHAPES] = 1;
            data[stack::SHAPES].fill(shape);
            data[stack::RANGES] = 1;
            data[stack::RANGES + 4] = 15;
            put(&mut data, stack::RANGES + 8, &0x0180_0004u32.to_le_bytes());
            self.0.blocks[STACK].data = data;
            let size = [self.int(21), self.int(25)];
            self.set_size(size);
        }
        &mut self.0.blocks[STACK].data
    }

    /// Whether the same shape is used on all layers.
    fn is_simple(&self) -> bool {
        self.main().get(62).is_none_or(|mode| *mode == 0)
    }

    pub fn size(&self) -> [i32; 2] {
        [self.int(21), self.int(25)]
    }

    fn set_size(&mut self, size: [i32; 2]) {
        for at in [21, 29, 37] {
            self.put(at, &size[0].to_le_bytes());
            self.put(at + 4, &size[1].to_le_bytes());
        }
        if self.stack().is_some() {
            let stack = &mut self.0.blocks[STACK].data;
            fill_ints(stack, stack::X_SIZES, size[0]);
            fill_ints(stack, stack::Y_SIZES, size[1]);
            if stack.len() == stack::LENGTH {
                put(stack, stack::RANGES + 13, &size[0].to_le_bytes());
                put(stack, stack::RANGES + 17, &size[1].to_le_bytes());
            }
        }
    }

    fn set_shape(&mut self, shape: i32) {
        let shape = shape as u8;
        if i32::from(shape) == ROUNDED_RECTANGLE || self.stack().is_some() {
            let stack = self.stack_mut();
            stack[stack::HAS_SHAPES] = 1;
            stack[stack::SHAPES].fill(shape);
            if stack[stack::CORNERS.start] == 0 && i32::from(shape) == ROUNDED_RECTANGLE {
                stack[stack::CORNERS].fill(50);
            }
            let corner = u16::from(stack[stack::CORNERS.start]);
            if stack.len() == stack::LENGTH {
                stack[stack::RANGES + 12] = shape;
                put(stack, stack::RANGES + 21, &corner.to_le_bytes());
            }
        }
        // Records from before rounded rectangles call them round.
        let old = if i32::from(shape) == ROUNDED_RECTANGLE {
            ROUND as u8
        } else {
            shape
        };
        self.put(49, &[old; 3]);
        if self.stack().is_some() {
            self.stack_mut()[stack::INNER_SHAPES].fill(old);
        }
    }

    /// Moves the copper of a pad away from its hole, on all layers. Given as for a pad that isn't turned.
    pub(crate) fn set_hole_offset(&mut self, [x, y]: [f64; 2]) {
        let stack = self.stack_mut();
        fill_ints(stack, stack::X_OFFSETS, raw(x));
        fill_ints(stack, stack::Y_OFFSETS, raw(y));
    }

    fn set_corner(&mut self, percent: u8) {
        let stack = self.stack_mut();
        stack[stack::CORNERS].fill(percent);
        if stack.len() == stack::LENGTH {
            let corner = u16::from(percent).to_le_bytes();
            put(stack, stack::RANGES + 21, &corner);
        }
    }

    // Regions and bodies: fields as text, then an outline and its holes.

    pub(super) fn params(&self) -> Option<(Params, usize)> {
        let data = self.main();
        let length = u32::try_from(int(data, FIELDS)).ok()? as usize;
        let start = FIELDS + 4;
        let end = start.checked_add(length)?;
        Some((Params::parse(data.get(start..end)?), end))
    }

    /// The fields of a region or a body.
    pub(crate) fn fields(&self) -> Option<Params> {
        let has_fields = matches!(self.kind(), kind::REGION | kind::BODY);
        self.params()
            .filter(|_| has_fields)
            .map(|(fields, _)| fields)
    }

    pub(crate) fn change_params(&mut self, change: impl FnOnce(&mut Params)) {
        let Some((mut params, end)) = self.params() else {
            return;
        };
        change(&mut params);
        let fields = params.to_bytes();
        let data = self.main_mut();
        let rest = data.split_off(end);
        data.truncate(FIELDS);
        data.extend((fields.len() as u32).to_le_bytes());
        data.extend(fields);
        data.extend(rest);
    }

    /// Gives a region or a body another outline without holes, in the file's units.
    pub(super) fn set_outline(&mut self, points: &[[f64; 2]]) {
        let Some((_, end)) = self.params() else {
            return;
        };
        let data = self.main_mut();
        data.truncate(end);
        data.extend((points.len() as u32).to_le_bytes());
        data.extend(points.iter().flatten().flat_map(|v| v.to_le_bytes()));
    }

    /// Where the points of the outline and the holes are.
    fn outlines(&self) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let Some((_, mut at)) = self.params() else {
            return found;
        };
        let data = self.main();
        while at + 4 <= data.len() {
            let count = int(data, at) as usize;
            let start = at + 4;
            let Some(end) = count.checked_mul(16).and_then(|n| n.checked_add(start)) else {
                break;
            };
            if end > data.len() {
                break;
            }
            found.push(start..end);
            at = end;
        }
        found
    }

    // Moving.

    fn move_point(&mut self, at: usize, motion: Motion) {
        let moved = motion.point((self.int(at), self.int(at + 4)));
        self.put(at, &moved.0.to_le_bytes());
        self.put(at + 4, &moved.1.to_le_bytes());
    }

    fn turn_angle(&mut self, at: usize, turn: impl Fn(f64) -> f64) {
        let angle = turned(turn(self.double(at)));
        self.put(at, &angle.to_le_bytes());
    }

    pub fn apply(&mut self, motion: Motion) {
        let motion = motion.simple();
        let by = motion.degrees();
        let flips = matches!(motion, Motion::FlipX { .. } | Motion::FlipY { .. });
        // Shapes that are the same when seen from behind just turn the other way.
        let plain = |angle: f64| if flips { -angle } else { angle + by };
        match self.kind() {
            kind::TRACK => {
                self.move_point(13, motion);
                self.move_point(21, motion);
            }
            kind::VIA => self.move_point(13, motion),
            kind::ARC => {
                self.move_point(13, motion);
                let (start, end) = (self.double(25), self.double(33));
                // A full circle stays as it is.
                if matches!(motion, Motion::Move { .. }) || (end - start).abs() >= 360.0 {
                    return;
                }
                let (start, end) = match motion {
                    Motion::FlipX { .. } => (180.0 - end, 180.0 - start),
                    Motion::FlipY { .. } => (-end, -start),
                    _ => (start + by, end + by),
                };
                self.put(25, &turned(start).to_le_bytes());
                self.put(33, &turned(end).to_le_bytes());
            }
            kind::PAD => {
                self.move_point(13, motion);
                if matches!(motion, Motion::Move { .. }) {
                    return;
                }
                self.turn_angle(52, plain);
                if flips && self.stack().is_some() {
                    let offsets = if matches!(motion, Motion::FlipX { .. }) {
                        stack::X_OFFSETS
                    } else {
                        stack::Y_OFFSETS
                    };
                    let stack = self.stack_mut();
                    for at in offsets.step_by(4) {
                        let mirrored = -int(stack, at);
                        put(stack, at, &mirrored.to_le_bytes());
                    }
                    let hole = &stack[stack::HOLE_ROTATION..stack::HOLE_ROTATION + 8];
                    let hole = f64::from_le_bytes(hole.try_into().unwrap_or_default());
                    let hole = turned(-hole).to_le_bytes();
                    put(stack, stack::HOLE_ROTATION, &hole);
                }
            }
            kind::FILL => self.move_fill(motion, plain),
            kind::TEXT => {
                self.move_point(13, motion);
                if self.main().len() >= 252 {
                    self.move_point(244, motion);
                }
                match motion {
                    Motion::Move { .. } => return,
                    Motion::Turn { .. } | Motion::Rotate { .. } => {
                        self.turn_angle(27, |a| a + by);
                    }
                    Motion::FlipX { .. } => self.turn_angle(27, |a| -a),
                    Motion::FlipY { .. } => self.turn_angle(27, |a| 180.0 - a),
                }
                if flips {
                    let mirrored = u8::from(self.main()[35] == 0);
                    self.put(35, &[mirrored]);
                }
            }
            kind::REGION | kind::BODY => {
                for outline in self.outlines() {
                    for at in outline.step_by(16) {
                        let point = (self.double(at), self.double(at + 8));
                        let (x, y) = motion.exact(point);
                        self.put(at, &x.to_le_bytes());
                        self.put(at + 8, &y.to_le_bytes());
                    }
                }
                if self.kind() == kind::BODY {
                    self.change_params(|p| move_model(p, motion));
                }
            }
            _ => {}
        }
    }

    fn move_fill(&mut self, motion: Motion, plain: impl Fn(f64) -> f64) {
        let turned_already = self.double(29) != 0.0 || matches!(motion, Motion::Rotate { .. });
        if turned_already && !matches!(motion, Motion::Move { .. }) {
            // The corners are those before turning, so only the middle moves.
            let corners = [13, 17, 21, 25].map(|at| self.int(at));
            let middle = (
                corners[0].midpoint(corners[2]),
                corners[1].midpoint(corners[3]),
            );
            let moved = motion.point(middle);
            for (i, at) in [13, 17, 21, 25].into_iter().enumerate() {
                let by = if i % 2 == 0 {
                    moved.0 - middle.0
                } else {
                    moved.1 - middle.1
                };
                self.put(at, &(corners[i] + by).to_le_bytes());
            }
            self.turn_angle(29, plain);
            return;
        }
        self.move_point(13, motion);
        self.move_point(21, motion);
        self.sort_corners();
    }

    /// The first corner is the one at the bottom left.
    fn sort_corners(&mut self) {
        for (low, high) in [(13, 21), (17, 25)] {
            let (a, b) = (self.int(low), self.int(high));
            self.put(low, &a.min(b).to_le_bytes());
            self.put(high, &a.max(b).to_le_bytes());
        }
    }

    // Reshaping.

    fn point(&self, at: usize) -> At {
        (self.int(at), self.int(at + 4))
    }

    fn put_raw_point(&mut self, at: usize, (x, y): At) {
        self.put(at, &x.to_le_bytes());
        self.put(at + 4, &y.to_le_bytes());
    }

    /// The points the object can be reshaped by.
    pub fn handles(&self) -> Vec<At> {
        match self.kind() {
            kind::TRACK => vec![self.point(13), self.point(21)],
            kind::ARC => {
                let (start, end) = (self.double(25), self.double(33));
                handles::of_arc(self.point(13), self.int(21), start, end)
            }
            // The corners of a turned fill aren't where they are drawn.
            kind::FILL if self.double(29) == 0.0 => {
                handles::of_area(self.point(13), self.point(21))
            }
            kind::REGION => {
                let outline = self.outlines().into_iter().next().unwrap_or_default();
                let points = outline.step_by(16);
                points
                    .map(|at| (self.double(at) as i32, self.double(at + 8) as i32))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn is_locked(&self) -> bool {
        let flags = self
            .main()
            .get(1..3)
            .map_or(UNLOCKED, |b| u16::from_le_bytes([b[0], b[1]]));
        flags & UNLOCKED == 0
    }

    /// Where a pad is, in mils.
    pub(crate) fn middle(&self) -> [f64; 2] {
        [self.int(13), self.int(17)].map(|v| f64::from(v) / 10_000.0)
    }

    /// How far a pad is turned, in degrees.
    pub(super) fn angle(&self) -> f64 {
        self.double(52)
    }

    /// Both ends of a track, in mils.
    /// The width of a track, in mils.
    pub(crate) fn track_width(&self) -> f64 {
        f64::from(self.int(29)) / 10_000.0
    }

    pub(crate) fn ends(&self) -> [[f64; 2]; 2] {
        let point = |at: usize| [self.int(at), self.int(at + 4)].map(|v| f64::from(v) / 10_000.0);
        [point(13), point(21)]
    }

    pub(crate) fn set_end(&mut self, end: usize, at: [f64; 2]) {
        self.put_point(13 + 8 * end, at);
    }

    /// The object as something to line up: its position, first end or first corner goes on the
    /// grid.
    pub fn unit(&self) -> Unit {
        let at = match self.kind() {
            kind::REGION | kind::BODY => self.first_corner(),
            _ => Some(self.point(13)),
        };
        match at {
            Some(at) => Unit::at(at, self.is_locked()),
            None => Unit {
                locked: self.is_locked(),
                ..Unit::default()
            },
        }
    }

    fn first_corner(&self) -> Option<At> {
        let at = self.outlines().into_iter().find(|o| !o.is_empty())?.start;
        Some((self.double(at) as i32, self.double(at + 8) as i32))
    }

    pub fn reshape(&mut self, handle: usize, to: At) -> Outcomes<()> {
        let handles = self.handles();
        let Some(&from) = handles.get(handle) else {
            return Err(Fault::Missing);
        };
        match self.kind() {
            kind::TRACK => self.put_raw_point(13 + 8 * handle, to),
            kind::ARC => {
                let center = self.point(13);
                match handle {
                    0 => self.put(21, &handles::distance(center, to).to_le_bytes()),
                    1 => self.put(25, &handles::angle(center, to).to_le_bytes()),
                    _ => self.put(33, &handles::angle(center, to).to_le_bytes()),
                }
            }
            kind::FILL => {
                let (a, b) = (self.point(13), self.point(21));
                let (low, high) = handles::reshape_area(a, b, handle, to);
                self.put_raw_point(13, low);
                self.put_raw_point(21, high);
            }
            _ => {
                // Outlines may repeat their first point at the end, which has to move along.
                let outline = self.outlines().into_iter().next().unwrap_or_default();
                let last = handles.len() - 1;
                let closed = handles[0] == handles[last] && (handle == 0 || handle == last);
                for (i, at) in outline.step_by(16).enumerate() {
                    if i == handle || closed && handles[i] == from && (i == 0 || i == last) {
                        self.put(at, &f64::from(to.0).to_le_bytes());
                        self.put(at + 8, &f64::from(to.1).to_le_bytes());
                    }
                }
            }
        }
        Ok(())
    }

    // Fields.

    pub fn set_field(&mut self, key: &str, value: &FieldValue) -> Outcomes<()> {
        let unknown = || Err(Fault::Field(key.to_owned()));
        if self.main().len() < 13 {
            return unknown();
        }
        let kind = self.kind();
        match (key, value) {
            ("Layer", FieldValue::Choice(layer)) => return self.set_layer(*layer),
            ("Locked", FieldValue::Flag(on)) => self.set_flag(UNLOCKED, !on),
            ("Keepout", FieldValue::Flag(on)) => self.set_keepout(*on),
            (
                "KeepoutVias" | "KeepoutTracks" | "KeepoutCopper" | "KeepoutSmdPads"
                | "KeepoutThPads",
                FieldValue::Flag(on),
            ) => return self.set_restriction(key, *on),
            ("TentedTop", FieldValue::Flag(on)) => self.set_flag(TENTED_TOP, *on),
            ("TentedBottom", FieldValue::Flag(on)) => self.set_flag(TENTED_BOTTOM, *on),
            _ => {
                let known = match kind {
                    kind::PAD => self.set_pad(key, value),
                    kind::VIA => self.set_via(key, value),
                    kind::REGION | kind::BODY => self.set_in_params(key, value),
                    _ => self.set_plain(key, value),
                };
                return if known { Ok(()) } else { unknown() };
            }
        }
        Ok(())
    }

    /// Keeps everything out, or nothing. Newer records say after the layer what they keep out.
    fn set_keepout(&mut self, on: bool) {
        self.set_flag(KEEPOUT, on);
        let kept = if on { KEEPS_OUT_EVERYTHING } else { 0 };
        if self.kind() == kind::REGION {
            self.change_params(|p| {
                p.remove("KEEPOUTRESTRICTIONS");
                if on {
                    p.set("KEEPOUTRESTRICTIONS", &kept.to_string());
                }
            });
        } else if let Some(at) = self.newer_layer().map(|at| at + 4)
            && self.main().len() >= at + 4
        {
            self.put(at, &kept.to_le_bytes());
        }
    }

    /// Keeps one kind of thing out or lets it in, and leaves the others as they are.
    fn set_restriction(&mut self, key: &str, on: bool) -> Outcomes<()> {
        let bit = match key {
            "KeepoutVias" => 1,
            "KeepoutTracks" => 2,
            "KeepoutCopper" => 4,
            "KeepoutSmdPads" => 8,
            _ => 16,
        };
        let change = |old: u32| if on { old | bit } else { old & !bit };
        if self.kind() == kind::REGION {
            self.change_params(|p| {
                let old = p.get("KEEPOUTRESTRICTIONS");
                let old = old.and_then(|b| b.trim().parse().ok());
                let new = change(old.unwrap_or(KEEPS_OUT_EVERYTHING));
                p.set("KEEPOUTRESTRICTIONS", &new.to_string());
            });
            return Ok(());
        }
        let at = self.newer_layer().map(|at| at + 4);
        let at = at.filter(|at| self.kind() != kind::TEXT && self.main().len() >= at + 4);
        // Records of older files have no place for it.
        let at = at.ok_or_else(|| Fault::Field(key.to_owned()))?;
        let old = self.int(at) as u32;
        self.put(at, &change(old).to_le_bytes());
        Ok(())
    }

    /// Marks a region as a teardrop.
    pub fn mark_teardrop(&mut self) {
        self.set_flag(TEARDROP, true);
    }

    fn set_flag(&mut self, bit: u16, on: bool) {
        let flags = u16::from_le_bytes([self.main()[1], self.main()[2]]);
        let flags = if on { flags | bit } else { flags & !bit };
        self.put(1, &flags.to_le_bytes());
    }

    fn put_point(&mut self, at: usize, [x, y]: [f64; 2]) {
        self.put(at, &raw(x).to_le_bytes());
        self.put(at + 4, &raw(y).to_le_bytes());
    }

    /// Tracks, arcs, fills and texts, whose fields each have one place.
    fn set_plain(&mut self, key: &str, value: &FieldValue) -> bool {
        match (self.kind(), key, value) {
            (kind::TRACK, "Start", FieldValue::Point(at)) => self.put_point(13, *at),
            (kind::TRACK, "End", FieldValue::Point(at)) => self.put_point(21, *at),
            (kind::ARC | kind::TEXT, "Location", FieldValue::Point(at)) => {
                self.put_point(13, *at);
            }
            (kind::FILL, "Corner1", FieldValue::Point(at)) => self.put_point(13, *at),
            (kind::FILL, "Corner2", FieldValue::Point(at)) => self.put_point(21, *at),
            (_, _, FieldValue::Length(mils)) => {
                let at = match (self.kind(), key) {
                    (kind::TRACK, "Width") => 29,
                    (kind::ARC, "Radius") => 21,
                    (kind::ARC, "Width") => 41,
                    (kind::TEXT, "Height") => 21,
                    (kind::TEXT, "StrokeWidth") => 36,
                    _ => return false,
                };
                self.put(at, &raw(*mils).to_le_bytes());
            }
            (_, _, FieldValue::Angle(degrees)) => {
                let at = match (self.kind(), key) {
                    (kind::ARC, "StartAngle") => 25,
                    (kind::ARC, "EndAngle") => 33,
                    (kind::FILL, "Rotation") => 29,
                    (kind::TEXT, "Rotation") => 27,
                    _ => return false,
                };
                self.put(at, &degrees.to_le_bytes());
            }
            (kind::TEXT, "Mirrored", FieldValue::Flag(on)) => self.put(35, &[u8::from(*on)]),
            _ => return false,
        }
        if self.kind() == kind::FILL {
            self.sort_corners();
        }
        true
    }

    fn set_via(&mut self, key: &str, value: &FieldValue) -> bool {
        match (key, value) {
            ("Location", FieldValue::Point(at)) => self.put_point(13, *at),
            ("HoleSize", FieldValue::Length(mils)) => self.put(25, &raw(*mils).to_le_bytes()),
            ("Diameter", FieldValue::Length(mils)) => {
                self.put(21, &raw(*mils).to_le_bytes());
                // The same on all layers, unless the via says otherwise.
                if self.main().len() >= 203 && self.main()[74] == 0 {
                    fill_ints(self.main_mut(), 75..203, raw(*mils));
                }
            }
            _ => return false,
        }
        true
    }

    fn set_pad(&mut self, key: &str, value: &FieldValue) -> bool {
        // Pads with different shapes on different layers would need all of them.
        if matches!(key, "SizeX" | "SizeY" | "Shape" | "Corner") && !self.is_simple() {
            return false;
        }
        match (key, value) {
            ("Designator", FieldValue::Text(text)) => self.0.blocks[0].data = pascal(text),
            ("Location", FieldValue::Point(at)) => self.put_point(13, *at),
            ("Rotation", FieldValue::Angle(degrees)) => {
                self.put(52, &turned(*degrees).to_le_bytes());
            }
            ("SizeX", FieldValue::Length(mils)) => self.set_size([raw(*mils), self.size()[1]]),
            ("SizeY", FieldValue::Length(mils)) => self.set_size([self.size()[0], raw(*mils)]),
            ("Shape", FieldValue::Choice(shape)) => self.set_shape(*shape),
            ("Corner", FieldValue::Choice(percent)) => {
                self.set_corner((*percent).clamp(0, 100) as u8);
            }
            ("HoleSize", FieldValue::Length(mils)) => self.put(45, &raw(*mils).to_le_bytes()),
            ("Plated", FieldValue::Flag(on)) => self.put(60, &[u8::from(*on)]),
            ("HoleShape", FieldValue::Choice(shape)) => {
                let hole = self.int(45);
                let stack = self.stack_mut();
                stack[stack::HOLE_SHAPE] = *shape as u8;
                if int(stack, stack::HOLE_LENGTH) < hole {
                    put(stack, stack::HOLE_LENGTH, &hole.to_le_bytes());
                }
            }
            ("HoleLength", FieldValue::Length(mils)) => {
                put(
                    self.stack_mut(),
                    stack::HOLE_LENGTH,
                    &raw(*mils).to_le_bytes(),
                );
            }
            // The mode says whether the rules or the value count.
            ("SolderMask", FieldValue::Length(mils)) if self.main().len() >= 103 => {
                self.put(90, &raw(*mils).to_le_bytes());
                self.put(102, &[2]);
            }
            ("PasteMask", FieldValue::Length(mils)) if self.main().len() >= 103 => {
                self.put(86, &raw(*mils).to_le_bytes());
                self.put(101, &[2]);
            }
            _ => return false,
        }
        true
    }

    fn set_in_params(&mut self, key: &str, value: &FieldValue) -> bool {
        match (self.kind(), key, value) {
            (kind::REGION, "Kind", FieldValue::Choice(number))
                if matches!(number, 0 | 1 | 3 | 4) =>
            {
                self.change_params(|p| match *number {
                    3 => {
                        p.set("KIND", "0");
                        p.set("ISBOARDCUTOUT", "TRUE");
                    }
                    other => {
                        p.set("KIND", &other.to_string());
                        if p.has("ISBOARDCUTOUT") {
                            p.set("ISBOARDCUTOUT", "FALSE");
                        }
                    }
                });
            }
            (kind::BODY, "STANDOFFHEIGHT" | "OVERALLHEIGHT", FieldValue::Length(mils)) => {
                self.change_params(|p| {
                    p.set(key, &mil(*mils));
                    // One that is only an outline with a height says it twice.
                    let own = match key {
                        "OVERALLHEIGHT" => "MODEL.EXTRUDED.MAXZ",
                        _ => "MODEL.EXTRUDED.MINZ",
                    };
                    if p.get("MODEL.MODELTYPE").as_deref() == Some("0") && p.has(own) {
                        p.set(own, &mil(*mils));
                    }
                });
            }
            (
                kind::BODY,
                "MODEL.3D.ROTX" | "MODEL.3D.ROTY" | "MODEL.3D.ROTZ",
                FieldValue::Angle(to),
            ) if self.has_step() => {
                self.change_params(|p| p.set(key, &format!("{:.3}", turned(*to))));
            }
            _ => return false,
        }
        true
    }
}

/// A length as fields have it.
pub(crate) fn mil(mils: f64) -> String {
    let text = format!("{mils:.4}");
    format!("{}mil", text.trim_end_matches('0').trim_end_matches('.'))
}

/// Moves a body's 3D model along with its outline.
fn move_model(params: &mut Params, motion: Motion) {
    let length = |key: &str| {
        let text = params.get(key)?;
        text.trim().trim_end_matches("mil").parse::<f64>().ok()
    };
    if let (Some(x), Some(y)) = (length("MODEL.2D.X"), length("MODEL.2D.Y")) {
        let units = 10_000.0;
        let (x, y) = motion.exact((x * units, y * units));
        params.set("MODEL.2D.X", &mil(x / units));
        params.set("MODEL.2D.Y", &mil(y / units));
    }
    if matches!(motion, Motion::Move { .. }) {
        return;
    }
    // The outline is stored turned, so that only the texture and a real model have an angle.
    let angle = |key: &str| params.get(key)?.trim().parse::<f64>().ok();
    let plain = |angle: f64| match motion {
        Motion::FlipX { .. } => 180.0 - angle,
        Motion::FlipY { .. } => -angle,
        _ => angle + motion.degrees(),
    };
    let (texture, model) = (angle("TEXTUREROTATION"), angle("MODEL.3D.ROTZ"));
    let is_model = params.get("MODEL.MODELTYPE").as_deref() == Some("1");
    if let Some(texture) = texture {
        let flips = matches!(motion, Motion::FlipX { .. } | Motion::FlipY { .. });
        let half = if flips { 180.0 } else { 0.0 };
        params.set(
            "TEXTUREROTATION",
            &scientific(turned(plain(texture) + half)),
        );
    }
    if let Some(model) = model.filter(|_| is_model) {
        params.set("MODEL.3D.ROTZ", &format!("{:.3}", turned(plain(model))));
    }
}

/// A number as fields have it: ` 2.70000000000000E+0002`.
pub(crate) fn scientific(value: f64) -> String {
    let text = format!("{value:.14E}");
    let (digits, power) = text.split_once('E').unwrap_or((&text, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let sign = if power < 0 { '-' } else { '+' };
    let space = if value < 0.0 { "" } else { " " };
    format!("{space}{digits}E{sign}{:04}", power.abs())
}

fn int(data: &[u8], at: usize) -> i32 {
    let bytes = data.get(at..at + 4);
    bytes.map_or(0, |b| i32::from_le_bytes(b.try_into().unwrap_or_default()))
}

/// Changes bytes, or nothing if the record is too short to have them.
fn put(data: &mut [u8], at: usize, bytes: &[u8]) {
    if let Some(place) = data.get_mut(at..at + bytes.len()) {
        place.copy_from_slice(bytes);
    }
}

fn fill_ints(data: &mut [u8], range: Range<usize>, value: i32) {
    for at in range.step_by(4) {
        put(data, at, &value.to_le_bytes());
    }
}
