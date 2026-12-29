//! Splits a stream into records without interpreting them.

use crate::Params;

/// How the records of a stream are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Each record is one block: a length, then that many bytes. The top byte of the length is a
    /// flag, which is 1 for binary records.
    Blocks,
    /// Each record is a two-byte kind, then one block. Used by design rules.
    Kinds,
    /// Each record is a type byte, then a number of blocks that depends on the type. Used by the
    /// drawn objects on a board.
    Primitives,
    /// One block holding the footprint's name, then [`Layout::Primitives`].
    Footprint,
}

impl Layout {
    /// The layout of a stream, judging by its path. `None` if it isn't known to hold records.
    ///
    /// Symbols and footprints share the path `<name>/Data`, so the kind of library matters.
    pub fn of(path: &str, footprint_library: bool) -> Option<Self> {
        let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
        match parts[..] {
            ["FileHeader" | "Additional" | "Storage"] => Some(Self::Blocks),
            ["Rules6" | "Dimensions6", "Data"] => Some(Self::Kinds),
            [
                "Arcs6"
                | "Pads6"
                | "Vias6"
                | "Tracks6"
                | "Texts6"
                | "Fills6"
                | "Regions6"
                | "ShapeBasedRegions6"
                | "ComponentBodies6"
                | "ShapeBasedComponentBodies6",
                "Data",
            ] => Some(Self::Primitives),
            // A header, a count and a list of names. Kept whole until adding footprints needs it.
            ["Library", "Data"] => None,
            ["FileVersionInfo", "Data"] | [_, "Parameters"] => Some(Self::Blocks),
            [_, "Data"] if footprint_library => Some(Self::Footprint),
            [_, "Data"] => Some(Self::Blocks),
            _ => None,
        }
    }
}

/// How many blocks follow the type byte of a board object.
fn primitive_blocks(kind: u8) -> Option<usize> {
    match kind {
        2 => Some(6),                       // pad
        5 => Some(2),                       // text
        1 | 3 | 4 | 6 | 11 | 12 => Some(1), // arc, via, track, fill, region, body
        // Found in old footprints. What it means is unknown, but it has no contents.
        16 => Some(0),
        _ => None,
    }
}

/// One record. `head` is what comes before the first block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub head: Vec<u8>,
    pub blocks: Vec<Block>,
    /// Whether this is a text record. Binary records can contain text fields among other data, so
    /// this comes from the layout and not from the bytes.
    text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub flag: u8,
    pub data: Vec<u8>,
}

impl Record {
    /// A text record, as in schematics.
    pub fn from_params(params: &Params) -> Self {
        let block = Block {
            flag: 0,
            data: params.to_bytes(),
        };
        Self {
            head: Vec::new(),
            blocks: vec![block],
            text: true,
        }
    }

    /// A binary record of one block, as schematic libraries use for pins.
    pub fn binary(data: Vec<u8>) -> Self {
        Self {
            head: Vec::new(),
            blocks: vec![Block { flag: 1, data }],
            text: false,
        }
    }

    /// The fields of a text record, or `None` for a binary one.
    pub fn params(&self) -> Option<Params> {
        self.text.then(|| Params::parse(&self.blocks[0].data))
    }

    /// Replaces the fields of a text record. Panics on a binary one, which has none to replace.
    pub fn set_params(&mut self, params: &Params) {
        assert!(self.text, "a binary record has no fields to replace");
        self.blocks[0].data = params.to_bytes();
    }
}

/// The records of one stream, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Records {
    pub layout: Layout,
    pub items: Vec<Record>,
}

impl Records {
    /// Splits a stream. `None` if the bytes don't fit the layout exactly.
    pub fn parse(layout: Layout, bytes: &[u8]) -> Option<Self> {
        let mut rest = bytes;
        let mut items = Vec::new();
        while !rest.is_empty() {
            let (head, blocks) = match layout {
                Layout::Blocks => (0, 1),
                Layout::Kinds => (2, 1),
                Layout::Footprint if items.is_empty() => (0, 1),
                Layout::Primitives | Layout::Footprint => (1, primitive_blocks(rest[0])?),
            };
            let head = take(&mut rest, head)?.to_vec();
            let blocks: Vec<Block> = (0..blocks)
                .map(|_| take_block(&mut rest))
                .collect::<Option<_>>()?;
            let text = matches!(layout, Layout::Blocks | Layout::Kinds)
                && blocks[0].flag == 0
                && blocks[0].data.contains(&b'=');
            items.push(Record { head, blocks, text });
        }
        Some(Self { layout, items })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for record in &self.items {
            bytes.extend_from_slice(&record.head);
            for block in &record.blocks {
                let len = block.data.len() as u32 | u32::from(block.flag) << 24;
                bytes.extend_from_slice(&len.to_le_bytes());
                bytes.extend_from_slice(&block.data);
            }
        }
        bytes
    }
}

fn take<'a>(rest: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (taken, after) = rest.split_at_checked(len)?;
    *rest = after;
    Some(taken)
}

fn take_block(rest: &mut &[u8]) -> Option<Block> {
    let len = u32::from_le_bytes(take(rest, 4)?.try_into().ok()?);
    let data = take(rest, (len & 0x00FF_FFFF) as usize)?.to_vec();
    Some(Block {
        flag: (len >> 24) as u8,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_streams_are_refused() {
        let whole = [4, 0, 0, 0, b'A', b'=', b'1', 0];
        assert!(Records::parse(Layout::Blocks, &whole).is_some());
        for len in 1..whole.len() {
            assert!(Records::parse(Layout::Blocks, &whole[..len]).is_none());
        }
        assert!(Records::parse(Layout::Primitives, &[99, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn board_objects_are_never_text() {
        // A region whose bytes happen to look like fields.
        let region = [11, 4, 0, 0, 0, b'A', b'=', b'1', 0];
        let records = Records::parse(Layout::Primitives, &region).unwrap();
        assert!(records.items[0].params().is_none());
    }
}
