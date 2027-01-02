//! Checks projects for electrical and drafting mistakes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::{
    Annotation, Clipboard, Condition, Document, Edit, Editor, ItemKind, Kind, Level, NewItem,
    Options, Project, ProjectDocument, Value, Violation, annotate, bill_of_materials, check,
    compile,
};

fn sample(name: &str) -> Vec<Violation> {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let project = Project::open(&corpus.join(name)).expect("run scripts/fetch-corpus.sh");
    let netlist = compile(&project, |path| Document::open(path).ok().map(Arc::new));
    check(&project.options, &netlist)
}

/// Checks a project of sheets with these things on them.
fn drawn(sheets: &[(&str, Vec<NewItem>)]) -> Vec<String> {
    let mut documents = BTreeMap::new();
    for (name, items) in sheets {
        let mut editor = Editor::create(Path::new(name)).unwrap();
        for item in items {
            let edit = Edit::Place { item: item.clone() };
            editor.apply(0, &edit, &Clipboard::default()).unwrap();
        }
        documents.insert(PathBuf::from(name), Arc::new(editor.document()));
    }
    let files = documents.keys().map(|path| ProjectDocument {
        name: path.display().to_string(),
        path: path.clone(),
        exists: true,
        kind: Some(Kind::Schematic),
    });
    let project = Project {
        path: "Test.PrjPcb".into(),
        documents: files.collect(),
        parameters: Vec::new(),
        options: Options::default(),
        variants: Vec::new(),
        net_colors: Vec::new(),
    };
    let netlist = compile(&project, |path| documents.get(path).cloned());
    let found = check(&project.options, &netlist);
    found.into_iter().map(|v| v.text).collect()
}

fn item(kind: ItemKind, points: &[[f64; 2]], fields: &[(&str, &str)]) -> NewItem {
    let fields = fields.iter().map(|(key, value)| {
        let value = Value::Text((*value).into());
        ((*key).to_owned(), value)
    });
    NewItem {
        kind,
        points: points.to_vec(),
        motions: Vec::new(),
        fields: fields.collect(),
    }
}

#[test]
fn samples_have_the_mistakes_they_have() {
    let found = sample("lorabug/LoRaBugBoard.PrjPcb");
    let has = |level: Level, text: &str| {
        assert!(
            found.iter().any(|v| v.level == level && v.text == text),
            "{text}: {found:#?}"
        );
    };
    has(
        Level::Error,
        "Net FTDI_CTS contains floating input pins (Pin U8-8)",
    );
    has(Level::Error, "Net FTDI_RTS has only one pin (Pin U8-32)");
    has(
        Level::Warning,
        "Net JTAG_TMS has no driving source (Pin P1-2,Pin U7-24)",
    );
    assert!(found.is_sorted_by_key(|v| std::cmp::Reverse(v.level)));

    // Worked on for years, and all but clean.
    let found = sample("odrive/v2/Inverter.PrjPcb");
    assert!(
        found.iter().all(|v| v.level == Level::Warning) && found.len() < 5,
        "{found:#?}"
    );
}

#[test]
fn loose_ends_are_found() {
    let found = drawn(&[(
        "A.SchDoc",
        vec![
            item(ItemKind::Wire, &[[1000.0, 1000.0], [1500.0, 1000.0]], &[]),
            item(
                ItemKind::NetLabel,
                &[[2000.0, 2000.0]],
                &[("Text", "LOOSE")],
            ),
            item(ItemKind::PowerPort, &[[3000.0, 2000.0]], &[("Text", "VCC")]),
        ],
    )]);
    assert_eq!(
        found,
        [
            "Floating Net Label LOOSE",
            "Floating Power Object VCC",
            "Unconnected line 1000mil,1000mil To 1500mil,1000mil",
        ]
    );
}

