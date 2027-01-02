//! Edits sheets that Altium saved, and checks that only what should change does.

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::{Layout, Params, Records};
use common::{Streams, bounds, changed, objects, open, place, streams};
use engine::{Clipboard, Edit, Editor, ItemKind, Motion, NewItem, Page, Value};

fn sheets() -> Vec<PathBuf> {
    common::libraries("SchDoc")
}

fn for_each(check: impl Fn(&Path) -> Result<(), String> + Sync) {
    common::for_each("SchDoc", check);
}

fn records(streams: &Streams) -> Vec<Params> {
    let records = Records::parse(Layout::Blocks, &streams["/FileHeader"]).unwrap();
    records.items.iter().map(|r| r.params().unwrap()).collect()
}

fn number(params: &Params, key: &str) -> i64 {
    params
        .get(key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

fn owner(params: &Params) -> Option<usize> {
    params.get("OwnerIndex")?.trim().parse().ok()
}

/// Checks the rules every sample sheet keeps: the count, and what comes after what.
fn check_rules(streams: &Streams) -> Result<(), String> {
    let main = records(streams);
    if number(&main[0], "Weight") != main.len() as i64 - 1 {
        return Err("wrong count".into());
    }
    check_order(&main)?;
    let Some(harnesses) = streams.get("/Additional") else {
        return Ok(());
    };
    let harnesses = Records::parse(Layout::Blocks, harnesses).unwrap().items;
    let mut harnesses: Vec<Params> = harnesses.iter().map(|r| r.params().unwrap()).collect();
    if harnesses[0].has("Weight") && number(&harnesses[0], "Weight") != harnesses.len() as i64 - 1 {
        return Err("wrong count of harnesses".into());
    }
    // The first owner isn't named.
    for record in &mut harnesses {
        if record.has("OwnerIndexAdditionalList") && !record.has("OwnerIndex") {
            record.set("OwnerIndex", "0");
        }
    }
    check_order(&harnesses).map_err(|e| format!("harnesses: {e}"))
}

/// The names of the pictures that a file has.
fn stored(streams: &Streams) -> Vec<String> {
    let storage = streams.get("/Storage");
    let all = storage.and_then(|s| Records::parse(Layout::Blocks, s));
    let all = all.map(|r| r.items).unwrap_or_default();
    let name = |r: &altium_io::Record| {
        let data = r.blocks[0].data.strip_prefix(&[0xD0])?;
        let name = data.get(1..1 + usize::from(*data.first()?))?;
        Some(String::from_utf8_lossy(name).into_owned())
    };
    all.iter().filter_map(name).collect()
}

/// A picture that the sheet still shows, and that was in the file before but isn't any more.
fn missing_picture(before: &Streams, after: &Streams) -> Option<String> {
    let (old, new) = (stored(before), stored(after));
    let shown = records(after)
        .into_iter()
        .filter(|p| number(p, "RECORD") == 30);
    let mut names = shown.filter_map(|p| p.get("FileName"));
    names.find(|n| old.contains(n) && !new.contains(n))
}

fn check_order(records: &[Params]) -> Result<(), String> {
    let records = &records[1..];
    let mut open_groups: Vec<usize> = Vec::new();
    let mut children: HashMap<usize, i64> = HashMap::new();
    for (i, record) in records.iter().enumerate() {
        match owner(record) {
            None => open_groups = vec![i],
            Some(owner) => {
                while open_groups.last().is_some_and(|last| *last != owner) {
                    open_groups.pop();
                }
                if open_groups.is_empty() {
                    return Err(format!("record {i} is away from its owner {owner}"));
                }
                open_groups.push(i);
                let place = children.entry(owner).or_default();
                let index = number(record, "IndexInSheet");
                if record.has("IndexInSheet") && index != -1 && index != *place {
                    return Err(format!("record {i} is number {place}, not {index}"));
                }
                *place += 1;
            }
        }
    }
    Ok(())
}

/// What is on each net, by the ids of its parts and the numbers of their pins.
fn nets(page: &Page) -> BTreeMap<BTreeSet<String>, usize> {
    let mut found = BTreeMap::new();
    for net in &page.nets {
        let objects = net.objects.iter().map(|&o| &page.objects[o as usize]);
        let pins = objects.filter(|o| o.kind == "Pin").map(|o| {
            let part = o.owner.map(|p| &page.objects[p as usize]);
            let id = part.and_then(|p| p.unique_id.clone()).unwrap_or_default();
            format!("{id} {}", o.name)
        });
        let pins: BTreeSet<_> = pins.collect();
        if pins.len() > 1 {
            *found.entry(pins).or_default() += 1;
        }
    }
    found
}

fn everything(page: &Page) -> Vec<u32> {
    let all = page.objects.iter().enumerate();
    all.filter(|(_, o)| o.record.is_some())
        .map(|(i, _)| i as u32)
        .collect()
}

fn transform(objects: Vec<u32>, motion: Motion, keep: bool) -> Edit {
    Edit::Transform {
        objects,
        motions: vec![motion],
        keep,
        side: false,
    }
}

#[test]
fn moving_the_whole_sheet_keeps_every_net() {
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        check_rules(&original).map_err(|e| format!("before any change: {e}"))?;
        let page = editor.pages()[0].clone();
        let before = nets(&page);
        let around = [5000.0, 4000.0];
        for motion in [
            Motion::Move { by: [130.0, -70.0] },
            Motion::Turn {
                quarters: 1,
                around,
            },
            Motion::Turn {
                quarters: 2,
                around,
            },
            Motion::FlipX { around },
            Motion::FlipY { around },
        ] {
            let edit = transform(everything(&page), motion, false);
            // Sheet symbols are never turned, so their entries can't stay on turned wires.
            let turned = !matches!(motion, Motion::Move { .. });
            if turned && !objects(&page, "Sheet Symbol").is_empty() {
                continue;
            }
            editor
                .apply(0, &edit, &Clipboard::default())
                .map_err(|e| e.to_string())?;
            let after = nets(&editor.pages()[0]);
            if before != after {
                let gone = before.keys().filter(|k| !after.contains_key(*k)).count();
                return Err(format!(
                    "{motion:?}: {gone} of {} nets changed",
                    before.len()
                ));
            }
            check_rules(&streams(editor.to_bytes().map_err(|e| e.to_string())?))?;
            editor.undo().unwrap();
            if streams(editor.to_bytes().unwrap()) != original {
                return Err("undo left something".into());
            }
        }
        Ok(())
    });
}

const KINDS: &[(ItemKind, &[[f64; 2]])] = &[
    (ItemKind::Wire, &[[0.0, 0.0], [300.0, 0.0], [300.0, 200.0]]),
    (ItemKind::Bus, &[[0.0, 0.0], [300.0, 0.0]]),
    (ItemKind::BusEntry, &[[0.0, 0.0]]),
    (ItemKind::Junction, &[[0.0, 0.0]]),
    (ItemKind::NetLabel, &[[100.0, 0.0]]),
    (ItemKind::PowerPort, &[[0.0, 0.0]]),
    (ItemKind::Port, &[[0.0, 0.0], [500.0, 0.0]]),
    (ItemKind::NoErc, &[[0.0, 0.0]]),
    (ItemKind::SheetSymbol, &[[0.0, 0.0], [1000.0, 800.0]]),
    (ItemKind::Line, &[[0.0, 0.0], [100.0, 0.0]]),
    (ItemKind::Rectangle, &[[0.0, 0.0], [100.0, 100.0]]),
    (
        ItemKind::Arc,
        &[[0.0, 0.0], [50.0, 0.0], [50.0, 0.0], [0.0, 50.0]],
    ),
    (ItemKind::Text, &[[0.0, 0.0]]),
    (ItemKind::TextFrame, &[[0.0, 0.0], [400.0, 300.0]]),
    (ItemKind::OffSheetConnector, &[[0.0, 0.0]]),
    (ItemKind::ParameterSet, &[[0.0, 0.0]]),
    (ItemKind::DifferentialPair, &[[0.0, 0.0]]),
    (
        ItemKind::Blanket,
        &[[0.0, 0.0], [500.0, 0.0], [500.0, 300.0]],
    ),
    (ItemKind::HarnessConnector, &[[0.0, 0.0], [600.0, 400.0]]),
    (ItemKind::SignalHarness, &[[0.0, 0.0], [300.0, 0.0]]),
];

