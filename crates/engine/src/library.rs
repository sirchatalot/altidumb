//! Libraries that can be changed: a list of components, each with a storage of its own.
//!
//! What all libraries have in common is here. [`Format`] is what differs.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use altium_io::Package;

use crate::align::{self, Arrangement, Unit};
use crate::edit::{Clipboard, Edit, Fault, Outcome, Preview, Transaction};
use crate::handles::At;
use crate::symbol::Motion;
use crate::{Kind, Page, Result, SheetDisplay, Shown};

/// Lists the components whose names can't be storage names.
const KEYS: &str = "/SectionKeys";
/// Storage names can't be longer.
pub(crate) const LONGEST: usize = 31;

pub(crate) type Outcomes<T> = std::result::Result<T, Fault>;

/// A page: the storage its component is in, and which part it shows.
pub(crate) type Place = (String, i32);

/// The streams of a component, by their names inside its storage.
pub(crate) type Streams = BTreeMap<String, Vec<u8>>;

/// One component as the library lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub storage: String,
}

/// How a kind of library is written.
/// What a component needs that its library keeps for all of them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Carried {
    /// 3D models by their ids.
    pub models: BTreeMap<String, crate::pcb::Model>,
    /// The settings that say what the numbers of fonts mean.
    pub fonts: Option<altium_io::Params>,
}

pub(crate) trait Format: Send + 'static {
    const KIND: Kind;
    /// A component, taken apart for changing it.
    type Component: Clone;

    /// The components, in the library's order.
    fn names(package: &Package) -> Outcomes<Vec<String>>;

    /// Brings the library's own lists in line with its components. `touched` are the storages of
    /// those that may have changed.
    fn list(transaction: &mut Transaction, entries: &[Entry], touched: &[&str]) -> Outcomes<()>;

    /// Reads the [`KEYS`] stream: names and storages.
    fn read_keys(stream: &[u8]) -> Vec<(String, String)>;
    fn write_keys(keys: &[(String, String)]) -> Vec<u8>;

    fn pages(package: &Package, streams: Streams, shown: Shown) -> Result<Vec<Page>>;
    fn page(package: &Package, streams: Streams, part: i32, shown: Shown) -> Result<Page>;

    fn load(streams: &Streams) -> Outcomes<Self::Component>;
    /// The streams that have to change to turn `before` into `after`. `None` removes one.
    fn changes(
        after: &Self::Component,
        before: &Self::Component,
    ) -> BTreeMap<String, Option<Vec<u8>>>;

    /// Makes one of the changes that stay inside a component. `records` are those of the objects
    /// it names. Returns the part to show and the records to select.
    fn change(
        component: &mut Self::Component,
        edit: &Edit,
        records: Vec<usize>,
        part: i32,
        clipboard: &Clipboard,
    ) -> Outcomes<(i32, Vec<usize>)>;

    /// What has to change elsewhere in the library before a component can.
    fn prepare(_: &mut Transaction, _: &Edit, _: &Clipboard) -> Outcomes<()> {
        Ok(())
    }

    /// What goes along when a component is copied.
    fn carried(package: &Package, streams: &Streams) -> Carried;

    /// Makes a component from another file fit into this library.
    fn adopt(
        transaction: &mut Transaction,
        streams: Streams,
        carried: &Carried,
    ) -> Outcomes<Streams>;

    /// Finishes a change of some records with what else is in the library.
    fn finish(_: &Package, _: &mut Self::Component, _: &Edit, _: &[usize]) -> Outcomes<()> {
        Ok(())
    }

    /// What a Component Rule Check finds in it.
    fn problems(_: &Self::Component) -> Vec<String> {
        Vec::new()
    }

    /// A symbol's pins.
    fn pins(_: &Self::Component) -> Outcomes<Vec<crate::PinEntry>> {
        Err(Fault::ReadOnly)
    }
    /// An object as something to line up, with its bounds only if the file says them exactly.
    fn unit(component: &Self::Component, record: usize) -> Unit;

    fn copy(component: &Self::Component, records: &[usize]) -> Clipboard;

    /// The points an object can be reshaped by.
    fn handles(component: &Self::Component, record: usize) -> Vec<At>;

    /// Gives the component a name, and an identity of its own if it is a new one.
    fn rename(component: &mut Self::Component, name: &str, is_new: bool);

    /// A component with nothing drawn.
    fn blank(name: &str) -> Streams;

    /// A library with one such component.
    fn new_library() -> Result<Vec<u8>>;
}

