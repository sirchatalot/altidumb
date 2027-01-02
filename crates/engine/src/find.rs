//! Lists what is in many libraries, for finding a component. Nothing is drawn, so hundreds of them take seconds.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::{Layout, Package, Params, Records};
use serde::Serialize;

use crate::Kind;
use crate::footprint::Footprint;
use crate::footprint_library::Footprints;
use crate::library::{Format, entries, streams_of};
use crate::symbol::fields;
use crate::symbol_library::Symbols;

/// A symbol or a footprint in a library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedComponent {
    pub library: PathBuf,
    pub name: String,
    pub description: String,
    /// How many parts a symbol has.
    pub parts: i32,
    /// Names and values, with the footprints of a symbol. Empty ones are left out.
    pub parameters: Vec<(String, String)>,
}

/// Lists the symbols of libraries, or their footprints. Also says which couldn't be read.
pub fn list_components(
    paths: &[PathBuf],
    footprints: bool,
) -> (Vec<ListedComponent>, Vec<PathBuf>) {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(path) = paths.get(at) else {
                return done;
            };
            done.push((at, read(path, footprints)));
        }
    };
    // Each has a whole library in memory, so there are only a few.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let mut lists = if cfg!(target_family = "wasm") || threads == 1 {
        work()
    } else {
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            let done = threads.into_iter().map(|t| t.join());
            done.flat_map(|d| d.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        })
    };
    lists.sort_by_key(|(at, _)| *at);
    let (mut found, mut unread) = (Vec::new(), Vec::new());
    for (at, list) in lists {
        match list {
            Some(list) => found.extend(list),
            None => unread.push(paths[at].clone()),
        }
    }
    (found, unread)
}

/// The most libraries that are taken from a folder, in case somebody chooses a whole disk.
const MOST: usize = 2000;
/// How deep folders in folders are looked through.
const DEEPEST: usize = 10;

/// Finds libraries of symbols, or of footprints, in a folder and those inside it.
pub fn libraries_in(folder: &Path, footprints: bool) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    // Only the folder itself has to be readable.
    let mut pending = vec![(std::fs::read_dir(folder)?, 0)];
    while let Some((entries, depth)) = pending.pop() {
        for entry in entries.flatten() {
            // `History` has older versions of files. Links could lead back to where they are.
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                if depth < DEEPEST
                    && !name.eq_ignore_ascii_case("History")
                    && let Ok(inside) = std::fs::read_dir(&path)
                {
                    pending.push((inside, depth + 1));
                }
                continue;
            }
            let is_wanted = match Kind::of(&path) {
                Some(Kind::SymbolLibrary) => !footprints,
                Some(Kind::FootprintLibrary) => footprints,
                Some(Kind::IntegratedLibrary) => true,
                _ => false,
            };
            if is_wanted {
                found.push(path);
            }
            if found.len() == MOST {
                found.sort();
                return Ok(found);
            }
        }
    }
    found.sort();
    Ok(found)
}

fn read(path: &Path, footprints: bool) -> Option<Vec<ListedComponent>> {
    let kind = Kind::of(path)?;
    let bytes = std::fs::read(path).ok()?;
    let sources = match (kind, footprints) {
        (Kind::SymbolLibrary, false) | (Kind::FootprintLibrary, true) => vec![bytes],
        (Kind::IntegratedLibrary, false) => {
            altium::IntegratedLibrary::schematic_sources(bytes).ok()?
        }
        (Kind::IntegratedLibrary, true) => {
            altium::IntegratedLibrary::footprint_sources(bytes).ok()?
        }
        _ => return Some(Vec::new()),
    };
    let mut found = Vec::new();
    for source in sources {
        found.extend(components(&Package::open(source).ok()?, path, footprints)?);
    }
    Some(found)
}

/// Lists what is in one library that is open.
pub(crate) fn components(
    package: &Package,
    path: &Path,
    footprints: bool,
) -> Option<Vec<ListedComponent>> {
    if footprints {
        list::<Footprints>(package, path, footprint)
    } else {
        list::<Symbols>(package, path, symbol)
    }
}

type Details = (String, i32, Vec<(String, String)>);

fn list<F: Format>(
    package: &Package,
    path: &Path,
    details: impl Fn(&Package, &str) -> Option<Details>,
) -> Option<Vec<ListedComponent>> {
    let entries = entries::<F>(package).ok()?.into_iter();
    let listed = entries.map(|entry| {
        // One that can't be taken apart still has a name.
        let details = details(package, &entry.storage);
        let (description, parts, parameters) =
            details.unwrap_or_else(|| (String::new(), 1, Vec::new()));
        ListedComponent {
            library: path.to_owned(),
            name: entry.name,
            description,
            parts,
            parameters,
        }
    });
    Some(listed.collect())
}

fn footprint(package: &Package, storage: &str) -> Option<Details> {
    let footprint = Footprint::load(&streams_of(package, storage)).ok()?;
    let text = |key| footprint.param(key).unwrap_or_default();
    let mut parameters = vec![("Pads".to_owned(), footprint.pads().to_string())];
    // Without a height, it says 0.
    let height = text("HEIGHT");
    if height
        .trim_end_matches("mil")
        .parse::<f64>()
        .is_ok_and(|h| h > 0.0)
    {
        parameters.push(("Height".to_owned(), height));
    }
    Some((text("DESCRIPTION"), 1, parameters))
}

fn symbol(package: &Package, storage: &str) -> Option<Details> {
    let data = package
        .contents()
        .streams
        .get(&format!("/{storage}/Data"))?;
    let records = Records::parse(Layout::Blocks, data)?;
    let mut records = records.items.iter().map(|r| r.params());
    let first = records.next()??;
    let mut parameters = Vec::new();
    for record in records.flatten() {
        let get = |key| record.get(key).unwrap_or_default();
        let (name, value) = match fields::int(&record, "RECORD") {
            // Those of pins and footprints have an owner that isn't the symbol, which is the first record.
            PARAMETER if fields::int(&record, "OwnerIndex") == 0 => (get("Name"), get("Text")),
            MODEL if is_footprint(&record) => ("Footprint".to_owned(), get("ModelName")),
            _ => continue,
        };
        // A star stands for a value that isn't known.
        if !value.is_empty() && value != "*" {
            parameters.push((name, value));
        }
    }
    let parts = fields::int(&first, "PartCount").saturating_sub(1).max(1);
    let description = first.get("ComponentDescription").unwrap_or_default();
    Some((description, parts, parameters))
}

const PARAMETER: i32 = 41;
const MODEL: i32 = 45;

fn is_footprint(model: &Params) -> bool {
    let kind = model.get("ModelType").unwrap_or_default();
    kind.eq_ignore_ascii_case("PCBLIB")
}