#[test]
fn every_change_keeps_the_rules_and_can_be_undone() {
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let none = Clipboard::default();
        let mut edits: Vec<_> = KINDS.iter().map(|(k, p)| place(*k, p)).collect();
        let turn = Motion::Turn {
            quarters: 1,
            around: [2000.0, 2000.0],
        };
        for kind in [
            "Part",
            "Wire",
            "Power Port",
            "Port",
            "Sheet Symbol",
            "Sheet Entry",
            "Parameter",
            "Parameter Set",
            "Blanket",
            "Harness Connector",
            "Harness Entry",
            "Signal Harness",
        ] {
            if let Some(&object) = objects(&page, kind).first() {
                edits.push(transform(vec![object], turn, true));
                edits.push(transform(
                    vec![object],
                    Motion::FlipX { around: [0.0; 2] },
                    true,
                ));
                edits.push(Edit::Delete {
                    objects: vec![object],
                });
                if kind == "Part" {
                    edits.push(Edit::AddParameter {
                        name: "Made By".into(),
                        value: "Altidumb".into(),
                        object: Some(object),
                    });
                }
            }
        }
        let everything = everything(&page);
        edits.push(Edit::Delete {
            objects: everything.iter().copied().step_by(3).collect(),
        });
        for edit in edits {
            let problem = |e: String| {
                format!("{edit:?}: {e}")
                    .chars()
                    .take(300)
                    .collect::<String>()
            };
            if let Err(e) = editor.apply(0, &edit, &none) {
                // The designator can only be hidden.
                if e.to_string().contains("hidden") {
                    continue;
                }
                // These motions go far away or off the sheet, where wires can end up on others. That is refused.
                let moves = matches!(edit, Edit::Transform { .. });
                if moves && e.to_string().contains("connection") {
                    continue;
                }
                return Err(problem(e.to_string()));
            }
            let now = streams(editor.to_bytes().map_err(|e| problem(e.to_string()))?);
            check_rules(&now).map_err(problem)?;
            // Entries can already be as far as they go.
            // The pictures of what is deleted go, too.
            let known = match edit {
                Edit::Delete { .. } => &["/Additional", "/FileHeader", "/Storage"][..],
                _ => &["/Additional", "/FileHeader"],
            };
            if let Some(missing) = missing_picture(&original, &now) {
                return Err(problem(format!("the picture {missing} is gone")));
            }
            if !changed(&original, &now)
                .iter()
                .all(|c| known.contains(&&**c))
            {
                return Err(problem(format!("changed {:?}", changed(&original, &now))));
            }
            editor.undo().unwrap();
        }
        if streams(editor.to_bytes().unwrap()) != original {
            return Err("undo left something".into());
        }
        // A copy of everything is like the original.
        if !everything.is_empty() {
            let copied = editor.copy(0, &everything).map_err(|e| e.to_string())?;
            let motions = vec![Motion::Move {
                by: [20_000.0, 0.0],
            }];
            let before = objects(&page, "Part").len();
            if let Err(e) = editor.apply(
                0,
                &Edit::Paste {
                    motions,
                    reset_designators: false,
                },
                &copied,
            ) {
                return if before == 0 {
                    Ok(())
                } else {
                    Err(e.to_string())
                };
            }
            check_rules(&streams(editor.to_bytes().unwrap())).map_err(|e| format!("paste: {e}"))?;
            let after = objects(&editor.pages()[0], "Part").len();
            if after != 2 * before {
                return Err(format!("{before} parts became {after}"));
            }
        }
        Ok(())
    });
}

/// The library a part came from, if the samples have it.
fn library_parts() -> HashMap<(String, String), (PathBuf, usize)> {
    let mut found = HashMap::new();
    for path in common::libraries("SchLib") {
        let file = path.file_name().unwrap().to_string_lossy().to_lowercase();
        let (_, editor) = open(&path);
        for (index, page) in editor.pages().iter().enumerate() {
            found
                .entry((file.clone(), page.component.clone()))
                .or_insert((path.clone(), index));
        }
    }
    found
}

/// Places parts from the samples' own libraries the way Altium did, and compares the records.
#[test]
fn placed_parts_match_altiums() {
    let libraries = library_parts();
    let mut editors: HashMap<PathBuf, Editor> = HashMap::new();
    let (mut same, mut turned, mut problems) = (0, 0, BTreeMap::<String, usize>::new());
    for path in sheets() {
        let (bytes, mut editor) = open(&path);
        let original = streams(bytes);
        let before = records(&original);
        for (i, part) in before
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, p)| number(p, "RECORD") == 1)
        {
            let of = |key: &str| part.get(key).unwrap_or_default();
            let from = (of("SourceLibraryName").to_lowercase(), of("LibReference"));
            let Some((library, page)) = libraries.get(&from) else {
                continue;
            };
            let library = editors
                .entry(library.clone())
                .or_insert_with(|| open(library).1);
            let chosen = library.library_part(*page).unwrap();
            let turns = number(part, "Orientation") as u8;
            let mirrored = part.has("IsMirrored");
            let mils = |key: &str| {
                let rest = number(part, &format!("{key}_Frac")) as f64 / 10_000.0;
                number(part, key) as f64 * 10.0 + rest
            };
            let mut motions = vec![Motion::Turn {
                quarters: turns,
                around: [0.0; 2],
            }];
            if mirrored {
                motions.push(Motion::FlipX { around: [0.0; 2] });
            }
            motions.push(Motion::Move {
                by: [mils("Location.X"), mils("Location.Y")],
            });
            let edit = Edit::PlacePart {
                part: number(part, "CurrentPartId") as i32,
                motions,
                fields: Vec::new(),
            };
            editor.apply(0, &edit, &chosen).unwrap();
            let after = streams(editor.to_bytes().unwrap());
            check_rules(&after).unwrap();
            editor.undo().unwrap();

            let group = |all: &[Params], at: usize| -> Vec<Params> {
                let mut end = at + 1;
                while end < all.len() && owner(&all[end]).is_some_and(|o| o + 1 >= at) {
                    end += 1;
                }
                all[at..end].to_vec()
            };
            let altiums = group(&before, i);
            let all = records(&after);
            let ids: BTreeSet<_> = before.iter().filter_map(|p| p.get("UniqueID")).collect();
            let is_new = |p: &Params| {
                number(p, "RECORD") == 1 && !ids.contains(&p.get("UniqueID").unwrap_or_default())
            };
            let at = all.iter().position(is_new).unwrap();
            let ours = group(&all, at);

            // Libraries change after a part was placed, so compare only parts with the same
            // drawings and pins.
            let count = |g: &[Params]| {
                let kinds = g.iter().map(|p| number(p, "RECORD"));
                kinds.filter(|k| (2..=14).contains(k)).collect::<Vec<_>>()
            };
            let (mut a, mut b) = (count(&altiums), count(&ours));
            a.sort_unstable();
            b.sort_unstable();
            if a != b {
                continue;
            }
            let keys = |g: &[Params], kinds: std::ops::RangeInclusive<i64>| -> BTreeSet<String> {
                let drawn = g.iter().filter(|p| kinds.contains(&number(p, "RECORD")));
                drawn
                    .map(|p| {
                        let skip = ["OWNERINDEX", "INDEXINSHEET", "UNIQUEID"];
                        let mut fields: Vec<_> = p
                            .keys()
                            .map(|k| k.to_uppercase())
                            .filter(|k| {
                                !skip.contains(&k.as_str())
                                    && !k.contains("CONGLOMERATE")
                                    && !k.contains("CUSTOM")
                                    && !k.contains("PROPAGATION")
                            })
                            .map(|k| format!("{k}={}", p.get(&k).unwrap()))
                            .filter(|f| f != "STARTANGLE=360.000")
                            .collect();
                        fields.sort();
                        fields.join("|")
                    })
                    .collect()
            };
            let (a, b) = (keys(&altiums, 2..=14), keys(&ours, 2..=14));
            if a == b {
                same += 1;
                turned += usize::from(turns > 0 || mirrored);
            } else {
                let first = a.difference(&b).next().cloned().unwrap_or_default();
                let other = b.difference(&a).next().cloned().unwrap_or_default();
                *problems
                    .entry(format!(
                        "m{mirrored} o{turns} {}\n    A {first}\n    B {other}",
                        from.1
                    ))
                    .or_default() += 1;
            }
        }
    }
    let list: Vec<_> = problems.keys().map(String::as_str).collect();
    assert!(
        problems.is_empty(),
        "{} differ:\n{}",
        problems.len(),
        list.join("\n")
    );
    assert!(same > 500 && turned > 200, "{same} {turned}");
}

/// Which pins each pin of a part is connected to, by the part's id and the pin's name.
fn connections(page: &Page, part: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut found = BTreeMap::new();
    for pins in nets(page).into_keys() {
        for pin in pins.iter().filter(|p| p.starts_with(part)) {
            found.insert(pin.clone(), pins.clone());
        }
    }
    found
}

/// Dragging a part takes its wires along, without losing connections or making new ones.
#[test]
fn dragged_parts_stay_connected() {
    let done = AtomicUsize::new(0);
    let refused = [const { AtomicUsize::new(0) }; 2];
    for_each(|path| {
        let (_, mut editor) = open(path);
        let page = editor.pages()[0].clone();
        for &object in objects(&page, "Part").iter().take(12) {
            let id = page.objects[object as usize]
                .unique_id
                .clone()
                .unwrap_or_default();
            let before = connections(&page, &id);
            for by in [[100.0, 0.0], [0.0, -100.0], [250.0, 130.0]] {
                let edit = transform(vec![object], Motion::Move { by }, true);
                let landed = landed(&page, object, by);
                if let Err(error) = editor.apply(0, &edit, &Clipboard::default()) {
                    // A net would change, which is refused.
                    if !error.to_string().contains("connection") {
                        return Err(error.to_string());
                    }
                    refused[usize::from(landed)].fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                done.fetch_add(1, Ordering::Relaxed);
                let after = connections(&editor.pages()[0], &id);
                editor.undo().unwrap();
                for (pin, others) in &before {
                    let now = after.get(pin).cloned().unwrap_or_default();
                    let lost = others.difference(&now).count();
                    if lost > 0 {
                        return Err(format!("{pin} by {by:?} lost {lost} of {}", others.len()));
                    }
                    // Pins can connect by landing on something, but wires must not.
                    if now.len() > others.len() && !landed {
                        let gained = now.len() - others.len();
                        return Err(format!("{pin} by {by:?} gained {gained}"));
                    }
                }
            }
        }
        Ok(())
    });
    let (done, refused) = (done.into_inner(), refused.map(AtomicUsize::into_inner));
    println!(
        "{done} drags of parts. Refused: {} in a free place, {} on something",
        refused[0], refused[1]
    );
}

const MARKS: [&str; 3] = ["Net Label", "No ERC", "Parameter Set"];

/// Net labels and markers can be moved along a wire or off it. That used to leave a wire to their old place, which
/// connected two nets if there was another one at the new place.
#[test]
fn labels_and_markers_leave_wires_alone() {
    let tried = [const { AtomicUsize::new(0) }; 3];
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let main = records(&original);
        for (kind, tried) in MARKS.iter().zip(&tried) {
            let all = objects(&page, kind);
            for &object in all.iter().step_by(1 + all.len() / 5) {
                for by in [[50.0, 0.0], [0.0, -100.0]] {
                    let edit = transform(vec![object], Motion::Move { by }, true);
                    editor
                        .apply(0, &edit, &Clipboard::default())
                        .map_err(|e| e.to_string())?;
                    let now = records(&streams(editor.to_bytes().unwrap()));
                    let name = &page.objects[object as usize].name;
                    if now.len() != main.len() {
                        let added = now.len() as i64 - main.len() as i64;
                        return Err(format!("{kind} {name} by {by:?} added {added} records"));
                    }
                    // The parameters of a parameter set come along. Nothing else does.
                    let changed = main.iter().zip(&now).enumerate();
                    let changed: Vec<_> = changed
                        .filter(|(_, (a, b))| a.to_bytes() != b.to_bytes())
                        .collect();
                    let is_own = |(i, (record, _)): &(usize, (&Params, &Params))| {
                        let first = changed[0].0;
                        *i == first || owner(record).is_some_and(|o| o + 1 == first)
                    };
                    if changed.is_empty() || !changed.iter().all(is_own) {
                        return Err(format!("{kind} {name} by {by:?} changed {}", changed.len()));
                    }
                    tried.fetch_add(1, Ordering::Relaxed);
                    editor.undo().unwrap();
                }
            }
        }
        match streams(editor.to_bytes().unwrap()) == original {
            true => Ok(()),
            false => Err("undo left something".into()),
        }
    });
    let tried = tried.map(AtomicUsize::into_inner);
    println!("{MARKS:?}: {tried:?} drags");
    assert!(tried[0] > 200 && tried[1] > 60 && tried[2] > 60);
}

