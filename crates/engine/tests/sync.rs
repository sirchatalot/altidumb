//! Updates boards from their schematics.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use altium_io::{Layout, Records};
use common::streams;
use engine::{
    BackChange, BackKind, Change, Clipboard, Document, Edit, Editor, FootprintLibraries,
    PartUpdate, Project, Wanted, back_changes, compile, wanted,
};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

fn schematic(name: &str) -> (Project, Vec<Wanted>) {
    let project = Project::open(&corpus().join(name)).unwrap();
    let netlist = compile(&project, |path| Document::open(path).ok().map(Arc::new));
    let wanted = wanted(&project.options, &netlist);
    (project, wanted)
}

fn board(name: &str) -> Editor {
    let path = corpus().join(name);
    Editor::open(&path, std::fs::read(&path).unwrap())
        .unwrap()
        .unwrap()
}

/// How many changes there are of each kind.
fn count(changes: &[Change]) -> BTreeMap<String, usize> {
    let mut kinds = BTreeMap::new();
    for change in changes {
        let text = format!("{change:?}");
        let name = text.split([' ', '{']).next().unwrap().to_owned();
        *kinds.entry(name).or_default() += 1;
    }
    kinds
}

fn libraries(project: &Project) -> FootprintLibraries {
    // All the samples' libraries, because projects don't list every one they use.
    let mut paths: Vec<_> = project.documents.iter().map(|d| d.path.clone()).collect();
    paths.extend(common::libraries("PcbLib"));
    paths.extend(common::libraries("IntLib"));
    FootprintLibraries::new(paths.into_iter().filter(|p| p.exists()))
}

/// Makes the changes that can be made, and gives those that lack a footprint.
fn update(
    board: &mut Editor,
    changes: Vec<Change>,
    libraries: &mut FootprintLibraries,
) -> Vec<String> {
    let mut missing = Vec::new();
    let (mut kept, mut footprints) = (Vec::new(), Vec::new());
    for change in changes {
        if let Some((name, library)) = change.footprint() {
            match libraries.find(name, library) {
                Some(found) => footprints.push(Some(found)),
                None => {
                    missing.push(name.to_owned());
                    continue;
                }
            }
        }
        kept.push(change);
    }
    let edit = Edit::Synchronize { changes: kept };
    board
        .apply(0, &edit, &Clipboard::with_footprints(footprints))
        .unwrap();
    missing
}

const PROJECTS: [(&str, &str); 4] = [
    (
        "lorabug/LoRaBugBoard.PrjPcb",
        "lorabug/PCBFireflyCaseV4.PcbDoc",
    ),
    ("odrive/v2/Inverter.PrjPcb", "odrive/v2/Inverter.PcbDoc"),
    ("odrive/v3/two_ax_PCB.PrjPcb", "odrive/v3/PCB.PcbDoc"),
    (
        "snes-tap/altium/maxout_conn.PrjPcb",
        "snes-tap/altium/maxout_conn.PcbDoc",
    ),
];

#[test]
fn boards_can_catch_up_with_their_schematics() {
    for (project, name) in PROJECTS {
        let (project, wanted) = schematic(project);
        let mut board = board(name);
        let before = streams(board.to_bytes().unwrap());
        let changes = board.compare_with(&wanted).unwrap();
        println!("{name}: {} parts, {:?}", wanted.len(), count(&changes));
        // These boards are up to date but for names, or nearly.
        let is_big = |c: &&Change| {
            matches!(
                c,
                Change::AddComponent { .. } | Change::RemoveComponent { .. }
            )
        };
        assert!(
            changes.iter().filter(is_big).count() < 2,
            "{:?}",
            count(&changes)
        );
        let missing = update(&mut board, changes, &mut libraries(&project));
        let left = board.compare_with(&wanted).unwrap();
        // Only a part without a footprint can stay behind.
        assert!(
            left.len() == missing.len(),
            "{missing:?}: {:?}",
            count(&left)
        );
        board.undo().unwrap();
        assert!(
            streams(board.to_bytes().unwrap()) == before,
            "{name} isn't as it was"
        );
    }
}

