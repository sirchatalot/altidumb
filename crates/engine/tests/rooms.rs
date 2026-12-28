//! Rooms and classes of objects: those in real boards, moving and changing them, and new ones.

mod common;

use std::collections::BTreeSet;

use altium_io::{Package, Params, Record};
use engine::{Clipboard, Edit, Editor, Motion, ObjectClass, Page, Value};

fn apply(editor: &mut Editor, edit: Edit) -> engine::Result<engine::Outcome> {
    editor.apply(0, &edit, &Clipboard::default())
}

fn records(editor: &Editor, storage: &str) -> Vec<Record> {
    let package = Package::open(editor.to_bytes().unwrap()).unwrap();
    let records = package.records(&format!("/{storage}/Data"));
    records.map(|r| r.items).unwrap_or_default()
}

fn place(page: &Page, object: u32) -> [f64; 2] {
    let sections = page.properties(object);
    let row = sections
        .iter()
        .flat_map(|s| &s.rows)
        .find(|r| r.name == "(X/Y)");
    match row.map(|r| &r.value) {
        Some(Value::Point(at)) => *at,
        other => panic!("{other:?}"),
    }
}

/// The names of fields, without those of outlines and members, of which there can be any number.
fn keys(record: &Record) -> Vec<String> {
    let fields = record.params().unwrap();
    let keys = fields
        .keys()
        .filter(|k| !k.ends_with(|c: char| c.is_ascii_digit()));
    keys.collect()
}

#[test]
fn rooms_take_their_components_along() {
    let (mut rooms, mut moved) = (0, 0);
    for path in common::libraries("PcbDoc") {
        let name = path.display();
        let (bytes, mut editor) = common::open(&path);
        let original = common::streams(bytes);
        let page = editor.pages()[0].clone();
        for room in common::objects(&page, "Room") {
            rooms += 1;
            let own = page.components_of_room(room);
            let is_component = |o: &u32| page.objects[*o as usize].kind == "Component";
            assert!(own.iter().all(is_component), "{name}");
            let edit = Edit::Transform {
                objects: vec![room],
                motions: vec![Motion::Move { by: [100.0, -50.0] }],
                keep: false,
                side: false,
            };
            apply(&mut editor, edit).unwrap();
            let after = editor.pages()[0].clone();
            for component in common::objects(&page, "Component") {
                let (old, new) = (place(&page, component), place(&after, component));
                let by = [new[0] - old[0], new[1] - old[1]];
                let wanted = match own.contains(&component) {
                    true => [100.0, -50.0],
                    false => [0.0; 2],
                };
                let is_right = by.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.001);
                assert!(is_right, "{name}: {by:?} instead of {wanted:?}");
            }
            moved += own.len();
            let (old, new) = (
                editor.handles(0, room),
                common::bounds(&after)[room as usize],
            );
            let left = old.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
            assert!(
                (f64::from(new.unwrap()[0]) + 1.0 - left).abs() < 0.1,
                "{name}"
            );
            editor.undo().unwrap();
            assert_eq!(
                common::streams(editor.to_bytes().unwrap()),
                original,
                "{name}"
            );
        }
    }
    println!("{rooms} rooms, {moved} components moved");
    assert!(rooms == 30 && moved > 500);
}

#[test]
fn new_rooms_are_like_altiums() {
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (bytes, mut editor) = common::open(path);
    let page = editor.pages()[0].clone();
    let components: Vec<u32> = common::objects(&page, "Component")
        .into_iter()
        .take(4)
        .collect();
    let names = components
        .iter()
        .map(|c| page.objects[*c as usize].name.clone());
    let names: BTreeSet<_> = names.collect();
    let points = vec![[0.0, 0.0], [500.0, 0.0], [500.0, 300.0], [0.0, 300.0]];
    let edit = Edit::Room {
        points,
        objects: components.clone(),
    };
    let made = apply(&mut editor, edit).unwrap();
    let page = editor.pages()[0].clone();
    let [room] = made.objects[..] else {
        panic!("{made:?}");
    };
    assert_eq!(page.objects[room as usize].kind, "Room");
    let own = page.components_of_room(room).into_iter();
    let own: BTreeSet<_> = own.map(|c| page.objects[c as usize].name.clone()).collect();
    assert_eq!(own, names);
    common::check_lists(&common::streams(editor.to_bytes().unwrap())).unwrap();

    let rules = records(&editor, "Rules6");
    let is_room =
        |r: &&Record| r.params().unwrap().get("RULEKIND").as_deref() == Some("RoomDefinition");
    let found: Vec<_> = rules.iter().filter(is_room).collect();
    assert_eq!(found.len(), 2);
    assert_eq!(keys(found[0]), keys(found[1]));
    assert_eq!(found[0].head, found[1].head);
    let classes = records(&editor, "Classes6");
    let like = |r: &&Record| {
        let fields = r.params().unwrap();
        fields.get("KIND").as_deref() == Some("1")
            && fields.get("SUPERCLASS").as_deref() == Some("FALSE")
    };
    let theirs = classes.iter().find(like).unwrap();
    assert_eq!(keys(classes.last().unwrap()), keys(theirs));

    // Its fields can be changed, and it can be taken away again.
    let set = |key: &str, value: Value| Edit::Set {
        objects: vec![room],
        record: None,
        key: key.to_owned(),
        value,
    };
    apply(
        &mut editor,
        set("RoomName", Value::Text("Supply".to_owned())),
    )
    .unwrap();
    apply(&mut editor, set("Layer", Value::Choice(32))).unwrap();
    apply(&mut editor, set("Locked", Value::Flag(true))).unwrap();
    assert!(
        apply(
            &mut editor,
            set("RoomName", Value::Text("usb2any".to_owned()))
        )
        .is_err()
    );
    let page = editor.pages()[0].clone();
    assert_eq!(page.objects[room as usize].name, "Supply");
    assert_eq!(page.locked(&[room]), [room]);
    let before = records(&editor, "Rules6").len();
    apply(
        &mut editor,
        Edit::Delete {
            objects: vec![room],
        },
    )
    .unwrap();
    assert_eq!(records(&editor, "Rules6").len(), before - 1);
    common::check_lists(&common::streams(editor.to_bytes().unwrap())).unwrap();
    while editor.undo().is_ok_and(|undone| undone.is_some()) {}
    assert_eq!(
        common::streams(editor.to_bytes().unwrap()),
        common::streams(bytes)
    );
}

