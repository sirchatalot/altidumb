//! Draftsman documents: one XML text, packed in blocks. docs/FILE_FORMAT.md describes them.
//!
//! To the rest of the program, each element of the document is a stream, so that a change only touches the element
//! that it is in.

use std::collections::BTreeMap;

use crate::{Contents, Error, Result, xml};

/// How much text Altium puts into a block.
const BLOCK: usize = 1 << 20;
/// No block is larger when it is unpacked. Damaged files may say anything.
const LARGEST: usize = 64 * BLOCK;
/// Bit of a block's flags that says that it is packed.
const PACKED: usize = 1;

/// The streams with what is before the first element and after the last.
const START: &str = "/(start)";
const END: &str = "/(end)";

/// Compound files start with this. Everything else is taken to be a drawing.
pub(crate) fn is_drawing(bytes: &[u8]) -> bool {
    const COMPOUND: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    !bytes.starts_with(&COMPOUND) && unpack_first(bytes).is_some_and(|b| b.starts_with(b"<"))
}

fn number(bytes: &[u8], at: &mut usize) -> Option<usize> {
    let mut value = 0;
    for shift in (0..=28).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= usize::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn write_number(mut value: usize, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Unpacks the block at a position, and moves the position to the next one.
fn block(bytes: &[u8], at: &mut usize) -> Option<Vec<u8>> {
    let flags = number(bytes, at)?;
    let length = number(bytes, at).filter(|l| *l <= LARGEST)?;
    let packed = match flags & PACKED {
        0 => length,
        _ => number(bytes, at)?,
    };
    let data = bytes.get(*at..at.checked_add(packed)?)?;
    *at += packed;
    if flags & PACKED == 0 {
        return Some(data.to_vec());
    }
    let data = lz4_flex::block::decompress(data, length).ok()?;
    Some(data).filter(|d| d.len() == length)
}

fn unpack_first(bytes: &[u8]) -> Option<Vec<u8>> {
    block(bytes, &mut 0)
}

fn unpack(bytes: &[u8]) -> Option<String> {
    let mut all = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        all.extend(block(bytes, &mut at)?);
    }
    String::from_utf8(all).ok()
}

fn pack(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 8);
    for part in text.chunks(BLOCK) {
        let packed = lz4_flex::block::compress(part);
        let is_smaller = packed.len() < part.len();
        write_number(if is_smaller { PACKED } else { 0 }, &mut out);
        write_number(part.len(), &mut out);
        if is_smaller {
            write_number(packed.len(), &mut out);
        }
        out.extend(if is_smaller { &packed } else { part });
    }
    out
}

/// The streams of a drawing, in the order of the file.
fn streams(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let text = unpack(bytes).ok_or(Error::BadDrawing)?;
    let (start, parts, end) = xml::split(&text).ok_or(Error::BadDrawing)?;
    let mut all = vec![(START.to_owned(), start.into())];
    all.extend(
        parts
            .into_iter()
            .map(|(name, part)| (format!("/{name}"), part.into())),
    );
    all.push((END.to_owned(), end.into()));
    Ok(all)
}

pub(crate) fn read(bytes: &[u8]) -> Result<Contents> {
    let all = streams(bytes)?;
    let count = all.len();
    let streams: BTreeMap<_, _> = all.into_iter().collect();
    if streams.len() != count {
        return Err(Error::BadDrawing);
    }
    Ok(Contents {
        streams,
        storages: BTreeMap::from([("/".to_owned(), String::new())]),
    })
}

/// Writes a drawing with other contents, in the order that the original has.
pub(crate) fn write(original: &[u8], contents: &Contents) -> Result<Vec<u8>> {
    let mut order: Vec<_> = streams(original)?
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    for name in contents.streams.keys() {
        if order.contains(name) {
            continue;
        }
        // .NET wants them by name, after the one that they all have.
        let place = order
            .iter()
            .skip(2)
            .position(|other| other > name || other == END);
        order.insert(place.map_or(order.len() - 1, |p| p + 2), name.clone());
    }
    let parts = order.iter().filter_map(|name| contents.streams.get(name));
    Ok(pack(&parts.flatten().copied().collect::<Vec<_>>()))
}

/// Makes a drawing from a whole XML text.
pub fn packed(text: &str) -> Vec<u8> {
    pack(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Package;

    const TEXT: &str = "<D><Id>0</Id><Pages><Page/></Pages><Size>2</Size></D>";

    #[test]
    fn a_change_leaves_the_rest_as_it_was() {
        let mut package = Package::open(packed(TEXT)).unwrap();
        assert!(!package.is_changed());
        assert_eq!(package.save().unwrap(), packed(TEXT));
        package.put("/Pages", Some(b"<Pages/>".to_vec()));
        package.put("/Notes", Some(b"<Notes>1</Notes>".to_vec()));
        package.put("/Zoom", Some(b"<Zoom/>".to_vec()));
        package.put("/Size", None);
        let saved = unpack(&package.save().unwrap()).unwrap();
        assert_eq!(saved, "<D><Id>0</Id><Notes>1</Notes><Pages/><Zoom/></D>");
    }

    #[test]
    fn large_texts_are_in_several_blocks() {
        let noise: String = (0..3_000_000_u64)
            .map(|i| char::from(b'a' + (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 59) as u8 % 26))
            .collect();
        let text = format!("<D><Id>0</Id><N>{noise}</N></D>");
        let bytes = packed(&text);
        assert_eq!(unpack(&bytes).unwrap(), text);
        for cut in [0, 1, 5, 1000, bytes.len() - 1] {
            assert!(Package::open(bytes[..cut].to_vec()).is_err(), "{cut}");
        }
    }

    #[test]
    fn damaged_files_are_refused() {
        for bytes in [
            &[][..],
            &[1, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80],
            &[1, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 1, 0],
            &[0, 3, b'<', b'A', b'>'],
            &[1, 4, 2, 0x10, b'<'],
            b"plain text",
        ] {
            assert!(Package::open(bytes.to_vec()).is_err(), "{bytes:?}");
        }
        for twice in ["<D><A/><A/></D>", "<D>a</D>x", "no"] {
            assert!(Package::open(packed(twice)).is_err(), "{twice}");
        }
    }
}
