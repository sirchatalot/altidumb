//! New harnesses, directives and off-sheet connectors: what they are made of, what they connect, and
//! moving and deleting them. Harnesses are in a stream of their own.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::{Package, Params};
use common::{objects, place, streams};
use engine::{
    Clipboard, Edit, Editor, ItemKind, Kind, Motion, Netlist, NewItem, Options, Project,
    ProjectDocument, Value, compile,
};

fn sheet(name: &str) -> Editor {
    Editor::create(Path::new(name)).unwrap()
}

fn apply(editor: &mut Editor, edit: Edit) -> Vec<u32> {
    let done = editor.apply(0, &edit, &Clipboard::default());
    done.unwrap_or_else(|e| panic!("{edit:?}: {e}")).objects
}

fn named(kind: ItemKind, at: [f64; 2], key: &str, name: &str) -> Edit {
    let item = NewItem {
        kind,
        points: vec![at],
        motions: Vec::new(),
        fields: vec![(key.to_owned(), Value::Text(name.to_owned()))],
    };
    Edit::Place { item }
}

fn records(editor: &Editor, stream: &str) -> Vec<Params> {
    let package = Package::open(editor.to_bytes().unwrap()).unwrap();
    let records = package.records(stream).map(|r| r.items).unwrap_or_default();
    records.iter().filter_map(|r| r.params()).skip(1).collect()
}

fn of_kind(records: &[Params], kind: &str) -> Vec<Params> {
    let is = |p: &&Params| p.get("RECORD").as_deref() == Some(kind);
    records.iter().filter(is).cloned().collect()
}

/// Compiles sheets that aren't saved.
fn compiled(sheets: &[&Editor]) -> Netlist {
    let documents: BTreeMap<PathBuf, _> = sheets
        .iter()
        .map(|e| (e.path().to_owned(), Arc::new(e.document())))
        .collect();
    let files = sheets.iter().map(|e| ProjectDocument {
        name: e.path().display().to_string(),
        path: e.path().to_owned(),
        exists: true,
        kind: Some(Kind::Schematic),
    });
    let project = Project {
        path: "Test.PrjPcb".into(),
        documents: files.collect(),
        parameters: Vec::new(),
        options: Options::default(),
        variants: Vec::new(),
        net_colors: Vec::new(),
    };
    compile(&project, |path| documents.get(path).cloned())
}

/// The names of the nets that have wires in several places, with how many those are.
fn joined(netlist: &Netlist) -> BTreeMap<String, usize> {
    let nets = netlist.nets.iter().filter(|n| n.parts.len() > 1);
    nets.map(|n| (n.name.clone(), n.parts.len())).collect()
}

/// A connector with two entries, and a wire with a label on each.
fn connector(editor: &mut Editor, left: f64, top: f64, labels: [&str; 2]) {
    let corners = [[left, top], [left + 600.0, top - 400.0]];
    let new = apply(editor, place(ItemKind::HarnessConnector, &corners));
    assert_eq!(
        editor.pages()[0].objects[new[0] as usize].kind,
        "Harness Connector"
    );
    for (n, (signal, label)) in ["TX", "RX"].into_iter().zip(labels).enumerate() {
        let y = top - 100.0 * (n + 1) as f64;
        let right = left + 600.0;
        let entry = named(ItemKind::HarnessEntry, [right - 20.0, y], "Name", signal);
        let new = apply(editor, entry);
        assert_eq!(editor.pages()[0].objects[new[0] as usize].name, signal);
        apply(
            editor,
            place(ItemKind::Wire, &[[right, y], [right + 300.0, y]]),
        );
        apply(
            editor,
            named(ItemKind::NetLabel, [right + 100.0, y], "Text", label),
        );
    }
}

/// Two connectors with a harness between them.
fn connected() -> Editor {
    let mut editor = sheet("Harness.SchDoc");
    connector(&mut editor, 3000.0, 6000.0, ["A_TX", "A_RX"]);
    connector(&mut editor, 3000.0, 4000.0, ["B_TX", "B_RX"]);
    let line = [
        [3000.0, 5800.0],
        [2500.0, 5800.0],
        [2500.0, 3800.0],
        [3000.0, 3800.0],
    ];
    let new = apply(&mut editor, place(ItemKind::SignalHarness, &line));
    assert_eq!(
        editor.pages()[0].objects[new[0] as usize].kind,
        "Signal Harness"
    );
    editor
}

