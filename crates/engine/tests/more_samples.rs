//! Large, modern designs, in `corpus/more`. Most tests leave them out, because they would take too long. Here each
//! is opened, checked, changed and saved. `ALL_SAMPLES=1` makes the other tests take them, too.

mod common;

use std::path::Path;

use engine::{Clipboard, Edit, Editor, ItemKind, NewItem, Value};

/// Saved without a change, a file has the same contents, and after a change that was taken back as well.
fn is_kept(path: &Path) -> Result<(), String> {
    let (bytes, mut editor) = common::open_as_it_is(path);
    let before = common::streams(bytes);
    let is_same = |editor: &Editor| common::streams(editor.to_bytes().unwrap()) == before;
    if !is_same(&editor) {
        return Err("saving changes it".to_owned());
    }
    let page = editor.pages()[0].clone();
    if page.objects.is_empty() || page.scene.layers.iter().all(|l| l.shapes.is_empty()) {
        return Err("nothing is drawn".to_owned());
    }
    let is_board = !page.layers.is_empty();
    let [left, bottom, right, top] = page.area.map(f64::from);
    let at = [(left + right) / 2.0, (bottom + top) / 2.0];
    let item = NewItem {
        kind: if is_board {
            ItemKind::Track
        } else {
            ItemKind::Line
        },
        points: vec![at, [at[0] + 50.0, at[1]]],
        fields: match is_board {
            true => vec![("Layer".to_owned(), Value::Choice(1))],
            false => Vec::new(),
        },
        motions: Vec::new(),
    };
    let placed = |editor: &mut Editor, clipboard: &Clipboard| {
        let edit = Edit::Place { item: item.clone() };
        editor.apply(0, &edit, clipboard).map_err(|e| e.to_string())
    };
    placed(&mut editor, &Clipboard::default())?;
    if is_same(&editor) {
        return Err("placing something changes nothing".to_owned());
    }
    editor.undo().unwrap();
    // A part goes, and everything that refers to records by position has to follow. Panels have none.
    let find = |o: &engine::Object| o.kind == "Component" && o.record.is_some();
    if let Some(part) = page.objects.iter().position(find) {
        let gone = Edit::Delete {
            objects: vec![part as u32],
        };
        let done = editor.apply(0, &gone, &Clipboard::default().repouring(true));
        done.map_err(|e| e.to_string())?;
        let left = editor.pages()[0].clone();
        if left.objects.len() >= page.objects.len() {
            return Err("deleting a part leaves everything there".to_owned());
        }
        left.check_rules();
        editor.undo().unwrap();
    }
    match is_same(&editor) {
        true => Ok(()),
        false => Err("it isn't as before once all is taken back".to_owned()),
    }
}

#[test]
fn boards_open_change_and_save() {
    let files = common::files_in("more", "PcbDoc");
    // Those from GitHub are always there, and the others if their servers answered.
    assert!(files.len() >= 6, "{files:?}");
    common::check_all(&files, is_kept);
}

#[test]
fn sheets_open_change_and_save() {
    let files = common::files_in("more", "SchDoc");
    assert!(files.len() >= 40, "{}", files.len());
    common::check_all(&files, is_kept);
}
