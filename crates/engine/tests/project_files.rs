//! New projects, and adding and removing their files.

mod common;

use std::path::{Path, PathBuf};

use engine::{Kind, Project};

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("altidumb-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn files(path: &Path) -> Vec<PathBuf> {
    let project = Project::open(path).unwrap();
    project.documents.into_iter().map(|d| d.path).collect()
}

#[test]
fn a_new_project_takes_files() {
    let folder = folder("new-project");
    let path = folder.join("Räder.PrjPcb");
    Project::create(&path).unwrap();
    assert!(files(&path).is_empty());
    let sheet = folder.join("Größe.SchDoc");
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    let library = folder.join("lib").join("Parts.PcbLib");
    std::fs::write(&sheet, b"").unwrap();
    std::fs::write(&library, b"").unwrap();
    Project::add_files(&path, &[sheet.clone(), library.clone()]).unwrap();
    // Adding one again changes nothing.
    Project::add_files(&path, std::slice::from_ref(&sheet)).unwrap();
    let project = Project::open(&path).unwrap();
    assert!(project.documents.iter().all(|d| d.exists));
    let kinds: Vec<_> = project.documents.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [Some(Kind::Schematic), Some(Kind::FootprintLibrary)]);
    assert_eq!(project.documents[1].name, "lib\\Parts.PcbLib");
    Project::remove_file(&path, &sheet).unwrap();
    assert_eq!(files(&path), [library]);
    assert!(sheet.exists());
    assert!(Project::remove_file(&path, &sheet).is_err());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[Document1]\r\n") && !text.contains("[Document2]"));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Taking out a file that was added gives the bytes that were there before, in every sample.
#[test]
fn nothing_else_in_a_project_changes() {
    let folder = folder("project-files");
    let mut tried = 0;
    for sample in common::libraries("PrjPcb") {
        let path = folder.join("a.PrjPcb");
        std::fs::copy(&sample, &path).unwrap();
        let before = std::fs::read(&path).unwrap();
        let old = files(&path);
        let new = folder.join("New Sheet.SchDoc");
        Project::add_files(&path, std::slice::from_ref(&new)).unwrap();
        assert_eq!(files(&path), [old.clone(), vec![new.clone()]].concat());
        let added = std::fs::read(&path).unwrap();
        assert!(added.len() > before.len());
        Project::remove_file(&path, &new).unwrap();
        let after = std::fs::read(&path).unwrap();
        // The end of the last line may be new.
        let trim = |b: &[u8]| b.trim_ascii_end().to_vec();
        assert_eq!(trim(&after), trim(&before), "{}", sample.display());
        // Taking out one from the middle moves up the others.
        if old.len() > 2 {
            Project::remove_file(&path, &old[1]).unwrap();
            let left: Vec<_> = old
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != 1)
                .map(|(_, p)| p.clone())
                .collect();
            assert_eq!(files(&path), left);
        }
        tried += 1;
    }
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(tried > 5, "{tried}");
}
