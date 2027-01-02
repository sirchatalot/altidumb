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

const ALL: [Personal; 7] = [
    Personal::Name,
    Personal::Email,
    Personal::Folder,
    Personal::Server,
    Personal::Workspace,
    Personal::Position,
    Personal::Time,
];

/// Nothing of what was found is in a cleaned file, and it still opens and looks the same.
#[test]
fn cleaned_samples_say_nothing_and_look_the_same() {
    let kinds = ALL.into_iter().collect();
    let count = std::sync::atomic::AtomicUsize::new(0);
    let check = |path: &std::path::Path| -> Result<(), String> {
        let bytes = std::fs::read(path).unwrap();
        let before = inspect(&bytes);
        let cleaned = engine::clean(&bytes, &kinds).ok_or("it can't be cleaned")?;
        let after = inspect(&cleaned);
        let left: Vec<_> = after
            .findings
            .iter()
            .filter(|f| f.kind != Personal::Program)
            .collect();
        if !left.is_empty() || after.leftover > 0 {
            // Kinds and places only: the values are about real people.
            let left: Vec<_> = left.iter().map(|f| (f.kind, &f.places)).collect();
            return Err(format!("{} bytes, {left:?}", after.leftover));
        }
        let found = before
            .findings
            .iter()
            .filter(|f| f.kind != Personal::Program);
        count.fetch_add(found.count(), std::sync::atomic::Ordering::Relaxed);
        let open = |bytes: Vec<u8>| engine::Editor::open(path, bytes).unwrap().unwrap().pages();
        let (old, new) = (open(bytes), open(cleaned));
        for (old, new) in old.iter().zip(&new) {
            let shapes = |page: &engine::Page, texts: &[&str]| -> Vec<scene::Shape> {
                let is_text = |s: &&scene::Shape| {
                    let kind = page.objects.get(s.object as usize).map_or("", |o| o.kind);
                    !texts.contains(&kind)
                };
                let all = page.scene.layers.iter().flat_map(|l| &l.shapes);
                all.filter(is_text).cloned().collect()
            };
            // Names on sheets are gone, of course.
            let texts = ["Parameter", "Text String", "Text Frame", "Text"];
            if old.objects.len() != new.objects.len() || shapes(old, &texts) != shapes(new, &texts)
            {
                return Err(format!("{} looks different", old.name));
            }
        }
        match old.len() == new.len() {
            true => Ok(()),
            false => Err("pages are missing".to_owned()),
        }
    };
    for kind in ["SchDoc", "PcbDoc", "SchLib", "PcbLib"] {
        common::check_all(&common::libraries(kind), check);
    }
    let count = count.into_inner();
    assert!(count > 1000, "{count}");
}

/// Only what was chosen goes.
#[test]
fn some_kinds_can_stay() {
    let text = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=C:\\Users\\ada\\board\\a.SchDoc\r\n\
                [Parameter1]\r\nName=DrawnBy\r\nValue=Ada Example\r\n[Parameter2]\r\nName=Tolerance\r\nValue=5\r\n\
                HostName=PC-ADA\r\nMail=ada@example.org\r\n";
    let clean = |kinds: &[Personal]| {
        let cleaned = engine::clean(text.as_bytes(), &kinds.iter().copied().collect()).unwrap();
        String::from_utf8(cleaned).unwrap()
    };
    assert_eq!(clean(&[]), text);
    let names = clean(&[Personal::Name]);
    assert!(names.contains("Name=DrawnBy\r\nValue=\r\n") && names.contains("Value=5\r\n"));
    assert!(names.contains("HostName=\r\n") && names.contains("ada@example.org"));
    let folders = clean(&[Personal::Folder]);
    assert!(
        folders.contains("DocumentPath=C:\\xxxxx\\xxx\\xxxxx\\a.SchDoc\r\n"),
        "{folders}"
    );
    assert!(folders.contains("Value=Ada Example"));
    assert!(clean(&[Personal::Email]).contains("Mail=xxx@xxxxxxx.xxx"));
}

