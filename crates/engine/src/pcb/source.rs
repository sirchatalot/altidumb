//! Footprints taken from libraries, for placing them on a board.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use altium_io::{Layout, Package, Params, Records};

use super::Thing;
use crate::Kind;
use crate::footprint::Footprint;
use crate::footprint_library::Footprints;
use crate::library::{Entry, entries, streams_of};

/// A 3D model that bodies refer to: its record and its contents.
pub(crate) type Model = (Params, Vec<u8>);

/// A footprint as its library has it.
#[derive(Debug, Clone)]
pub struct LibraryFootprint {
    pub(crate) name: String,
    /// The library's file name.
    pub(crate) library: String,
    pub(crate) description: String,
    pub(crate) height: String,
    pub(crate) things: Vec<Thing>,
    pub(crate) models: BTreeMap<String, Model>,
}

impl LibraryFootprint {
    pub(crate) fn has_pad(&self, number: &str) -> bool {
        let mut shapes = self.things.iter().map(|t| &t.shape);
        shapes.any(|s| s.kind() == super::kind::PAD && s.number() == number)
    }
}

struct Library {
    file: String,
    /// The library, or those inside an integrated library.
    parts: Vec<(Package, Vec<Entry>)>,
}

/// The libraries a project can take footprints from. Each is read when it is first needed.
#[derive(Default)]
pub struct FootprintLibraries {
    paths: Vec<PathBuf>,
    read: HashMap<PathBuf, Option<Arc<Library>>>,
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn read(path: &Path) -> Option<Library> {
    let bytes = std::fs::read(path).ok()?;
    let sources = match Kind::of(path)? {
        Kind::FootprintLibrary => vec![bytes],
        Kind::IntegratedLibrary => altium::IntegratedLibrary::footprint_sources(bytes).ok()?,
        _ => return None,
    };
    let parts = sources.into_iter().filter_map(|source| {
        let package = Package::open(source).ok()?;
        let entries = entries::<Footprints>(&package).ok()?;
        Some((package, entries))
    });
    Some(Library {
        file: file_name(path),
        parts: parts.collect(),
    })
}

/// Models by their ids.
pub(crate) fn models(package: &Package, folder: &str) -> BTreeMap<String, Model> {
    let streams = &package.contents().streams;
    let list = streams.get(&format!("{folder}/Data"));
    let records = list.and_then(|l| Records::parse(Layout::Blocks, l));
    let records = records.map(|r| r.items).unwrap_or_default();
    let found = records.iter().enumerate().filter_map(|(i, record)| {
        let fields = record.params()?;
        let contents = streams.get(&format!("{folder}/{i}"))?;
        Some((fields.get("ID")?, (fields, contents.clone())))
    });
    found.collect()
}

impl FootprintLibraries {
    pub fn new(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let is_one = |p: &PathBuf| {
            let kind = Kind::of(p);
            matches!(kind, Some(Kind::FootprintLibrary | Kind::IntegratedLibrary))
        };
        Self {
            paths: paths.into_iter().filter(is_one).collect(),
            read: HashMap::new(),
        }
    }

    /// Finds a footprint by name, in the library that is meant if possible.
    pub fn find(&mut self, name: &str, library: &str) -> Option<LibraryFootprint> {
        let wanted = library.rsplit(['\\', '/']).next().unwrap_or_default();
        let mut paths = self.paths.clone();
        paths.sort_by_key(|p| !file_name(p).eq_ignore_ascii_case(wanted));
        paths.into_iter().find_map(|path| {
            let library = self
                .read
                .entry(path.clone())
                .or_insert_with(|| read(&path).map(Arc::new));
            take(library.as_ref()?, name)
        })
    }
}

fn take(library: &Library, name: &str) -> Option<LibraryFootprint> {
    let (package, entry) = library.parts.iter().find_map(|(package, entries)| {
        let entry = entries.iter().find(|e| e.name.eq_ignore_ascii_case(name))?;
        Some((package, entry))
    })?;
    let footprint = Footprint::load(&streams_of(package, &entry.storage)).ok()?;
    let things: Vec<_> = footprint.objects.iter().map(Thing::of_library).collect();
    let mut models = models(package, "/Library/Models");
    let used: Vec<_> = things.iter().filter_map(|t| t.shape.model()).collect();
    models.retain(|id, _| used.contains(id));
    Some(LibraryFootprint {
        name: entry.name.clone(),
        library: library.file.clone(),
        description: footprint.param("DESCRIPTION").unwrap_or_default(),
        height: footprint.param("HEIGHT").unwrap_or_default(),
        things,
        models,
    })
}
