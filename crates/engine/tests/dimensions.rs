//! Dimensions on boards: placing and changing them, and keeping track of what they measure.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::{Layout, Params, Record, Records};
use common::{Streams, changed, check_all, libraries, objects, open, streams};
use engine::{
    Clipboard, Edit, Editor, ItemKind, Motion, NewDimension, NewItem, OutputKind, Page, Value,
};

const DATA: &str = "/Dimensions6/Data";

fn records(streams: &Streams) -> Vec<Params> {
    let list = Records::parse(Layout::Kinds, &streams[DATA]).unwrap().items;
    list.iter().map(|r| r.params().unwrap()).collect()
}

fn mils(fields: &Params, key: &str) -> f64 {
    let text = fields.get(key).unwrap();
    text.trim().trim_end_matches("mil").parse().unwrap()
}

fn shown(page: &Page) -> Vec<String> {
    let all = objects(page, "Dimension").into_iter();
    all.map(|o| page.objects[o as usize].name.clone()).collect()
}

fn apply(board: &mut Editor, edit: &Edit) -> engine::Result<engine::Outcome> {
    board.apply(0, edit, &Clipboard::default())
}

fn place(board: &mut Editor, from: [f64; 2], to: [f64; 2], line: [f64; 2]) -> u32 {
    let dimension = NewDimension {
        from,
        to,
        line,
        layer: 57,
        metric: true,
    };
    apply(board, &Edit::PlaceDimension { dimension })
        .unwrap()
        .objects[0]
}

#[test]
fn dimensions_are_placed_moved_and_changed() {
    let mut board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let before = streams(board.to_bytes().unwrap());
    // The line is above, so this measures across.
    let level = place(
        &mut board,
        [1000.0, 1000.0],
        [2000.0, 1300.0],
        [1500.0, 1600.0],
    );
    let upright = place(
        &mut board,
        [1000.0, 1000.0],
        [2000.0, 1300.0],
        [700.0, 1100.0],
    );
    assert_eq!(shown(&board.pages()[0]), ["25.40", "7.62"]);
    assert_eq!(board.handles(0, level)[2], [1200.0, 1600.0]);
    assert_eq!(board.handles(0, upright)[2], [700.0, 1060.0]);
    // What is in the file is read back the same.
    let bytes = board.to_bytes().unwrap();
    let again = Editor::open(Path::new("a.PcbDoc"), bytes).unwrap().unwrap();
    assert_eq!(shown(&again.pages()[0]), ["25.40", "7.62"]);
    let own = records(&streams(board.to_bytes().unwrap()));
    let head = &streams(board.to_bytes().unwrap())["/Dimensions6/Header"];
    assert_eq!((own.len(), &head[..]), (2, &[2, 0, 0, 0][..]));
    let bounds = |p: &Params| ["LX", "LY", "HX", "HY"].map(|k| mils(p, k).round());
    // From the point that is measured to a little past the line, and from one end to the other.
    assert_eq!(bounds(&own[0]), [995.0, 995.0, 2005.0, 1630.0]);

    // Turned by a quarter it measures the same, and its text can still be read from the right.
    let motions = vec![Motion::Turn {
        quarters: 1,
        around: [0.0, 0.0],
    }];
    let turn = Edit::Transform {
        objects: vec![level],
        motions,
        side: false,
        keep: false,
    };
    apply(&mut board, &turn).unwrap();
    let own = records(&streams(board.to_bytes().unwrap()));
    assert_eq!(shown(&board.pages()[0]), ["25.40", "7.62"]);
    assert_eq!(mils(&own[0], "TEXT1ANGLE"), 90.0);
    assert_eq!(mils(&own[0], "X1"), -1600.0);
    board.undo().unwrap();

    // They can be on any layer, and are drawn there.
    let page = &board.pages()[0];
    let on = |id: i32| page.layers.iter().any(|l| l.id == id && l.used);
    assert!(on(57) && !on(33));
    let layer = Edit::Set {
        objects: vec![level],
        record: None,
        key: "Layer".into(),
        value: Value::Choice(33),
    };
    apply(&mut board, &layer).unwrap();
    let page = &board.pages()[0];
    assert!(page.layers.iter().any(|l| l.id == 33 && l.used));
    board.undo().unwrap();

    // One end goes somewhere else, and then the line does.
    let pull = |object: u32, handle: usize, to: [f64; 2]| Edit::Reshape { object, handle, to };
    apply(&mut board, &pull(level, 1, [3000.0, 500.0])).unwrap();
    assert_eq!(shown(&board.pages()[0])[0], "50.80");
    apply(&mut board, &pull(level, 2, [0.0, 2000.0])).unwrap();
    assert_eq!(board.handles(0, level)[2], [1400.0, 2000.0]);
    assert!(apply(&mut board, &pull(level, 1, [1000.0, 900.0])).is_err());

    let set = |board: &mut Editor, key: &str, value: Value| {
        let edit = Edit::Set {
            objects: vec![level],
            record: None,
            key: key.to_owned(),
            value,
        };
        apply(board, &edit)
    };
    set(&mut board, "Units", Value::Choice(1)).unwrap();
    set(&mut board, "Precision", Value::Text("3".into())).unwrap();
    set(&mut board, "Suffix", Value::Text(" in|X=1".into())).unwrap();
    assert_eq!(shown(&board.pages()[0])[0], "2.000 inX=1");
    assert!(set(&mut board, "Precision", Value::Text("many".into())).is_err());

    let gone = Edit::Delete {
        objects: vec![level],
    };
    apply(&mut board, &gone).unwrap();
    assert_eq!(shown(&board.pages()[0]), ["7.62"]);
    while board.undo().unwrap().is_some() {}
    assert_eq!(
        changed(&before, &streams(board.to_bytes().unwrap())),
        Vec::<String>::new()
    );
}

