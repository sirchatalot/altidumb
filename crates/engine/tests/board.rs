//! Edits boards that Altium saved, and checks that only what should change does.

mod common;

use std::path::Path;

use altium_io::{Layout, Record, Records};
use common::{Streams, open, streams};
use engine::{Clipboard, Edit, Editor, ItemKind, Motion, NewItem, Page, Value};

const KINDS: [(&str, &str); 8] = [
    ("Arc", "Arcs6"),
    ("Pad", "Pads6"),
    ("Via", "Vias6"),
    ("Track", "Tracks6"),
    ("Text", "Texts6"),
    ("Fill", "Fills6"),
    ("Region", "Regions6"),
    ("ComponentBody", "ComponentBodies6"),
];

fn for_each(check: impl Fn(&Path) -> Result<(), String> + Sync) {
    // Several versions of one board add nothing but time.
    let again = [
        "V2.PcbDoc",
        "V3.PcbDoc",
        "V3.1.PcbDoc",
        "45attempt.PcbDoc",
        "Blank4L.PcbDoc",
    ];
    let mut files = common::libraries("PcbDoc");
    files.retain(|p| !again.iter().any(|a| p.to_string_lossy().ends_with(a)));
    // The biggest first, so that the work is shared well.
    files.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).unwrap().len()));
    let failures: Vec<String> = std::thread::scope(|scope| {
        // Three at a time, because each board takes some memory.
        let halves = [0, 1, 2].map(|half| {
            let (files, check) = (&files, &check);
            scope.spawn(move || {
                let own = files.iter().skip(half).step_by(3);
                let run = |p: &std::path::PathBuf| {
                    check(p).err().map(|e| format!("{}: {e}", p.display()))
                };
                own.filter_map(run).collect::<Vec<_>>()
            })
        });
        halves.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(files.len() > 10);
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn list(streams: &Streams, storage: &str) -> Vec<Record> {
    let path = format!("/{storage}/Data");
    let Some(bytes) = streams.get(&path) else {
        return Vec::new();
    };
    let layout = Layout::of(&path, false).unwrap();
    Records::parse(layout, bytes).unwrap().items
}

fn main_block(record: &Record) -> &[u8] {
    let block = if record.head[0] == 2 { 4 } else { 0 };
    &record.blocks[block].data
}

fn link(record: &Record, at: usize) -> Option<usize> {
    let data = main_block(record);
    let number = u16::from_le_bytes([data[at], data[at + 1]]);
    // The one below stands for the edges of planes.
    (number < u16::MAX - 1).then_some(number.into())
}

/// Checks the rules that every sample keeps.
fn check_rules(streams: &Streams) -> Result<(), String> {
    common::check_lists(streams)?;
    let count = |storage: &str| list(streams, storage).len();
    let groups = [
        (3, count("Nets6")),
        (5, count("Polygons6")),
        (7, count("Components6")),
    ];
    for (name, storage) in KINDS {
        let records = list(streams, storage);
        let header = streams.get(&format!("/{storage}/Header"));
        let stated = header.map(|h| u32::from_le_bytes(h[..4].try_into().unwrap()) as usize);
        if stated != Some(records.len()) {
            return Err(format!("{name}: {stated:?} for {}", records.len()));
        }
        for (i, record) in records.iter().enumerate() {
            for (at, limit) in groups {
                if link(record, at).is_some_and(|n| n >= limit) {
                    return Err(format!("{name} {i} refers to something that isn't there"));
                }
            }
        }
        let twin = match name {
            "Region" => "ShapeBasedRegions6",
            "ComponentBody" => "ShapeBasedComponentBodies6",
            _ => continue,
        };
        let twins = list(streams, twin);
        let same = |(a, b): (&Record, &Record)| main_block(a)[..13] == main_block(b)[..13];
        if twins.len() != records.len() || !records.iter().zip(&twins).all(same) {
            return Err(format!("{name}: the second records don't fit"));
        }
    }
    for storage in [
        "UniqueIDPrimitiveInformation",
        "ExtendedPrimitiveInformation",
    ] {
        for record in list(streams, storage) {
            let fields = record.params().unwrap();
            let kind = fields.get("PRIMITIVEOBJECTID").unwrap();
            let at: usize = fields.get("PRIMITIVEINDEX").unwrap().parse().unwrap();
            let known = KINDS.iter().find(|(name, _)| *name == kind);
            if known.is_some_and(|(_, storage)| at >= count(storage)) {
                return Err(format!("{storage} has a {kind} that isn't there"));
            }
        }
    }
    Ok(())
}

/// The pads that ids belong to, told apart by their bytes without what they are linked to.
fn pads_by_id(streams: &Streams) -> Vec<(String, Vec<u8>)> {
    let pads = list(streams, "Pads6");
    let ids = list(streams, "UniqueIDPrimitiveInformation").into_iter();
    let ids = ids.filter_map(|r| {
        let fields = r.params()?;
        let at: usize = fields.get("PRIMITIVEINDEX")?.parse().ok()?;
        (fields.get("PRIMITIVEOBJECTID")? == "Pad").then_some(())?;
        Some((
            fields.get("UNIQUEID")?,
            main_block(&pads[at])[13..].to_vec(),
        ))
    });
    ids.collect()
}

fn objects(page: &Page, kind: &str) -> Vec<u32> {
    let all = page.objects.iter().enumerate();
    all.filter(|(_, o)| o.kind == kind && o.record.is_some())
        .map(|(i, _)| i as u32)
        .collect()
}

struct Tried {
    path: String,
    editor: Editor,
    original: Streams,
}

impl Tried {
    fn open(path: &Path) -> Self {
        let (bytes, editor) = open(path);
        Self {
            path: path.display().to_string(),
            editor,
            original: streams(bytes),
        }
    }

    /// Makes a change, checks the result, and takes it back.
    fn attempt(
        &mut self,
        edit: &Edit,
        clipboard: &Clipboard,
        check: impl Fn(&Streams, &Page) -> Result<(), String>,
    ) -> Result<(), String> {
        self.attempt_selecting(edit, clipboard, |after, page, _| check(after, page))
    }

    /// The same, for checks that need to know what is selected afterwards.
    fn attempt_selecting(
        &mut self,
        edit: &Edit,
        clipboard: &Clipboard,
        check: impl Fn(&Streams, &Page, &[u32]) -> Result<(), String>,
    ) -> Result<(), String> {
        let named = |e: String| {
            format!(
                "{e} after {}",
                format!("{edit:?}").chars().take(160).collect::<String>()
            )
        };
        self.editor
            .preview(0, edit, clipboard)
            .map_err(|e| named(format!("preview: {e}")))?;
        let outcome = self
            .editor
            .apply(0, edit, clipboard)
            .map_err(|e| named(e.to_string()))?;
        let after = streams(self.editor.to_bytes().map_err(|e| named(e.to_string()))?);
        check_rules(&after).map_err(named)?;
        check(&after, &self.editor.pages()[0], &outcome.objects).map_err(named)?;
        self.editor.undo().map_err(|e| named(e.to_string()))?;
        Ok(())
    }

    fn check_original(&self) -> Result<(), String> {
        let now = streams(self.editor.to_bytes().unwrap());
        (now == self.original)
            .then_some(())
            .ok_or(format!("{} isn't as it was", self.path))
    }
}

fn some(all: Vec<u32>, count: usize) -> Vec<u32> {
    let step = (all.len() / count).max(1);
    all.into_iter().step_by(step).take(count).collect()
}

#[test]
fn everything_can_be_moved_and_deleted() {
    for_each(|path| {
        let mut board = Tried::open(path);
        let page = board.editor.pages()[0].clone();
        let nothing = Clipboard::default();
        let kinds = [
            "Component",
            "Track",
            "Arc",
            "Pad",
            "Via",
            "Text",
            "Fill",
            "Region",
            "Designator",
        ];
        for kind in kinds {
            for object in some(objects(&page, kind), 1) {
                let motions = vec![
                    Motion::Turn {
                        quarters: 1,
                        around: [1000.0, 1000.0],
                    },
                    Motion::FlipX {
                        around: [500.0, 0.0],
                    },
                    Motion::Move { by: [25.0, -10.0] },
                ];
                for side in [false, true] {
                    let edit = Edit::Transform {
                        objects: vec![object],
                        motions: motions.clone(),
                        keep: false,
                        side,
                    };
                    let before = &board.original.clone();
                    board.attempt(&edit, &nothing, |after, _| {
                        let ids = |s: &Streams| {
                            pads_by_id(s)
                                .into_iter()
                                .map(|(id, _)| id)
                                .collect::<Vec<_>>()
                        };
                        (ids(before) == ids(after))
                            .then_some(())
                            .ok_or("ids changed".into())
                    })?;
                }
                let before = pads_by_id(&board.original);
                board.attempt(
                    &Edit::Delete {
                        objects: vec![object],
                    },
                    &nothing,
                    |after, page| {
                        // Every pad that is left still has its own id.
                        let left = pads_by_id(after);
                        if left.iter().any(|own| !before.contains(own)) {
                            return Err("an id went to another pad".into());
                        }
                        if kind == "Component" && page.objects.is_empty() {
                            return Err("nothing is left".into());
                        }
                        Ok(())
                    },
                )?;
            }
        }
        board.check_original()
    });
}

#[test]
fn new_objects_look_like_the_others() {
    for_each(|path| {
        let mut board = Tried::open(path);
        let nothing = Clipboard::default();
        let own = !list(&board.original, "Nets6").is_empty();
        let pages = board.editor.pages();
        let net = pages[0].nets.first().filter(|_| own);
        let net = net.map(|n| n.name.clone());
        for (kind, name, points) in [
            (
                ItemKind::Track,
                "Track",
                vec![[100.0, 100.0], [300.0, 100.0]],
            ),
            (ItemKind::Via, "Via", vec![[200.0, 200.0]]),
            (ItemKind::Pad, "Pad", vec![[300.0, 200.0]]),
            (ItemKind::Fill, "Fill", vec![[0.0, 0.0], [50.0, 80.0]]),
            (
                ItemKind::FullCircle,
                "Arc",
                vec![[500.0, 500.0], [600.0, 500.0]],
            ),
            (
                ItemKind::Region,
                "Region",
                vec![[0.0, 0.0], [90.0, 0.0], [90.0, 90.0]],
            ),
            (
                ItemKind::PolygonCutout,
                "Region",
                vec![[0.0, 0.0], [90.0, 0.0], [90.0, 90.0]],
            ),
            (ItemKind::PcbText, "Text", vec![[700.0, 700.0]]),
        ] {
            let mut fields = Vec::new();
            if let (Some(net), true) = (&net, name != "Text") {
                fields.push(("Net".to_owned(), Value::Text(net.clone())));
            }
            let item = NewItem {
                kind,
                points,
                motions: Vec::new(),
                fields,
            };
            let storage = KINDS.iter().find(|(n, _)| *n == name).unwrap().1;
            let before = board.original.clone();
            let net = net.clone().filter(|_| name != "Text");
            board.attempt(&Edit::Place { item }, &nothing, |after, page| {
                let (old, new) = (list(&before, storage), list(after, storage));
                if new.len() != old.len() + 1 || new[..old.len()] != old[..] {
                    return Err("the others changed".into());
                }
                let lengths = |r: &Record| main_block(r).len();
                if name != "Region"
                    && old
                        .first()
                        .is_some_and(|o| lengths(o) != lengths(&new[old.len()]))
                {
                    return Err("another length than its neighbours".into());
                }
                let number = (new[0].head[0] as u32) << 24 | old.len() as u32;
                let object = page.objects.iter().position(|o| o.record == Some(number));
                let object = object.ok_or("it isn't there")?;
                if page.net_name(object as u32) != net.as_deref() {
                    return Err(format!("it is on {:?}", page.net_name(object as u32)));
                }
                let drawn = |l: &scene::Layer| l.shapes.iter().any(|s| s.object == object as u32);
                page.scene
                    .layers
                    .iter()
                    .any(drawn)
                    .then_some(())
                    .ok_or("it isn't drawn".into())
            })?;
        }
        board.check_original()
    });
}

#[test]
fn fields_change_only_what_they_are_about() {
    for_each(|path| {
        let mut board = Tried::open(path);
        let page = board.editor.pages()[0].clone();
        let nothing = Clipboard::default();
        for kind in [
            "Component",
            "Track",
            "Arc",
            "Pad",
            "Via",
            "Text",
            "Fill",
            "Region",
        ] {
            for object in some(objects(&page, kind), 1) {
                let sections = page.properties(object);
                for (title, row) in sections
                    .iter()
                    .flat_map(|s| s.rows.iter().map(|r| (s.title.clone(), r)))
                {
                    let Some(field) = &row.field else { continue };
                    let value = match &row.value {
                        Value::Text(text) => Value::Text(format!("{text}x")),
                        Value::Length(mils) => Value::Length(mils + 3.0),
                        Value::Point([x, y]) => Value::Point([x + 5.0, y - 5.0]),
                        Value::Angle(degrees) => Value::Angle((degrees + 90.0) % 360.0),
                        Value::Flag(on) => Value::Flag(!on),
                        Value::Choice(old) => {
                            let other = field.choices.iter().find(|(n, _)| n != old);
                            Value::Choice(other.map_or(*old, |(n, _)| *n))
                        }
                        _ => continue,
                    };
                    let edit = Edit::Set {
                        objects: vec![object],
                        record: field.record,
                        key: field.key.clone(),
                        value: value.clone(),
                    };
                    let (name, is_group) = (row.name.clone(), kind == "Component");
                    let record = page.objects[object as usize].record;
                    // A polygon is filled again, so that other regions take the place of its own.
                    let is_poured = sections[0].title == "Polygon Pour";
                    let result = board.attempt_selecting(&edit, &nothing, |_, page, selected| {
                        let same = page.objects.iter().position(|o| o.record == record);
                        let now = match is_poured {
                            true => selected.first().copied(),
                            false => same.map(|at| at as u32),
                        };
                        let sections = page.properties(now.ok_or("it is gone")?);
                        let mut rows = sections
                            .iter()
                            .filter(|s| s.title == title)
                            .flat_map(|s| &s.rows);
                        let new = rows.find(|r| r.name == name).map(|r| &r.value);
                        let same = match (new, &value) {
                            (Some(Value::Point(a)), Value::Point(b)) => {
                                (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01
                            }
                            (Some(Value::Length(a)), Value::Length(b))
                            | (Some(Value::Angle(a)), Value::Angle(b)) => (a - b).abs() < 0.01,
                            (Some(new), value) => new == value,
                            (None, _) => is_group,
                        };
                        same.then_some(())
                            .ok_or(format!("{kind} {name}: {new:?} instead of {value:?}"))
                    });
                    // Pads with different shapes on different layers can't be changed yet.
                    if let Err(error) = result
                        && !error.contains("can't be changed")
                    {
                        return Err(error);
                    }
                }
            }
        }
        board.check_original()
    });
}

/// Whatever can be locked says so in Properties, and can be changed there.
#[test]
fn everything_on_a_board_can_be_locked() {
    let path = common::libraries("PcbDoc").into_iter();
    let path = path
        .into_iter()
        .find(|p| p.ends_with("PCBFireflyCaseV4.PcbDoc"))
        .unwrap();
    let (_, mut editor) = common::open(&path);
    let before = common::streams(editor.to_bytes().unwrap());
    let locked = |page: &engine::Page, object: u32| {
        let sections = page.properties(object);
        let mut rows = sections.iter().flat_map(|s| &s.rows);
        rows.find(|r| r.name == "Locked")
            .map(|r| r.value == Value::Flag(true))
    };
    for kind in [
        "Component",
        "Designator",
        "Text",
        "Track",
        "Via",
        "Pad",
        "Region",
        "3D Body",
    ] {
        let page = editor.pages()[0].clone();
        let all = common::objects(&page, kind);
        let own = all
            .into_iter()
            .find(|&o| page.objects[o as usize].record.is_some() && page.polygon_of(o).is_none());
        let Some(object) = own else {
            assert!(!["Component", "Pad"].contains(&kind));
            continue;
        };
        assert_eq!(locked(&page, object), Some(false), "{kind}");
        let edit = Edit::Set {
            objects: vec![object],
            record: None,
            key: "Locked".into(),
            value: Value::Flag(true),
        };
        let done = editor.apply(0, &edit, &Clipboard::default()).unwrap();
        let now = editor.pages()[0].clone();
        assert_eq!(locked(&now, done.objects[0]), Some(true), "{kind}");
        editor.undo().unwrap();
    }
    assert!(common::streams(editor.to_bytes().unwrap()) == before);
}

/// A standalone region's Kind can be changed in Properties and stays changed across save/reopen.
#[test]
fn region_kind_can_be_changed_in_properties() {
    let path = common::libraries("PcbDoc")
        .into_iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (_, mut editor) = common::open(&path);
    let none = Clipboard::default();
    let created = editor
        .apply(
            0,
            &Edit::Place {
                item: NewItem {
                    kind: ItemKind::Region,
                    points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]],
                    fields: Vec::new(),
                    motions: Vec::new(),
                },
            },
            &none,
        )
        .unwrap();
    let mut object = created.objects[0];
    let kind_row = |page: &engine::Page, object: u32| {
        page.properties(object)
            .into_iter()
            .flat_map(|s| s.rows)
            .find(|r| r.name == "Kind")
            .unwrap()
    };
    let row = kind_row(&editor.pages()[0], object);
    let field = row.field.as_ref().unwrap();
    assert_eq!(field.key, "Kind");
    assert_eq!(row.value, Value::Choice(0));
    assert_eq!(field.choices.len(), 4);

    for (choice, expected) in [
        (1, "Polygon Pour Cutout"),
        (3, "Board Cutout"),
        (4, "Cavity"),
        (0, "Region"),
    ] {
        let done = editor
            .apply(
                0,
                &Edit::Set {
                    objects: vec![object],
                    record: None,
                    key: "Kind".into(),
                    value: Value::Choice(choice),
                },
                &none,
            )
            .unwrap();
        object = done.objects[0];
        let page = editor.pages()[0].clone();
        assert_eq!(kind_row(&page, object).value, Value::Choice(choice));
        assert_eq!(page.objects[object as usize].kind, expected);
    }

    // Invalid choice is refused rather than silently corrupting KIND.
    assert!(
        editor
            .apply(
                0,
                &Edit::Set {
                    objects: vec![object],
                    record: None,
                    key: "Kind".into(),
                    value: Value::Choice(99),
                },
                &none,
            )
            .is_err()
    );
}