#[test]
fn a_new_harness_joins_its_signals() {
    let mut editor = connected();
    let nets = joined(&compiled(&[&editor]));
    assert_eq!(nets.len(), 2, "{nets:?}");
    assert!(nets.values().all(|n| *n == 2), "{nets:?}");
    // It is the harness that does it.
    let page = editor.pages()[0].clone();
    let harness = objects(&page, "Signal Harness");
    apply(&mut editor, Edit::Delete { objects: harness });
    assert_eq!(joined(&compiled(&[&editor])).len(), 0);
    editor.undo().unwrap();
    // All of it can be moved, copied and saved.
    let page = editor.pages()[0].clone();
    let all: Vec<u32> = (0..page.objects.len() as u32)
        .filter(|o| page.objects[*o as usize].record.is_some_and(|r| r > 0))
        .collect();
    let motions = vec![Motion::Move { by: [0.0, 500.0] }];
    let edit = Edit::Transform {
        objects: all.clone(),
        motions: motions.clone(),
        keep: false,
        side: false,
    };
    apply(&mut editor, edit);
    assert_eq!(joined(&compiled(&[&editor])).len(), 2);
    editor.undo().unwrap();
    let copied = editor.copy(0, &all).unwrap();
    let motions = vec![Motion::Move { by: [5000.0, 0.0] }];
    let paste = Edit::Paste {
        motions,
        reset_designators: false,
    };
    editor.apply(0, &paste, &copied).unwrap();
    assert_eq!(objects(&editor.pages()[0], "Harness Connector").len(), 4);
    // Without the first harness, that of the copy still joins the labels, which have the same names.
    let nets = joined(&compiled(&[&editor]));
    assert_eq!(nets.len(), 2);
    let first = objects(&editor.pages()[0], "Signal Harness")[0];
    apply(
        &mut editor,
        Edit::Delete {
            objects: vec![first],
        },
    );
    assert_eq!(joined(&compiled(&[&editor])), nets);
    let again = Editor::open(Path::new("Harness.SchDoc"), editor.to_bytes().unwrap());
    assert_eq!(joined(&compiled(&[&again.unwrap().unwrap()])), nets);
}

#[test]
fn a_harness_can_leave_its_sheet() {
    let set = |editor: &mut Editor, kind: &str, key: &str, value: &str| {
        let object = objects(&editor.pages()[0], kind)[0];
        let edit = Edit::Set {
            objects: vec![object],
            record: None,
            key: key.to_owned(),
            value: Value::Text(value.to_owned()),
        };
        apply(editor, edit);
    };
    // One connector on each of two sheets, whose harness goes to a port called BUS.
    let sub = |name: &str, labels: [&str; 2]| {
        let mut editor = sheet(name);
        connector(&mut editor, 3000.0, 6000.0, labels);
        apply(
            &mut editor,
            place(
                ItemKind::SignalHarness,
                &[[3000.0, 5800.0], [2500.0, 5800.0]],
            ),
        );
        apply(
            &mut editor,
            place(ItemKind::Port, &[[2000.0, 5800.0], [2500.0, 5800.0]]),
        );
        set(&mut editor, "Port", "Name", "BUS");
        editor
    };
    let mut sheets = [
        sub("A.SchDoc", ["A_TX", "A_RX"]),
        sub("B.SchDoc", ["B_TX", "B_RX"]),
    ];
    let [a, b] = &sheets;
    // Without a type, it is a port for one signal, which is its own.
    let nets = joined(&compiled(&[a, b]));
    assert_eq!(nets.len(), 1, "{nets:?}");
    assert!(!nets.keys().any(|name| name.contains("TX")), "{nets:?}");
    for editor in &mut sheets {
        set(editor, "Port", "HarnessType", "Harness");
    }
    let [a, b] = &sheets;
    let nets = joined(&compiled(&[a, b]));
    assert_eq!(
        nets.values().copied().collect::<Vec<_>>(),
        [2, 2],
        "{nets:?}"
    );
}

