//! Compares files for manufacturers with those that Altium exported from the same boards.

mod common;
#[path = "common/gerber.rs"]
mod gerber;

use std::collections::HashMap;
use std::path::PathBuf;

use engine::{Document, OutputKind, Page};

/// The versions of a board that were exported, with the folder of each.
const EXPORTED: [(&str, &str); 4] = [
    ("PCBFireflyCase", "V1"),
    ("PCBFireflyCaseV2", "V2"),
    ("PCBFireflyCaseV3", "V3"),
    ("PCBFireflyCaseV3.1", "V3.1"),
];

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/lorabug")
}

fn files(page: &Page, kind: OutputKind) -> HashMap<String, String> {
    let output = page.output(kind);
    assert_eq!(output.warnings, [""; 0]);
    output
        .files
        .into_iter()
        .map(|f| (f.ending, f.contents))
        .collect()
}

fn read(path: PathBuf) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[test]
fn plots_match_altiums() {
    let layers = [
        ("GTL", "_Copper_Signal_Top.gbr"),
        ("GBL", "_Copper_Signal_Bot.gbr"),
        ("GTS", "_Soldermask_Top.gbr"),
        ("GBS", "_Soldermask_Bot.gbr"),
        ("GTP", "_Pastemask_Top.gbr"),
        ("GTO", "_Legend_Top.gbr"),
        ("GBO", "_Legend_Bot.gbr"),
    ];
    let mut compared = 0;
    for (name, version) in EXPORTED {
        let document = Document::open(&folder().join(format!("{name}.PcbDoc"))).unwrap();
        let ours = files(&document.pages[0], OutputKind::Gerbers);
        let outputs = folder()
            .join("Project Outputs for LoRaBugBoard")
            .join(version);
        for (extension, ending) in layers {
            let Some(theirs) = read(outputs.join(format!("{name}.{extension}"))) else {
                continue;
            };
            let (ours, theirs) = (gerber::read(&ours[ending]), gerber::read(&theirs));
            let (a, b) = (ours.bounds(), theirs.bounds());
            if a[0] > a[2] && b[0] > b[2] {
                println!("{version} {extension}: both empty");
                continue;
            }
            let area = [
                a[0].min(b[0]) - 2.0,
                a[1].min(b[1]) - 2.0,
                a[2].max(b[2]) + 2.0,
                a[3].max(b[3]) + 2.0,
            ];
            let step = 1.0;
            let (ours, theirs) = (ours.draw(area, step), theirs.draw(area, step));
            let [more, less] = ours.differs(&theirs, 1);
            let share =
                |points: Vec<(usize, usize)>| 100.0 * points.len() as f64 / theirs.count() as f64;
            let (more, less) = (share(more), share(less));
            println!("{version} {extension}: {more:.4}% more, {less:.4}% less");
            // The first version was changed a little after it was exported: a fiducial moved. Our
            // letters look different from Altium's, on purpose.
            let most = match (version, extension) {
                ("V1", "GTO") => 13.0,
                ("V1", "GTL" | "GTS") => 0.6,
                (_, "GTO") => 7.0,
                (_, "GTL") => 0.04,
                (_, "GTS" | "GTP") => 0.02,
                _ => 0.0,
            };
            if let Ok(folder) = std::env::var("PICTURES") {
                ours.save_with(
                    &theirs,
                    &PathBuf::from(folder).join(format!("{version}-{extension}.ppm")),
                );
            }
            assert!(
                more <= most && less <= most,
                "{version} {extension}: {more}% and {less}%"
            );
            compared += 1;
        }
    }
    // All but the bottom legends, which are empty, and a paste mask that wasn't exported.
    assert_eq!(compared, 23);
}

