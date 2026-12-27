use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use engine::{Clipboard, Document, Editor, Kind, Result};

/// A file that has been read.
#[derive(Clone)]
struct Open {
    document: Arc<Document>,
    /// For the kinds of file that can be changed.
    editor: Option<Arc<Mutex<Editor>>>,
}

/// The files that have been read, shared by all commands.
#[derive(Default)]
pub struct Workspace {
    files: Mutex<HashMap<PathBuf, Open>>,
    clipboard: Mutex<Clipboard>,
}

/// Editors take back a change that fails, so a panic can't leave one half changed.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Workspace {
    fn file(&self, path: &Path) -> Result<Open> {
        if let Some(file) = lock(&self.files).get(path) {
            return Ok(file.clone());
        }
        // Not locked while reading, so that other documents stay usable.
        let editor = match Kind::of(path) {
            Some(Kind::IntegratedLibrary) | None => None,
            Some(_) => Editor::open(path, std::fs::read(path)?)?,
        };
        let file = match editor {
            Some(editor) => Open {
                document: Arc::new(editor.document()),
                editor: Some(Arc::new(Mutex::new(editor))),
            },
            None => Open {
                document: Arc::new(Document::open(path)?),
                editor: None,
            },
        };
        Ok(lock(&self.files)
            .entry(path.to_owned())
            .or_insert(file)
            .clone())
    }

    /// Starts a new document, and returns the name it has until it is saved.
    pub fn create(&self, name: &str, extension: &str) -> Result<PathBuf> {
        let mut files = lock(&self.files);
        let names = (1..).map(|n: u32| PathBuf::from(format!("{name}{n}.{extension}")));
        let path = names.into_iter().find(|p| !files.contains_key(p));
        let path = path.unwrap_or_default();
        let editor = Editor::create(&path)?;
        let file = Open {
            document: Arc::new(editor.document()),
            editor: Some(Arc::new(Mutex::new(editor))),
        };
        files.insert(path.clone(), file);
        Ok(path)
    }

    /// Reads a file, or returns it if it was read before.
    pub fn open(&self, path: &Path) -> Result<Arc<Document>> {
        Ok(self.file(path)?.document)
    }

    /// Uses a file's editor, and shows what it changed. `None` if the file can't be changed.
    pub fn edit<T>(
        &self,
        path: &Path,
        work: impl FnOnce(&mut Editor) -> Result<T>,
    ) -> Result<Option<T>> {
        let Some(editor) = self.file(path)?.editor else {
            return Ok(None);
        };
        let mut held = lock(&editor);
        let result = work(&mut held)?;
        let document = Arc::new(held.document());
        // Saving under another name moves the file.
        let mut files = lock(&self.files);
        files.remove(path);
        files.insert(
            held.path().to_owned(),
            Open {
                document,
                editor: Some(Arc::clone(&editor)),
            },
        );
        Ok(Some(result))
    }

    /// Looks something up in a file's editor.
    pub fn ask<T>(&self, path: &Path, work: impl FnOnce(&Editor) -> T) -> Result<Option<T>> {
        let editor = self.file(path)?.editor;
        Ok(editor.map(|editor| work(&lock(&editor))))
    }

    /// The files that have been read.
    pub fn open_paths(&self) -> Vec<PathBuf> {
        lock(&self.files).keys().cloned().collect()
    }

    pub fn clipboard(&self) -> Clipboard {
        lock(&self.clipboard).clone()
    }

    pub fn set_clipboard(&self, clipboard: Clipboard) {
        let mut held = lock(&self.clipboard);
        *held = clipboard.with_part_of(&held);
    }

    /// Sets the library part to place, and keeps what was copied.
    pub fn set_part(&self, chosen: Clipboard) {
        let mut held = lock(&self.clipboard);
        *held = std::mem::take(&mut *held).with_part_of(&chosen);
    }

    /// Forgets a file, so that opening it again reads it again.
    pub fn close(&self, path: &Path) {
        lock(&self.files).remove(path);
    }
}
