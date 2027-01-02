//! `.PcbLib` files.

use std::collections::{BTreeMap, HashSet};

use altium::encoding;
use altium_io::{Package, Params};

use crate::align::Unit;
use crate::edit::{Clipboard, Edit, Fault, FieldValue, Transaction};
use crate::footprint::{Footprint, build, guid_text, model};
use crate::handles::At;
use crate::library::{Carried, Entry, Format, Outcomes, Streams};
use crate::pcb::models;
use crate::symbol::{raw, unique_id};
use crate::{Kind, Page, Result, Shown, board};

/// An empty library with the usual layers. See `templates/LICENSE.txt`.
const TEMPLATE: &[u8] = include_bytes!("../templates/Blank.PcbLib");

/// The library's settings, then the names of its footprints.
const LIST: &str = "/Library/Data";
/// A table of the footprints for searching, one line each.
const TABLE: &str = "/Library/ComponentParamsTOC/Data";
/// The 3D models that footprints use.
const MODELS: &str = "/Library/Models";
const MODELS_LIST: &str = "/Library/Models/Data";

pub(crate) struct Footprints;

/// Reads a text with its length in front, twice: as four bytes with the first, then as one.
fn take_name(rest: &mut &[u8]) -> Option<String> {
    let length = u32::from_le_bytes(*rest.first_chunk()?) as usize;
    let text = rest.get(4..4 + length)?;
    let name = encoding::decode_utf8_or_1252(text.get(1..)?.get(..usize::from(text[0]))?);
    *rest = &rest[4 + length..];
    Some(name)
}

fn put_name(out: &mut Vec<u8>, name: &str) {
    let name = encoding::encode_short(name);
    out.extend((name.len() as u32 + 1).to_le_bytes());
    out.push(name.len() as u8);
    out.extend(name);
}

/// Splits the list into the settings, the names, and anything after them.
fn read_list(stream: &[u8]) -> Option<(&[u8], Vec<String>, &[u8])> {
    let length = u32::from_le_bytes(*stream.first_chunk()?) as usize;
    let (settings, rest) = stream.split_at_checked(4 + length)?;
    let count = u32::from_le_bytes(*rest.first_chunk()?);
    let mut rest = &rest[4..];
    let names = (0..count).map(|_| take_name(&mut rest));
    let names = names.collect::<Option<Vec<_>>>()?;
    Some((settings, names, rest))
}

/// One line of the table.
fn line(name: &str, footprint: &Footprint) -> String {
    let height = footprint.param("HEIGHT").unwrap_or_default();
    let height = height.trim_end_matches("mil");
    let height = if height.is_empty() { "0" } else { height };
    let description = footprint.param("DESCRIPTION").unwrap_or_default();
    let pads = footprint.pads();
    format!("Name={name}|Pad Count={pads}|Height={height}|Description={description}")
}

fn write_table(transaction: &mut Transaction, entries: &[Entry], touched: &[&str]) -> Outcomes<()> {
    let Some(table) = transaction.stream(TABLE).and_then(|t| t.get(4..)) else {
        return Ok(()); // Older files don't have it.
    };
    let table = encoding::decode_utf8_or_1252(table.strip_suffix(&[0]).unwrap_or(table));
    let mut lines: Vec<String> = table
        .split("\r\n")
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    let named = |line: &str| {
        let name = line.strip_prefix("Name=")?;
        Some(name.split('|').next()?.to_owned())
    };
    lines.retain(|l| named(l).is_none_or(|n| entries.iter().any(|e| e.name == n)));
    for entry in entries.iter().filter(|e| touched.contains(&&*e.storage)) {
        let new = line(&entry.name, &load(transaction, &entry.storage)?);
        match lines
            .iter_mut()
            .find(|l| named(l).as_ref() == Some(&entry.name))
        {
            Some(line) => *line = new,
            None => lines.push(new),
        }
    }
    let mut out: Vec<u8> = lines
        .iter()
        .flat_map(|l| [&*encoding::encode_local(l), b"\r\n"].concat())
        .collect();
    out.push(0);
    let out = [&(out.len() as u32).to_le_bytes(), &out[..]].concat();
    transaction.put(TABLE, Some(out));
    Ok(())
}

fn load(transaction: &Transaction, storage: &str) -> Outcomes<Footprint> {
    let streams = &transaction.package.contents().streams;
    let inside = format!("/{storage}/");
    let own = streams
        .iter()
        .filter_map(|(k, v)| Some((k.strip_prefix(&inside)?.to_owned(), v.clone())));
    Footprint::load(&own.collect())
}

fn decode(streams: Streams) -> Result<altium::pcb::Component> {
    Ok(altium::pcb::Component::from_streams(streams)?.ok_or(Fault::Unreadable)?)
}

/// `A9` some numbers further. What has no number at its end stays as it is.
fn counted(name: &str, by: i32) -> String {
    let start = name.trim_end_matches(|c: char| c.is_ascii_digit());
    match name[start.len()..].parse::<i64>() {
        Ok(number) => format!("{start}{}", (number + i64::from(by)).max(0)),
        Err(_) => name.to_owned(),
    }
}

