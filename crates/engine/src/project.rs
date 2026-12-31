//! `.PrjPcb` files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Kind, Result, Variant};

/// A project and its documents.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub path: PathBuf,
    pub documents: Vec<ProjectDocument>,
    /// Project parameters, as name and value.
    pub parameters: Vec<(String, String)>,
    pub options: Options,
    pub variants: Vec<Variant>,
    /// The names of nets that have a color of their own on sheets.
    pub net_colors: Vec<(String, crate::net_color::Rgb)>,
}

/// How far names connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Ports connect everywhere, labels on their sheet.
    Flat,
    /// Ports connect to the entries of their sheet's symbol.
    Hierarchical,
    /// Ports and labels connect everywhere.
    Global,
    /// As in a hierarchy, and power ports connect on their sheet only.
    Strict,
}

/// Which way designators count up on a sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    UpThenAcross,
    DownThenAcross,
    AcrossThenUp,
    #[default]
    AcrossThenDown,
}

/// How to report a violation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Level {
    #[serde(rename = "No Report")]
    NoReport,
    Warning,
    Error,
    #[serde(rename = "Fatal Error")]
    Fatal,
}

/// Which kinds of object may be on one net: the pins by electrical type, ports and sheet entries
/// by direction, and last what it means not to be connected.
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix(Vec<Vec<Level>>);

impl Matrix {
    pub const UNCONNECTED: usize = 16;

    pub fn level(&self, a: usize, b: usize) -> Level {
        let level = self.0.get(a).and_then(|row| row.get(b));
        level.copied().unwrap_or(Level::NoReport)
    }

    pub fn rows(&self) -> &[Vec<Level>] {
        &self.0
    }

    fn row(text: &str) -> Vec<Level> {
        let level = |c| match c {
            'W' => Level::Warning,
            'E' => Level::Error,
            'F' => Level::Fatal,
            _ => Level::NoReport,
        };
        text.trim().chars().map(level).collect()
    }
}

/// As in a new Altium project.
impl Default for Matrix {
    fn default() -> Self {
        let rows = [
            "NNNNNNNNNNNWNNNWW",
            "NNWNNNNWWWNWNWNWN",
            "NWEENEEEENEWNEEWN",
            "NNENNNWEENNWNENWN",
            "NNNNNNNNNNNNNNNNN",
            "NNENNNNEENNWNENWN",
            "NNEWNNWEENNWNENWN",
            "NWEENEENEEENNEENN",
            "NWEENEEEENEWNEEWW",
            "NWNNNNNENNEWNNEWN",
            "NNENNNNEEENWNENWN",
            "WWWWNWWNWWWNWWWNN",
            "NNNNNNNNNNNWNNNWW",
            "NWEENEEEENEWNEEWW",
            "NNENNNNEEENWNENWW",
            "WWWWNWWNWWWNWWWNW",
            "WNNNNNNNWNNNWWWWN",
        ];
        Self(rows.map(Self::row).into())
    }
}

/// The project options that decide what nets there are.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// `None` to go by what the sheets have.
    pub scope: Option<Scope>,
    pub channel_format: String,
    pub port_names: bool,
    pub entry_names: bool,
    pub power_first: bool,
    pub number_local_nets: bool,
    /// Whether nets with only one pin go to the board.
    pub single_pin_nets: bool,
    /// Whether swapped pins may be taken over from a board by exchanging net labels.
    pub swap_by_labels: bool,
    /// Whether they may change places on the symbol.
    pub swap_by_pins: bool,
    pub annotation_order: Order,
    /// How to report each kind of violation, where the project says so.
    pub levels: BTreeMap<usize, Level>,
    /// How to report two kinds of object on one net.
    pub matrix: Matrix,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scope: None,
            channel_format: "$Component_$RoomName".to_owned(),
            port_names: false,
            entry_names: true,
            power_first: false,
            number_local_nets: false,
            single_pin_nets: false,
            swap_by_labels: true,
            swap_by_pins: true,
            annotation_order: Order::default(),
            levels: BTreeMap::new(),
            matrix: Matrix::default(),
        }
    }
}

