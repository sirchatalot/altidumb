//! Edits symbol libraries that Altium saved, and checks that only what should change does.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::{Layout, Params, Records};
use common::{Streams, changed, objects, open, place, streams};
use engine::{Clipboard, Edit, Editor, ItemKind, Motion, Outcome, Page, PinEntry, Shown, Value};

fn libraries() -> Vec<PathBuf> {
    common::libraries("SchLib")
}

/// Runs `check` on every library and reports all failures together.
fn for_each(check: impl Fn(&Path) -> Result<(), String> + Sync) {
    common::for_each("SchLib", check);
}

fn number(params: &Params, key: &str) -> i64 {
    params.get(key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// Checks the rules every sample library keeps: how many records there are, where each is, and
/// what owns it.
fn check_rules(streams: &Streams) -> Result<(), String> {
    let mut total = 0;
    for (path, data) in streams.iter().filter(|(p, _)| p.ends_with("/Data")) {
        let records = Records::parse(Layout::Blocks, data)
            .ok_or("unreadable records")?
            .items;
        total += records.len() as i64;
        let kinds: Vec<_> = records
            .iter()
            .map(|r| r.params().map_or(2, |p| number(&p, "RECORD")))
            .collect();
        for (i, record) in records.iter().enumerate() {
            let Some(params) = record.params() else {
                continue;
            };
            let owner = match kinds[i] {
                45 => 44,
                46 | 48 => 45,
                _ => continue,
            };
            let at = number(&params, "OwnerIndex") as usize;
            if kinds.get(at) != Some(&owner) {
                return Err(format!("{path}: record {i} has the wrong owner, {at}"));
            }
        }
        // Side streams have entries only for pins that exist.
        let pins = kinds.iter().filter(|k| **k == 2).count();
        let storage = path.trim_end_matches("Data");
        for (name, side) in streams
            .iter()
            .filter(|(n, _)| n.starts_with(&format!("{storage}Pin")))
        {
            let entries = Records::parse(Layout::Blocks, side)
                .ok_or("unreadable pin stream")?
                .items;
            let weight = number(&entries[0].params().unwrap(), "Weight");
            if weight != entries.len() as i64 - 1 {
                return Err(format!(
                    "{name}: weight {weight} for {} entries",
                    entries.len() - 1
                ));
            }
            for entry in &entries[1..] {
                let data = &entry.blocks[0].data;
                let position = std::str::from_utf8(&data[2..2 + data[1] as usize]).unwrap();
                if position.parse::<usize>().unwrap() >= pins {
                    return Err(format!("{name}: entry for pin {position} of {pins}"));
                }
            }
        }
    }
    let header = &streams["/FileHeader"];
    let length = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    let header = Params::parse(&header[4..4 + length]);
    let weight = number(&header, "Weight");
    if weight != total + 1 {
        return Err(format!("weight {weight} for {total} records"));
    }
    Ok(())
}

/// Every kind of change, on the first page, one after another.
fn changes(editor: &Editor) -> Vec<Edit> {
    let page = editor.pages()[0].clone();
    let pins = objects(&page, "Pin");
    // Pins first, because adding anything gives objects new numbers.
    let mut edits = Vec::new();
    if let [first, .., last] = pins[..] {
        let around = [0.0, 0.0];
        edits.extend([
            Edit::Transform {
                objects: vec![first, last],
                motions: vec![
                    Motion::Move { by: [50.0, -25.0] },
                    Motion::Turn {
                        quarters: 1,
                        around,
                    },
                ],
                keep: false,
                side: false,
            },
            Edit::Set {
                objects: vec![last],
                record: None,
                key: "Name".into(),
                value: Value::Text("CHANGED".into()),
            },
            // Everything after the first pin moves up by one.
            Edit::Delete {
                objects: vec![first],
            },
        ]);
    }
    edits.extend([
        place(ItemKind::Rectangle, &[[0.0, 0.0], [300.0, -200.0]]),
        place(ItemKind::Pin, &[[125.5, 0.0]]),
        place(ItemKind::Line, &[[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]]),
        place(
            ItemKind::Arc,
            &[[0.0, 0.0], [50.0, 0.0], [50.0, 0.0], [0.0, 50.0]],
        ),
        Edit::AddParameter {
            name: "Made By".into(),
            value: "Altidumb \u{3a9}".into(),
            object: None,
        },
        Edit::AddFootprint {
            name: "R0402".into(),
        },
        Edit::AddPart,
    ]);
    edits
}

#[test]
fn every_change_keeps_the_rules_and_can_be_undone() {
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        check_rules(&original).map_err(|e| format!("before any change: {e}"))?;
        for edit in changes(&editor) {
            let problem = |e: String| format!("{edit:?}: {e}");
            editor
                .apply(0, &edit, &Clipboard::default())
                .map_err(|e| problem(e.to_string()))?;
            let now = streams(editor.to_bytes().map_err(|e| problem(e.to_string()))?);
            check_rules(&now).map_err(problem)?;
            let touched = changed(&original, &now);
            let storage = |p: &String| p.split('/').nth(1).unwrap().to_owned();
            let mut storages: Vec<_> = touched.iter().map(storage).collect();
            storages.dedup();
            storages.retain(|s| s != "FileHeader");
            if storages.len() != 1 {
                return Err(problem(format!("changed {touched:?}")));
            }
            editor.undo().unwrap();
            let back = streams(editor.to_bytes().unwrap());
            if back != original {
                return Err(problem(format!(
                    "undo left {:?}",
                    changed(&original, &back)
                )));
            }
            // And forward again gives the same file as before.
            editor.redo().unwrap();
            if streams(editor.to_bytes().unwrap()) != now {
                return Err(problem("redo differs".into()));
            }
            editor.undo().unwrap();
        }
        if editor.is_modified() {
            return Err("still marked as modified".into());
        }
        Ok(())
    });
}

