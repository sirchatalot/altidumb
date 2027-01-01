//! Lines up objects of real files, and checks that they meet, stay whole, and go back with one undo.

mod common;

use std::path::Path;

use engine::{Along, Arrangement, Clipboard, Edit, Editor, ItemKind, NewItem, Page, Value};

const TEXTS: [&str; 6] = [
    "Designator",
    "Comment",
    "Text",
    "Parameter",
    "Sheet Name",
    "File Name",
];

fn across(along: Along) -> Arrangement {
    Arrangement {
        horizontal: Some(along),
        ..Arrangement::default()
    }
}

fn arrange(editor: &mut Editor, objects: &[u32], how: Arrangement) -> Vec<u32> {
    let edit = Edit::Arrange {
        objects: objects.to_vec(),
        how,
    };
    let done = editor.apply(0, &edit, &Clipboard::default()).unwrap();
    done.objects
}

/// Left and right of what is drawn of an object, without texts and mask openings.
fn span(page: &Page, object: u32) -> [f64; 2] {
    let members = page.members(object);
    let counts = |o: u32| members.contains(&o) && !TEXTS.contains(&page.objects[o as usize].kind);
    let is_mask = |id: i32| !page.layers.is_empty() && (35..=38).contains(&id);
    let shapes = page.scene.layers.iter().filter(|l| !is_mask(l.id));
    let shapes = shapes.flat_map(|l| &l.shapes).filter(|s| counts(s.object));
    let bounds = shapes.map(|s| s.bounds()).reduce(scene::join).unwrap();
    [f64::from(bounds[0]), f64::from(bounds[2])]
}

fn point(page: &Page, object: u32, name: &str) -> [f64; 2] {
    let sections = page.properties(object);
    let row = sections.iter().flat_map(|s| &s.rows);
    let row = row.into_iter().find(|r| r.name == name);
    match row.map(|r| &r.value) {
        Some(Value::Point(at)) => *at,
        other => panic!("{name}: {other:?}"),
    }
}

/// Some components spread over the file.
fn some(all: &[u32], count: usize) -> Vec<u32> {
    let step = (all.len() / count).max(1);
    all.iter().copied().step_by(step).take(count).collect()
}

fn is_original(editor: &Editor, path: &Path) -> bool {
    let original = common::streams(common::open(path).0);
    common::streams(editor.to_bytes().unwrap()) == original
}

#[test]
fn components_of_boards_line_up() {
    let mut tried = 0;
    for path in common::libraries("PcbDoc") {
        let name = path.display();
        let (_, mut editor) = common::open(&path);
        let before = editor.pages()[0].clone();
        let all = some(&common::objects(&before, "Component"), 5);
        if all.len() < 3 {
            continue;
        }
        tried += 1;
        for along in [Along::Low, Along::High, Along::Center, Along::Distribute] {
            assert_eq!(arrange(&mut editor, &all, across(along)), all, "{name}");
            let after = editor.pages()[0].clone();
            let mut spans: Vec<_> = all.iter().map(|&o| span(&after, o)).collect();
            spans.sort_by(|a, b| (a[0] + a[1]).total_cmp(&(b[0] + b[1])));
            let level: Vec<f64> = match along {
                Along::Low => spans.iter().map(|s| s[0]).collect(),
                Along::High => spans.iter().map(|s| s[1]).collect(),
                Along::Center => spans.iter().map(|s| (s[0] + s[1]) / 2.0).collect(),
                Along::Distribute => spans.windows(2).map(|s| s[1][0] - s[0][1]).collect(),
            };
            for at in &level {
                assert!((at - level[0]).abs() < 0.01, "{name} {along:?}: {level:?}");
            }
            // Everything a component is made of moved as far as the component, and only sideways.
            // Nothing else moved.
            let place = |page: &Page, object: u32| point(page, object, "(X/Y)");
            let by: Vec<_> = all
                .iter()
                .map(|&o| {
                    let (old, new) = (place(&before, o), place(&after, o));
                    assert_eq!(old[1], new[1], "{name}");
                    new[0] - old[0]
                })
                .collect();
            let (old, new) = (common::bounds(&before), common::bounds(&after));
            for (i, (old, new)) in old.iter().zip(&new).enumerate() {
                let (Some(old), Some(new)) = (old, new) else {
                    continue;
                };
                // Dimensions and ratsnest connections move along with the pads they join.
                if matches!(before.objects[i].kind, "Dimension" | "Connection") {
                    continue;
                }
                let owner = before.objects[i].owner;
                let unit = all.iter().position(|&o| owner == Some(o));
                let by = unit.map_or(0.0, |u| by[u]);
                let moved = f64::from(new[0] - old[0]);
                assert!((moved - by).abs() < 0.02, "{name} {i}: {moved} not {by}");
                assert!((new[1] - old[1]).abs() < 0.01, "{name} {i}");
            }
            // Doing it again changes nothing, so there is still one step to undo.
            if along != Along::Distribute {
                arrange(&mut editor, &all, across(along));
            }
            assert_eq!(editor.next_steps().0, Some("Align"), "{name}");
            editor.undo().unwrap();
            assert_eq!(editor.next_steps().0, None, "{name} {along:?}");
            assert!(is_original(&editor, &path), "{name}");
        }
    }
    println!("{tried} boards");
    assert!(tried > 5);
}

