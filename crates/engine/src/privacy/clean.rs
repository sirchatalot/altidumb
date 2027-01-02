//! Takes out what [`inspect`](super::inspect) finds, in a copy of a file.
//!
//! Fields for names become empty. Elsewhere, letters become `x` and nothing gets longer or shorter, so that this
//! also works in data that we don't understand. The file is put together anew, which leaves behind times and
//! everything that is no longer in use.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use altium::compound::CompoundFile;
use altium::pcb::lint::step_checksum;
use altium_io::{Contents, Layout, Params, Records};
use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};

use super::{
    DEEPEST, Personal, Search, compound, from_numbers, inflated, is_about_people, is_key,
    step_strings,
};
use crate::footprint::{Shape, kind};

/// A time that says nothing, for where there has to be one.
pub(super) const NO_TIME: &str = "1970-01-01T00:00:00";

/// Letters and digits that were taken out.
const GONE: char = 'x';

/// Whether nothing is left in a text but what stands for letters that were taken out.
pub(super) fn is_masked(kind: Personal, value: &str) -> bool {
    let nothing = |text: &str| text.chars().all(|c| !c.is_alphanumeric() || c == GONE);
    match kind {
        Personal::Folder => nothing(folders_of(value).1),
        Personal::Server => nothing(
            value
                .trim_start_matches("http://")
                .trim_start_matches("https://"),
        ),
        Personal::Time => value == NO_TIME,
        Personal::Name | Personal::Email | Personal::Workspace => nothing(value),
        Personal::Position | Personal::Program => false,
    }
}

/// A path in three parts: the drive, the folders, and the file, which stays, so that it can still be found by name.
fn folders_of(path: &str) -> (&str, &str, &str) {
    let start = match path.as_bytes() {
        [_, b':', ..] => 2,
        _ => 0,
    };
    let end = path.rfind(['\\', '/']).map_or(start, |at| at.max(start));
    let has_file = path[end..].contains('.');
    let end = if has_file { end } else { path.len() };
    (&path[..start], &path[start..end], &path[end..])
}

/// The same text with other letters. `size` says how many there have to be for one, which differs by encoding.
fn masked(kind: Personal, value: &str, size: impl Fn(char) -> usize) -> String {
    let hide = |text: &str| -> String {
        let hidden = text
            .chars()
            .map(|c| match c.is_alphanumeric() || !c.is_ascii() {
                true => GONE.to_string().repeat(size(c)),
                false => c.to_string(),
            });
        hidden.collect()
    };
    match kind {
        Personal::Folder => {
            let (drive, folders, file) = folders_of(value);
            format!("{drive}{}{file}", hide(folders))
        }
        Personal::Server => {
            let start = value.find("://").map_or(0, |at| at + 3);
            format!("{}{}", &value[..start], hide(&value[start..]))
        }
        _ => hide(value),
    }
}

/// Bytes to look for, and as many others to put there.
type Swaps = Vec<(Vec<u8>, Vec<u8>)>;

/// How each value is written in bytes, longest first, because one can be part of another.
fn swaps(values: &BTreeSet<(Personal, String)>) -> Swaps {
    let mut swaps = Swaps::new();
    for (kind, value) in values {
        let utf8 = masked(*kind, value, char::len_utf8);
        swaps.push((value.clone().into_bytes(), utf8.into_bytes()));
        let one = masked(*kind, value, |_| 1);
        // One byte for each letter, as older files have it.
        if !value.is_ascii() {
            let old = altium::encoding::encode(value);
            if old.len() == one.len() {
                swaps.push((old, one.clone().into_bytes()));
            }
        }
        // Chinese and Japanese letters have two bytes in older files, and Russian ones and an x have one.
        for old in altium::encoding::encode_as_old(value) {
            let is_single = old.bytes.len() == value.chars().count();
            let size = |c: char| if is_single || c.is_ascii() { 1 } else { 2 };
            let new = old.encode(&masked(*kind, value, size));
            swaps.push((old.bytes, new));
        }
        let wide = |text: &str| {
            text.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<u8>>()
        };
        let two = masked(*kind, value, char::len_utf16);
        swaps.push((wide(value), wide(&two)));
    }
    swaps.retain(|(old, new)| old.len() == new.len() && old != new && old.len() > 3);
    swaps.sort_by_key(|(old, _)| std::cmp::Reverse(old.len()));
    swaps
}