#[test]
fn classes_change_only_what_they_should() {
    let (mut renamed, mut added) = (0, 0);
    for path in common::libraries("PcbDoc") {
        let name = path.display();
        let (bytes, mut editor) = common::open(&path);
        let original = common::streams(bytes);
        let classes = editor.classes().unwrap();
        apply(
            &mut editor,
            Edit::Classes {
                classes: classes.clone(),
            },
        )
        .unwrap();
        assert_eq!(
            common::streams(editor.to_bytes().unwrap()),
            original,
            "{name}"
        );

        // The rules that are about a class still are when it has another name.
        let used = classes.iter().find(|c| {
            let scopes = records(&editor, "Rules6");
            let function = ["InNetClass", "InComponentClass"].get(c.kind as usize);
            let is_about = |r: &Record| {
                let scope = r.params().and_then(|p: Params| p.get("SCOPE1EXPRESSION"));
                scope == function.map(|f| format!("{f}('{}')", c.name))
            };
            !c.is_system && scopes.iter().any(is_about)
        });
        if let Some(used) = used {
            let mut new = classes.clone();
            let at = new.iter().position(|c| c == used).unwrap();
            new[at].name = "Another name".to_owned();
            apply(&mut editor, Edit::Classes { classes: new }).unwrap();
            let rules = editor.rules().unwrap();
            let now = rules
                .iter()
                .filter(|r| r.scopes[0].contains("Class('Another name')"));
            assert!(now.count() > 0, "{name}: {}", used.name);
            let old = format!("('{}')", used.name);
            let function = if used.kind == 0 {
                "InNetClass"
            } else {
                "InComponentClass"
            };
            let left = rules
                .iter()
                .filter(|r| r.scopes[0].contains(&format!("{function}{old}")));
            assert_eq!(left.count(), 0, "{name}");
            editor.undo().unwrap();
            assert_eq!(
                common::streams(editor.to_bytes().unwrap()),
                original,
                "{name}"
            );
            renamed += 1;
        }

        if classes.is_empty() {
            continue;
        }
        let page = editor.pages()[0].clone();
        let nets: Vec<String> = page.nets.iter().take(3).map(|n| n.name.clone()).collect();
        let mut new = classes.clone();
        new.push(ObjectClass {
            position: None,
            kind: 0,
            name: "Made here".to_owned(),
            members: nets.clone(),
            is_system: false,
        });
        apply(&mut editor, Edit::Classes { classes: new }).unwrap();
        let found = editor.pages()[0]
            .matching("InNetClass('Made here')")
            .unwrap();
        let on = |o: &u32| {
            page.net_name(*o)
                .is_some_and(|n| nets.iter().any(|m| m == n))
        };
        assert!(found.iter().all(on), "{name}");
        // Members come and go, and the class goes with everything else as it was.
        let mut new = editor.classes().unwrap();
        let own = new.last_mut().unwrap();
        assert_eq!((own.name.as_str(), &own.members), ("Made here", &nets));
        own.members.truncate(1);
        apply(&mut editor, Edit::Classes { classes: new }).unwrap();
        let mut new = editor.classes().unwrap();
        assert_eq!(new.pop().unwrap().members.len(), nets.len().min(1));
        // Two classes of a kind can't have the same name.
        let mut twice = editor.classes().unwrap();
        let copy = ObjectClass {
            position: None,
            ..twice.last().unwrap().clone()
        };
        twice.push(copy);
        assert!(apply(&mut editor, Edit::Classes { classes: twice }).is_err());
        apply(&mut editor, Edit::Classes { classes: new }).unwrap();
        assert_eq!(
            common::streams(editor.to_bytes().unwrap()),
            original,
            "{name}"
        );
        added += 1;
    }
    println!("{renamed} renamed, {added} added");
    assert!(renamed >= 7 && added > 15);
}
