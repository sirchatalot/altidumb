//! The storage of one footprint in a `.PcbLib` file, taken apart for changing it.
//!
//! Objects are binary records in the `Data` stream. Other streams say more about some of them, by
//! their position in `Data`: ids, mask settings, and the full text of strings.

mod check;
pub(crate) mod model;
mod new;
pub(crate) mod shape;

use std::collections::BTreeMap;

use altium_io::{Layout, Params, Record, Records};

pub use model::{Stance, StepModel};
pub(crate) use new::{build, guid, guid_text};
pub(crate) use shape::{ROUND, ROUNDED_RECTANGLE, Shape, mil, region_layer_name, scientific};

use crate::edit::{Fault, FieldValue};
use crate::library::{Outcomes, Streams};
use crate::symbol::unique_id;

const IDS: &str = "UniqueIDPrimitiveInformation";
const EXTENDED: &str = "ExtendedPrimitiveInformation";
const GUIDS: &str = "PrimitiveGuids";
/// What the footprint itself is called in the list of guids.
const WHOLE: u32 = 85;

/// Types of records.
pub(crate) mod kind {
    pub const ARC: u8 = 1;
    pub const PAD: u8 = 2;
    pub const VIA: u8 = 3;
    pub const TRACK: u8 = 4;
    pub const TEXT: u8 = 5;
    pub const FILL: u8 = 6;
    pub const REGION: u8 = 11;
    pub const BODY: u8 = 12;
}

/// An object with what the other streams say about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub shape: Shape,
    /// From [`IDS`] and [`EXTENDED`], without the object's position.
    ids: Vec<Vec<u8>>,
    extended: Vec<Vec<u8>>,
    guids: Vec<[u8; 16]>,
    /// The text of a string. The record itself has only its first letters, in an old encoding.
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Footprint {
    name: Record,
    pub objects: Vec<Object>,
    /// Name, height and description.
    pub params: ParamBytes,
    /// Guids of the footprint itself.
    guids: Vec<[u8; 16]>,
    /// Which of the other streams there are.
    has: [bool; 3],
    /// A stream with a layout we don't know. Objects can't be added or removed then, because we
    /// couldn't keep it in step.
    unknown: Option<String>,
}

/// The list of guids has other numbers for some kinds of objects.
fn guid_kind(kind: u8) -> u32 {
    match kind {
        kind::REGION => 89,
        kind::BODY => 90,
        other => u32::from(other),
    }
}

/// The bytes of the `Parameters` stream, which is one block of fields.
type ParamBytes = Vec<u8>;

fn block(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_le_bytes(), bytes].concat()
}

/// Fields of a stream that is one block of text.
fn fields_of(stream: &[u8]) -> Option<Params> {
    let length = u32::from_le_bytes(*stream.first_chunk()?) as usize;
    (stream.len() == 4 + length).then(|| Params::parse(&stream[4..]))
}

/// How a text is written where any letter has to be possible.
fn letters(text: &str) -> String {
    let codes: Vec<_> = text.encode_utf16().map(|c| c.to_string()).collect();
    codes.join(",")
}

fn text_of(letters: &str) -> Option<String> {
    let codes = letters.split(',').filter(|c| !c.is_empty());
    let codes: Option<Vec<u16>> = codes.map(|c| c.trim().parse().ok()).collect();
    String::from_utf16(&codes?).ok()
}

/// Reads a stream of fields about objects: for each, the object's position and the bytes.
fn read_list(stream: &[u8], count: usize) -> Option<Vec<Vec<Vec<u8>>>> {
    let mut lists = vec![Vec::new(); count];
    for record in Records::parse(Layout::Blocks, stream)?.items {
        let position: usize = record.params()?.get("PRIMITIVEINDEX")?.parse().ok()?;
        lists.get_mut(position)?.push(record.blocks[0].data.clone());
    }
    Some(lists)
}

/// Writes such a stream, with every position as it is now, and says how many entries it has.
fn write_list<'a>(lists: impl Iterator<Item = &'a Vec<Vec<u8>>>) -> (Vec<u8>, u32) {
    let (mut out, mut count) = (Vec::new(), 0);
    for (position, list) in lists.enumerate() {
        for entry in list {
            let mut params = Params::parse(entry);
            params.set("PRIMITIVEINDEX", &position.to_string());
            out.extend(block(&params.to_bytes()));
            count += 1;
        }
    }
    (out, count)
}

