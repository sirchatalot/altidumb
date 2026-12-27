//! Compares the nets traced from a schematic with those stored in the board made from it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use engine::{Document, Page};

fn open(name: &str) -> Document {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    assert!(
        corpus.is_dir(),
        "no sample files: run scripts/fetch-corpus.sh"
    );
    Document::open(&corpus.join(name)).unwrap()
}

/// The pins of each net with at least two, such as `R1-2`.
fn nets(page: &Page) -> BTreeMap<String, BTreeSet<String>> {
    let pins = |objects: &[u32]| -> BTreeSet<String> {
        let objects = objects.iter().filter_map(|&o| page.object(o));
        objects
            .filter(|o| o.kind == "Pin" || o.kind == "Pad")
            .map(|o| o.name.clone())
            .collect()
    };
    let nets = page.nets.iter().map(|n| (n.name.clone(), pins(&n.objects)));
    nets.filter(|(_, pins)| pins.len() > 1).collect()
}

/// Lists the nets that differ, leaving out pins that only one file has.
fn compare(sheet: &str, board: &str) -> (usize, Vec<String>) {
    let (sheet, board) = (open(sheet), open(board));
    let (sheet, board) = (&sheet.pages[0], &board.pages[0]);
    let names = |page: &Page, kind| -> BTreeSet<String> {
        page.objects
            .iter()
            .filter(|o| o.kind == kind)
            .map(|o| o.name.clone())
            .collect()
    };
    let (pins, pads) = (names(sheet, "Pin"), names(board, "Pad"));
    let shared = |found: BTreeSet<String>| -> BTreeSet<String> {
        found
            .into_iter()
            .filter(|name| pins.contains(name) && pads.contains(name))
            .collect()
    };
    let (mut traced, stored) = (nets(sheet), nets(board));
    let (mut count, mut wrong) = (0, Vec::new());
    for (name, pins) in stored {
        let pins = shared(pins);
        if pins.len() < 2 {
            continue;
        }
        count += 1;
        let found = shared(traced.remove(&name).unwrap_or_default());
        if found != pins {
            let missing: Vec<_> = pins.difference(&found).collect();
            let extra: Vec<_> = found.difference(&pins).collect();
            wrong.push(format!("{name}: missing {missing:?}, extra {extra:?}"));
        }
    }
    (count, wrong)
}

#[test]
fn single_sheet_projects_match_their_boards() {
    for (sheet, board, differ) in [
        // The CAN pins really are swapped between these two files.
        (
            "usb2can/circuit/USB2CAN.SchDoc",
            "usb2can/circuit/USB2CAN.PcbDoc",
            &["CAN0_N", "CAN0_P", "CAN1_N", "CAN1_P"][..],
        ),
        (
            "snes-tap/altium/maxout_conn.SchDoc",
            "snes-tap/altium/maxout_conn.PcbDoc",
            &[],
        ),
        (
            "altiumsharp/TestData/SPI Isolator.SchDoc",
            "altiumsharp/TestData/SPI Isolator.PcbDoc",
            &[],
        ),
    ] {
        let (count, wrong) = compare(sheet, board);
        println!("{board}: {} of {count} nets match", count - wrong.len());
        let names: Vec<_> = wrong.iter().map(|w| w.split(':').next().unwrap()).collect();
        assert_eq!(names, differ, "{board}:\n{}", wrong.join("\n"));
    }
}

/// Pins of each net with at least two, by the ids of their parts.
type Pins = BTreeSet<(String, String)>;

fn project(name: &str) -> (engine::Project, engine::Netlist) {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let project = engine::Project::open(&corpus.join(name)).unwrap();
    let netlist = engine::compile(&project, |path| Document::open(path).ok().map(Arc::new));
    (project, netlist)
}

/// Compiles a project and compares its nets with those of its board, pin by pin. Returns how many
/// nets there are, how many have the same name, and those with other pins.
fn compare_project(name: &str, board: &str) -> (usize, usize, Vec<String>) {
    let (_, netlist) = project(name);
    let board = open(board);
    let board = &board.pages[0];
    // By id, or by designator for parts that were replaced since.
    let ids: BTreeMap<_, _> = netlist
        .parts
        .iter()
        .map(|p| (&p.id, &p.designator))
        .collect();
    let mut compiled: Vec<(&str, Pins)> = Vec::new();
    for net in &netlist.nets {
        let pins = net.pins.iter();
        let pins = pins.map(|p| (netlist.parts[p.part].designator.clone(), p.number.clone()));
        compiled.push((&net.name, pins.collect()));
    }
    let mut stored: Vec<(&str, Pins)> = Vec::new();
    for net in &board.nets {
        let pads = net.objects.iter().map(|&o| &board.objects[o as usize]);
        let pads = pads.filter(|o| o.kind == "Pad").filter_map(|o| {
            let owner = &board.objects[o.owner? as usize];
            let number = o.name.rsplit_once('-')?.1.to_owned();
            let same = owner.unique_id.as_ref().and_then(|id| ids.get(id));
            Some((same.map_or(&owner.name, |d| *d).clone(), number))
        });
        stored.push((&net.name, pads.collect()));
    }
    let all = |nets: &[(&str, Pins)]| -> Pins {
        nets.iter().flat_map(|(_, p)| p.iter().cloned()).collect()
    };
    let shared: Pins = all(&compiled)
        .intersection(&all(&stored))
        .cloned()
        .collect();
    let (mut count, mut names, mut wrong) = (0, 0, Vec::new());
    for (name, pads) in &stored {
        let pads: Pins = pads.intersection(&shared).cloned().collect();
        if pads.len() < 2 {
            continue;
        }
        count += 1;
        let same = compiled
            .iter()
            .map(|(n, pins)| (n, pins.intersection(&shared).cloned().collect::<Pins>()));
        let best = same.max_by_key(|(_, pins)| pins.intersection(&pads).count());
        let (found, pins) = best.unwrap();
        // Boards from most versions of Altium have net names in capitals.
        if found.eq_ignore_ascii_case(name) {
            names += 1;
        } else {
            println!("{name} is {found}");
        }
        if pins != pads {
            let missing: Vec<_> = pads.difference(&pins).take(4).collect();
            let extra: Vec<_> = pins.difference(&pads).take(4).collect();
            wrong.push(format!("{name}: missing {missing:?}, extra {extra:?}"));
        }
    }
    println!(
        "{names} of {count} nets have the same name, {} differ",
        wrong.len()
    );
    (count, names, wrong)
}

#[test]
fn projects_match_their_boards() {
    for (project, board, nets, names) in [
        // Its sheets have changed since, but only in names.
        (
            "lorabug/LoRaBugBoard.PrjPcb",
            "lorabug/PCBFireflyCaseV4.PcbDoc",
            100,
            80,
        ),
        (
            "odrive/v2/Inverter.PrjPcb",
            "odrive/v2/Inverter.PcbDoc",
            100,
            100,
        ),
        (
            "odrive/v3/two_ax_PCB.PrjPcb",
            "odrive/v3/PCB.PcbDoc",
            100,
            100,
        ),
        (
            "snes-tap/altium/maxout_conn.PrjPcb",
            "snes-tap/altium/maxout_conn.PcbDoc",
            30,
            30,
        ),
    ] {
        println!("== {project}");
        let (count, same, wrong) = compare_project(project, board);
        assert!(wrong.is_empty(), "{project}:\n{}", wrong.join("\n"));
        assert!(
            count >= nets && same >= names,
            "{project}: {same} of {count}"
        );
    }
}