#[test]
fn harness_records_are_like_altiums() {
    let editor = connected();
    let new = records(&editor, "/Additional");
    let mut checked = 0;
    for path in common::libraries("SchDoc") {
        let (_, sample) = common::open(&path);
        let old = records(&sample, "/Additional");
        for kind in ["215", "216", "217", "218"] {
            let own = of_kind(&new, kind);
            let keys = |p: &Params| -> BTreeSet<String> {
                let keys = p.keys().map(|k| k.to_uppercase());
                // Zeros are left out, and a line can have any number of points.
                keys.filter(|k| !k.ends_with(|c: char| c.is_ascii_digit()))
                    .collect()
            };
            let mut known = own.iter().map(keys).fold(BTreeSet::new(), |mut all, k| {
                all.extend(k);
                all
            });
            // Only newer versions give them an id.
            let sometimes = ["DISTANCEFROMTOP_FRAC1", "HARNESSCONNECTORSIDE", "UNIQUEID"];
            known.extend(sometimes.map(String::from));
            // What a type has that isn't where it was put first.
            known.extend(
                ["NOTAUTOPOSITION", "ISMIRRORED", "JUSTIFICATION", "ISHIDDEN"].map(String::from),
            );
            for theirs in of_kind(&old, kind) {
                let more: Vec<_> = keys(&theirs).difference(&known).cloned().collect();
                assert!(more.is_empty(), "{}: {kind} has {more:?}", path.display());
                checked += 1;
            }
        }
    }
    println!("{checked} records of samples");
    assert!(checked > 40);
    // The first owner is left out, as all zeros are.
    let owners = |kind: &str| -> Vec<Option<String>> {
        let own = of_kind(&new, kind).into_iter();
        own.map(|p| p.get("OwnerIndex")).collect()
    };
    assert_eq!(owners("217"), [None, Some("4".to_owned())]);
    let header = Package::open(editor.to_bytes().unwrap()).unwrap();
    let header = header.records("/Additional").unwrap().items[0]
        .params()
        .unwrap();
    assert_eq!(header.get("Weight"), Some(new.len().to_string()));
}

/// Changes everything about harnesses on a sheet, one by one. Gives how many objects there were, how many
/// entries were as far down as they go, and how many hidden types went with their connector.
fn change_harnesses(path: &Path) -> [usize; 3] {
    let (mut changed, mut stuck, mut with_hidden) = (0, 0, 0);
    let (bytes, mut editor) = common::open(path);
    let original = streams(bytes);
    let page = editor.pages()[0].clone();
    for kind in [
        "Harness Connector",
        "Harness Entry",
        "Harness Type",
        "Signal Harness",
    ] {
        for object in objects(&page, kind) {
            let name = format!("{}: {kind} {object}", path.display());
            let motions = vec![Motion::Move {
                by: [100.0, -100.0],
            }];
            let edit = Edit::Transform {
                objects: vec![object],
                motions,
                keep: false,
                side: false,
            };
            apply(&mut editor, edit);
            let now = streams(editor.to_bytes().unwrap());
            let changed_now = common::changed(&original, &now);
            // An entry can be as far down as it goes.
            let is_stuck = kind == "Harness Entry" && changed_now.is_empty();
            assert!(
                is_stuck || changed_now == ["/Additional"],
                "{name}: {changed_now:?}"
            );
            stuck += usize::from(is_stuck);
            editor.undo().unwrap();
            // Nothing else of that stream changes.
            let before = records(&editor, "/Additional");
            apply(
                &mut editor,
                Edit::Delete {
                    objects: vec![object],
                },
            );
            let after = records(&editor, "/Additional");
            let own = page
                .objects
                .iter()
                .filter(|o| o.owner == Some(object))
                .count();
            let own = own + usize::from(kind == "Harness Connector");
            // A type that is hidden goes along, though it isn't an object of the page.
            let hidden = |records: &[Params]| {
                let types = records
                    .iter()
                    .filter(|p| p.get("RECORD").as_deref() == Some("217"));
                types.filter(|p| p.get("IsHidden").is_some()).count()
            };
            let unseen = hidden(&before) - hidden(&after);
            assert!(unseen == 0 || kind == "Harness Connector", "{name}");
            assert_eq!(before.len() - after.len(), own.max(1) + unseen, "{name}");
            with_hidden += unseen;
            let owner = |p: &Params| p.get("OwnerIndex").map_or(0, |o| o.parse().unwrap());
            for (i, record) in after.iter().enumerate() {
                let owned = record.get("OwnerIndexAdditionalList").is_some();
                let at: usize = owner(record);
                let is_fine = !owned || at < i && after[at].get("RECORD").as_deref() == Some("215");
                assert!(is_fine, "{name}: {record:?}");
            }
            editor.undo().unwrap();
            changed += 1;
        }
    }
    // A new wire comes before them, which must not mix them up.
    apply(
        &mut editor,
        place(ItemKind::Wire, &[[0.0, 0.0], [500.0, 0.0]]),
    );
    let now = streams(editor.to_bytes().unwrap());
    assert_eq!(
        common::changed(&original, &now),
        ["/FileHeader"],
        "{}",
        path.display()
    );
    editor.undo().unwrap();
    assert!(
        streams(editor.to_bytes().unwrap()) == original,
        "{}",
        path.display()
    );
    let connectors = objects(&editor.pages()[0], "Harness Connector").len();
    assert!(stuck <= connectors, "{}: {stuck}", path.display());
    [changed, stuck, with_hidden]
}