impl Footprint {
    pub fn load(streams: &Streams) -> Outcomes<Self> {
        let data = streams.get("Data").ok_or(Fault::Unreadable)?;
        let records = Records::parse(Layout::Footprint, data).ok_or(Fault::Unreadable)?;
        let mut records = records.items.into_iter();
        let name = records.next().ok_or(Fault::Unreadable)?;
        let mut footprint = Self {
            name,
            objects: records
                .map(|record| Object {
                    shape: Shape(record),
                    ids: Vec::new(),
                    extended: Vec::new(),
                    guids: Vec::new(),
                    text: None,
                })
                .collect(),
            params: streams.get("Parameters").cloned().unwrap_or_default(),
            guids: Vec::new(),
            has: [IDS, EXTENDED, GUIDS].map(|s| streams.contains_key(&format!("{s}/Data"))),
            unknown: None,
        };
        footprint.read_texts(streams).ok_or(Fault::Unreadable)?;
        let known = footprint.read_lists(streams);
        // Writing everything again has to give what was read, or we have misunderstood something.
        let written = footprint.streams();
        let expected = streams
            .iter()
            .find(|(name, data)| *name != "Parameters" && written.get(*name) != Some(data));
        footprint.unknown = match (known, expected) {
            (Some(()), None) => None,
            (_, Some((name, _))) => Some(name.clone()),
            (None, None) => Some(IDS.to_owned()),
        };
        Ok(footprint)
    }

    fn read_texts(&mut self, streams: &Streams) -> Option<()> {
        let wide = streams.get("WideStrings").and_then(|s| fields_of(s));
        for object in &mut self.objects {
            if object.shape.kind() != kind::TEXT {
                continue;
            }
            let position = object.shape.wide_text();
            let found = position.and_then(|p| wide.as_ref()?.get(&format!("ENCODEDTEXT{p}")));
            object.text = match found {
                Some(letters) => text_of(&letters),
                None => object.shape.narrow_text(),
            };
            object.text.as_ref()?;
        }
        Some(())
    }

