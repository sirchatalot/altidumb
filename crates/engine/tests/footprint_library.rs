//! Edits footprint libraries that Altium saved, and checks that only what should change does.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use altium_io::{Layout, Params, Records};
use common::{Streams, bounds, changed, objects, open, place, streams};
use engine::{Clipboard, Edit, Editor, ItemKind, Motion, NewItem, Value};

fn for_each(check: impl Fn(&Path) -> Result<(), String> + Sync) {
    common::for_each("PcbLib", check);
}

fn library(name: &str) -> PathBuf {
    let mut files = common::libraries("PcbLib").into_iter();
    files.find(|p| p.ends_with(name)).unwrap()
}

fn count(stream: &[u8]) -> usize {
    u32::from_le_bytes(stream[..4].try_into().unwrap()) as usize
}

fn fields(stream: &[u8]) -> Params {
    Params::parse(&stream[4..])
}

/// Checks the rules every sample library keeps: counts, positions and the table of footprints.
fn check_rules(streams: &Streams) -> Result<(), String> {
    let mut pads = Vec::new();
    for (path, data) in streams.iter().filter(|(p, _)| p.ends_with("/Data")) {
        let storage = path.trim_end_matches("/Data");
        let get = |name: &str| streams.get(&format!("{storage}/{name}"));
        let (Some(wide), Some(params)) = (get("WideStrings"), get("Parameters")) else {
            continue;
        };
        let records = Records::parse(Layout::Footprint, data).ok_or("unreadable records")?;
        let records = &records.items[1..];
        if count(get("Header").unwrap()) != records.len() {
            return Err(format!("{storage}: wrong number of records"));
        }
        let texts: Vec<_> = records.iter().filter(|r| r.head[0] == 5).collect();
        if fields(wide).keys().count() != texts.len() {
            return Err(format!("{storage}: wrong number of texts"));
        }
        for (i, text) in texts.iter().enumerate() {
            if count(&text.blocks[0].data[115..]) != i {
                return Err(format!("{storage}: text {i} has the wrong number"));
            }
        }
        for list in [
            "UniqueIDPrimitiveInformation",
            "ExtendedPrimitiveInformation",
        ] {
            let Some(data) = get(&format!("{list}/Data")) else {
                continue;
            };
            let entries = Records::parse(Layout::Blocks, data).unwrap().items;
            if count(get(&format!("{list}/Header")).unwrap()) != entries.len() {
                return Err(format!("{storage}: wrong number of entries in {list}"));
            }
            for entry in entries {
                let entry = entry.params().unwrap();
                let position = entry
                    .get("PRIMITIVEINDEX")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                let kinds = [
                    "", "Arc", "Pad", "Via", "Track", "Text", "Fill", "", "", "", "",
                ];
                let kinds = [&kinds[..], &["Region", "ComponentBody"]].concat();
                let found = records.get(position).map(|r| kinds[usize::from(r.head[0])]);
                if found != entry.get("PRIMITIVEOBJECTID").as_deref() {
                    return Err(format!("{storage}: {list} is wrong about {position}"));
                }
            }
        }
        if let Some(guids) = get("PrimitiveGuids/Data")
            && count(get("PrimitiveGuids/Header").unwrap()) * 24 != guids.len()
        {
            return Err(format!("{storage}: wrong number of guids"));
        }
        let number = records.iter().filter(|r| r.head[0] == 2).count();
        pads.push(format!(
            "Name={}|Pad Count={number}|",
            fields(params).get("PATTERN").unwrap()
        ));
    }
    if let Some(table) = streams.get("/Library/ComponentParamsTOC/Data") {
        let table = altium::encoding::decode(&table[4..]);
        for line in &pads {
            if !table.contains(line.as_str()) {
                return Err(format!("the table lacks {line}"));
            }
        }
    }
    Ok(())
}

