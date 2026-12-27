//! Compares the nets traced from a schematic with those stored in the board made from it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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