/// A photo, a drawing and a model inside a file, which keep their size where they are not on their own.
#[test]
fn pictures_and_models_inside_are_cleaned() {
    let kinds = ALL.into_iter().collect();
    let step = b"ISO-10303-21;\nHEADER;\nFILE_NAME('D:\\work\\ada\\part.step','2021-03-04T05:06:07',\n\
                 ('Ada O''Example',''),('Example Ltd'),'Maker 1.0','CAD 7',' ');\nENDSEC;\n\
                 DATA;\n#1=PRODUCT('C:\\Users\\ada\\x.prt','','',());\nENDSEC;\nEND-ISO-10303-21;\n";
    let mut library = engine::Editor::create("New.PcbLib".as_ref()).unwrap();
    let _ = &mut library;
    let path = common::libraries("PcbLib");
    // A real library with models, whose list has their checksums.
    let with_models = path.iter().find(|p| {
        let streams = common::streams(std::fs::read(p).unwrap());
        streams.contains_key("/Library/Models/0")
    });
    let bytes = std::fs::read(with_models.unwrap()).unwrap();
    let mut package = altium_io::Package::open(bytes).unwrap();
    let pack = |bytes: &[u8]| {
        use std::io::Write;
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(bytes).unwrap();
        packed.finish().unwrap()
    };
    let unpack = |bytes: &[u8]| {
        use std::io::Read;
        let mut text = Vec::new();
        flate2::read::ZlibDecoder::new(bytes)
            .read_to_end(&mut text)
            .unwrap();
        text
    };
    package.put("/Library/Models/0", Some(pack(step)));
    let sum = altium::pcb::lint::step_checksum(step);
    let list = package.records("/Library/Models/Data");
    let mut list = list.or_else(|| {
        let bytes = package.contents().streams.get("/Library/Models/Data")?;
        altium_io::Records::parse(altium_io::Layout::Blocks, bytes)
    });
    let list = list.as_mut().unwrap();
    let mut fields = list.items[0].params().unwrap();
    fields.set("CHECKSUM", &sum.to_string());
    list.items[0].set_params(&fields);
    package.put("/Library/Models/Data", Some(list.to_bytes()));
    let cleaned = engine::clean(&package.save().unwrap(), &kinds).unwrap();
    let streams = common::streams(cleaned);
    let text = unpack(&streams["/Library/Models/0"]);
    let shown = String::from_utf8(text.clone()).unwrap();
    assert!(
        shown.contains(
            "FILE_NAME('D:\\xxxx\\xxx\\part.step','1970-01-01T00:00:00',(''),(''),'Maker 1.0','CAD 7','');\nENDSEC;"
        ),
        "{shown}"
    );
    assert!(shown.contains("PRODUCT('C:\\xxxxx\\xxx\\x.prt','','',());\nENDSEC;\nEND-ISO"));
    let bytes = &streams["/Library/Models/Data"];
    let list = altium_io::Records::parse(altium_io::Layout::Blocks, bytes).unwrap();
    let own = list.items[0].params().unwrap().get("CHECKSUM").unwrap();
    assert_eq!(own, altium::pcb::lint::step_checksum(&text).to_string());
    assert_ne!(own, sum.to_string());
}

#[test]
fn drawings_are_looked_through_and_cleaned() {
    let drawings = common::files_in("more/draftsman", "PCBDwf");
    assert_eq!(drawings.len(), 6);
    let mut counts = [0; 3];
    for path in drawings {
        let bytes = std::fs::read(&path).unwrap();
        let report = inspect(&bytes);
        for (kind, count) in [Personal::Folder, Personal::Time, Personal::Name]
            .into_iter()
            .zip(&mut counts)
        {
            *count += usize::from(report.findings.iter().any(|f| f.kind == kind));
        }
        let kinds = [Personal::Folder, Personal::Time, Personal::Name]
            .into_iter()
            .collect();
        let cleaned = engine::clean(&bytes, &kinds).unwrap();
        let left = inspect(&cleaned);
        let still: Vec<_> = left
            .findings
            .iter()
            .filter(|f| kinds.contains(&f.kind))
            .map(|f| (&f.kind, &f.places))
            .collect();
        assert!(still.is_empty(), "{still:?}");
        // The drawing itself is as it was.
        let objects = |bytes: &[u8]| {
            let editor = engine::Editor::open(&path, bytes.to_vec())
                .unwrap()
                .unwrap();
            editor
                .pages()
                .iter()
                .map(|p| p.objects.len())
                .sum::<usize>()
        };
        assert_eq!(objects(&cleaned), objects(&bytes));
    }
    // The oldest drawing doesn't say when it was made.
    assert_eq!(counts, [6, 5, 6]);
}