const KINDS: &[(ItemKind, &[[f64; 2]])] = &[
    (ItemKind::Pad, &[[100.0, 50.5]]),
    (ItemKind::Via, &[[10.0, 20.0]]),
    (ItemKind::Track, &[[0.0, 0.0], [100.0, 0.0]]),
    (
        ItemKind::Arc,
        &[[0.0, 0.0], [50.0, 0.0], [50.0, 0.0], [0.0, 50.0]],
    ),
    (ItemKind::FullCircle, &[[0.0, 0.0], [50.0, 0.0]]),
    (ItemKind::Fill, &[[30.0, 0.0], [0.0, -20.0]]),
    (ItemKind::Region, &[[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]]),
    (
        ItemKind::PolygonCutout,
        &[[0.0, 0.0], [80.0, 0.0], [80.0, 50.0]],
    ),
    (ItemKind::PcbText, &[[0.0, 0.0]]),
];

/// Every kind of change, on the first page. Those that keep object numbers come first.
fn changes(editor: &Editor) -> Vec<Edit> {
    let page = editor.pages()[0].clone();
    let all: Vec<_> = (0..page.objects.len() as u32).collect();
    let around = [12.5, -30.0];
    let mut edits = Vec::new();
    if !all.is_empty() {
        edits.push(Edit::Transform {
            objects: all.clone(),
            motions: vec![
                Motion::Move { by: [50.0, -25.0] },
                Motion::Turn {
                    quarters: 1,
                    around,
                },
            ],
            keep: false,
            side: false,
        });
        edits.push(Edit::Transform {
            objects: all.clone(),
            motions: vec![Motion::FlipX { around }],
            keep: false,
            side: false,
        });
    }
    if let Some(&pad) = objects(&page, "Pad").first() {
        for (key, value) in [
            ("Designator", Value::Text("A1".into())),
            ("Rotation", Value::Angle(30.0)),
            ("SizeX", Value::Length(77.0)),
            ("Shape", Value::Choice(9)),
            ("Corner", Value::Choice(25)),
            ("Layer", Value::Choice(74)),
            ("SolderMask", Value::Length(3.0)),
        ] {
            edits.push(Edit::Set {
                objects: vec![pad],
                record: None,
                key: key.into(),
                value,
            });
        }
    }
    let height = Value::Length(43.3071);
    edits.push(Edit::Set {
        objects: Vec::new(),
        record: Some(0),
        key: "Height".into(),
        value: height,
    });
    if all.len() > 1 {
        edits.push(Edit::Delete {
            objects: vec![0, all.len() as u32 - 1],
        });
    }
    edits.extend(KINDS.iter().map(|(kind, points)| place(*kind, points)));
    edits
}

#[test]
fn every_change_keeps_the_rules_and_can_be_undone() {
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        check_rules(&original).map_err(|e| format!("before any change: {e}"))?;
        for edit in changes(&editor) {
            let problem = |e: String| {
                format!("{edit:?}: {e}")
                    .chars()
                    .take(300)
                    .collect::<String>()
            };
            if let Err(e) = editor.apply(0, &edit, &Clipboard::default()) {
                // Pads with sizes of their own for each layer, and a rare stream that says more
                // about some objects.
                let expected = ["SizeX", "Shape", "Corner", "CustomShapes"];
                if expected.iter().any(|name| e.to_string().contains(name)) {
                    continue;
                }
                return Err(problem(e.to_string()));
            }
            let now = streams(editor.to_bytes().map_err(|e| problem(e.to_string()))?);
            check_rules(&now).map_err(problem)?;
            let touched = changed(&original, &now);
            let mut storages: Vec<_> = touched
                .iter()
                .map(|p| p.split('/').nth(1).unwrap())
                .collect();
            storages.dedup();
            storages.retain(|s| *s != "Library");
            if storages.len() > 1 {
                return Err(problem(format!("changed {touched:?}")));
            }
            editor.undo().unwrap();
            if streams(editor.to_bytes().unwrap()) != original {
                return Err(problem("undo left something".into()));
            }
        }
        Ok(())
    });
}

