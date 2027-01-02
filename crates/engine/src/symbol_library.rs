//! `.SchLib` files.

use std::collections::BTreeMap;

use altium::compound::CompoundFile;
use altium::render::sch::SchStyle;
use altium_io::{Layout, Package, Params, Records};

use crate::align::Unit;
use crate::edit::{Clipboard, Edit, Fault, Transaction};
use crate::handles::At;
use crate::library::{Carried, Entry, Format, Outcomes, Streams};
use crate::sheet::{self, LibraryPart};
use crate::symbol::{Item, PinEntry, Symbol, fields, kind, raw, unique_id};
use crate::{Kind, Page, Result, Shown, schematic};

const HEADER: &str = "/FileHeader";

pub(crate) struct Symbols;

/// The `FileHeader` stream: fields, then in some files the names once more.
struct Header {
    params: Params,
    has_names: bool,
}

impl Header {
    fn read(stream: &[u8]) -> Option<Self> {
        let length = u32::from_le_bytes(*stream.first_chunk()?) as usize;
        let params = Params::parse(stream.get(4..4 + length)?);
        Some(Self {
            params,
            has_names: stream.len() > 4 + length,
        })
    }

    fn names(&self) -> Vec<String> {
        let count = fields::count(&self.params, "CompCount");
        (0..count)
            .filter_map(|i| self.params.get(&format!("LibRef{i}")))
            .collect()
    }

    /// Lists the symbols again. `details` gives each one's description and number of parts.
    fn list(&mut self, symbols: &[(String, String, i32)]) {
        let old = fields::count(&self.params, "CompCount");
        for i in 0..old {
            for key in ["LibRef", "CompDescr", "PartCount"] {
                self.params.remove(&format!("{key}{i}"));
            }
        }
        let capitals = self.params.uses_capitals();
        let mut set = |key: String, value: &str| {
            let key = if capitals { key.to_uppercase() } else { key };
            self.params.set(&key, value);
        };
        set("CompCount".to_owned(), &symbols.len().to_string());
        for (i, (name, description, parts)) in symbols.iter().enumerate() {
            set(format!("LibRef{i}"), name);
            if !description.is_empty() {
                set(format!("CompDescr{i}"), description);
            }
            set(format!("PartCount{i}"), &(parts + 1).to_string());
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let fields = self.params.to_bytes();
        let mut out = [&(fields.len() as u32).to_le_bytes(), &fields[..]].concat();
        if self.has_names {
            let names = self.names();
            out.extend((names.len() as u32).to_le_bytes());
            for name in names {
                let name = altium::encoding::encode_short(&name);
                out.extend((name.len() as u32 + 1).to_le_bytes());
                out.push(name.len() as u8);
                out.extend(name);
            }
        }
        out
    }
}

fn header(package: &Package) -> Outcomes<Header> {
    let stream = package.contents().streams.get(HEADER);
    stream
        .and_then(|s| Header::read(s))
        .ok_or(Fault::Unreadable)
}

/// How the library's own settings, such as its fonts, say to draw.
fn style(header: &Header) -> SchStyle {
    let keys = header.params.keys();
    let texts: Vec<_> = keys
        .filter_map(|key| Some((header.params.get(&key)?, key)))
        .collect();
    SchStyle::from_header(texts.iter().map(|(v, k)| (k.as_str(), v.as_str())))
}

/// A copied symbol with what placing it on a sheet needs.
pub(crate) fn part(package: &Package, copied: &Clipboard, library: &str) -> Outcomes<LibraryPart> {
    let copied = copied.component.clone();
    let copied = copied.filter(|(kind, ..)| *kind == Kind::SymbolLibrary);
    let (_, _, streams) = copied.ok_or(Fault::NothingCopied)?;
    Ok(LibraryPart {
        streams,
        settings: header(package)?.params,
        library: library.to_owned(),
    })
}

fn decode(streams: Streams) -> Result<altium::sch::Component> {
    Ok(altium::sch::Component::from_streams(streams)?.ok_or(Fault::Unreadable)?)
}

impl Format for Symbols {
    const KIND: Kind = Kind::SymbolLibrary;
    type Component = Symbol;