#[test]
fn an_empty_board_is_filled_from_the_schematic() {
    for (project, name) in PROJECTS {
        let (project, wanted) = schematic(project);
        let mut board = Editor::create(Path::new("New.PcbDoc")).unwrap();
        let changes = board.compare_with(&wanted).unwrap();
        println!("{name}: {:?}", count(&changes));
        let start = std::time::Instant::now();
        let missing = update(&mut board, changes, &mut libraries(&project));
        let names: BTreeSet<_> = missing.iter().collect();
        println!(
            "   {:?}, missing {} of {}: {names:?}",
            start.elapsed(),
            missing.len(),
            wanted.len()
        );
        let left = board.compare_with(&wanted).unwrap();
        let is_missing = |c: &Change| match c {
            Change::AddComponent { wanted } => missing.contains(&wanted.footprint),
            Change::AddPin { component, .. } => component.is_none(),
            _ => false,
        };
        assert!(left.iter().all(is_missing), "{:?}", count(&left));
        assert!(missing.len() * 2 < wanted.len());
        board.to_bytes().unwrap();
    }
}

/// The sheets of a project, open for changes.
type Sheets = BTreeMap<PathBuf, Editor>;

fn open_sheets(project: &Project) -> Sheets {
    let schematics = project.documents.iter();
    let schematics = schematics.filter(|d| d.exists && d.kind == Some(engine::Kind::Schematic));
    let open = |path: &PathBuf| {
        let bytes = std::fs::read(path).unwrap();
        (path.clone(), Editor::open(path, bytes).unwrap().unwrap())
    };
    schematics.map(|d| open(&d.path)).collect()
}

fn compiled(project: &Project, sheets: &Sheets) -> engine::Netlist {
    compile(project, |path| {
        let pages = sheets.get(path)?.pages();
        let kind = engine::Kind::Schematic;
        Some(Arc::new(Document::from_pages(path, kind, pages)))
    })
}

/// Makes changes on the sheets, each of those in one step, and gives those that can't be made.
fn take_over(sheets: &mut Sheets, changes: Vec<BackChange>) -> Vec<BackChange> {
    let (left, possible): (Vec<_>, Vec<_>) = changes.into_iter().partition(|c| c.problem.is_some());
    let mut parts: BTreeMap<PathBuf, Vec<PartUpdate>> = BTreeMap::new();
    for (path, part) in possible.into_iter().flat_map(|c| c.parts) {
        parts.entry(path).or_default().push(part);
    }
    for (path, parts) in parts {
        let sheet = sheets.get_mut(&path).unwrap();
        let edit = Edit::UpdateParts { parts };
        sheet.apply(0, &edit, &Clipboard::default()).unwrap();
    }
    left
}

fn is_text(change: &&Change) -> bool {
    matches!(
        change,
        Change::Designator { .. } | Change::Comment { .. } | Change::Footprint { .. }
    )
}