/// Turning four times or mirroring twice changes nothing, for every object in the samples. Only
/// the way angles are written may differ, such as 0 for 360 degrees.
#[test]
fn motions_cancel_out() {
    for_each(|path| {
        let (_, mut editor) = open(path);
        let original = editor.pages();
        let around = [10.0, 20.0];
        let turn = Motion::Turn {
            quarters: 1,
            around,
        };
        for motions in [
            vec![turn; 4],
            vec![Motion::FlipX { around }; 2],
            vec![Motion::FlipY { around }; 2],
            vec![
                Motion::Move { by: [1.5, -2.0] },
                Motion::Move { by: [-1.5, 2.0] },
            ],
        ] {
            for (page, before) in original.iter().enumerate() {
                let objects = (0..before.objects.len() as u32).collect();
                let edit = Edit::Transform {
                    objects,
                    motions: motions.clone(),
                    keep: false,
                    side: false,
                };
                editor
                    .apply(page, &edit, &Clipboard::default())
                    .map_err(|e| e.to_string())?;
            }
            for (before, after) in original.iter().zip(editor.pages()) {
                let pairs = bounds(before).into_iter().zip(bounds(&after));
                for (object, (a, b)) in pairs.enumerate() {
                    let same = match (a, b) {
                        (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02),
                        (a, b) => a == b,
                    };
                    if !same {
                        let kind = before.objects[object].kind;
                        let name = &before.name;
                        return Err(format!("{:?}: {kind} of {name}: {a:?} {b:?}", motions[0]));
                    }
                }
            }
        }
        Ok(())
    });
}

/// One turn moves what is drawn as it should, for every object in the samples.
#[test]
fn objects_turn_as_drawn() {
    for_each(|path| {
        let (_, mut editor) = open(path);
        for (page, before) in editor.pages().iter().enumerate().take(20) {
            for (motion, moved) in [
                (
                    Motion::Turn {
                        quarters: 1,
                        around: [0.0; 2],
                    },
                    (|[l, b, r, t]| [-t, l, -b, r]) as fn([f32; 4]) -> [f32; 4],
                ),
                (Motion::FlipX { around: [0.0; 2] }, |[l, b, r, t]| {
                    [-r, b, -l, t]
                }),
                (Motion::FlipY { around: [0.0; 2] }, |[l, b, r, t]| {
                    [l, -t, r, -b]
                }),
            ] {
                let objects = (0..before.objects.len() as u32).collect();
                let edit = Edit::Transform {
                    objects,
                    motions: vec![motion],
                    keep: false,
                    side: false,
                };
                editor.apply(page, &edit, &Clipboard::default()).unwrap();
                let after = editor.pages()[page].clone();
                editor.undo().unwrap();
                let pairs = bounds(before).into_iter().zip(bounds(&after));
                for (object, (a, b)) in pairs.enumerate() {
                    let kind = before.objects[object].kind;
                    let (Some(a), Some(b)) = (a.map(moved), b) else {
                        continue;
                    };
                    let slack = match kind {
                        // Numbers on pads stay upright.
                        "Pad" => 25.0,
                        // Drawn as short lines, which start elsewhere.
                        "Arc" => 0.5,
                        _ => 0.05,
                    };
                    if a.iter().zip(b).any(|(a, b)| (a - b).abs() > slack) {
                        let name = &before.name;
                        return Err(format!(
                            "{motion:?}: {kind} {object} of {name}: {a:?} {b:?}"
                        ));
                    }
                }
            }
        }
        Ok(())
    });
}

