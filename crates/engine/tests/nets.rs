//! Compares the nets traced from a schematic with those stored in the board made from it.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::{
    Change, Clipboard, Document, Edit, Editor, ItemKind, Kind, Motion, Netlist, Options, Page,
    Project, ProjectDocument, Scope, SheetPort, Target, Value, back_changes, bill_of_materials,
    check, compile, wanted,
};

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

/// Compiles a project and compares its parts and nets with those of its board, pin by pin. Returns
/// how many parts there are, how many of them have another name, how many nets there are, how many
/// of them have the same name, and those with other pins.
fn compare_project(name: &str, board: &str) -> ([usize; 2], usize, usize, Vec<String>) {
    let (_, netlist) = project(name);
    let board = open(board);
    let board = &board.pages[0];
    // By id, or by designator for parts that were replaced since.
    let ids: BTreeMap<_, _> = netlist
        .parts
        .iter()
        .map(|p| (&p.id, &p.designator))
        .collect();
    let components = board.objects.iter().filter(|o| o.kind == "Component");
    let components = components.filter_map(|o| Some((ids.get(o.unique_id.as_ref()?)?, &o.name)));
    let components: Vec<_> = components.collect();
    let renamed = components.iter().filter(|(own, name)| **own != *name);
    let parts = [components.len(), renamed.count()];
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
    (parts, count, names, wrong)
}

#[test]
fn projects_match_their_boards() {
    for (project, board, parts, nets, names) in [
        // Its sheets have changed since, but only in names.
        (
            "lorabug/LoRaBugBoard.PrjPcb",
            "lorabug/PCBFireflyCaseV4.PcbDoc",
            [147, 0],
            100,
            80,
        ),
        // Some parts have got other names on the board, such as A, B and C for the phases of the motor.
        (
            "odrive/v2/Inverter.PrjPcb",
            "odrive/v2/Inverter.PcbDoc",
            [291, 17],
            100,
            100,
        ),
        (
            "odrive/v3/two_ax_PCB.PrjPcb",
            "odrive/v3/PCB.PcbDoc",
            [217, 0],
            100,
            100,
        ),
        (
            "snes-tap/altium/maxout_conn.PrjPcb",
            "snes-tap/altium/maxout_conn.PcbDoc",
            [28, 0],
            30,
            30,
        ),
        // Their sheets are used up to four times, by a sheet symbol each. Only harnesses have other names.
        (
            "more/foxbms-interface/Sources/foxbms2-interface-ltc6820.PrjPcb",
            "more/foxbms-interface/Sources/foxbms2-interface-ltc6820.PcbDoc",
            [93, 0],
            60,
            54,
        ),
        (
            "more/foxbms-slave/Sources/slave-18-ltc6813-1.PrjPcb",
            "more/foxbms-slave/Sources/slave.PcbDoc",
            [591, 0],
            363,
            326,
        ),
    ] {
        println!("== {project}");
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus")
            .join(project);
        if project.starts_with("more/") && !path.exists() {
            println!("The server that it comes from was down");
            continue;
        }
        let (compared, count, same, wrong) = compare_project(project, board);
        assert_eq!(
            compared, parts,
            "{project}: parts, and those with another name"
        );
        assert!(wrong.is_empty(), "{project}:\n{}", wrong.join("\n"));
        assert!(
            count >= nets && same >= names,
            "{project}: {same} of {count}"
        );
    }
}