/// A sheet with nothing but what these edits put there.
fn sheet_of(edits: impl IntoIterator<Item = Edit>) -> Editor {
    let sample = sheets().into_iter().find(|p| p.ends_with("USB2CAN.SchDoc"));
    let (_, mut editor) = open(&sample.unwrap());
    let objects = everything(&editor.pages()[0]);
    for edit in std::iter::once(Edit::Delete { objects }).chain(edits) {
        editor.apply(0, &edit, &Clipboard::default()).unwrap();
    }
    editor
}

fn port(name: &str, points: [[f64; 2]; 2]) -> Edit {
    named(ItemKind::Port, "Name", name, &points)
}

fn named(kind: ItemKind, field: &str, name: &str, points: &[[f64; 2]]) -> Edit {
    Edit::Place {
        item: NewItem {
            kind,
            points: points.to_vec(),
            motions: Vec::new(),
            fields: vec![(field.to_owned(), Value::Text(name.to_owned()))],
        },
    }
}

/// The names of the ports on each net.
fn ports_by_net(page: &Page) -> BTreeSet<Vec<String>> {
    let mut nets: BTreeMap<_, Vec<String>> = BTreeMap::new();
    for port in objects(page, "Port") {
        let port = &page.objects[port as usize];
        nets.entry(port.net).or_default().push(port.name.clone());
    }
    nets.into_values().collect()
}

/// A label or marker that is dropped on another net changes what that is called, but connects nothing.
#[test]
fn labels_dropped_on_another_net_connect_nothing() {
    // Two wires with a port at both ends, and a port on its own.
    let mut editor = sheet_of([
        port("ALONE", [[500.0, 5000.0], [1000.0, 5000.0]]),
        port("A1", [[500.0, 1000.0], [1000.0, 1000.0]]),
        port("A2", [[3000.0, 1000.0], [3500.0, 1000.0]]),
        place(ItemKind::Wire, &[[1000.0, 1000.0], [3000.0, 1000.0]]),
        port("B1", [[500.0, 2000.0], [1000.0, 2000.0]]),
        port("B2", [[3000.0, 2000.0], [3500.0, 2000.0]]),
        place(ItemKind::Wire, &[[1000.0, 2000.0], [3000.0, 2000.0]]),
        place(ItemKind::NetLabel, &[[1500.0, 1000.0]]),
        place(ItemKind::NoErc, &[[2000.0, 1000.0]]),
    ]);
    let none = Clipboard::default();
    let page = editor.pages()[0].clone();
    let first = |kind: &str| objects(&page, kind)[0];
    let (label, marker, alone) = (first("Net Label"), first("No ERC"), first("Port"));
    assert_eq!(page.objects[alone as usize].name, "ALONE");
    let before = ports_by_net(&page);
    assert_eq!(before.len(), 3, "{before:?}");
    let original = streams(editor.to_bytes().unwrap());
    // To the other wire, along its own, and to where nothing is.
    for by in [[0.0, 1000.0], [300.0, 0.0], [0.0, 400.0]] {
        for objects in [
            vec![label],
            vec![marker],
            vec![label, marker],
            vec![label, marker, alone],
        ] {
            let edit = transform(objects.clone(), Motion::Move { by }, true);
            editor.apply(0, &edit, &none).unwrap();
            let now = ports_by_net(&editor.pages()[0]);
            assert_eq!(now, before, "{objects:?} by {by:?}");
            // Only with something else do they keep their wire, unless they are on one.
            let wires = page.objects.iter().filter(|o| o.kind == "Wire").count();
            let kept = usize::from(objects.contains(&alone) && by == [0.0, 400.0]) * 2;
            let now = common::objects(&editor.pages()[0], "Wire").len();
            assert_eq!(now, wires + kept, "{objects:?} by {by:?}");
            editor.undo().unwrap();
            assert!(streams(editor.to_bytes().unwrap()) == original);
        }
    }
}

/// A part that is dragged by the distance between its pins takes the wire of one to where that of the next was, and
/// labels come along. That used to add wires to the old places of the labels, which connected the nets.
#[test]
fn labels_dragged_with_their_pins_stay_on_their_nets() {
    let rows = [1000.0, 1100.0, 1200.0, 1300.0, 1400.0, 1500.0];
    let mut editor = sheet_of(rows.iter().enumerate().flat_map(|(i, &y)| {
        [
            port(&format!("PIN{i}"), [[500.0, y], [1000.0, y]]),
            port(&format!("FAR{i}"), [[3000.0, y], [3500.0, y]]),
            place(ItemKind::Wire, &[[1000.0, y], [3000.0, y]]),
            named(ItemKind::NetLabel, "Text", &format!("N{i}"), &[[1100.0, y]]),
        ]
    }));
    let page = editor.pages()[0].clone();
    let before = ports_by_net(&page);
    assert!(before.len() == 6 && before.iter().all(|ports| ports.len() == 2));
    let pins_and_labels = |page: &Page| {
        let mut pins = objects(page, "Port");
        pins.retain(|pin| page.objects[*pin as usize].name.starts_with("PIN"));
        [pins, objects(page, "Net Label")]
    };
    let dragged = pins_and_labels(&page).concat();
    assert_eq!(dragged.len(), 12);
    for across in [-100.0, 0.0, 100.0, 300.0] {
        for along in [-200.0, -100.0, 100.0, 200.0, 300.0] {
            let by = [across, along];
            let edit = transform(dragged.clone(), Motion::Move { by }, true);
            editor.apply(0, &edit, &Clipboard::default()).unwrap();
            let now = editor.pages()[0].clone();
            assert_eq!(ports_by_net(&now), before, "by {by:?}");
            let nets = pins_and_labels(&now).map(|objects| -> Vec<_> {
                let nets = objects.iter().map(|o| now.objects[*o as usize].net);
                nets.collect()
            });
            assert_eq!(nets[0], nets[1], "by {by:?}");
            editor.undo().unwrap();
        }
    }
}

/// On short wires there is no room for a label that is dragged as far as its pin. It stays on its wire, and the preview
/// shows that.
#[test]
fn labels_on_short_wires_stay_on_them() {
    let rows = [1000.0, 1100.0, 1200.0, 1300.0];
    let mut editor = sheet_of(rows.iter().enumerate().flat_map(|(i, &y)| {
        [
            port(&format!("PIN{i}"), [[500.0, y], [1000.0, y]]),
            port(&format!("FAR{i}"), [[1200.0, y], [1700.0, y]]),
            place(ItemKind::Wire, &[[1000.0, y], [1200.0, y]]),
            named(ItemKind::NetLabel, "Text", &format!("N{i}"), &[[1100.0, y]]),
        ]
    }));
    let page = editor.pages()[0].clone();
    let before = ports_by_net(&page);
    let mut dragged = objects(&page, "Port");
    dragged.retain(|pin| page.objects[*pin as usize].name.starts_with("PIN"));
    dragged.extend(objects(&page, "Net Label"));
    assert_eq!(dragged.len(), 8);
    let mut elsewhere = 0;
    for by in [
        [100.0, 100.0],
        [-100.0, 100.0],
        [-300.0, -200.0],
        [0.0, 300.0],
    ] {
        let edit = transform(dragged.clone(), Motion::Move { by }, true);
        let preview = editor.preview(0, &edit, &Clipboard::default()).unwrap();
        editor.apply(0, &edit, &Clipboard::default()).unwrap();
        let now = editor.pages()[0].clone();
        assert_eq!(ports_by_net(&now), before, "by {by:?}");
        for i in 0..4 {
            let name = format!("N{i}");
            let shapes = |page: &Page| {
                let label = page.find("Net Label", &name).unwrap();
                let all = page.scene.layers.iter().flat_map(|layer| &layer.shapes);
                let own = all.filter(|shape| shape.object == label);
                own.map(|shape| shape.bounds()).collect::<Vec<_>>()
            };
            let near = |a: &[f32; 4], b: &[f32; 4]| (0..4).all(|k| (a[k] - b[k]).abs() < 0.1);
            let (was, is) = (shapes(&page), shapes(&now));
            assert!(!is.is_empty() && is.len() == was.len());
            let layers = &preview.scene.layers;
            let shown = |own: &[f32; 4]| {
                let mut all = layers.iter().flat_map(|layer| &layer.shapes);
                all.any(|shape| near(&shape.bounds(), own))
            };
            assert!(is.iter().all(shown), "{name} by {by:?}");
            elsewhere += usize::from(
                (0..2).any(|k| f64::from(is[0][k] - was[0][k] - by[k] as f32).abs() > 0.1),
            );
        }
        editor.undo().unwrap();
    }
    println!("{elsewhere} of 16 labels went elsewhere");
    assert!(elsewhere > 0);
}

