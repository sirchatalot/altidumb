//! Updates boards from their schematics.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::streams;
use engine::{
    Change, Clipboard, Document, Edit, Editor, FootprintLibraries, Project, Wanted, compile, wanted,
};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

fn schematic(name: &str) -> (Project, Vec<Wanted>) {
    let project = Project::open(&corpus().join(name)).unwrap();
    let netlist = compile(&project, |path| Document::open(path).ok().map(Arc::new));
    let wanted = wanted(&project.options, &netlist);
    (project, wanted)
}

fn board(name: &str) -> Editor {
    let path = corpus().join(name);
    Editor::open(&path, std::fs::read(&path).unwrap())
        .unwrap()
        .unwrap()
}

/// How many changes there are of each kind.
fn count(changes: &[Change]) -> BTreeMap<String, usize> {
    let mut kinds = BTreeMap::new();
    for change in changes {
        let text = format!("{change:?}");
        let name = text.split([' ', '{']).next().unwrap().to_owned();
        *kinds.entry(name).or_default() += 1;
    }
    kinds
}

fn libraries(project: &Project) -> FootprintLibraries {
    // All the samples' libraries, because projects don't list every one they use.
    let mut paths: Vec<_> = project.documents.iter().map(|d| d.path.clone()).collect();
    paths.extend(common::libraries("PcbLib"));
    paths.extend(common::libraries("IntLib"));
    FootprintLibraries::new(paths.into_iter().filter(|p| p.exists()))
}

/// Makes the changes that can be made, and gives those that lack a footprint.
fn update(
    board: &mut Editor,
    changes: Vec<Change>,
    libraries: &mut FootprintLibraries,
) -> Vec<String> {
    let mut missing = Vec::new();
    let (mut kept, mut footprints) = (Vec::new(), Vec::new());
    for change in changes {
        if let Some((name, library)) = change.footprint() {
            match libraries.find(name, library) {
                Some(found) => footprints.push(Some(found)),
                None => {
                    missing.push(name.to_owned());
                    continue;
                }
            }
        }
        kept.push(change);
    }
    let edit = Edit::Synchronize { changes: kept };
    board
        .apply(0, &edit, &Clipboard::with_footprints(footprints))
        .unwrap();
    missing
}

const PROJECTS: [(&str, &str); 4] = [
    (
        "lorabug/LoRaBugBoard.PrjPcb",
        "lorabug/PCBFireflyCaseV4.PcbDoc",
    ),
    ("odrive/v2/Inverter.PrjPcb", "odrive/v2/Inverter.PcbDoc"),
    ("odrive/v3/two_ax_PCB.PrjPcb", "odrive/v3/PCB.PcbDoc"),
    (
        "snes-tap/altium/maxout_conn.PrjPcb",
        "snes-tap/altium/maxout_conn.PcbDoc",
    ),
];

#[test]
fn boards_can_catch_up_with_their_schematics() {
    for (project, name) in PROJECTS {
        let (project, wanted) = schematic(project);
        let mut board = board(name);
        let before = streams(board.to_bytes().unwrap());
        let changes = board.compare_with(&wanted).unwrap();
        println!("{name}: {} parts, {:?}", wanted.len(), count(&changes));
        // These boards are up to date but for names, or nearly.
        let is_big = |c: &&Change| {
            matches!(
                c,
                Change::AddComponent { .. } | Change::RemoveComponent { .. }
            )
        };
        assert!(
            changes.iter().filter(is_big).count() < 2,
            "{:?}",
            count(&changes)
        );
        let missing = update(&mut board, changes, &mut libraries(&project));
        let left = board.compare_with(&wanted).unwrap();
        // Only a part without a footprint can stay behind.
        assert!(
            left.len() == missing.len(),
            "{missing:?}: {:?}",
            count(&left)
        );
        board.undo().unwrap();
        assert!(
            streams(board.to_bytes().unwrap()) == before,
            "{name} isn't as it was"
        );
    }
}

#[test]
fn an_empty_board_is_filled_from_the_schematic() {
    for (project, name) in PROJECTS {
        let (project, wanted) = schematic(project);
        let mut board = Editor::create(Path::new("New.PcbDoc")).unwrap();
        let changes = board.compare_with(&wanted).unwrap();
        println!("{name}: {:?}", count(&changes));
        let start = std::time::Instant::now();
        let missing = update(&mut board, changes, &mut libraries(&project));
        let names: BTreeSet<_> = missing.iter().collect();
        println!(
            "   {:?}, missing {} of {}: {names:?}",
            start.elapsed(),
            missing.len(),
            wanted.len()
        );
        let left = board.compare_with(&wanted).unwrap();
        let is_missing = |c: &Change| match c {
            Change::AddComponent { wanted } => missing.contains(&wanted.footprint),
            Change::AddPin { component, .. } => component.is_none(),
            _ => false,
        };
        assert!(left.iter().all(is_missing), "{:?}", count(&left));
        assert!(missing.len() * 2 < wanted.len());
        board.to_bytes().unwrap();
    }
}