/// What differs between a board and its sheets is gone once the sheets have taken it over, and so is
/// what was changed on the sheets before.
#[test]
fn sheets_can_catch_up_with_their_board() {
    let (mut taken, mut restored, mut repeated) = (0, 0, 0);
    for (project, name) in PROJECTS {
        let project = Project::open(&corpus().join(project)).unwrap();
        let mut sheets = open_sheets(&project);
        let board = board(name);
        // Those that only have their name in common with the board are lost when that changes.
        let first = wanted(&project.options, &compiled(&project, &sheets));
        let links = board.compare_with(&first).unwrap().into_iter();
        let links: BTreeSet<String> = links
            .filter_map(|c| match c {
                Change::Link { target, .. } => Some(target.designator),
                _ => None,
            })
            .collect();
        let compare = |sheets: &Sheets| {
            let netlist = compiled(&project, sheets);
            let wanted = wanted(&project.options, &netlist);
            let mut changes = board.compare_with(&wanted).unwrap();
            changes.retain(|c| is_text(&c));
            back_changes(&netlist, &project.options, &changes)
        };
        let changes = compare(&sheets);
        let count = changes.len();
        let left = take_over(&mut sheets, changes);
        taken += count - left.len();
        let after = compare(&sheets);
        assert!(
            after.iter().all(|c| c.problem.is_some()),
            "{name}: {after:?}"
        );
        assert_eq!(after.len(), left.len(), "{name}");

        // Some parts of each sheet get other texts, which the board then takes back.
        // Without case, because boards have some names of footprints in capitals.
        let bytes = |sheets: &Sheets| -> Vec<Vec<u8>> {
            let all = sheets.values().map(|s| streams(s.to_bytes().unwrap()));
            all.flat_map(|s| s.into_values().map(|v| v.to_ascii_uppercase()))
                .collect()
        };
        let before = bytes(&sheets);
        let netlist = compiled(&project, &sheets);
        let mut uses: BTreeMap<(usize, u32), usize> = BTreeMap::new();
        for part in &netlist.parts {
            let document = netlist.sheets[part.sheet].document;
            *uses.entry((document, part.object)).or_default() += 1;
        }
        let wanted = wanted(&project.options, &netlist);
        let mut changed = 0;
        let mut done = BTreeSet::new();
        for (i, own) in wanted
            .iter()
            .filter(|w| !w.footprint.is_empty())
            .enumerate()
        {
            let parts = netlist
                .parts
                .iter()
                .filter(|p| p.designator == own.designator);
            let parts: Vec<_> = parts.collect();
            let place = |p: &engine::PartInstance| (netlist.sheets[p.sheet].document, p.object);
            let is_loose = links.contains(&own.designator);
            if i % 9 != 0
                || is_loose
                // Texts with other letters are in a record twice, which can change their order.
                || !own.comment.is_ascii()
                || own.comment.is_empty()
                // In another channel.
                || !parts.iter().all(|p| done.insert(place(p)))
            {
                continue;
            }
            repeated += usize::from(parts.iter().any(|p| uses[&place(p)] > 1));
            for part in parts {
                let (document, object) = place(part);
                let (path, file) = &netlist.documents[document];
                let record = file.pages[0].objects[object as usize].record.unwrap();
                let update = PartUpdate {
                    record,
                    designator: Some(format!("ZZ{i}")),
                    comment: Some("Something else".to_owned()),
                    footprint: Some("NOTHING".to_owned()),
                    ..PartUpdate::default()
                };
                let edit = Edit::UpdateParts {
                    parts: vec![update],
                };
                let sheet = sheets.get_mut(path).unwrap();
                sheet.apply(0, &edit, &Clipboard::default()).unwrap();
            }
            changed += 1;
        }
        let changes = compare(&sheets);
        let possible = changes.iter().filter(|c| c.problem.is_none()).count();
        assert_eq!(possible, 3 * changed, "{name}");
        take_over(&mut sheets, changes);
        assert!(
            bytes(&sheets) == before,
            "{name}: the sheets aren't as they were"
        );
        restored += changed;
    }
    println!("{taken} differences taken over, {restored} parts restored, {repeated} in channels");
    assert!(taken > 0 && restored > 20 && repeated > 3);
}

