//! Pins in symbol libraries: binary records, with more data in streams beside them.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use altium_io::{Layout, Params, Record, Records};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

/// Whole grid units are 10 mils. Records store them apart from the rest.
pub const UNIT: i32 = 100_000;

const HIDDEN: u8 = 0x04;
const SHOW_NAME: u8 = 0x08;
const SHOW_DESIGNATOR: u8 = 0x10;
/// Set on nearly every pin in the samples. Its meaning is unknown.
const USUAL: u8 = 0x20;

/// A pin's record, taken apart. Every byte is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    /// Record type and a byte that is always 0.
    head: [u8; 5],
    pub part: i16,
    pub display_mode: u8,
    /// Inner edge, outer edge, inside and outside.
    pub symbols: [u8; 4],
    pub description: Vec<u8>,
    pub formal_type: u8,
    pub electrical: u8,
    /// Orientation in the low two bits, then what is shown.
    pub flags: u8,
    pub length: i16,
    pub x: i16,
    pub y: i16,
    pub color: i32,
    pub name: Vec<u8>,
    pub designator: Vec<u8>,
    /// Swap group, part and sequence, and default value.
    pub rest: [Vec<u8>; 3],
}

impl Pin {
    /// A new pin as Altium makes it: passive, 30 units long, with its name and number shown.
    pub fn new(part: i16) -> Self {
        Self {
            head: [2, 0, 0, 0, 0],
            part,
            display_mode: 0,
            symbols: [0; 4],
            description: Vec::new(),
            formal_type: 1,
            electrical: 4,
            flags: USUAL | SHOW_NAME | SHOW_DESIGNATOR,
            length: 30,
            x: 0,
            y: 0,
            color: 0,
            name: Vec::new(),
            designator: Vec::new(),
            rest: [Vec::new(), b"|&|".to_vec(), Vec::new()],
        }
    }

    /// `None` if the bytes don't fit the layout exactly.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader(bytes);
        let pin = Self {
            head: reader.array()?,
            part: i16::from_le_bytes(reader.array()?),
            display_mode: reader.byte()?,
            symbols: reader.array()?,
            description: reader.text()?,
            formal_type: reader.byte()?,
            electrical: reader.byte()?,
            flags: reader.byte()?,
            length: i16::from_le_bytes(reader.array()?),
            x: i16::from_le_bytes(reader.array()?),
            y: i16::from_le_bytes(reader.array()?),
            color: i32::from_le_bytes(reader.array()?),
            name: reader.text()?,
            designator: reader.text()?,
            rest: [reader.text()?, reader.text()?, reader.text()?],
        };
        reader.0.is_empty().then_some(pin)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.head.to_vec();
        out.extend(self.part.to_le_bytes());
        out.push(self.display_mode);
        out.extend(self.symbols);
        text(&mut out, &self.description);
        out.extend([self.formal_type, self.electrical, self.flags]);
        out.extend([self.length, self.x, self.y].map(i16::to_le_bytes).concat());
        out.extend(self.color.to_le_bytes());
        for value in [&self.name, &self.designator].into_iter().chain(&self.rest) {
            text(&mut out, value);
        }
        out
    }

    /// Quarter turns counterclockwise from pointing right.
    pub fn orientation(&self) -> u8 {
        self.flags & 3
    }

    pub fn set_orientation(&mut self, quarters: u8) {
        self.flags = self.flags & !3 | quarters & 3;
    }

    fn set_flag(&mut self, flag: u8, on: bool) {
        self.flags = if on {
            self.flags | flag
        } else {
            self.flags & !flag
        };
    }

    pub fn set_hidden(&mut self, on: bool) {
        self.set_flag(HIDDEN, on);
    }

    pub fn is_hidden(&self) -> bool {
        self.flags & HIDDEN != 0
    }

    pub fn shows_name(&self) -> bool {
        self.flags & SHOW_NAME != 0
    }

    pub fn shows_designator(&self) -> bool {
        self.flags & SHOW_DESIGNATOR != 0
    }

    pub fn show_name(&mut self, on: bool) {
        self.set_flag(SHOW_NAME, on);
    }

    pub fn show_designator(&mut self, on: bool) {
        self.set_flag(SHOW_DESIGNATOR, on);
    }
}

/// Texts have a length byte. Longer ones are cut, because the record has no room for them.
fn text(out: &mut Vec<u8>, value: &[u8]) {
    let value = &value[..value.len().min(255)];
    out.push(value.len() as u8);
    out.extend_from_slice(value);
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.array::<1>().map(|b| b[0])
    }

    fn text(&mut self) -> Option<Vec<u8>> {
        let length = self.byte()?;
        let (taken, rest) = self.0.split_at_checked(length.into())?;
        self.0 = rest;
        Some(taken.to_vec())
    }
}