/// A sheet with a part `R1`, whose pin is on a net without a name, and with nets that something names.
fn channel_sheet() -> Editor {
    let none = Clipboard::default();
    let text = |text: &str| Value::Text(text.to_owned());
    let place =
        |editor: &mut Editor, kind: ItemKind, points: &[[f64; 2]], key: &str, name: &str| {
            let Edit::Place { mut item } = common::place(kind, points) else {
                unreachable!()
            };
            if !key.is_empty() {
                item.fields.push((key.to_owned(), text(name)));
            }
            editor.apply(0, &Edit::Place { item }, &none).unwrap();
        };
    let mut library = Editor::create(Path::new("Parts.SchLib")).unwrap();
    place(
        &mut library,
        ItemKind::Pin,
        &[[0.0, 0.0]],
        "Designator",
        "1",
    );
    let symbol = library.library_part(0).unwrap();

    let mut sheet = Editor::create(Path::new("Channel.SchDoc")).unwrap();
    let motions = vec![Motion::Move {
        by: [1000.0, 5000.0],
    }];
    let part = Edit::PlacePart {
        part: 1,
        motions,
        fields: Vec::new(),
    };
    let part = sheet.apply(0, &part, &symbol).unwrap().objects[0];
    let sections = sheet.pages()[0].properties(part);
    let mut rows = sections.iter().flat_map(|s| &s.rows);
    let designator = rows.find(|r| r.name == "Designator").unwrap();
    let field = designator.field.clone().unwrap();
    let name = Edit::Set {
        objects: vec![part],
        record: field.record,
        key: field.key,
        value: text("R1"),
    };
    sheet.apply(0, &name, &none).unwrap();
    // Each of these is on a wire of its own.
    let named = [
        (ItemKind::Port, "IN"),
        (ItemKind::NetLabel, "OUT"),
        (ItemKind::NetLabel, "RESET_N"),
        (ItemKind::NetLabel, "SPI_N"),
        (ItemKind::PowerPort, "VREF"),
    ];
    for (row, (kind, name)) in named.into_iter().enumerate() {
        let y = 1000.0 + 500.0 * row as f64;
        place(
            &mut sheet,
            ItemKind::Wire,
            &[[1000.0, y], [2000.0, y]],
            "",
            "",
        );
        // A port has a length.
        let (points, key) = match kind {
            ItemKind::Port => (&[[500.0, y], [1000.0, y]][..], "Name"),
            _ => (&[[1000.0, y]][..], "Text"),
        };
        place(&mut sheet, kind, points, key, name);
        if name == "SPI_N" {
            place(
                &mut sheet,
                ItemKind::DifferentialPair,
                &[[1500.0, y]],
                "",
                "",
            );
        }
    }
    sheet
}

/// Compiles that sheet with others that only have sheet symbols, given as `File: Channel=Name, Channel=Name`. A `+`
/// after a name connects the entry of the symbol with that of the one before.
fn channels(options: &Options, others: &[&str]) -> Netlist {
    let file = |name: &str| PathBuf::from(format!("{name}.SchDoc"));
    let port = SheetPort {
        name: "IN".to_owned(),
        io: 2,
        harness: None,
    };
    let mut documents = BTreeMap::new();
    documents.insert(file("Channel"), Arc::new(channel_sheet().document()));
    for sheet in others {
        let (name, symbols) = sheet.split_once(": ").unwrap();
        let mut sheet = Editor::create(&file(name)).unwrap();
        for (i, symbol) in symbols.split(", ").enumerate() {
            let (child, name) = symbol.split_once('=').unwrap();
            let x = 1000.0 + 2000.0 * i as f64;
            let symbol = Edit::PlaceSheetSymbol {
                file: file(child).display().to_string(),
                name: name.trim_end_matches('+').to_owned(),
                ports: vec![port.clone(); usize::from(child == "Channel")],
                motions: vec![Motion::Move { by: [x, 3000.0] }],
            };
            sheet.apply(0, &symbol, &Clipboard::default()).unwrap();
            if name.ends_with('+') {
                let wire = [[x - 2000.0, 2900.0], [x, 2900.0]];
                let wire = common::place(ItemKind::Wire, &wire);
                sheet.apply(0, &wire, &Clipboard::default()).unwrap();
            }
        }
        documents.insert(file(name), Arc::new(sheet.document()));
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
        options: options.clone(),
        variants: Vec::new(),
        net_colors: Vec::new(),
    };
    compile(&project, |path| documents.get(path).cloned())
}

fn strict(channel_format: &str) -> Options {
    Options {
        channel_format: channel_format.to_owned(),
        scope: Some(Scope::Strict),
        ..Options::default()
    }
}