#[test]
fn parts_on_sheets_line_up_and_stay_on_the_grid() {
    let (mut tried, mut on_grid) = (0, 0);
    for path in common::libraries("SchDoc") {
        let name = path.display();
        let (_, mut editor) = common::open(&path);
        let before = editor.pages()[0].clone();
        let all = some(&common::objects(&before, "Part"), 5);
        if all.len() < 3 {
            continue;
        }
        tried += 1;
        let zone = |page: &Page, object: u32| {
            let zone = page.zones.iter().find(|z| z.object == object).unwrap();
            zone.bounds.map(f64::from)
        };
        let pins = |page: &Page, part: u32| -> Vec<[f64; 2]> {
            let members = page.members(part).into_iter();
            let pins = members.filter(|&o| page.objects[o as usize].kind == "Pin");
            pins.map(|o| point(page, o, "Location")).collect()
        };
        for along in [Along::Low, Along::High] {
            let how = Arrangement {
                vertical: Some(along),
                ..Arrangement::default()
            };
            arrange(&mut editor, &all, how);
            let after = editor.pages()[0].clone();
            let side = if along == Along::Low { 1 } else { 3 };
            let old: Vec<_> = all.iter().map(|&o| zone(&before, o)[side]).collect();
            let edge = match along {
                Along::Low => old.iter().copied().fold(f64::MAX, f64::min),
                _ => old.iter().copied().fold(f64::MIN, f64::max),
            };
            for &part in &all {
                let now = zone(&after, part)[side];
                assert!((now - edge).abs() < 0.01, "{name}: {now} not {edge}");
                // Pins that were on the grid still are, exactly, or they couldn't be wired. Some
                // symbols have edges that are off the grid themselves.
                let is_level = |at: f64| (at / 10.0).fract() == 0.0;
                let by = edge - zone(&before, part)[side];
                let whole = (by / 10.0 - (by / 10.0).round()).abs() < 0.001;
                let (old, new) = (pins(&before, part), pins(&after, part));
                assert_eq!(old.len(), new.len(), "{name}");
                for (old, new) in old.iter().zip(&new) {
                    assert_eq!(old[0], new[0], "{name}");
                    let kept = is_level(new[1]) || !is_level(old[1]) || !whole;
                    assert!(kept, "{name}: {old:?} went to {new:?}");
                    on_grid += usize::from(whole && is_level(new[1]));
                }
            }
            editor.undo().unwrap();
            assert_eq!(editor.next_steps().0, None, "{name}");
            assert!(is_original(&editor, &path), "{name}");
        }
    }
    println!("{tried} sheets, {on_grid} pins on the grid");
    assert!(tried > 5 && on_grid > 100);
}

fn add(editor: &mut Editor, kind: ItemKind, points: &[[f64; 2]], fields: &[(&str, Value)]) -> u32 {
    let fields = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone()));
    let item = NewItem {
        kind,
        points: points.to_vec(),
        motions: Vec::new(),
        fields: fields.collect(),
    };
    let edit = Edit::Place { item };
    let placed = editor.apply(0, &edit, &Clipboard::default()).unwrap();
    // Numbers of the others change with each object, so tests name objects by their record.
    let page = editor.pages()[0].clone();
    page.objects[placed.objects[0] as usize].record.unwrap()
}

fn numbers(editor: &Editor, records: &[u32]) -> Vec<u32> {
    let page = editor.pages()[0].clone();
    let find = |r: &u32| page.objects.iter().position(|o| o.record == Some(*r));
    records.iter().map(|r| find(r).unwrap() as u32).collect()
}