/// What is shown while the pointer looks for a place.
#[test]
fn a_dimension_is_shown_before_it_is_placed() {
    let board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let dimension = NewDimension {
        from: [1000.0, 1000.0],
        to: [2000.0, 1300.0],
        line: [1500.0, 1600.0],
        layer: 1,
        metric: true,
    };
    let edit = Edit::PlaceDimension { dimension };
    let preview = board.preview(0, &edit, &Clipboard::default()).unwrap();
    let shapes: usize = preview.scene.layers.iter().map(|l| l.shapes.len()).sum();
    assert!(shapes > 10, "{shapes}");
}

#[test]
fn dimensions_are_in_gerber_files() {
    let mut board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let lines = |board: &Editor| -> usize {
        let files = board.pages()[0].output(OutputKind::Gerbers).files;
        files
            .iter()
            .map(|f| f.contents.matches("D01*").count())
            .sum()
    };
    let before = lines(&board);
    place(
        &mut board,
        [1000.0, 1000.0],
        [2000.0, 1300.0],
        [1500.0, 1600.0],
    );
    // Two lines out, four for the arrows and two between them, and the digits.
    assert!(lines(&board) > before + 15, "{before} {}", lines(&board));
}

/// Checks that every reference to a track or pad is at one of its ends or in its middle. Returns how many.
fn check_references(all: &Streams) -> Result<usize, String> {
    let list = |storage: &str| -> Vec<Record> {
        let path = format!("/{storage}/Data");
        Records::parse(Layout::of(&path, false).unwrap(), &all[&path])
            .unwrap()
            .items
    };
    let (tracks, pads) = (list("Tracks6"), list("Pads6"));
    let mut count = 0;
    for (at, fields) in records(all).iter().enumerate() {
        for i in 0..2 {
            let get = |key: &str| fields.get(&format!("REFERENCE{i}{key}")).unwrap();
            let number = |key: &str| get(key).parse::<usize>().unwrap();
            let (data, start) = match &*get("OBJECTSTRING") {
                // Its first end, or its second.
                "Track" => (
                    &tracks[number("PRIM")].blocks[0].data,
                    13 + 8 * (number("ANCHOR") - 1),
                ),
                "Pad" => (&pads[number("PRIM")].blocks[4].data, 13),
                _ => continue,
            };
            let int = |at: usize| i32::from_le_bytes(data[at..at + 4].try_into().unwrap());
            let own = [start, start + 4].map(|at| f64::from(int(at)) / 10_000.0);
            let said = ["POINTX", "POINTY"].map(|k| mils(fields, &format!("REFERENCE{i}{k}")));
            if own.iter().zip(said).any(|(a, b)| (a - b).abs() > 0.01) {
                return Err(format!(
                    "dimension {at}, reference {i}: {said:?} instead of {own:?}"
                ));
            }
            count += 1;
        }
    }
    Ok(count)
}