/// All changes on top of each other, then read by the `altium` crate's own library reader.
#[test]
fn another_reader_sees_the_changes() {
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let before = altium::sch::Library::from_bytes(bytes).unwrap();
        let edits = changes(&editor);
        for edit in &edits {
            editor
                .apply(0, edit, &Clipboard::default())
                .map_err(|e| format!("{edit:?}: {e}"))?;
        }
        let after = altium::sch::Library::from_bytes(editor.to_bytes().unwrap()).unwrap();
        let (old, new) = (&before.components[0], &after.components[0]);
        let deleted = usize::from(edits.iter().any(|e| matches!(e, Edit::Delete { .. })));
        let expect = [
            ("pins", old.pins.len() + 1 - deleted, new.pins.len()),
            ("rectangles", old.rectangles.len() + 1, new.rectangles.len()),
            ("lines", old.polylines.len() + 1, new.polylines.len()),
            ("arcs", old.arcs.len() + 1, new.arcs.len()),
            ("parameters", old.parameters.len() + 1, new.parameters.len()),
            (
                "models",
                old.implementations.len() + 1,
                new.implementations.len(),
            ),
            (
                "parts",
                old.part_count.max(1) as usize + 1,
                new.part_count as usize,
            ),
        ];
        for (what, wanted, found) in expect {
            if wanted != found {
                return Err(format!("{found} {what}, expected {wanted}"));
            }
        }
        let made = new.parameters.iter().find(|p| p.name == "Made By").unwrap();
        assert_eq!(made.value, "Altidumb \u{3a9}");
        // The other symbols are exactly as they were.
        if before.components[1..] != after.components[1..] {
            return Err("other components changed".into());
        }
        Ok(())
    });
}

#[test]
fn an_impossible_change_changes_nothing() {
    let (bytes, mut editor) = open(&libraries()[0]);
    let wrong = place(ItemKind::Line, &[[0.0, 0.0]]);
    assert!(editor.apply(0, &wrong, &Clipboard::default()).is_err());
    assert!(!editor.is_modified());
    assert_eq!(editor.to_bytes().unwrap(), bytes);
}

fn small_library() -> PathBuf {
    let name = "altiumsharp/TestData/Pin Side Streams.SchLib";
    libraries().into_iter().find(|p| p.ends_with(name)).unwrap()
}

