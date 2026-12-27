//! Cross-probing between the sheets and the board of real projects.

use std::path::Path;

use engine::{Document, Kind, Project, counterpart};

fn project(name: &str) -> (Vec<Document>, Document) {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    assert!(
        corpus.is_dir(),
        "no sample files: run scripts/fetch-corpus.sh"
    );
    let project = Project::open(&corpus.join(name)).unwrap();
    let open = |kind| {
        let files = project
            .documents
            .iter()
            .filter(move |d| d.exists && d.kind == Some(kind));
        files
            .map(|d| Document::open(&d.path).unwrap())
            .collect::<Vec<_>>()
    };
    (open(Kind::Schematic), open(Kind::Board).remove(0))
}

#[test]
fn every_part_is_found_on_the_board_and_back() {
    let (sheets, board) = project("odrive/v3/two_ax_PCB.PrjPcb");
    let board = &board.pages[0];
    let (mut parts, mut pins, mut missing) = (0, 0, Vec::new());
    for sheet in &sheets {
        let sheet = &sheet.pages[0];
        for (i, object) in sheet.objects.iter().enumerate() {
            if !matches!(object.kind, "Part" | "Pin") {
                continue;
            }
            let found = counterpart(sheet, i as u32, board);
            let Some(&first) = found.first() else {
                missing.push(format!("{} {} on {}", object.kind, object.name, sheet.name));
                continue;
            };
            assert_eq!(board.objects[first as usize].name, object.name);
            if object.kind == "Part" {
                parts += 1;
                let back = counterpart(board, first, sheet);
                assert_eq!(sheet.objects[back[0] as usize].name, object.name);
            } else {
                pins += 1;
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
    assert_eq!((parts, pins), (218, 642));
}

#[test]
fn a_wire_leads_to_its_copper() {
    let (sheets, board) = project("usb2can/circuit/USB2CAN.PrjPcb");
    let (sheet, board) = (&sheets[0].pages[0], &board.pages[0]);
    let label = sheet.find("Net Label", "CAN0_TX").unwrap();
    let copper = counterpart(sheet, label, board);
    assert!(!copper.is_empty());
    assert!(copper.iter().all(|&o| board.net_name(o) == Some("CAN0_TX")));
}