/// A dimension takes hold of what is right where it begins and ends.
#[test]
fn new_dimensions_hold_on_to_pads_and_tracks() {
    let mut board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let new = |board: &mut Editor, kind: ItemKind, points: Vec<[f64; 2]>| {
        let item = NewItem {
            kind,
            points,
            motions: Vec::new(),
            fields: Vec::new(),
        };
        apply(board, &Edit::Place { item }).unwrap().objects[0]
    };
    new(&mut board, ItemKind::Pad, vec![[1000.0, 1000.0]]);
    new(
        &mut board,
        ItemKind::Track,
        vec![[500.0, 0.0], [2000.0, 1300.0]],
    );
    place(
        &mut board,
        [1000.0, 1000.0],
        [2000.0, 1300.0],
        [1500.0, 1600.0],
    );
    assert_eq!(shown(&board.pages()[0]), ["25.40"]);
    let all = streams(board.to_bytes().unwrap());
    let own = &records(&all)[0];
    let names = [0, 1].map(|i| own.get(&format!("REFERENCE{i}OBJECTSTRING")).unwrap());
    assert_eq!(
        (names, check_references(&all)),
        (["Pad".into(), "Track".into()], Ok(2))
    );
    // Objects have other numbers after each change.
    let pad = objects(&board.pages()[0], "Pad")[0];
    let edit = Edit::Transform {
        objects: vec![pad],
        motions: vec![Motion::Move { by: [-1000.0, 0.0] }],
        side: false,
        keep: false,
    };
    apply(&mut board, &edit).unwrap();
    assert_eq!(shown(&board.pages()[0]), ["50.80"]);
    // An end that is pulled off lets go of the pad.
    let dimension = objects(&board.pages()[0], "Dimension")[0];
    let pull = Edit::Reshape {
        object: dimension,
        handle: 0,
        to: [1000.0, 900.0],
    };
    apply(&mut board, &pull).unwrap();
    let all = streams(board.to_bytes().unwrap());
    assert_eq!(
        (shown(&board.pages()[0]), check_references(&all)),
        (vec!["25.40".into()], Ok(1))
    );
}