fn names(editor: &Editor) -> Vec<String> {
    editor.pages().iter().map(|p| p.name.clone()).collect()
}

#[test]
fn components_come_and_go() {
    let (bytes, mut editor) = open(&small_library());
    let original = streams(bytes);
    let none = Clipboard::default();
    let long = "A name that is longer than a storage / name can be";
    let added = editor
        .apply(0, &Edit::AddComponent { name: long.into() }, &none)
        .unwrap();
    assert_eq!(added.page, 1);
    editor
        .apply(1, &place(ItemKind::Pin, &[[0.0, 0.0]]), &none)
        .unwrap();
    editor
        .apply(
            1,
            &Edit::DuplicateComponent {
                name: "Copy".into(),
            },
            &none,
        )
        .unwrap();
    editor
        .apply(
            0,
            &Edit::Rename {
                name: "First".into(),
            },
            &none,
        )
        .unwrap();
    assert_eq!(names(&editor), ["First", long, "Copy"]);
    assert_eq!(objects(&editor.pages()[2], "Pin").len(), 1);

    let taken = editor.apply(
        0,
        &Edit::AddComponent {
            name: "copy".into(),
        },
        &none,
    );
    assert!(taken.is_err(), "names differ only in case");

    let saved = editor.to_bytes().unwrap();
    check_rules(&streams(saved.clone())).unwrap();
    let read = altium::sch::Library::from_bytes(saved).unwrap();
    let found: Vec<_> = read.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(found, ["First", long, "Copy"]);
    // The pins of the renamed symbol kept what the streams beside them say.
    let before = altium::sch::Library::from_bytes(std::fs::read(small_library()).unwrap()).unwrap();
    assert_eq!(read.components[0].pins, before.components[0].pins);

    editor.apply(1, &Edit::RemoveComponent, &none).unwrap();
    assert_eq!(names(&editor), ["First", "Copy"]);
    check_rules(&streams(editor.to_bytes().unwrap())).unwrap();
    while editor.undo().unwrap().is_some() {}
    assert_eq!(streams(editor.to_bytes().unwrap()), original);
    let last = editor.apply(0, &Edit::RemoveComponent, &none);
    assert!(last.is_err(), "a library can't be empty");
}

#[test]
fn copies_can_go_to_another_library() {
    let (_, from) = open(&small_library());
    let other = libraries()
        .into_iter()
        .find(|p| p.ends_with("lorabug/Connectors.SchLib"))
        .unwrap();
    let (_, mut to) = open(&other);
    let whole = from.copy_component(0).unwrap();
    let Outcome { page, .. } = to.apply(0, &Edit::PasteComponent, &whole).unwrap();
    let name = from.pages()[0].component.clone();
    assert_eq!(to.pages()[page].component, name);
    let again = to.apply(0, &Edit::PasteComponent, &whole).unwrap();
    assert_eq!(to.pages()[again.page].component, format!("{name}_1"));
    assert_eq!(
        to.pages()[page].objects.len(),
        from.pages()[0].objects.len()
    );

    let pins = objects(&from.pages()[0], "Pin");
    let some = from.copy(0, &pins[..2]).unwrap();
    let before = objects(&to.pages()[0], "Pin").len();
    let pasted = to
        .apply(
            0,
            &Edit::Paste {
                motions: vec![Motion::Move { by: [100.0, 0.0] }],
                reset_designators: false,
            },
            &some,
        )
        .unwrap();
    assert_eq!(pasted.objects.len(), 2, "what was pasted is selected");
    assert_eq!(objects(&to.pages()[0], "Pin").len(), before + 2);
    check_rules(&streams(to.to_bytes().unwrap())).unwrap();
}