    fn names(package: &Package) -> Outcomes<Vec<String>> {
        Ok(header(package)?.names())
    }

    fn list(transaction: &mut Transaction, entries: &[Entry], _: &[&str]) -> Outcomes<()> {
        let mut header = header(transaction.package)?;
        let mut records = 0;
        let mut listed = Vec::new();
        for entry in entries {
            let data = transaction.stream(&format!("/{}/Data", entry.storage));
            let symbol = data.and_then(|d| Records::parse(Layout::Blocks, d));
            let symbol = symbol.ok_or(Fault::Unreadable)?;
            records += symbol.items.len();
            let first = symbol.items.first().and_then(altium_io::Record::params);
            let first = first.ok_or(Fault::Unreadable)?;
            listed.push((
                entry.name.clone(),
                first.get("ComponentDescription").unwrap_or_default(),
                fields::int(&first, "PartCount").saturating_sub(1).max(1),
            ));
        }
        let old: Vec<_> = header
            .names()
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let description = header
                    .params
                    .get(&format!("CompDescr{i}"))
                    .unwrap_or_default();
                let parts = fields::int(&header.params, &format!("PartCount{i}")).saturating_sub(1);
                (name, description, parts.max(1))
            })
            .collect();
        if old != listed {
            header.list(&listed);
        }
        fields::set(&mut header.params, "Weight", &(records + 1).to_string());
        transaction.put(HEADER, Some(header.to_bytes()));
        Ok(())
    }

    fn read_keys(stream: &[u8]) -> Vec<(String, String)> {
        let Some(params) = stream.get(4..).map(Params::parse) else {
            return Vec::new();
        };
        let keys = (0..).map_while(|i| {
            Some((
                params.get(&format!("LibRef{i}"))?,
                params.get(&format!("SectionKey{i}"))?,
            ))
        });
        keys.collect()
    }

    fn write_keys(keys: &[(String, String)]) -> Vec<u8> {
        let mut params = Params::parse(format!("|KeyCount={}\0", keys.len()).as_bytes());
        for (i, (name, storage)) in keys.iter().enumerate() {
            params.set(&format!("LibRef{i}"), name);
            params.set(&format!("SectionKey{i}"), storage);
        }
        let fields = params.to_bytes();
        [&(fields.len() as u32).to_le_bytes(), &fields[..]].concat()
    }

    fn pages(package: &Package, streams: Streams, shown: Shown) -> Result<Vec<Page>> {
        let style = style(&header(package)?);
        Ok(schematic::symbol_pages(decode(streams)?, &style, shown))
    }

    fn page(package: &Package, streams: Streams, part: i32, shown: Shown) -> Result<Page> {
        let style = style(&header(package)?);
        Ok(schematic::symbol_page(
            decode(streams)?,
            part,
            &style,
            shown,
        ))
    }

    fn load(streams: &Streams) -> Outcomes<Symbol> {
        Symbol::load(streams)
    }

    fn changes(after: &Symbol, before: &Symbol) -> BTreeMap<String, Option<Vec<u8>>> {
        after.changes(before)
    }

    fn change(
        symbol: &mut Symbol,
        edit: &Edit,
        records: Vec<usize>,
        part: i32,
        clipboard: &Clipboard,
    ) -> Outcomes<(i32, Vec<usize>)> {
        let select = match edit {
            Edit::Set {
                record, key, value, ..
            } => {
                let changed = record.map_or_else(|| records.clone(), |r| vec![r as usize]);
                for record in changed {
                    symbol
                        .items
                        .get_mut(record)
                        .ok_or(Fault::Missing)?
                        .set_field(key, value)?;
                }
                records
            }
            Edit::Transform { motions, .. } => {
                for &record in &records {
                    motions
                        .iter()
                        .for_each(|m| m.apply(&mut symbol.items[record]));
                }
                records
            }
            Edit::Reshape { handle, to, .. } => {
                for &record in &records {
                    symbol.items[record].reshape(*handle, (raw(to[0]), raw(to[1])))?;
                }
                records
            }
            Edit::Restack { front, .. } => {
                let record = *records.first().ok_or(Fault::Missing)?;
                vec![symbol.restack(record, *front, records.get(1).copied())?]
            }
            Edit::Delete { .. } => {
                let (own, others): (Vec<_>, Vec<_>) = records
                    .into_iter()
                    .partition(|&r| symbol.items[r].is_required());
                if others.is_empty() && !own.is_empty() {
                    return Err(Fault::Required);
                }
                symbol.remove(&others)?;
                Vec::new()
            }
            Edit::Place { item } | Edit::PlaceAsDrawn { item } => {
                symbol.draw(vec![item.build(part)?])?
            }
            Edit::Paste { motions, .. } => {
                if clipboard.items.is_empty() {
                    return Err(Fault::NothingCopied);
                }
                let mut items = clipboard.items.clone();
                for item in &mut items {
                    motions.iter().for_each(|m| m.apply(item));
                    adopt(item, part);
                }
                symbol.draw(items)?
            }
            Edit::Pins { pins } => symbol.set_pins(pins, part)?,
            Edit::AddParameter { name, value, .. } => {
                symbol.add_parameter(name, value)?;
                Vec::new()
            }
            Edit::AddFootprint { name } => {
                symbol.add_footprint(name, "")?;
                Vec::new()
            }
            Edit::RemoveRecord { record } => {
                let record = *record as usize;
                match symbol.items.get(record).map(Item::kind) {
                    Some(kind::MODEL) => symbol.remove_model(record)?,
                    Some(kind::PARAMETER) => symbol.remove(&[record])?,
                    _ => return Err(Fault::Missing),
                }
                Vec::new()
            }
            Edit::AddPart => {
                let parts = symbol.parts() + 1;
                symbol.items[0].change(|p| fields::set(p, "PartCount", &(parts + 1).to_string()));
                return Ok((parts, Vec::new()));
            }
            Edit::RemovePart => {
                let parts = symbol.parts();
                if parts < 2 {
                    return Err(Fault::Field("The only part".to_owned()));
                }
                remove_part(symbol, part)?;
                symbol.items[0].change(|p| {
                    fields::set(p, "PartCount", &parts.to_string());
                    if fields::int(p, "CurrentPartId") > parts - 1 {
                        fields::set(p, "CurrentPartId", "1");
                    }
                });
                return Ok((part.min(parts - 1), Vec::new()));
            }
            Edit::AddComponent { .. }
            | Edit::AddDesigned { .. }
            | Edit::DuplicateComponent { .. }
            | Edit::PasteComponent
            | Edit::PlacePart { .. }
            | Edit::RemoveComponent
            | Edit::Rename { .. } => Vec::new(),
            // Libraries turn `Arrange` into a move for each object.
            Edit::Arrange { .. }
            | Edit::Annotate { .. }
            | Edit::Synchronize { .. }
            | Edit::PasteSpecial { .. }
            | Edit::PlaceComponent { .. }
            | Edit::PlaceModel { .. }
            | Edit::PlacePicture { .. }
            | Edit::PasteArray { .. }
            | Edit::BreakWire { .. }
            | Edit::BreakTrack { .. }
            | Edit::AddSheet
            | Edit::RemoveSheet
            | Edit::ImportBoard
            | Edit::PlaceDimension { .. }
            | Edit::Slice { .. }
            | Edit::PartValues { .. }
            | Edit::PlaceSheetSymbol { .. }
            | Edit::AddPorts { .. }
            | Edit::ReplaceText { .. }
            | Edit::Origin { .. }
            | Edit::Route { .. }
            | Edit::Drag { .. }
            | Edit::Checks { .. }
            | Edit::LayerStack { .. }
            | Edit::Pairs { .. }
            | Edit::NetColors { .. }
            | Edit::RoutePair { .. }
            | Edit::Polygons { .. }
            | Edit::PlaneNet { .. }
            | Edit::SplitSide { .. }
            | Edit::RemoveCorner { .. }
            | Edit::Outline { .. }
            | Edit::Tune { .. }
            | Edit::Rules { .. }
            | Edit::BoardShape { .. }
            | Edit::BoardCutout { .. }
            | Edit::Border { .. }
            | Edit::MoveBoard { .. }
            | Edit::TraceShape { .. }
            | Edit::Teardrops { .. }
            | Edit::Classes { .. }
            | Edit::Room { .. }
            | Edit::BoardArray { .. }
            | Edit::SmartPaste { .. }
            | Edit::UpdateParts { .. }
            | Edit::Repour { .. } => {
                return Err(Fault::ReadOnly);
            }
        };
        Ok((part, select))
    }

    fn carried(package: &Package, _: &Streams) -> Carried {
        let fonts = header(package).ok().map(|h| h.params);
        Carried {
            fonts,
            ..Carried::default()
        }
    }

    /// Fonts have other numbers in another library.
    fn adopt(
        transaction: &mut Transaction,
        mut streams: Streams,
        carried: &Carried,
    ) -> Outcomes<Streams> {
        let Some(fonts) = &carried.fonts else {
            return Ok(streams);
        };
        let mut header = header(transaction.package)?;
        let before = header.to_bytes();
        let old = Symbol::load(&streams)?;
        let mut symbol = old.clone();
        for item in &mut symbol.items {
            item.change(|p| {
                let id = fields::int(p, "FontID");
                if id > 0 {
                    let id = sheet::font_in(&mut header.params, fonts, id);
                    fields::set(p, "FontID", &id.to_string());
                }
            });
        }
        let after = header.to_bytes();
        if after != before {
            transaction.put(HEADER, Some(after));
        }
        for (stream, data) in symbol.changes(&old) {
            match data {
                Some(data) => streams.insert(stream, data),
                None => streams.remove(&stream),
            };
        }
        Ok(streams)
    }

    fn problems(symbol: &Symbol) -> Vec<String> {
        symbol.problems()
    }

    fn pins(symbol: &Symbol) -> Outcomes<Vec<PinEntry>> {
        Ok(symbol.pins())
    }

    fn unit(symbol: &Symbol, record: usize) -> Unit {
        symbol.items.get(record).map(Item::unit).unwrap_or_default()
    }

    fn copy(symbol: &Symbol, records: &[usize]) -> Clipboard {
        // A symbol has its own designator, comment and other parameters.
        let copied = records.iter().map(|&r| symbol.items[r].clone());
        let items = copied.filter(|i| !matches!(i.kind(), kind::DESIGNATOR | kind::PARAMETER));
        Clipboard {
            items: items.collect(),
            ..Clipboard::default()
        }
    }

    fn handles(symbol: &Symbol, record: usize) -> Vec<At> {
        symbol.items[record].handles()
    }

    fn rename(symbol: &mut Symbol, name: &str, is_new: bool) {
        let old = symbol.component().get("LibReference").unwrap_or_default();
        symbol.items[0].change(|p| {
            fields::set(p, "LibReference", name);
            // The item id is the same as the name unless someone chose it.
            if p.get("DesignItemId").is_some_and(|id| id == old) {
                fields::set(p, "DesignItemId", name);
            }
            if is_new {
                fields::set(p, "UniqueID", &unique_id());
            }
        });
    }

    fn blank(name: &str) -> Streams {
        blank_symbol(name)
    }

    fn new_library() -> Result<Vec<u8>> {
        let name = "Component_1";
        let data = blank_symbol(name).remove("Data").unwrap_or_default();
        // One more than the number of records.
        let weight = Records::parse(Layout::Blocks, &data).map_or(1, |r| r.items.len() + 1);
        let id = unique_id();
        let settings = format!(
            "|HEADER=Protel for Windows - Schematic Library Editor Binary File Version 5.0\
             |Weight={weight}|MinorVersion=9|UniqueID={id}|FontIdCount=1|Size1=10\
             |FontName1=Times New Roman|UseMBCS=T|IsBOC=T|SheetStyle=9|BorderOn=T\
             |SheetNumberSpaceSize=12|AreaColor=16317695|SnapGridOn=T|SnapGridSize=10\
             |VisibleGridOn=T|VisibleGridSize=10|CustomX=18000|CustomY=18000|UseCustomSheet=T\
             |ReferenceZonesOn=T|Display_Unit=0|CompCount=1|LibRef0={name}|PartCount0=2\0"
        );
        let block = |text: &[u8]| [&(text.len() as u32).to_le_bytes(), text].concat();
        let mut file = CompoundFile::create()?;
        file.write_stream(HEADER, &block(settings.as_bytes()))?;
        file.write_stream("/Storage", &block(b"|HEADER=Icon storage\0"))?;
        file.write_stream(format!("/{name}/Data"), &data)?;
        Ok(file.into_bytes()?)
    }
}