/// A sheet that repeats is one file, so it can only take over what all its channels have.
#[test]
fn channels_have_to_agree() {
    let (project, name) = PROJECTS[1];
    let project = Project::open(&corpus().join(project)).unwrap();
    let netlist = compile(&project, |path| Document::open(path).ok().map(Arc::new));
    let wanted = wanted(&project.options, &netlist);
    let mut board = board(name);
    let own = |c: &BackChange| c.kind == BackKind::Comment && c.to == "Something else";
    let compare = |board: &Editor| {
        let changes = board.compare_with(&wanted).unwrap();
        let found = back_changes(&netlist, &project.options, &changes);
        found.into_iter().filter(own).collect::<Vec<_>>()
    };
    // Parts that are the same one on their sheet.
    let mut channels: BTreeMap<_, Vec<&String>> = BTreeMap::new();
    for part in &netlist.parts {
        let place = (netlist.sheets[part.sheet].document, part.object);
        channels.entry(place).or_default().push(&part.designator);
    }
    let channels = channels.into_values().filter(|names| names.len() > 1);
    let mut count = 0;
    for names in channels.step_by(12) {
        let page = &board.pages()[0];
        let number = |name: &&String| {
            let mut parts = page.objects.iter().filter(|o| o.kind == "Component");
            parts.position(|o| o.name == **name)
        };
        let numbers: Option<Vec<_>> = names.iter().map(number).collect();
        let Some(numbers) = numbers else { continue };
        let all = names.len();
        for (i, (component, designator)) in numbers.into_iter().zip(names).enumerate() {
            let change = Change::Comment {
                target: engine::Target {
                    component,
                    designator: designator.clone(),
                },
                from: String::new(),
                to: "Something else".to_owned(),
            };
            let changes = vec![change];
            let edit = Edit::Synchronize { changes };
            board.apply(0, &edit, &Clipboard::default()).unwrap();
            let found = compare(&board);
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found[0].settles.len(), i + 1);
            assert_eq!(found[0].problem.is_some(), i + 1 < all, "{found:?}");
        }
        for _ in 0..all {
            board.undo().unwrap();
        }
        count += 1;
    }
    println!("{count} parts in several channels");
    assert!(count > 3);
}

/// What is done to some parts of the sheets, which the board then takes back.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Swap {
    Pins,
    Labels,
    Parts,
}

type Updates = Vec<(PathBuf, PartUpdate)>;

/// Which part each component of a sheet shows, by record, and where the pins of all of them are.
type Shown = BTreeMap<u32, (i32, BTreeMap<i32, BTreeSet<[String; 4]>>)>;

fn shown_parts(path: &Path) -> Shown {
    let streams = streams(std::fs::read(path).unwrap());
    let records = Records::parse(Layout::Blocks, &streams["/FileHeader"]).unwrap();
    let mut shown = Shown::new();
    // The first is the header.
    for (i, record) in records.items.iter().skip(1).enumerate() {
        let Some(fields) = record.params() else {
            continue;
        };
        let get = |key: &str| fields.get(key).unwrap_or_default();
        let number = |key: &str| get(key).trim().parse::<i32>().ok();
        match (number("RECORD"), number("CURRENTPARTID")) {
            (Some(1), Some(part)) => drop(shown.insert(i as u32, (part, BTreeMap::new()))),
            (Some(2), _) => {
                let owner = number("OWNERINDEX").and_then(|o| shown.get_mut(&(o as u32)));
                let (Some((_, pins)), Some(part)) = (owner, number("OWNERPARTID")) else {
                    continue;
                };
                let way = number("PINCONGLOMERATE").unwrap_or_default() & 3;
                let place = [get("LOCATION.X"), get("LOCATION.Y"), get("PINLENGTH")];
                let [x, y, length] = place;
                let place = [x, y, length, way.to_string()];
                pins.entry(part).or_default().insert(place);
            }
            _ => {}
        }
    }
    shown
}