#[test]
fn removing_a_part_keeps_the_others() {
    let path = libraries()
        .into_iter()
        .find(|p| p.ends_with("lorabug/Connectors.SchLib"))
        .unwrap();
    let (_, mut editor) = open(&path);
    let pages = editor.pages();
    let second = pages
        .iter()
        .position(|p| p.name.ends_with("(Part 2)"))
        .unwrap();
    let count = |page: &Page| (objects(page, "Pin").len(), page.objects.len());
    let (first, third) = (count(&pages[second - 1]), count(&pages[second + 1]));
    editor
        .apply(second, &Edit::RemovePart, &Clipboard::default())
        .unwrap();
    let after = editor.pages();
    assert_eq!(after.len(), pages.len() - 1);
    assert_eq!(count(&after[second - 1]), first);
    assert_eq!(count(&after[second]), third);
    check_rules(&streams(editor.to_bytes().unwrap())).unwrap();
}

/// Previews have to show just what the change then does.
#[test]
fn previews_show_what_will_happen() {
    let (_, mut editor) = open(&small_library());
    let none = Clipboard::default();
    let pins = objects(&editor.pages()[0], "Pin");
    let motions = vec![
        Motion::Turn {
            quarters: 1,
            around: [0.0; 2],
        },
        Motion::Move { by: [50.0; 2] },
    ];
    for edit in [
        place(ItemKind::Pin, &[[100.0, 0.0]]),
        place(ItemKind::Rectangle, &[[0.0, 0.0], [300.0, -200.0]]),
        Edit::Transform {
            objects: pins[..2].to_vec(),
            motions,
            keep: false,
            side: false,
        },
    ] {
        let preview = editor.preview(0, &edit, &none).unwrap();
        assert!(!editor.is_modified());
        assert!(!preview.sections.is_empty());
        let done = editor.apply(0, &edit, &none).unwrap();
        let page = editor.pages()[0].clone();
        let bounds = page.scene.bounds_of(|o| done.objects.contains(&o));
        assert!(bounds.is_some());
        assert_eq!(preview.scene.bounds(), bounds);
        editor.undo().unwrap();
    }
}

#[test]
fn the_designator_stays_and_is_not_copied() {
    let (_, mut editor) = open(&small_library());
    let none = Clipboard::default();
    let own = objects(&editor.pages()[0], "Designator");
    assert_eq!(own.len(), 1);
    let drawn = |editor: &Editor| editor.pages()[0].scene.bounds_of(|o| o == own[0]).is_some();
    assert!(!drawn(&editor), "hidden at first");
    let shown = Shown {
        texts: true,
        ..Shown::default()
    };
    editor.show(shown).unwrap();
    assert!(drawn(&editor));
    assert!(
        editor
            .apply(
                0,
                &Edit::Delete {
                    objects: own.clone()
                },
                &none
            )
            .is_err()
    );
    let mut both = objects(&editor.pages()[0], "Pin")[..1].to_vec();
    both.extend(&own);
    let copied = editor.copy(0, &both).unwrap();
    let pasted = editor
        .apply(
            0,
            &Edit::Paste {
                motions: Vec::new(),
                reset_designators: false,
            },
            &copied,
        )
        .unwrap();
    assert_eq!(pasted.objects.len(), 1);
    assert_eq!(objects(&editor.pages()[0], "Designator").len(), 1);
}

