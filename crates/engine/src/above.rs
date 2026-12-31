//! What a sheet gets from the sheets above it: the parameters of its sheet symbols, and those of the sheets that they
//! are on. [`Netlist`](crate::Netlist) has them for each use of a sheet. Here is what a drawing of the sheet can show,
//! which is the same for all uses.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use altium::sch::Document as SheetDocument;

use crate::compile::{DEEPEST, repeat};
use crate::schematic::{sheet_file, sheet_symbol_name};
use crate::special::{is_worked_out, sheet_parameters, sheet_symbol_parameters};
use crate::{Document, Kind, Project};

/// Names and values, the first of a name counts.
type Values = Vec<(String, String)>;

/// Files can be crafted so that there are endless ways from the top to a sheet.
const MOST_STEPS: usize = 10_000;

/// The parameters that a sheet gets from above, each from the top sheet down.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Above {
    /// Those of the sheets above it. Its own come before them.
    pub sheets: Vec<Values>,
    /// Those of the sheet symbols that lead to it. They come before its own.
    pub symbols: Vec<Values>,
}

/// What the sheets below one need to know about it.
#[derive(Debug, Default)]
struct Links {
    parameters: Values,
    symbols: Vec<Link>,
}

#[derive(Debug)]
struct Link {
    /// The names of the files that it stands for, in small letters and without folders.
    files: Vec<String>,
    name: String,
    parameters: Values,
}

fn last_part(name: &str) -> String {
    let last = name.trim().rsplit(['\\', '/']).next();
    last.unwrap_or_default().to_lowercase()
}

impl Links {
    fn of(sheet: &SheetDocument) -> Self {
        let own = sheet_parameters(sheet).map(|p| (p.name.clone(), p.value.clone()));
        let symbols = (0..sheet.sheet_symbols.len()).map(|i| Link {
            files: sheet_file(sheet, i).split(';').map(last_part).collect(),
            name: sheet_symbol_name(sheet, i),
            parameters: sheet_symbol_parameters(sheet, i),
        });
        Self {
            // A number or name of the sheet above isn't that of this one.
            parameters: own
                .filter(|(name, _)| !is_worked_out(&name.trim().to_ascii_uppercase()))
                .collect(),
            symbols: symbols.collect(),
        }
    }

    /// Reads a file, or takes what was read before if it is still the same.
    fn read(path: &Path) -> Option<Arc<Self>> {
        type Known = HashMap<PathBuf, (SystemTime, u64, Arc<Links>)>;
        static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
        let lock = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let about = std::fs::metadata(path).ok()?;
        let (time, size) = (about.modified().ok()?, about.len());
        if let Some((known, length, links)) = lock().get_or_insert_default().get(path)
            && (*known, *length) == (time, size)
        {
            return Some(Arc::clone(links));
        }
        let sheet = SheetDocument::from_bytes(std::fs::read(path).ok()?).ok()?;
        let links = Arc::new(Self::of(&sheet));
        let entry = (time, size, Arc::clone(&links));
        lock()
            .get_or_insert_default()
            .insert(path.to_owned(), entry);
        Some(links)
    }
}

/// One way from the top to a sheet: sheets and their symbols by number, from the sheet up.
type Way = Vec<(usize, usize)>;

struct Search<'a> {
    sheets: &'a [(PathBuf, Arc<Links>)],
    /// For each sheet, the symbols that stand for it.
    uses: Vec<Way>,
    found: Vec<Way>,
    steps: usize,
}

impl Search<'_> {
    /// Follows all symbols of a sheet up. `None` if there are too many.
    fn climb(&mut self, sheet: usize, way: &mut Way) -> Option<()> {
        self.steps += 1;
        if self.steps > MOST_STEPS {
            return None;
        }
        if self.uses[sheet].is_empty() {
            self.found.push(way.clone());
        }
        for (parent, symbol) in self.uses[sheet].clone() {
            // Sheets that contain themselves have no top.
            if way.len() < DEEPEST && !way.iter().any(|(s, _)| *s == parent) {
                way.push((parent, symbol));
                self.climb(parent, way)?;
                way.pop();
            }
        }
        Some(())
    }
}

