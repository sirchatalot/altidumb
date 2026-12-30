//! Edits remember what they have read and drawn. A page has to look as if the file had been opened again.

mod common;

use engine::{
    BorderChange, Clipboard, Edit, Editor, ItemKind, Motion, NewItem, OutlineTracks, Page, Value,
};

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

/// Puts a drawing together from an older one and what changed, as the canvas does. Returns how many bytes that took.
fn is_like_updated(older: &Page, now: &Page, what: &str) -> usize {
    let changes = now.scene.encode_since(&older.scene);
    let numbers = |bytes: &[u8]| -> Vec<u32> {
        let words = bytes.as_chunks().0.iter();
        words.map(|w| u32::from_le_bytes(*w)).collect()
    };
    let mut words = numbers(&changes).into_iter();
    let mut word = || words.next().unwrap();
    const SIZE: usize = scene::Shape::SIZE / 4;
    let mut all = vec![word()];
    for _ in 0..all[0] {
        let (id, index, count, stretches) = (word(), word(), word(), word());
        all.extend([id, count]);
        let before = older.scene.layers.get(index as usize).map(|layer| {
            let mut only = scene::Scene::default();
            only.layers.push(layer.clone());
            numbers(&only.encode()[12..])
        });
        let stretches: Vec<_> = (0..stretches).map(|_| [word(), word(), word()]).collect();
        for [from, count, shift] in stretches {
            for i in 0..count as usize {
                if from == u32::MAX {
                    all.extend((0..SIZE).map(|_| word()));
                    continue;
                }
                let start = (from as usize + i) * SIZE;
                all.extend_from_slice(&before.as_ref().unwrap()[start..start + SIZE]);
                let object = all.last_mut().unwrap();
                *object = object.wrapping_add(shift);
            }
        }
    }
    assert_eq!(word(), 1, "{what}: the pictures are the same");
    assert!(words.next().is_none(), "{what}: nothing is left over");
    all.push(0);
    let all: Vec<u8> = all.into_iter().flat_map(u32::to_le_bytes).collect();
    assert!(all == now.scene.encode(), "{what}: the updated drawing");
    changes.len()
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
                let after = editor.pages()[0].clone();
                let sent = is_like_updated(&page, &after, what);
                let whole = after.scene.encode().len();
                // Pouring again makes the copper anew.
                assert!(
                    repour || sent < whole / 20,
                    "{name}, {what}: {sent} of {whole}"
                );
                editor.undo().unwrap();
                is_like_opened(&editor, &format!("{name}, {what} taken back, {repour}"));
                is_like_updated(&after, &editor.pages()[0], what);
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

/// The shape of a board reaches everything: planes, teardrops, what is outside, and copies of the outline.
#[test]
fn a_board_with_another_shape_is_as_if_opened_again() {
    let mut edits = 0;
    let flexible = "PiMX8MP_BRIDGE_FPC_r0.1.PcbDoc";
    for name in ["Inverter.PcbDoc", "USB2CAN.PcbDoc", "PCB.PcbDoc", flexible] {
        let mut paths = common::libraries("PcbDoc");
        paths.extend(common::files_in("more/pi-mx8", "PcbDoc"));
        let path = paths.iter().find(|p| p.ends_with(name)).unwrap();
        let (_, mut editor) = common::open(path);
        let clipboard = Clipboard::default().repouring(true);
        let corner = editor.border().unwrap()[0];
        let page = editor.pages()[0].clone();
        let find = |kind: &str| page.objects.iter().position(|o| o.kind == kind);
        let turn = Motion::Turn {
            quarters: 1,
            around: corner,
        };
        let how = OutlineTracks {
            layer: 1,
            width: 10.0,
            cutouts: true,
            outside: true,
            replace: true,
        };
        let cut = BorderChange::Cut {
            handle: 0,
            to: corner,
            size: 20.0,
            round: true,
        };
        let mut all = vec![
            (
                "move",
                Edit::MoveBoard {
                    motions: vec![turn],
                },
            ),
            ("trace", Edit::TraceShape { how }),
            (
                "cut",
                Edit::Border {
                    change: cut.clone(),
                },
            ),
        ];
        let mut objects = 0..page.objects.len() as u32;
        if let Some(object) = objects.find(|o| page.polygon_of(*o).is_some()) {
            let change = cut;
            all.push(("cut a polygon", Edit::Outline { object, change }));
        }
        if let Some(body) = find("3D Body") {
            let objects = vec![body as u32];
            let points = Vec::new();
            all.push((
                "take the shape of a body",
                Edit::BoardShape { objects, points },
            ));
        }
        for (what, edit) in all {
            let _ = editor.preview(0, &edit, &clipboard);
            let what = format!("{name}, {what}");
            if let Err(why) = editor.apply(0, &edit, &clipboard) {
                assert!(
                    what.contains("cut") || what.contains("body"),
                    "{what}: {why}"
                );
                println!("{what}: {why}");
                continue;
            }
            is_like_opened(&editor, &what);
            let after = editor.pages()[0].clone();
            is_like_updated(&page, &after, &what);
            editor.undo().unwrap();
            is_like_opened(&editor, &format!("{what} taken back"));
            edits += 1;
        }
    }
    println!("{edits} edits");
    assert!(edits >= 15);
}