/// Whether a pin of a part would be on something else after moving, or was on the way of it.
fn landed(page: &Page, part: u32, by: [f64; 2]) -> bool {
    let pins = page.objects.iter().enumerate();
    let pins = pins.filter(|(_, o)| o.kind == "Pin" && o.owner == Some(part));
    pins.into_iter().any(|(i, _)| {
        let Some(b) = page.scene.bounds_of(|o| o == i as u32) else {
            return false;
        };
        let moved = [
            b[0] + by[0] as f32,
            b[1] + by[1] as f32,
            b[2] + by[0] as f32,
            b[3] + by[1] as f32,
        ];
        !page
            .in_area(moved, true, |_| true)
            .iter()
            .all(|&o| o == part || page.objects[o as usize].owner == Some(part))
    })
}

#[test]
fn parts_of_integrated_libraries_can_be_placed() {
    let mut count = 0;
    for path in common::libraries("IntLib") {
        let document = engine::Document::open(&path).unwrap();
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let symbols = document.pages.iter().enumerate();
        // A few of each, because some have thousands.
        let symbols: Vec<_> = symbols
            .filter(|(_, p)| {
                p.layers.is_empty()
                    && (!p.name.contains(" (Part ") || p.name.ends_with(" (Part 1)"))
            })
            .collect();
        for (index, page) in symbols.iter().step_by(symbols.len() / 10 + 1) {
            let chosen = Editor::integrated_part(&path, *index).unwrap();
            let mut sheet = Editor::create(Path::new("Sheet.SchDoc")).unwrap();
            let motions = vec![Motion::Move {
                by: [4000.0, 4000.0],
            }];
            let edit = Edit::PlacePart {
                part: 1,
                motions,
                fields: Vec::new(),
            };
            sheet.apply(0, &edit, &chosen).unwrap();
            let after = streams(sheet.to_bytes().unwrap());
            check_rules(&after).unwrap();
            let records = records(&after);
            let part = records.iter().find(|p| number(p, "RECORD") == 1).unwrap();
            assert_eq!(part.get("LibReference").unwrap(), page.component);
            assert_eq!(part.get("SourceLibraryName").unwrap(), file);
            let pins = |page: &Page| page.objects.iter().filter(|o| o.kind == "Pin").count();
            assert_eq!(pins(&sheet.pages()[0]), pins(page), "{}", page.name);
            count += 1;
        }
    }
    assert!(count > 10, "{count}");
}

/// Whether a text is a time, such as that of day in many title blocks. It goes on while a test runs.
fn is_time(text: &str) -> bool {
    let is_digit = |(i, c): (usize, char)| match i {
        2 | 5 => c == ':',
        _ => c.is_ascii_digit(),
    };
    text.len() == 8 && text.chars().enumerate().all(is_digit)
}

/// What there is, with what each thing belongs to and is connected with, whatever its number.
fn relations(page: &Page) -> Vec<String> {
    let name = |o: u32| &page.objects[o as usize].name;
    let mut all: Vec<_> = page
        .objects
        .iter()
        .map(|o| {
            let net = o.net.map(|n| &page.nets[n as usize].name);
            let own = if is_time(&o.name) { "now" } else { &o.name };
            format!("{} {own} of {:?} on {net:?}", o.kind, o.owner.map(name))
        })
        .collect();
    all.sort_unstable();
    all
}

/// Parts and drawings go in front of others and behind them with all that they own. Nothing else changes,
/// and there is a way back to the last byte.
#[test]
fn things_go_in_front_and_behind() {
    let count = std::sync::atomic::AtomicUsize::new(0);
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        let records = records(&original);
        let none = Clipboard::default();
        let page = editor.pages()[0].clone();
        let before = relations(&page);
        let is_moved = |o: &&u32| {
            let object = &page.objects[**o as usize];
            let kinds = [
                "Part",
                "Rectangle",
                "Line",
                "Text Frame",
                "Text String",
                "Polygon",
            ];
            // Texts of a template belong to that.
            let main = |r: u32| r < 1 << 24 && owner(&records[r as usize + 1]).is_none();
            object.owner.is_none()
                && object.record.is_some_and(main)
                && kinds.contains(&object.kind)
        };
        let all: Vec<u32> = (0..page.objects.len() as u32).collect();
        let mut own: Vec<u32> = all.iter().filter(is_moved).copied().collect();
        own.sort_by_key(|o| page.objects[*o as usize].record);
        let restack = |objects: Vec<u32>, front: bool| Edit::Restack { objects, front };
        for pair in own.windows(2).step_by(own.len().div_ceil(5)) {
            let record = |page: &Page, object: u32| page.objects[object as usize].record.unwrap();
            for front in [true, false] {
                let edit = restack(vec![pair[0]], front);
                let done = editor.apply(0, &edit, &none).map_err(|e| e.to_string())?;
                check_rules(&streams(editor.to_bytes().unwrap()))?;
                let now = editor.pages()[0].clone();
                if relations(&now) != before {
                    return Err(format!("{:?} changed more", page.objects[pair[0] as usize]));
                }
                let [moved] = done.objects[..] else {
                    let all = done.objects.iter().map(|o| &now.objects[*o as usize]);
                    return Err(format!("{:?} are selected", all.collect::<Vec<_>>()));
                };
                let same = |o: &&engine::Object| o.owner.is_none() && o.kind == "Part";
                let parts = now.objects.iter().filter(same).filter_map(|o| o.record);
                let at = record(&now, moved);
                let is_there = match front {
                    true => parts.max().is_none_or(|last| last <= at),
                    false => parts.min().is_none_or(|first| first >= at),
                };
                assert!(is_there, "{}: {at}", path.display());
                editor.undo().unwrap();
            }
            // Past the next one, and back. What is between them stays where it is.
            let first = record(&page, pair[0]);
            let done = editor
                .apply(0, &restack(pair.to_vec(), true), &none)
                .unwrap();
            let now = editor.pages()[0].clone();
            let moved = record(&now, done.objects[0]);
            assert!(moved > first, "{}: {moved} and {first}", path.display());
            // The thing that came right after it before.
            let next = now.objects.iter().enumerate().filter(|(_, o)| {
                o.owner.is_none() && o.record.is_some_and(|r| r >= first && r < moved)
            });
            let next = next.min_by_key(|(_, o)| o.record).unwrap().0 as u32;
            if record(&now, next) == first {
                let back = restack(vec![done.objects[0], next], false);
                editor.apply(0, &back, &none).unwrap();
                let changes = changed(&original, &streams(editor.to_bytes().unwrap()));
                if !changes.is_empty() {
                    return Err(format!(
                        "{changes:?} after {:?}",
                        page.objects[pair[0] as usize]
                    ));
                }
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                editor.undo().unwrap();
            }
            editor.undo().unwrap();
        }
        Ok(())
    });
    println!("{count:?} things there and back");
    assert!(count.into_inner() > 80);
}

/// Blankets are in the second stream of a sheet, where other records have the same numbers as in the first.
#[test]
fn blankets_are_changed_and_nothing_else() {
    let count = std::sync::atomic::AtomicUsize::new(0);
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        let none = Clipboard::default();
        let page = editor.pages()[0].clone();
        let main = records(&original).len();
        for blanket in objects(&page, "Blanket") {
            let delete = Edit::Delete {
                objects: vec![blanket],
            };
            editor.apply(0, &delete, &none).unwrap();
            let now = streams(editor.to_bytes().unwrap());
            check_rules(&now)?;
            assert_eq!(records(&now).len(), main);
            assert_eq!(
                changed(&original, &now),
                ["/Additional"],
                "{}",
                path.display()
            );
            let left = editor.pages()[0].objects.len();
            assert_eq!(left, page.objects.len() - 1);
            editor.undo().unwrap();
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        // New ones go there as well.
        let outline = [[1000.0, 1000.0], [2000.0, 1000.0], [2000.0, 3000.0]];
        editor
            .apply(0, &place(ItemKind::Blanket, &outline), &none)
            .unwrap();
        let now = streams(editor.to_bytes().unwrap());
        check_rules(&now)?;
        assert_eq!(
            changed(&original, &now),
            ["/Additional"],
            "{}",
            path.display()
        );
        Ok(())
    });
    assert_eq!(count.into_inner(), 9);
}