#[test]
fn sheets_and_symbols_have_to_fit() {
    let symbol = [[1000.0, 3000.0], [2000.0, 2000.0]];
    let top = vec![item(ItemKind::SheetSymbol, &symbol, &[])];
    let found = drawn(&[("Top.SchDoc", top)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("Missing child-sheet in "), "{found:?}");
}

/// Annotates a project and gives the designators its parts have then.
fn annotated(
    project: &Project,
    sheets: &mut BTreeMap<PathBuf, Editor>,
    how: Annotation,
) -> Vec<String> {
    let compiled = |sheets: &BTreeMap<PathBuf, Editor>| {
        compile(project, |path| Some(Arc::new(sheets.get(path)?.document())))
    };
    for (path, designators) in annotate(&project.options, &compiled(sheets), how) {
        let edit = Edit::Annotate { designators };
        let sheet = sheets.get_mut(&path).unwrap();
        sheet.apply(0, &edit, &Clipboard::default()).unwrap();
    }
    compiled(sheets)
        .parts
        .into_iter()
        .map(|p| p.designator)
        .collect()
}

#[test]
fn parts_are_numbered() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    for name in ["lorabug/LoRaBugBoard.PrjPcb", "odrive/v3/two_ax_PCB.PrjPcb"] {
        let project = Project::open(&corpus.join(name)).unwrap();
        let mut sheets = BTreeMap::new();
        for sheet in project
            .documents
            .iter()
            .filter(|d| d.kind == Some(Kind::Schematic))
        {
            let bytes = std::fs::read(&sheet.path).unwrap();
            let editor = Editor::open(&sheet.path, bytes).unwrap().unwrap();
            sheets.insert(sheet.path.clone(), editor);
        }
        let before = annotated(&project, &mut sheets, Annotation::New);
        let is_new = |name: &&String| name.contains('?');
        assert_eq!(before.iter().filter(is_new).count(), 0);

        let reset = annotated(&project, &mut sheets, Annotation::Reset);
        assert!(
            reset.iter().filter(is_new).count() > 100,
            "{name}: {reset:?}"
        );

        let mut after = annotated(&project, &mut sheets, Annotation::New);
        assert_eq!(after.iter().filter(is_new).count(), 0);
        assert!(after.contains(&"R1".to_owned()));
        // As many of each as before, so parts of one component still share a number.
        let sorted = |mut names: Vec<String>| {
            names.sort();
            names
        };
        let kinds = |names: &[String]| {
            let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
            for name in names.iter().collect::<std::collections::BTreeSet<_>>() {
                let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
                *kinds.entry(prefix.to_owned()).or_default() += 1;
            }
            kinds
        };
        assert_eq!(kinds(&before), kinds(&after), "{name}");
        after = sorted(after);
        // Nothing is left to do, and starting over gives the same.
        assert_eq!(
            sorted(annotated(&project, &mut sheets, Annotation::New)),
            after
        );
        assert_eq!(
            sorted(annotated(&project, &mut sheets, Annotation::All)),
            after
        );
    }
}

#[test]
fn every_part_of_a_board_is_in_the_bill() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let project = Project::open(&corpus.join("odrive/v3/two_ax_PCB.PrjPcb")).unwrap();
    let netlist = compile(&project, |path| Document::open(path).ok().map(Arc::new));
    let lines = bill_of_materials(&netlist, None);
    let listed: Vec<_> = lines.iter().flat_map(|l| &l.designators).collect();
    let total: usize = lines.iter().map(|l| l.quantity).sum();
    assert_eq!(listed.len(), total);
    let once: std::collections::BTreeSet<_> = listed.iter().collect();
    assert_eq!(once.len(), total, "a designator is listed twice");
    // What is left out is only what isn't bought.
    let names: std::collections::BTreeSet<_> =
        netlist.parts.iter().map(|p| &p.designator).collect();
    let missing: Vec<_> = names.iter().filter(|n| !once.contains(*n)).collect();
    println!("{} lines, {total} parts, without {missing:?}", lines.len());
    assert!(missing.len() < 30, "{missing:?}");
    assert!(lines.iter().any(|l| l.quantity > 10));
    // Parts with different values are never on one line.
    let project = Project::open(&corpus.join("lorabug/LoRaBugBoard.PrjPcb")).unwrap();
    let netlist = compile(&project, |path| Document::open(path).ok().map(Arc::new));
    let lines = bill_of_materials(&netlist, None);
    let capacitors: Vec<_> = lines.iter().filter(|l| l.comment == "Cap").collect();
    let values: std::collections::BTreeSet<_> = capacitors.iter().map(|l| &l.value).collect();
    println!("{values:?}");
    assert!(values.len() > 5, "{capacitors:?}");
}