/// Swaps two pins of some parts, or two parts of components that have several.
fn some_swaps(netlist: &engine::Netlist, swap: Swap) -> Vec<Updates> {
    let mut nets = BTreeMap::new();
    for net in &netlist.nets {
        // The others are named after a pin, and get another name if it moves.
        if !net.unnamed {
            let pins = net.pins.iter();
            nets.extend(pins.map(|p| ((p.part, p.object), &net.name)));
        }
    }
    let mut done = BTreeSet::new();
    let mut updates = Vec::new();
    let mut others: Vec<(&str, PathBuf, u32, i32)> = Vec::new();
    for (index, part) in netlist.parts.iter().enumerate() {
        let document = netlist.sheets[part.sheet].document;
        let (path, file) = &netlist.documents[document];
        let page = &file.pages[0];
        let record = page.objects[part.object as usize].record.unwrap();
        if !done.insert((document, record)) {
            continue;
        }
        if swap == Swap::Parts {
            // Only parts that look the same can stand for each other.
            let Some((shown, pins)) = shown_parts(path).remove(&record) else {
                continue;
            };
            let is_same = |other: &(&str, PathBuf, u32, i32)| {
                other.0 == part.designator && pins.get(&other.3) == pins.get(&shown)
            };
            let Some(other) = others.iter().position(is_same) else {
                others.push((&part.designator, path.clone(), record, shown));
                continue;
            };
            let (_, other, from, before) = others.remove(other);
            let show = |record: u32, part: i32| PartUpdate {
                record,
                part: Some(part),
                ..PartUpdate::default()
            };
            let both = [
                (other, show(from, shown)),
                (path.clone(), show(record, before)),
            ];
            updates.push(both.to_vec());
            continue;
        }
        let objects = page.objects.iter().enumerate();
        let pins = objects.filter(|(_, o)| o.owner == Some(part.object) && o.kind == "Pin");
        let pins = pins.filter_map(|(n, o)| Some((nets.get(&(index, n as u32))?, o.record?)));
        let pins: Vec<_> = pins.collect();
        let pairs = pins.as_chunks::<2>().0.iter().filter(|p| p[0].0 != p[1].0);
        let most = if swap == Swap::Labels { 99 } else { 1 };
        let pairs = pairs
            .take(most)
            .map(|p| [(p[0].1, p[1].1), (p[1].1, p[0].1)]);
        for pins in pairs {
            let update = PartUpdate {
                record,
                pins: pins.to_vec(),
                ..PartUpdate::default()
            };
            updates.push(vec![(path.clone(), update)]);
        }
    }
    // Too many at once look like nets with other names.
    let keep = match swap {
        Swap::Pins => 5,
        Swap::Labels => 3,
        Swap::Parts => 1,
    };
    updates.into_iter().step_by(keep).collect()
}

/// Swaps made on the sheets are taken back by the board, to the last byte.
#[test]
fn swaps_come_back_to_the_sheets() {
    let mut counts = BTreeMap::new();
    for (project, name) in PROJECTS {
        let mut project = Project::open(&corpus().join(project)).unwrap();
        let board = board(name);
        let bytes = |sheets: &Sheets| -> Vec<_> {
            let all = sheets.values().map(|s| streams(s.to_bytes().unwrap()));
            all.collect()
        };
        for swap in [Swap::Pins, Swap::Labels, Swap::Parts] {
            project.options.swap_by_labels = swap == Swap::Labels;
            project.options.swap_by_pins = swap == Swap::Pins;
            let mut sheets = open_sheets(&project);
            let compare = |sheets: &Sheets| {
                let netlist = compiled(&project, sheets);
                let wanted = wanted(&project.options, &netlist);
                let changes = board.compare_with(&wanted).unwrap();
                let found = back_changes(&netlist, &project.options, &changes);
                let nets = changes.iter().filter(|c| !is_text(c)).count();
                let is_swap = |c: &BackChange| !c.settles.iter().any(|i| is_text(&&changes[*i]));
                (found.into_iter().filter(is_swap).collect::<Vec<_>>(), nets)
            };
            let before = bytes(&sheets);
            let (old, nets) = compare(&sheets);
            assert!(old.is_empty(), "{name}");
            let updates = some_swaps(&compiled(&project, &sheets), swap);
            let count = updates.len();
            for (path, parts) in updates.into_iter().flatten() {
                let sheet = sheets.get_mut(&path).unwrap();
                let edit = Edit::UpdateParts { parts: vec![parts] };
                sheet.apply(0, &edit, &Clipboard::default()).unwrap();
            }
            assert!(count == 0 || bytes(&sheets) != before);
            let (found, _) = compare(&sheets);
            let left = take_over(&mut sheets, found.clone());
            let taken = found.len() - left.len();
            // Nothing else about the nets is different then.
            let settles: usize = left.iter().map(|c| c.settles.len()).sum();
            let (again, after) = compare(&sheets);
            assert_eq!(again.len(), left.len(), "{name} {swap:?}");
            // Many nets of the first have other names on the board already, so that a pin on
            // another net can also be one more net with another name.
            if swap != Swap::Labels || !name.starts_with("lorabug") {
                assert_eq!(after, nets + settles, "{name} {swap:?}");
            }
            if swap == Swap::Labels {
                let is_nets = |c: &&BackChange| c.kind == BackKind::Nets;
                assert_eq!(found.iter().filter(is_nets).count(), taken);
            } else {
                assert_eq!((found.len(), left.len()), (count, 0), "{name} {swap:?}");
                assert!(bytes(&sheets) == before, "{name} {swap:?}");
            }
            *counts.entry(format!("{swap:?}")).or_insert(0) += taken;
        }
    }
    println!("{counts:?}");
    assert!(counts["Pins"] > 50 && counts["Labels"] > 30 && counts["Parts"] > 1);
}