/// PDFs that Altium exported from some of these sheets show that it draws everything in the order of the
/// file, whatever it is, and puts harnesses and blankets between the rest by their numbers.
#[test]
fn everything_is_drawn_in_the_order_of_the_file() {
    const ADDITIONAL: u32 = 1 << 24;
    let count = std::sync::atomic::AtomicUsize::new(0);
    let harnesses = std::sync::atomic::AtomicUsize::new(0);
    for_each(|path| {
        let (bytes, editor) = open(path);
        let streams = streams(bytes);
        let main = records(&streams);
        let additional = streams.get("/Additional").map_or(Vec::new(), |stream| {
            let records = Records::parse(Layout::Blocks, stream).unwrap().items;
            records.iter().map(|r| r.params().unwrap()).collect()
        });
        let page = &editor.pages()[0];
        let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
        let mut drawn: Vec<u32> = shapes
            .filter_map(|s| page.objects.get(s.object as usize)?.record)
            .collect();
        drawn.dedup();
        let in_main: Vec<u32> = drawn.iter().copied().filter(|r| *r < ADDITIONAL).collect();
        // Parts are one object, so what is drawn of them between their pins has their own number.
        let root = |record: u32| {
            let mut record = record as usize;
            while let Some(owner) = owner(&main[record + 1]) {
                record = owner;
            }
            record
        };
        if let Some(pair) = in_main.windows(2).find(|p| root(p[0]) > root(p[1])) {
            return Err(format!("{} is drawn before {}", pair[0], pair[1]));
        }
        let numbers: Vec<i64> = drawn
            .iter()
            .filter_map(|&r| {
                let record = match r.checked_sub(ADDITIONAL) {
                    Some(r) => additional.get(r as usize + 1)?,
                    None => main.get(r as usize + 1)?,
                };
                let is_top = owner(record).is_none() && !record.has("OwnerIndexAdditionalList");
                let number = number(record, "IndexInSheet");
                (is_top && number > 0).then_some(number)
            })
            .collect();
        if let Some(pair) = numbers.windows(2).find(|p| p[0] > p[1]) {
            return Err(format!("number {} is drawn before {}", pair[0], pair[1]));
        }
        let relaxed = std::sync::atomic::Ordering::Relaxed;
        count.fetch_add(numbers.len(), relaxed);
        harnesses.fetch_add(drawn.len() - in_main.len(), relaxed);
        Ok(())
    });
    println!("{count:?} things, {harnesses:?} of harnesses");
    assert!(count.into_inner() > 2000);
    assert!(harnesses.into_inner() > 50);
}

/// How things are drawn, compared with a PDF of this sheet that Altium exported.
#[test]
fn parts_in_other_display_modes_have_their_texts() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/lorabug/CC2650MCURadio.SchDoc");
    let page = &open(&path).1.pages()[0].clone();
    let bounds = |object: usize| page.scene.bounds_of(|o| o == object as u32);
    let find = |kind: &str, name: &str| {
        let is_it = |o: &engine::Object| o.kind == kind && o.name == name;
        page.objects.iter().position(is_it)
    };
    // The capacitors have a second display mode. Their designators were left out.
    for name in ["C25", "C48", "C64", "R12"] {
        let object = find("Designator", name).unwrap_or_else(|| panic!("no {name}"));
        assert!(bounds(object).is_some(), "{name} is not drawn");
    }
    // This one is mirrored. Its text begins where it is, and does not end there.
    let antenna = find("Designator", "A1").and_then(bounds).unwrap();
    assert!((antenna[0] - 13590.0).abs() < 20.0, "{antenna:?}");
    // Two notes, with their shadows.
    let notes = (0..page.objects.len()).filter(|&o| page.objects[o].kind == "Note");
    let notes: Vec<_> = notes.filter_map(bounds).collect();
    assert_eq!(notes.len(), 2);
    assert!(
        notes
            .iter()
            .any(|n| (n[0] - 9600.0).abs() < 10.0 && (n[2] - 10920.0).abs() < 10.0)
    );
}

/// What can be seen through in a part is behind its pins and texts, wherever it is in the file. PDFs that
/// Altium exported from these sheets show it.
#[test]
fn text_is_not_behind_what_can_be_seen_through() {
    let count = std::sync::atomic::AtomicUsize::new(0);
    for_each(|path| {
        let (bytes, editor) = open(path);
        let main = records(&streams(bytes));
        // Parts with a filled shape that comes after a pin.
        let is = |r: &Params, key: &str| r.get(key).is_some_and(|v| v == "T");
        let mut pins: BTreeSet<usize> = BTreeSet::new();
        let mut late: BTreeSet<usize> = BTreeSet::new();
        for record in &main[1..] {
            let Some(owner) = owner(record) else { continue };
            match number(record, "RECORD") {
                2 => {
                    pins.insert(owner);
                }
                7 | 8 | 9 | 10 | 14 if is(record, "Transparent") && is(record, "IsSolid") => {
                    late.extend(pins.contains(&owner).then_some(owner));
                }
                _ => {}
            }
        }
        let page = &editor.pages()[0];
        for part in late {
            let is_part = |o: &engine::Object| o.record == Some(part as u32);
            let Some(object) = page.objects.iter().position(is_part) else {
                continue;
            };
            let object = object as u32;
            let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
            let mut seen_pin = false;
            for shape in shapes {
                let owner = page
                    .objects
                    .get(shape.object as usize)
                    .and_then(|o| o.owner);
                seen_pin |= owner == Some(object);
                if shape.object == object && (1..255).contains(&shape.color[3]) && seen_pin {
                    return Err(format!("part {part} covers its pins"));
                }
            }
            assert!(seen_pin);
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    });
    println!("{count:?} parts");
    assert!(count.into_inner() > 15);
}

/// Texts in any language are saved, read again, and drawn with letters that the system has or doesn't have.
#[test]
fn texts_in_all_languages_are_kept() {
    let texts = [
        "电阻 10k 贴片电容",
        "抵抗コンデンサ電源",
        "저항 콘덴서",
        "Резистор Живлення",
        "Größe Ω µ ±5%",
    ];
    for (name, kinds) in [
        (
            "Texts.SchDoc",
            &[ItemKind::Text, ItemKind::NetLabel, ItemKind::Port][..],
        ),
        ("Texts.PcbDoc", &[ItemKind::PcbText]),
        ("Texts.SchLib", &[ItemKind::Text, ItemKind::Pin]),
        ("Texts.PcbLib", &[ItemKind::PcbText, ItemKind::Pad]),
    ] {
        let mut editor = Editor::create(Path::new(name)).unwrap();
        for (kind, text) in kinds.iter().flat_map(|k| texts.map(|t| (*k, t))) {
            let (key, points) = match kind {
                ItemKind::Port => ("Name", vec![[1000.0, 1000.0], [3000.0, 1000.0]]),
                ItemKind::Pin | ItemKind::Pad => ("Designator", vec![[1000.0, 1000.0]]),
                _ => ("Text", vec![[1000.0, 1000.0]]),
            };
            let Edit::Place { mut item } = place(kind, &points) else {
                unreachable!()
            };
            item.fields.push((key.into(), Value::Text(text.into())));
            let edit = Edit::Place { item };
            editor.apply(0, &edit, &Clipboard::default()).unwrap();
        }
        let bytes = editor.to_bytes().unwrap();
        let again = Editor::open(Path::new(name), bytes).unwrap().unwrap();
        let page = &again.pages()[0];
        let drawn = bounds(page);
        for text in texts {
            let found: Vec<_> = (0..page.objects.len())
                .filter(|&i| page.objects[i].name.contains(text))
                .collect();
            assert!(found.len() >= kinds.len(), "{name}: {text}");
            assert!(found.iter().all(|&i| drawn[i].is_some()), "{name}: {text}");
        }
    }
}

#[test]
fn dragging_a_heavily_wired_symbol_previews_fast_and_matches_apply() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/more/titan/Lattice_ECP5.SchDoc");
    assert!(path.exists(), "missing {}", path.display());
    let (_bytes, mut editor) = open(&path);
    let page = editor.pages()[0].clone();
    // Pick the part on the Titan FPGA sheet with the most attached wires.
    let (part, attached) = objects(&page, "Part")
        .into_iter()
        .map(|o| (o, editor.followers(&[o]).len()))
        .max_by_key(|&(_, count)| count)
        .expect("Titan sheet has parts");
    assert!(
        attached >= 20,
        "expected a heavily wired symbol on Titan, got {attached} wires"
    );

    let none = Clipboard::default();
    let step = |dx: f64, dy: f64| transform(vec![part], Motion::Move { by: [dx, dy] }, true);
    // Warm up the first frame, then measure steady-state drag frames.
    let first = editor.preview(0, &step(100.0, 0.0), &none).unwrap();
    let first_shapes: usize = first.scene.layers.iter().map(|l| l.shapes.len()).sum();
    assert!(
        first_shapes > attached,
        "preview should draw symbol and attached wires"
    );

    let start = std::time::Instant::now();
    let mut last_preview = first;
    for i in 2..=6 {
        last_preview = editor
            .preview(0, &step(100.0 * f64::from(i), 50.0), &none)
            .unwrap();
    }
    let elapsed = start.elapsed();
    let per_frame_ms = elapsed.as_secs_f64() * 1000.0 / 5.0;
    println!(
        "Titan drag preview ({attached} wires): {per_frame_ms:.2} ms/frame ({} shapes)",
        last_preview
            .scene
            .layers
            .iter()
            .map(|l| l.shapes.len())
            .sum::<usize>()
    );

    // The committed edit must succeed and draw the moved symbol at the same position.
    let final_edit = step(600.0, 50.0);
    let outcome = editor.apply(0, &final_edit, &none).unwrap();
    assert!(!outcome.objects.is_empty());
    let preview_shapes: usize = last_preview
        .scene
        .layers
        .iter()
        .map(|l| l.shapes.len())
        .sum();
    assert!(preview_shapes > attached);
    // Steady-state preview should stay interactive even on slow CI runners.
    assert!(
        per_frame_ms < 250.0,
        "drag preview too slow: {per_frame_ms:.2} ms/frame"
    );
}

