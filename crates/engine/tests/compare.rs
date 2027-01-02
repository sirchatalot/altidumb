//! What differs between two revisions of a document (#44).

mod common;

use std::path::{Path, PathBuf};

use engine::{
    Changed, Clipboard, Compared, Detail, Difference, Edit, Editor, ItemKind, Motion, Page, Value,
    compare,
};

fn sample(name: &str) -> PathBuf {
    let extension = name.rsplit('.').next().unwrap();
    let all = common::files_in("", extension);
    all.into_iter().find(|p| p.ends_with(name)).unwrap()
}

fn read(path: &Path) -> Editor {
    Editor::open(path, std::fs::read(path).unwrap())
        .unwrap()
        .unwrap()
}

/// The record that a property of an object is kept in.
fn field(page: &Page, object: u32, name: &str) -> Option<u32> {
    let sections = page.properties(object);
    let mut rows = sections.iter().flat_map(|s| &s.rows);
    rows.find(|r| r.name == name)?.field.as_ref()?.record
}

/// A file whose components may be moved.
fn unlocked(path: &Path) -> Editor {
    let mut editor = read(path);
    let page = editor.pages()[0].clone();
    let all = 0..page.objects.len() as u32;
    let unlock = Edit::Set {
        objects: all
            .filter(|o| page.objects[*o as usize].kind == "Component")
            .collect(),
        record: None,
        key: "Locked".into(),
        value: Value::Flag(false),
    };
    apply(&mut editor, &unlock);
    editor
}

/// Compares a file with itself after some edits.
fn after(path: &Path, change: impl FnOnce(&mut Editor)) -> Compared {
    let mut editor = read(path);
    change(&mut editor);
    compare(&read(path), &editor).unwrap()
}

fn apply(editor: &mut Editor, edit: &Edit) {
    editor.apply(0, edit, &Clipboard::default()).unwrap();
}

fn named(page: &Page, kind: &str, name: &str) -> u32 {
    let mut all = page.objects.iter();
    all.position(|o| o.kind == kind && o.name == name).unwrap() as u32
}

fn under<'a>(found: &'a Compared, heading: &str) -> Vec<&'a Difference> {
    let all = found.differences.iter();
    all.filter(|d| d.heading == heading).collect()
}

fn told(found: &[&Difference]) -> Vec<(Changed, String)> {
    found.iter().map(|d| (d.change, d.name.clone())).collect()
}

fn detail<'a>(difference: &'a Difference, name: &str) -> &'a Detail {
    let found = difference.details.iter().find(|d| d.name == name);
    found.unwrap_or_else(|| panic!("no {name} in {difference:?}"))
}

fn text(text: &str) -> Option<Value> {
    Some(Value::Text(text.to_owned()))
}