#[test]
fn holes_match_altiums() {
    for (name, version) in EXPORTED {
        let document = Document::open(&folder().join(format!("{name}.PcbDoc"))).unwrap();
        let ours = files(&document.pages[0], OutputKind::Drills);
        assert_eq!(ours.len(), 1, "every hole is plated and goes through");
        assert!(ours["_PTH_Drill.drl"].contains("TF.FileFunction,Plated,1,2,PTH"));
        let outputs = folder()
            .join("Project Outputs for LoRaBugBoard")
            .join(version);
        let theirs = ["RoundHoles", "SlotHoles"]
            .map(|kind| gerber::holes(&read(outputs.join(format!("{name}-{kind}.TXT"))).unwrap()));
        let mut theirs = theirs.concat();
        let ours: Vec<_> = ours.values().flat_map(|text| gerber::holes(text)).collect();
        assert_eq!(ours.len(), theirs.len(), "{version}");
        // Altium's have two decimals of a mil, and ours four of a millimeter.
        let is_near = |a: i64, b: i64| (a - b).abs() <= 1;
        let mut lost = Vec::new();
        for (from, to, size) in ours {
            let is_same = |(a, b, other): &gerber::Hole| {
                let near = |a: &[i64; 2], b: &[i64; 2]| is_near(a[0], b[0]) && is_near(a[1], b[1]);
                is_near(*other, size)
                    && (near(a, &from) && near(b, &to) || near(a, &to) && near(b, &from))
            };
            match theirs.iter().position(is_same) {
                Some(at) => drop(theirs.swap_remove(at)),
                None => lost.push((from, to, size)),
            }
        }
        assert!(lost.is_empty(), "{version}: {lost:?} instead of {theirs:?}");
    }
}

#[test]
fn parts_are_where_altium_puts_them() {
    for (name, version) in &EXPORTED[2..] {
        let document = Document::open(&folder().join(format!("{name}.PcbDoc"))).unwrap();
        let ours = files(&document.pages[0], OutputKind::Positions);
        let row = |line: &str| -> Vec<String> {
            line[1..line.len() - 1]
                .split("\",\"")
                .map(str::to_owned)
                .collect()
        };
        let ours: Vec<_> = ours["_Pick_Place.csv"]
            .split_terminator("\r\n")
            .skip(1)
            .map(row)
            .collect();
        let path = format!("Project Outputs for LoRaBugBoard/{version}/Pick Place for {name}.txt");
        let theirs = read(folder().join(path)).unwrap();
        let rows = theirs
            .lines()
            .skip_while(|l| !l.starts_with("Designator"))
            .skip(1);
        let (mut count, mut other) = (0, Vec::new());
        for line in rows.filter(|l| !l.trim().is_empty()) {
            // Long names push the columns out of line.
            let words: Vec<_> = line.split_whitespace().collect();
            let mils = |w: &&str| w.strip_suffix("mil")?.parse::<f64>().ok();
            let mils: Vec<_> = words.iter().filter_map(mils).collect();
            let side = words
                .windows(2)
                .position(|w| matches!(w[0], "T" | "B") && w[1].parse::<f64>().is_ok());
            let angle: f64 = words[side.unwrap() + 1].parse().unwrap();
            let is_here = ours.iter().any(|own| {
                let number = |i: usize| own[i].parse::<f64>().unwrap();
                let near = |a: f64, b: f64| (a / 0.0254 - b).abs() < 0.02;
                own[0].starts_with(words[0])
                    && near(number(4), mils[0])
                    && near(number(5), mils[1])
                    && (number(6) - angle)
                        .rem_euclid(360.0)
                        .min((angle - number(6)).rem_euclid(360.0))
                        < 0.01
            });
            count += 1;
            if !is_here {
                other.push(words[0].to_owned());
            }
        }
        // A logo has no pads, and Altium's position for it is the corner of the sheet.
        assert_eq!(other, ["Logo1"], "{version}");
        assert_eq!(count, ours.len());
    }
}