/// They follow tracks and pads that are moved, turned and stretched, also when only one end is.
#[test]
fn dimensions_follow_what_they_measure() {
    let (tried, longer) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let boards = libraries("PcbDoc").into_iter().filter(|p| {
        let all = streams(std::fs::read(p).unwrap());
        all.get(DATA).is_some_and(|d| !d.is_empty())
    });
    let boards: Vec<_> = boards.collect();
    check_all(&boards, |path| {
        let (bytes, mut board) = open(path);
        let before = streams(bytes);
        let own = check_references(&before)?;
        let names = shown(&board.pages()[0]);
        let page = board.pages()[0].clone();
        let of = |kind: &str| -> Vec<u32> {
            let all = objects(&page, kind).into_iter();
            all.filter(|&o| page.objects[o as usize].record.is_some())
                .collect()
        };
        let (tracks, pads) = (of("Track"), of("Pad"));
        let both: Vec<u32> = tracks.iter().chain(&pads).copied().collect();
        let half: Vec<u32> = both.iter().copied().step_by(2).collect();
        let around = [3000.0, 3000.0];
        let edits = [
            (&both, Motion::Move { by: [123.0, -45.0] }),
            (
                &both,
                Motion::Turn {
                    quarters: 1,
                    around,
                },
            ),
            (&both, Motion::FlipX { around }),
            (&half, Motion::Move { by: [40.0, 25.0] }),
        ];
        for (objects, motion) in edits {
            let edit = Edit::Transform {
                objects: objects.clone(),
                motions: vec![motion],
                side: false,
                keep: false,
            };
            apply(&mut board, &edit).map_err(|e| format!("{motion:?}: {e}"))?;
            let now = streams(board.to_bytes().unwrap());
            let count = check_references(&now).map_err(|e| format!("{motion:?}: {e}"))?;
            if count != own {
                return Err(format!("{motion:?}: {count} references of {own}"));
            }
            let all = shown(&board.pages()[0]);
            longer.fetch_add(
                all.iter().zip(&names).filter(|(a, b)| a != b).count(),
                Ordering::Relaxed,
            );
            board.undo().unwrap();
        }
        tried.fetch_add(own, Ordering::Relaxed);
        let different = changed(&before, &streams(board.to_bytes().unwrap()));
        match different.is_empty() {
            true => Ok(()),
            false => Err(format!("{different:?}")),
        }
    });
    assert_eq!(tried.into_inner(), 71);
    let longer = longer.into_inner();
    assert!(longer > 10, "{longer}");
}

/// Dimensions name tracks and pads by their positions. When others go, these change.
#[test]
fn dimensions_keep_measuring_the_same_objects() {
    let tried = AtomicUsize::new(0);
    let boards = libraries("PcbDoc").into_iter().filter(|p| {
        let all = streams(std::fs::read(p).unwrap());
        all.get(DATA).is_some_and(|d| !d.is_empty())
    });
    let boards: Vec<_> = boards.collect();
    assert_eq!(boards.len(), 5);
    check_all(&boards, |path| {
        let (bytes, mut board) = open(path);
        let before = streams(bytes);
        let list = |all: &Streams, storage: &str| -> Vec<Record> {
            let path = format!("/{storage}/Data");
            Records::parse(Layout::of(&path, false).unwrap(), &all[&path])
                .unwrap()
                .items
        };
        // The first track and the first pad go, which nothing here measures.
        let page = board.pages()[0].clone();
        let free = |kind: &str| {
            let all = objects(&page, kind).into_iter();
            all.filter(|&o| page.objects[o as usize].owner.is_none())
                .take(1)
        };
        let gone: Vec<u32> = free("Track").chain(free("Pad")).collect();
        apply(&mut board, &Edit::Delete { objects: gone }).map_err(|e| e.to_string())?;
        let after = streams(board.to_bytes().unwrap());
        let (old, new) = (records(&before), records(&after));
        for (old, new) in old.iter().zip(&new) {
            for i in 0..2 {
                let get = |p: &Params, key: &str| p.get(&format!("REFERENCE{i}{key}")).unwrap();
                let name = get(old, "OBJECTSTRING");
                let storage = match &*name {
                    "Track" => "Tracks6",
                    "Pad" => "Pads6",
                    _ => continue,
                };
                let at = |p: &Params| get(p, "PRIM").parse::<usize>();
                if get(new, "OBJECTSTRING") == "NoObject" {
                    continue;
                }
                let [was, is] = [(&before, old), (&after, new)]
                    .map(|(all, p)| list(all, storage)[at(p).unwrap()].blocks.clone());
                // The record itself may name nets and so on by other positions, but not here.
                if was != is {
                    return Err(format!("{name} {} is another one", get(old, "PRIM")));
                }
                tried.fetch_add(usize::from(at(old) != at(new)), Ordering::Relaxed);
            }
        }
        board.undo().unwrap();
        let different = changed(&before, &streams(board.to_bytes().unwrap()));
        match different.is_empty() {
            true => Ok(()),
            false => Err(format!("{different:?}")),
        }
    });
    let tried = tried.into_inner();
    assert!(tried > 10, "{tried}");
}