/// Makes a pasted object part of the symbol it lands in.
fn adopt(item: &mut Item, part: i32) {
    item.change_pin(|pin, _| {
        if pin.part > 0 {
            pin.part = part as i16;
        }
    });
    item.change(|p| {
        if fields::int(p, "OwnerPartId") > 0 {
            fields::set(p, "OwnerPartId", &part.to_string());
        }
        if p.has("UniqueID") {
            fields::set(p, "UniqueID", &unique_id());
        }
        fields::set(p, "IndexInSheet", "0");
    });
}

/// Removes everything drawn for a part, and moves the parts after it down by one.
fn remove_part(symbol: &mut Symbol, part: i32) -> Outcomes<()> {
    let part_of = |item: &Item| match item.pin() {
        Some(pin) => i32::from(pin.part),
        None => item.params().map_or(0, |p| fields::int(&p, "OwnerPartId")),
    };
    let positions = symbol.items.iter().enumerate().skip(1);
    let gone: Vec<_> = positions
        .filter(|(_, i)| part_of(i) == part)
        .map(|(i, _)| i)
        .collect();
    symbol.remove(&gone)?;
    for item in &mut symbol.items[1..] {
        if part_of(item) > part {
            item.change_pin(|pin, _| pin.part -= 1);
            item.change(|p| {
                let lower = fields::int(p, "OwnerPartId") - 1;
                fields::set(p, "OwnerPartId", &lower.to_string());
            });
        }
    }
    Ok(())
}