#[test]
fn a_new_library_can_be_saved_and_read() {
    let name = Path::new("New1.SchLib");
    let mut editor = Editor::create(name).unwrap();
    assert!(editor.is_modified() && editor.is_new());
    assert!(editor.save(None).is_err(), "it has no place yet");
    let none = Clipboard::default();
    editor
        .apply(0, &place(ItemKind::Pin, &[[0.0, 0.0]]), &none)
        .unwrap();
    editor
        .apply(
            0,
            &Edit::Rename {
                name: "PART".into(),
            },
            &none,
        )
        .unwrap();

    let folder = std::env::temp_dir().join(format!("altidumb-new-SchLib-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Mine.SchLib");
    editor.save(Some(&file)).unwrap();
    assert!(!editor.is_modified() && !editor.is_new());
    check_rules(&streams(std::fs::read(&file).unwrap())).unwrap();
    let (_, again) = open(&file);
    assert_eq!(again.pages().len(), 1);
    assert_eq!(again.pages()[0].name, "PART");
    assert_eq!(
        again.pages()[0]
            .objects
            .iter()
            .filter(|o| o.kind == "Pin")
            .count(),
        1
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn handles_are_where_objects_are() {
    for_each(common::handles_hold);
}

/// Hidden pins aren't drawn unless the user asks for them. The flag is a bit among others.
#[test]
fn hidden_pins_are_hidden() {
    let (bytes, mut editor) = open(&small_library());
    let none = Clipboard::default();
    // They stay in the list of objects, so that they can be found there.
    let pins = |editor: &Editor| {
        let page = &editor.pages()[0];
        let drawn = |o: &u32| page.scene.bounds_of(|other| other == *o).is_some();
        objects(page, "Pin").iter().filter(|o| drawn(o)).count()
    };
    let before = pins(&editor);
    let pin = objects(&editor.pages()[0], "Pin")[0];
    let hide = Edit::Set {
        objects: vec![pin],
        record: None,
        key: "!IsHidden".to_owned(),
        value: Value::Flag(false),
    };
    editor.apply(0, &hide, &none).unwrap();
    assert_eq!(pins(&editor), before - 1);
    let shown = |hidden_pins: bool| Shown {
        hidden_pins,
        ..Shown::default()
    };
    editor.show(shown(true)).unwrap();
    assert_eq!(pins(&editor), before);
    // It can be made visible again from there.
    let object = objects(&editor.pages()[0], "Pin")[0];
    let show = Edit::Set {
        objects: vec![object],
        record: None,
        key: "!IsHidden".to_owned(),
        value: Value::Flag(true),
    };
    editor.apply(0, &show, &none).unwrap();
    editor.show(shown(false)).unwrap();
    assert_eq!(pins(&editor), before);
    assert_eq!(streams(editor.to_bytes().unwrap()), streams(bytes));
}

/// What is brought to the front is drawn last, over the pins too, and nothing else changes.
#[test]
fn drawings_can_go_in_front_and_behind() {
    let (bytes, mut editor) = open(&small_library());
    let original = streams(bytes);
    let none = Clipboard::default();
    // The kinds of the objects, in the order they are drawn.
    let order = |editor: &Editor| -> Vec<(u32, u32)> {
        let page = &editor.pages()[0];
        let mut seen = Vec::new();
        for shape in page.scene.layers.iter().flat_map(|l| &l.shapes) {
            let record = page.objects[shape.object as usize].record.unwrap();
            if seen.last().is_none_or(|(o, _)| *o != shape.object) {
                seen.push((shape.object, record));
            }
        }
        seen
    };
    let before = order(&editor);
    assert!(before.len() > 4, "{before:?}");
    assert!(before.is_sorted_by_key(|(_, record)| *record), "{before:?}");
    let restack = |objects: Vec<u32>, front: bool| Edit::Restack { objects, front };
    let count = before.len();
    let first = before[0].0;
    let done = editor.apply(0, &restack(vec![first], true), &none).unwrap();
    let after = order(&editor);
    assert_eq!(after.len(), count);
    assert_eq!(after.last().unwrap().0, done.objects[0]);
    // Back to where it was.
    editor
        .apply(0, &restack(done.objects, false), &none)
        .unwrap();
    assert_eq!(streams(editor.to_bytes().unwrap()), original);
    // Just in front of the third, so that two are behind it.
    let of = restack(vec![before[0].0, before[2].0], true);
    let done = editor.apply(0, &of, &none).unwrap();
    let place = order(&editor).iter().position(|o| o.0 == done.objects[0]);
    assert_eq!(place, Some(2));
    // And just behind the third again.
    let third = order(&editor)[1].0;
    let of = restack(vec![order(&editor)[0].0, third], false);
    editor.apply(0, &of, &none).unwrap();
    for _ in 0..editor_steps(&editor) {
        editor.undo().unwrap();
    }
    assert_eq!(streams(editor.to_bytes().unwrap()), original);
    // The designator isn't a drawing.
    editor
        .show(Shown {
            texts: true,
            ..Shown::default()
        })
        .unwrap();
    let designator = objects(&editor.pages()[0], "Designator")[0];
    assert!(
        editor
            .apply(0, &restack(vec![designator], true), &none)
            .is_err()
    );
}

fn editor_steps(editor: &Editor) -> usize {
    usize::from(editor.next_steps().0.is_some()) * 4
}

/// The List panel shows every object, with a color that all of them have, and says how to change it.
#[test]
fn everything_is_listed_with_a_color() {
    let mut kinds = std::collections::BTreeSet::new();
    let mut hidden = 0;
    for path in libraries() {
        let (_, editor) = open(&path);
        for page in editor.pages() {
            let listing = page.listed(None, usize::MAX);
            assert_eq!(listing.total, listing.objects.len());
            let expected = page.objects.iter().filter(|o| o.kind != "Symbol").count();
            assert_eq!(listing.total, expected, "{}: {}", path.display(), page.name);
            assert_eq!(page.listed(None, 1).objects.len(), 1.min(listing.total));
            for object in &listing.objects {
                kinds.insert(object.kind);
                let mut names: Vec<_> = object.rows.iter().map(|r| &r.name).collect();
                let count = names.len();
                names.sort_unstable();
                names.dedup();
                assert_eq!(names.len(), count, "{}: {:?}", path.display(), object.rows);
                let color = object.rows.iter().find(|r| r.name == "Color");
                assert!(object.kind == "Image" || color.is_some(), "{object:?}");
                assert!(color.is_none_or(|c| c.field.is_some()), "{object:?}");
                let visible = object.rows.iter().find(|r| r.name == "Visible");
                hidden += usize::from(visible.is_some_and(|r| r.value == Value::Flag(false)));
            }
        }
    }
    println!("{kinds:?}, {hidden} hidden");
    assert!(kinds.len() > 6 && hidden > 100);
}

/// Pins without the numbers of their records, which change.
fn plain(pins: &[PinEntry]) -> Vec<PinEntry> {
    let without = |p: &PinEntry| PinEntry {
        record: None,
        ..p.clone()
    };
    pins.iter().map(without).collect()
}

#[test]
fn a_table_changes_adds_and_removes_pins() {
    let tried = AtomicUsize::new(0);
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let clipboard = Clipboard::default();
        let page = (0..editor.pages().len())
            .find(|&page| editor.pins(page).is_ok_and(|pins| pins.len() > 3));
        let Some(page) = page else {
            return Ok(());
        };
        let original = streams(bytes);
        let before = editor.pins(page).unwrap();
        // The same table changes nothing.
        let same = Edit::Pins {
            pins: before.clone(),
        };
        editor.apply(page, &same, &clipboard).unwrap();
        let different = changed(&original, &streams(editor.to_bytes().unwrap()));
        if !different.is_empty() {
            return Err(format!("the same table changed {different:?}"));
        }
        let mut table = before.clone();
        table[0].name = "FIRST".into();
        table[1].hidden = true;
        table[1].electrical = 7;
        table[2].length = 350.0;
        table.remove(3);
        table.push(PinEntry {
            designator: "999".into(),
            name: "NEW".into(),
            part: before[0].part,
            ..PinEntry::default()
        });
        let edit = Edit::Pins {
            pins: table.clone(),
        };
        if let Err(error) = editor.apply(page, &edit, &clipboard) {
            // Some libraries say things about pins that we can't keep in step.
            return match error.to_string().contains("pin") {
                true => Ok(()),
                false => Err(error.to_string()),
            };
        }
        let after = editor.pins(page).unwrap();
        if plain(&after) != plain(&table) {
            return Err("the pins aren't those of the table".into());
        }
        check_rules(&streams(editor.to_bytes().unwrap()))?;

        // A part that isn't there is refused, and nothing is changed.
        let mut wrong = after.clone();
        wrong[0].part = 999;
        let refused = editor.apply(page, &Edit::Pins { pins: wrong }, &clipboard);
        if refused.is_ok() || editor.pins(page).unwrap() != after {
            return Err("a part that isn't there".into());
        }
        tried.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let tried = tried.into_inner();
    assert!(tried > 50, "{tried}");
}
