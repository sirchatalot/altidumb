//! What files say about the people who made them. The samples belong to others, so what is found in them is
//! counted here, and not named.

mod common;

use std::collections::BTreeMap;

use engine::{Finding, Personal, Privacy, inspect};

fn has(report: &Privacy, kind: Personal, value: &str) -> bool {
    report
        .findings
        .iter()
        .any(|f| f.kind == kind && f.value == value)
}

#[test]
fn samples_say_more_than_one_sees() {
    let mut found: BTreeMap<Personal, usize> = BTreeMap::new();
    let mut leftover = (0, 0);
    let start = std::time::Instant::now();
    let kinds = ["SchDoc", "PcbDoc", "SchLib", "PcbLib"];
    for path in kinds.iter().flat_map(|kind| common::libraries(kind)) {
        let report = inspect(&std::fs::read(&path).unwrap());
        for Finding {
            kind,
            places,
            count,
            value,
            ..
        } in &report.findings
        {
            assert!(
                !places.is_empty() && *count >= 1 && value.trim() == value,
                "{}",
                path.display()
            );
            *found.entry(*kind).or_default() += 1;
        }
        leftover.0 += usize::from(report.leftover > 0);
        leftover.1 += report.findings.iter().filter(|f| f.leftover).count();
    }
    println!(
        "{found:?}, left over {leftover:?}, in {:?}",
        start.elapsed()
    );
    for kind in [
        Personal::Name,
        Personal::Folder,
        Personal::Time,
        Personal::Workspace,
    ] {
        assert!(found.contains_key(&kind), "{kind:?}");
    }
}

#[test]
fn names_folders_and_servers_are_found_in_text() {
    let text = "|RECORD=209|AUTHOR=Ada Example|TEXT=ask ada@example.org, not me@home|\0\
                |RECORD=41|NAME=DrawnBy|TEXT=A. Example|\0|RECORD=41|NAME=Value|TEXT=10k|\0\
                |RECORD=41|NAME=CheckedBy|TEXT=*|\0\
                |RECORD=30|FILENAME=C:\\Users\\ada\\Pictures\\logo.bmp|\0\
                |LIBRARYPATH=\\\\filer07\\cad\\Parts.SchLib|MODELVAULTGUID=0A1B-22|\0\
                |URL=https://www.example.com/parts.pdf|HELP=http://intranet/wiki|\0\
                |NAME0=67,58,92,85,115,101,114,115,92,98,111,98,92,120,46,116,120,116|";
    let report = inspect(text.as_bytes());
    for name in ["Ada Example", "A. Example", "ada", "bob"] {
        assert!(has(&report, Personal::Name, name), "{name}: {report:?}");
    }
    assert!(has(&report, Personal::Email, "ada@example.org"));
    assert!(has(
        &report,
        Personal::Folder,
        r"C:\Users\ada\Pictures\logo.bmp"
    ));
    assert!(has(&report, Personal::Server, "filer07"));
    assert!(has(&report, Personal::Server, "http://intranet/wiki"));
    assert!(has(&report, Personal::Workspace, "0A1B-22"));
    // Public pages, values of parts and texts that only stand for others are nobody's.
    let all = format!("{report:?}");
    for nothing in ["www.example.com", "10k", "me@home", "\"*\""] {
        assert!(!all.contains(nothing), "{nothing}: {all}");
    }
}

/// Models and pictures inside a file say more, and so do both kinds of letters.
#[test]
fn it_looks_into_what_is_inside() {
    use std::io::Write;
    let step =
        b"ISO-10303-21;\nHEADER;\nFILE_NAME('D:\\work\\ada\\part.step','2021-03-04T05:06:07',\n\
                 ('Ada O''Example',''),('Example Ltd'),'Maker 1.0','CAD 7',' ');\nENDSEC;";
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(step).unwrap();
    let mut bytes = vec![0, 1, 2, 3];
    bytes.extend(packed.finish().unwrap());
    bytes.extend(
        "\0\0C:\\Users\\éva\\a.txt\0\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    let length = |n: u32| n.to_be_bytes();
    bytes.extend(b"\x89PNG\r\n\x1a\n");
    bytes.extend(length(15));
    bytes.extend(b"tEXtAuthor\0Grace E.\0\0\0\0");
    let report = inspect(&bytes);
    assert!(has(&report, Personal::Name, "Ada O'Example"), "{report:?}");
    assert!(has(&report, Personal::Name, "Example Ltd"));
    assert!(has(&report, Personal::Folder, r"D:\work\ada\part.step"));
    assert!(has(&report, Personal::Time, "2021-03-04T05:06:07"));
    assert!(has(&report, Personal::Program, "CAD 7"));
    assert!(has(&report, Personal::Name, "éva"));
    assert!(has(&report, Personal::Name, "Grace E."));
}

/// Damaged files give what there is, and never an error.
#[test]
fn damage_does_no_harm() {
    let path = &common::libraries("SchDoc")[0];
    let bytes = std::fs::read(path).unwrap();
    for cut in [0, 7, 77, 513, 5000, bytes.len() / 2] {
        inspect(&bytes[..cut.min(bytes.len())]);
    }
    for at in (0..bytes.len().min(4000)).step_by(13) {
        let mut bytes = bytes[..bytes.len().min(60_000)].to_vec();
        bytes[at] ^= 0xFF;
        inspect(&bytes);
    }
}