/// The values of a name in each layer.
fn values<'a>(layers: &'a [Values], name: &str) -> Vec<&'a str> {
    let of = |layer: &'a Values| {
        let mut own = layer.iter();
        own.find(|(n, _)| n.trim().eq_ignore_ascii_case(name.trim()))
            .map(|(_, value)| value.as_str())
    };
    layers.iter().filter_map(of).collect()
}

/// Keeps what is the same in all uses, whichever of them a formula would be worked out for.
fn shared(all: Vec<Vec<Values>>) -> Vec<Values> {
    let is_shared = |name: &str| {
        let first = values(&all[0], name);
        first.iter().all(|value| !value.starts_with('='))
            && all.iter().all(|layers| values(layers, name) == first)
    };
    let layers = all[0].iter().map(|layer| {
        let kept = layer.iter().filter(|(name, _)| is_shared(name));
        kept.cloned().collect()
    });
    layers.collect()
}

impl Above {
    /// Works it out for a sheet of a project. `open` gives documents that are open, so that changes that aren't saved
    /// count.
    pub fn of(
        path: &Path,
        project: &Project,
        open: &dyn Fn(&Path) -> Option<Arc<Document>>,
    ) -> Self {
        let is_sheet = |d: &&crate::ProjectDocument| d.exists && d.kind == Some(Kind::Schematic);
        let all: Vec<_> = project.documents.iter().filter(is_sheet).collect();
        if Kind::of(path) != Some(Kind::Schematic) || all.len() < 2 {
            return Self::default();
        }
        let read = |path: &Path| match open(path) {
            Some(document) => {
                let sheet = document.pages.first()?.content.sheet()?;
                Some(Arc::new(Links::of(&sheet.document)))
            }
            None => Links::read(path),
        };
        let sheets = all.iter();
        let sheets = sheets.filter_map(|d| Some((d.path.clone(), read(&d.path)?)));
        let sheets: Vec<_> = sheets.collect();
        let same = |(own, _): &(PathBuf, Arc<Links>)| crate::special::same_file(own, path);
        let Some(this) = sheets.iter().position(same) else {
            return Self::default();
        };
        // The first of a name counts, as when the project is compiled.
        let mut numbers = HashMap::new();
        for (number, (path, _)) in sheets.iter().enumerate() {
            let name = last_part(&path.to_string_lossy());
            numbers.entry(name).or_insert(number);
        }
        let mut uses = vec![Way::new(); sheets.len()];
        for (parent, (_, links)) in sheets.iter().enumerate() {
            for (symbol, link) in links.symbols.iter().enumerate() {
                for child in link.files.iter().filter_map(|file| numbers.get(file)) {
                    uses[*child].push((parent, symbol));
                }
            }
        }
        let mut search = Search {
            sheets: &sheets,
            uses,
            found: Vec::new(),
            steps: 0,
        };
        if search.climb(this, &mut Way::new()).is_none() {
            return Self::default();
        }
        Self::along(search.sheets, &search.found)
    }

    fn along(sheets: &[(PathBuf, Arc<Links>)], ways: &[Way]) -> Self {
        let link = |(sheet, symbol): (usize, usize)| &sheets[sheet].1.symbols[symbol];
        let repeats = |way: &Way| way.iter().any(|at| repeat(&link(*at).name).is_some());
        let above = |way: &Way| {
            let sheets = way
                .iter()
                .rev()
                .map(|(s, _)| sheets[*s].1.parameters.clone());
            sheets.collect::<Vec<_>>()
        };
        let passed = |way: &Way| {
            let symbols = way.iter().rev().map(|at| link(*at).parameters.clone());
            symbols.collect::<Vec<_>>()
        };
        match ways {
            [] => Self::default(),
            [way] if !repeats(way) => {
                let mut symbols = passed(way);
                for (layer, at) in symbols.iter_mut().zip(way.iter().rev()) {
                    layer.push(("RoomName".to_owned(), link(*at).name.clone()));
                }
                Self {
                    sheets: above(way),
                    symbols,
                }
            }
            _ => Self {
                sheets: shared(ways.iter().map(above).collect()),
                symbols: shared(ways.iter().map(passed).collect()),
            },
        }
    }
}