/// The same objects on a board and in a footprint.
fn free_objects(name: &str) {
    let mut editor = Editor::create(name.as_ref()).unwrap();
    let wide = [("Layer", Value::Choice(1)), ("Width", Value::Length(20.0))];
    let track = add(
        &mut editor,
        ItemKind::Track,
        &[[100.0, 100.0], [100.0, 300.0]],
        &wide,
    );
    let size = [("Diameter", Value::Length(50.0))];
    let via = add(&mut editor, ItemKind::Via, &[[213.0, 502.0]], &size);
    let fill = add(
        &mut editor,
        ItemKind::Fill,
        &[[400.0, 600.0], [500.0, 640.0]],
        &[("Layer", Value::Choice(1))],
    );
    let records = [track, via, fill];
    let find = |editor: &Editor| numbers(editor, &records);
    let steps = |editor: &mut Editor, how: Arrangement| {
        let objects = find(editor);
        arrange(editor, &objects, how);
        let page = editor.pages()[0].clone();
        let [track, via, fill] = find(editor)[..] else {
            unreachable!()
        };
        [
            point(&page, track, "Start"),
            point(&page, track, "End"),
            point(&page, via, "Location"),
            point(&page, fill, "Corner 1"),
        ]
    };
    // The edge of the track is at 90, half its width from its middle.
    let left = steps(&mut editor, across(Along::Low));
    let expected = [
        [100.0, 100.0],
        [100.0, 300.0],
        [115.0, 502.0],
        [90.0, 600.0],
    ];
    assert_eq!(left, expected, "{name}");
    editor.undo().unwrap();

    let objects = find(&editor);
    let centers = Arrangement {
        reference: Some(objects[1]),
        ..across(Along::Center)
    };
    let expected = [
        [213.0, 100.0],
        [213.0, 300.0],
        [213.0, 502.0],
        [163.0, 600.0],
    ];
    assert_eq!(steps(&mut editor, centers), expected, "{name}");
    editor.undo().unwrap();

    // Two directions are one step too.
    let both = Arrangement {
        horizontal: Some(Along::High),
        vertical: Some(Along::High),
        ..Arrangement::default()
    };
    let expected = [
        [490.0, 430.0],
        [490.0, 630.0],
        [475.0, 615.0],
        [400.0, 600.0],
    ];
    assert_eq!(steps(&mut editor, both), expected, "{name}");
    editor.undo().unwrap();

    let grid = Arrangement {
        grid: Some(25.0),
        ..Arrangement::default()
    };
    let expected = [
        [100.0, 100.0],
        [100.0, 300.0],
        [225.0, 500.0],
        [400.0, 600.0],
    ];
    assert_eq!(steps(&mut editor, grid), expected, "{name}");
    editor.undo().unwrap();

    // Locked objects stay, and the others go to them.
    let lock = Edit::Set {
        objects: vec![find(&editor)[1]],
        record: None,
        key: "Locked".to_owned(),
        value: Value::Flag(true),
    };
    editor.apply(0, &lock, &Clipboard::default()).unwrap();
    let left = steps(&mut editor, across(Along::Low));
    let expected = [
        [100.0, 100.0],
        [100.0, 300.0],
        [213.0, 502.0],
        [90.0, 600.0],
    ];
    assert_eq!(left, expected, "{name}");
}

#[test]
fn free_objects_line_up_by_their_edges() {
    free_objects("New.PcbDoc");
    free_objects("New.PcbLib");
}

#[test]
fn polygons_move_with_their_copper() {
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let layer = [("Layer", Value::Choice(1))];
    let square = [
        [500.0, 500.0],
        [900.0, 500.0],
        [900.0, 900.0],
        [500.0, 900.0],
    ];
    add(&mut editor, ItemKind::PolygonPour, &square, &layer);
    add(
        &mut editor,
        ItemKind::Fill,
        &[[100.0, 100.0], [200.0, 200.0]],
        &layer,
    );
    let page = editor.pages()[0].clone();
    let kinds = |page: &Page, kind| common::objects(page, kind)[0];
    let objects = [kinds(&page, "Region"), kinds(&page, "Fill")];
    arrange(&mut editor, &objects, across(Along::Low));
    let copper = |editor: &Editor| {
        let page = editor.pages()[0].clone();
        span(&page, kinds(&page, "Region"))
    };
    let moved = copper(&editor);
    assert_eq!(moved, [100.0, 500.0]);
    // The polygon itself is there too, so that it is poured in the same place.
    let repour = Edit::Repour { objects: None };
    editor.apply(0, &repour, &Clipboard::default()).unwrap();
    let again = copper(&editor);
    assert!((again[0] - 100.0).abs() < 0.01 && (again[1] - 500.0).abs() < 0.01);
}

#[test]
fn symbols_and_sheets_line_up_by_corners() {
    for name in ["New.SchLib", "New.SchDoc"] {
        let mut editor = Editor::create(name.as_ref()).unwrap();
        let line = add(
            &mut editor,
            ItemKind::Line,
            &[[100.0, 100.0], [200.0, 300.0]],
            &[],
        );
        let area = add(
            &mut editor,
            ItemKind::Rectangle,
            &[[333.0, 400.0], [500.0, 600.0]],
            &[],
        );
        let find = |editor: &Editor| numbers(editor, &[line, area]);
        let start = |editor: &Editor, unit: usize| {
            let object = find(editor)[unit];
            let handles = editor.handles(0, object);
            let left = handles.iter().map(|h| h[0]).fold(f64::MAX, f64::min);
            let bottom = handles.iter().map(|h| h[1]).fold(f64::MAX, f64::min);
            [left, bottom]
        };
        let objects = find(&editor);
        arrange(&mut editor, &objects, across(Along::High));
        let places = [start(&editor, 0), start(&editor, 1)];
        assert_eq!(places, [[400.0, 100.0], [333.0, 400.0]], "{name}");
        editor.undo().unwrap();
        let grid = Arrangement {
            grid: Some(10.0),
            ..Arrangement::default()
        };
        let objects = find(&editor);
        arrange(&mut editor, &objects, grid);
        let places = [start(&editor, 0), start(&editor, 1)];
        assert_eq!(places, [[100.0, 100.0], [330.0, 400.0]], "{name}");
    }
}
