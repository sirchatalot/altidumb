use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use engine::{Document, Result};

/// The files that have been read, shared by all commands.
#[derive(Default)]
pub struct Workspace {
    documents: Mutex<HashMap<PathBuf, Arc<Document>>>,
}

impl Workspace {
    fn documents(&self) -> MutexGuard<'_, HashMap<PathBuf, Arc<Document>>> {
        // A panic elsewhere can't leave the map half changed.
        self.documents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads a file, or returns it if it was read before.
    pub fn open(&self, path: &Path) -> Result<Arc<Document>> {
        if let Some(document) = self.documents().get(path) {
            return Ok(Arc::clone(document));
        }
        // Not locked while reading, so that other documents stay usable.
        let document = Arc::new(Document::open(path)?);
        let mut documents = self.documents();
        Ok(Arc::clone(
            documents.entry(path.to_owned()).or_insert(document),
        ))
    }

    /// Forgets a file, so that opening it again reads it again.
    pub fn close(&self, path: &Path) {
        self.documents().remove(path);
    }
}