#[test]
fn harnesses_of_samples_can_be_changed() {
    let mut paths = common::libraries("SchDoc");
    // Those that take longest first.
    paths.sort_by_key(|p| std::cmp::Reverse(p.metadata().unwrap().len()));
    let next = AtomicUsize::new(0);
    let work = || {
        let mine = std::iter::from_fn(|| paths.get(next.fetch_add(1, Ordering::Relaxed)));
        mine.map(|p| change_harnesses(p))
            .fold([0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]])
    };
    let [changed, stuck, with_hidden] = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        let done = threads.into_iter().map(|t| t.join().unwrap());
        done.fold([0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]])
    });
    println!("{changed} objects of harnesses, {stuck} entries at the bottom, {with_hidden} hidden");
    assert!(changed > 300 && with_hidden > 0);
}

#[test]
fn off_sheet_connectors_join_the_sheets_of_a_symbol() {
    let sub = |name: &str, x: f64| {
        let mut editor = sheet(name);
        apply(
            &mut editor,
            place(ItemKind::Wire, &[[x, 5000.0], [x + 500.0, 5000.0]]),
        );
        apply(
            &mut editor,
            named(ItemKind::OffSheetConnector, [x, 5000.0], "Text", "CLK"),
        );
        let page = editor.pages()[0].clone();
        assert_eq!(objects(&page, "Off Sheet Connector").len(), 1);
        editor
    };
    let (a, b, c) = (
        sub("A.SchDoc", 2000.0),
        sub("B.SchDoc", 3000.0),
        sub("C.SchDoc", 1000.0),
    );
    let mut top = sheet("Top.SchDoc");
    for (left, file) in [(1000.0, "A.SchDoc;B.SchDoc"), (4000.0, "C.SchDoc")] {
        let corners = [[left, 5000.0], [left + 1000.0, 4000.0]];
        apply(&mut top, place(ItemKind::SheetSymbol, &corners));
        let page = top.pages()[0].clone();
        let name = *objects(&page, "Sheet Symbol File Name").last().unwrap();
        let edit = Edit::Set {
            objects: vec![name],
            record: None,
            key: "Text".to_owned(),
            value: Value::Text(file.to_owned()),
        };
        apply(&mut top, edit);
    }
    let netlist = compiled(&[&top, &a, &b, &c]);
    assert_eq!(netlist.sheets.len(), 4);
    // The one on C has the same name, but another symbol stands for it.
    assert_eq!(joined(&netlist), BTreeMap::from([("CLK".to_owned(), 2)]));
}

#[test]
fn directives_have_their_parameters_and_move() {
    let mut editor = sheet("Directives.SchDoc");
    let pair = apply(
        &mut editor,
        place(ItemKind::DifferentialPair, &[[2000.0, 5000.0]]),
    );
    let own = records(&editor, "/FileHeader");
    let parameters = of_kind(&own, "41");
    assert_eq!(parameters.len(), 1);
    assert_eq!(
        parameters[0].get("Name").as_deref(),
        Some("DifferentialPair")
    );
    assert_eq!(parameters[0].get("Text").as_deref(), Some("True"));
    let edit = Edit::AddParameter {
        name: "ClassName".into(),
        value: "Fast".into(),
        object: Some(pair[0]),
    };
    apply(&mut editor, edit);
    let sections = editor.pages()[0].properties(pair[0]);
    let own = sections.iter().find(|s| s.title == "Parameters").unwrap();
    let names: Vec<_> = own.rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["DifferentialPair", "ClassName"]);

    let outline = [
        [1000.0, 1000.0],
        [2000.0, 1000.0],
        [2000.0, 3000.0],
        [1500.0, 2000.0],
    ];
    let blanket = apply(&mut editor, place(ItemKind::Blanket, &outline))[0];
    let bounds = |editor: &Editor, object: u32| {
        let page = editor.pages()[0].clone();
        page.scene.bounds_of(|o| o == object).unwrap()
    };
    let before = bounds(&editor, blanket);
    let motions = vec![Motion::Move { by: [500.0, 100.0] }];
    let edit = Edit::Transform {
        objects: vec![blanket],
        motions,
        keep: false,
        side: false,
    };
    let blanket = apply(&mut editor, edit)[0];
    // It once stayed where it was, and only its bounds in the file moved.
    let after = bounds(&editor, blanket);
    assert!(
        (after[0] - before[0] - 500.0).abs() < 1.0,
        "{before:?} {after:?}"
    );
    let edit = Edit::Reshape {
        object: blanket,
        handle: 2,
        to: [3000.0, 4000.0],
    };
    apply(&mut editor, edit);
    let own = of_kind(&records(&editor, "/Additional"), "225");
    let corner = [own[0].get("Corner.X"), own[0].get("Corner.Y")];
    assert_eq!(corner, [Some("300".to_owned()), Some("400".to_owned())]);
}
