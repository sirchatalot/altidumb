//! Pictures on sheets. Their records only have a name and a place. The pictures themselves are bitmaps in a
//! stream of their own, by that name.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::sync::Arc;

use altium_io::{Layout, Params, Record, Records};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use super::{Group, Sheet};
use crate::edit::Fault;
use crate::library::Outcomes;
use crate::symbol::{Item, fields, raw, unique_id};

pub(crate) const STORAGE: &str = "/Storage";
const PICTURE: i32 = 30;
const ENTRY: u8 = 0xD0;

/// A picture that was chosen, to be placed.
#[derive(Clone)]
pub struct Picture {
    /// The name of its file. Altium writes the whole path, which often has somebody's name in it.
    pub name: String,
    packed: Arc<Vec<u8>>,
    bitmap: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.name, self.bitmap.len())
    }
}

impl Picture {
    /// Takes a Windows bitmap, which is what sheets have. `None` if it is something else.
    pub fn new(name: &str, bitmap: Vec<u8>) -> Option<Self> {
        if !bitmap.starts_with(b"BM") || bitmap.len() < 54 {
            return None;
        }
        let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
        packer.write_all(&bitmap).ok()?;
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let name: String = name.replace(['|', '\0'], "_").chars().take(200).collect();
        Some(Self {
            name: if name.trim().is_empty() {
                "Picture".into()
            } else {
                name
            },
            packed: Arc::new(packer.finish().ok()?),
            bitmap: Arc::new(bitmap),
        })
    }
}

impl Picture {
    /// The same picture as a PNG file. `None` for the kinds of bitmap that are hardly used any more.
    pub(crate) fn to_png(&self) -> Option<Vec<u8>> {
        let data = &self.bitmap;
        let number = |at: usize| Some(i32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        let start = usize::try_from(number(10)?).ok()?;
        let (width, height) = (number(18)?, number(22)?);
        let bytes = match (data.get(28)?, number(30)?) {
            (24, 0) => 3,
            (32, 0 | 3) => 4,
            _ => return None,
        };
        let (across, down) = (usize::try_from(width).ok()?, height.unsigned_abs() as usize);
        if across == 0 || down == 0 || across.checked_mul(down)? > 1 << 28 {
            return None;
        }
        let step = (across * bytes).next_multiple_of(4);
        let mut rows = Vec::with_capacity(across * down * 3);
        for row in 0..down {
            // Usually they start at the bottom.
            let row = if height > 0 { down - 1 - row } else { row };
            let from = start + row * step;
            for pixel in data.get(from..from + across * bytes)?.chunks_exact(bytes) {
                rows.extend([pixel[2], pixel[1], pixel[0]]);
            }
        }
        let mut made = Vec::new();
        let mut encoder = png::Encoder::new(&mut made, width as u32, down as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().ok()?.write_image_data(&rows).ok()?;
        Some(made)
    }
}

/// The name of an entry, and its packed picture.
fn entry(record: &Record) -> Option<(String, &[u8])> {
    let data = &record.blocks.first()?.data;
    let rest = data.strip_prefix(&[ENTRY])?;
    let (&length, rest) = rest.split_first()?;
    let (name, rest) = rest.split_at_checked(length.into())?;
    Some((altium::encoding::decode_utf8_or_1252(name), rest.get(4..)?))
}

/// The name with a number before its ending.
fn numbered(name: &str, number: usize) -> String {
    match name.rsplit_once('.') {
        Some((stem, ending)) => format!("{stem} ({number}).{ending}"),
        None => format!("{name} ({number})"),
    }
}

/// The stream with one more picture, and the name that it has there. The same picture isn't kept twice.
pub(crate) fn with(stream: Option<&[u8]>, picture: &Picture) -> Outcomes<(Vec<u8>, String)> {
    let empty = b"\x15\0\0\0|HEADER=Icon storage\0";
    let mut records =
        Records::parse(Layout::Blocks, stream.unwrap_or(empty)).ok_or(Fault::Unreadable)?;
    let mut names = BTreeSet::new();
    for (name, packed) in records.items.iter().filter_map(entry) {
        let mut own = Vec::new();
        let is_whole = ZlibDecoder::new(packed)
            .take(picture.bitmap.len() as u64 + 1)
            .read_to_end(&mut own);
        let is_named =
            name == picture.name || name.starts_with(picture.name.trim_end_matches(".png"));
        if is_named && is_whole.is_ok() && own == *picture.bitmap {
            return Ok((records.to_bytes(), name));
        }
        names.insert(name.to_lowercase());
    }
    let mut all = std::iter::once(picture.name.clone())
        .chain((2..).map(|number| numbered(&picture.name, number)));
    let name = all
        .find(|n| !names.contains(&n.to_lowercase()))
        .ok_or(Fault::NoName)?;
    let own = altium::encoding::encode_short(&name);
    let mut data = vec![ENTRY, own.len() as u8];
    data.extend(own);
    data.extend((picture.packed.len() as u32).to_le_bytes());
    data.extend(picture.packed.iter());
    let mut record = Record::binary(data);
    record.blocks[0].flag = 1;
    records.items.push(record);
    count(&mut records);
    Ok((records.to_bytes(), name))
}

/// The stream without some pictures, or `None` if it has none of them.
pub(crate) fn without(stream: &[u8], gone: &BTreeSet<String>) -> Option<Vec<u8>> {
    let mut records = Records::parse(Layout::Blocks, stream)?;
    let before = records.items.len();
    records
        .items
        .retain(|r| entry(r).is_none_or(|(name, _)| !gone.contains(&name)));
    if records.items.len() == before {
        return None;
    }
    count(&mut records);
    Some(records.to_bytes())
}

/// The header says how many there are, and nothing if there are none.
fn count(records: &mut Records) {
    let pictures = records.items.iter().filter(|r| entry(r).is_some()).count();
    if let Some((header, Some(mut params))) = records.items.first_mut().map(|h| {
        let params = h.params();
        (h, params)
    }) {
        match pictures {
            0 => drop(params.remove("Weight")),
            _ => fields::set(&mut params, "Weight", &pictures.to_string()),
        }
        header.set_params(&params);
    }
}

/// The record that places a picture, between two corners.
pub(crate) fn placed(name: &str, [a, b]: [[f64; 2]; 2]) -> Group {
    let mut p = Params::parse(b"|RECORD=30|IndexInSheet=1|OwnerPartId=-1\0");
    let [low, high] = [f64::min, f64::max].map(|of| [of(a[0], b[0]), of(a[1], b[1])]);
    for (key, [x, y]) in [("Location", low), ("Corner", high)] {
        fields::set_length(&mut p, &format!("{key}.X"), raw(x));
        fields::set_length(&mut p, &format!("{key}.Y"), raw(y));
    }
    for (key, value) in [("KeepAspect", "T"), ("EmbedImage", "T"), ("FileName", name)] {
        fields::set(&mut p, key, value);
    }
    fields::set(&mut p, "UniqueID", &unique_id());
    vec![Item::text(&p)]
}

impl Sheet {
    /// The names of the pictures that are placed, also those in parts.
    pub fn picture_names(&self) -> BTreeSet<String> {
        let pictures = self.items.iter().filter(|i| i.kind() == PICTURE);
        pictures
            .filter_map(|i| i.params()?.get("FileName"))
            .collect()
    }
}