/// Two pins that touch get a wire when one is dragged away. The preview has to show it, also on a sheet with automatic
/// dots, which come after everything else.
#[test]
fn previews_of_turned_parts_show_new_wires() {
    let none = Clipboard::default();
    let mut sheet = Editor::create(Path::new("Dots.SchDoc")).unwrap();
    let mut place = |kind, points: &[[f64; 2]]| {
        let item = NewItem {
            kind,
            points: points.to_vec(),
            motions: Vec::new(),
            fields: Vec::new(),
        };
        let done = sheet.apply(0, &Edit::Place { item }, &none).unwrap();
        done.objects[0]
    };
    place(ItemKind::Wire, &[[1000.0, 1000.0], [2000.0, 1000.0]]);
    place(ItemKind::Wire, &[[1500.0, 1000.0], [1500.0, 2000.0]]);
    place(ItemKind::PowerPort, &[[4000.0, 4000.0]]);
    let port = place(ItemKind::PowerPort, &[[4000.0, 4000.0]]);
    let page = sheet.pages()[0].clone();
    assert_eq!(objects(&page, "Junction").len(), 1);

    let shapes = |motions: Vec<Motion>| {
        let edit = Edit::Transform {
            objects: vec![port],
            motions,
            side: false,
            keep: true,
        };
        let layers = sheet.preview(0, &edit, &none).unwrap().scene.layers;
        layers.iter().map(|l| l.shapes.len()).sum::<usize>()
    };
    let by = Motion::Move { by: [500.0, 300.0] };
    let around = [4000.0, 4000.0];
    let alone = shapes(Vec::new());
    let moved = shapes(vec![by]);
    assert!(moved > alone, "{moved} {alone}");
    for turn in [
        Motion::Turn {
            quarters: 1,
            around,
        },
        Motion::FlipX { around },
    ] {
        assert_eq!(shapes(vec![turn, by]), moved);
    }
}

/// Pressing Tab while placing a schematic component previews its properties and applies edited
/// Designator, Comment, Description, and Parameters before committing (#37).
#[test]
fn place_part_applies_pending_tab_fields_in_preview_and_commit() {
    let none = Clipboard::default();
    let mut library = Editor::create(Path::new("Parts.SchLib")).unwrap();
    library
        .apply(
            0,
            &Edit::Rename {
                name: "RES".to_owned(),
            },
            &none,
        )
        .unwrap();
    library
        .apply(
            0,
            &Edit::AddParameter {
                name: "Value".to_owned(),
                value: "1k".to_owned(),
                object: None,
            },
            &none,
        )
        .unwrap();
    let chosen = library.library_part(0).unwrap();

    let mut sheet = Editor::create(Path::new("TabPart.SchDoc")).unwrap();
    let fields = vec![
        (
            "Designator".to_owned(),
            engine::Value::Text("R42".to_owned()),
        ),
        ("Comment".to_owned(), engine::Value::Text("4.7k".to_owned())),
        (
            "ComponentDescription".to_owned(),
            engine::Value::Text("Precision resistor".to_owned()),
        ),
        (
            "Param:Value".to_owned(),
            engine::Value::Text("4.7k 1%".to_owned()),
        ),
    ];
    let edit = Edit::PlacePart {
        part: 1,
        motions: vec![Motion::Move {
            by: [2000.0, 2000.0],
        }],
        fields,
    };

    fn text_row<'a>(sections: &'a [engine::Section], name: &str) -> Option<&'a str> {
        sections
            .iter()
            .flat_map(|s| &s.rows)
            .find(|r| r.name == name)
            .and_then(|r| match &r.value {
                engine::Value::Text(t) => Some(t.as_str()),
                _ => None,
            })
    }

    let preview = sheet.preview(0, &edit, &chosen).unwrap();
    assert_eq!(text_row(&preview.sections, "Designator"), Some("R42"));
    assert_eq!(text_row(&preview.sections, "Comment"), Some("4.7k"));
    assert_eq!(
        text_row(&preview.sections, "Description"),
        Some("Precision resistor")
    );
    assert_eq!(text_row(&preview.sections, "Value"), Some("4.7k 1%"));

    let placed = sheet.apply(0, &edit, &chosen).unwrap();
    let props = sheet.pages()[0].properties(placed.objects[0]);
    assert_eq!(text_row(&props, "Designator"), Some("R42"));
    assert_eq!(text_row(&props, "Comment"), Some("4.7k"));
    assert_eq!(text_row(&props, "Description"), Some("Precision resistor"));
    assert_eq!(text_row(&props, "Value"), Some("4.7k 1%"));
}

/// Retracing or branching off an existing schematic wire trims collinear overlap so no duplicate
/// wire segments or spurious junction dots appear (#57), and schematic connection_near does not
/// snap off-grid along the middle of a wire (#35).
#[test]
fn retracing_and_branching_wires_avoids_spurious_junctions_and_off_grid_wire_snap() {
    let none = Clipboard::default();
    let mut sheet = Editor::create(Path::new("Branch.SchDoc")).unwrap();
    let wire = |points: &[[f64; 2]]| Edit::Place {
        item: NewItem {
            kind: ItemKind::Wire,
            points: points.to_vec(),
            motions: Vec::new(),
            fields: Vec::new(),
        },
    };
    sheet
        .apply(0, &wire(&[[1000.0, 1000.0], [2000.0, 1000.0]]), &none)
        .unwrap();
    let page = sheet.pages()[0].clone();
    // Schematic connection_near snaps to wire endpoint, NOT arbitrary midpoint along the wire (#35).
    assert!(
        page.connection_near([1010.0, 1000.0], 40.0, None, None)
            .is_some()
    );
    assert!(
        page.connection_near([1500.0, 1010.0], 40.0, None, None)
            .is_none()
    );

    // 1. Drawing directly along the existing wire adds no wire and 0 junction dots (#57).
    sheet
        .apply(0, &wire(&[[1200.0, 1000.0], [1800.0, 1000.0]]), &none)
        .unwrap();
    assert_eq!(objects(&sheet.pages()[0], "Wire").len(), 1);
    assert_eq!(objects(&sheet.pages()[0], "Junction").len(), 0);

    // 2. Starting mid-wire, retracing right, then turning up creates ONLY 1 junction at the branch (#57).
    sheet
        .apply(
            0,
            &wire(&[[1300.0, 1000.0], [1600.0, 1000.0], [1600.0, 1500.0]]),
            &none,
        )
        .unwrap();
    assert_eq!(objects(&sheet.pages()[0], "Wire").len(), 2);
    assert_eq!(objects(&sheet.pages()[0], "Junction").len(), 1);
}

/// A wire that leaves a wire and comes back to it is left out, unless something else is connected to it (#57).
#[test]
fn loops_that_connect_nothing_new_are_left_out() {
    let none = Clipboard::default();
    let item = |kind, points: &[[f64; 2]]| NewItem {
        kind,
        points: points.to_vec(),
        motions: Vec::new(),
        fields: Vec::new(),
    };
    let wire = |points: &[[f64; 2]]| item(ItemKind::Wire, points);
    let around = wire(&[
        [1200.0, 1000.0],
        [1200.0, 1500.0],
        [1800.0, 1500.0],
        [1800.0, 1000.0],
    ]);
    // The wires and dots on a sheet with a straight wire and something else, after drawing around.
    let after = |others: &[NewItem], drawn: &dyn Fn(NewItem) -> Edit| {
        let mut sheet = Editor::create(Path::new("Loop.SchDoc")).unwrap();
        let line = wire(&[[1000.0, 1000.0], [2000.0, 1000.0]]);
        for item in [line].iter().chain(others).cloned() {
            sheet.apply(0, &Edit::Place { item }, &none).unwrap();
        }
        let before = objects(&sheet.pages()[0], "Wire").len();
        sheet.apply(0, &drawn(around.clone()), &none).unwrap();
        let page = &sheet.pages()[0];
        (
            objects(page, "Wire").len() - before,
            objects(page, "Junction").len(),
        )
    };
    let optimized = |item| Edit::Place { item };
    let as_drawn = |item| Edit::PlaceAsDrawn { item };
    assert_eq!(after(&[], &optimized), (0, 0));
    assert_eq!(after(&[], &as_drawn), (1, 2));
    // What is on the wire itself doesn't need the loop, and neither does a wire that only crosses it.
    let label = |x, y| item(ItemKind::NetLabel, &[[x, y]]);
    assert_eq!(after(&[label(1500.0, 1000.0)], &optimized), (0, 0));
    let crossing = wire(&[[1500.0, 1200.0], [1500.0, 1800.0]]);
    assert_eq!(after(&[crossing], &optimized), (0, 0));
    // Each of these is connected to the loop.
    assert_eq!(after(&[label(1500.0, 1500.0)], &optimized).0, 1);
    let power = item(ItemKind::PowerPort, &[[1200.0, 1300.0]]);
    assert_eq!(after(&[power], &optimized).0, 1);
    let ends_there = wire(&[[1500.0, 1500.0], [1500.0, 1800.0]]);
    assert_eq!(after(&[ends_there], &optimized), (1, 3));
    let at_corner = wire(&[[1000.0, 1500.0], [1200.0, 1500.0]]);
    assert_eq!(after(&[at_corner], &optimized).0, 1);
    let entry = item(ItemKind::BusEntry, &[[1800.0, 1300.0], [1900.0, 1400.0]]);
    assert_eq!(after(&[entry], &optimized).0, 1);
}

