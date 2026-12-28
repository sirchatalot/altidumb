//! Updates boards from their schematics.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::streams;
use engine::{
    BackChange, Change, Clipboard, Document, Edit, Editor, FootprintLibraries, PartUpdate, Project,
    Wanted, back_changes, compile, wanted,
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

/// The sheets of a project, open for changes.
type Sheets = BTreeMap<PathBuf, Editor>;

fn open_sheets(project: &Project) -> Sheets {
    let schematics = project.documents.iter();
    let schematics = schematics.filter(|d| d.exists && d.kind == Some(engine::Kind::Schematic));
    let open = |path: &PathBuf| {
        let bytes = std::fs::read(path).unwrap();
        (path.clone(), Editor::open(path, bytes).unwrap().unwrap())
    };
    schematics.map(|d| open(&d.path)).collect()
}

fn compiled(project: &Project, sheets: &Sheets) -> engine::Netlist {
    compile(project, |path| {
        let pages = sheets.get(path)?.pages();
        let kind = engine::Kind::Schematic;
        Some(Arc::new(Document::from_pages(path, kind, pages)))
    })
}

/// Makes changes on the sheets, each of those in one step, and gives those that can't be made.
fn take_over(sheets: &mut Sheets, changes: Vec<BackChange>) -> Vec<BackChange> {
    let (left, possible): (Vec<_>, Vec<_>) = changes.into_iter().partition(|c| c.problem.is_some());
    let mut parts: BTreeMap<PathBuf, Vec<PartUpdate>> = BTreeMap::new();
    for (path, part) in possible.into_iter().flat_map(|c| c.parts) {
        parts.entry(path).or_default().push(part);
    }
    for (path, parts) in parts {
        let sheet = sheets.get_mut(&path).unwrap();
        let edit = Edit::UpdateParts { parts };
        sheet.apply(0, &edit, &Clipboard::default()).unwrap();
    }
    left
}

fn is_text(change: &&Change) -> bool {
    matches!(
        change,
        Change::Designator { .. } | Change::Comment { .. } | Change::Footprint { .. }
    )
}

/// What differs between a board and its sheets is gone once the sheets have taken it over, and so is
/// what was changed on the sheets before.
#[test]
fn sheets_can_catch_up_with_their_board() {
    let (mut taken, mut restored) = (0, 0);
    for (project, name) in PROJECTS {
        let project = Project::open(&corpus().join(project)).unwrap();
        let mut sheets = open_sheets(&project);
        let board = board(name);
        // Those that only have their name in common with the board are lost when that changes.
        let first = wanted(&project.options, &compiled(&project, &sheets));
        let links = board.compare_with(&first).unwrap().into_iter();
        let links: BTreeSet<String> = links
            .filter_map(|c| match c {
                Change::Link { target, .. } => Some(target.designator),
                _ => None,
            })
            .collect();
        let compare = |sheets: &Sheets| {
            let netlist = compiled(&project, sheets);
            let wanted = wanted(&project.options, &netlist);
            let mut changes = board.compare_with(&wanted).unwrap();
            changes.retain(|c| is_text(&c));
            back_changes(&netlist, &changes)
        };
        let changes = compare(&sheets);
        let count = changes.len();
        let left = take_over(&mut sheets, changes);
        taken += count - left.len();
        let after = compare(&sheets);
        assert!(
            after.iter().all(|c| c.problem.is_some()),
            "{name}: {after:?}"
        );
        assert_eq!(after.len(), left.len(), "{name}");

        // Some parts of each sheet get other texts, which the board then takes back.
        // Without case, because boards have some names of footprints in capitals.
        let bytes = |sheets: &Sheets| -> Vec<Vec<u8>> {
            let all = sheets.values().map(|s| streams(s.to_bytes().unwrap()));
            all.flat_map(|s| s.into_values().map(|v| v.to_ascii_uppercase()))
                .collect()
        };
        let before = bytes(&sheets);
        let netlist = compiled(&project, &sheets);
        let mut uses: BTreeMap<(usize, u32), usize> = BTreeMap::new();
        for part in &netlist.parts {
            let document = netlist.sheets[part.sheet].document;
            *uses.entry((document, part.object)).or_default() += 1;
        }
        let wanted = wanted(&project.options, &netlist);
        let mut changed = 0;
        for (i, own) in wanted
            .iter()
            .filter(|w| !w.footprint.is_empty())
            .enumerate()
        {
            let parts = netlist
                .parts
                .iter()
                .filter(|p| p.designator == own.designator);
            let parts: Vec<_> = parts.collect();
            let place = |p: &engine::PartInstance| (netlist.sheets[p.sheet].document, p.object);
            let is_loose = links.contains(&own.designator);
            if i % 9 != 0
                || is_loose
                // Texts with other letters are in a record twice, which can change their order.
                || !own.comment.is_ascii()
                || own.comment.is_empty()
                || parts.iter().any(|p| uses[&place(p)] > 1)
            {
                continue;
            }
            for part in parts {
                let (document, object) = place(part);
                let (path, file) = &netlist.documents[document];
                let record = file.pages[0].objects[object as usize].record.unwrap();
                let update = PartUpdate {
                    record,
                    designator: Some(format!("ZZ{i}")),
                    comment: Some("Something else".to_owned()),
                    footprint: Some("NOTHING".to_owned()),
                };
                let edit = Edit::UpdateParts {
                    parts: vec![update],
                };
                let sheet = sheets.get_mut(path).unwrap();
                sheet.apply(0, &edit, &Clipboard::default()).unwrap();
            }
            changed += 1;
        }
        let changes = compare(&sheets);
        let possible = changes.iter().filter(|c| c.problem.is_none()).count();
        assert_eq!(possible, 3 * changed, "{name}");
        take_over(&mut sheets, changes);
        assert!(
            bytes(&sheets) == before,
            "{name}: the sheets aren't as they were"
        );
        restored += changed;
    }
    println!("{taken} differences taken over, {restored} parts restored");
    assert!(taken > 0 && restored > 20);
}