/// What the streams beside `Data` say about one pin: packed contents by stream name.
pub type Extras = BTreeMap<String, Vec<u8>>;

/// Marks the start of an entry in these streams.
const ENTRY: u8 = 0xD0;

/// Splits a stream such as `PinFrac`, whose entries are named by the position of their pin.
/// `None` if it has another layout.
pub fn read_extras(name: &str, stream: &[u8], pins: &mut [Extras]) -> Option<()> {
    let records = Records::parse(Layout::Blocks, stream)?;
    let (header, entries) = records.items.split_first()?;
    header.params()?.get("HEADER").filter(|h| h == name)?;
    for entry in entries {
        let data = &entry.blocks[0].data;
        let (&ENTRY, rest) = data.split_first()? else {
            return None;
        };
        let (&length, rest) = rest.split_first()?;
        let (position, packed) = rest.split_at_checked(length.into())?;
        let position: usize = std::str::from_utf8(position).ok()?.parse().ok()?;
        pins.get_mut(position)?
            .insert(name.to_owned(), packed.to_vec());
    }
    Some(())
}

/// The opposite of [`read_extras`]. `None` if no pin has an entry, because Altium leaves the
/// stream out then.
pub fn write_extras(name: &str, pins: &[&Extras]) -> Option<Vec<u8>> {
    let entries = pins
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((i, e.get(name)?)));
    let mut items: Vec<_> = entries
        .map(|(position, packed)| {
            let position = position.to_string();
            let start = [&[ENTRY, position.len() as u8], position.as_bytes()].concat();
            Record::binary([&start, &packed[..]].concat())
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let header = format!("|HEADER={name}|Weight={}\0", items.len());
    items.insert(0, Record::from_params(&Params::parse(header.as_bytes())));
    Some(
        Records {
            layout: Layout::Blocks,
            items,
        }
        .to_bytes(),
    )
}

const FRACTIONS: &str = "PinFrac";

/// The parts of a pin's X, Y and length that aren't whole units.
pub fn fractions(extras: &Extras) -> [i32; 3] {
    let unpack = |packed: &Vec<u8>| -> Option<[i32; 3]> {
        let mut data = Vec::new();
        ZlibDecoder::new(packed.get(4..)?)
            .take(64)
            .read_to_end(&mut data)
            .ok()?;
        let (values, _) = data.as_chunks::<4>();
        let values = values.get(..3)?.iter().map(|v| i32::from_le_bytes(*v));
        values.collect::<Vec<_>>().try_into().ok()
    };
    extras.get(FRACTIONS).and_then(unpack).unwrap_or_default()
}

pub fn set_fractions(extras: &mut Extras, values: [i32; 3]) {
    if values == fractions(extras) {
        return;
    }
    if values == [0; 3] {
        extras.remove(FRACTIONS);
        return;
    }
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    // Writing to memory can't fail.
    let packed = packer
        .write_all(&values.map(i32::to_le_bytes).concat())
        .and_then(|()| packer.finish())
        .expect("packing in memory");
    let length = (packed.len() as i32).to_le_bytes();
    extras.insert(FRACTIONS.to_owned(), [&length, &packed[..]].concat());
}

/// Splits a length into whole units and the rest, both with its sign.
pub fn split(value: i32) -> (i32, i32) {
    (value / UNIT, value % UNIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_keep_every_byte() {
        let mut pin = Pin::new(1);
        pin.name = b"PA0".to_vec();
        pin.set_orientation(2);
        let bytes = pin.to_bytes();
        assert_eq!(Pin::parse(&bytes), Some(pin));
        assert_eq!(Pin::parse(&bytes[..bytes.len() - 1]), None);
        assert_eq!(Pin::parse(&[&bytes[..], &[0]].concat()), None);
    }

    #[test]
    fn extras_follow_their_pins() {
        let mut pins = vec![Extras::new(), Extras::new(), Extras::new()];
        set_fractions(&mut pins[2], [5, -50_000, 0]);
        let stream = write_extras("PinFrac", &pins.iter().collect::<Vec<_>>()).unwrap();
        // The first pin is gone, so the third becomes the second.
        let shorter = write_extras("PinFrac", &[&pins[1], &pins[2]]).unwrap();
        let mut back = vec![Extras::new(); 2];
        read_extras("PinFrac", &shorter, &mut back).unwrap();
        assert_eq!(fractions(&back[1]), [5, -50_000, 0]);
        let mut again = vec![Extras::new(); 3];
        read_extras("PinFrac", &stream, &mut again).unwrap();
        assert_eq!(again, pins);
        assert_eq!(read_extras("Other", &stream, &mut again), None);
    }
}