/// This board belongs to its schematic, and Altium has brought them in line. Entries halfway between two steps
/// and `=CurrentFootprint` used to make differences that aren't there.
#[test]
fn a_board_that_altium_updated_has_few_differences() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/oak/DD2090FFC_DepthAI_4-camera_FFC/PCB");
    let project = engine::Project::open(&folder.join("DD2090.PrjPcb")).unwrap();
    let open = |path: &Path| engine::Document::open(path).ok().map(std::sync::Arc::new);
    let netlist = engine::compile(&project, open);
    for name in ["GND", "I2C0_SCL", "I2C0_SDA"] {
        let own = netlist.nets.iter().filter(|n| n.name == name);
        assert_eq!(own.count(), 1, "{name}");
    }
    let (_, board) = common::open_as_it_is(&folder.join("DD2090_4CAM_FFC.PcbDoc"));
    let wanted = engine::wanted(&project.options, &netlist);
    let changes = board.compare_with(&wanted).unwrap();
    // Two connectors were replaced after that.
    for change in &changes {
        let text = format!("{change:?}");
        assert!(text.contains("\"J1\"") || text.contains("\"J3\""), "{text}");
    }
}

/// The comments of these parts are expressions with names in double quotes, such as `="Part Number"`. The boards were
/// updated by Altium Designer, so they have the values that it finds.
#[test]
fn quoted_parameter_names_give_the_comments_of_the_boards() {
    for (project, name, parts, others) in [
        (
            "foxbms-interface/Sources/foxbms2-interface-ltc6820.PrjPcb",
            "foxbms2-interface-ltc6820.PcbDoc",
            95,
            2,
        ),
        (
            "foxbms-slave/Sources/slave-18-ltc6813-1.PrjPcb",
            "slave.PcbDoc",
            591,
            0,
        ),
    ] {
        let project = Path::new("more").join(project);
        if !corpus().join(&project).exists() {
            println!("The server that it comes from was down");
            continue;
        }
        let (_, wanted) = schematic(project.to_str().unwrap());
        let board = board(project.with_file_name(name).to_str().unwrap());
        let changes = board.compare_with(&wanted).unwrap();
        // Two parts just have the text "Comment" on the board.
        let comments: Vec<_> = changes
            .iter()
            .filter_map(|change| match change {
                Change::Comment { from, .. } => Some(from.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(comments, vec!["Comment"; others], "{name}");
        assert_eq!(wanted.len(), parts);
    }
}

/// A sheet and its board, which match.
fn matching() -> (Project, Sheets, Editor) {
    let (project, name) = PROJECTS[1];
    let project = Project::open(&corpus().join(project)).unwrap();
    let sheets = open_sheets(&project);
    let mut board = board(name);
    let wanted = wanted(&project.options, &compiled(&project, &sheets));
    let changes = board.compare_with(&wanted).unwrap();
    update(&mut board, changes, &mut libraries(&project));
    assert_eq!(board.compare_with(&wanted).unwrap(), []);
    (project, sheets, board)
}

/// Problems of changes of which none needs a footprint.
fn problems(board: &Editor, changes: &[Change]) -> Vec<Option<String>> {
    board.problems_of(changes, &[]).unwrap()
}

/// A pin can only go on a net that is there. Before, such a change was left out, and the window said that it was made (#71).
#[test]
fn a_change_without_what_it_needs_has_a_problem() {
    let (project, sheets, board) = matching();
    let mut wanted = wanted(&project.options, &compiled(&project, &sheets));
    let part = wanted.iter_mut().find(|w| w.pads.len() == 2).unwrap();
    let name = part.designator.clone();
    let (pad, net) = part.pads.iter_mut().next().unwrap();
    let pad = pad.clone();
    *net = "QUITE_NEW".to_owned();
    let changes = board.compare_with(&wanted).unwrap();
    let is_pin = |c: &&Change| matches!(c, Change::AddPin { net, .. } if net == "QUITE_NEW");
    let is_net = |c: &&Change| matches!(c, Change::AddNet { name } if name == "QUITE_NEW");
    let pin = changes.iter().find(is_pin).unwrap().clone();
    let net = changes.iter().find(is_net).unwrap().clone();
    assert_eq!(problems(&board, &changes), vec![None; changes.len()]);
    assert_eq!(problems(&board, &[net, pin.clone()]), [None, None]);
    let missing = Some("There is no net QUITE_NEW".to_owned());
    assert_eq!(problems(&board, std::slice::from_ref(&pin)), [missing]);
    // The same for a part that isn't added.
    let Change::AddPin { id, from, .. } = pin else {
        unreachable!();
    };
    let of_new = Change::AddPin {
        component: None,
        id: id + "0",
        pad,
        net: wanted[0].pads.values().next().unwrap().clone(),
        from,
        name: name.clone(),
    };
    let missing = Some(format!("{name} isn't on the board"));
    assert_eq!(problems(&board, &[of_new]), [missing]);
}

/// A connected pin without a pad is a connection that the board doesn't have (#67).
#[test]
fn a_pin_without_a_pad_stays_a_difference() {
    let (project, sheets, mut board) = matching();
    let mut wanted = wanted(&project.options, &compiled(&project, &sheets));
    let part = wanted.iter_mut().find(|w| w.pads.len() == 2).unwrap();
    let (pad, net) = part.pads.pop_last().unwrap();
    part.pads.insert("77".to_owned(), net.clone());
    let name = part.designator.clone();
    let changes = board.compare_with(&wanted).unwrap();
    let pin = |c: &Change| matches!(c, Change::AddPin { pad, .. } if pad == "77");
    let at = changes.iter().position(pin).expect("the pin isn't listed");
    let problem = format!("The footprint of {name} has no pad 77");
    assert_eq!(problems(&board, &changes)[at], Some(problem));
    let old = |c: &Change| matches!(c, Change::RemovePin { pad: p, .. } if *p == pad);
    assert!(changes.iter().any(old), "{changes:?}");
    update(&mut board, changes, &mut libraries(&project));
    let left = board.compare_with(&wanted).unwrap();
    assert!(left.iter().any(pin), "it isn't settled by being tried");
}

fn rename(sheets: &mut Sheets, from: &str, to: &str) {
    for sheet in sheets.values_mut() {
        let page = sheet.pages()[0].clone();
        let mut all = page.objects.iter();
        let found = all.position(|o| o.kind == "Designator" && o.name == from);
        let Some(object) = found else { continue };
        let edit = Edit::Set {
            objects: vec![object as u32],
            record: None,
            key: "Text".into(),
            value: engine::Value::Text(to.into()),
        };
        sheet.apply(0, &edit, &Clipboard::default()).unwrap();
        return;
    }
    panic!("there is no {from}");
}

fn quantity(netlist: &engine::Netlist) -> usize {
    let lines = engine::bill_of_materials(netlist, None);
    lines.iter().map(|l| l.quantity).sum()
}

/// Two parts without a name were taken for one, and the other went from the board (#70). `R1` and `R01` are two parts
/// everywhere (#74).
#[test]
fn parts_are_told_apart_by_all_of_their_name() {
    let (project, sheets, mut board) = matching();
    let first = compiled(&project, &sheets);
    let count = quantity(&first);
    let names: BTreeSet<_> = first.parts.iter().map(|p| p.designator.clone()).collect();
    let mut resistors = names.iter().filter(|n| n.starts_with('R'));
    let (a, b) = (resistors.next().unwrap(), resistors.next().unwrap());

    let mut nameless = open_sheets(&project);
    rename(&mut nameless, a, "");
    let found = compiled(&project, &nameless);
    let texts = |n| -> Vec<String> {
        let found = engine::check(&project.options, n).into_iter();
        found
            .map(|v| v.text)
            .filter(|t| t.contains("Un-Designated"))
            .collect()
    };
    assert_eq!(texts(&found).len(), 1);
    assert_eq!(engine::obstacle(&found), None, "one can't be mixed up");
    rename(&mut nameless, b, "");
    let found = compiled(&project, &nameless);
    assert_eq!(texts(&found).len(), 2);
    assert_eq!(quantity(&found), count, "both are bought");
    assert_eq!(
        engine::parts_of(&found).len(),
        engine::parts_of(&first).len()
    );
    let obstacle = engine::obstacle(&found).unwrap();
    assert!(
        obstacle.starts_with("Parts without a designator: "),
        "{obstacle}"
    );

    let mut zeros = sheets;
    let other = a.replacen('R', "R0", 1);
    rename(&mut zeros, b, &other);
    let found = compiled(&project, &zeros);
    assert_eq!(engine::obstacle(&found), None);
    assert_eq!(quantity(&found), count);
    let wanted = wanted(&project.options, &found);
    let changes = board.compare_with(&wanted).unwrap();
    let removed = |c: &Change| matches!(c, Change::RemoveComponent { .. });
    assert!(!changes.iter().any(removed), "{changes:?}");
    update(&mut board, changes, &mut libraries(&project));
    assert_eq!(board.compare_with(&wanted).unwrap(), []);
    rename(&mut zeros, &other, a);
    let same = engine::obstacle(&compiled(&project, &zeros)).unwrap();
    assert!(
        same.starts_with("Duplicate schematic designators"),
        "{same}"
    );
}

/// Without one of its sheets, a project would take parts and nets off the board (#68).
#[test]
fn a_sheet_that_cannot_be_read_stops_the_update() {
    let (mut project, sheets, _) = matching();
    assert_eq!(engine::incomplete(&compiled(&project, &sheets)), None);
    let lost = project
        .documents
        .iter()
        .position(|d| sheets.contains_key(&d.path));
    let lost = lost.unwrap();
    let name = project.documents[lost].name.clone();
    let name = name.rsplit(['\\', '/']).next().unwrap();
    let mut rest = sheets;
    rest.remove(&project.documents[lost].path);
    for (exists, text) in [(true, "can't be read"), (false, "isn't there")] {
        project.documents[lost].exists = exists;
        let found = compiled(&project, &rest);
        let obstacle = engine::obstacle(&found).unwrap();
        assert!(obstacle.contains(name), "{obstacle}");
        assert_eq!(engine::incomplete(&found), Some(obstacle));
        let first = &engine::check(&project.options, &found)[0];
        assert_eq!(first.level, engine::Level::Error);
        let errors = engine::check(&project.options, &found);
        let wanted = format!("The sheet {name} {text}");
        assert!(errors.iter().any(|v| v.text == wanted), "{errors:?}");
    }
    // Taking it out of the project says that it is meant.
    project.documents.remove(lost);
    assert_eq!(engine::incomplete(&compiled(&project, &rest)), None);
}
