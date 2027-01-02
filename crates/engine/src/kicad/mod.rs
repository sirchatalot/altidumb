//! Importing designs from KiCad 6 and later.
//!
//! Written from KiCad's published description of its files, <https://dev-docs.kicad.org/en/file-formats/>, and
//! from openly licensed designs. Nothing here comes from KiCad's own code, which has another licence.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{Document, Fault, Netlist, Project, Result};

mod board;
mod draw;
mod names;
mod nodes;
mod project;
mod settings;
mod sheet;
mod symbol;

pub use board::{ImportedBoard, board};
use board::{Links, Naming};

/// Makes a project at `to` from a KiCad project, board or schematic, with its files beside it. KiCad's own files stay
/// as they are. Returns what is different now, for the user.
pub fn import(from: &Path, to: &Path) -> Result<Vec<String>> {
    let text = |extension: &str| -> Result<Option<String>> {
        let path = from.with_extension(extension);
        if !path.is_file() {
            return Ok(None);
        }
        let bytes = std::fs::read(path)?;
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    };
    let [settings, own_board] = [text("kicad_pro")?, text("kicad_pcb")?];
    let top = from.with_extension("kicad_sch");
    let made = match top.is_file() {
        true => project::sheets(&top, settings.as_deref())?,
        false => project::Sheets::default(),
    };
    if own_board.is_none() && made.files.is_empty() {
        return Err(Fault::NothingFromKicad.into());
    }

    // All of it is made elsewhere first, so that nothing is left behind if something goes wrong.
    let folder = std::env::temp_dir();
    let folder = folder.join(format!("altidumb-import-{}", crate::symbol::unique_id()));
    std::fs::create_dir_all(&folder)?;
    let board_name = from.with_extension("PcbDoc");
    let board_name = board_name.file_name().unwrap_or_default();
    let own_board = own_board
        .as_deref()
        .map(|text| (Path::new(board_name), text));
    let all = complete(&folder, made, own_board, settings.as_deref());
    // Nothing else is in it.
    let _ = std::fs::remove_dir_all(&folder);
    let (made, project) = all?;

    let paths: Vec<PathBuf> = made
        .files
        .iter()
        .map(|(n, _)| to.with_file_name(n))
        .collect();
    for path in paths.iter().map(PathBuf::as_path).chain([to]) {
        if path.exists() {
            let name = path.display().to_string();
            return Err(Fault::ThereAlready(name).into());
        }
    }
    for (path, (_, bytes)) in paths.iter().zip(&made.files) {
        crate::save::replace(path, bytes)?;
    }
    crate::save::replace(to, &project)?;
    Ok(made.notes)
}

/// Adds the board to the sheets, with their names for parts and nets, and makes the project file.
fn complete(
    folder: &Path,
    mut made: project::Sheets,
    board: Option<(&Path, &str)>,
    settings: Option<&str>,
) -> Result<(project::Sheets, Vec<u8>)> {
    let project = folder.join("Import.PrjPcb");
    Project::create(&project)?;
    let links = match made.files.is_empty() {
        true => Links::default(),
        false => links(folder, &project, &made.files)?,
    };
    if let Some((name, text)) = board {
        let board = board::linked(text, settings, &links)?;
        let path = folder.join(name);
        std::fs::write(&path, &board.bytes)?;
        Project::add_files(&project, &[path])?;
        let name = name.to_string_lossy().into_owned();
        made.files.push((name, board.bytes));
        made.notes.extend(board.notes);
    }
    set_options(&project, links.naming)?;
    Ok((made, std::fs::read(&project)?))
}

/// The options that make nets what they were. KiCad has nets of a single pin as well.
fn set_options(path: &Path, naming: Naming) -> Result<()> {
    let mut settings = Project::open(path)?.settings();
    settings.single_pin_nets = true;
    settings.number_local_nets = naming != Naming::Plain;
    settings.entry_names = naming != Naming::WithoutEntries;
    Project::save_settings(path, &settings)
}

/// What parts and nets are called in the project that the sheets make.
fn links(folder: &Path, project: &Path, files: &[(String, Vec<u8>)]) -> Result<Links> {
    let mut paths = Vec::new();
    for (name, bytes) in files {
        let path = folder.join(name);
        std::fs::write(&path, bytes)?;
        paths.push(path);
    }
    Project::add_files(project, &paths)?;
    let documents: HashMap<_, _> = paths
        .into_iter()
        .filter_map(|path| Some((path.clone(), Arc::new(Document::open(&path).ok()?))))
        .collect();
    let compiled = |naming: Naming| -> Result<Netlist> {
        set_options(project, naming)?;
        let project = Project::open(project)?;
        Ok(crate::compile(&project, |path| {
            documents.get(path).cloned()
        }))
    };
    let mut links = Links::default();
    let mut list = compiled(links.naming)?;
    for naming in [Naming::Numbered, Naming::WithoutEntries] {
        let mut names = BTreeSet::new();
        if list
            .nets
            .iter()
            .all(|net| names.insert(net.name.to_uppercase()))
        {
            break;
        }
        links.naming = naming;
        list = compiled(naming)?;
    }
    for part in &list.parts {
        // Of a part in several pieces, the first counts.
        let own = links.ids.entry(part.designator.clone());
        own.or_insert_with(|| part.id.clone());
    }
    for net in &list.nets {
        let pins: BTreeSet<_> = net.pins.iter().map(|p| (p.part, &p.number)).collect();
        for (part, number) in pins {
            let designator = list.parts[part].designator.clone();
            links
                .nets
                .insert((designator, number.clone()), net.name.clone());
        }
    }
    Ok(links)
}
