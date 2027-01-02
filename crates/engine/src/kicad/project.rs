//! The sheets of a KiCad project, from the first one down.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use altium::pcb::is_on_network;

use super::names::Aliases;
use super::nodes::Node;
use super::settings::Settings;
use super::sheet::{About, Loss, Losses, sheet};
use crate::{Fault, Result};

/// More than anyone draws. Files that name each other in circles would go on without end.
const MOST: usize = 2000;
const DEEPEST: usize = 40;

/// Files that were made, by their names, and what is different from the originals.
#[derive(Default)]
pub(super) struct Sheets {
    pub files: Vec<(String, Vec<u8>)>,
    pub notes: Vec<String>,
}

/// A use of a sheet. KiCad gives its parts designators of their own in each, so each becomes a file.
struct Use {
    path: PathBuf,
    /// The ids of the sheet symbols above it, as KiCad writes them.
    id: String,
    name: String,
    /// The uses that its sheet symbols stand for, in order.
    below: Vec<usize>,
}

fn read(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|_| Fault::NoSheet(path.display().to_string()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) fn sheets(top: &Path, project: Option<&str>) -> Result<Sheets> {
    let settings = project.map(Settings::read).unwrap_or_default();
    let mut texts: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut waiting = vec![top.to_owned()];
    while let Some(path) = waiting.pop() {
        if texts.contains_key(&path) {
            continue;
        }
        let text = read(&path)?;
        let file = Node::read(&text).ok_or(Fault::Unreadable)?;
        check(&file)?;
        waiting.extend(file.all("sheet").filter_map(|s| file_of(s, &path)));
        texts.insert(path, text);
    }
    let files = texts
        .iter()
        .map(|(path, text)| Some((path, Node::read(text)?)));
    let files: BTreeMap<_, _> = files.collect::<Option<_>>().ok_or(Fault::Unreadable)?;
    let mut aliases = Aliases::new();
    for alias in files.values().flat_map(|f| f.all("bus_alias")) {
        let members = alias.words("members").into_iter().map(str::to_owned);
        aliases.insert(alias.text(1).to_owned(), members.collect());
    }

    let mut taken = BTreeSet::new();
    let id = files[&top.to_owned()].get("uuid").map_or("", |u| u.text(1));
    let mut uses = Vec::new();
    let first = (top.to_owned(), format!("/{id}"));
    add(&files, first, &mut uses, &mut taken, 0)?;

    let name = top
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut lost = Losses::new();
    let mut out = Sheets::default();
    for (at, own) in uses.iter().enumerate() {
        let below: Vec<String> = own.below.iter().map(|&b| uses[b].name.clone()).collect();
        let file = &files[&own.path];
        let about = About {
            path: &own.id,
            project: &name,
            aliases: &aliases,
            variables: &variables(file, &settings, &name),
            below: &below,
            number: at + 1,
        };
        let (bytes, own_losses) = sheet(file, &about)?;
        for (what, count) in own_losses {
            *lost.entry(what).or_default() += count;
        }
        out.files.push((own.name.clone(), bytes));
    }
    for (what, count) in lost {
        let text = match what {
            Loss::Picture => "Pictures left out",
            Loss::Table => "Tables left out",
            Loss::Symbol => "Parts left out, because their symbol is missing",
        };
        out.notes.push(format!("{text}: {count}"));
    }
    Ok(out)
}

fn check(file: &Node) -> Result<()> {
    if file.name() != "kicad_sch" {
        return Err(Fault::Unreadable.into());
    }
    let version = file
        .get("version")
        .and_then(|v| v.text(1).parse::<u32>().ok());
    match version {
        Some(version) if version >= super::board::OLDEST => Ok(()),
        _ => Err(Fault::OldKicad.into()),
    }
}

/// The file that a sheet symbol stands for. Its path is from the file that it is in.
fn file_of(symbol: &Node, from: &Path) -> Option<PathBuf> {
    let keys = ["Sheetfile", "Sheet file"];
    let name = keys
        .iter()
        .find_map(|key| symbol.all("property").find(|p| p.text(1) == *key));
    let name = name
        .map(|p| p.text(2))
        .filter(|n| !n.is_empty() && !is_on_network(n))?;
    Some(from.with_file_name(name.replace('\\', "/")))
}

fn add(
    files: &BTreeMap<&PathBuf, Node>,
    (path, id): (PathBuf, String),
    uses: &mut Vec<Use>,
    taken: &mut BTreeSet<String>,
    depth: usize,
) -> Result<usize> {
    if uses.len() >= MOST || depth > DEEPEST {
        return Err(Fault::SheetsInCircles.into());
    }
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut names = (1..).map(|number| match number {
        1 => format!("{stem}.SchDoc"),
        _ => format!("{stem}_{number}.SchDoc"),
    });
    // Some systems don't tell capitals from small letters in names of files.
    let name = names.find(|name| taken.insert(name.to_lowercase()));
    let at = uses.len();
    uses.push(Use {
        path: path.clone(),
        id: id.clone(),
        name: name.unwrap_or_default(),
        below: Vec::new(),
    });
    for symbol in files[&path].all("sheet") {
        let own = symbol.get("uuid").map_or("", |u| u.text(1));
        let file = file_of(symbol, &path).ok_or(Fault::Unreadable)?;
        let below = (file, format!("{id}/{own}"));
        let below = add(files, below, uses, taken, depth + 1)?;
        uses[at].below.push(below);
    }
    Ok(at)
}

/// What `${NAME}` stands for on a sheet: what the project says, and the sheet's own title block.
fn variables(file: &Node, settings: &Settings, project: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::from([("PROJECTNAME".to_owned(), project.to_owned())]);
    if let Some(block) = file.get("title_block") {
        let named = [
            ("title", "TITLE"),
            ("date", "ISSUE_DATE"),
            ("rev", "REVISION"),
            ("company", "COMPANY"),
        ];
        for (key, name) in named {
            if let Some(text) = block.get(key).map(|n| n.text(1)).filter(|t| !t.is_empty()) {
                out.insert(name.to_owned(), text.to_owned());
            }
        }
    }
    out.extend(settings.variables.clone());
    out
}
