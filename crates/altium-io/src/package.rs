//! An Altium file as a set of named streams.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use altium::compound::CompoundFile;

use crate::{Error, Layout, Records, Result, drawing};

/// The streams and storages of a compound file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contents {
    pub streams: BTreeMap<String, Vec<u8>>,
    /// Storage paths and their class ids.
    pub storages: BTreeMap<String, String>,
}

impl Contents {
    pub fn read(bytes: Vec<u8>) -> Result<Self> {
        if drawing::is_drawing(&bytes) {
            return drawing::read(&bytes);
        }
        let mut file = CompoundFile::open(bytes)?;
        let mut contents = Self::default();
        let mut pending = vec![PathBuf::from("/")];
        while let Some(storage) = pending.pop() {
            contents
                .storages
                .insert(name(&storage), file.class_id(&storage)?);
            for entry in file.list_children(&storage)? {
                if entry.is_storage {
                    pending.push(entry.path);
                } else {
                    let data = file.read_stream(&entry.path)?;
                    contents.streams.insert(name(&entry.path), data);
                }
            }
        }
        Ok(contents)
    }
}

/// Always with slashes. On Windows, paths have backslashes, which names in these files can't have.
fn name(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// One way two files differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Difference {
    MissingStorage(String),
    AddedStorage(String),
    ClassId(String),
    MissingStream(String),
    AddedStream(String),
    Changed { path: String, first: usize },
}

/// Lists how `after` differs from `before`.
pub fn compare(before: &Contents, after: &Contents) -> Vec<Difference> {
    let mut found = Vec::new();
    for (path, class) in &before.storages {
        match after.storages.get(path) {
            None => found.push(Difference::MissingStorage(path.clone())),
            Some(other) if other != class => found.push(Difference::ClassId(path.clone())),
            Some(_) => {}
        }
    }
    for path in after
        .storages
        .keys()
        .filter(|p| !before.storages.contains_key(*p))
    {
        found.push(Difference::AddedStorage(path.clone()));
    }
    let paths: BTreeSet<_> = before.streams.keys().chain(after.streams.keys()).collect();
    for path in paths {
        let path = path.clone();
        match (before.streams.get(&path), after.streams.get(&path)) {
            (Some(_), None) => found.push(Difference::MissingStream(path)),
            (None, Some(_)) => found.push(Difference::AddedStream(path)),
            (Some(a), Some(b)) if a != b => {
                let shorter = a.len().min(b.len());
                let first = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(shorter);
                found.push(Difference::Changed { path, first });
            }
            _ => {}
        }
    }
    found
}

/// The class id of storages that don't have one.
const NO_CLASS: &str = "00000000-0000-0000-0000-000000000000";

/// An open Altium file.
#[derive(Debug, Clone)]
pub struct Package {
    original: Vec<u8>,
    /// The storages of the original, with their class ids.
    storages: BTreeMap<String, String>,
    contents: Contents,
    changed: BTreeSet<String>,
}