/// The colors that an object is drawn with.
fn colors(page: &Page, object: u32) -> Vec<[u8; 3]> {
    let shapes = page.scene.layers.iter().zip(&page.layers);
    let shapes = shapes.filter(|(_, l)| l.group != engine::LayerGroup::Labels);
    let mut found: Vec<_> = shapes
        .flat_map(|(l, _)| &l.shapes)
        .filter(|s| s.object == object)
        .map(|s| [s.color[0], s.color[1], s.color[2]])
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

const GREEN: [u8; 3] = [46, 190, 90];
const RED: [u8; 3] = [229, 57, 53];
const AMBER: [u8; 3] = [255, 170, 30];

fn is_gray([r, g, b]: [u8; 3]) -> bool {
    r == g && g == b
}

#[test]
fn nothing_differs_from_itself() {
    let mut count = 0;
    for extension in ["SchDoc", "PcbDoc", "SchLib", "PcbLib", "PCBDwf"] {
        let files = common::libraries(extension);
        // Boards take the longest, and there are enough of each.
        let files: Vec<_> = files.into_iter().step_by(3).collect();
        let files = match extension {
            "PCBDwf" => common::files_in("", extension),
            _ => files,
        };
        assert!(!files.is_empty(), "{extension}");
        count += files.len();
        common::check_all(&files, |path| {
            let (before, after) = (read(path), read(path));
            let found = compare(&before, &after).map_err(|e| e.to_string())?;
            if let Some(first) = found.differences.first() {
                return Err(format!("{} differ: {first:?}", found.differences.len()));
            }
            if found.has_more {
                return Err("has more".into());
            }
            let pages = after.pages();
            if found.document.pages.len() != pages.len() {
                return Err("pages are missing".into());
            }
            for (both, own) in found.document.pages.iter().zip(&pages) {
                let shapes =
                    |p: &Page| p.scene.layers.iter().map(|l| l.shapes.len()).sum::<usize>();
                if both.objects.len() != own.objects.len() || shapes(both) != shapes(own) {
                    return Err(format!("{} is drawn differently", own.name));
                }
            }
            Ok(())
        });
    }
    assert!(count > 40, "{count}");
}

/// A sheet that shows the time, and a board and a drawing that show their names, were not changed by being opened later
/// and as another file.
#[test]
fn special_strings_are_no_changes() {
    let names = [
        "DAC.SchDoc",
        "PiDP11IOExpander_Assembly.PCBDwf",
        "PiDP11IOExpander.PcbDoc",
    ];
    let paths = names.map(sample);
    let before = paths.each_ref().map(|p| read(p));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let mut others = 0;
    for (path, before) in paths.iter().zip(&before) {
        let extension = path.extension().unwrap().to_str().unwrap();
        let name = format!("[Revision 1a2b3c4] Other.{extension}");
        let bytes = std::fs::read(path).unwrap();
        let after = Editor::open(Path::new(&name), bytes).unwrap().unwrap();
        let texts = |e: &Editor| -> Vec<String> {
            let page = e.pages()[0].clone();
            page.objects.iter().map(|o| o.name.clone()).collect()
        };
        others += usize::from(texts(before) != texts(&after));
        let found = compare(before, &after).unwrap();
        assert_eq!(found.differences, [], "{}", path.display());
    }
    assert!(others >= 2, "only {others} show another text");
}

const BOARD: &str = "PiDP11IOExpander.PcbDoc";

#[test]
fn components_of_a_board_that_moved_changed_came_or_went() {
    let path = sample(BOARD);
    let before = unlocked(&path);
    let mut editor = unlocked(&path);
    let found = {
        let editor = &mut editor;
        let page = editor.pages()[0].clone();
        let moved = named(&page, "Component", "C1");
        let motions = vec![Motion::Move { by: [0.0, 400.0] }];
        apply(
            editor,
            &Edit::Transform {
                objects: vec![moved],
                motions,
                keep: false,
                side: false,
            },
        );
        let page = editor.pages()[0].clone();
        let gone = named(&page, "Component", "C2");
        apply(
            editor,
            &Edit::Delete {
                objects: vec![gone],
            },
        );
        compare(&before, editor).unwrap()
    };
    let components = under(&found, "Components");
    assert_eq!(
        told(&components),
        [
            (Changed::Removed, "C2".to_owned()),
            (Changed::Moved, "C1".to_owned())
        ]
    );
    let page = &found.document.pages[0];
    assert!(detail(components[1], "(X/Y)").before.is_some());
    // Where it is now, and where it was.
    let pad = named(page, "Pad", "C1-1");
    let drawn = colors(page, pad);
    assert!(drawn.contains(&AMBER) && drawn.contains(&RED), "{drawn:?}");
    let pad = named(page, "Pad", "C2-1");
    assert_eq!(colors(page, pad), [RED]);
    let same = named(page, "Pad", "C3-1");
    assert!(colors(page, same).iter().all(|c| is_gray(*c)));
    // It can be clicked, and belongs to what was removed.
    assert_eq!(
        page.objects[pad as usize].owner,
        components[0].objects.first().copied()
    );
    assert!(!page.properties(pad).is_empty());
    // Its pins are gone from their nets, and there is one capacitor less.
    let nets = under(&found, "Nets");
    let pins = nets.iter().flat_map(|n| &n.details);
    let pins: Vec<_> = pins.filter(|d| d.name == "Removed Pins").collect();
    assert_eq!(pins.len(), 2, "{nets:?}");
    let bill = under(&found, "Bill of Materials");
    assert_eq!(bill.len(), 1, "{bill:?}");
    let count = |value: &Option<Value>| match value {
        Some(Value::Text(text)) => text.parse().unwrap(),
        _ => 0,
    };
    let quantity = detail(bill[0], "Quantity");
    assert_eq!(count(&quantity.before), count(&quantity.after) + 1);
}

#[test]
fn tracks_and_vias_are_counted_and_colored() {
    let path = sample(BOARD);
    let mut wanted = (String::new(), 0);
    let found = after(&path, |editor| {
        let page = editor.pages()[0].clone();
        let is_free = |kind: &str, i: usize| {
            let o = &page.objects[i];
            o.kind == kind && o.owner.is_none() && o.net.is_some()
        };
        let all = 0..page.objects.len();
        let track = all.clone().find(|&i| is_free("Track", i)).unwrap();
        let net = page.objects[track].net;
        let of_net = |i: &usize| is_free("Track", *i) && page.objects[*i].net == net;
        let tracks: Vec<u32> = all.clone().filter(of_net).map(|i| i as u32).collect();
        wanted = (page.nets[net.unwrap() as usize].name.clone(), tracks.len());
        let wider = Edit::Set {
            objects: tracks,
            record: None,
            key: "Width".into(),
            value: Value::Length(21.0),
        };
        apply(editor, &wider);
        let page = editor.pages()[0].clone();
        let via = page.objects.iter().position(|o| o.kind == "Via").unwrap();
        apply(
            editor,
            &Edit::Delete {
                objects: vec![via as u32],
            },
        );
        common::rules::place(
            editor,
            ItemKind::Track,
            &[[5000.0, 0.0], [5500.0, 0.0]],
            &[("Layer", Value::Choice(1))],
        );
    });
    let objects = under(&found, "Objects");
    let page = &found.document.pages[0];
    let wider: Vec<_> = objects
        .iter()
        .filter(|d| d.change == Changed::Modified && d.kind == "Track")
        .collect();
    assert_eq!(
        wider.iter().map(|d| d.objects.len()).sum::<usize>(),
        wanted.1
    );
    for track in &wider {
        assert_eq!(track.name, wanted.0);
        assert_eq!(detail(track, "Width").after, Some(Value::Length(21.0)));
        assert_eq!(track.details.len(), 1, "{track:?}");
    }
    let gone = objects.iter().find(|d| d.kind == "Via").unwrap();
    assert_eq!((gone.change, gone.objects.len()), (Changed::Removed, 1));
    assert_eq!(colors(page, gone.objects[0]), [RED]);
    let new = objects.iter().find(|d| d.change == Changed::Added).unwrap();
    assert_eq!((&*new.kind, new.objects.len()), ("Track", 1));
    assert_eq!(colors(page, new.objects[0]), [GREEN]);
    assert!(under(&found, "Components").is_empty());
}

#[test]
fn outline_layers_rules_and_copper_of_a_board() {
    let path = sample(BOARD);
    let found = after(&path, |editor| {
        let points = vec![[0.0, 0.0], [3000.0, 0.0], [3000.0, 1234.0], [0.0, 1234.0]];
        let objects = Vec::new();
        apply(editor, &Edit::BoardShape { objects, points });
        let mut layers = editor.stack().unwrap();
        let core = layers.iter_mut().find(|l| l.thickness.is_some()).unwrap();
        core.thickness = Some(7.5);
        apply(editor, &Edit::LayerStack { layers });
        let mut rules = editor.rules().unwrap();
        let rule = rules.iter_mut().find(|r| r.kind == "Clearance").unwrap();
        let gap = rule.fields.iter_mut().find(|(key, _)| key == "GAP");
        gap.unwrap().1 = Value::Length(12.5);
        let last = rules.len() - 1;
        rules.remove(last);
        apply(editor, &Edit::Rules { rules });
        apply(editor, &Edit::Repour { objects: None });
    });
    let shape = under(&found, "Board Shape");
    assert_eq!(shape.len(), 1);
    assert_eq!(
        detail(shape[0], "Height").after,
        Some(Value::Length(1234.0))
    );
    let stack = under(&found, "Layer Stack");
    assert_eq!(stack.len(), 1, "{stack:?}");
    assert_eq!(
        detail(stack[0], "Thickness").after,
        Some(Value::Length(7.5))
    );
    let rules = under(&found, "Design Rules");
    let changes: Vec<_> = rules.iter().map(|r| r.change).collect();
    assert_eq!(changes, [Changed::Removed, Changed::Modified], "{rules:?}");
    let gap = rules[1].details.iter().map(|d| d.after.clone());
    assert!(gap.eq([Some(Value::Length(12.5))]), "{rules:?}");
    let copper = under(&found, "Objects");
    let copper = copper.iter().filter(|d| d.kind == "Region");
    assert!(copper.count() > 0, "poured copper has another shape");
}

#[test]
fn connections_values_and_footprints_of_a_sheet() {
    let path = sample("Peripherals.SchDoc");
    let found = after(&path, |editor| {
        let page = editor.pages()[0].clone();
        let part = named(&page, "Part", "D1");
        let comment = Edit::Set {
            objects: vec![part],
            record: field(&page, part, "Comment"),
            key: "Text".into(),
            value: Value::Text("Blue LED".into()),
        };
        apply(editor, &comment);
        let page = editor.pages()[0].clone();
        let label = named(&page, "Net Label", "LED_RED");
        let other = Edit::Set {
            objects: vec![label],
            record: None,
            key: "Text".into(),
            value: Value::Text("LED_BLUE".into()),
        };
        apply(editor, &other);
    });
    let parts = under(&found, "Components");
    assert_eq!(told(&parts), [(Changed::Modified, "D1".to_owned())]);
    let comment = detail(parts[0], "Comment");
    assert_eq!(
        (&comment.before, &comment.after),
        (&text("Green LED"), &text("Blue LED"))
    );
    let bill = told(&under(&found, "Bill of Materials"));
    let added = (Changed::Added, "Blue LED, LED-0603".to_owned());
    assert!(bill.contains(&added), "{bill:?}");
    let nets = under(&found, "Nets");
    assert!(nets.iter().any(|n| n.name == "LED_BLUE"), "{nets:?}");
    let objects = under(&found, "Objects");
    let label = objects.iter().find(|d| d.kind == "Net Label").unwrap();
    assert_eq!(label.change, Changed::Modified);
    assert_eq!(detail(label, "Net Name").before, text("LED_RED"));
}

#[test]
fn another_designator_is_the_same_component() {
    let path = sample(BOARD);
    let found = after(&path, |editor| {
        let page = editor.pages()[0].clone();
        let rename = Edit::Set {
            objects: vec![named(&page, "Designator", "C1")],
            record: None,
            key: "Text".into(),
            value: Value::Text("C99".into()),
        };
        apply(editor, &rename);
    });
    let components = under(&found, "Components");
    assert_eq!(told(&components), [(Changed::Modified, "C99".to_owned())]);
    assert_eq!(detail(components[0], "Designator").before, text("C1"));
    assert!(
        under(&found, "Nets").is_empty(),
        "{:?}",
        under(&found, "Nets")
    );
}

#[test]
fn components_of_a_library_that_came_or_went() {
    let files = common::libraries("SchLib");
    let has_two = |p: &PathBuf| read(p).pages().len() > 2;
    let path = files.iter().find(|p| has_two(p)).unwrap();
    let (before, mut now) = (read(path), read(path));
    let name = before.pages()[0].name.clone();
    now.apply(0, &Edit::RemoveComponent, &Clipboard::default())
        .unwrap();
    let found = compare(&before, &now).unwrap();
    let gone = under(&found, "Library Components");
    assert_eq!(told(&gone), [(Changed::Removed, name.clone())]);
    assert_eq!(found.document.pages[gone[0].page].name, name);
    let found = compare(&now, &before).unwrap();
    let new = under(&found, "Library Components");
    assert_eq!(told(&new), [(Changed::Added, name)]);
    assert_eq!(found.document.pages.len(), before.pages().len());
}