/// Several sheet symbols for one sheet are channels, just like one that repeats. If its parts had the same names in
/// all of them, a bill of materials and a board would take several for one.
#[test]
fn every_use_of_a_sheet_has_parts_of_its_own() {
    let parts = |format: &str, sheets: &[&str]| -> String {
        let parts = channels(&strict(format), sheets).parts;
        let names: Vec<_> = parts.into_iter().map(|p| p.designator).collect();
        names.join(" ")
    };
    // The formats that Altium offers. Symbols are counted by their names, not by when they were placed.
    for (format, symbols, repeats) in [
        ("$Component_$RoomName", "R1_Right R1_Left", "R1_CH3 R1_CH4"),
        ("$RoomName_$Component", "Right_R1 Left_R1", "CH3_R1 CH4_R1"),
        ("$Component$ChannelAlpha", "R1B R1A", "R1C R1D"),
        (
            "$Component_$ChannelPrefix$ChannelAlpha",
            "R1_RightB R1_LeftA",
            "R1_CHC R1_CHD",
        ),
        ("$Component_$ChannelIndex", "R1_2 R1_1", "R1_3 R1_4"),
        (
            "$Component_$ChannelPrefix$ChannelIndex",
            "R1_Right2 R1_Left1",
            "R1_CH3 R1_CH4",
        ),
        (
            "$ComponentPrefix_$ChannelIndex_$ComponentIndex",
            "R_2_1 R_1_1",
            "R_3_1 R_4_1",
        ),
        (
            "$ComponentPrefix_$RoomName_$ComponentIndex",
            "R_Right_1 R_Left_1",
            "R_CH3_1 R_CH4_1",
        ),
    ] {
        let two = parts(format, &["Top: Channel=Right, Channel=Left"]);
        assert_eq!(two, symbols, "{format}");
        let two = parts(format, &["Top: Channel=Repeat(CH,3,4)"]);
        assert_eq!(two, repeats, "{format}");
    }

    let (room, index) = ("$Component_$RoomName", "$Component_$ChannelIndex");
    for (format, sheets, expected) in [
        // Channels in channels are counted on, as in the picture of the dialog in Altium's documentation.
        (
            room,
            &["Top: Bank=Repeat(Bank,1,2)", "Bank: Channel=Repeat(Ch,1,2)"][..],
            "R1_Ch1 R1_Ch2 R1_Ch3 R1_Ch4",
        ),
        (
            index,
            &["Top: Bank=Repeat(Bank,1,2)", "Bank: Channel=Repeat(Ch,1,2)"],
            "R1_1 R1_2 R1_3 R1_4",
        ),
        (
            room,
            &["Top: Bank=B1, Bank=B2", "Bank: Channel=Ch1, Channel=Ch2"],
            "R1_Ch1 R1_Ch2 R1_Ch1_3 R1_Ch2_4",
        ),
        (
            index,
            &["Top: Bank=B1, Bank=B2", "Bank: Channel=Ch1, Channel=Ch2"],
            "R1_1 R1_2 R1_3 R1_4",
        ),
        // The only one in each bank belongs to the bank.
        (
            room,
            &["Top: Bank=B1, Bank=B2", "Bank: Channel=Only"],
            "R1_B1 R1_B2",
        ),
        // Symbols of the same name, and one beside a symbol that repeats.
        (room, &["Top: Channel=Amp, Channel=Amp"], "R1_Amp R1_Amp_2"),
        (
            index,
            &["Top: Channel=Aux, Channel=Repeat(CH,1,2)"],
            "R1_3 R1_1 R1_2",
        ),
        // A sheet that is used once is no channel.
        (room, &["Top: Channel=Only"], "R1"),
    ] {
        assert_eq!(parts(format, sheets), expected, "{sheets:?}");
    }

    // Nothing is left out, and nothing is there twice.
    let options = strict(index);
    let netlist = channels(&options, &["Top: Channel=Right, Channel=Left"]);
    let bom = bill_of_materials(&netlist, None);
    assert_eq!(bom.len(), 1);
    assert_eq!(bom[0].designators, ["R1_1", "R1_2"]);
    assert_eq!(wanted(&options, &netlist).len(), 2);
    let found = check(&options, &netlist);
    let twice = found.iter().find(|v| v.text.contains("uplicate"));
    assert!(twice.is_none(), "{twice:?}");
}