/// Adds a 3D model to the library, unless it has it.
fn add_model(
    transaction: &mut Transaction,
    id: &str,
    fields: &Params,
    packed: &[u8],
) -> Outcomes<()> {
    let list = transaction.stream(MODELS_LIST).unwrap_or_default();
    let Some((list, number)) = model::listed(list, id, fields)? else {
        return Ok(());
    };
    let count = (number as u32 + 1).to_le_bytes().to_vec();
    transaction.put(MODELS_LIST, Some(list));
    transaction.put(&format!("{MODELS}/{number}"), Some(packed.to_vec()));
    transaction.put(&format!("{MODELS}/Header"), Some(count));
    Ok(())
}

impl Format for Footprints {
    const KIND: Kind = Kind::FootprintLibrary;
    type Component = Footprint;

    fn names(package: &Package) -> Outcomes<Vec<String>> {
        let list = package.contents().streams.get(LIST);
        let (_, names, _) = list.and_then(|l| read_list(l)).ok_or(Fault::Unreadable)?;
        Ok(names)
    }

    fn list(transaction: &mut Transaction, entries: &[Entry], touched: &[&str]) -> Outcomes<()> {
        let list = transaction.stream(LIST).and_then(read_list);
        let (settings, names, rest) = list.ok_or(Fault::Unreadable)?;
        if !names.iter().eq(entries.iter().map(|e| &e.name)) {
            let mut out = settings.to_vec();
            out.extend((entries.len() as u32).to_le_bytes());
            entries.iter().for_each(|e| put_name(&mut out, &e.name));
            out.extend(rest);
            transaction.put(LIST, Some(out));
        }
        write_table(transaction, entries, touched)
    }

    fn read_keys(stream: &[u8]) -> Vec<(String, String)> {
        let mut rest = stream.get(4..).unwrap_or_default();
        std::iter::from_fn(|| Some((take_name(&mut rest)?, take_name(&mut rest)?))).collect()
    }

    fn write_keys(keys: &[(String, String)]) -> Vec<u8> {
        let mut out = (keys.len() as u32).to_le_bytes().to_vec();
        for (name, storage) in keys {
            put_name(&mut out, name);
            put_name(&mut out, storage);
        }
        out
    }

    fn pages(package: &Package, streams: Streams, shown: Shown) -> Result<Vec<Page>> {
        Ok(vec![Self::page(package, streams, 1, shown)?])
    }

    fn page(package: &Package, streams: Streams, _: i32, _: Shown) -> Result<Page> {
        let footprint = decode(streams)?;
        let used = footprint.component_bodies.iter();
        let used = used.filter_map(|b| Some(b.model_id.as_ref()?.to_uppercase()));
        let used: HashSet<_> = used.collect();
        let all = &package.contents().streams;
        let stream = |path: &str| all.get(&format!("/Library/{path}"));
        let models = board::Models::from_streams(stream, |id| used.contains(id));
        let fonts = all.get(board::fonts::IN_LIBRARY);
        let fonts = fonts.map_or(&[][..], |data| data);
        Ok(board::footprint_page(footprint, models, fonts))
    }

    fn load(streams: &Streams) -> Outcomes<Footprint> {
        Footprint::load(streams)
    }

    fn changes(after: &Footprint, before: &Footprint) -> BTreeMap<String, Option<Vec<u8>>> {
        after.changes(before)
    }

    fn change(
        footprint: &mut Footprint,
        edit: &Edit,
        records: Vec<usize>,
        part: i32,
        clipboard: &Clipboard,
    ) -> Outcomes<(i32, Vec<usize>)> {
        let select = match edit {
            Edit::Set {
                record: Some(0),
                key,
                value,
                ..
            } => {
                match (key.as_str(), value) {
                    ("Description", FieldValue::Text(text)) => {
                        footprint.set_param("DESCRIPTION", text);
                    }
                    ("Height", FieldValue::Length(mils)) => {
                        footprint.set_param("HEIGHT", &crate::footprint::mil(*mils));
                    }
                    _ => return Err(Fault::Field(key.clone())),
                }
                records
            }
            Edit::Set { key, value, .. } => {
                for &record in &records {
                    footprint.object(record)?.set_field(key, value)?;
                }
                records
            }
            Edit::Transform { motions, .. } => {
                for &record in &records {
                    let object = footprint.object(record)?;
                    motions.iter().for_each(|m| object.shape.apply(*m));
                }
                records
            }
            Edit::Reshape { handle, to, .. } => {
                for &record in &records {
                    let shape = &mut footprint.object(record)?.shape;
                    shape.reshape(*handle, (raw(to[0]), raw(to[1])))?;
                }
                records
            }
            Edit::Delete { .. } => {
                footprint.remove(&records)?;
                Vec::new()
            }
            Edit::Place { item } => footprint.draw(vec![build(item)?])?,
            Edit::PlaceModel { stance, motions } => {
                let model = clipboard.model.as_ref().ok_or(Fault::NothingCopied)?;
                let mut body = model.body(stance)?;
                motions.iter().for_each(|m| body.shape.apply(*m));
                footprint.draw(vec![body])?
            }
            Edit::Paste { motions, .. } => {
                if clipboard.shapes.is_empty() {
                    return Err(Fault::NothingCopied);
                }
                let mut objects = clipboard.shapes.clone();
                for object in &mut objects {
                    motions.iter().for_each(|m| object.shape.apply(*m));
                }
                footprint.draw(objects)?
            }
            Edit::PasteArray { each, step, .. } => {
                if clipboard.shapes.is_empty() {
                    return Err(Fault::NothingCopied);
                }
                let mut objects = Vec::new();
                for (motions, copy) in each.iter().zip(1..) {
                    for object in &clipboard.shapes {
                        let mut object = object.clone();
                        motions.iter().for_each(|m| object.shape.apply(*m));
                        if object.shape.kind() == crate::footprint::kind::PAD {
                            let number = object.shape.number();
                            let next = counted(&number, step.saturating_mul(copy));
                            object.set_field("Designator", &FieldValue::Text(next))?;
                        }
                        objects.push(object);
                    }
                }
                footprint.draw(objects)?
            }
            _ => return Err(Fault::ReadOnly),
        };
        Ok((part, select))
    }

