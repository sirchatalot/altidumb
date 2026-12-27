//! `.PrjPcb` files.

use std::path::{Path, PathBuf};

use crate::{Error, Kind, Result};

/// A project and its documents.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub path: PathBuf,
    pub documents: Vec<ProjectDocument>,
    /// Project parameters, as name and value.
    pub parameters: Vec<(String, String)>,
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
    pub fn open(path: &Path) -> Result<Self> {
        Self::parse(path, &decode(&std::fs::read(path)?))
    }

    fn parse(path: &Path, text: &str) -> Result<Self> {
        let folder = path.parent().unwrap_or(Path::new(""));
        let mut documents = Vec::new();
        let mut parameters = Vec::new();
        let mut is_project = false;
        let mut section = String::new();
        let mut name = None;
        for line in text.lines().map(str::trim) {
            if let Some(title) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = title.to_ascii_lowercase();
                is_project |= section == "design";
                name = None;
            } else if let Some((key, value)) = line.split_once('=') {
                if is_numbered(&section, "document") && key.eq_ignore_ascii_case("DocumentPath") {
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
        })
    }
}

/// Newer projects are UTF-8, older ones use the Windows encoding.
fn decode(bytes: &[u8]) -> String {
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
