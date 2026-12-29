//! Lists what is in all sample libraries, and compares it with their pages, which are made in another way.

mod common;

use std::path::{Path, PathBuf};

use engine::{Clipboard, Document, Edit, Editor, ListedComponent, libraries_in, list_components};

/// The components of a library with their descriptions, from its pages.
fn from_pages(path: &Path, footprints: bool) -> Vec<(String, String, i32)> {
    let document = Document::open(path).unwrap();
    let mut found: Vec<(String, String, i32)> = Vec::new();
    for page in &document.pages {
        if page.layers.is_empty() == footprints {
            continue; // Integrated libraries have both.
        }
        let part = page.name.rsplit_once(" (Part ").filter(|_| !footprints);
        match part {
            Some((_, number)) if number != "1)" => found.last_mut().unwrap().2 += 1,
            Some((name, _)) => found.push((name.to_owned(), page.description.clone(), 1)),
            None => found.push((page.name.clone(), page.description.clone(), 1)),
        }
    }
    found
}

#[test]
fn lists_are_like_the_pages() {
    for (extension, footprints) in [("SchLib", false), ("PcbLib", true)] {
        let mut paths = common::libraries(extension);
        paths.extend(common::libraries("IntLib"));
        let start = std::time::Instant::now();
        let (found, unread) = list_components(&paths, footprints);
        println!(
            "{} in {} {extension} in {:?}",
            found.len(),
            paths.len(),
            start.elapsed()
        );
        assert!(unread.is_empty(), "{unread:?}");
        let failures = std::sync::Mutex::new(Vec::new());
        common::check_all(&paths, |path| {
            let own = found.iter().filter(|c| c.library == *path);
            let own: Vec<_> = own
                .map(|c| (c.name.clone(), c.description.clone(), c.parts))
                .collect();
            let pages = from_pages(path, footprints);
            if own != pages {
                let first = own.iter().zip(&pages).find(|(a, b)| a != b);
                failures.lock().unwrap().push(format!(
                    "{}: {} {} {first:?}",
                    path.display(),
                    own.len(),
                    pages.len()
                ));
            }
            Ok(())
        });
        let failures = failures.into_inner().unwrap();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        assert!(found.len() > 500);
        let with = |name: &str| {
            let has = |c: &&ListedComponent| c.parameters.iter().any(|(n, _)| n == name);
            found.iter().filter(has).count()
        };
        println!(
            "{} with footprints, {} with heights",
            with("Footprint"),
            with("Height")
        );
        if footprints {
            assert_eq!(with("Pads"), found.len());
        } else {
            assert!(with("Footprint") > 200);
        }
    }
}

/// A component that isn't saved yet is found in the open library.
#[test]
fn folders_are_looked_through() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let found = libraries_in(&corpus, true).unwrap();
    let is_kind = |p: &PathBuf| {
        let name = p.to_string_lossy().to_lowercase();
        name.ends_with(".pcblib") || name.ends_with(".intlib")
    };
    assert!(found.len() > 50 && found.iter().all(is_kind));
    assert!(libraries_in(&corpus.join("nothing here"), true).is_err());
    let path = found
        .iter()
        .find(|p| p.ends_with("ActiveComp.PcbLib"))
        .unwrap();
    let editor = Editor::open(path, std::fs::read(path).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        editor.components(),
        list_components(std::slice::from_ref(path), true).0
    );
    assert!(!editor.components().is_empty());
}

/// Names can have letters of several bytes and characters that storages can't. Such footprints were missing, or
/// ended the program.
#[test]
fn unusual_names_are_shown() {
    let names = [
        "电阻电容电感二极管三极管芯片电阻电容",
        "a*b",
        "0603 5%: \"x\"",
        "Ünïcödé Ünïcödé Ünïcödé Ün",
    ];
    for (name, extension) in names.iter().flat_map(|n| [(n, "PcbLib"), (n, "SchLib")]) {
        let path = PathBuf::from(format!("a.{extension}"));
        let mut editor = Editor::create(&path).unwrap();
        let mut apply = |edit: Edit| editor.apply(0, &edit, &Clipboard::default());
        let rename = |name: &str| Edit::Rename {
            name: name.to_owned(),
        };
        apply(rename(name)).unwrap();
        // The list of a library has one byte for the length of a name.
        assert!(apply(rename(&"很长".repeat(50))).is_err());
        assert_eq!(editor.components()[0].name, *name);
        // Both readers find it in the file.
        let bytes = editor.to_bytes().unwrap();
        let again = Editor::open(&path, bytes.clone()).unwrap().unwrap();
        assert_eq!(again.document().pages[0].name, *name);
        assert_eq!(again.components()[0].name, *name);
        let read = match extension {
            "PcbLib" => altium::pcb::Library::from_bytes(bytes)
                .unwrap()
                .components
                .len(),
            _ => altium::sch::Library::from_bytes(bytes)
                .unwrap()
                .components
                .len(),
        };
        assert_eq!(read, 1, "{name}");
    }
}
