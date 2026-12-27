//! Runs against every sample file. `scripts/fetch-corpus.sh` downloads them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use altium::{AltiumFile, AltiumFileKind};
use altium_io::{Contents, Difference, Package, compare};

fn samples(extensions: &[&str]) -> Vec<PathBuf> {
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
            let extension = path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if path.is_dir() {
                pending.push(path);
            } else if extensions.contains(&extension.as_str()) {
                found.push(path);
            }
        }
    }
    assert!(!found.is_empty(), "no {extensions:?} files in the samples");
    found.sort();
    found
}

/// Runs `check` on every file, on a few threads, and reports all failures together.
fn for_each(files: &[PathBuf], check: impl Fn(&Path, Vec<u8>) -> Result<(), String> + Sync) {
    let next = AtomicUsize::new(0);
    let failures: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut failures = Vec::new();
                    while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Err(e) = check(path, std::fs::read(path).unwrap()) {
                            failures.push(format!("{}: {e}", path.display()));
                        }
                    }
                    failures
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

const ALL: &[&str] = &["schdoc", "schlib", "pcbdoc", "pcblib"];

/// Taking every record and every field apart and putting them back gives the same bytes.
#[test]
fn records_and_fields_rebuild_exactly() {
    for_each(&samples(ALL), |_, bytes| {
        let package = Package::open(bytes).map_err(|e| e.to_string())?;
        for (path, original) in &package.contents().streams {
            let Some(mut records) = package.records(path) else {
                continue;
            };
            for record in &mut records.items {
                if let Some(params) = record.params() {
                    record.set_params(&params);
                }
            }
            if records.to_bytes() != *original {
                return Err(format!("{path} changed"));
            }
        }
        Ok(())
    });
}

/// Streams that hold editable design data must be understood as records. Otherwise the tests here
/// would pass by treating them as opaque bytes.
#[test]
fn design_streams_split_into_records() {
    const BOARD: &[&str] = &[
        "Arcs6",
        "Board6",
        "Classes6",
        "ComponentBodies6",
        "Components6",
        "Fills6",
        "Nets6",
        "Pads6",
        "Polygons6",
        "Regions6",
        "Rules6",
        "ShapeBasedRegions6",
        "Texts6",
        "Tracks6",
        "Vias6",
    ];
    for_each(&samples(ALL), |path, bytes| {
        let package = Package::open(bytes).map_err(|e| e.to_string())?;
        let kind = AltiumFileKind::from_path(path).unwrap();
        let mut found = 0;
        for stream in package.contents().streams.keys() {
            let parts: Vec<_> = stream.trim_start_matches('/').split('/').collect();
            let design = match (kind, &parts[..]) {
                (AltiumFileKind::SchDocument, ["FileHeader"]) => true,
                (AltiumFileKind::PcbDocument, [storage, "Data"]) => BOARD.contains(storage),
                (AltiumFileKind::PcbLibrary, ["Library", "Data"]) => false, // see Layout::of
                (AltiumFileKind::SchLibrary | AltiumFileKind::PcbLibrary, [_, "Data"]) => true,
                _ => false,
            };
            if design {
                found += 1;
                if package.records(stream).is_none() {
                    return Err(format!("{stream} did not split into records"));
                }
            }
        }
        if found > 0 {
            Ok(())
        } else {
            Err("no design streams".into())
        }
    });
}

/// Changing one field changes that field and nothing else, and `altium` still reads the file.
#[test]
fn one_edit_changes_one_field() {
    for_each(&samples(ALL), |path, bytes| {
        let before = Contents::read(bytes.clone()).map_err(|e| e.to_string())?;
        let mut package = Package::open(bytes).map_err(|e| e.to_string())?;
        let Some((stream, index, key)) = find_editable(&package) else {
            return Err("found nothing to edit".into());
        };
        let mut records = package.records(&stream).unwrap();
        let mut params = records.items[index].params().unwrap();
        let old = params.get(&key).unwrap();
        // A longer value, so that everything after it in the stream moves.
        params.set(&key, &format!("{old} edited \u{b5}\u{3a9}"));
        records.items[index].set_params(&params);
        package
            .set_stream(&stream, records.to_bytes())
            .map_err(|e| e.to_string())?;
        let saved = package.save().map_err(|e| e.to_string())?;

        let after = Contents::read(saved.clone()).map_err(|e| e.to_string())?;
        match &compare(&before, &after)[..] {
            [Difference::Changed { path, .. }] if *path == stream => {}
            other => return Err(format!("expected only {stream} to change: {other:?}")),
        }
        let original = Package::open(std::fs::read(path).unwrap()).unwrap();
        let saved_records = Package::open(saved.clone())
            .unwrap()
            .records(&stream)
            .unwrap();
        let changed: Vec<_> = original
            .records(&stream)
            .unwrap()
            .items
            .iter()
            .zip(&saved_records.items)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| i)
            .collect();
        if changed != [index] {
            return Err(format!("records {changed:?} changed, expected {index}"));
        }
        let kind = AltiumFileKind::from_path(path).unwrap();
        AltiumFile::from_bytes(kind, saved).map_err(|e| format!("no longer opens: {e}"))?;
        Ok(())
    });
}

/// A text field that is safe to lengthen: a description, a label or a name.
fn find_editable(package: &Package) -> Option<(String, usize, String)> {
    let keys = [
        "ComponentDescription",
        "Text",
        "SOURCEDESCRIPTION",
        "DESCRIPTION",
        "NAME",
        "PATTERN",
    ];
    for path in package.contents().streams.keys() {
        let Some(records) = package.records(path) else {
            continue;
        };
        for (index, record) in records.items.iter().enumerate() {
            let Some(params) = record.params() else {
                continue;
            };
            if let Some(key) = keys.iter().find(|key| params.get(key).is_some()) {
                return Some((path.clone(), index, (*key).to_owned()));
            }
        }
    }
    None
}

/// A footprint's header says how many records it has, so none may be missed or made up.
#[test]
fn footprints_have_as_many_records_as_they_say() {
    for_each(&samples(&["pcblib"]), |_, bytes| {
        let package = Package::open(bytes).map_err(|e| e.to_string())?;
        for path in package.contents().streams.keys() {
            let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
            let [name, "Data"] = parts[..] else { continue };
            if matches!(name, "Library" | "FileVersionInfo") {
                continue;
            }
            let header = &package.contents().streams[&format!("/{name}/Header")];
            let stated = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            // The first record is the footprint's name, which isn't counted.
            let found = package.records(path).map(|r| r.items.len() - 1);
            if found != Some(stated) {
                return Err(format!("{path}: found {found:?} of {stated} records"));
            }
        }
        Ok(())
    });
}
