//! What can be changed about a project, and writing it into the project file without touching the rest.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::check;
use crate::project::{Level, Project};
use crate::{Error, Result};

/// How one kind of violation is reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckLevel {
    /// The number that project files know it by.
    pub number: usize,
    pub group: String,
    pub name: String,
    pub level: Level,
}

/// The options that we have a use for. Project files have many more, which stay as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettings {
    /// How far names connect: 0 goes by what the sheets have, then flat, hierarchical, global and
    /// strictly hierarchical.
    pub scope: i32,
    pub port_names: bool,
    pub entry_names: bool,
    pub single_pin_nets: bool,
    pub number_local_nets: bool,
    pub power_first: bool,
    pub swap_by_labels: bool,
    pub swap_by_pins: bool,
    pub levels: Vec<CheckLevel>,
    /// The connection matrix, by rows.
    pub matrix: Vec<Vec<Level>>,
    /// Names and values.
    pub parameters: Vec<(String, String)>,
}

/// The switches of the `[Design]` section.
type Switch = (&'static str, fn(&ProjectSettings) -> bool);
const SWITCHES: [Switch; 7] = [
    ("AllowPortNetNames", |s| s.port_names),
    ("AllowSheetEntryNetNames", |s| s.entry_names),
    ("NetlistSinglePinNets", |s| s.single_pin_nets),
    ("AppendSheetNumberToLocalNets", |s| s.number_local_nets),
    ("PowerPortNamesTakePriority", |s| s.power_first),
    ("PinSwapBy_Netlabel", |s| s.swap_by_labels),
    ("PinSwapBy_Pin", |s| s.swap_by_pins),
];

impl Project {
    pub fn settings(&self) -> ProjectSettings {
        use crate::project::Scope;
        let options = &self.options;
        ProjectSettings {
            scope: match options.scope {
                None => 0,
                Some(Scope::Flat) => 1,
                Some(Scope::Hierarchical) => 2,
                Some(Scope::Global) => 3,
                Some(Scope::Strict) => 4,
            },
            port_names: options.port_names,
            entry_names: options.entry_names,
            single_pin_nets: options.single_pin_nets,
            number_local_nets: options.number_local_nets,
            power_first: options.power_first,
            swap_by_labels: options.swap_by_labels,
            swap_by_pins: options.swap_by_pins,
            levels: check::levels(options),
            matrix: options.matrix.rows().to_vec(),
            parameters: self.parameters.clone(),
        }
    }

    /// Writes changed settings into a project file. The version before goes to `History`.
    pub fn save_settings(path: &Path, settings: &ProjectSettings) -> Result<()> {
        let bytes = std::fs::read(path)?;
        let changed = with_settings(path, &bytes, settings)?;
        if changed != bytes {
            // It has to be what was wanted, or the file stays as it is.
            let now = Self::parse(path, &crate::project::decode(&changed))?;
            if now.settings() != *settings {
                return Err(Error::Setting);
            }
            crate::save::replace(path, &changed)?;
        }
        Ok(())
    }
}

/// The file with other settings. Only lines that have to be different are.
fn with_settings(path: &Path, bytes: &[u8], new: &ProjectSettings) -> Result<Vec<u8>> {
    let old = Project::parse(path, &crate::project::decode(bytes))?.settings();
    let mut file = Lines::of(bytes);
    if new.scope != old.scope {
        file.set("Design", "HierarchyMode", &new.scope.to_string())?;
    }
    for (key, of) in SWITCHES {
        if of(new) != of(&old) {
            file.set("Design", key, if of(new) { "1" } else { "0" })?;
        }
    }
    for (level, before) in new.levels.iter().zip(&old.levels) {
        if level.number == before.number && level.level != before.level {
            let key = format!("Type{}", level.number);
            let value = (level.level as u8).to_string();
            file.set("Electrical Rules Check", &key, &value)?;
        }
    }
    for (i, (row, before)) in new.matrix.iter().zip(&old.matrix).enumerate() {
        if row != before {
            let letters: String = row
                .iter()
                .map(|l| ['N', 'W', 'E', 'F'][*l as usize])
                .collect();
            file.set("ERC Connection Matrix", &format!("L{}", i + 1), &letters)?;
        }
    }
    if new.parameters != old.parameters {
        file.set_parameters(&new.parameters)?;
    }
    Ok(file.lines.concat())
}

/// A file with sections, line by line, with the ends of the lines.
pub(crate) struct Lines {
    pub lines: Vec<Vec<u8>>,
    end: &'static [u8],
    is_utf8: bool,
}

const MARK: &[u8] = b"\xef\xbb\xbf";

/// The number of a section such as `[Parameter3]`.
fn parameter_number(title: &[u8]) -> Option<usize> {
    let title = std::str::from_utf8(title).ok()?.to_ascii_lowercase();
    title.strip_prefix("parameter")?.parse().ok()
}

impl Lines {
    pub fn of(bytes: &[u8]) -> Self {
        let lines = bytes.split_inclusive(|b| *b == b'\n');
        let end: &[u8] = match bytes.windows(2).any(|w| w == b"\r\n") {
            true => b"\r\n",
            false => b"\n",
        };
        Self {
            lines: lines.map(<[u8]>::to_vec).collect(),
            end,
            is_utf8: !bytes.is_ascii() && std::str::from_utf8(bytes).is_ok(),
        }
    }

    pub fn text(&self, line: usize) -> &[u8] {
        let line = self.lines[line].as_slice();
        line.strip_prefix(MARK).unwrap_or(line).trim_ascii()
    }

    pub fn title(&self, line: usize) -> Option<&[u8]> {
        self.text(line).strip_prefix(b"[")?.strip_suffix(b"]")
    }

    /// The lines of a section after its title.
    pub fn section(&self, is_it: impl Fn(&[u8]) -> bool) -> Option<std::ops::Range<usize>> {
        let count = self.lines.len();
        let start = (0..count).find(|&i| self.title(i).is_some_and(&is_it))? + 1;
        let end = (start..count).find(|&i| self.title(i).is_some());
        Some(start..end.unwrap_or(count))
    }

    /// Text in the encoding of the file.
    fn encoded(&mut self, text: &str) -> Result<Vec<u8>> {
        if text.contains(['\r', '\n']) {
            return Err(Error::Setting);
        }
        if text.is_ascii() || self.is_utf8 {
            return Ok(text.as_bytes().to_vec());
        }
        if self.lines.iter().all(|l| l.is_ascii()) {
            // Without the mark, Altium would take it for the old encoding.
            if let Some(first) = self.lines.first_mut() {
                first.splice(..0, MARK.iter().copied());
            }
            self.is_utf8 = true;
            return Ok(text.as_bytes().to_vec());
        }
        altium::encoding::try_encode_strict(text).map_err(|_| Error::Setting)
    }

    pub fn line(&mut self, key: &str, value: &str) -> Result<Vec<u8>> {
        let value = self.encoded(value)?;
        Ok([key.as_bytes(), b"=", &value, self.end].concat())
    }

    /// Makes sure that something can be added at a line, if that is after the last.
    fn make_room(&mut self, at: usize) {
        let end = self.end;
        if at == self.lines.len()
            && let Some(last) = self.lines.last_mut().filter(|l| !l.ends_with(b"\n"))
        {
            last.extend(end);
        }
    }

    /// Adds a section after a line, with an empty line before it.
    pub fn add_section(&mut self, title: &str, at: usize) -> usize {
        self.make_room(at);
        let mut new = Vec::new();
        if at > 0 && !self.text(at - 1).is_empty() {
            new.push(self.end.to_vec());
        }
        new.push([b"[", title.as_bytes(), b"]", self.end].concat());
        let after = at + new.len();
        self.lines.splice(at..at, new);
        after
    }

    fn set(&mut self, section: &str, key: &str, value: &str) -> Result<()> {
        let is_it = |title: &[u8]| title.eq_ignore_ascii_case(section.as_bytes());
        let lines = match self.section(is_it) {
            Some(lines) => lines,
            None => {
                let at = self.add_section(section, self.lines.len());
                at..at
            }
        };
        self.set_in(lines, key, value)
    }

    pub fn set_in(&mut self, lines: std::ops::Range<usize>, key: &str, value: &str) -> Result<()> {
        let new = self.line(key, value)?;
        let is_key = |line: &[u8]| {
            let at = line.iter().position(|b| *b == b'=');
            at.is_some_and(|at| line[..at].trim_ascii().eq_ignore_ascii_case(key.as_bytes()))
        };
        if let Some(line) = lines.clone().find(|&i| is_key(self.text(i))) {
            self.lines[line] = new;
            return Ok(());
        }
        // After the last line that says something.
        let last = lines.clone().rev().find(|&i| !self.text(i).is_empty());
        let at = last.map_or(lines.start, |i| i + 1);
        self.make_room(at);
        self.lines.insert(at, new);
        Ok(())
    }

    /// Puts lines into a section, in place of those that they replace.
    pub fn set_lines(&mut self, section: &str, new: &[Vec<u8>], is_old: impl Fn(&[u8]) -> bool) {
        let is_it = |title: &[u8]| title.eq_ignore_ascii_case(section.as_bytes());
        let lines = match self.section(is_it) {
            Some(lines) => lines,
            None if new.is_empty() => return,
            None => {
                let at = self.add_section(section, self.lines.len());
                at..at
            }
        };
        let old: Vec<_> = lines.clone().filter(|&i| is_old(self.text(i))).collect();
        for i in old.iter().rev() {
            self.lines.remove(*i);
        }
        let at = old.first().copied().unwrap_or(lines.start);
        self.make_room(at);
        self.lines.splice(at..at, new.iter().cloned());
    }

    fn set_parameters(&mut self, parameters: &[(String, String)]) -> Result<()> {
        let titles = |file: &Self| -> Vec<usize> {
            let numbers = (0..file.lines.len()).filter_map(|i| parameter_number(file.title(i)?));
            numbers.collect()
        };
        let known = titles(self);
        for (i, (name, value)) in parameters.iter().enumerate() {
            let number = match known.get(i) {
                Some(number) => *number,
                None => {
                    let all = titles(self);
                    let next = all.iter().max().map_or(1, |n| n + 1);
                    let after = all
                        .last()
                        .and_then(|last| self.section(|t| parameter_number(t) == Some(*last)));
                    let at = after.map_or(self.lines.len(), |lines| lines.end);
                    self.add_section(&format!("Parameter{next}"), at);
                    next
                }
            };
            for (key, text) in [("Name", name), ("Value", value)] {
                let lines = self.section(|t| parameter_number(t) == Some(number));
                self.set_in(lines.ok_or(Error::Setting)?, key, text)?;
            }
            // The next section keeps its distance.
            let lines = self.section(|t| parameter_number(t) == Some(number));
            let lines = lines.ok_or(Error::Setting)?;
            if lines.end < self.lines.len() && !self.text(lines.end - 1).is_empty() {
                self.lines.insert(lines.end, self.end.to_vec());
            }
        }
        for number in known.iter().skip(parameters.len()) {
            if let Some(lines) = self.section(|t| parameter_number(t) == Some(*number)) {
                self.lines.drain(lines.start - 1..lines.end);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\nOutputPath=\r\n\r\n\
                        [Document1]\r\nDocumentPath=A.SchDoc\r\n\r\n[Parameter1]\r\nName=Rev\r\n\
                        Value=A\r\n\r\n[Electrical Rules Check]\r\nType1=1\r\nType2=1";

    fn path() -> &'static Path {
        Path::new("/none/P.PrjPcb")
    }

    fn changed(text: &[u8], change: impl Fn(&mut ProjectSettings)) -> Vec<u8> {
        let mut settings = settings(text);
        change(&mut settings);
        let new = with_settings(path(), text, &settings).unwrap();
        assert_eq!(super::tests::settings(&new), settings);
        new
    }

    fn settings(bytes: &[u8]) -> ProjectSettings {
        let project = Project::parse(path(), &crate::project::decode(bytes));
        project.unwrap().settings()
    }

    #[test]
    fn only_changed_lines_change() {
        assert_eq!(changed(FILE.as_bytes(), |_| {}), FILE.as_bytes());
        let new = changed(FILE.as_bytes(), |s| {
            s.scope = 2;
            s.power_first = true;
            s.levels[16].level = Level::Fatal;
            s.matrix[0][1] = Level::Error;
        });
        let wanted = FILE
            .replace("HierarchyMode=0", "HierarchyMode=2")
            .replace(
                "OutputPath=\r\n",
                "OutputPath=\r\nPowerPortNamesTakePriority=1\r\n",
            )
            .replace("Type1=1", "Type1=3");
        let wanted = wanted + "\r\n\r\n[ERC Connection Matrix]\r\nL1=NENNNNNNNNNWNNNWW\r\n";
        assert_eq!(String::from_utf8(new).unwrap(), wanted);
    }

    #[test]
    fn parameters_come_and_go() {
        let add = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let new = changed(FILE.as_bytes(), |s| {
            s.parameters.push(add("Owner", "Größe 长"))
        });
        assert!(new.starts_with(MARK), "it isn't plain any more");
        let text = String::from_utf8(new[3..].to_vec()).unwrap();
        let own = "Value=A\r\n\r\n[Parameter2]\r\nName=Owner\r\nValue=Größe 长\r\n\r\n[Electrical";
        assert!(text.contains(own), "{text}");
        let gone = changed(&new, |s| s.parameters.clear());
        assert_eq!(
            String::from_utf8(gone[3..].to_vec()).unwrap(),
            FILE.replace("[Parameter1]\r\nName=Rev\r\nValue=A\r\n\r\n", "")
        );
        let new = changed(FILE.as_bytes(), |s| s.parameters[0] = add("Rev", "B"));
        assert_eq!(
            String::from_utf8(new).unwrap(),
            FILE.replace("Value=A", "Value=B")
        );
        // A line end would be the start of something else.
        let mut bad = settings(FILE.as_bytes());
        bad.parameters[0].1 = "A\r\n[Design]".to_owned();
        assert!(with_settings(path(), FILE.as_bytes(), &bad).is_err());
    }
}
