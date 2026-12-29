//! New projects, and which files belong to one.

use std::path::{Component, Path, PathBuf};

use crate::project::{Project, decode};
use crate::project_options::Lines;
use crate::symbol::unique_id;
use crate::{Error, Result};

/// What Altium writes for a document, with its usual options.
const OPTIONS: [(&str, &str); 14] = [
    ("AnnotationEnabled", "1"),
    ("AnnotateStartValue", "1"),
    ("AnnotationIndexControlEnabled", "0"),
    ("AnnotateSuffix", ""),
    ("AnnotateScope", "All"),
    ("AnnotateOrder", "-1"),
    ("DoLibraryUpdate", "1"),
    ("DoDatabaseUpdate", "1"),
    ("ClassGenCCAutoEnabled", "1"),
    ("ClassGenCCAutoRoomEnabled", "0"),
    ("ClassGenNCAutoScope", "None"),
    ("DItemRevisionGUID", ""),
    ("GenerateClassCluster", "0"),
    ("DocumentUniqueId", ""),
];

/// The options that decide how a design connects. All others have what Altium takes without them.
const DESIGN: [(&str, &str); 13] = [
    ("Version", "1.0"),
    ("HierarchyMode", "0"),
    ("ChannelRoomNamingStyle", "0"),
    ("ChannelDesignatorFormatString", "$Component_$RoomName"),
    ("ChannelRoomLevelSeperator", "_"),
    ("OutputPath", ""),
    ("AllowPortNetNames", "0"),
    ("AllowSheetEntryNetNames", "1"),
    ("AppendSheetNumberToLocalNets", "0"),
    ("NetlistSinglePinNets", "0"),
    ("PowerPortNamesTakePriority", "0"),
    ("PinSwapBy_Netlabel", "1"),
    ("PinSwapBy_Pin", "1"),
];

/// The number of a section such as `[Document3]`.
fn number(title: &[u8]) -> Option<usize> {
    let title = std::str::from_utf8(title).ok()?.to_ascii_lowercase();
    title.strip_prefix("document")?.parse().ok()
}

/// A path as project files have it: from the folder of the project, with backslashes. One on another disk
/// is written whole.
fn from_project(project: &Path, path: &Path) -> String {
    let folder = project.parent().unwrap_or(Path::new(""));
    let (own, there): (Vec<_>, Vec<_>) =
        (path.components().collect(), folder.components().collect());
    let same = own.iter().zip(&there).take_while(|(a, b)| a == b).count();
    if same == 0 && !there.is_empty() {
        return path.to_string_lossy().into_owned();
    }
    let up = there[same..].iter().map(|_| "..".to_owned());
    let down = own[same..].iter().map(|part| match part {
        Component::Normal(name) => name.to_string_lossy().into_owned(),
        other => other.as_os_str().to_string_lossy().into_owned(),
    });
    up.chain(down).collect::<Vec<_>>().join("\\")
}

impl Project {
    /// Writes a project without any files.
    pub fn create(path: &Path) -> Result<()> {
        let mut text = String::from("[Design]\r\n");
        for (key, value) in DESIGN {
            text += &format!("{key}={value}\r\n");
        }
        Self::parse(path, &text)?;
        Ok(crate::save::replace(path, text.as_bytes())?)
    }

    /// Adds files after those that the project has. Those that it has already stay where they are.
    pub fn add_files(path: &Path, files: &[PathBuf]) -> Result<()> {
        let bytes = std::fs::read(path)?;
        let project = Self::parse(path, &decode(&bytes))?;
        let mut lines = Lines::of(&bytes);
        let mut known: Vec<_> = project.documents.iter().map(|d| d.path.clone()).collect();
        for file in files {
            if known.contains(file) {
                continue;
            }
            let titles = (0..lines.lines.len()).filter_map(|i| Some((i, number(lines.title(i)?)?)));
            let titles: Vec<_> = titles.collect();
            let next = titles.iter().map(|(_, n)| n + 1).max().unwrap_or(1);
            let last = titles
                .last()
                .and_then(|(_, n)| lines.section(|t| number(t) == Some(*n)));
            let at = last.map_or(lines.lines.len(), |section| section.end);
            let at = lines.add_section(&format!("Document{next}"), at);
            let id = unique_id();
            let options = OPTIONS.map(|(key, value)| match key {
                "DocumentUniqueId" => (key, id.as_str()),
                _ => (key, value),
            });
            let name = from_project(path, file);
            let mut new = vec![lines.line("DocumentPath", &name)?];
            for (key, value) in options {
                new.push(lines.line(key, value)?);
            }
            // What comes after has an empty line before it, like everything else.
            if at < lines.lines.len() {
                let end = lines.line("", "")?;
                new.push(end[1..].to_vec());
            }
            lines.lines.splice(at..at, new);
            known.push(file.clone());
        }
        Self::write_files(path, &bytes, &lines.lines.concat(), &known)
    }

