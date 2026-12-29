//! Break Wire, Slice Tracks and Paste Array.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{changed, check_all, libraries, objects, open, streams};
use engine::{Clipboard, Edit, Editor, ItemKind, Motion, NewItem, Page, PasteOptions, Value};

fn place(
    editor: &mut Editor,
    kind: ItemKind,
    points: Vec<[f64; 2]>,
    fields: Vec<(String, Value)>,
) -> u32 {
    let item = NewItem {
        kind,
        points,
        motions: Vec::new(),
        fields,
    };
    editor
        .apply(0, &Edit::Place { item }, &Clipboard::default())
        .unwrap()
        .objects[0]
}

fn boxes(page: &Page, kind: &str) -> Vec<[i32; 4]> {
    let all = objects(page, kind).into_iter();
    let boxes = all.filter_map(|o| page.scene.bounds_of(|other| other == o));
    let mut boxes: Vec<_> = boxes
        .map(|b| b.map(|v| (v / 100.0).round() as i32))
        .collect();
    boxes.sort_unstable();
    boxes
}

#[test]
fn a_wire_loses_the_side_that_is_clicked() {
    let mut sheet = Editor::create(Path::new("a.SchDoc")).unwrap();
    let none = Clipboard::default();
    let points = vec![
        [1000.0, 1000.0],
        [2000.0, 1000.0],
        [2000.0, 2000.0],
        [3000.0, 2000.0],
    ];
    let wire = place(&mut sheet, ItemKind::Wire, points, Vec::new());
    let cut = |sheet: &mut Editor, object: u32, at: [f64; 2]| {
        sheet.apply(0, &Edit::BreakWire { object, at }, &none)
    };
    // The one in the middle: two wires are left.
    let done = cut(&mut sheet, wire, [2010.0, 1500.0]).unwrap();
    assert_eq!(done.objects.len(), 2);
    assert_eq!(
        boxes(&sheet.pages()[0], "Wire"),
        [[10, 10, 20, 10], [20, 20, 30, 20]]
    );
    // A wire with one side goes as a whole.
    cut(&mut sheet, done.objects[0], [1500.0, 1000.0]).unwrap();
    assert_eq!(objects(&sheet.pages()[0], "Wire").len(), 1);
    sheet.undo().unwrap();
    sheet.undo().unwrap();
    assert_eq!(objects(&sheet.pages()[0], "Wire").len(), 1);
    let text = place(&mut sheet, ItemKind::Text, vec![[500.0, 500.0]], Vec::new());
    assert!(cut(&mut sheet, text, [500.0, 500.0]).is_err());
}

/// Sliced tracks cover the same copper, so nothing else about a board is different.
#[test]
fn sliced_tracks_stay_where_they_are() {
    let tried = AtomicUsize::new(0);
    let boards = libraries("PcbDoc").into_iter();
    let small: Vec<_> = boards
        .filter(|b| b.metadata().is_ok_and(|m| m.len() < 4_000_000))
        .collect();
    check_all(&small, |path| {
        let (bytes, mut board) = open(path);
        let page = board.pages()[0].clone();
        let Some([left, bottom, right, top]) = page.scene.bounds() else {
            return Ok(());
        };
        let [left, bottom, right, top] = [left, bottom, right, top].map(f64::from);
        let edit = Edit::Slice {
            from: [left, bottom],
            to: [right, top + 1.0],
            layer: None,
        };
        let before = (objects(&page, "Track").len(), page.facts());
        let Ok(done) = board.apply(0, &edit, &Clipboard::default()) else {
            return Ok(());
        };
        let after = board.pages()[0].clone();
        let now = objects(&after, "Track").len();
        let Some(more) = now.checked_sub(before.0) else {
            return Err(format!("{} tracks became {now}", before.0));
        };
        if done.objects.len() != 2 * more || more == 0 {
            return Err(format!(
                "{more} new tracks, and {} pieces",
                done.objects.len()
            ));
        }
        let unrouted = |facts: &[engine::Fact]| facts.last().unwrap().2.clone();
        if unrouted(&after.facts()) != unrouted(&before.1) {
            return Err("other connections".into());
        }
        let [a, b] = [&page, &after].map(|p| {
            let copper = p.copper().iter().map(|c| c.bounds).reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
            copper.map(|b| b.map(|v| v.round()))
        });
        if a != b {
            return Err(format!("{a:?} became {b:?}"));
        }
        board.undo().unwrap();
        let different = changed(&streams(bytes), &streams(board.to_bytes().unwrap()));
        if !different.is_empty() {
            return Err(format!("{different:?}"));
        }
        tried.fetch_add(more, Ordering::Relaxed);
        Ok(())
    });
    let tried = tried.into_inner();
    assert!(tried > 50, "{tried}");
}