/// What the `altium` crate's own reader finds after placing and changing objects.
#[test]
fn another_reader_sees_the_changes() {
    let (_, mut editor) = open(&library("lorabug/ExtraComponents.PcbLib"));
    let none = Clipboard::default();
    editor
        .apply(0, &Edit::AddComponent { name: "NEW".into() }, &none)
        .unwrap();
    let page = editor.pages().len() - 1;
    for (kind, points) in KINDS {
        editor.apply(page, &place(*kind, points), &none).unwrap();
    }
    let rounded = NewItem {
        kind: ItemKind::Pad,
        points: vec![[0.0, 0.0]],
        motions: vec![Motion::Turn {
            quarters: 1,
            around: [100.0, 0.0],
        }],
        fields: vec![
            ("Layer".into(), Value::Choice(1)),
            ("SizeX".into(), Value::Length(40.0)),
            ("Shape".into(), Value::Choice(9)),
            ("Designator".into(), Value::Text("2".into())),
        ],
    };
    editor
        .apply(page, &Edit::Place { item: rounded }, &none)
        .unwrap();
    let saved = editor.to_bytes().unwrap();
    check_rules(&streams(saved.clone())).unwrap();
    let read = altium::pcb::Library::from_bytes(saved).unwrap();
    let new = read.components.last().unwrap();
    assert_eq!(new.name, "NEW");
    let numbers = [
        new.pads.len(),
        new.vias.len(),
        new.tracks.len(),
        new.arcs.len(),
    ];
    assert_eq!(numbers, [2, 1, 1, 2]);
    assert_eq!(
        [new.fills.len(), new.regions.len(), new.texts.len()],
        [1, 2, 1]
    );
    assert_eq!(new.texts[0].text, "String");
    assert_eq!(new.regions[0].outline.len(), 3);

    let first = &new.pads[0];
    assert_eq!(first.location.x.to_mils(), 100.0);
    assert_eq!(
        (first.layer, first.hole_size.to_mils(), first.is_plated),
        (74, 30.0, true)
    );
    let pad = &new.pads[1];
    assert_eq!(
        (pad.location.x.to_mils(), pad.location.y.to_mils()),
        (100.0, -100.0)
    );
    assert_eq!(
        (pad.layer, pad.hole_size.to_raw(), pad.rotation),
        (1, 0, 90.0)
    );
    assert_eq!(pad.shape_top, altium::PadShape::RoundedRectangle);
    assert_eq!(
        (pad.size_top.x.to_mils(), pad.size_top.y.to_mils()),
        (40.0, 60.0)
    );
    assert_eq!(pad.corner_radius_percentage, 50);
    assert_eq!(pad.designator.as_deref(), Some("2"));
}