/// What the board calls a part says what its sheet has to call it, whatever the format is.
#[test]
fn names_in_channels_lead_back_to_the_sheet() {
    let mut count = 0;
    for format in [
        "$Component_$RoomName",
        "$RoomName_$Component",
        "$Component$ChannelAlpha",
        "$Component_$ChannelPrefix$ChannelAlpha",
        "$Component_$ChannelIndex",
        "$Component_$ChannelPrefix$ChannelIndex",
        "$ComponentPrefix_$ChannelIndex_$ComponentIndex",
        "$ComponentPrefix_$RoomName_$ComponentIndex",
        // Nothing is between the two numbers here.
        "$ComponentPrefix$ChannelIndex$ComponentIndex",
    ] {
        let options = strict(format);
        let netlist = channels(&options, &["Top: Channel=Right, Channel=Left"]);
        let [a, b] = [0, 1].map(|i| &netlist.sheets[netlist.parts[i].sheet]);
        for (own, other) in [(a, b), (b, a)] {
            for name in ["R1", "R22", "TP", "7"] {
                let shown = own.name_of(name);
                assert_eq!(own.own_name(&shown).as_deref(), Some(name), "{shown}");
                // A name that belongs to the other channel fits nothing here.
                assert_eq!(other.own_name(&shown), None, "{format}: {shown}");
                count += 1;
            }
        }

        // The board has another name for the part in both channels, or in one.
        let renamed = |component: usize| {
            let part = &netlist.parts[component];
            let designator = netlist.sheets[part.sheet].name_of("R5");
            Change::Designator {
                target: Target {
                    component,
                    designator,
                },
                to: part.designator.clone(),
            }
        };
        let found = back_changes(&netlist, &options, &[renamed(0), renamed(1)]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].problem, None, "{format}");
        let updates = found[0].parts.iter().map(|(_, u)| u.designator.as_deref());
        assert_eq!(updates.collect::<Vec<_>>(), [Some("R5")], "{format}");
        let found = back_changes(&netlist, &options, &[renamed(0)]);
        assert!(found[0].problem.is_some(), "{format}");
    }
    assert_eq!(count, 72);
}

/// Nets in channels have the number, too. The board would join them otherwise.
#[test]
fn every_use_of_a_sheet_has_nets_of_its_own() {
    let nets = |options: &Options, sheets: &[&str]| -> String {
        let nets = channels(options, sheets).nets.into_iter();
        let names: Vec<_> = nets.map(|n| n.name).filter(|n| !n.is_empty()).collect();
        names.join(" ")
    };
    let two = ["Top: Channel=Right, Channel=Left"];
    let in_scope = |scope: Scope| Options {
        scope: Some(scope),
        ..strict("$Component_$ChannelIndex")
    };
    // `SPI_N` is one half of a differential pair, which its end says. `RESET_N` isn't.
    let own = "NetR1_1_1 NetR1_2_1 OUT_1 OUT_2 RESET_N_1 RESET_N_2 SPI_1_N SPI_2_N";
    let expected = format!("IN_1 IN_2 {own} VREF_1 VREF_2");
    assert_eq!(nets(&in_scope(Scope::Strict), &two), expected);
    // Power ports connect all sheets, unless the hierarchy is strict.
    let expected = format!("IN_1 IN_2 {own} VREF");
    assert_eq!(nets(&in_scope(Scope::Hierarchical), &two), expected);
    // Without a hierarchy, ports do so as well, and are apart from the entries of symbols.
    let flat = Options {
        port_names: true,
        ..in_scope(Scope::Flat)
    };
    let expected = format!("IN IN_1 IN_2 {own} VREF");
    assert_eq!(nets(&flat, &two), expected);
    let expected = "IN_1 IN_2 NetR1_1_1 NetR1_2_1 OUT RESET_N SPI_N VREF";
    assert_eq!(nets(&in_scope(Scope::Global), &two), expected);
    // Entries on a sheet that is used more than once, and several there with the same name.
    let banks = ["Top: Bank=B1, Bank=B2", "Bank: Channel=Only"];
    let expected = format!("IN_1 IN_2 {own} VREF_1 VREF_2");
    assert_eq!(nets(&in_scope(Scope::Strict), &banks), expected);
    // Several entries with the same name on one sheet. What two channels share has no number.
    for (sheets, expected) in [
        (
            &["Top: Bank=B1, Bank=B2", "Bank: Channel=Ch1, Channel=Ch2"][..],
            "IN_1 IN_2 IN_3 IN_4",
        ),
        (&["Top: Channel=A, Channel=B+, Channel=C"], "IN IN_3"),
        (&["Top: Channel=A, Channel=B+"], "IN"),
    ] {
        let found = nets(&in_scope(Scope::Strict), sheets);
        assert!(found.starts_with(&format!("{expected} NetR1")), "{found}");
    }
}

/// Channels in channels are a thousand times a thousand sheets. Compiling has to end, and to say that something is missing (#75).
#[test]
fn channels_in_channels_have_a_limit() {
    let sheets = [
        "Top: Middle=Repeat(A,1,900)",
        "Middle: Channel=Repeat(B,1,900)",
    ];
    let found = channels(&Options::default(), &sheets);
    assert!(found.sheets.len() <= 20_000, "{}", found.sheets.len());
    assert!(engine::incomplete(&found).is_some());
}