/// Any library, for the [`Editor`](crate::Editor).
pub(crate) trait Editable: Send {
    fn kind(&self) -> Kind;
    fn shown(&self) -> Shown;
    fn show(&mut self, package: &Package, shown: Shown) -> Result<()>;
    /// Catches up with streams that changed.
    fn refresh(&mut self, package: &Package, touched: &[String]) -> Result<()>;
    /// Updates project and file context used to resolve special strings.
    fn set_context(&mut self, _: &Package, _: crate::special::Context) -> Result<()> {
        Ok(())
    }
    /// The pages with the name of a variant in texts that ask for it, or `None` if they are the same as now.
    fn varied(&self, _: &Package, _variant: Option<&str>) -> Result<Option<Vec<Arc<Page>>>> {
        Ok(None)
    }
    /// Draws sheets and symbols differently. Boards and footprints stay as they are.
    fn set_display(&mut self, _: &Package, _: SheetDisplay) -> Result<()> {
        Ok(())
    }
    fn pages(&self) -> Vec<Arc<Page>>;
    /// What a page shows.
    fn place(&self, page: usize) -> Option<Place>;
    /// Finds the objects drawn from some records.
    fn outcome(&self, place: &Place, records: &[usize]) -> Outcome;
    fn copy(&self, package: &Package, page: usize, objects: &[u32]) -> Outcomes<Clipboard>;
    fn copy_component(&self, package: &Package, page: usize) -> Outcomes<Clipboard>;
    /// The parts of a sheet or a board as components of a library, in the order of the file.
    fn library_parts(&self, _: &Package) -> Outcomes<Vec<Clipboard>> {
        Err(Fault::ReadOnly)
    }
    /// The points an object can be reshaped by, in mils.
    fn handles(&self, package: &Package, page: usize, object: u32) -> Vec<[f64; 2]>;
    /// Other objects that change shape when some are dragged with their wires.
    fn followers(&self, _: &Package, _: &[u32]) -> Vec<u32> {
        Vec::new()
    }
    /// Design rules, which only boards have.
    fn rules(&self, _: &Package) -> Outcomes<Vec<crate::DesignRule>> {
        Err(Fault::ReadOnly)
    }
    /// The layer stack, which only boards have.
    fn stack(&self, _: &Package) -> Outcomes<Vec<crate::StackLayer>> {
        Err(Fault::ReadOnly)
    }
    /// The texts that Replace Text would change, on a sheet.
    fn replaceable(&self, _: &Package, _: &crate::Replacement) -> Outcomes<Vec<crate::Replaced>> {
        Err(Fault::ReadOnly)
    }
    /// The parts of a sheet with their parameters.
    fn part_rows(&self, _: &Package) -> Outcomes<Vec<crate::PartRow>> {
        Err(Fault::ReadOnly)
    }
    /// The ports of a sheet.
    fn sheet_ports(&self, _: &Package) -> Outcomes<Vec<crate::SheetPort>> {
        Err(Fault::ReadOnly)
    }
    fn sheet_symbol(&self, _: &Package, _: u32) -> Outcomes<crate::SheetSymbol> {
        Err(Fault::ReadOnly)
    }
    /// What is wrong with the components of a library, with the page of each.
    fn problems(&self, _: &Package) -> Vec<(usize, String)> {
        Vec::new()
    }
    /// The pins of a symbol, which only symbol libraries have.
    fn pins(&self, _: &Package, _page: usize) -> Outcomes<Vec<crate::PinEntry>> {
        Err(Fault::ReadOnly)
    }
    /// The border of a board, after a change if there is one.
    fn border(
        &self,
        _: &Package,
        _: Option<&crate::BorderChange>,
    ) -> Outcomes<crate::pcb::Contour> {
        Err(Fault::ReadOnly)
    }
    /// The regions of a board, with what bends.
    fn regions(&self, _: &Package) -> Outcomes<Vec<crate::BoardRegion>> {
        Err(Fault::ReadOnly)
    }
    /// The classes of objects, which only boards have.
    fn classes(&self, _: &Package) -> Outcomes<Vec<crate::ObjectClass>> {
        Err(Fault::ReadOnly)
    }
    /// What a board says about teardrops.
    fn teardrop_options(&self, _: &Package) -> Outcomes<crate::TeardropOptions> {
        Err(Fault::ReadOnly)
    }
    /// Makes a change. Returns where to look afterwards, and the records to select there.
    fn apply(
        &self,
        transaction: &mut Transaction,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(Place, Vec<usize>)>;
    /// Draws what a change would add or alter, without changing anything.
    fn preview(
        &self,
        package: &Package,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Result<Preview>;
}

/// The components of a library and their pages.
pub(crate) struct Library<F> {
    entries: Vec<Entry>,
    /// Pages of each storage, one per part.
    built: HashMap<String, Vec<Arc<Page>>>,
    /// Whether designators and comments are drawn.
    shown: Shown,
    format: std::marker::PhantomData<F>,
}

/// The storage name Altium derives from a component's name.
fn storage_name(name: &str) -> String {
    let allowed = |c| if "/\\:!*?\"<>|".contains(c) { '_' } else { c };
    name.chars().map(allowed).take(LONGEST).collect()
}

/// The components of a library, in its order, with the storages they are in.
pub(crate) fn entries<F: Format>(package: &Package) -> Result<Vec<Entry>> {
    let streams = &package.contents().streams;
    let storages = &package.contents().storages;
    let keys = streams
        .get(KEYS)
        .map(|s| F::read_keys(s))
        .unwrap_or_default();
    let find = |name: &str| {
        let listed = keys.iter().find(|(n, _)| n == name).map(|(_, s)| s.clone());
        // A name ending in a space loses it in the list, but not in the storage's name.
        let exists = &|s: &String| storages.contains_key(&format!("/{s}"));
        listed
            .filter(exists)
            .or_else(|| Some(storage_name(name)).filter(exists))
    };
    let entries = F::names(package)?.into_iter().filter_map(|name| {
        let storage = find(&name)?;
        Some(Entry { name, storage })
    });
    Ok(entries.collect())
}

pub(crate) fn streams_of(package: &Package, storage: &str) -> Streams {
    let inside = format!("/{storage}/");
    let streams = package.contents().streams.iter();
    streams
        .filter_map(|(k, v)| Some((k.strip_prefix(&inside)?.to_owned(), v.clone())))
        .collect()
}

/// The objects a change is about.
pub(crate) fn objects_of(edit: &Edit) -> &[u32] {
    match edit {
        Edit::Set { objects, .. }
        | Edit::Transform { objects, .. }
        | Edit::Arrange { objects, .. }
        | Edit::Restack { objects, .. }
        | Edit::Delete { objects } => objects,
        Edit::Repour {
            objects: Some(objects),
        }
        | Edit::BoardCutout { objects }
        | Edit::BoardShape { objects, .. } => objects,
        Edit::Reshape { object, .. }
        | Edit::SplitSide { object, .. }
        | Edit::RemoveCorner { object, .. }
        | Edit::Outline { object, .. }
        | Edit::BreakWire { object, .. }
        | Edit::BreakTrack { object, .. }
        | Edit::AddParameter {
            object: Some(object),
            ..
        } => std::slice::from_ref(object),
        _ => &[],
    }
}

/// The objects of a page that some records are drawn as.
pub(crate) fn numbers_of(page: &Page, records: &[usize]) -> Vec<u32> {
    let wanted = |o: &crate::Object| o.record.is_some_and(|r| records.contains(&(r as usize)));
    let objects = page.objects.iter().enumerate();
    objects
        .filter(|(_, o)| wanted(o))
        .map(|(i, _)| i as u32)
        .collect()
}

/// Leaves only what some records are drawn as.
pub(crate) fn only(mut page: Page, records: &[usize]) -> Preview {
    let objects = page.members_of(&numbers_of(&page, records));
    let sections = page.properties_of(&numbers_of(&page, records));
    let wanted = |object: u32| objects.contains(&object);
    for layer in &mut page.scene.layers {
        layer.shapes.retain(|s| wanted(s.object));
    }
    page.scene.pictures.retain(|p| wanted(p.object));
    Preview {
        scene: page.scene,
        sections,
        hidden: Vec::new(),
    }
}

impl<F: Format> Library<F> {
    pub fn read(package: &Package) -> Result<Self> {
        let mut library = Self {
            entries: Vec::new(),
            built: HashMap::new(),
            shown: Shown::default(),
            format: std::marker::PhantomData,
        };
        library.refresh(package, &[])?;
        Ok(library)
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

    fn check_name(&self, name: &str, except: Option<&str>) -> Outcomes<()> {
        if name.trim().is_empty() {
            return Err(Fault::NoName);
        }
        // The list has one byte for its length.
        let stored = altium::encoding::encode_local(name);
        if stored.len() > 255 {
            return Err(Fault::LongName);
        }
        let taken = |e: &&Entry| {
            e.name.eq_ignore_ascii_case(name) && except.is_none_or(|storage| e.storage != storage)
        };
        match self.entries.iter().find(taken) {
            Some(entry) => Err(Fault::NameTaken(entry.name.clone())),
            None => Ok(()),
        }
    }

    /// A storage name for a component that nothing else uses.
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

    /// Writes a component into a storage under a new name.
    fn write(
        &self,
        transaction: &mut Transaction,
        storage: &str,
        streams: Streams,
        name: &str,
        is_new: bool,
    ) -> Outcomes<()> {
        let before = F::load(&streams)?;
        let mut component = before.clone();
        F::rename(&mut component, name, is_new);
        let mut changed = F::changes(&component, &before);
        for (stream, data) in streams {
            let data = changed.remove(&stream).unwrap_or(Some(data));
            transaction.put(&format!("/{storage}/{stream}"), data);
        }
        for (stream, data) in changed {
            transaction.put(&format!("/{storage}/{stream}"), data);
        }
        Ok(())
    }

    fn add(&self, transaction: &mut Transaction, name: &str, streams: Streams) -> Outcomes<Place> {
        self.check_name(name, None)?;
        let storage = self.free_storage(transaction.package, name);
        self.write(transaction, &storage, streams, name, true)?;
        let mut entries = self.entries.clone();
        entries.push(Entry {
            name: name.to_owned(),
            storage: storage.clone(),
        });
        self.write_lists(transaction, &entries, &[&storage])?;
        Ok((storage, 1))
    }

    fn remove(&self, transaction: &mut Transaction, storage: &str) -> Outcomes<Place> {
        if self.entries.len() < 2 {
            return Err(Fault::LastComponent);
        }
        for stream in streams_of(transaction.package, storage).into_keys() {
            transaction.put(&format!("/{storage}/{stream}"), None);
        }
        let position = self.entries.iter().position(|e| e.storage == storage);
        let position = position.ok_or(Fault::Missing)?;
        let mut entries = self.entries.clone();
        entries.remove(position);
        self.write_lists(transaction, &entries, &[])?;
        let next = &entries[position.min(entries.len() - 1)];
        Ok((next.storage.clone(), 1))
    }

    fn rename(&self, transaction: &mut Transaction, place: Place, name: &str) -> Outcomes<Place> {
        let (storage, part) = place;
        self.check_name(name, Some(&storage))?;
        let streams = streams_of(transaction.package, &storage);
        for stream in streams.keys() {
            transaction.put(&format!("/{storage}/{stream}"), None);
        }
        let new = self.free_storage(transaction.package, name);
        self.write(transaction, &new, streams, name, false)?;
        let mut entries = self.entries.clone();
        for entry in entries.iter_mut().filter(|e| e.storage == storage) {
            *entry = Entry {
                name: name.to_owned(),
                storage: new.clone(),
            };
        }
        self.write_lists(transaction, &entries, &[&new])?;
        Ok((new, part))
    }

    /// Makes a change that stays inside the component of a page.
    fn change(
        &self,
        component: &mut F::Component,
        page: usize,
        edit: &Edit,
        part: i32,
        clipboard: &Clipboard,
    ) -> Outcomes<(i32, Vec<usize>)> {
        let records = match edit {
            // Which one comes first matters here.
            Edit::Restack { objects, .. } => {
                let one = |o: &u32| self.records(page, &[*o]);
                objects.iter().flat_map(one).collect()
            }
            _ => self.records(page, objects_of(edit)),
        };
        let Edit::Arrange { how, .. } = edit else {
            return F::change(component, edit, records, part, clipboard);
        };
        for (record, by) in self.arrange(component, page, &records, how)? {
            let motions = vec![Motion::Move { by }];
            let edit = Edit::Transform {
                objects: Vec::new(),
                motions,
                keep: false,
                side: false,
            };
            F::change(component, &edit, vec![record], part, clipboard)?;
        }
        Ok((part, records))
    }

    /// Which records go where to line up.
    fn arrange(
        &self,
        component: &F::Component,
        page: usize,
        records: &[usize],
        how: &Arrangement,
    ) -> Outcomes<Vec<(usize, [f64; 2])>> {
        let reference = match how.reference {
            Some(object) => {
                let record = self.records(page, &[object]);
                let unit = record.first().and_then(|r| records.binary_search(r).ok());
                Some(unit.ok_or(Fault::Missing)?)
            }
            None => None,
        };
        let pages = self.pages();
        let page = pages.get(page).ok_or(Fault::Missing)?;
        let unit_of = |object: u32| {
            let record = page.object(object)?.record?;
            records.binary_search(&(record as usize)).ok()
        };
        let drawn = align::drawn(page, records.len(), unit_of);
        let units = records.iter().zip(drawn).map(|(&record, drawn)| {
            let unit = F::unit(component, record);
            Unit {
                bounds: unit.bounds.or(drawn),
                ..unit
            }
        });
        let units: Vec<_> = units.collect();
        let moves = align::arrange(page, &units, how, reference);
        let moves = records.iter().copied().zip(moves);
        Ok(moves.filter(|(_, by)| *by != [0.0; 2]).collect())
    }

    /// Brings the library's lists in line with its components.
    fn write_lists(
        &self,
        transaction: &mut Transaction,
        entries: &[Entry],
        touched: &[&str],
    ) -> Outcomes<()> {
        F::list(transaction, entries, touched)?;
        // Reading trims names that end in a space, so leave the list alone if nothing changed.
        if entries == self.entries {
            return Ok(());
        }
        let needs_key =
            |e: &&Entry| e.name.chars().count() >= LONGEST || storage_name(&e.name) != e.storage;
        let keys: Vec<_> = entries
            .iter()
            .filter(needs_key)
            .map(|e| (e.name.clone(), e.storage.clone()))
            .collect();
        let old = transaction
            .stream(KEYS)
            .map(F::read_keys)
            .unwrap_or_default();
        if old.len() != keys.len() || !keys.iter().all(|k| old.contains(k)) {
            let stream = (!keys.is_empty()).then(|| F::write_keys(&keys));
            transaction.put(KEYS, stream);
        }
        Ok(())
    }
}

impl<F: Format> Editable for Library<F> {
    fn kind(&self) -> Kind {
        F::KIND
    }

    fn shown(&self) -> Shown {
        self.shown
    }

    fn show(&mut self, package: &Package, shown: Shown) -> Result<()> {
        let display = self.shown.display;
        self.shown = Shown { display, ..shown };
        self.built.clear();
        self.refresh(package, &[])
    }

    fn set_display(&mut self, package: &Package, display: SheetDisplay) -> Result<()> {
        if F::KIND != Kind::SymbolLibrary || self.shown.display == display {
            return Ok(());
        }
        self.shown.display = display;
        self.built.clear();
        self.refresh(package, &[])
    }

    fn refresh(&mut self, package: &Package, touched: &[String]) -> Result<()> {
        self.entries = entries::<F>(package)?;
        for path in touched {
            let mut parts = path.trim_start_matches('/').split('/');
            self.built.remove(parts.next().unwrap_or_default());
        }
        for entry in &self.entries {
            if !self.built.contains_key(&entry.storage) {
                let pages = F::pages(package, streams_of(package, &entry.storage), self.shown)?;
                let pages = pages.into_iter().map(Arc::new).collect();
                self.built.insert(entry.storage.clone(), pages);
            }
        }
        Ok(())
    }

    fn pages(&self) -> Vec<Arc<Page>> {
        self.entries
            .iter()
            .flat_map(|e| self.built[&e.storage].iter().cloned())
            .collect()
    }

    fn place(&self, page: usize) -> Option<Place> {
        let mut parts = self.entries.iter().flat_map(|e| {
            (1..=self.built[&e.storage].len()).map(|part| (e.storage.clone(), part as i32))
        });
        parts.nth(page)
    }

    fn outcome(&self, place: &Place, records: &[usize]) -> Outcome {
        let page = self.page_at(place);
        let objects = self.pages().get(page).map(|p| numbers_of(p, records));
        Outcome {
            page,
            objects: objects.unwrap_or_default(),
        }
    }

    fn problems(&self, package: &Package) -> Vec<(usize, String)> {
        let mut page = 0;
        let mut found = Vec::new();
        for entry in &self.entries {
            if let Ok(component) = F::load(&streams_of(package, &entry.storage)) {
                let own = F::problems(&component).into_iter();
                found.extend(own.map(|text| (page, text)));
            }
            page += self.built[&entry.storage].len();
        }
        found
    }

    fn pins(&self, package: &Package, page: usize) -> Outcomes<Vec<crate::PinEntry>> {
        let (storage, _) = self.place(page).ok_or(Fault::Missing)?;
        F::pins(&F::load(&streams_of(package, &storage))?)
    }

    fn copy(&self, package: &Package, page: usize, objects: &[u32]) -> Outcomes<Clipboard> {
        let (storage, _) = self.place(page).ok_or(Fault::Missing)?;
        let component = F::load(&streams_of(package, &storage))?;
        Ok(F::copy(&component, &self.records(page, objects)))
    }

    fn copy_component(&self, package: &Package, page: usize) -> Outcomes<Clipboard> {
        let (storage, _) = self.place(page).ok_or(Fault::Missing)?;
        let entry = self.entries.iter().find(|e| e.storage == storage);
        let name = entry.ok_or(Fault::Missing)?.name.clone();
        let streams = streams_of(package, &storage);
        Ok(Clipboard {
            carried: F::carried(package, &streams),
            component: Some((F::KIND, name, streams)),
            ..Clipboard::default()
        })
    }

    fn handles(&self, package: &Package, page: usize, object: u32) -> Vec<[f64; 2]> {
        let records = self.records(page, &[object]);
        let place = self.place(page);
        let (Some((storage, _)), Some(&record)) = (place, records.first()) else {
            return Vec::new();
        };
        let component = F::load(&streams_of(package, &storage));
        let handles = component
            .map(|c| F::handles(&c, record))
            .unwrap_or_default();
        crate::handles::in_mils(handles)
    }

    fn apply(
        &self,
        transaction: &mut Transaction,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(Place, Vec<usize>)> {
        let place = self.place(page).ok_or(Fault::Missing)?;
        let elsewhere = match edit {
            Edit::AddComponent { name } => Some(self.add(transaction, name, F::blank(name))?),
            Edit::AddDesigned { name, edits } => {
                self.check_name(name, None)?;
                let mut streams = F::blank(name);
                let before = F::load(&streams)?;
                let mut component = before.clone();
                for edit in edits {
                    F::change(&mut component, edit, Vec::new(), 1, clipboard)?;
                }
                for (stream, data) in F::changes(&component, &before) {
                    match data {
                        Some(data) => streams.insert(stream, data),
                        None => streams.remove(&stream),
                    };
                }
                Some(self.add(transaction, name, streams)?)
            }
            Edit::DuplicateComponent { name } => {
                let streams = streams_of(transaction.package, &place.0);
                Some(self.add(transaction, name, streams)?)
            }
            Edit::PasteComponent => {
                let copied = clipboard.component.clone();
                let copied = copied.filter(|(kind, ..)| *kind == F::KIND);
                let (_, name, streams) = copied.ok_or(Fault::NothingCopied)?;
                let numbered = (1..).map(|n: u32| format!("{name}_{n}"));
                let mut names = std::iter::once(name.clone()).chain(numbered);
                let free = names.find(|n| self.check_name(n, None).is_ok());
                let streams = F::adopt(transaction, streams, &clipboard.carried)?;
                Some(self.add(transaction, &free.unwrap_or(name), streams)?)
            }
            Edit::RemoveComponent => Some(self.remove(transaction, &place.0)?),
            Edit::Rename { name } => Some(self.rename(transaction, place.clone(), name)?),
            _ => None,
        };
        if let Some(place) = elsewhere {
            return Ok((place, Vec::new()));
        }
        let (storage, part) = place;
        let before = F::load(&streams_of(transaction.package, &storage))?;
        let mut component = before.clone();
        F::prepare(transaction, edit, clipboard)?;
        let (part, select) = self.change(&mut component, page, edit, part, clipboard)?;
        F::finish(transaction.package, &mut component, edit, &select)?;
        for (name, data) in F::changes(&component, &before) {
            transaction.put(&format!("/{storage}/{name}"), data);
        }
        self.write_lists(transaction, &self.entries, &[&storage])?;
        Ok(((storage, part), select))
    }

    fn preview(
        &self,
        package: &Package,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Result<Preview> {
        let (storage, part) = self.place(page).ok_or(Fault::Missing)?;
        let mut streams = streams_of(package, &storage);
        let before = F::load(&streams)?;
        let mut component = before.clone();
        let (part, records) = self.change(&mut component, page, edit, part, clipboard)?;
        F::finish(package, &mut component, edit, &records)?;
        for (name, data) in F::changes(&component, &before) {
            match data {
                Some(data) => streams.insert(name, data),
                None => streams.remove(&name),
            };
        }
        let page = F::page(package, streams, part, self.shown)?;
        Ok(only(page, &records))
    }
}