    /// Takes a file out of the project. The file itself stays where it is.
    pub fn remove_file(path: &Path, file: &Path) -> Result<()> {
        let bytes = std::fs::read(path)?;
        let project = Self::parse(path, &decode(&bytes))?;
        let mut lines = Lines::of(&bytes);
        let place = project.documents.iter().position(|d| d.path == file);
        let titles = |lines: &Lines| -> Vec<usize> {
            let all = 0..lines.lines.len();
            all.filter(|&i| lines.title(i).and_then(number).is_some())
                .collect()
        };
        // Documents are in the order of their sections, but a section may have no path.
        let has_path = |lines: &Lines, title: usize| {
            let own = title + 1..lines.lines.len();
            let mut own = own.take_while(|&i| lines.title(i).is_none());
            own.any(|i| {
                let text = lines.text(i).to_ascii_lowercase();
                text.starts_with(b"documentpath=")
            })
        };
        let with_paths = titles(&lines).into_iter().filter(|&t| has_path(&lines, t));
        let title = place.and_then(|place| with_paths.clone().nth(place));
        let title = title.ok_or(Error::Setting)?;
        let end = (title + 1..lines.lines.len()).find(|&i| lines.title(i).is_some());
        lines.lines.drain(title..end.unwrap_or(lines.lines.len()));
        // The numbers have no gaps.
        for (i, title) in titles(&lines).into_iter().enumerate() {
            if number(lines.title(title).unwrap_or_default()) != Some(i + 1) {
                let text = lines.lines[title].clone();
                let from = text.iter().position(|b| *b == b'[').unwrap_or(0);
                let to = text.iter().position(|b| *b == b']').unwrap_or(text.len());
                let name = format!("[Document{}", i + 1);
                lines.lines[title] = [&text[..from], name.as_bytes(), &text[to..]].concat();
            }
        }
        let mut wanted: Vec<_> = project.documents.iter().map(|d| d.path.clone()).collect();
        wanted.retain(|p| p != file);
        Self::write_files(path, &bytes, &lines.lines.concat(), &wanted)
    }

    /// Writes the project if it has exactly the files that it should, and all else is as it was.
    fn write_files(path: &Path, old: &[u8], new: &[u8], wanted: &[PathBuf]) -> Result<()> {
        if old == new {
            return Ok(());
        }
        let (before, now) = (
            Self::parse(path, &decode(old))?,
            Self::parse(path, &decode(new))?,
        );
        let is_right = now.documents.iter().map(|d| &d.path).eq(wanted)
            && now.settings() == before.settings()
            && now.variants == before.variants;
        if !is_right {
            return Err(Error::Setting);
        }
        Ok(crate::save::replace(path, new)?)
    }
}

#[cfg(test)]
mod tests {
    use super::from_project;
    use std::path::Path;

    #[test]
    fn paths_are_from_the_project() {
        let name = |path: &str| from_project(Path::new("/a/b/x.PrjPcb"), Path::new(path));
        assert_eq!(name("/a/b/Sheet.SchDoc"), "Sheet.SchDoc");
        assert_eq!(name("/a/b/lib/one.PcbLib"), "lib\\one.PcbLib");
        assert_eq!(name("/a/c/one.PcbLib"), "..\\c\\one.PcbLib");
    }
}
