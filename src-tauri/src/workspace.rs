use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use engine::special::Context;
use engine::{Clipboard, Document, Editor, Kind, Page, Project, Result};

/// A file that has been read.
#[derive(Clone)]
struct Open {
    document: Arc<Document>,
    /// For the kinds of file that can be changed.
    editor: Option<Arc<Mutex<Editor>>>,
}

/// A number for a drawing, and the page that it is of.
type Sent = (u32, Arc<Page>);

/// The files that have been read, shared by all commands.
#[derive(Default)]
pub struct Workspace {
    files: Mutex<HashMap<PathBuf, Open>>,
    /// The project that is open. Others can list the same files, and have other parameters.
    project: Mutex<Option<PathBuf>>,
    clipboard: Mutex<Clipboard>,
    /// The pages that the window has the drawings of, each with a number that is never used again.
    sent: Mutex<HashMap<(PathBuf, usize), Sent>>,
    drawings: AtomicU32,
    /// Whether schematic sheets draw cross-over hops where unconnected wires cross.
    wire_hops: AtomicBool,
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
        let mut editor = match Kind::of(path) {
            Some(Kind::IntegratedLibrary) | None => None,
            Some(_) => Editor::open(path, std::fs::read(path)?)?,
        };
        let project = lock(&self.project).clone();
        let project = project.and_then(|p| Project::open(&p).ok());
        if let (Some(editor), Some(project)) = (&mut editor, project.filter(|p| p.lists(path))) {
            editor.set_context(Context::from_project(path, &project))?;
        }
        if let Some(editor) = editor.as_mut()
            && self.wire_hops.load(Ordering::Relaxed)
        {
            editor.set_wire_hops(true)?;
        }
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
        let names = (1..).map(|n: u32| format!("{name}{n}.{extension}"));
        self.start(names, Editor::create)
    }

    /// The same with a document that is made in another way, under the first name that is free.
    pub fn start(
        &self,
        names: impl IntoIterator<Item = String>,
        make: impl FnOnce(&Path) -> Result<Editor>,
    ) -> Result<PathBuf> {
        let mut files = lock(&self.files);
        let names = names.into_iter().map(PathBuf::from);
        let path = names.into_iter().find(|p| !files.contains_key(p));
        let path = path.unwrap_or_default();
        let mut editor = make(&path)?;
        if self.wire_hops.load(Ordering::Relaxed) {
            editor.set_wire_hops(true)?;
        }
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

    /// The document for output of a variant, with changes that aren't saved.
    pub fn open_as(&self, path: &Path, variant: Option<&str>) -> Result<Arc<Document>> {
        let file = self.file(path)?;
        Ok(match (file.editor, variant) {
            (Some(editor), Some(variant)) => Arc::new(lock(&editor).document_of(variant)?),
            _ => file.document,
        })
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
        engine::let_go(files.remove(path));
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

    /// Whether anything isn't saved. Waits for changes that are being made. Only macOS has to ask: see
    /// `quit.rs`.
    #[cfg(any(target_os = "macos", test))]
    pub fn has_changes(&self) -> bool {
        // Not locked while waiting, because a change needs both locks to finish.
        let files: Vec<Open> = lock(&self.files).values().cloned().collect();
        let mut editors = files.iter().filter_map(|file| file.editor.as_ref());
        editors.any(|editor| lock(editor).is_modified())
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

    /// Notes that the window gets the drawing of a page. Returns the number of the drawing, and the page that `known` was
    /// the drawing of, if that was the last one.
    pub fn send(
        &self,
        path: &Path,
        page: usize,
        now: &Arc<Page>,
        known: u32,
    ) -> (u32, Option<Arc<Page>>) {
        // The window counts from 1, because 0 means that it has none.
        let number = self.drawings.fetch_add(1, Ordering::Relaxed) + 1;
        let place = (path.to_owned(), page);
        let last = lock(&self.sent).insert(place, (number, Arc::clone(now)));
        let last = last.filter(|(number, _)| *number == known);
        (number, last.map(|(_, page)| page))
    }

    /// Forgets a file, so that opening it again reads it again.
    pub fn close(&self, path: &Path) {
        lock(&self.files).remove(path);
        lock(&self.sent).retain(|(own, _), _| own != path);
    }

    /// Notes which project is open. Its documents show its parameters, also those that were open before it.
    pub fn set_project(&self, project: Option<&Project>) -> Result<()> {
        *lock(&self.project) = project.map(|p| p.path.clone());
        project.map_or(Ok(()), |project| self.refresh_project(project))
    }

    /// Rebuilds the pages of any open documents that belong to `project`, so updated project
    /// parameters take effect on sheets and boards without touching unsaved edits or undo history.
    pub fn refresh_project(&self, project: &Project) -> Result<()> {
        for path in self.open_paths() {
            if project.lists(&path) {
                let context = Context::from_project(&path, project);
                let _ = self.edit(&path, |editor| editor.set_context(context))?;
            }
        }
        Ok(())
    }

    /// Updates schematic wire cross-over display across all open sheets without altering files.
    pub fn set_wire_hops(&self, wire_hops: bool) -> Result<()> {
        self.wire_hops.store(wire_hops, Ordering::Relaxed);
        for path in self.open_paths() {
            if Kind::of(&path) == Some(Kind::Schematic) {
                let _ = self.edit(&path, |editor| editor.set_wire_hops(wire_hops))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::Edit;

    #[test]
    fn toggling_wire_hops_adds_crossover_shapes_on_open_sheets() {
        let workspace = Workspace::default();
        let path = workspace.create("Cross", "SchDoc").unwrap();
        let clipboard = Clipboard::default();
        for wire in [
            r#"{"type":"place","item":{"kind":"wire","points":[[0,500],[1000,500]],"motions":[],"fields":[]}}"#,
            r#"{"type":"place","item":{"kind":"wire","points":[[500,0],[500,1000]],"motions":[],"fields":[]}}"#,
        ] {
            let edit: Edit = serde_json::from_str(wire).unwrap();
            workspace
                .edit(&path, |editor| editor.apply(0, &edit, &clipboard))
                .unwrap();
        }
        let shape_count = || {
            let doc = workspace.open(&path).unwrap();
            doc.pages[0]
                .scene
                .layers
                .iter()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        let without = shape_count();
        workspace.set_wire_hops(true).unwrap();
        let with = shape_count();
        assert!(
            with > without,
            "expected wire hop shapes: {with} <= {without}"
        );
        workspace.set_wire_hops(false).unwrap();
        assert_eq!(shape_count(), without);
    }

    #[test]
    fn knows_whether_anything_is_unsaved() {
        let workspace = Workspace::default();
        assert!(!workspace.has_changes());
        let new = workspace.create("Sheet", "SchDoc").unwrap();
        // As in Altium, a new sheet is unsaved until it has a file.
        assert!(workspace.has_changes());
        let folder = std::env::temp_dir().join(format!("altidumb-changes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Saved.SchDoc");
        workspace
            .edit(&new, |editor| editor.save(Some(&path)))
            .unwrap();
        assert!(!workspace.has_changes());

        let wire = r#"{"type":"place","item":{"kind":"wire","points":[[0,0],[1000,0]],"motions":[],"fields":[]}}"#;
        let wire: Edit = serde_json::from_str(wire).unwrap();
        let clipboard = Clipboard::default();
        let place = |editor: &mut Editor| editor.apply(0, &wire, &clipboard);
        workspace.edit(&path, place).unwrap();
        assert!(workspace.has_changes());
        workspace.edit(&path, |editor| editor.undo()).unwrap();
        assert!(!workspace.has_changes());
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// A copy of a project next to it lists the same files. They show the parameters of the one that is open, whichever
    /// comes first by its name, and in the files for the manufacturer, too.
    #[test]
    fn documents_show_the_parameters_of_the_open_project() {
        let folder = std::env::temp_dir().join(format!("altidumb-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (sheet, board) = (folder.join("Main.SchDoc"), folder.join("Main.PcbDoc"));
        let texts = [
            (
                &sheet,
                r#""kind":"text","fields":[["Text",{"type":"text","value":"=Rev"}]]"#,
            ),
            (
                &board,
                r#""kind":"pcbText","fields":[["Text",{"type":"text","value":".Rev"}],["Layer",{"type":"choice","value":33}]]"#,
            ),
        ];
        for (path, item) in texts {
            let edit = format!(
                r#"{{"type":"place","item":{{"points":[[500,500]],"motions":[],{item}}}}}"#
            );
            let edit: Edit = serde_json::from_str(&edit).unwrap();
            let mut editor = Editor::create(path).unwrap();
            editor.apply(0, &edit, &Clipboard::default()).unwrap();
            editor.save(Some(path)).unwrap();
        }
        let project = |name: &str, rev: &str| {
            let path = folder.join(name);
            let text = format!(
                "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=Main.SchDoc\r\n\r\n\
                 [Document2]\r\nDocumentPath=Main.PcbDoc\r\n\r\n[Parameter1]\r\nName=Rev\r\nValue={rev}\r\n"
            );
            std::fs::write(&path, text).unwrap();
            Project::open(&path).unwrap()
        };
        let copy = project("Main - Copy.PrjPcb", "OLD");
        let main = project("Main.PrjPcb", "NEW");

        let workspace = Workspace::default();
        let shown = |path: &Path| -> Vec<String> {
            let document = workspace.open(path).unwrap();
            let words = document.pages[0].scene.words.iter().map(|w| w.text.clone());
            // A sheet's title block has texts of its own.
            let own = |text: &String| ["OLD", "NEW", "=Rev", ".Rev"].contains(&text.as_str());
            words.filter(own).collect()
        };
        let legend = || {
            let board = workspace.open(&board).unwrap();
            let files = board.pages[0].output(engine::OutputKind::Gerbers).files;
            let legend = files.into_iter().find(|f| f.ending == "_Legend_Top.gbr");
            legend.unwrap().contents
        };
        // A board that is open before its project, and a sheet that is opened after it.
        shown(&board);
        workspace.set_project(Some(&main)).unwrap();
        assert_eq!([shown(&board), shown(&sheet)], [["NEW"], ["NEW"]]);
        let new = legend();
        // Saving keeps it.
        for path in [&board, &sheet] {
            workspace.edit(path, |editor| editor.save(None)).unwrap();
        }
        assert_eq!([shown(&board), shown(&sheet)], [["NEW"], ["NEW"]]);
        assert!(legend() == new);

        // The other project, and reading a file again while it is open.
        workspace.set_project(Some(&copy)).unwrap();
        workspace.close(&sheet);
        assert_eq!([shown(&board), shown(&sheet)], [["OLD"], ["OLD"]]);
        assert!(legend() != new);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
