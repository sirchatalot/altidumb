//! Edits remember what they have read and drawn. A page has to look as if the file had been opened again.

mod common;

use engine::{Clipboard, Edit, Editor, ItemKind, Motion, NewItem, Page, Value};

fn is_like_opened(editor: &Editor, what: &str) {
    let opened = Editor::open(editor.path(), editor.to_bytes().unwrap());
    let (now, new) = (&editor.pages()[0], &opened.unwrap().unwrap().pages()[0]);
    assert!(
        now.scene.encode() == new.scene.encode(),
        "{what}: the drawing"
    );
    let objects = |page: &Page| -> Vec<_> {
        let all = page.objects.iter();
        all.map(|o| (o.kind, o.name.clone(), o.net, o.owner, o.record))
            .collect()
    };
    assert!(objects(now) == objects(new), "{what}: the objects");
    assert!(now.nets == new.nets, "{what}: the nets");
    assert!(now.zones == new.zones, "{what}: the zones");
    assert!(now.layers == new.layers, "{what}: the layers");
    assert!(now.planes() == new.planes(), "{what}: the planes");
    assert!(now.polygons() == new.polygons(), "{what}: the polygons");
    let copper = |page: &Page| -> Vec<_> {
        let all = page.copper().iter();
        all.map(|c| (c.object, c.net, c.layers, c.outline.clone()))
            .collect()
    };
    assert!(copper(now) == copper(new), "{what}: the copper");
    let texts =
        |page: &Page| -> Vec<_> { page.check_rules().into_iter().map(|v| v.text).collect() };
    assert!(texts(now) == texts(new), "{what}: the violations");
}

#[test]
fn after_an_edit_a_board_is_as_if_opened_again() {
    let mut edits = 0;
    // One with planes and teardrops, one with many polygons, and one without anything of the kind.
    for name in ["Inverter.PcbDoc", "PCB.PcbDoc", "USB2CAN.PcbDoc"] {
        let paths = common::libraries("PcbDoc");
        let path = paths.iter().find(|p| p.ends_with(name)).unwrap();
        for repour in [false, true] {
            let (_, mut editor) = common::open(path);
            let clipboard = Clipboard::default().repouring(repour);
            let page = editor.pages()[0].clone();
            let find = |kind: &str| {
                let mut all = page.objects.iter();
                let free = |o: &engine::Object| {
                    o.kind == kind && o.record.is_some() && o.owner.is_none() && o.net.is_some()
                };
                all.position(free).map(|at| at as u32)
            };
            let via = find("Via").unwrap();
            let at = page
                .copper()
                .iter()
                .find(|c| c.object == via)
                .unwrap()
                .anchors[0];
            let item = NewItem {
                kind: ItemKind::Track,
                points: vec![at, [at[0] + 40.0, at[1] + 40.0]],
                fields: vec![("Layer".to_owned(), Value::Choice(1))],
                motions: Vec::new(),
            };
            let shift = Edit::Transform {
                objects: vec![via],
                motions: vec![Motion::Move { by: [15.0, 5.0] }],
                side: false,
                keep: false,
            };
            let gone = Edit::Delete { objects: vec![via] };
            let place = Edit::Place { item };
            for (what, edit) in [("place", place), ("move", shift), ("delete", gone)] {
                // Looking at what a change would do leaves nothing behind.
                let _ = editor.preview(0, &edit, &clipboard);
                editor.apply(0, &edit, &clipboard).unwrap();
                is_like_opened(&editor, &format!("{name}, {what}, {repour}"));
                editor.undo().unwrap();
                is_like_opened(&editor, &format!("{name}, {what} taken back, {repour}"));
                edits += 1;
            }
            let wrong = Edit::Set {
                objects: vec![via],
                record: None,
                key: "Nonsense".to_owned(),
                value: Value::Flag(true),
            };
            assert!(editor.apply(0, &wrong, &clipboard).is_err());
            is_like_opened(&editor, name);
        }
    }
    assert_eq!(edits, 18);
}

/// Each kind of object is in lists of its own, and others depend on some of them: pads have the names of their
/// components, polygons and planes the shape of what is around them, and texts say what others are called.
#[test]
fn every_kind_of_object_can_change() {
    let mut kinds = std::collections::BTreeSet::new();
    for name in ["Inverter.PcbDoc", "USB2CAN.PcbDoc"] {
        let paths = common::libraries("PcbDoc");
        let path = paths.iter().find(|p| p.ends_with(name)).unwrap();
        let (_, mut editor) = common::open(path);
        let clipboard = Clipboard::default().repouring(true);
        let page = editor.pages()[0].clone();
        let mut own = std::collections::BTreeSet::new();
        for (at, object) in (0u32..).zip(&page.objects) {
            let is_free = object.record.is_some() && object.owner.is_none();
            let is_poured = page.polygon_of(at).is_some();
            if !is_free || !own.insert((object.kind, is_poured)) {
                continue;
            }
            let shift = Edit::Transform {
                objects: vec![at],
                motions: vec![Motion::Move { by: [25.0, -10.0] }],
                side: false,
                keep: false,
            };
            let gone = Edit::Delete { objects: vec![at] };
            for (what, edit) in [("move", shift), ("delete", gone)] {
                let what = format!("{name}, {what} a {}, {is_poured}", object.kind);
                if editor.apply(0, &edit, &clipboard).is_err() {
                    continue;
                }
                is_like_opened(&editor, &what);
                editor.undo().unwrap();
                is_like_opened(&editor, &format!("{what} taken back"));
                kinds.insert((object.kind, is_poured));
            }
        }
        // Without going back in between, so that each edit builds on what the last one kept.
        let find = |editor: &Editor, kind: &str| {
            let page = editor.pages()[0].clone();
            let mut all = page.objects.iter();
            let found = all.position(|o| o.kind == kind && o.record.is_some());
            found.map(|at| at as u32)
        };
        for kind in ["Designator", "Component", "Via", "Track", "Component"] {
            let Some(object) = find(&editor, kind) else {
                continue;
            };
            let edit = match kind {
                "Designator" => Edit::Set {
                    objects: vec![object],
                    record: None,
                    key: "Text".to_owned(),
                    value: Value::Text("X99".to_owned()),
                },
                _ => Edit::Delete {
                    objects: vec![object],
                },
            };
            editor.apply(0, &edit, &clipboard).unwrap();
            is_like_opened(&editor, &format!("{name}, then {kind}"));
        }
    }
    let found: Vec<_> = kinds.into_iter().collect();
    let expected = [
        ("Arc", false),
        ("Component", false),
        ("Fill", false),
        ("Region", false),
        ("Region", true),
        ("Room", false),
        ("Text", false),
        ("Track", false),
        ("Via", false),
    ];
    assert_eq!(found, expected);
}
