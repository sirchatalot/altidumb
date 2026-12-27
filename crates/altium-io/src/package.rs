//! An Altium file as a set of named streams.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use altium::compound::CompoundFile;

use crate::{Error, Layout, Records, Result};

/// The streams and storages of a compound file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contents {
    pub streams: BTreeMap<String, Vec<u8>>,
    /// Storage paths and their class ids.
    pub storages: BTreeMap<String, String>,
}

impl Contents {
    pub fn read(bytes: Vec<u8>) -> Result<Self> {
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

fn name(path: &Path) -> String {
    path.to_string_lossy().into_owned()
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

/// An open Altium file.
#[derive(Debug, Clone)]
pub struct Package {
    original: Vec<u8>,
    contents: Contents,
    changed: BTreeSet<String>,
}

impl Package {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        let contents = Contents::read(bytes.clone())?;
        Ok(Self {
            original: bytes,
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

    /// Replaces a stream. Setting it to what it already holds is not a change.
    pub fn set_stream(&mut self, path: &str, data: Vec<u8>) -> Result<()> {
        let current = self
            .contents
            .streams
            .get_mut(path)
            .ok_or_else(|| Error::NoStream(path.to_owned()))?;
        if *current != data {
            *current = data;
            self.changed.insert(path.to_owned());
        }
        Ok(())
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
        let mut file = CompoundFile::open(self.original.clone())?;
        for path in paths {
            file.write_stream(path, &self.contents.streams[path])?;
        }
        Ok(file.into_bytes()?)
    }
}