/// Reset Parts Designators On Paste resets pasted designators to `prefix?` (#53), Smart Paste
/// skips existing designators when auto-numbering (#54), and duplicate_designators flags conflicts (#52).
#[test]
fn paste_reset_smart_paste_skip_existing_and_duplicate_designators_check() {
    let none = Clipboard::default();
    let mut library = Editor::create(Path::new("Res.SchLib")).unwrap();
    library
        .apply(
            0,
            &Edit::Rename {
                name: "RES".to_owned(),
            },
            &none,
        )
        .unwrap();
    let chosen = library.library_part(0).unwrap();

    let mut sheet = Editor::create(Path::new("Designators.SchDoc")).unwrap();
    let place_r = |name: &str, x: f64| Edit::PlacePart {
        part: 1,
        motions: vec![Motion::Move { by: [x, 1000.0] }],
        fields: vec![(
            "Designator".to_owned(),
            engine::Value::Text(name.to_owned()),
        )],
    };
    let r1 = sheet
        .apply(0, &place_r("R1", 1000.0), &chosen)
        .unwrap()
        .objects[0];
    sheet.apply(0, &place_r("R2", 2000.0), &chosen).unwrap();

    // #53: Paste with reset_designators turns R1 -> R? while leaving original R1 untouched.
    let copied = sheet.copy(0, &[r1]).unwrap();
    let reset_paste = Edit::Paste {
        motions: vec![Motion::Move { by: [0.0, 500.0] }],
        reset_designators: true,
    };
    let pasted = sheet.apply(0, &reset_paste, &copied).unwrap().objects[0];
    assert_eq!(sheet.pages()[0].object(pasted).unwrap().name, "R?");
    sheet.undo().unwrap();

    // #54: Smart Paste 3 components with step 1 when R1 and R2 exist creates R3, R4, R5 (no duplicates).
    let smart = Edit::SmartPaste {
        how: engine::SmartPaste {
            kinds: vec!["Part".to_owned()],
            lines: Vec::new(),
            paste_as: engine::PasteAs::Themselves,
            sort: engine::SortOrder::Location,
            names: engine::SignalNames::Keep,
            port_width: engine::PortWidth::Default,
            wire_length: 200.0,
            array: Some(engine::PasteArray {
                columns: 3,
                rows: 1,
                spacing: [500.0, 0.0],
                increment: engine::Increment::HorizontalFirst,
                step: 1,
                remove_zeros: false,
            }),
        },
        motions: vec![Motion::Move { by: [0.0, 1000.0] }],
    };
    sheet.apply(0, &smart, &copied).unwrap();
    let mut names: Vec<_> = sheet.pages()[0]
        .objects
        .iter()
        .filter(|o| o.kind == "Part")
        .map(|o| o.name.clone())
        .collect();
    names.sort();
    assert_eq!(names, vec!["R1", "R2", "R3", "R4", "R5"]);

    // #52: Duplicate R1 is detected by duplicate_designators.
    sheet
        .apply(
            0,
            &Edit::Paste {
                motions: vec![Motion::Move { by: [0.0, 2000.0] }],
                reset_designators: false,
            },
            &copied,
        )
        .unwrap();
    let bytes = sheet.to_bytes().unwrap();
    let dir = std::env::temp_dir().join(format!("altidumb-dup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sch_path = dir.join("Designators.SchDoc");
    let prj_path = dir.join("Test.PrjPcb");
    std::fs::write(&sch_path, &bytes).unwrap();
    std::fs::write(
        &prj_path,
        "[Design]\nVersion=1.0\n\n[Document1]\nDocumentPath=Designators.SchDoc\n",
    )
    .unwrap();
    let doc = std::sync::Arc::new(engine::Document::from_pages(
        &sch_path,
        engine::Kind::Schematic,
        sheet.pages().to_vec(),
    ));
    let project = engine::Project::open(&prj_path).unwrap();
    let netlist = engine::compile(&project, |_| Some(doc.clone()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(engine::duplicate_designators(&netlist), vec!["R1"]);
}

/// The names of the nets of all wires, in the order of the file.
fn wire_nets(editor: &Editor) -> Vec<String> {
    let page = &editor.pages()[0];
    let wires = objects(page, "Wire").into_iter();
    wires
        .map(|o| page.objects[o as usize].name.clone())
        .collect()
}

fn label(name: &str, at: [f64; 2]) -> Edit {
    named(ItemKind::NetLabel, "Text", name, &[at])
}

/// Two level wires, and a branch down from the lower one to a port (#58).
fn branch() -> Editor {
    sheet_of([
        place(ItemKind::Wire, &[[1000.0, 1500.0], [2000.0, 1500.0]]),
        label("DATA", [1100.0, 1500.0]),
        place(ItemKind::Wire, &[[1000.0, 2000.0], [2000.0, 2000.0]]),
        label("CLK", [1100.0, 2000.0]),
        place(ItemKind::Wire, &[[1500.0, 1500.0], [1500.0, 1200.0]]),
    ])
}

fn drag(editor: &mut Editor, object: u32, by: [f64; 2]) -> Result<(), engine::Error> {
    let edit = transform(vec![object], Motion::Move { by }, true);
    editor.apply(0, &edit, &Clipboard::default()).map(|_| ())
}

/// A branch that is dragged up to another wire used to leave its own, and to join that one (#58).
#[test]
fn a_dragged_branch_stays_on_its_net() {
    let mut editor = branch();
    let original = streams(editor.to_bytes().unwrap());
    assert_eq!(wire_nets(&editor), ["DATA", "CLK", "DATA"]);
    let wire = objects(&editor.pages()[0], "Wire")[2];
    for by in [
        [0.0, 500.0],
        // As far as it is long, so that its other end gets to where it is attached.
        [0.0, 300.0],
        [300.0, 300.0],
        [0.0, 100.0],
        [0.0, -200.0],
        [200.0, 0.0],
        [200.0, 500.0],
        // Past the end of its wire.
        [800.0, -100.0],
    ] {
        let edit = transform(vec![wire], Motion::Move { by }, true);
        let preview = editor.preview(0, &edit, &Clipboard::default()).unwrap();
        drag(&mut editor, wire, by).unwrap();
        assert_eq!(wire_nets(&editor), ["DATA", "CLK", "DATA"], "{by:?}");
        let page = &editor.pages()[0];
        let own = page.scene.bounds_of(|o| o == objects(page, "Wire")[2]);
        assert!(
            own.is_some() && preview.scene.bounds_of(|_| true) == own,
            "{by:?}"
        );
        // At the end of its wire, it goes on from there.
        let dots = usize::from(by[0] < 500.0);
        assert_eq!(
            objects(&editor.pages()[0], "Junction").len(),
            dots,
            "{by:?}"
        );
        editor.undo().unwrap();
        assert!(streams(editor.to_bytes().unwrap()) == original, "{by:?}");
    }
    // Its free end would be on the other wire.
    let error = drag(&mut editor, wire, [0.0, 800.0])
        .unwrap_err()
        .to_string();
    assert!(error.contains("connection"), "{error}");
    assert!(streams(editor.to_bytes().unwrap()) == original);
    // Moving it is how to connect it to something else.
    let by = Motion::Move { by: [0.0, 500.0] };
    let edit = transform(vec![wire], by, false);
    editor.apply(0, &edit, &Clipboard::default()).unwrap();
    assert_eq!(wire_nets(&editor), ["DATA", "CLK", "CLK"]);
}

/// A wire that isn't connected to anything yet can be dragged to what it is for.
#[test]
fn loose_wires_connect_when_they_are_dragged() {
    let mut editor = sheet_of([
        place(ItemKind::Wire, &[[1000.0, 2000.0], [2000.0, 2000.0]]),
        label("CLK", [1100.0, 2000.0]),
        place(ItemKind::Wire, &[[1500.0, 1500.0], [1500.0, 1200.0]]),
    ]);
    let wire = objects(&editor.pages()[0], "Wire")[1];
    drag(&mut editor, wire, [0.0, 500.0]).unwrap();
    assert_eq!(wire_nets(&editor), ["CLK", "CLK"]);
}

/// Wires that end on a dragged one follow it, and its own label comes along.
#[test]
fn what_is_on_a_dragged_wire_follows() {
    let mut editor = sheet_of([
        port("A", [[500.0, 1000.0], [1000.0, 1000.0]]),
        place(ItemKind::Wire, &[[1000.0, 1000.0], [2000.0, 1000.0]]),
        place(ItemKind::Wire, &[[2000.0, 1000.0], [2000.0, 2000.0]]),
        place(ItemKind::Wire, &[[2000.0, 1500.0], [3000.0, 1500.0]]),
        port("B", [[3000.0, 1500.0], [3500.0, 1500.0]]),
        place(ItemKind::Wire, &[[2000.0, 2000.0], [3000.0, 2000.0]]),
        port("C", [[3000.0, 2000.0], [3500.0, 2000.0]]),
        label("N", [2000.0, 1800.0]),
    ]);
    let page = editor.pages()[0].clone();
    let before = ports_by_net(&page);
    assert_eq!(
        before,
        BTreeSet::from([["A", "B", "C"].map(String::from).to_vec()])
    );
    let wire = objects(&page, "Wire")[1];
    for by in [[200.0, 0.0], [-300.0, 0.0], [200.0, 100.0]] {
        drag(&mut editor, wire, by).unwrap();
        let now = editor.pages()[0].clone();
        assert_eq!(ports_by_net(&now), before, "{by:?}");
        // No wires but those that were there, with other lengths.
        assert_eq!(wire_nets(&editor), ["N"; 4], "{by:?}");
        let find = |page: &Page| page.find("Net Label", "N").unwrap();
        let bounds = |page: &Page| page.scene.bounds_of(|o| o == find(page)).unwrap();
        let moved = f64::from(bounds(&now)[0] - bounds(&page)[0]);
        assert!((moved - by[0]).abs() < 0.1, "{by:?} {moved}");
        editor.undo().unwrap();
    }
}

/// Dragging wires of real sheets changes no net. What is shown before the button is let go is what comes out.
#[test]
fn dragged_wires_keep_every_net() {
    let (done, refused) = (AtomicUsize::new(0), AtomicUsize::new(0));
    for_each(|path| {
        let (bytes, mut editor) = open(path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let pins = |page: &Page| -> BTreeMap<u32, BTreeSet<String>> {
            let of = |net: &engine::Net| -> BTreeSet<String> {
                let all = net.objects.iter().map(|o| &page.objects[*o as usize]);
                let firm = all.filter(|o| !matches!(o.kind, "Wire" | "Junction"));
                firm.map(|o| {
                    let owner = o
                        .owner
                        .and_then(|p| page.objects[p as usize].unique_id.clone());
                    format!("{} {} {owner:?} {:?}", o.kind, o.name, o.unique_id)
                })
                .collect()
            };
            let nets = page.nets.iter().enumerate();
            nets.map(|(i, net)| (i as u32, of(net))).collect()
        };
        let sets = |page: &Page| -> BTreeSet<BTreeSet<String>> {
            let all = pins(page).into_values();
            all.filter(|net| net.len() > 1).collect()
        };
        let before = sets(&page);
        let wires = objects(&page, "Wire");
        for &wire in wires.iter().step_by(1 + wires.len() / 12) {
            for by in [[0.0, 100.0], [-200.0, 0.0], [150.0, 250.0]] {
                let edit = transform(vec![wire], Motion::Move { by }, true);
                let preview = editor.preview(0, &edit, &Clipboard::default());
                let preview = preview.map_err(|e| e.to_string())?;
                if drag(&mut editor, wire, by).is_err() {
                    refused.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let now = sets(&editor.pages()[0]);
                if !before.is_subset(&now) {
                    let lost: Vec<_> = before.difference(&now).collect();
                    return Err(format!("wire {wire} by {by:?} changed {lost:?}"));
                }
                if preview.scene.layers.iter().all(|l| l.shapes.is_empty()) {
                    return Err(format!("wire {wire} by {by:?} isn't shown"));
                }
                editor.undo().unwrap();
                done.fetch_add(1, Ordering::Relaxed);
            }
        }
        match streams(editor.to_bytes().unwrap()) == original {
            true => Ok(()),
            false => Err("undo left something".into()),
        }
    });
    let (done, refused) = (done.into_inner(), refused.into_inner());
    println!("{done} drags, and {refused} refused");
    assert!(done > 1000 && refused * 5 < done, "{done} {refused}");
}

/// Wires that only cross stay apart, whatever is put on the crossing (#59).
#[test]
fn labels_connect_no_crossing_wires() {
    let level = || place(ItemKind::Wire, &[[1000.0, 1500.0], [2000.0, 1500.0]]);
    let upright = || place(ItemKind::Wire, &[[1500.0, 1000.0], [1500.0, 2000.0]]);
    let none = Clipboard::default();
    let nets = |editor: &Editor| {
        let page = &editor.pages()[0];
        let wires = objects(page, "Wire").into_iter();
        let nets: Vec<_> = wires.map(|o| page.objects[o as usize].net).collect();
        nets
    };
    let refused = |editor: &mut Editor, edit: &Edit| {
        let before = streams(editor.to_bytes().unwrap());
        let error = editor.apply(0, edit, &none).unwrap_err().to_string();
        assert!(error.contains("TEST"), "{error}");
        assert!(streams(editor.to_bytes().unwrap()) == before);
    };
    let mut editor = sheet_of([level(), upright()]);
    refused(&mut editor, &label("TEST", [1500.0, 1500.0]));
    editor
        .apply(0, &label("TEST", [1100.0, 1500.0]), &none)
        .unwrap();
    let apart = nets(&editor);
    assert_ne!(apart[0], apart[1]);
    let own = objects(&editor.pages()[0], "Net Label")[0];
    for keep in [false, true] {
        let by = Motion::Move { by: [400.0, 0.0] };
        refused(&mut editor, &transform(vec![own], by, keep));
        // Next to it there is no doubt.
        let by = Motion::Move { by: [300.0, 0.0] };
        editor
            .apply(0, &transform(vec![own], by, keep), &none)
            .unwrap();
        assert_eq!(nets(&editor), apart);
        editor.undo().unwrap();
    }
    // Nor does a wire that is drawn or moved across a label join the one that the label is on.
    let mut editor = sheet_of([level(), label("TEST", [1500.0, 1500.0])]);
    refused(&mut editor, &upright());
    let aside = place(ItemKind::Wire, &[[1600.0, 1000.0], [1600.0, 2000.0]]);
    editor.apply(0, &aside, &none).unwrap();
    let other = objects(&editor.pages()[0], "Wire")[1];
    let by = Motion::Move { by: [-100.0, 0.0] };
    refused(&mut editor, &transform(vec![other], by, false));
    // With a dot, they are joined already, and it shows.
    let dot = place(ItemKind::Junction, &[[1500.0, 1500.0]]);
    let mut editor = sheet_of([level(), upright(), dot, label("TEST", [1500.0, 1500.0])]);
    let joined = nets(&editor);
    assert!(joined[0].is_some() && joined[0] == joined[1]);
    let dot = objects(&editor.pages()[0], "Junction")[0];
    refused(&mut editor, &Edit::Delete { objects: vec![dot] });
}

/// Parts with many wires are dragged away and back on a sheet with hundreds of them (#29). Nets used to change, wires to
/// old places of labels were added, and the wires stayed tangled.
#[test]
fn parts_dragged_back_have_their_wires_back() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/more/titan");
    let (_, mut editor) = open(&corpus.join("Lattice_ECP5.SchDoc"));
    let page = editor.pages()[0].clone();
    let before = nets(&page);
    // The corners of each wire.
    let shapes = |editor: &Editor| {
        let all = records(&streams(editor.to_bytes().unwrap()));
        let wires = all.iter().filter(|p| number(p, "RECORD") == 27);
        let of = |p: &Params| -> Vec<[i64; 2]> {
            let count = number(p, "LocationCount");
            let at = |n: i64| ["X", "Y"].map(|axis| number(p, &format!("{axis}{n}")));
            (1..=count).map(at).collect()
        };
        wires.map(of).collect::<Vec<_>>()
    };
    let wires = shapes(&editor);
    let none = Clipboard::default();
    let (mut done, mut refused, mut same, mut all) = (0, 0, 0, 0);
    for part in objects(&page, "Part") {
        if editor.followers(&[part]).len() < 8 {
            continue;
        }
        for by in [[0.0, -300.0], [0.0, 500.0], [0.0, -2000.0], [200.0, 100.0]] {
            let back = [-by[0], -by[1]];
            let mut steps = 0;
            for by in [by, back] {
                let edit = transform(vec![part], Motion::Move { by }, true);
                if editor.apply(0, &edit, &none).is_err() {
                    break;
                }
                steps += 1;
                let now = nets(&editor.pages()[0]);
                assert!(now == before, "{part} by {by:?} changed a net");
                assert_eq!(shapes(&editor).len(), wires.len(), "{part} by {by:?}");
            }
            if steps == 2 {
                let now = shapes(&editor);
                let is_same = now.iter().zip(&wires).filter(|(a, b)| a == b).count();
                println!(
                    "{part} by {by:?}: {} of {} wires differ",
                    wires.len() - is_same,
                    wires.len()
                );
                let other = wires.len() - is_same;
                assert!(
                    other <= 12,
                    "{part} by {by:?} left {other} wires in another shape"
                );
                same += is_same;
                all += wires.len();
                done += 1;
            } else {
                refused += 1;
            }
            for _ in 0..steps {
                editor.undo().unwrap();
            }
        }
    }
    println!("{done} there and back, {refused} refused, {same} of {all} wires as before");
    assert!(done >= 25 && refused <= 6, "{done} done, {refused} refused");
    assert!(same * 100 >= all * 99, "{same} of {all}");
}

/// Turning a part on its spot swaps its pins, so wires have to cross. It either keeps every net or is refused.
#[test]
fn turned_parts_keep_their_nets_or_stay() {
    let (done, refused) = (AtomicUsize::new(0), AtomicUsize::new(0));
    for_each(|path| {
        let (_, mut editor) = open(path);
        let page = editor.pages()[0].clone();
        let before = nets(&page);
        for part in objects(&page, "Part").into_iter().step_by(4) {
            let Some(b) = page.scene.bounds_of(|o| o == part) else {
                continue;
            };
            let middle = |i: usize| (f64::from(b[i] + b[i + 2]) / 200.0).round() * 100.0;
            let around = [middle(0), middle(1)];
            let turn = Motion::Turn {
                quarters: 1,
                around,
            };
            for motion in [turn, Motion::FlipX { around }] {
                let edit = transform(vec![part], motion, true);
                match editor.apply(0, &edit, &Clipboard::default()) {
                    Ok(_) => {
                        let now = nets(&editor.pages()[0]);
                        let lost = before.keys().filter(|net| !now.contains_key(*net));
                        let lost = lost.count();
                        if lost > 0 {
                            return Err(format!("{motion:?} of {part} changed {lost} nets"));
                        }
                        done.fetch_add(1, Ordering::Relaxed);
                        editor.undo().map_err(|e| e.to_string())?;
                    }
                    Err(e) if e.to_string().contains("connection") => {
                        refused.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
        Ok(())
    });
    let (done, refused) = (done.into_inner(), refused.into_inner());
    println!("{done} turns, and {refused} refused");
    assert!(done > 400 && refused * 7 < done);
}

/// A pin of a placed part can't go anywhere by itself. It takes the part and its wires along, and no net changes (#29).
#[test]
fn a_dragged_pin_takes_its_part_along() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/more/titan");
    let (_, mut editor) = open(&corpus.join("Lattice_ECP5.SchDoc"));
    let page = editor.pages()[0].clone();
    let before = nets(&page);
    let pin = objects(&page, "Pin")
        .into_iter()
        .find(|pin| {
            let part = page.objects[*pin as usize].owner;
            part.is_some_and(|part| editor.followers(&[part]).len() >= 8)
        })
        .unwrap();
    let part = page.objects[pin as usize].owner.unwrap();
    let mut results = Vec::new();
    for object in [pin, part] {
        let edit = transform(vec![object], Motion::Move { by: [0.0, -300.0] }, true);
        editor.apply(0, &edit, &Clipboard::default()).unwrap();
        assert!(nets(&editor.pages()[0]) == before);
        results.push(streams(editor.to_bytes().unwrap()));
        editor.undo().unwrap();
    }
    assert!(results[0] == results[1]);
}