impl Options {
    fn set_level(&mut self, key: &str, value: &str) {
        let level = match value.trim() {
            "1" => Level::Warning,
            "2" => Level::Error,
            "3" => Level::Fatal,
            _ => Level::NoReport,
        };
        let number = key.get(4..).and_then(|n| n.parse().ok());
        self.levels.extend(number.map(|n| (n, level)));
    }

    fn set(&mut self, key: &str, value: &str) {
        let on = value.trim() == "1";
        match key.to_ascii_lowercase().as_str() {
            "hierarchymode" => {
                self.scope = match value.trim() {
                    "1" => Some(Scope::Flat),
                    "2" => Some(Scope::Hierarchical),
                    "3" => Some(Scope::Global),
                    "4" => Some(Scope::Strict),
                    _ => None,
                }
            }
            "channeldesignatorformatstring" => value.clone_into(&mut self.channel_format),
            "allowportnetnames" => self.port_names = on,
            "allowsheetentrynetnames" => self.entry_names = on,
            "powerportnamestakepriority" => self.power_first = on,
            "appendsheetnumbertolocalnets" => self.number_local_nets = on,
            "netlistsinglepinnets" => self.single_pin_nets = on,
            "pinswapby_netlabel" => self.swap_by_labels = on,
            "pinswapby_pin" => self.swap_by_pins = on,
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectDocument {
    /// As written in the project file.
    pub name: String,
    /// Where the file is, or would be if it is missing.
    pub path: PathBuf,
    pub exists: bool,
    /// `None` for files that aren't designs or libraries.
    pub kind: Option<Kind>,
}

impl Project {
    /// A project of one sheet, for those that are in none.
    pub fn of_sheet(path: &Path) -> Self {
        let name = path.file_name().unwrap_or_default();
        Self {
            path: path.to_owned(),
            documents: vec![ProjectDocument {
                name: name.to_string_lossy().into_owned(),
                path: path.to_owned(),
                exists: true,
                kind: Kind::of(path),
            }],
            parameters: Vec::new(),
            options: Options::default(),
            variants: Vec::new(),
            net_colors: Vec::new(),
        }
    }

    pub fn open(path: &Path) -> Result<Self> {
        Self::parse(path, &decode(&std::fs::read(path)?))
    }

    /// Whether a file belongs to this project.
    pub fn lists(&self, document: &Path) -> bool {
        let mut own = self.documents.iter();
        own.any(|d| crate::special::same_file(&d.path, document))
    }

    /// Finds the project file that lists `document`, searching its folder and parent folders. There can be several,
    /// so this is only for documents whose project isn't open.
    pub fn find_for(document: &Path) -> Option<Self> {
        let mut folder = document.parent().filter(|p| !p.as_os_str().is_empty())?;
        for _ in 0..3 {
            let mut candidates: Vec<PathBuf> = std::fs::read_dir(folder)
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|entry| Some(entry.ok()?.path()))
                .filter(|p| {
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"))
                })
                .collect();
            candidates.sort();
            for candidate in candidates {
                if let Ok(project) = Self::open(&candidate)
                    && project.lists(document)
                {
                    return Some(project);
                }
            }
            folder = folder.parent().filter(|p| !p.as_os_str().is_empty())?;
        }
        None
    }

    pub(crate) fn parse(path: &Path, text: &str) -> Result<Self> {
        let folder = path.parent().unwrap_or(Path::new(""));
        let mut documents = Vec::new();
        let mut parameters = Vec::new();
        let mut options = Options::default();
        let mut is_project = false;
        let mut net_colors = Vec::new();
        let mut section = String::new();
        let mut name = None;
        for line in text.lines().map(str::trim) {
            if let Some(title) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = title.to_ascii_lowercase();
                is_project |= section == "design";
                name = None;
            } else if let Some((key, value)) = line.split_once('=') {
                if section == "design" {
                    options.set(key, value);
                } else if crate::net_color::is_section(&section) {
                    net_colors.extend(crate::net_color::read(value));
                } else if section == "electrical rules check" {
                    options.set_level(key, value);
                } else if section == "annotate" && key.eq_ignore_ascii_case("SortOrder") {
                    options.annotation_order = match value.trim() {
                        "0" => Order::UpThenAcross,
                        "1" => Order::DownThenAcross,
                        "2" => Order::AcrossThenUp,
                        _ => Order::AcrossThenDown,
                    };
                } else if section == "erc connection matrix" {
                    let row = key.get(1..).and_then(|n| n.parse::<usize>().ok());
                    let rows = &mut options.matrix.0;
                    if let Some(row) = row.and_then(|n| rows.get_mut(n.wrapping_sub(1))) {
                        *row = Matrix::row(value);
                    }
                } else if is_numbered(&section, "document")
                    && key.eq_ignore_ascii_case("DocumentPath")
                {
                    let (path, exists) = locate(folder, value);
                    let kind = Kind::of(&path);
                    documents.push(ProjectDocument {
                        name: value.into(),
                        path,
                        exists,
                        kind,
                    });
                } else if is_numbered(&section, "parameter") {
                    if key.eq_ignore_ascii_case("Name") {
                        name = Some(value.to_owned());
                    } else if key.eq_ignore_ascii_case("Value") {
                        parameters.extend(name.take().map(|name| (name, value.to_owned())));
                    }
                }
            }
        }
        if !is_project {
            return Err(Error::NotAProject);
        }
        Ok(Self {
            path: path.to_owned(),
            documents,
            parameters,
            options,
            variants: crate::variants::read(text),
            net_colors,
        })
    }
}

/// Newer projects are UTF-8, older ones use the Windows encoding.
pub(crate) fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    altium::encoding::decode_utf8_or_1252(bytes)
}