fn swap(bytes: &mut [u8], swaps: &Swaps) {
    for (old, new) in swaps {
        let mut from = 0;
        while let Some(at) = find(&bytes[from..], old) {
            let at = from + at;
            bytes[at..at + old.len()].copy_from_slice(new);
            from = at + old.len();
        }
    }
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    let first = *wanted.first()?;
    let mut from = 0;
    while let Some(next) = bytes[from..].iter().position(|b| *b == first) {
        let at = from + next;
        if bytes[at..].starts_with(wanted) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

pub(super) struct Cleaner<'a> {
    kinds: &'a BTreeSet<Personal>,
    swaps: Swaps,
}

/// A copy of a file without the kinds of information that were chosen, or `None` if it can't be read.
pub fn clean(bytes: &[u8], kinds: &BTreeSet<Personal>) -> Option<Vec<u8>> {
    let mut search = Search::default();
    search.file(bytes, "", 0);
    // Names are taken out field by field, because one can be a word that is used elsewhere, too.
    let by_letters = |kind: &Personal| {
        matches!(kind, Personal::Folder | Personal::Email | Personal::Server)
            && kinds.contains(kind)
    };
    let mut values = search.values;
    values.retain(|(kind, _)| by_letters(kind));
    let cleaner = Cleaner {
        kinds,
        swaps: swaps(&values),
    };
    if let Some(package) = super::drawing::open(bytes) {
        return super::drawing::cleaned(&cleaner, package);
    }
    if !bytes.starts_with(&compound::MAGIC) {
        return Some(cleaner.project(bytes));
    }
    let original = CompoundFile::open(bytes.to_vec()).ok()?;
    let mut contents = Contents::read(bytes.to_vec()).ok()?;
    let sums = cleaner.models(&mut contents);
    let has_footprints = contents.storages.contains_key("/Library");
    for (path, stream) in &mut contents.streams {
        // The list of models isn't in the same place in boards and libraries.
        let is_list = path.ends_with("/Models/Data");
        let layout = Layout::of(path, has_footprints).or(is_list.then_some(Layout::Blocks));
        match layout.and_then(|layout| Records::parse(layout, stream)) {
            Some(mut records) => {
                cleaner.records(&mut records, &sums);
                *stream = records.to_bytes();
            }
            None => cleaner.data(stream, 0),
        }
    }
    put_together(&original, &contents)
}

/// A new file, without what the old one had left over, and without times.
fn put_together(original: &CompoundFile, contents: &Contents) -> Option<Vec<u8>> {
    let mut file = CompoundFile::create().ok()?;
    for storage in contents.storages.keys() {
        if storage != "/" {
            file.create_storage(storage).ok()?;
        }
        file.copy_class_id(original, storage).ok()?;
    }
    for (path, stream) in &contents.streams {
        file.write_stream(path, stream).ok()?;
    }
    let mut bytes = file.into_bytes().ok()?;
    compound::forget_times(&mut bytes)?;
    // What was written has to be what was meant.
    let written = Contents::read(bytes.clone()).ok()?;
    altium_io::compare(contents, &written)
        .is_empty()
        .then_some(bytes)
}

impl Cleaner<'_> {
    pub(super) fn has(&self, kind: Personal) -> bool {
        self.kinds.contains(&kind)
    }

    /// The STEP files of 3D bodies. They get other checksums, which are given as old and new ones.
    fn models(&self, contents: &mut Contents) -> BTreeMap<u32, u32> {
        let mut sums = BTreeMap::new();
        for (path, stream) in &mut contents.streams {
            let Some((folder, number)) = path.rsplit_once('/') else {
                continue;
            };
            let is_model =
                folder.ends_with("/Models") && number.bytes().all(|b| b.is_ascii_digit());
            let Some((mut text, _)) = inflated(stream).filter(|_| is_model) else {
                continue;
            };
            let before = text.clone();
            swap(&mut text, &self.swaps);
            self.step_head(&mut text);
            if text == before {
                continue;
            }
            sums.insert(step_checksum(&before) as u32, step_checksum(&text) as u32);
            if let Some(packed) = packed(&text) {
                *stream = packed;
            }
        }
        sums
    }

    /// Names, companies and the time in the head of a STEP file.
    fn step_head(&self, text: &mut Vec<u8>) {
        const HEAD: &[u8] = b"FILE_NAME";
        let limit = text.len().min(100_000);
        let Some(start) = find(&text[..limit], HEAD) else {
            return;
        };
        let rest = &text[start..text.len().min(start + 8000)];
        let head = altium::encoding::decode_utf8_or_1252(rest);
        let (Some(fields), Some(end)) = (step_strings(&head), end_of_record(rest)) else {
            return;
        };
        if fields.len() != 7 {
            return;
        }
        let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
        let list = |values: &[String]| {
            values
                .iter()
                .map(|v| quoted(v))
                .collect::<Vec<_>>()
                .join(",")
        };
        let one = |at: usize| list(&fields[at]);
        let keep =
            |at: usize, kind: Personal, text: String| if self.has(kind) { text } else { one(at) };
        let new = format!(
            "FILE_NAME({},{},({}),({}),{},{},{})",
            one(0),
            keep(1, Personal::Time, quoted(NO_TIME)),
            keep(2, Personal::Name, "''".to_owned()),
            keep(3, Personal::Name, "''".to_owned()),
            keep(4, Personal::Program, "''".to_owned()),
            keep(5, Personal::Program, "''".to_owned()),
            keep(6, Personal::Name, "''".to_owned()),
        );
        text.splice(start..start + end, new.into_bytes());
    }

    /// Any data: paths and addresses, pictures, and what is compressed in it. It stays as long as it is.
    fn data(&self, bytes: &mut [u8], depth: usize) {
        // Shorter ones could be there by chance.
        const SHORTEST: usize = 8;
        let sure = self.swaps.iter().filter(|(old, _)| old.len() >= SHORTEST);
        swap(bytes, &sure.cloned().collect());
        self.pictures(bytes);
        let mut at = 0;
        while let Some(next) = bytes[at..].iter().position(|b| *b == 0x78) {
            at += next;
            let inner = (depth < DEEPEST).then(|| inflated(&bytes[at..])).flatten();
            let Some((mut inner, length)) = inner else {
                at += 1;
                continue;
            };
            let before = inner.clone();
            self.data(&mut inner, depth + 1);
            // Whoever reads it stops where it ends, and doesn't see the zeros behind it.
            if inner != before
                && let Some(new) = packed(&inner).filter(|new| new.len() <= length)
            {
                bytes[at..at + new.len()].copy_from_slice(&new);
                bytes[at + new.len()..at + length].fill(0);
            }
            at += length;
        }
    }

    /// What cameras and programs write into pictures.
    pub(super) fn pictures(&self, bytes: &mut [u8]) {
        let is_wanted = [Personal::Name, Personal::Position, Personal::Time]
            .iter()
            .any(|kind| self.has(*kind));
        if !is_wanted {
            return;
        }
        const EXIF: &[u8] = b"Exif\0\0";
        let mut from = 0;
        while let Some(at) = find(&bytes[from..], EXIF) {
            let at = from + at;
            // Before it is the length of all of it, with the first number.
            let length = at
                .checked_sub(2)
                .map(|l| u16::from_be_bytes([bytes[l], bytes[l + 1]]));
            let end = length
                .map(|l| at - 2 + usize::from(l))
                .filter(|e| *e <= bytes.len());
            let begin = at + EXIF.len();
            if let Some(own) = end.and_then(|end| bytes.get_mut(begin..end)) {
                own.fill(0);
                // A list without anything in it.
                let empty = b"II*\0\x08\0\0\0\0\0";
                if own.len() >= empty.len() {
                    own[..empty.len()].copy_from_slice(empty);
                }
            }
            from = begin;
        }
        const TEXT: &[u8] = b"tEXt";
        if find(bytes, b"\x89PNG\r\n\x1a\n").is_none() {
            return;
        }
        let mut from = 0;
        while let Some(at) = find(&bytes[from..], TEXT) {
            let at = from + at;
            from = at + TEXT.len();
            let length = at.checked_sub(4).and_then(|l| bytes[l..at].try_into().ok());
            let Some(end) = length.map(|l| from + u32::from_be_bytes(l) as usize) else {
                continue;
            };
            if end + 4 > bytes.len() {
                continue;
            }
            let Some(key) = bytes[from..end].iter().position(|b| *b == 0) else {
                continue;
            };
            let kind = match &bytes[from..from + key] {
                b"Author" | b"Copyright" => Personal::Name,
                b"Creation Time" => Personal::Time,
                b"Software" | b"Source" => Personal::Program,
                _ => continue,
            };
            if self.has(kind) {
                bytes[from + key + 1..end].fill(b' ');
                let mut sum = Crc::new();
                sum.update(&bytes[at..end]);
                bytes[end..end + 4].copy_from_slice(&sum.sum().to_be_bytes());
            }
        }
    }

    fn records(&self, records: &mut Records, sums: &BTreeMap<u32, u32>) {
        // Positions of objects are numbers, and some of them look like the beginning of a path. So only what is
        // known to be text may change there.
        let has_objects = matches!(records.layout, Layout::Primitives | Layout::Footprint);
        for record in &mut records.items {
            if let Some(mut fields) = record.params() {
                let mut text = fields.to_bytes();
                swap(&mut text, &self.swaps);
                if text != fields.to_bytes() {
                    fields = Params::parse(&text);
                    record.set_params(&fields);
                }
                let before = fields.to_bytes();
                self.fields(&mut fields, sums);
                if fields.to_bytes() != before {
                    record.set_params(&fields);
                }
                continue;
            }
            if !has_objects {
                for block in &mut record.blocks {
                    self.data(&mut block.data, 0);
                }
                continue;
            }
            if matches!(record.head[..], [kind::TEXT]) {
                // The second block of a text is what it says.
                for block in record.blocks.iter_mut().skip(1) {
                    swap(&mut block.data, &self.swaps);
                }
            }
            // Bodies and regions have fields inside.
            if !matches!(record.head[..], [kind::REGION | kind::BODY]) {
                continue;
            }
            let mut shape = Shape(record.clone());
            let Some(own) = shape.fields() else { continue };
            let mut text = own.to_bytes();
            swap(&mut text, &self.swaps);
            let mut fields = Params::parse(&text);
            self.fields(&mut fields, sums);
            if fields.to_bytes() != own.to_bytes() {
                shape.change_params(|p| *p = fields);
                *record = shape.0;
            }
        }
    }

    /// What is left of a text by this name, or `None` if it stays.
    pub(super) fn text(&self, name: &str, text: &str) -> Option<String> {
        if is_about_people(name) && !text.starts_with(['=', '*']) {
            return self.has(Personal::Name).then(String::new);
        }
        let mut bytes = text.as_bytes().to_vec();
        swap(&mut bytes, &self.swaps);
        (bytes != text.as_bytes()).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }

    fn fields(&self, fields: &mut Params, sums: &BTreeMap<u32, u32>) {
        let parameter = fields.get("NAME");
        let keys: Vec<String> = fields.keys().collect();
        for key in keys {
            let bare = key.rsplit('%').next().unwrap_or(&key).to_ascii_uppercase();
            let Some(value) = fields.get(&bare) else {
                continue;
            };
            let is_text = matches!(bare.as_str(), "TEXT" | "VALUE" | "PARAMETERVALUE");
            let named = parameter.as_deref().filter(|_| is_text).unwrap_or(&bare);
            if bare.ends_with("CHECKSUM") {
                // Models have it with a sign, and bodies without.
                let old = value.trim().parse::<i64>().ok().map(|v| v as u32);
                if let Some(new) = old.and_then(|old| sums.get(&old)) {
                    let is_signed = bare == "CHECKSUM";
                    let new = if is_signed {
                        (*new as i32).to_string()
                    } else {
                        new.to_string()
                    };
                    fields.set(&bare, &new);
                }
            } else if bare.ends_with("VAULTGUID") {
                if self.has(Personal::Workspace) && !value.is_empty() {
                    fields.set(&bare, "");
                }
            } else if is_about_people(named) && !value.starts_with(['=', '*']) {
                if self.has(Personal::Name) && !value.is_empty() {
                    fields.set(&bare, "");
                }
            } else if let Some(text) = from_numbers(&value) {
                // Text that is written as numbers.
                let mut bytes = text.clone().into_bytes();
                swap(&mut bytes, &self.swaps);
                if bytes != text.as_bytes() {
                    let text = String::from_utf8_lossy(&bytes);
                    let numbers = text.chars().map(|c| u32::from(c).to_string());
                    fields.set(&bare, &numbers.collect::<Vec<_>>().join(","));
                }
            }
        }
    }

    /// Projects and other files of lines with `Key=Value`.
    fn project(&self, bytes: &[u8]) -> Vec<u8> {
        let mut bytes = bytes.to_vec();
        swap(&mut bytes, &self.swaps);
        let mut cleaned = Vec::with_capacity(bytes.len());
        // A parameter of a project has its name on the line before its value.
        let mut parameter = String::new();
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            let end = line
                .iter()
                .rposition(|b| !matches!(b, b'\r' | b'\n'))
                .map_or(0, |e| e + 1);
            let text = altium::encoding::decode_utf8_or_1252(&line[..end]);
            let field = text.split_once('=').filter(|(key, _)| is_key(key));
            let Some((key, value)) = field else {
                cleaned.extend(line);
                continue;
            };
            let bare = key.to_ascii_uppercase();
            let named = if bare == "VALUE" {
                parameter.as_str()
            } else {
                bare.as_str()
            };
            let is_gone = bare.ends_with("VAULTGUID") && self.has(Personal::Workspace)
                || is_about_people(named)
                    && self.has(Personal::Name)
                    && !value.starts_with(['=', '*']);
            if is_gone {
                cleaned.extend(&line[..=key.len()]);
                cleaned.extend(&line[end..]);
            } else {
                cleaned.extend(line);
            }
            if bare == "NAME" {
                parameter = value.to_owned();
            }
        }
        cleaned
    }
}