    fn read_lists(&mut self, streams: &Streams) -> Option<()> {
        let count = self.objects.len();
        let list = |name: &str| match streams.get(&format!("{name}/Data")) {
            Some(stream) => read_list(stream, count),
            None => Some(vec![Vec::new(); count]),
        };
        let (ids, extended) = (list(IDS)?, list(EXTENDED)?);
        for (object, (ids, extended)) in self.objects.iter_mut().zip(ids.into_iter().zip(extended))
        {
            (object.ids, object.extended) = (ids, extended);
        }
        let guids = streams.get(&format!("{GUIDS}/Data"));
        let (entries, rest) = guids.map_or(&[][..], Vec::as_slice).as_chunks::<24>();
        if !rest.is_empty() {
            return None;
        }
        for entry in entries {
            let word = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| entry[at + i]));
            let guid = *entry.last_chunk()?;
            if word(0) == WHOLE {
                self.guids.push(guid);
            } else {
                self.objects.get_mut(word(4) as usize)?.guids.push(guid);
            }
        }
        Some(())
    }

    /// Everything but `Parameters`, which is changed directly.
    fn streams(&self) -> Streams {
        let mut streams = Streams::new();
        let count = |n: u32| n.to_le_bytes().to_vec();
        let mut items = vec![self.name.clone()];
        let mut wide = Params::parse(b"\0");
        let mut texts = 0;
        for object in &self.objects {
            let mut shape = object.shape.clone();
            if let Some(text) = &object.text {
                shape.set_wide_text(texts);
                wide.set(&format!("ENCODEDTEXT{texts}"), &letters(text));
                texts += 1;
            }
            items.push(shape.0);
        }
        let layout = Layout::Footprint;
        streams.insert("Data".to_owned(), Records { layout, items }.to_bytes());
        streams.insert("Header".to_owned(), count(self.objects.len() as u32));
        streams.insert("WideStrings".to_owned(), block(&wide.to_bytes()));
        let mut list = |name: &str, (data, entries): (Vec<u8>, u32)| {
            streams.insert(format!("{name}/Data"), data);
            streams.insert(format!("{name}/Header"), count(entries));
        };
        if self.has[0] {
            list(IDS, write_list(self.objects.iter().map(|o| &o.ids)));
        }
        if self.has[1] {
            list(
                EXTENDED,
                write_list(self.objects.iter().map(|o| &o.extended)),
            );
        }
        if self.has[2] {
            let whole = self.guids.iter().map(|g| (WHOLE, 0, g));
            let objects = self.objects.iter().enumerate().flat_map(|(i, o)| {
                let kind = guid_kind(o.shape.kind());
                o.guids.iter().map(move |g| (kind, i as u32, g))
            });
            let entries: Vec<_> = whole
                .chain(objects)
                .map(|(kind, position, guid)| {
                    [&kind.to_le_bytes()[..], &position.to_le_bytes(), guid].concat()
                })
                .collect();
            list(GUIDS, (entries.concat(), entries.len() as u32));
        }
        streams
    }

    /// The streams that have to change to turn `before` into this footprint.
    pub fn changes(&self, before: &Self) -> BTreeMap<String, Option<Vec<u8>>> {
        let (old, new) = (before.streams(), self.streams());
        let mut changes: BTreeMap<_, _> = new
            .into_iter()
            .filter(|(name, data)| old.get(name) != Some(data))
            .map(|(name, data)| (name, Some(data)))
            .collect();
        if self.params != before.params {
            changes.insert("Parameters".to_owned(), Some(self.params.clone()));
        }
        changes
    }

    fn check_objects_can_change(&self) -> Outcomes<()> {
        match &self.unknown {
            Some(name) => Err(Fault::PinStream(name.clone())),
            None => Ok(()),
        }
    }

    /// Gives a new footprint its objects, with everything that is known about them.
    pub fn fill(&mut self, objects: Vec<Object>) {
        self.has[1] = objects.iter().any(|o| !o.extended.is_empty());
        self.objects = objects;
    }

    /// Adds objects on top of the others and returns their records.
    pub fn draw(&mut self, objects: Vec<Object>) -> Outcomes<Vec<usize>> {
        self.check_objects_can_change()?;
        let first = self.objects.len();
        self.objects.extend(objects.into_iter().map(|mut object| {
            if self.has[2] {
                object.guids = vec![new::guid()];
            }
            object.ids = if self.has[0] {
                object.shape.id_name().map(new_id).into_iter().collect()
            } else {
                Vec::new()
            };
            object
        }));
        // Record 0 is the footprint's name.
        Ok((first + 1..=self.objects.len()).collect())
    }

    /// Removes objects by their records.
    pub fn remove(&mut self, records: &[usize]) -> Outcomes<()> {
        self.check_objects_can_change()?;
        let mut record = 0;
        self.objects.retain(|_| {
            record += 1;
            !records.contains(&record)
        });
        Ok(())
    }

    pub fn object(&mut self, record: usize) -> Outcomes<&mut Object> {
        let object = record.checked_sub(1).and_then(|i| self.objects.get_mut(i));
        object.ok_or(Fault::Missing)
    }

    /// A field of the footprint itself.
    pub fn param(&self, key: &str) -> Option<String> {
        fields_of(&self.params)?.get(key)
    }

    pub fn set_param(&mut self, key: &str, value: &str) {
        let mut params = fields_of(&self.params).unwrap_or_else(|| Params::parse(b"\0"));
        params.set(key, value);
        self.params = block(&params.to_bytes());
    }

    pub fn set_name(&mut self, name: &str) {
        self.set_param("PATTERN", name);
        self.name.blocks[0].data = shape::pascal(name);
    }

    pub fn pads(&self) -> usize {
        let pads = self.objects.iter();
        pads.filter(|o| o.shape.kind() == kind::PAD).count()
    }

    pub fn blank(name: &str) -> Streams {
        let fields = "|PATTERN=|HEIGHT=0mil|DESCRIPTION=|ITEMGUID=|REVISIONGUID=\0";
        let mut footprint = Self {
            name: Record::binary(Vec::new()),
            objects: Vec::new(),
            params: block(fields.as_bytes()),
            guids: Vec::new(),
            has: [false; 3],
            unknown: None,
        };
        footprint.name.blocks[0].flag = 0;
        footprint.set_name(name);
        let mut streams = footprint.streams();
        streams.insert("Parameters".to_owned(), footprint.params);
        streams
    }
}

fn new_id(object: &str) -> Vec<u8> {
    let id = unique_id();
    format!("|PRIMITIVEINDEX=0|PRIMITIVEOBJECTID={object}|UNIQUEID={id}\0").into_bytes()
}

impl Object {
    /// An object of a board, with what the board says about it in its list of other settings.
    pub(crate) fn from_board(shape: Shape, text: Option<String>, extended: &[Params]) -> Self {
        Self {
            extended: extended.iter().map(Params::to_bytes).collect(),
            text,
            ..Self::new(shape)
        }
    }

    fn new(shape: Shape) -> Self {
        Self {
            shape,
            ids: Vec::new(),
            extended: Vec::new(),
            guids: Vec::new(),
            text: None,
        }
    }

    pub fn set_field(&mut self, key: &str, value: &FieldValue) -> Outcomes<()> {
        if let ("Text", FieldValue::Text(text), kind::TEXT) = (key, value, self.shape.kind()) {
            // Without any text the object would vanish.
            if text.is_empty() {
                return Err(Fault::Field("A string without text".to_owned()));
            }
            self.shape.set_narrow_text(text);
            self.text = Some(text.clone());
            return Ok(());
        }
        self.shape.set_field(key, value)
    }
}