#[test]
fn similar_objects_are_found() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let document = Document::open(&corpus.join("odrive/v3/MotorCell.SchDoc")).unwrap();
    let page = &document.pages[0];
    let of_kind = |kind| page.objects.iter().filter(|o| o.kind == kind).count();
    let label = page
        .objects
        .iter()
        .position(|o| o.kind == "Net Label")
        .unwrap() as u32;
    assert_eq!(page.similar(label, &[]).len(), of_kind("Net Label"));
    let row = page.properties(label)[0].rows[0].clone();
    let condition = |same| Condition {
        section: page.properties(label)[0].title.clone(),
        row: row.name.clone(),
        same,
    };
    let (same, other) = (
        page.similar(label, &[condition(true)]),
        page.similar(label, &[condition(false)]),
    );
    assert!(same.contains(&label) && !other.contains(&label));
    assert_eq!(same.len() + other.len(), of_kind("Net Label"));
}

fn numbered(kind: ItemKind, at: [f64; 2], key: &str, text: &str) -> NewItem {
    item(kind, &[at], &[(key, text)])
}

#[test]
fn odd_things_are_found() {
    let wire = |y: f64| item(ItemKind::Wire, &[[2000.0, y], [3000.0, y]], &[]);
    let label = |y: f64, text: &str| numbered(ItemKind::NetLabel, [2500.0, y], "Text", text);
    let pair = |y: f64| item(ItemKind::DifferentialPair, &[[2200.0, y]], &[]);
    let found = drawn(&[(
        "Odd.SchDoc",
        vec![
            // Half a pair, and a whole one.
            wire(2000.0),
            label(2000.0, "USB_P"),
            pair(2000.0),
            wire(2200.0),
            label(2200.0, "CAN_P"),
            pair(2200.0),
            wire(2400.0),
            label(2400.0, "CAN_N"),
            pair(2400.0),
            // On nothing.
            item(ItemKind::ParameterSet, &[[5000.0, 5000.0]], &[]),
            item(ItemKind::Bus, &[[2000.0, 3000.0], [3000.0, 3000.0]], &[]),
            label(3000.0, "D[0..x]"),
            item(ItemKind::Bus, &[[2000.0, 3500.0], [3000.0, 3500.0]], &[]),
            label(3500.0, "A[0..3]"),
            item(ItemKind::Wire, &[[-500.0, 1000.0], [500.0, 1000.0]], &[]),
            item(
                ItemKind::HarnessConnector,
                &[[6000.0, 5000.0], [6500.0, 4500.0]],
                &[],
            ),
            numbered(ItemKind::HarnessEntry, [6450.0, 4900.0], "Name", "SDA"),
            numbered(ItemKind::HarnessEntry, [6450.0, 4800.0], "Name", "SCL"),
            item(ItemKind::Wire, &[[6500.0, 4800.0], [7000.0, 4800.0]], &[]),
        ],
    )]);
    let expected = [
        "Missing Negative Net in Differential Pair USB_P",
        "Floating Directive Parameter Set at 5000mil,5000mil",
        "Bus range syntax error in D[0..x]",
        "Wire is outside the sheet at -500mil,1000mil",
        "Unconnected Harness Entry SDA at 6500mil,4900mil",
    ];
    for text in expected {
        assert!(found.iter().any(|f| f == text), "{text}: {found:#?}");
    }
    for word in ["CAN_", "A[0", "Entry SCL"] {
        let named = found.iter().filter(|f| f.contains(word));
        let named: Vec<_> = named
            .filter(|f| !f.contains("Floating Net Label"))
            .collect();
        assert!(named.is_empty(), "{named:?}");
    }
}

