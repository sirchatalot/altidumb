//! `.SchLib` files: a list of symbols, each with a storage of its own.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use altium::render::sch::SchStyle;
use altium_io::{Layout, Package, Params, Records};

use crate::edit::{Clipboard, Edit, Fault, Outcome, Preview, Transaction};
use crate::symbol::{Item, Symbol, fields, kind, unique_id};
use crate::{Page, Result, schematic};

const HEADER: &str = "/FileHeader";
const KEYS: &str = "/SectionKeys";
/// Storage names can't be longer.
const LONGEST: usize = 31;

type Outcomes<T> = std::result::Result<T, Fault>;

/// A page: the storage its symbol is in, and which part it shows.
type Place = (String, i32);

/// One symbol as the library's header lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    storage: String,
}

pub(crate) struct SymbolLibrary {
    entries: Vec<Entry>,
    /// Pages of each storage, one per part.
    built: HashMap<String, Vec<Arc<Page>>>,
    /// Whether designators and comments are drawn.
    pub shows_texts: bool,
}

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
        let count = fields::int(&self.params, "CompCount").max(0);
        (0..count)
            .filter_map(|i| self.params.get(&format!("LibRef{i}")))
            .collect()
    }

    /// Lists the symbols again. `details` gives each one's description and number of parts.
    fn list(&mut self, symbols: &[(String, String, i32)]) {
        let old = fields::int(&self.params, "CompCount").max(0);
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
                let name = altium::encoding::encode(&name);
                let name = &name[..name.len().min(255)];
                out.extend((name.len() as u32 + 1).to_le_bytes());
                out.push(name.len() as u8);
                out.extend(name);
            }
        }
        out
    }
}

