//! Copying and placing components on boards, and turning them by any angle.

mod common;

use std::collections::BTreeMap;

use engine::copper::{Copper, gap};
use engine::{
    Clipboard, Edit, Editor, FootprintLibraries, Motion, Page, PasteOptions, Section, Value,
};

type At = [f64; 2];

fn boards() -> Vec<std::path::PathBuf> {
    let all = common::libraries("PcbDoc").into_iter();
    all.filter(|p| !p.to_string_lossy().contains("Blank"))
        .collect()
}

fn components(page: &Page) -> Vec<u32> {
    common::objects(page, "Component")
}

fn row(sections: &[Section], name: &str) -> Option<Value> {
    let mut rows = sections.iter().flat_map(|s| &s.rows);
    rows.find(|r| r.name == name).map(|r| r.value.clone())
}

/// The copper of a component with the net of each piece, in the order of the file.
fn copper(page: &Page, component: u32) -> Vec<(Copper, Option<String>)> {
    let own = page.members(component);
    let pieces = page.copper().iter().cloned();
    let pieces = pieces.filter(|c| own.contains(&c.object));
    let net = |c: &Copper| c.net.map(|n| page.nets[n as usize].name.clone());
    pieces.map(|c| (c.clone(), net(&c))).collect()
}

/// The largest distance between points that should be the same.
fn furthest(old: &[Copper], new: &[Copper], to: impl Fn(At) -> At) -> f64 {
    assert_eq!(old.len(), new.len());
    let pairs = old.iter().zip(new);
    let away = pairs.flat_map(|(a, b)| {
        assert_eq!(a.outline.points.len(), b.outline.points.len());
        assert!((a.outline.radius - b.outline.radius).abs() < 1e-6);
        let points = a.outline.points.iter().zip(&b.outline.points);
        points.map(|(p, q)| gap(to(*p), *q)).collect::<Vec<_>>()
    });
    away.fold(0.0, f64::max)
}

fn extended(editor: &Editor) -> usize {
    let package = altium_io::Package::open(editor.to_bytes().unwrap()).unwrap();
    let list = package.records("/ExtendedPrimitiveInformation/Data");
    list.map_or(0, |r| r.items.len())
}

#[test]
fn copies_are_like_the_originals() {
    let (mut copied, mut with_settings) = (0, 0);
    for path in boards() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (bytes, mut editor) = common::open(&path);
        let original = common::streams(bytes);
        let page = editor.pages()[0].clone();
        let all = components(&page);
        for &component in all.iter().step_by((all.len() / 4).max(1)) {
            let clipboard = editor.copy(0, &[component]).unwrap();
            let by = [3000.0, -1234.5];
            let edit = Edit::Paste {
                motions: vec![Motion::Move { by }],
                reset_designators: false,
            };
            let settings = extended(&editor);
            let outcome = editor.apply(0, &edit, &clipboard).unwrap();
            let after = editor.pages()[0].clone();
            let [new] = outcome.objects[..] else {
                panic!("{name}: {outcome:?}");
            };
            assert_eq!(components(&after).len(), all.len() + 1, "{name}");
            let (was, is) = (
                &page.objects[component as usize].name,
                &after.objects[new as usize].name,
            );
            let same = all
                .iter()
                .filter(|c| page.objects[**c as usize].name == *is);
            assert_eq!(same.count(), 0, "{name}: {was} was copied as {is}");
            assert_eq!(
                page.members(component).len(),
                after.members(new).len(),
                "{name}: {was}"
            );
            let (old, new_copper) = (copper(&page, component), copper(&after, new));
            let nets =
                |c: &[(Copper, Option<String>)]| c.iter().map(|c| c.1.clone()).collect::<Vec<_>>();
            assert_eq!(nets(&old), nets(&new_copper), "{name}: {was}");
            let only = |c: Vec<(Copper, _)>| c.into_iter().map(|c| c.0).collect::<Vec<_>>();
            let away = furthest(&only(old), &only(new_copper), |p| {
                [p[0] + by[0], p[1] + by[1]]
            });
            assert!(away < 0.001, "{name}: {was} is {away} off");
            for field in ["Rotation", "Layer", "Footprint", "Description"] {
                assert_eq!(
                    row(&page.properties(component), field),
                    row(&after.properties(new), field),
                    "{name}: {was}"
                );
            }
            // Opening it again finds the same.
            let again = Editor::open(&path, editor.to_bytes().unwrap())
                .unwrap()
                .unwrap();
            assert_eq!(
                again.pages()[0].objects.len(),
                after.objects.len(),
                "{name}"
            );
            with_settings += usize::from(extended(&editor) > settings);
            copied += 1;
            editor.undo().unwrap();
            let now = common::streams(editor.to_bytes().unwrap());
            assert!(now == original, "{name}: undo left something behind");
        }
    }
    println!("{copied} components copied, {with_settings} with settings of their pads");
    assert!(copied > 50 && with_settings > 0);
}