/// Wherever all the records that Altium wrote have the same byte, new ones have it too.
#[test]
fn new_objects_match_altiums() {
    // Kind and block, then its length.
    type Blocks = BTreeMap<(u8, usize), BTreeMap<usize, Vec<Vec<u8>>>>;
    let collect = |streams: &Streams, found: &mut Blocks| {
        let data = streams.iter().filter(|(p, _)| p.ends_with("/Data"));
        for records in data.filter_map(|(_, d)| Records::parse(Layout::Footprint, d)) {
            // Empty streams have not even a name.
            for record in records.items.iter().skip(1) {
                for (i, block) in record.blocks.iter().enumerate() {
                    let block = &block.data;
                    let same = found.entry((record.head[0], i)).or_default();
                    same.entry(block.len()).or_default().push(block.clone());
                }
            }
        }
    };
    let mut altiums = Blocks::new();
    for path in common::libraries("PcbLib") {
        // Those were made by other programs.
        if !path.components().any(|c| c.as_os_str() == "Generated") {
            collect(&streams(std::fs::read(path).unwrap()), &mut altiums);
        }
    }
    let mut editor = Editor::create(Path::new("New.PcbLib")).unwrap();
    let none = Clipboard::default();
    for (kind, points) in KINDS {
        let mut fields = Vec::new();
        if *kind == ItemKind::Via {
            // All vias in the samples have this size.
            fields.push(("Diameter".to_owned(), Value::Length(19.685)));
            fields.push(("HoleSize".to_owned(), Value::Length(7.874)));
        }
        let item = NewItem {
            kind: *kind,
            points: points.to_vec(),
            motions: Vec::new(),
            fields,
        };
        editor.apply(0, &Edit::Place { item }, &none).unwrap();
    }
    let mut ours = Blocks::new();
    collect(&streams(editor.to_bytes().unwrap()), &mut ours);
    let mut problems = Vec::new();
    for ((kind, block), lengths) in ours {
        // Regions and texts are as long as what they hold.
        let varies = matches!((kind, block), (11, _) | (5, 1) | (2, 0));
        for (length, new) in lengths.into_iter().filter(|(l, _)| !varies && *l > 0) {
            let samples = altiums[&(kind, block)].get(&length);
            let Some(samples) = samples.filter(|s| s.len() >= 10) else {
                problems.push(format!(
                    "kind {kind}, block {block}: Altium writes no {length} bytes"
                ));
                continue;
            };
            for at in 0..length {
                let value = samples[0][at];
                let same = samples.iter().all(|s| s[at] == value);
                for new in new.iter().filter(|n| same && n[at] != value) {
                    let new = new[at];
                    problems.push(format!(
                        "kind {kind}, block {block}, {at}: {new} for {value}"
                    ));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn footprints_come_and_go() {
    let (bytes, mut editor) = open(&library("lorabug/ExtraComponents.PcbLib"));
    let original = streams(bytes);
    let none = Clipboard::default();
    let names = |editor: &Editor| -> Vec<String> {
        editor.pages().iter().map(|p| p.name.clone()).collect()
    };
    let before = names(&editor);
    let long = "A footprint with a name too long / for a storage";
    editor
        .apply(0, &Edit::Rename { name: long.into() }, &none)
        .unwrap();
    editor.apply(1, &Edit::RemoveComponent, &none).unwrap();
    let whole = editor.copy_component(2).unwrap();
    editor.apply(0, &Edit::PasteComponent, &whole).unwrap();
    let mut expected = before.clone();
    expected[0] = long.to_owned();
    expected.remove(1);
    expected.push(format!("{}_1", expected[2]));
    assert_eq!(names(&editor), expected);
    let saved = editor.to_bytes().unwrap();
    check_rules(&streams(saved.clone())).unwrap();
    let read = altium::pcb::Library::from_bytes(saved).unwrap();
    let found: Vec<_> = read.components.iter().map(|c| c.name.clone()).collect();
    assert_eq!(found, expected);
    while editor.undo().unwrap().is_some() {}
    assert_eq!(names(&editor), before);
    assert_eq!(streams(editor.to_bytes().unwrap()), original);
}

#[test]
fn a_new_library_can_be_saved_and_read() {
    let name = Path::new("New1.PcbLib");
    let mut editor = Editor::create(name).unwrap();
    assert!(editor.is_modified() && editor.is_new());
    assert!(editor.save(None).is_err(), "it has no place yet");
    let none = Clipboard::default();
    editor
        .apply(0, &place(ItemKind::Pad, &[[0.0, 0.0]]), &none)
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

    let folder = std::env::temp_dir().join(format!("altidumb-new-PcbLib-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Mine.PcbLib");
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
            .filter(|o| o.kind == "Pad")
            .count(),
        1
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn handles_are_where_objects_are() {
    for_each(common::handles_hold);
}

/// Openings in the paste are often drawn as pads of their own. Their names were written over those of the real pads (#66).
#[test]
fn openings_in_the_paste_have_no_label() {
    let mut editor = Editor::create(Path::new("New.PcbLib")).unwrap();
    let pads = [("SH", 74), ("PA", 35), ("MA", 38), ("1", 1)];
    for (designator, layer) in pads {
        let designator = Value::Text(designator.to_owned());
        let item = NewItem {
            kind: ItemKind::Pad,
            points: vec![[0.0, 0.0]],
            motions: Vec::new(),
            fields: vec![
                ("Designator".into(), designator),
                ("Layer".into(), Value::Choice(layer)),
            ],
        };
        let edit = Edit::Place { item };
        editor.apply(0, &edit, &Clipboard::default()).unwrap();
    }
    let page = editor.pages()[0].clone();
    let drawn: std::collections::BTreeSet<_> = page.scene.layers.iter().map(|l| l.id).collect();
    assert!(
        [1, 35, 38, 74].iter().all(|l| drawn.contains(l)),
        "{drawn:?}"
    );
    let labels = page.scene.layers.iter().filter(|l| l.id == 83);
    let labelled = labels.flat_map(|l| &l.shapes).map(|s| s.object);
    let labelled: std::collections::BTreeSet<_> = labelled.collect();
    let names = labelled.iter().map(|o| &*page.objects[*o as usize].name);
    assert_eq!(names.collect::<Vec<_>>(), ["SH", "1"]);
}
