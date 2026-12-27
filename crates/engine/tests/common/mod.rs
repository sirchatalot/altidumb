//! What the tests of libraries share.
#![allow(dead_code)] // Each test file uses its own selection.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::Package;
use engine::{Edit, Editor, ItemKind, NewItem, Page};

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