    fn prepare(transaction: &mut Transaction, edit: &Edit, clipboard: &Clipboard) -> Outcomes<()> {
        let (Edit::PlaceModel { .. }, Some(model)) = (edit, &clipboard.model) else {
            return Ok(());
        };
        add_model(transaction, &model.id, &model.fields(), &model.packed)
    }

    fn carried(package: &Package, streams: &Streams) -> Carried {
        let footprint = Footprint::load(streams);
        let objects = footprint.map(|f| f.objects).unwrap_or_default();
        let used: HashSet<_> = objects.iter().filter_map(|o| o.shape.model()).collect();
        let mut models = models(package, MODELS);
        models.retain(|id, _| used.contains(id));
        Carried {
            models,
            ..Carried::default()
        }
    }

    fn adopt(
        transaction: &mut Transaction,
        streams: Streams,
        carried: &Carried,
    ) -> Outcomes<Streams> {
        for (id, (fields, packed)) in &carried.models {
            add_model(transaction, id, fields, packed)?;
        }
        Ok(streams)
    }

    /// A model that was turned or raised has another outline and other heights.
    fn finish(
        package: &Package,
        footprint: &mut Footprint,
        edit: &Edit,
        records: &[usize],
    ) -> Outcomes<()> {
        let Edit::Set {
            key,
            value,
            record: None,
            ..
        } = edit
        else {
            return Ok(());
        };
        if !model::STANCE.contains(&key.as_str()) {
            return Ok(());
        }
        let stream = |path: &str| package.contents().streams.get(path).map(Vec::as_slice);
        for &record in records {
            let shape = &mut footprint.object(record)?.shape;
            let Some(id) = shape.model().filter(|_| shape.has_step()) else {
                continue;
            };
            let points = model::points_in(stream, MODELS, &id).ok_or(Fault::NoModel)?;
            shape.settle(&points, model::standoff(key, value));
        }
        Ok(())
    }

    fn problems(footprint: &Footprint) -> Vec<String> {
        footprint.problems()
    }

    fn unit(footprint: &Footprint, record: usize) -> Unit {
        let object = record.checked_sub(1).and_then(|r| footprint.objects.get(r));
        object.map(|o| o.shape.unit()).unwrap_or_default()
    }

    fn copy(footprint: &Footprint, records: &[usize]) -> Clipboard {
        let copied = records.iter().map(|&r| footprint.objects[r - 1].clone());
        Clipboard {
            shapes: copied.collect(),
            ..Clipboard::default()
        }
    }

    fn handles(footprint: &Footprint, record: usize) -> Vec<At> {
        footprint.objects[record - 1].shape.handles()
    }

    fn rename(footprint: &mut Footprint, name: &str, _: bool) {
        footprint.set_name(name);
    }

    fn blank(name: &str) -> Streams {
        Footprint::blank(name)
    }

    fn new_library() -> Result<Vec<u8>> {
        let mut package = Package::open(TEMPLATE.to_vec())?;
        // Libraries are told apart by ids, which end the header and name the pad library.
        let header = "/FileHeader";
        if let Some(old) = package.contents().streams.get(header) {
            let kept = old.len().saturating_sub(8);
            let new = [&old[..kept], unique_id().as_bytes()].concat();
            package.put(header, Some(new));
        }
        let pads = "/Library/PadViaLibrary/Data";
        let fields = package
            .contents()
            .streams
            .get(pads)
            .and_then(|s| s.get(4..));
        if let Some(mut fields) = fields.map(Params::parse) {
            fields.set("PADVIALIBRARY.LIBRARYID", &guid_text());
            let fields = fields.to_bytes();
            let new = [&(fields.len() as u32).to_le_bytes(), &fields[..]].concat();
            package.put(pads, Some(new));
        }
        Ok(package.save()?)
    }
}