/// The storages of symbols whose names are too long to be storage names, by symbol.
fn section_keys(stream: Option<&[u8]>) -> Vec<(String, String)> {
    let Some(params) = stream.and_then(|s| Some(Params::parse(s.get(4..)?))) else {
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

fn section_keys_stream(keys: &[(String, String)]) -> Option<Vec<u8>> {
    if keys.is_empty() {
        return None;
    }
    let mut params = Params::parse(format!("|KeyCount={}\0", keys.len()).as_bytes());
    for (i, (name, storage)) in keys.iter().enumerate() {
        params.set(&format!("LibRef{i}"), name);
        params.set(&format!("SectionKey{i}"), storage);
    }
    let fields = params.to_bytes();
    Some([&(fields.len() as u32).to_le_bytes(), &fields[..]].concat())
}

/// The storage name Altium derives from a symbol's name.
fn storage_name(name: &str) -> String {
    let allowed = |c| if "/\\:!*?\"<>|".contains(c) { '_' } else { c };
    name.chars().map(allowed).take(LONGEST).collect()
}

fn header(package: &Package) -> Outcomes<Header> {
    let stream = package.contents().streams.get(HEADER);
    stream
        .and_then(|s| Header::read(s))
        .ok_or(Fault::Unreadable)
}

/// The streams of a symbol, by their names inside its storage.
fn streams_of(package: &Package, storage: &str) -> BTreeMap<String, Vec<u8>> {
    let inside = format!("/{storage}/");
    let streams = package.contents().streams.iter();
    streams
        .filter_map(|(k, v)| Some((k.strip_prefix(&inside)?.to_owned(), v.clone())))
        .collect()
}

fn load(package: &Package, storage: &str) -> Outcomes<Symbol> {
    Symbol::load(&streams_of(package, storage))
}

fn decode(streams: BTreeMap<String, Vec<u8>>) -> Result<Option<altium::sch::Component>> {
    Ok(altium::sch::Component::from_streams(streams)?)
}

/// How the library's own settings, such as its fonts, say to draw.
fn style(header: &Header) -> SchStyle {
    let keys = header.params.keys();
    let texts: Vec<_> = keys
        .filter_map(|key| Some((header.params.get(&key)?, key)))
        .collect();
    SchStyle::from_header(texts.iter().map(|(v, k)| (k.as_str(), v.as_str())))
}

impl SymbolLibrary {
    pub fn read(package: &Package) -> Result<Self> {
        let mut library = Self {
            entries: Vec::new(),
            built: HashMap::new(),
            shows_texts: false,
        };
        library.refresh(package, &[])?;
        Ok(library)
    }

    pub fn show_texts(&mut self, package: &Package, shown: bool) -> Result<()> {
        self.shows_texts = shown;
        self.built.clear();
        self.refresh(package, &[])
    }

    /// Catches up with streams that changed.
    pub fn refresh(&mut self, package: &Package, touched: &[String]) -> Result<()> {
        let header = header(package)?;
        let keys = section_keys(package.contents().streams.get(KEYS).map(Vec::as_slice));
        let storages = &package.contents().storages;
        let find = |name: &str| {
            let listed = keys.iter().find(|(n, _)| n == name).map(|(_, s)| s.clone());
            // A name ending in a space loses it in the list, but not in the storage's name.
            let exists = &|s: &String| storages.contains_key(&format!("/{s}"));
            listed
                .filter(exists)
                .or_else(|| Some(storage_name(name)).filter(exists))
        };
        let names = header.names().into_iter();
        self.entries = names
            .filter_map(|name| {
                Some(Entry {
                    storage: find(&name)?,
                    name,
                })
            })
            .collect();
        for path in touched {
            let storage = path
                .trim_start_matches('/')
                .split('/')
                .next()
                .unwrap_or_default();
            self.built.remove(storage);
        }
        let style = style(&header);
        for entry in &self.entries {
            if !self.built.contains_key(&entry.storage) {
                let component = decode(streams_of(package, &entry.storage))?;
                let pages = component.map(|c| schematic::symbol_pages(c, &style, self.shows_texts));
                let pages = pages
                    .unwrap_or_default()
                    .into_iter()
                    .map(Arc::new)
                    .collect();
                self.built.insert(entry.storage.clone(), pages);
            }
        }
        Ok(())
    }

    pub fn pages(&self) -> Vec<Arc<Page>> {
        self.entries
            .iter()
            .flat_map(|e| self.built[&e.storage].iter().cloned())
            .collect()
    }

    /// What a page shows.
    pub fn place(&self, page: usize) -> Option<Place> {
        let parts = self.entries.iter().flat_map(|e| {
            (1..=self.built[&e.storage].len()).map(|part| (e.storage.clone(), part as i32))
        });
        parts.into_iter().nth(page)
    }

    fn page_at(&self, place: &Place) -> usize {
        let mut page = 0;
        for entry in &self.entries {
            let parts = self.built[&entry.storage].len();
            if entry.storage == place.0 {
                return page + (place.1 as usize).clamp(1, parts.max(1)) - 1;
            }
            page += parts;
        }
        0
    }

    /// Finds the objects drawn from some records.
    pub fn outcome(&self, place: &Place, records: &[usize]) -> Outcome {
        let page = self.page_at(place);
        let objects = self.pages().get(page).map(|p| numbers_of(p, records));
        Outcome {
            page,
            objects: objects.unwrap_or_default(),
        }
    }

    /// The records behind some objects of a page.
    fn records(&self, page: usize, objects: &[u32]) -> Vec<usize> {
        let pages = self.pages();
        let Some(page) = pages.get(page) else {
            return Vec::new();
        };
        let mut records: Vec<_> = objects
            .iter()
            .filter_map(|&o| Some(page.object(o)?.record? as usize))
            .filter(|&r| r > 0)
            .collect();
        records.sort_unstable();
        records.dedup();
        records
    }

    pub fn copy(&self, package: &Package, page: usize, objects: &[u32]) -> Outcomes<Clipboard> {
        let (storage, _) = self.place(page).ok_or(Fault::Missing)?;
        let symbol = load(package, &storage)?;
        // A symbol has its own designator, comment and other parameters.
        let copied = self
            .records(page, objects)
            .into_iter()
            .map(|r| symbol.items[r].clone());
        let items = copied.filter(|i| !matches!(i.kind(), kind::DESIGNATOR | kind::PARAMETER));
        Ok(Clipboard {
            items: items.collect(),
            component: None,
        })
    }

    pub fn copy_component(&self, package: &Package, page: usize) -> Outcomes<Clipboard> {
        let (storage, _) = self.place(page).ok_or(Fault::Missing)?;
        let name = self
            .entries
            .iter()
            .find(|e| e.storage == storage)
            .ok_or(Fault::Missing)?;
        let streams = streams_of(package, &storage);
        Ok(Clipboard {
            items: Vec::new(),
            component: Some((name.name.clone(), streams)),
        })
    }

    /// Makes a change. Returns where to look afterwards, and the records to select there.
    pub fn apply(
        &self,
        transaction: &mut Transaction,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(Place, Vec<usize>)> {
        let place = self.place(page).ok_or(Fault::Missing)?;
        match edit {
            Edit::AddComponent { name } => {
                let streams = blank_symbol(name);
                let storage = self.add(transaction, name, streams)?;
                return Ok(((storage, 1), Vec::new()));
            }
            Edit::DuplicateComponent { name } => {
                let streams = streams_of(transaction.package, &place.0);
                let storage = self.add(transaction, name, streams)?;
                return Ok(((storage, 1), Vec::new()));
            }
            Edit::PasteComponent => {
                let (name, streams) = clipboard.component.clone().ok_or(Fault::NothingCopied)?;
                let numbered = (1..).map(|n: u32| format!("{name}_{n}"));
                let mut names = std::iter::once(name.clone()).chain(numbered);
                let free = names.find(|n| self.check_name(n, None).is_ok());
                let storage = self.add(transaction, &free.unwrap_or(name), streams)?;
                return Ok(((storage, 1), Vec::new()));
            }
            Edit::RemoveComponent => return self.remove(transaction, &place.0),
            Edit::Rename { name } => {
                let storage = self.rename(transaction, &place.0, name)?;
                return Ok(((storage, place.1), Vec::new()));
            }
            _ => {}
        }
        let before = load(transaction.package, &place.0)?;
        let mut symbol = before.clone();
        let (part, select) = self.change(&mut symbol, page, place.1, edit, clipboard)?;
        for (name, data) in symbol.changes(&before) {
            transaction.put(&format!("/{}/{name}", place.0), data);
        }
        self.write_index(transaction, |entries| entries)?;
        Ok(((place.0, part), select))
    }

    /// Changes one symbol. Returns the part to show and the records to select.
    fn change(
        &self,
        symbol: &mut Symbol,
        page: usize,
        part: i32,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(i32, Vec<usize>)> {
        let select = match edit {
            Edit::Set {
                objects,
                record,
                key,
                value,
            } => {
                let records = match record {
                    Some(record) => vec![*record as usize],
                    None => self.records(page, objects),
                };
                for &record in &records {
                    symbol
                        .items
                        .get_mut(record)
                        .ok_or(Fault::Missing)?
                        .set_field(key, value)?;
                }
                if record.is_some() {
                    self.records(page, objects)
                } else {
                    records
                }
            }
            Edit::Transform { objects, motions } => {
                let records = self.records(page, objects);
                for &record in &records {
                    motions
                        .iter()
                        .for_each(|m| m.apply(&mut symbol.items[record]));
                }
                records
            }
            Edit::Delete { objects } => {
                let records = self.records(page, objects);
                let (own, others): (Vec<_>, Vec<_>) = records
                    .into_iter()
                    .partition(|&r| symbol.items[r].is_required());
                if others.is_empty() && !own.is_empty() {
                    return Err(Fault::Required);
                }
                symbol.remove(&others)?;
                Vec::new()
            }
            Edit::Place { item } => symbol.draw(vec![item.build(part)?])?,
            Edit::Paste { motions } => {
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
            Edit::AddParameter { name, value } => {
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
            | Edit::DuplicateComponent { .. }
            | Edit::PasteComponent
            | Edit::RemoveComponent
            | Edit::Rename { .. } => Vec::new(),
        };
        Ok((part, select))
    }

    /// Draws what a change would add or alter, without changing anything.
    pub fn preview(
        &self,
        package: &Package,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Result<Preview> {
        let (storage, part) = self.place(page).ok_or(Fault::Missing)?;
        let mut streams = streams_of(package, &storage);
        let before = Symbol::load(&streams)?;
        let mut symbol = before.clone();
        let (part, records) = self.change(&mut symbol, page, part, edit, clipboard)?;
        for (name, data) in symbol.changes(&before) {
            match data {
                Some(data) => streams.insert(name, data),
                None => streams.remove(&name),
            };
        }
        let component = decode(streams)?.ok_or(Fault::Unreadable)?;
        let mut page =
            schematic::symbol_page(component, part, &style(&header(package)?), self.shows_texts);
        let objects = numbers_of(&page, &records);
        let sections = page.properties_of(&objects);
        let wanted = |object: u32| objects.contains(&object);
        for layer in &mut page.scene.layers {
            layer.shapes.retain(|s| wanted(s.object));
        }
        page.scene.pictures.retain(|p| wanted(p.object));
        Ok(Preview {
            scene: page.scene,
            sections,
        })
    }

    fn check_name(&self, name: &str, except: Option<&str>) -> Outcomes<()> {
        if name.trim().is_empty() {
            return Err(Fault::NoName);
        }
        let taken = |e: &&Entry| {
            e.name.eq_ignore_ascii_case(name) && except.is_none_or(|storage| e.storage != storage)
        };
        match self.entries.iter().find(taken) {
            Some(entry) => Err(Fault::NameTaken(entry.name.clone())),
            None => Ok(()),
        }
    }

    /// A storage name for a symbol that nothing else uses.
    fn free_storage(&self, package: &Package, name: &str) -> String {
        // Storage names ignore case.
        let taken = |s: &str| {
            let mut storages = package.contents().storages.keys();
            storages.any(|k| k.trim_start_matches('/').eq_ignore_ascii_case(s))
        };
        let first = storage_name(name);
        if !taken(&first) {
            return first;
        }
        let numbered = (1..).map(|n: u32| {
            let end = n.to_string();
            first
                .chars()
                .take(LONGEST - end.len())
                .chain(end.chars())
                .collect::<String>()
        });
        numbered.into_iter().find(|s| !taken(s)).unwrap_or(first)
    }

    fn add(
        &self,
        transaction: &mut Transaction,
        name: &str,
        streams: BTreeMap<String, Vec<u8>>,
    ) -> Outcomes<String> {
        self.check_name(name, None)?;
        let storage = self.free_storage(transaction.package, name);
        let mut symbol = Symbol::load(&streams)?;
        let before = symbol.clone();
        symbol.items[0].change(|p| {
            fields::set(p, "LibReference", name);
            fields::set(p, "UniqueID", &unique_id());
        });
        let changed = symbol.changes(&before);
        for (stream, data) in streams {
            let data = changed.get(&stream).cloned().unwrap_or(Some(data));
            transaction.put(&format!("/{storage}/{stream}"), data);
        }
        let entry = Entry {
            name: name.to_owned(),
            storage: storage.clone(),
        };
        self.write_index(transaction, |mut entries| {
            entries.push(entry);
            entries
        })?;
        Ok(storage)
    }

    fn remove(
        &self,
        transaction: &mut Transaction,
        storage: &str,
    ) -> Outcomes<(Place, Vec<usize>)> {
        if self.entries.len() < 2 {
            return Err(Fault::LastComponent);
        }
        for stream in streams_of(transaction.package, storage).into_keys() {
            transaction.put(&format!("/{storage}/{stream}"), None);
        }
        let position = self
            .entries
            .iter()
            .position(|e| e.storage == storage)
            .unwrap_or(0);
        self.write_index(transaction, |mut entries| {
            entries.retain(|e| e.storage != storage);
            entries
        })?;
        let next = self
            .entries
            .get(position + 1)
            .or_else(|| self.entries.get(position.wrapping_sub(1)));
        let next = next.map(|e| e.storage.clone()).unwrap_or_default();
        Ok(((next, 1), Vec::new()))
    }

    fn rename(&self, transaction: &mut Transaction, storage: &str, name: &str) -> Outcomes<String> {
        self.check_name(name, Some(storage))?;
        let streams = streams_of(transaction.package, storage);
        for stream in streams.keys() {
            transaction.put(&format!("/{storage}/{stream}"), None);
        }
        let new = self.free_storage(transaction.package, name);
        let before = Symbol::load(&streams)?;
        let mut symbol = before.clone();
        let old = before.component().get("LibReference").unwrap_or_default();
        symbol.items[0].change(|p| {
            fields::set(p, "LibReference", name);
            // The item id is the same as the name unless someone chose it.
            if p.get("DesignItemId").is_some_and(|id| id == old) {
                fields::set(p, "DesignItemId", name);
            }
        });
        let changed = symbol.changes(&before);
        for (stream, data) in streams {
            let data = changed.get(&stream).cloned().unwrap_or(Some(data));
            transaction.put(&format!("/{new}/{stream}"), data);
        }
        self.write_index(transaction, |mut entries| {
            for entry in entries.iter_mut().filter(|e| e.storage == storage) {
                *entry = Entry {
                    name: name.to_owned(),
                    storage: new.clone(),
                };
            }
            entries
        })?;
        Ok(new)
    }

    /// Brings the header and the list of long names in line with the symbols.
    fn write_index(
        &self,
        transaction: &mut Transaction,
        change: impl FnOnce(Vec<Entry>) -> Vec<Entry>,
    ) -> Outcomes<()> {
        let entries = change(self.entries.clone());
        let mut header = header(transaction.package)?;
        let mut records = 0;
        let mut listed = Vec::new();
        for entry in &entries {
            let data = transaction.stream(&format!("/{}/Data", entry.storage));
            let symbol = data.and_then(|d| Records::parse(Layout::Blocks, d));
            let symbol = symbol.ok_or(Fault::Unreadable)?;
            records += symbol.items.len();
            let first = symbol.items.first().and_then(altium_io::Record::params);
            let first = first.ok_or(Fault::Unreadable)?;
            listed.push((
                entry.name.clone(),
                first.get("ComponentDescription").unwrap_or_default(),
                (fields::int(&first, "PartCount") - 1).max(1),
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
                let parts = fields::int(&header.params, &format!("PartCount{i}")) - 1;
                (name, description, parts.max(1))
            })
            .collect();
        if old != listed {
            header.list(&listed);
        }
        fields::set(&mut header.params, "Weight", &(records + 1).to_string());
        transaction.put(HEADER, Some(header.to_bytes()));

        let old_keys = section_keys(transaction.stream(KEYS));
        let needs_key =
            |e: &&Entry| e.name.chars().count() >= LONGEST || storage_name(&e.name) != e.storage;
        let keys: Vec<_> = entries
            .iter()
            .filter(needs_key)
            .map(|e| (e.name.clone(), e.storage.clone()))
            .collect();
        let same = old_keys.len() == keys.len() && keys.iter().all(|k| old_keys.contains(k));
        // Reading trims names that end in a space, so compare before rewriting.
        if !same && entries != self.entries {
            transaction.put(KEYS, section_keys_stream(&keys));
        }
        Ok(())
    }
}

/// The objects of a page that some records are drawn as.
fn numbers_of(page: &Page, records: &[usize]) -> Vec<u32> {
    let wanted = |o: &crate::Object| o.record.is_some_and(|r| records.contains(&(r as usize)));
    let objects = page.objects.iter().enumerate();
    objects
        .filter(|(_, o)| wanted(o))
        .map(|(i, _)| i as u32)
        .collect()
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
fn blank_symbol(name: &str) -> BTreeMap<String, Vec<u8>> {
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