#[test]
fn pads_in_an_array_count_up() {
    let mut library = Editor::create(Path::new("a.PcbLib")).unwrap();
    let number = |n: &str| vec![("Designator".to_owned(), Value::Text(n.to_owned()))];
    let pad = place(&mut library, ItemKind::Pad, vec![[0.0, 0.0]], number("A1"));
    let copied = library.copy(0, &[pad]).unwrap();
    let each = (1..=3)
        .map(|i| {
            vec![Motion::Move {
                by: [100.0 * f64::from(i), 0.0],
            }]
        })
        .collect();
    let edit = Edit::PasteArray {
        each,
        how: PasteOptions::default(),
        step: 2,
    };
    library.apply(0, &edit, &copied).unwrap();
    let page = &library.pages()[0];
    let names: Vec<_> = objects(page, "Pad")
        .iter()
        .map(|&o| page.objects[o as usize].name.clone())
        .collect();
    assert_eq!(names, ["A1", "A3", "A5", "A7"]);
    library.undo().unwrap();
    assert_eq!(objects(&library.pages()[0], "Pad").len(), 1);
    // On a board they are vias, say, and one step to undo.
    let mut board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let via = place(
        &mut board,
        ItemKind::Via,
        vec![[1000.0, 1000.0]],
        Vec::new(),
    );
    let copied = board.copy(0, &[via]).unwrap();
    let each = (1..=4)
        .map(|i| {
            vec![Motion::Move {
                by: [0.0, 100.0 * f64::from(i)],
            }]
        })
        .collect();
    let edit = Edit::PasteArray {
        each,
        how: PasteOptions::default(),
        step: 1,
    };
    board.apply(0, &edit, &copied).unwrap();
    assert_eq!(objects(&board.pages()[0], "Via").len(), 5);
    board.undo().unwrap();
    assert_eq!(objects(&board.pages()[0], "Via").len(), 1);
}

#[test]
fn a_broken_track_keeps_its_ends_and_its_net() {
    let none = Clipboard::default();
    let mut board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let ends = vec![[1000.0, 1000.0], [2000.0, 1000.0]];
    let track = place(&mut board, ItemKind::Track, ends, Vec::new());
    let before = board.pages()[0].clone();
    assert_eq!(before.length_of(&[track]), (1000.0, 1));
    let cut = |board: &mut Editor, object: u32, to: [f64; 2]| {
        board.apply(0, &Edit::BreakTrack { object, to }, &none)
    };
    let done = cut(&mut board, track, [1500.0, 1500.0]).unwrap();
    assert_eq!(done.objects.len(), 2);
    let after = board.pages()[0].clone();
    assert_eq!(objects(&after, "Track").len(), 2);
    let mut ends: Vec<[f64; 2]> = done
        .objects
        .iter()
        .flat_map(|&o| board.handles(0, o))
        .collect();
    ends.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let [left, middle, right] = [[1000.0, 1000.0], [1500.0, 1500.0], [2000.0, 1000.0]];
    assert_eq!(ends, [left, middle, middle, right]);
    let (length, count) = after.length_of(&done.objects);
    assert!((length - 1000.0 * 2f64.sqrt()).abs() < 0.001 && count == 2);
    // At an end there is nothing to cut.
    let same = cut(&mut board, done.objects[0], left).unwrap();
    assert_eq!(same.objects.len(), 1);
    assert_eq!(objects(&board.pages()[0], "Track").len(), 2);
    // Anything else isn't a track.
    let mut board = Editor::create(Path::new("a.PcbDoc")).unwrap();
    let via = place(&mut board, ItemKind::Via, vec![[0.0, 0.0]], Vec::new());
    assert!(
        board
            .apply(
                0,
                &Edit::BreakTrack {
                    object: via,
                    to: [5.0, 5.0]
                },
                &none
            )
            .is_err()
    );
    assert_eq!(board.pages()[0].length_of(&[via]), (0.0, 0));
}

/// Arcs are as long as Altium's angles say, also across zero, and circles are whole.
#[test]
fn arcs_are_measured_along_their_middle() {
    let tried = AtomicUsize::new(0);
    let small: Vec<_> = libraries("PcbLib").into_iter().collect();
    check_all(&small, |path| {
        let (_, board) = open(path);
        for page in board.pages() {
            for arc in objects(&page, "Arc") {
                let sections = page.properties(arc);
                let value = |name: &str| {
                    let mut rows = sections.iter().flat_map(|s| &s.rows);
                    match rows.find(|r| r.name == name).map(|r| &r.value) {
                        Some(Value::Length(v) | Value::Angle(v)) => *v,
                        other => panic!("{name}: {other:?}"),
                    }
                };
                let mut sweep = value("End Angle") - value("Start Angle");
                while sweep <= 0.0 {
                    sweep += 360.0;
                }
                let wanted = value("Radius") * std::f64::consts::PI * sweep / 180.0;
                let (length, _) = page.length_of(&[arc]);
                if (length - wanted).abs() > 0.01 {
                    return Err(format!("{length} instead of {wanted}"));
                }
                tried.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    });
    assert!(tried.into_inner() > 100);
}