#[test]
fn what_is_cut_and_pasted_is_as_before() {
    let mut linked = 0;
    for path in boards() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (_, mut editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let Some(&component) = components(&page).get(1) else {
            continue;
        };
        let sections = page.properties(component);
        let label = page.objects[component as usize].name.clone();
        let source = |editor: &Editor| {
            let package = altium_io::Package::open(editor.to_bytes().unwrap()).unwrap();
            let records = package.records("/Components6/Data").unwrap().items;
            let fields = records.iter().filter_map(|r| r.params());
            let mut ids: Vec<_> = fields
                .map(|f| [f.get("SOURCEUNIQUEID"), f.get("SOURCEDESIGNATOR")])
                .collect();
            ids.sort();
            ids
        };
        let before = source(&editor);
        let clipboard = editor.copy(0, &[component]).unwrap();
        let cut = Edit::Delete {
            objects: vec![component],
        };
        editor.apply(0, &cut, &clipboard).unwrap();
        let paste = Edit::Paste {
            motions: Vec::new(),
            reset_designators: false,
        };
        let new = editor.apply(0, &paste, &clipboard).unwrap().objects[0];
        let after = editor.pages()[0].clone();
        assert_eq!(after.objects[new as usize].name, label, "{name}");
        assert_eq!(after.properties(new), sections, "{name}");
        assert_eq!(source(&editor), before, "{name}: {label}");
        linked += usize::from(before.iter().any(|b| b[0].is_some()));
        // A second one can't stand for the same part.
        let second = editor.apply(0, &paste, &clipboard).unwrap().objects[0];
        let after = editor.pages()[0].clone();
        assert_ne!(after.objects[second as usize].name, label, "{name}");
        let mut counts = BTreeMap::new();
        for [id, _] in source(&editor) {
            *counts.entry(id).or_insert(0) += 1;
        }
        let mut old = BTreeMap::new();
        for [id, _] in before {
            *old.entry(id).or_insert(0) += 1;
        }
        counts.remove(&None);
        old.remove(&None);
        assert_eq!(counts, old, "{name}: {label}");
    }
    println!("{linked} boards know their schematic");
    assert!(linked > 5);
}

#[test]
fn paste_special_does_what_is_chosen() {
    let path = boards().into_iter().find(|p| p.ends_with("USB2CAN.PcbDoc"));
    let (_, mut editor) = common::open(&path.unwrap());
    let page = editor.pages()[0].clone();
    let is_netted = |c: &&u32| copper(&page, **c).iter().any(|p| p.1.is_some());
    let component = *components(&page).iter().find(is_netted).unwrap();
    let label = page.objects[component as usize].name.clone();
    let track = common::objects(&page, "Track").into_iter().find(|t| {
        let track = &page.objects[*t as usize];
        track.net.is_some() && row(&page.properties(*t), "Layer") == Some(Value::Choice(1))
    });
    // A class that it is in.
    let mut classes = editor.classes().unwrap();
    classes.push(engine::ObjectClass {
        position: None,
        kind: 1,
        name: "Mine".to_owned(),
        members: vec![label.clone()],
        is_system: false,
    });
    let edit = Edit::Classes { classes };
    editor.apply(0, &edit, &Clipboard::default()).unwrap();
    let page = editor.pages()[0].clone();
    let clipboard = editor.copy(0, &[component, track.unwrap()]).unwrap();
    let how = PasteOptions {
        layer: Some(32),
        keep_nets: false,
        same_designators: true,
        join_classes: false,
    };
    let mut paste = |how: PasteOptions| {
        let edit = Edit::PasteSpecial {
            motions: Vec::new(),
            how,
        };
        let objects = editor.apply(0, &edit, &clipboard).unwrap().objects;
        let page = editor.pages()[0].clone();
        let own = |kind: &str| {
            let found = objects
                .iter()
                .find(|o| page.objects[**o as usize].kind == kind);
            *found.unwrap()
        };
        let mine = editor.classes().unwrap();
        let mine = mine.into_iter().find(|c| c.name == "Mine").unwrap();
        (own("Component"), own("Track"), page, mine.members)
    };
    let (new, track, after, members) = paste(how.clone());
    assert_eq!(after.objects[new as usize].name, label);
    assert!(copper(&after, new).iter().all(|c| c.1.is_none()));
    assert_eq!(after.objects[track as usize].net, None);
    assert_eq!(
        row(&after.properties(track), "Layer"),
        Some(Value::Choice(32))
    );
    // The layer is for what is in no component.
    let side = |page: &Page, c| row(&page.properties(c), "Layer");
    assert_eq!(side(&after, new), side(&page, component));
    assert_eq!(members, std::slice::from_ref(&label));
    let how = PasteOptions {
        join_classes: true,
        ..PasteOptions::default()
    };
    let (new, track, after, members) = paste(how);
    let name = after.objects[new as usize].name.clone();
    assert_ne!(name, label);
    assert_eq!(members, [label, name]);
    assert!(after.objects[track as usize].net.is_some());
}

