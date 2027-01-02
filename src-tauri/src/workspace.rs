use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use engine::special::Context;
use engine::{
    Clipboard, Difference, Document, Editor, Kind, Page, Project, Result, SheetDisplay, compare,
};
use serde::Serialize;

/// A file that has been read.
#[derive(Clone)]
struct Open {
    document: Arc<Document>,
    /// For the kinds of file that can be changed.
    editor: Option<Arc<Mutex<Editor>>>,
}

/// How a file was when it was read or saved here.
#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    time: Option<SystemTime>,
    size: u64,
    contents: u64,
}

impl Stamp {
    fn of(path: &Path, bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        Self {
            time,
            size: bytes.len() as u64,
            contents: hasher.finish(),
        }
    }
}

/// A file that another program changed or removed since.
#[derive(Debug, PartialEq, Serialize)]
pub struct Outside {
    pub path: PathBuf,
    pub is_gone: bool,
}

/// What differs between two states of a document that is shown now.
#[derive(Serialize)]
pub struct Compared {
    pub path: PathBuf,
    pub differences: Vec<Difference>,
    /// Whether the files differ in something that isn't listed.
    pub has_more: bool,
}

/// A number for a drawing, and the page that it is of.
type Sent = (u32, Arc<Page>);

/// The files that have been read, shared by all commands.
#[derive(Default)]
pub struct Workspace {
    files: Mutex<HashMap<PathBuf, Open>>,
    /// Of those files, and of the project.
    stamps: Mutex<HashMap<PathBuf, Stamp>>,
    /// The project that is open. Others can list the same files, and have other parameters.
    project: Mutex<Option<PathBuf>>,
    clipboard: Mutex<Clipboard>,
    /// The pages that the window has the drawings of, each with a number that is never used again.
    sent: Mutex<HashMap<(PathBuf, usize), Sent>>,
    drawings: AtomicU32,
    /// The variant that is chosen in that project. Texts can show its name.
    variant: Mutex<Option<String>>,
    /// How sheets and symbols are drawn.
    display: Mutex<SheetDisplay>,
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
            Some(_) => {
                let bytes = std::fs::read(path)?;
                let stamp = Stamp::of(path, &bytes);
                lock(&self.stamps).insert(path.to_owned(), stamp);
                Editor::open(path, bytes)?
            }
        };
        let current = lock(&self.project).clone();
        let project = current.as_ref().and_then(|p| Project::open(p).ok());
        if let (Some(editor), Some(project)) = (&mut editor, project.filter(|p| p.lists(path))) {
            editor.set_context(self.context(path, &project))?;
        }
        if let Some(editor) = editor.as_mut() {
            editor.set_display(*lock(&self.display))?;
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
        let file = lock(&self.files)
            .entry(path.to_owned())
            .or_insert(file)
            .clone();
        if *lock(&self.project) == current {
            return Ok(file);
        }
        // Another project was opened while this was read.
        self.refresh(path)?;
        let file = lock(&self.files).get(path).cloned();
        file.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into())
    }

    /// What texts of a document can use, with changes in others that aren't saved.
    fn context(&self, path: &Path, project: &Project) -> Context {
        let open = |other: &Path| Some(lock(&self.files).get(other)?.document.clone());
        let variant = lock(&self.variant).clone();
        Context::among(path, project, &open).with_variant(variant.as_deref())
    }

    /// Notes which variant is chosen. What is open shows it once it is refreshed.
    pub fn set_variant(&self, name: Option<String>) {
        *lock(&self.variant) = name;
    }

    /// Shows what a document gets from others in the project that is open: a sheet has the values that its sheet symbol
    /// gives it. Says whether the drawing is another one now.
    pub fn refresh(&self, path: &Path) -> Result<bool> {
        let project = lock(&self.project).clone();
        let project = project.and_then(|p| Project::open(&p).ok());
        let Some(project) = project.filter(|p| p.lists(path)) else {
            return Ok(false);
        };
        let context = self.context(path, &project);
        let changed = self.edit(path, |editor| {
            let before = editor.pages();
            editor.set_context(context)?;
            let now = editor.pages();
            Ok(!before.iter().zip(&now).all(|(a, b)| Arc::ptr_eq(a, b)))
        })?;
        Ok(changed.unwrap_or(false))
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
        editor.set_display(*lock(&self.display))?;
        let file = Open {
            document: Arc::new(editor.document()),
            editor: Some(Arc::new(Mutex::new(editor))),
        };
        files.insert(path.clone(), file);
        Ok(path)
    }

    /// Shows what was in a file at another time, under a name that no file has. It can't be changed.
    pub fn show_as(&self, name: &Path, bytes: Vec<u8>) -> Result<()> {
        let mut editor = Editor::open(name, bytes)?.ok_or(engine::Error::UnknownKind)?;
        editor.set_display(*lock(&self.display))?;
        let file = Open {
            document: Arc::new(editor.document()),
            editor: None,
        };
        lock(&self.files).insert(name.to_owned(), file);
        Ok(())
    }

    /// Notes that a file is as it was left here.
    pub fn note_saved(&self, path: &Path) {
        let bytes = std::fs::read(path);
        let mut stamps = lock(&self.stamps);
        match bytes {
            Ok(bytes) => stamps.insert(path.to_owned(), Stamp::of(path, &bytes)),
            Err(_) => stamps.remove(path),
        };
    }

    /// Which of the files that are open, and of the project, other programs changed.
    pub fn changed_outside(&self) -> Vec<Outside> {
        let stamps: Vec<_> = lock(&self.stamps)
            .iter()
            .map(|(p, s)| (p.clone(), *s))
            .collect();
        let changed = stamps.into_iter().filter_map(|(path, stamp)| {
            let Ok(about) = std::fs::metadata(&path) else {
                return Some(Outside {
                    path,
                    is_gone: true,
                });
            };
            if about.len() == stamp.size && about.modified().ok() == stamp.time {
                return None;
            }
            // Git and others also write what was there before.
            let now = Stamp::of(&path, &std::fs::read(&path).ok()?);
            if now.contents == stamp.contents {
                lock(&self.stamps).insert(path, now);
                return None;
            }
            Some(Outside {
                path,
                is_gone: false,
            })
        });
        let mut changed: Vec<_> = changed.collect();
        changed.sort_by(|a, b| a.path.cmp(&b.path));
        changed
    }

    /// Reads a file again. If that fails, it stays as it is here.
    pub fn reload(&self, path: &Path) -> Result<()> {
        let before = lock(&self.files).remove(path);
        let stamp = lock(&self.stamps).get(path).copied();
        let read = self.file(path).map(drop);
        if let (Err(_), Some(before)) = (&read, before) {
            lock(&self.files).insert(path.to_owned(), before);
            lock(&self.stamps).extend(stamp.map(|s| (path.to_owned(), s)));
        }
        read
    }

    /// A document as it was at another time, with what it gets from the project now. So only its own changes differ.
    fn earlier(&self, path: &Path, bytes: Vec<u8>) -> Result<Editor> {
        let mut editor = Editor::open(path, bytes)?.ok_or(engine::Error::UnknownKind)?;
        let project = lock(&self.project).clone();
        let project = project.and_then(|p| Project::open(&p).ok());
        if let Some(project) = project.filter(|p| p.lists(path)) {
            editor.set_context(self.context(path, &project))?;
        }
        editor.set_display(*lock(&self.display))?;
        Ok(editor)
    }

    /// Shows what differs between an earlier state of a file and a later one, under a name that no file has. Without a
    /// later one it is compared with how it is here, saved or not.
    pub fn compare(
        &self,
        name: &Path,
        path: &Path,
        before: Vec<u8>,
        after: Option<Vec<u8>>,
    ) -> Result<Compared> {
        let before = self.earlier(path, before)?;
        let found = match after {
            Some(after) => compare(&before, &self.earlier(path, after)?),
            None => {
                let editor = self.file(path)?.editor;
                let editor = editor.ok_or(engine::Error::UnknownKind)?;
                let editor = lock(&editor);
                compare(&before, &editor)
            }
        }?;
        let document = Document {
            path: name.to_owned(),
            ..found.document
        };
        let file = Open {
            document: Arc::new(document),
            editor: None,
        };
        lock(&self.files).insert(name.to_owned(), file);
        Ok(Compared {
            path: name.to_owned(),
            differences: found.differences,
            has_more: found.has_more,
        })
    }

    /// Reads a file, or returns it if it was read before.
    pub fn open(&self, path: &Path) -> Result<Arc<Document>> {
        Ok(self.file(path)?.document)
    }

    /// The document for output of a variant, or without one, with changes that aren't saved.
    pub fn open_as(&self, path: &Path, variant: Option<&str>) -> Result<Arc<Document>> {
        let file = self.file(path)?;
        Ok(match file.editor {
            Some(editor) => Arc::new(lock(&editor).document_of(variant)?),
            None => file.document,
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
        lock(&self.stamps).remove(path);
        lock(&self.sent).retain(|(own, _), _| own != path);
    }

    /// Notes which project is open. Its documents show its parameters, also those that were open before it.
    pub fn set_project(&self, project: Option<&Project>) -> Result<()> {
        let path = project.map(|p| p.path.clone());
        let before = std::mem::replace(&mut *lock(&self.project), path.clone());
        if let Some(before) = &before {
            lock(&self.stamps).remove(before);
        }
        if let Some(path) = &path {
            self.note_saved(path);
        }
        if before != path {
            self.set_variant(None);
        }
        project.map_or(Ok(()), |project| self.refresh_project(project))
    }

    /// Rebuilds the pages of any open documents that belong to `project`, so updated project
    /// parameters take effect on sheets and boards without touching unsaved edits or undo history.
    pub fn refresh_project(&self, project: &Project) -> Result<()> {
        for path in self.open_paths() {
            if project.lists(&path) {
                let context = self.context(&path, project);
                let _ = self.edit(&path, |editor| editor.set_context(context))?;
            }
        }
        Ok(())
    }

    /// Draws all open sheets and symbols differently, without altering files.
    pub fn set_display(&self, display: SheetDisplay) -> Result<()> {
        *lock(&self.display) = display;
        for path in self.open_paths() {
            if matches!(Kind::of(&path), Some(Kind::Schematic | Kind::SymbolLibrary)) {
                let _ = self.edit(&path, |editor| editor.set_display(display))?;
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
        let display = SheetDisplay {
            cross_overs: true,
            ..SheetDisplay::default()
        };
        workspace.set_display(display).unwrap();
        let with = shape_count();
        assert!(
            with > without,
            "expected wire hop shapes: {with} <= {without}"
        );
        workspace.set_display(SheetDisplay::default()).unwrap();
        assert_eq!(shape_count(), without);
    }

    #[test]
    fn notices_what_other_programs_change() {
        let folder = std::env::temp_dir().join(format!("altidumb-outside-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Sheet.SchDoc");
        let workspace = Workspace::default();
        let new = workspace.create("Sheet", "SchDoc").unwrap();
        workspace
            .edit(&new, |editor| editor.save(Some(&path)))
            .unwrap();
        workspace.note_saved(&path);
        assert_eq!(workspace.changed_outside(), []);
        let wire = r#"{"type":"place","item":{"kind":"wire","points":[[0,0],[1000,0]],"motions":[],"fields":[]}}"#;
        let wire: Edit = serde_json::from_str(wire).unwrap();
        let mut other = Editor::open(&path, std::fs::read(&path).unwrap())
            .unwrap()
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        other.apply(0, &wire, &Clipboard::default()).unwrap();
        other.save(None).unwrap();
        let outside = |is_gone| {
            let path = path.clone();
            vec![Outside { path, is_gone }]
        };
        assert_eq!(workspace.changed_outside(), outside(false));
        let count = || workspace.open(&path).unwrap().pages[0].objects.len();
        let old = count();
        workspace.reload(&path).unwrap();
        assert_eq!(count(), old + 1);
        assert_eq!(workspace.changed_outside(), []);

        // The same contents at another time are no change.
        let now = std::fs::read(&path).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::write(&path, &now).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(later).unwrap();
        assert_eq!(workspace.changed_outside(), []);

        // What can't be read leaves the document as it is.
        std::fs::write(&path, "<<<<<<< damaged").unwrap();
        assert!(workspace.reload(&path).is_err());
        assert_eq!(count(), old + 1);
        assert_eq!(workspace.changed_outside(), outside(false));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(workspace.changed_outside(), outside(true));

        // An earlier state beside how it is here.
        let name = Path::new("[Compare 1a2b3c4] Sheet.SchDoc");
        let found = workspace
            .compare(name, &path, before.clone(), None)
            .unwrap();
        let kinds: Vec<_> = found.differences.iter().map(|d| &*d.kind).collect();
        assert_eq!(kinds, ["Wire"]);
        assert!(workspace.edit(name, |_| Ok(())).unwrap().is_none());
        let found = workspace
            .compare(name, &path, before.clone(), Some(before))
            .unwrap();
        assert!(found.differences.is_empty() && !found.has_more);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn old_revisions_cant_be_changed() {
        let workspace = Workspace::default();
        let sheet = Editor::create("Sheet.SchDoc".as_ref()).unwrap();
        let name = Path::new("[Revision 1a2b3c4] Sheet.SchDoc");
        workspace.show_as(name, sheet.to_bytes().unwrap()).unwrap();
        assert_eq!(workspace.open(name).unwrap().pages.len(), 1);
        // So nothing can be edited, saved or asked to be saved.
        assert!(workspace.edit(name, |_| Ok(())).unwrap().is_none());
        assert!(!workspace.has_changes());
        workspace.close(name);
        assert!(workspace.open(name).is_err());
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

    /// What a sheet symbol says is shown on its sheet at once, also before it is saved.
    #[test]
    fn sheets_follow_changes_of_the_sheet_above() {
        let folder = std::env::temp_dir().join(format!("altidumb-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (top, below) = (folder.join("Top.SchDoc"), folder.join("Below.SchDoc"));
        for (path, edit) in [
            (
                &below,
                r#"{"type":"place","item":{"kind":"text","points":[[500,500]],"motions":[],"fields":[["Text",{"type":"text","value":"=Rail"}]]}}"#,
            ),
            (
                &top,
                r#"{"type":"placeSheetSymbol","file":"Below.SchDoc","name":"Supply","ports":[],"motions":[]}"#,
            ),
        ] {
            let edit: Edit = serde_json::from_str(edit).unwrap();
            let mut editor = Editor::create(path).unwrap();
            editor.apply(0, &edit, &Clipboard::default()).unwrap();
            editor.save(Some(path)).unwrap();
        }
        let project = folder.join("A.PrjPcb");
        let text = "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n\r\n\
                    [Document2]\r\nDocumentPath=Below.SchDoc\r\n";
        std::fs::write(&project, text).unwrap();

        let workspace = Workspace::default();
        let project = Project::open(&project).unwrap();
        workspace.set_project(Some(&project)).unwrap();
        let shows = |text: &str| {
            let document = workspace.open(&below).unwrap();
            let mut words = document.pages[0].scene.words.iter();
            words.any(|w| w.text == text)
        };
        assert!(shows("=Rail") && !workspace.refresh(&below).unwrap());
        workspace
            .edit(&top, |editor| {
                let symbol = editor.pages()[0].find("Sheet Symbol", "Supply");
                let edit = Edit::AddParameter {
                    object: symbol,
                    name: "Rail".into(),
                    value: "3V3".into(),
                };
                editor.apply(0, &edit, &Clipboard::default())
            })
            .unwrap();
        assert!(workspace.refresh(&below).unwrap() && shows("3V3"));
        assert!(!workspace.refresh(&below).unwrap());
        // Opened again, and after the change was taken back.
        workspace.close(&below);
        assert!(shows("3V3"));
        workspace.edit(&top, |editor| editor.undo()).unwrap();
        assert!(workspace.refresh(&below).unwrap() && shows("=Rail"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn documents_show_the_chosen_variant() {
        let folder = std::env::temp_dir().join(format!("altidumb-chosen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let documents = [
            ("A.SchDoc", "text", "=VariantName"),
            ("A.PcbDoc", "pcbText", ".VariantName"),
        ];
        let paths = documents.map(|(name, kind, text)| {
            let path = folder.join(name);
            let layer = match kind {
                "pcbText" => r#",["Layer",{"type":"choice","value":33}]"#,
                _ => "",
            };
            let edit = format!(
                r#"{{"type":"place","item":{{"kind":"{kind}","points":[[500,500]],"motions":[],"fields":[["Text",{{"type":"text","value":"{text}"}}]{layer}]}}}}"#
            );
            let edit: Edit = serde_json::from_str(&edit).unwrap();
            let mut editor = Editor::create(&path).unwrap();
            editor.apply(0, &edit, &Clipboard::default()).unwrap();
            editor.save(Some(&path)).unwrap();
            path
        });
        let text = "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\n\r\n\
                    [Document2]\r\nDocumentPath=A.PcbDoc\r\n";
        let [project, other] = ["A.PrjPcb", "B.PrjPcb"].map(|name| {
            std::fs::write(folder.join(name), text).unwrap();
            Project::open(&folder.join(name)).unwrap()
        });
        let shows = |document: &Document, text: &str| {
            document.pages[0].scene.words.iter().any(|w| w.text == text)
        };
        for path in &paths {
            let workspace = Workspace::default();
            let shown = |text: &str| shows(&workspace.open(path).unwrap(), text);
            workspace.set_project(Some(&project)).unwrap();
            assert!(shown("No Variations"));
            workspace.set_variant(Some("Export".into()));
            assert!(workspace.refresh(path).unwrap() && shown("Export"));
            assert!(!workspace.refresh(path).unwrap());
            // Opened with it, and for output with another or without any.
            workspace.close(path);
            assert!(shown("Export"));
            for (variant, name) in [
                (None, "No Variations"),
                (Some("Lite"), "Lite"),
                (Some("Export"), "Export"),
            ] {
                assert!(shows(&workspace.open_as(path, variant).unwrap(), name));
            }
            // The same project again keeps it, another one doesn't have it.
            workspace.set_project(Some(&project)).unwrap();
            assert!(shown("Export"));
            workspace.set_project(Some(&other)).unwrap();
            assert!(shown("No Variations"));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