/// Where a STEP record ends, with its last bracket.
fn end_of_record(bytes: &[u8]) -> Option<usize> {
    let mut is_text = false;
    let mut depth = 0;
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'\'' => is_text = !is_text,
            b'(' if !is_text => depth += 1,
            b')' if !is_text => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn packed(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::best());
    packed.write_all(bytes).ok()?;
    packed.finish().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use altium::encoding::{decode_local, encode_as_old};

    /// Old files have them in the encoding of the machine that wrote them. Nothing may change its length.
    #[test]
    fn folders_in_other_letters_are_hidden_in_old_bytes_too() {
        for (value, clean) in [
            ("D:\\Проекты\\Плата.PcbDoc", "D:\\xxxxxxx\\Плата.PcbDoc"),
            ("D:\\电路设计\\电源.PcbDoc", "D:\\xxxxxxxx\\电源.PcbDoc"),
        ] {
            let swaps = swaps(&[(Personal::Folder, value.to_owned())].into());
            for old in encode_as_old(value) {
                let (_, new) = swaps.iter().find(|(from, _)| *from == old.bytes).unwrap();
                assert_eq!(decode_local(new), clean);
                assert_eq!(new.len(), old.bytes.len());
            }
            assert!(!encode_as_old(value).is_empty(), "{value}");
        }
    }
}