/// A symbol with nothing drawn: a component, its designator, its comment and an empty list of
/// models, as Altium creates it.
pub(crate) fn blank_symbol(name: &str) -> Streams {
    let mut component = Params::parse(b"|RECORD=1\0");
    component.set("LibReference", name);
    for (key, value) in [
        ("PartCount", "2"),
        ("DisplayModeCount", "1"),
        ("IndexInSheet", "-1"),
        ("OwnerPartId", "-1"),
        ("CurrentPartId", "1"),
        ("LibraryPath", "*"),
        ("SourceLibraryName", "*"),
        ("SheetPartFileName", "*"),
        ("TargetFileName", "*"),
    ] {
        component.set(key, value);
    }
    component.set("UniqueID", &unique_id());
    for (key, value) in [
        ("AreaColor", "11599871"),
        ("Color", "128"),
        ("PartIDLocked", "T"),
    ] {
        component.set(key, value);
    }
    let named = |record: i32, y: i32, text: &str, name: &str, end: &str| {
        let id = unique_id();
        let fields = format!(
            "|RECORD={record}|IndexInSheet=-1|OwnerPartId=-1|Location.X=-5|Location.Y={y}\
             |Color=8388608|FontID=1|Text={text}|Name={name}{end}|UniqueID={id}\0"
        );
        Item::text(&Params::parse(fields.as_bytes()))
    };
    let items = [
        Item::text(&component),
        named(kind::DESIGNATOR, 5, "U?", "Designator", "|ReadOnlyState=1"),
        named(kind::PARAMETER, -15, "*", "Comment", ""),
        Item::text(&Params::parse(b"|RECORD=44\0")),
    ];
    let records = Records {
        layout: Layout::Blocks,
        items: items.map(|i| i.record).into_iter().collect(),
    };
    BTreeMap::from([("Data".to_owned(), records.to_bytes())])
}
