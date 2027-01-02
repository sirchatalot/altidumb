//! Importing designs from KiCad, compared with what their files say.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::{Document, Editor, Netlist, Page, Project, compile};

mod common;

fn sample(name: &str) -> PathBuf {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/kicad");
    corpus.join(name)
}

const BOARDS: [&str; 2] = [
    "cynthion/cynthion.kicad_pro",
    "jetson/jetson-nano-baseboard.kicad_pro",
];

/// A folder for one test, which is empty at the beginning.
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("altidumb-kicad-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn page_of(bytes: Vec<u8>, name: &str) -> (PathBuf, Document) {
    let folder = folder(name);
    let path = folder.join("Board.PcbDoc");
    std::fs::write(&path, bytes).unwrap();
    let document = Document::open(&path).unwrap();
    (folder, document)
}

fn count(page: &Page, kind: &str) -> usize {
    page.objects.iter().filter(|o| o.kind == kind).count()
}

#[test]
fn copper_is_where_it_was() {
    // Wrong angles, sides or nets would give thousands of shorts and open connections. These few are in KiCad's files
    // as well: resistors with a second pair of pads that touch the first, a track at the next pad, and a pad that
    // nothing leads to.
    let expected = [(8, 0), (2, 1)];
    for (name, (shorts, open)) in BOARDS.iter().zip(expected) {
        let from = sample(name);
        let text = std::fs::read_to_string(from.with_extension("kicad_pcb")).unwrap();
        let project = std::fs::read_to_string(&from).unwrap();
        let made = engine::kicad::board(&text, Some(&project)).unwrap();
        let (folder, document) = page_of(made.bytes, "copper");
        let page = &document.pages[0];

        let has = |start: &str| {
            let lines = text.lines().map(str::trim_start);
            lines
                .filter(|l| l.split_whitespace().next() == Some(start))
                .count()
        };
        assert_eq!(count(page, "Component"), has("(footprint"), "{name}");
        assert_eq!(count(page, "Via"), has("(via"), "{name}");
        assert!(count(page, "Track") > has("(segment"), "{name}");
        assert!(
            count(page, "Pad") > 1400 && count(page, "Pad") <= has("(pad"),
            "{name}"
        );

        let mut found: BTreeMap<String, usize> = BTreeMap::new();
        for violation in page.check_rules() {
            *found.entry(violation.rule.to_string()).or_default() += 1;
        }
        let of = |rule: &str| found.get(rule).copied().unwrap_or(0);
        assert_eq!(
            (of("ShortCircuit"), of("UnRoutedNet")),
            (shorts, open),
            "{name}"
        );
        // KiCad lets distances be a little smaller than the rule, and copper touch a keepout.
        assert!(of("Clearance") < 70, "{name}: {}", of("Clearance"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}

/// The project that an import makes, with the nets of its sheets.
fn imported(from: &Path, folder: &Path) -> (Project, Netlist) {
    let to = folder.join("New.PrjPcb");
    engine::kicad::import(from, &to).unwrap();
    let project = Project::open(&to).unwrap();
    let list = compile(&project, |p| Document::open(p).ok().map(Arc::new));
    (project, list)
}

#[test]
fn sheets_and_board_agree() {
    // This is what Update PCB Document compares: parts, their ids and footprints, and the net of each pad. The one
    // that is left: KiCad keeps two pins apart that are at the same place and aren't connected.
    let expected = [(20, 363, 0), (8, 379, 2)];
    for (name, (sheets, parts, differences)) in BOARDS.iter().zip(expected) {
        let folder = folder("agree");
        let (project, list) = imported(&sample(name), &folder);
        assert_eq!(list.sheets.len(), sheets, "{name}");
        let wanted = engine::wanted(&project.options, &list);
        let pads: usize = wanted.iter().map(|w| w.pads.len()).sum();
        assert!(pads > 1000, "{name}: {pads}");
        let board = project
            .documents
            .iter()
            .find(|d| d.name.ends_with(".PcbDoc"));
        let path = &board.unwrap().path;
        let editor = Editor::open(path, std::fs::read(path).unwrap());
        let changes = editor.unwrap().unwrap().compare_with(&wanted).unwrap();
        assert_eq!(changes.len(), differences, "{name}: {changes:#?}");
        let named = list.parts.iter().filter(|p| !p.designator.starts_with('#'));
        assert_eq!(named.count(), parts, "{name}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}

#[test]
fn a_project_is_made_beside_nothing_else() {
    let folder = folder("project");
    let from = sample(BOARDS[0]);
    let before = std::fs::read(from.with_extension("kicad_pcb")).unwrap();
    let to = folder.join("New.PrjPcb");
    let notes = engine::kicad::import(&from, &to).unwrap();
    assert!(notes.iter().any(|n| n.contains("3D models")), "{notes:?}");
    let project = Project::open(&to).unwrap();
    assert_eq!(project.documents.len(), 21);
    // The project and its documents, and no folder with older versions.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 22);
    assert_eq!(
        std::fs::read(from.with_extension("kicad_pcb")).unwrap(),
        before
    );

    // What is there already stays as it is.
    let again = engine::kicad::import(&from, &folder.join("Other.PrjPcb"));
    assert!(again.unwrap_err().to_string().contains("is there already"));
    assert!(!folder.join("Other.PrjPcb").exists());
    let nothing = engine::kicad::import(&folder.join("New.kicad_pro"), &to);
    assert!(nothing.unwrap_err().to_string().contains("no board"));
    std::fs::remove_dir_all(folder).unwrap();
}

/// A part with two pins that is turned and then mirrored, and a bundle of nets that goes to a sheet below.
const TOP: &str = r#"(kicad_sch (version 20230121) (generator test) (uuid "top") (paper "A4")
  (bus_alias "PAIR" (members "P" "~{N}"))
  (lib_symbols (symbol "Lib:Two" (pin_names (offset 0)) (in_bom yes) (on_board yes)
    (property "Reference" "X" (at 0 0 0)) (property "Value" "Two" (at 0 0 0))
    (symbol "Two_0_1" (rectangle (start -2.54 5.08) (end 2.54 -2.54)
      (stroke (width 0) (type default)) (fill (type background))))
    (symbol "Two_1_1"
      (pin input inverted (at -5.08 2.54 0) (length 2.54) (name "~{IN}") (number "1"))
      (pin passive line (at 0 -5.08 90) (length 2.54) (name "~") (number "2")))))
  (symbol (lib_id "Lib:Two") (at 50.8 50.8 90) (mirror x) (unit 1) (in_bom yes) (on_board yes) (uuid "part")
    (property "Reference" "X?" (at 60.96 50.8 90) (effects (font (size 1.27 1.27)) (justify left)))
    (property "Value" "Some|thing" (at 60.96 53.34 90) (effects (font (size 1.27 1.27)) hide))
    (property "Footprint" "Lib:SOT" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (instances (project "top" (path "/top" (reference "X7") (unit 1)))))
  (wire (pts (xy 55.88 50.8) (xy 66.04 50.8)))
  (label "B.P" (at 66.04 50.8 0) (effects (font (size 1.27 1.27)) (justify left bottom)))
  (bus (pts (xy 101.6 101.6) (xy 88.9 101.6)))
  (label "B{PAIR}" (at 88.9 101.6 0) (effects (font (size 1.27 1.27)) (justify left bottom)))
  (sheet (at 101.6 96.52) (size 25.4 12.7) (uuid "s1")
    (property "Sheetname" "One" (at 0 0 0)) (property "Sheetfile" "below.kicad_sch" (at 0 0 0))
    (pin "D{PAIR}" input (at 101.6 101.6 180)))
  (sheet (at 152.4 96.52) (size 25.4 12.7) (uuid "s2")
    (property "Sheetname" "Two" (at 0 0 0)) (property "Sheetfile" "below.kicad_sch" (at 0 0 0))))"#;

const BELOW: &str = r#"(kicad_sch (version 20230121) (generator test) (uuid "low") (paper "A4")
  (lib_symbols (symbol "Lib:One" (symbol "One_1_1"
    (pin passive line (at 0 0 0) (length 2.54) (name "A") (number "1")))))
  (symbol (lib_id "Lib:One") (at 50.8 50.8 0) (unit 1) (in_bom yes) (on_board yes) (uuid "low1")
    (property "Reference" "Y?" (at 50.8 50.8 0))
    (instances (project "top" (path "/top/s1" (reference "Y1") (unit 1)) (path "/top/s2" (reference "Y2") (unit 1)))))
  (label "D.P" (at 50.8 50.8 0) (effects (font (size 1.27 1.27)) (justify left bottom)))
  (hierarchical_label "D{PAIR}" (shape input) (at 25.4 25.4 180) (effects (font (size 1.27 1.27)) (justify right))))"#;

#[test]
fn small_sheets_keep_turned_parts_and_bundles() {
    let folder = folder("sheets");
    let from = folder.join("top.kicad_sch");
    std::fs::write(&from, TOP).unwrap();
    std::fs::write(folder.join("below.kicad_sch"), BELOW).unwrap();
    let out = folder.join("out");
    std::fs::create_dir(&out).unwrap();
    let (_, list) = imported(&from, &out);
    let mut names: Vec<_> = list.parts.iter().map(|p| p.designator.as_str()).collect();
    names.sort_unstable();
    // Each use of a sheet has designators of its own, so each is a file.
    assert_eq!(names, ["X7", "Y1", "Y2"]);

    // KiCad turns first, and mirrors after that. Pin 1 would be on another side the other way around.
    let streams = common::streams(std::fs::read(out.join("top.SchDoc")).unwrap());
    let text = String::from_utf8_lossy(&streams["/FileHeader"]).into_owned();
    let pins: Vec<&str> = text
        .split("|RECORD=")
        .filter(|r| r.starts_with("2|"))
        .collect();
    let of = |record: &str, key: &str| {
        let own = record
            .split('|')
            .find_map(|f| f.strip_prefix(key)?.strip_prefix('='));
        own.unwrap_or("0").split('\0').next().unwrap().to_owned()
    };
    let places = pins
        .iter()
        .map(|p| ["Designator", "Location.X", "Location.Y"].map(|k| of(p, k)));
    // Where they meet the body, in units of 10 mils. On KiCad's sheet that is at 1900, 1900 and at 2100, 2000.
    let height = 830;
    let expected = [("1", 190, height - 190), ("2", 210, height - 200)];
    let expected = expected.map(|(name, x, y)| [name.to_owned(), x.to_string(), y.to_string()]);
    assert_eq!(places.collect::<Vec<_>>(), expected);
    assert_eq!(of(pins[0], "Name"), "I\\N\\");

    // The pin and the part below are on the same net, through the bundle.
    let pins = |net: &engine::ProjectNet| -> Vec<String> {
        let all = net
            .pins
            .iter()
            .map(|p| format!("{}-{}", list.parts[p.part].designator, p.number));
        all.collect()
    };
    let nets: Vec<_> = list.nets.iter().map(pins).collect();
    assert!(
        nets.contains(&vec!["Y1-1".to_owned(), "X7-2".to_owned()])
            || nets.contains(&vec!["X7-2".to_owned(), "Y1-1".to_owned()]),
        "{nets:?}"
    );

    // Cut off anywhere, a file gives an error, and never a crash.
    for end in (0..TOP.len() - 1).step_by(61) {
        std::fs::write(&from, &TOP[..end]).unwrap();
        assert!(engine::kicad::import(&from, &out.join("Cut.PrjPcb")).is_err());
    }
    // A sheet that is missing, or that contains itself.
    std::fs::write(&from, TOP.replace("below.kicad_sch", "gone.kicad_sch")).unwrap();
    assert!(engine::kicad::import(&from, &out.join("Gone.PrjPcb")).is_err());
    std::fs::write(&from, TOP.replace("below.kicad_sch", "top.kicad_sch")).unwrap();
    let circle = engine::kicad::import(&from, &out.join("Circle.PrjPcb"));
    assert!(
        circle
            .unwrap_err()
            .to_string()
            .contains("contain each other")
    );
    std::fs::remove_dir_all(folder).unwrap();
}

/// A small board with what the samples don't have, or have only once.
const SMALL: &str = r#"(kicad_pcb (version 20221018) (generator test)
  (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (1 "In1.Cu" signal "GND layer") (31 "B.Cu" signal)
    (36 "B.SilkS" user) (37 "F.SilkS" user) (44 "Edge.Cuts" user) (49 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "") (net 1 "A") (net 2 "B|C")
  (footprint "Lib:Part" (layer "B.Cu") (at 20 20 90)
    (fp_text reference "U1" (at 0 2 90) (layer "B.SilkS")
      (effects (font (size 1 1) (thickness 0.15)) (justify mirror)))
    (fp_text value "Value" (at 0 -2 90) (layer "B.SilkS") hide
      (effects (font (size 1 1) (thickness 0.15)) (justify mirror)))
    (pad "1" thru_hole oval (at 1 0 90) (size 1 2) (drill oval 0.5 1.5) (layers "*.Cu" "*.Mask") (net 1 "A"))
    (pad "2" smd roundrect (at -1 0 90) (size 1 1) (layers "B.Cu") (roundrect_rratio 0.25)
      (chamfer_ratio 0.2) (chamfer top_left) (net 1 "A")))
  (segment (start 5 5) (end 10 5) (width 0.25) (layer "In1.Cu") (net 1))
  (arc (start 10 5) (mid 15 10) (end 10 15) (width 0.25) (layer "F.Cu") (net 1))
  (via blind (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "In1.Cu") (net 1))
  (gr_rect (start 0 0) (end 30 40) (layer "Edge.Cuts") (width 0.1))
  (gr_circle (center 25 35) (end 27 35) (layer "Edge.Cuts") (width 0.1))
  (zone (net 1) (net_name "A") (layers "F&B.Cu") (name "Two") (hatch edge 0.5)
    (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 1 30) (xy 9 30) (xy 9 39) (xy 1 39))))
  (zone (net 0) (net_name "") (layers "*.Cu") (hatch edge 0.5) (connect_pads (clearance 0))
    (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))
    (polygon (pts (xy 12 30) (xy 19 30) (xy 19 39) (xy 12 39)))))"#;

#[test]
fn a_small_board_keeps_sides_slots_and_areas() {
    let made = engine::kicad::board(SMALL, None).unwrap();
    assert_eq!(
        made.notes,
        ["Pads with a custom shape that are pads with regions now: 1"]
    );
    let (folder, document) = page_of(made.bytes, "small");
    let page = &document.pages[0];
    let counts = ["Component", "Pad", "Via", "Arc", "Polygon"].map(|kind| count(page, kind));
    // The edge has a circle, too.
    assert_eq!(counts, [1, 2, 1, 2, 2]);
    let layers: Vec<String> = page.layers.iter().map(|l| l.name.clone()).collect();
    assert!(layers.iter().any(|name| name == "GND layer"), "{layers:?}");

    // The lower left corner of the edge is at 1000, 1000, and Y goes up.
    let mils = |mm: f64| mm / 0.0254;
    let bounds = |kind: &str, at: usize| {
        let all = page.objects.iter().zip(common::bounds(page));
        let object = all.filter(|(o, _)| o.kind == kind).nth(at);
        object.unwrap().1.unwrap().map(f64::from)
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 0.2, "{a} instead of {b}");
    // A slot pad 1 wide and 2 high on a part turned by 90 degrees, which is at 20, 20, one to its front: up.
    let [left, bottom, right, top] = bounds("Pad", 0);
    near((left + right) / 2.0, 1000.0 + mils(20.0));
    near((bottom + top) / 2.0, 1000.0 + mils(40.0 - 19.0));
    near(right - left, mils(2.0));
    near(top - bottom, mils(1.0));
    let [left, bottom, right, top] = bounds("Via", 0);
    near((left + right) / 2.0, 1000.0 + mils(5.0));
    near((bottom + top) / 2.0, 1000.0 + mils(35.0));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn files_that_cannot_be_read_say_why() {
    let error = |text: &str| engine::kicad::board(text, None).err().unwrap().to_string();
    assert!(error("(kicad_pcb (version 20171130))").contains("KiCad 5 or older"));
    for damaged in [
        "",
        "(kicad_sch (version 20221018))",
        "(kicad_pcb (version 20221018)",
        "PK",
    ] {
        assert!(!error(damaged).is_empty(), "{damaged}");
    }
    // Cut off anywhere, a file gives an error, and never a crash.
    for end in (0..SMALL.len() - 1).step_by(7) {
        assert!(engine::kicad::board(&SMALL[..end], None).is_err());
    }
    // Numbers that make no sense don't bring it down either.
    for (from, to) in [
        ("0.25", "-1"),
        ("(at 20 20 90)", "(at x)"),
        ("30 40", "0 0"),
        ("10 15", "10 5"),
    ] {
        let _ = engine::kicad::board(&SMALL.replace(from, to), None);
    }
}
