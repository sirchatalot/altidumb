//! Board Information, un-routing, measuring, the origin, and the Component Rule Check.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{changed, check_all, libraries, objects, open, streams};
use engine::{Clipboard, Edit, Editor, Group, ItemKind, NewItem, Page, PinEntry, Value};

fn small_boards() -> Vec<std::path::PathBuf> {
    let boards = libraries("PcbDoc").into_iter();
    let small = boards.filter(|b| b.metadata().is_ok_and(|m| m.len() < 5_000_000));
    small.collect()
}

fn fact(page: &Page, name: &str) -> usize {
    let facts = page.facts();
    let found = facts.iter().find(|(_, own, _)| *own == name);
    match &found.unwrap_or_else(|| panic!("no {name}")).2 {
        Value::Text(text) => text.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// Taking away all routes leaves the pads, and a connection line for whatever was routed.
#[test]
fn boards_can_be_unrouted() {
    let tried = AtomicUsize::new(0);
    check_all(&small_boards(), |path| {
        let (_, mut board) = open(path);
        let page = board.pages()[0].clone();
        let routes = page.group(&Group::Routes { objects: None }, |_| true);
        if routes.is_empty() {
            return Ok(());
        }
        let kinds = ["Track", "Arc", "Via"];
        let is_right = |o: &u32| {
            let object = page.object(*o).unwrap();
            kinds.contains(&object.kind) && object.net.is_some() && object.owner.is_none()
        };
        if !routes.iter().all(is_right) || !page.locked(&routes).is_empty() {
            return Err("something else would be taken away".into());
        }
        // Those of one net are some of them.
        let net = page.object(routes[0]).unwrap().net;
        let one = page.group(
            &Group::Routes {
                objects: Some(vec![routes[0]]),
            },
            |_| true,
        );
        let own: Vec<_> = routes
            .iter()
            .copied()
            .filter(|o| page.object(*o).unwrap().net == net)
            .collect();
        if one != own {
            return Err("other routes of the net".into());
        }
        let before = (
            fact(&page, "Unrouted Connections"),
            fact(&page, "Pads, Surface Mount"),
        );
        let edit = Edit::Delete { objects: routes };
        board
            .apply(0, &edit, &Clipboard::default())
            .map_err(|e| e.to_string())?;
        let page = &board.pages()[0];
        let after = (
            fact(page, "Unrouted Connections"),
            fact(page, "Pads, Surface Mount"),
        );
        if after.1 != before.1 || after.0 <= before.0 {
            return Err(format!("{before:?} became {after:?}"));
        }
        tried.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let tried = tried.into_inner();
    assert!(tried > 5, "{tried}");
}

#[test]
fn a_board_says_what_is_on_it() {
    let mut board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let place = |board: &mut Editor, kind, points: Vec<[f64; 2]>| {
        let item = NewItem {
            kind,
            points,
            motions: Vec::new(),
            fields: Vec::new(),
        };
        let done = board
            .apply(0, &Edit::Place { item }, &Clipboard::default())
            .unwrap();
        done.objects[0]
    };
    for x in [1000.0, 1500.0] {
        place(&mut board, ItemKind::Via, vec![[x, 1000.0]]);
    }
    place(
        &mut board,
        ItemKind::Track,
        vec![[1000.0, 2000.0], [1500.0, 2000.0]],
    );
    let page = board.pages()[0].clone();
    assert_eq!(
        [
            fact(&page, "Vias"),
            fact(&page, "Tracks"),
            fact(&page, "Arcs")
        ],
        [2, 1, 0]
    );
    // From edge to edge: a via is 50 mil wide.
    let vias = objects(&page, "Via");
    let (from, to) = page.nearest(vias[0], vias[1]).unwrap();
    let gap = (from[0] - to[0]).hypot(from[1] - to[1]);
    assert!((gap - 450.0).abs() < 0.5, "{gap}");
}

#[test]
fn the_origin_can_be_moved() {
    let tried = AtomicUsize::new(0);
    check_all(&small_boards(), |path| {
        let (bytes, mut board) = open(path);
        let before = board.pages()[0].datum;
        let at = [before[0] + 125.0, before[1] - 50.0];
        board
            .apply(0, &Edit::Origin { at: Some(at) }, &Clipboard::default())
            .map_err(|e| e.to_string())?;
        let now = board.pages()[0].datum;
        if (now[0] - at[0]).abs() > 1e-3 || (now[1] - at[1]).abs() > 1e-3 {
            return Err(format!("{now:?} instead of {at:?}"));
        }
        let after = streams(board.to_bytes().unwrap());
        if changed(&streams(bytes), &after) != ["/Board6/Data"] {
            return Err("something else changed".into());
        }
        board.undo().unwrap();
        tried.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    assert!(tried.into_inner() > 5);
}

#[test]
fn the_component_rule_check_finds_what_is_missing() {
    let mut library = Editor::create(Path::new("a.SchLib")).unwrap();
    let pin = |designator: &str, name: &str| PinEntry {
        designator: designator.into(),
        name: name.into(),
        ..PinEntry::default()
    };
    let none = Clipboard::default();
    let pins = vec![pin("1", "A"), pin("1", "B"), pin("4", ""), pin("", "C")];
    library.apply(0, &Edit::Pins { pins }, &none).unwrap();
    let found: Vec<_> = library
        .problems()
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert_eq!(
        found,
        [
            "Missing description",
            "Missing footprint",
            "Pins without a designator: 1",
            "Duplicate pins: 1",
            "Pins without a name: 4"
        ]
    );
    let pins = vec![pin("1", "A"), pin("2", "B"), pin("4", "D")];
    library.apply(0, &Edit::Pins { pins }, &none).unwrap();
    library
        .apply(0, &Edit::AddFootprint { name: "SO8".into() }, &none)
        .unwrap();
    let found: Vec<_> = library
        .problems()
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert_eq!(
        found,
        ["Missing description", "Missing pins in sequence: 3"]
    );
}

#[test]
fn notes_can_be_placed() {
    let mut sheet = Editor::create(Path::new("a.SchDoc")).unwrap();
    let item = NewItem {
        kind: ItemKind::Note,
        points: vec![[3000.0, 2000.0], [1000.0, 3000.0]],
        motions: Vec::new(),
        fields: vec![("Text".into(), Value::Text("Mind the gap".into()))],
    };
    let done = sheet
        .apply(0, &Edit::Place { item }, &Clipboard::default())
        .unwrap();
    let page = &sheet.pages()[0];
    assert_eq!(page.object(done.objects[0]).unwrap().kind, "Note");
    let [left, bottom, right, top] = page.scene.bounds_of(|o| o == done.objects[0]).unwrap();
    // It has a shadow on the right and below.
    let found = [left, bottom, right, top];
    let is_near = found.iter().zip([1000.0, 2000.0, 3000.0, 3000.0]);
    assert!(
        is_near.into_iter().all(|(a, b)| (a - b).abs() < 25.0),
        "{found:?}"
    );
}

/// The check has to find what is wrong, and nothing in most footprints of the samples.
#[test]
fn the_component_rule_check_knows_footprints() {
    let mut library = Editor::create(Path::new("a.PcbLib")).unwrap();
    let none = Clipboard::default();
    let texts = |library: &Editor| -> Vec<String> {
        library
            .problems()
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    };
    assert_eq!(texts(&library), ["Missing description", "No pads"]);
    let mut pad = |number: &str, x: f64| {
        let fields = vec![("Designator".to_owned(), Value::Text(number.to_owned()))];
        let item = NewItem {
            kind: ItemKind::Pad,
            points: vec![[x, 0.0]],
            motions: Vec::new(),
            fields,
        };
        library.apply(0, &Edit::Place { item }, &none).unwrap();
    };
    // They are 60 mil wide.
    pad("1", 5000.0);
    pad("2", 5050.0);
    pad("2", 5200.0);
    pad("", 5300.0);
    assert_eq!(
        texts(&library),
        [
            "Missing description",
            "Duplicate pads: 2",
            "Pads touch each other: 1 and 2",
            "The origin is 5150 mil away from the middle of the pads"
        ]
    );
    let (all, wrong) = (AtomicUsize::new(0), AtomicUsize::new(0));
    common::for_each("PcbLib", |path| {
        let (_, library) = open(path);
        let found = library.problems();
        let is_shape = |(_, text): &&(usize, String)| {
            text.starts_with("Pads touch") || text.starts_with("The origin")
        };
        wrong.fetch_add(found.iter().filter(is_shape).count(), Ordering::Relaxed);
        all.fetch_add(library.pages().len(), Ordering::Relaxed);
        Ok(())
    });
    let (all, wrong) = (all.into_inner(), wrong.into_inner());
    println!("{wrong} of {all}");
    assert!(all > 500 && wrong * 20 < all, "{wrong} of {all}");
}