/// Where a point goes, worked out in another way than the engine does.
fn rotated(at: At, degrees: f64, around: At) -> At {
    let (dx, dy) = (at[0] - around[0], at[1] - around[1]);
    let angle = dy.atan2(dx) + degrees.to_radians();
    let length = dx.hypot(dy);
    [
        around[0] + length * angle.cos(),
        around[1] + length * angle.sin(),
    ]
}

#[test]
fn everything_turns_by_any_angle() {
    let (mut turned, mut worst) = (0, 0.0f64);
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for path in boards() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (bytes, mut editor) = common::open(&path);
        let original = common::streams(bytes);
        let page = editor.pages()[0].clone();
        let all = components(&page);
        let mut wanted: Vec<u32> = all
            .iter()
            .step_by((all.len() / 3).max(1))
            .copied()
            .collect();
        for kind in ["Track", "Arc", "Via", "Fill", "Region", "Text", "Pad"] {
            let free = common::objects(&page, kind).into_iter();
            let mut free = free.filter(|o| {
                let object = &page.objects[*o as usize];
                object.owner.is_none() && object.record.is_some()
            });
            wanted.extend(free.next());
        }
        for object in wanted {
            let around = [2000.0, 1500.0];
            let turn = |degrees: f64| Edit::Transform {
                objects: vec![object],
                motions: vec![Motion::Rotate { degrees, around }],
                keep: false,
                side: false,
            };
            let own = |page: &Page| {
                let own = page.members(object);
                let all = page.copper().iter().cloned();
                all.filter(|c| own.contains(&c.object)).collect::<Vec<_>>()
            };
            let before = own(&page);
            editor.apply(0, &turn(33.7), &Clipboard::default()).unwrap();
            let after = own(&editor.pages()[0]);
            let kind = page.objects[object as usize].kind;
            // Poured copper goes with its polygon, and is poured again.
            if before.len() == after.len() && kind != "Region" {
                let away = furthest(&before, &after, |p| rotated(p, 33.7, around));
                assert!(away < 0.01, "{name}: {kind} {object} is {away} off");
                worst = worst.max(away);
                *kinds.entry(kind).or_default() += 1;
            }
            // Three turns that make a quarter are the same as a quarter.
            editor.undo().unwrap();
            if kind == "Component" {
                for degrees in [33.7, 50.0, 6.3] {
                    editor
                        .apply(0, &turn(degrees), &Clipboard::default())
                        .unwrap();
                }
                let three = own(&editor.pages()[0]);
                (0..3).for_each(|_| drop(editor.undo().unwrap()));
                let quarter = Edit::Transform {
                    objects: vec![object],
                    motions: vec![Motion::Turn {
                        quarters: 1,
                        around,
                    }],
                    keep: false,
                    side: false,
                };
                editor.apply(0, &quarter, &Clipboard::default()).unwrap();
                let once = own(&editor.pages()[0]);
                let away = furthest(&once, &three, |p| p);
                assert!(away < 0.01, "{name}: {away}");
                editor.undo().unwrap();
            }
            let now = common::streams(editor.to_bytes().unwrap());
            assert!(now == original, "{name}: undo left something behind");
            turned += 1;
        }
    }
    println!("{turned} objects turned, {worst} mil off at most, {kinds:?}");
    assert!(turned > 100 && kinds.len() >= 4 && kinds["Component"] > 30);
}

#[test]
fn a_component_can_be_placed_by_hand() {
    let mut placed = 0;
    for path in common::libraries("PcbLib") {
        let library = engine::Document::open(&path).unwrap();
        let Some(page) = library.pages.first() else {
            continue;
        };
        let mut libraries = FootprintLibraries::new([path.clone()]);
        let Some(footprint) = libraries.find(&page.name, "") else {
            continue;
        };
        let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
        let clipboard = Clipboard::default().with_footprint(footprint);
        let place = |board: &mut Editor, side| {
            let edit = Edit::PlaceComponent {
                designator: "U7".to_owned(),
                comment: "Thing".to_owned(),
                motions: vec![Motion::Move {
                    by: [1500.0, 1200.0],
                }],
                side,
            };
            board.apply(0, &edit, &clipboard).unwrap().objects[0]
        };
        let new = place(&mut board, false);
        let after = board.pages()[0].clone();
        assert_eq!(after.objects[new as usize].name, "U7");
        let sections = after.properties(new);
        assert_eq!(
            row(&sections, "(X/Y)"),
            Some(Value::Point([1500.0, 1200.0]))
        );
        let count = |page: &Page| page.objects.iter().filter(|o| o.kind == "Pad").count();
        assert_eq!(count(&after), count(page), "{}", path.display());
        let layer = |page: &Page, o| row(&page.properties(o), "Layer");
        let other = place(&mut board, true);
        let after = board.pages()[0].clone();
        assert_ne!(layer(&after, new), layer(&after, other));
        placed += 1;
    }
    println!("{placed} placed");
    assert!(placed > 5);
}