#[test]
fn options_of_real_projects_can_be_changed() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let folder = std::env::temp_dir().join(format!("altidumb-options-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let names = [
        "lorabug/LoRaBugBoard.PrjPcb",
        "odrive/v2/Inverter.PrjPcb",
        "odrive/v3/two_ax_PCB.PrjPcb",
        "usb2can/circuit/USB2CAN.PrjPcb",
        "snes-tap/altium/maxout_conn.PrjPcb",
        "altiumsharp/src/OriginalCircuit.Altium/Templates/Blank.PrjPcb",
    ];
    for name in names {
        let path = folder.join("Copy.PrjPcb");
        let original = std::fs::read(corpus.join(name)).unwrap();
        std::fs::write(&path, &original).unwrap();
        let settings = Project::open(&path).unwrap().settings();
        assert_eq!(settings.levels.len(), 17);
        assert!(settings.matrix.len() == 17 && settings.matrix.iter().all(|r| r.len() == 17));
        Project::save_settings(&path, &settings).unwrap();
        assert!(
            std::fs::read(&path).unwrap() == original,
            "{name}: nothing changed"
        );

        let mut new = settings.clone();
        new.port_names = !new.port_names;
        new.levels[3].level = Level::Fatal;
        new.matrix[2][4] = Level::Error;
        Project::save_settings(&path, &new).unwrap();
        assert_eq!(Project::open(&path).unwrap().settings(), new, "{name}");
        let changed = std::fs::read(&path).unwrap();
        let lines = |bytes: &[u8]| {
            bytes
                .split(|b| *b == b'\n')
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
        };
        let (before, after) = (lines(&original), lines(&changed));
        assert_eq!(before.len(), after.len(), "{name}");
        let different = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert_eq!(different, 3, "{name}");
        Project::save_settings(&path, &settings).unwrap();
        assert!(
            std::fs::read(&path).unwrap() == original,
            "{name}: back again"
        );

        new.parameters.push(("Revision".into(), "2".into()));
        Project::save_settings(&path, &new).unwrap();
        let documents = |p: &Path| Project::open(p).unwrap().documents.len();
        assert_eq!(documents(&path), documents(&corpus.join(name)), "{name}");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// Where wires only cross, nobody can tell which net a directive is for. It hid the mistakes of both (#73).
#[test]
fn a_directive_on_two_nets_excuses_neither() {
    let label = |x, y, text: &str| numbered(ItemKind::NetLabel, [x, y], "Text", text);
    let of = |marks: &[[f64; 2]]| {
        let mut items = vec![
            item(ItemKind::Wire, &[[1000.0, 2000.0], [3000.0, 2000.0]], &[]),
            item(ItemKind::Wire, &[[2000.0, 1000.0], [2000.0, 3000.0]], &[]),
            label(1200.0, 2000.0, "DATA"),
            label(1500.0, 2000.0, "CLK"),
            label(2000.0, 1200.0, "HIGH"),
            label(2000.0, 1500.0, "LOW"),
        ];
        items.extend(marks.iter().map(|at| item(ItemKind::NoErc, &[*at], &[])));
        let found = drawn(&[("A.SchDoc", items)]);
        let has = |text: &str| found.iter().any(|f| f.contains(text));
        let names = |a: &str| {
            found
                .iter()
                .any(|f| f.contains("multiple names") && f.contains(a))
        };
        (names("DATA"), names("HIGH"), has("is on several nets"))
    };
    assert_eq!(of(&[]), (true, true, false));
    assert_eq!(of(&[[2000.0, 2000.0]]), (true, true, true));
    assert_eq!(of(&[[2500.0, 2000.0]]), (false, true, false));
    assert_eq!(of(&[[2000.0, 2500.0]]), (true, false, false));
}

/// `DATA` and `DATA ` look the same, and are two nets on the board (#72).
#[test]
fn names_that_differ_only_in_spaces_are_found() {
    let of = |names: [&str; 2]| {
        let wire = |y: f64| item(ItemKind::Wire, &[[1000.0, y], [3000.0, y]], &[]);
        let label = |y, text: &str| numbered(ItemKind::NetLabel, [2000.0, y], "Text", text);
        let items = vec![
            wire(1000.0),
            label(1000.0, names[0]),
            wire(2000.0),
            label(2000.0, names[1]),
        ];
        let found = drawn(&[("A.SchDoc", items)]);
        found.into_iter().find(|f| f.contains("only in spaces"))
    };
    let text = of(["DATA", "DATA "]).expect("it isn't found");
    assert_eq!(
        text,
        "Nets \"DATA\" and \"DATA \" have names that differ only in spaces"
    );
    assert!(of(["MY DATA", "MY  DATA"]).is_some());
    assert_eq!(of(["DATA", "DATA"]), None);
    assert_eq!(of(["DATA", "DATA1"]), None);
}