/// Gerbers for boards of several layers and versions can be read, and have what the format wants.
#[test]
fn every_board_can_be_plotted() {
    let mut paths = common::libraries("PcbDoc");
    paths.retain(|p| !p.to_string_lossy().contains("Case"));
    for path in paths {
        let document = Document::open(&path).unwrap();
        let page = &document.pages[0];
        let output = page.output(OutputKind::Gerbers);
        let name = path.display();
        let copper = output
            .files
            .iter()
            .filter(|f| f.ending.starts_with("_Copper"));
        let functions: Vec<_> = copper
            .map(|f| gerber::read(&f.contents).attributes[1].clone())
            .collect();
        assert!(
            functions[0].ends_with("Copper,L1,Top"),
            "{name}: {functions:?}"
        );
        let last = format!("Copper,L{},Bot", functions.len());
        assert!(
            functions.last().unwrap().ends_with(&last),
            "{name}: {functions:?}"
        );
        for file in &output.files {
            let plot = gerber::read(&file.contents);
            assert!(plot.attributes[2].starts_with("TF.FilePolarity"), "{name}");
            assert!(file.contents.ends_with("M02*\n"));
            // A pad that is plotted at once can be told apart from copper around it.
            if file.ending == "_Copper_Signal_Top.gbr"
                && page.objects.iter().any(|o| o.kind == "Pad")
            {
                assert!(plot.flashes > 0, "{name}");
            }
        }
        for file in page.output(OutputKind::Drills).files {
            assert!(
                !gerber::holes(&file.contents).is_empty(),
                "{name}: {}",
                file.ending
            );
        }
    }
}

/// Compare the exported drill path with the actual copper on both sides (#63).
/// The pad is only 30 mil across, but the slot reaches 45 mil either side of centre.
#[test]
fn both_copper_plots_clear_the_rotated_slot_in_the_drill_file() {
    use engine::{Clipboard, Edit, Editor, ItemKind, NewItem, Value};
    let mut editor = Editor::create("Slot.PcbDoc".as_ref()).unwrap();
    let none = Clipboard::default();
    let mut place = |kind, points, fields: Vec<(&str, Value)>| {
        let item = NewItem {
            kind,
            points,
            fields: fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            motions: vec![],
        };
        editor.apply(0, &Edit::Place { item }, &none).unwrap();
    };
    place(
        ItemKind::Pad,
        vec![[500., 500.]],
        vec![
            ("Layer", Value::Choice(74)),
            ("SizeX", Value::Length(30.)),
            ("SizeY", Value::Length(30.)),
            ("HoleSize", Value::Length(30.)),
            ("HoleShape", Value::Choice(2)),
            ("HoleLength", Value::Length(90.)),
            ("Plated", Value::Flag(false)),
            ("Rotation", Value::Angle(90.)),
        ],
    );
    for layer in [1, 32] {
        let square = vec![[100., 100.], [900., 100.], [900., 900.], [100., 900.]];
        place(
            ItemKind::PolygonPour,
            square,
            vec![("Layer", Value::Choice(layer))],
        );
    }
    editor
        .apply(0, &Edit::Repour { objects: None }, &none)
        .unwrap();
    let page = &editor.pages()[0];
    let drills = files(page, OutputKind::Drills);
    let holes = gerber::holes(&drills["_NPTH_Drill.drl"]);
    assert_eq!(holes, vec![([50000, 47000], [50000, 53000], 3000)]);
    let plots = files(page, OutputKind::Gerbers);
    for side in ["Top", "Bot"] {
        let copper = gerber::read(&plots[&format!("_Copper_Signal_{side}.gbr")]);
        for sign in [-1., 1.] {
            // Probe through both drilled ends and into the 10 mil clearance.
            let strip = |from: f64, to: f64| {
                let a = 500. + sign * from;
                let b = 500. + sign * to;
                copper.draw([498., a.min(b), 502., a.max(b)], 0.5)
            };
            assert_eq!(strip(20., 54.).count(), 0, "{side} end {sign}");
            assert!(strip(56., 60.).count() > 0, "{side} missing pour");
        }
    }
}
