//! What the tests of libraries share.
#![allow(dead_code)] // Each test file uses its own selection.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::Package;
use engine::{Clipboard, Edit, Editor, ItemKind, NewItem, Page};

pub fn libraries(extension: &str) -> Vec<PathBuf> {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    assert!(
        corpus.is_dir(),
        "no sample files: run scripts/fetch-corpus.sh"
    );
    let mut found = Vec::new();
    let mut pending = vec![corpus];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(extension))
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Runs `check` on every library and reports all failures together.
pub fn for_each(extension: &str, check: impl Fn(&Path) -> Result<(), String> + Sync) {
    let files = libraries(extension);
    let next = AtomicUsize::new(0);
    let failures: Vec<String> = std::thread::scope(|scope| {
        let work = || {
            let mut failures = Vec::new();
            while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                if let Err(e) = check(path) {
                    failures.push(format!("{}: {e}", path.display()));
                }
            }
            failures
        };
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    assert!(files.len() > 100);
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

pub fn open(path: &Path) -> (Vec<u8>, Editor) {
    let bytes = std::fs::read(path).unwrap();
    (bytes.clone(), Editor::open(path, bytes).unwrap().unwrap())
}

pub type Streams = BTreeMap<String, Vec<u8>>;

pub fn streams(bytes: Vec<u8>) -> Streams {
    Package::open(bytes).unwrap().contents().streams.clone()
}

pub fn changed(before: &Streams, after: &Streams) -> Vec<String> {
    let names = before
        .keys()
        .chain(after.keys())
        .collect::<std::collections::BTreeSet<_>>();
    names
        .into_iter()
        .filter(|n| before.get(*n) != after.get(*n))
        .cloned()
        .collect()
}

pub fn place(kind: ItemKind, points: &[[f64; 2]]) -> Edit {
    let item = NewItem {
        kind,
        points: points.to_vec(),
        motions: Vec::new(),
        fields: Vec::new(),
    };
    Edit::Place { item }
}

pub fn objects(page: &Page, kind: &str) -> Vec<u32> {
    let all = page.objects.iter().enumerate();
    all.filter(|(_, o)| o.kind == kind && o.record.is_some())
        .map(|(i, _)| i as u32)
        .collect()
}

/// The space each object of a page takes up.
pub fn bounds(page: &Page) -> Vec<Option<[f32; 4]>> {
    let mut found = vec![None; page.objects.len()];
    for shape in page.scene.layers.iter().flat_map(|l| &l.shapes) {
        if let Some(place) = found.get_mut(shape.object as usize) {
            let bounds = shape.bounds();
            *place = Some(place.map_or(bounds, |b| scene::join(b, bounds)));
        }
    }
    found
}

/// Moving a handle to where it is changes nothing, and elsewhere it changes only its object.
pub fn handles_hold(path: &Path) -> Result<(), String> {
    let (_, mut editor) = open(path);
    let none = Clipboard::default();
    for (index, page) in editor.pages().iter().enumerate().take(6) {
        let before = bounds(page);
        for object in (0..page.objects.len() as u32).take(25) {
            let name = || {
                format!(
                    "{} {object} of {}",
                    page.objects[object as usize].kind, page.name
                )
            };
            for (handle, at) in editor
                .handles(index, object)
                .into_iter()
                .enumerate()
                .take(4)
            {
                let edit = |to| Edit::Reshape { object, handle, to };
                editor
                    .apply(index, &edit(at), &none)
                    .map_err(|e| e.to_string())?;
                let after = bounds(&editor.pages()[index]);
                editor.undo().unwrap();
                for (a, b) in before.iter().zip(&after) {
                    let (Some(a), Some(b)) = (a, b) else { continue };
                    if a.iter().zip(b).any(|(a, b)| (a - b).abs() > 0.5) {
                        return Err(format!(
                            "{}: handle {handle} at {at:?}: {a:?} {b:?}",
                            name()
                        ));
                    }
                }
                let away = [at[0] + 20.0, at[1] + 30.0];
                editor
                    .apply(index, &edit(away), &none)
                    .map_err(|e| e.to_string())?;
                let after = bounds(&editor.pages()[index]);
                editor.undo().unwrap();
                let others = before.iter().zip(&after).enumerate();
                let moved: Vec<_> = others
                    .filter(|(_, (a, b))| a != b)
                    .map(|(i, _)| i)
                    .collect();
                // A corner dragged inwards leaves the space a region takes up as it was.
                let region = page.objects[object as usize].kind;
                let inwards = moved.is_empty()
                    && matches!(region, "Region" | "Polygon Pour Cutout" | "Cavity");
                if !inwards && moved != [object as usize] {
                    return Err(format!("{}: handle {handle} moved {moved:?}", name()));
                }
            }
        }
    }
    Ok(())
}