impl Package {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        let contents = Contents::read(bytes.clone())?;
        Ok(Self {
            original: bytes,
            storages: contents.storages.clone(),
            contents,
            changed: BTreeSet::new(),
        })
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
    }

    /// The records of a stream, or `None` if it isn't a stream of records.
    pub fn records(&self, path: &str) -> Option<Records> {
        let footprint_library = self.contents.storages.contains_key("/Library");
        Records::parse(
            Layout::of(path, footprint_library)?,
            self.contents.streams.get(path)?,
        )
    }

    /// Replaces or adds a stream, or removes it with `None`, and returns what was there before.
    ///
    /// Storages come and go with the streams in them.
    pub fn put(&mut self, path: &str, data: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let streams = &mut self.contents.streams;
        if streams.get(path) == data.as_ref() {
            return data;
        }
        self.changed.insert(path.to_owned());
        let adding = data.is_some();
        let before = match data {
            Some(data) => streams.insert(path.to_owned(), data),
            None => streams.remove(path),
        };
        let mut storage = Path::new(path).parent();
        while let Some(parent) = storage.filter(|p| *p != Path::new("/")) {
            let name = name(parent);
            if adding {
                // One that comes back is still the original's.
                let class = self.storages.get(&name).map_or(NO_CLASS, String::as_str);
                self.contents
                    .storages
                    .entry(name)
                    .or_insert_with(|| class.to_owned());
            } else {
                let inside = format!("{name}/");
                if self.contents.streams.keys().any(|k| k.starts_with(&inside)) {
                    break;
                }
                self.contents.storages.remove(&name);
            }
            storage = parent.parent();
        }
        before
    }

    pub fn is_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// The file as it should be saved: the original, with changed streams replaced.
    ///
    /// The result is read back and compared before it is returned.
    pub fn save(&self) -> Result<Vec<u8>> {
        if self.changed.is_empty() {
            return Ok(self.original.clone());
        }
        let saved = self.write(&self.changed)?;
        let differences = compare(&self.contents, &Contents::read(saved.clone())?);
        if differences.is_empty() {
            Ok(saved)
        } else {
            Err(Error::BadSave(differences))
        }
    }

    /// Writes the named streams into a copy of the original container.
    fn write(&self, paths: &BTreeSet<String>) -> Result<Vec<u8>> {
        if drawing::is_drawing(&self.original) {
            return drawing::write(&self.original, &self.contents);
        }
        let mut file = CompoundFile::open(self.original.clone())?;
        let (kept, gone): (Vec<_>, Vec<_>) = paths
            .iter()
            .partition(|p| self.contents.streams.contains_key(*p));
        // Removing comes first: names ignore case, so a new one can be an old one's.
        for path in gone {
            // It may have been added and removed again since the file was opened.
            if file.is_stream(path) {
                file.remove_stream(path)?;
            }
        }
        // Innermost first, because only empty storages can be removed.
        for storage in self.storages.keys().rev() {
            if !self.contents.storages.contains_key(storage) {
                file.remove_storage_all(storage)?;
            }
        }
        for path in kept {
            file.write_stream(path, &self.contents.streams[path])?;
        }
        Ok(file.into_bytes()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Package {
        let mut file = CompoundFile::create().unwrap();
        file.write_stream("/Keep/Data", b"keep").unwrap();
        file.write_stream("/Drop/Data", b"drop").unwrap();
        file.write_stream("/Drop/Inner/Data", b"drop too").unwrap();
        Package::open(file.into_bytes().unwrap()).unwrap()
    }

    #[test]
    fn streams_and_storages_come_and_go() {
        let mut package = sample();
        assert_eq!(
            package.put("/Drop/Data", None).as_deref(),
            Some(&b"drop"[..])
        );
        assert!(
            package.contents().storages.contains_key("/Drop"),
            "it still has Inner"
        );
        package.put("/Drop/Inner/Data", None);
        package.put("/New/Data", Some(b"new".to_vec()));
        // `save` compares the result with what it should be, storages included.
        let saved = Contents::read(package.save().unwrap()).unwrap();
        assert_eq!(
            saved.storages.keys().collect::<Vec<_>>(),
            ["/", "/Keep", "/New"]
        );
        assert_eq!(saved.streams["/New/Data"], b"new");
    }

    #[test]
    fn a_name_can_change_only_in_case() {
        let mut package = sample();
        let data = package.put("/Keep/Data", None);
        package.put("/KEEP/Data", data);
        let saved = Contents::read(package.save().unwrap()).unwrap();
        assert_eq!(saved.streams["/KEEP/Data"], b"keep");
        assert!(!saved.storages.contains_key("/Keep"));
    }

    #[test]
    fn a_storage_that_comes_back_keeps_its_class_id() {
        let mut package = sample();
        let class = "a82b4b8f-5f47-4067-b84d-3dcb6b732051";
        for storages in [&mut package.storages, &mut package.contents.storages] {
            storages.insert("/Keep".to_owned(), class.to_owned());
        }
        let data = package.put("/Keep/Data", None);
        package.put("/Keep/Data", data);
        assert_eq!(package.contents().storages["/Keep"], class);
    }

    #[test]
    fn undoing_every_change_restores_the_file() {
        let mut package = sample();
        let before = package.contents().clone();
        let old = package.put("/Drop/Inner/Data", None);
        package.put("/New/Data", Some(b"new".to_vec()));
        package.put("/New/Data", None);
        package.put("/Drop/Inner/Data", old);
        assert_eq!(*package.contents(), before);
        assert_eq!(Contents::read(package.save().unwrap()).unwrap(), before);
    }

    #[test]
    fn names_have_slashes_on_every_system() {
        assert_eq!(name(Path::new("/Rules6\\Data")), "/Rules6/Data");
        assert_eq!(name(Path::new("/Rules6/Data")), "/Rules6/Data");
    }
}