fn is_numbered(section: &str, word: &str) -> bool {
    section
        .strip_prefix(word)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Finds a file named in a project. Paths use backslashes, and Windows ignores case, so a name
/// may differ in case from the file on disk.
fn locate(folder: &Path, name: &str) -> (PathBuf, bool) {
    let mut found = folder.to_owned();
    let mut exists = true;
    for part in name
        .split(['\\', '/'])
        .filter(|p| !p.is_empty() && *p != ".")
    {
        if part == ".." {
            if !found.pop() {
                found.push("..");
            }
            continue;
        }
        let exact = found.join(part);
        if exists && !exact.exists() {
            let other = std::fs::read_dir(&found).ok().and_then(|entries| {
                let mut names = entries.filter_map(|e| Some(e.ok()?.file_name()));
                names.find(|n| n.to_string_lossy().eq_ignore_ascii_case(part))
            });
            if let Some(other) = other {
                found.push(other);
                continue;
            }
            exists = false;
        }
        found = exact;
    }
    (found, exists)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_documents_and_parameters() {
        let text = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Sheets\\Top.SchDoc\r\n\
                    [Document2]\r\nDocumentPath=..\\Notes.txt\r\n[DocumentOther]\r\nDocumentPath=x\r\n\
                    [Parameter1]\r\nName=Rev\r\nValue=A=1\r\n";
        let project = Project::parse(Path::new("/none/project/P.PrjPcb"), text).unwrap();
        let names: Vec<_> = project.documents.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Sheets\\Top.SchDoc", "..\\Notes.txt"]);
        assert_eq!(
            project.documents[0].path,
            Path::new("/none/project/Sheets/Top.SchDoc")
        );
        assert_eq!(project.documents[0].kind, Some(Kind::Schematic));
        assert_eq!(project.documents[1].path, Path::new("/none/Notes.txt"));
        assert_eq!(project.documents[1].kind, None);
        assert_eq!(project.parameters, [("Rev".to_owned(), "A=1".to_owned())]);
    }

    #[test]
    fn other_text_is_refused() {
        assert!(matches!(
            Project::parse(Path::new("x"), "hello"),
            Err(Error::NotAProject)
        ));
    }
}
