//! Compares the rule check with the violations that Altium stored in the samples.

mod common;

use std::collections::BTreeSet;

use altium_io::Package;
use engine::Document;
use engine::copper::gap;

/// The two objects a violation is about, by their records. The second is 0 if there is only one.
type Pair = (u32, u32);

fn record(kind: &str, at: &str) -> Option<u32> {
    let kind = match kind {
        "Arc" => 1,
        "Pad" => 2,
        "Via" => 3,
        "Track" => 4,
        "Text" => 5,
        "Fill" => 6,
        "Region" | "PolyRegion" => 11,
        _ => return None,
    };
    Some(kind << 24 | at.trim().parse::<u32>().ok()?)
}

/// Violations that someone waived. Altium keeps them among the others, and here they aren't reported.
fn waived(package: &Package) -> BTreeSet<Pair> {
    let records = package.records("/WaivedViolations/Data");
    let records = records.map(|r| r.items).unwrap_or_default();
    let pairs = records.iter().filter_map(|r| {
        let fields = r.params()?;
        let get = |key: &str| fields.get(key).unwrap_or_default();
        let a = record(&get("PRIM1KIND"), &get("PRIM1INDEX"))?;
        let b = record(&get("PRIM2KIND"), &get("PRIM2INDEX"))?;
        Some((a.max(b), a.min(b)))
    });
    pairs.collect()
}

fn stored(package: &Package, storage: &str) -> BTreeSet<Pair> {
    let waived = waived(package);
    let records = package.records(&format!("/{storage}/Data"));
    let records = records.map(|r| r.items).unwrap_or_default();
    let pairs = records.iter().filter_map(|r| {
        let fields = r.params()?;
        let get = |key: &str| fields.get(key).unwrap_or_default();
        let first = record(&get("PRIM1ID"), &get("PRIM1INDEX"));
        let second = record(&get("PRIM2ID"), &get("PRIM2INDEX"));
        let (a, b) = (first.or(second)?, first.and(second).unwrap_or(0));
        Some((a.max(b), a.min(b)))
    });
    pairs.filter(|p| !waived.contains(p)).collect()
}

/// A board that was changed after it was checked: its violations are of things that have moved since.
const OUTDATED: &str = "DD2090_4CAM_FFC.PcbDoc";

fn checked_boards() -> Vec<std::path::PathBuf> {
    let mut all = common::libraries("PcbDoc");
    let count = all.len();
    all.retain(|path| !path.ends_with(OUTDATED));
    assert_eq!(all.len() + 1, count);
    all
}

/// The pairs of objects that violate a rule, by their records.
fn found(path: &std::path::Path, rule: &str) -> BTreeSet<Pair> {
    let document = Document::open(path).unwrap();
    let page = &document.pages[0];
    let record = |v: &engine::Violation, i: usize| {
        let object = v.objects.get(i).and_then(|o| page.object(*o));
        object.and_then(|o| o.record).unwrap_or(0)
    };
    let violations = page.check_rules().into_iter().filter(|v| v.rule == rule);
    let pairs = violations.map(|v| (record(&v, 0), record(&v, 1)));
    pairs.map(|(a, b)| (a.max(b), a.min(b))).collect()
}

/// Boards whose lists of slivers aren't complete: they leave out pads that newer versions of the same
/// board have in theirs, or pads just like others that are listed.
const INCOMPLETE: [&str; 3] = [
    "PCBFireflyCase.PcbDoc",
    "v2/Inverter.PcbDoc",
    "maxout_conn.PcbDoc",
];

#[test]
fn violations_are_those_that_altium_found() {
    let kinds = [
        ("Clearance", "TClearanceViolation"),
        ("ShortCircuit", "TShortCircuitViolation"),
        ("HoleToHoleClearance", "THoleToHoleViolation"),
        ("HoleSize", "TMaxMinPadSlotWidthViolation"),
        ("MinimumAnnularRing", "TMinimumAnnularRingViolation"),
        ("NetAntennae", "TNetAntennaeViolation"),
        // All of these are about nets of pairs.
        ("DiffPairsRouting", "TMaxWidthTrackViolation"),
        ("MinimumSolderMaskSliver", "TMinSolderMaskSliverViolation"),
    ];
    let mut count = 0;
    for path in checked_boards() {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        for (kind, storage) in kinds {
            let theirs = stored(&package, storage);
            if theirs.is_empty() {
                continue; // It may not have been checked.
            }
            let mut own = found(&path, kind);
            if kind == "Clearance" {
                // What touches is only reported as a short here.
                let shorts = stored(&package, "TShortCircuitViolation");
                own.extend(theirs.intersection(&shorts));
            }
            if kind == "MinimumSolderMaskSliver" && INCOMPLETE.iter().any(|b| path.ends_with(b)) {
                assert!(own.is_superset(&theirs), "{kind} on {}", path.display());
            } else {
                assert_eq!(own, theirs, "{kind} on {}", path.display());
            }
            count += theirs.len();
        }
    }
    assert!(count > 1100, "{count}");
}

/// Altium found five regions too close to the edge of one board, all of which were accepted. Poured copper keeps
/// its distance on all boards, apart from the corners of curves.
#[test]
fn distances_to_the_edge_are_those_that_altium_found() {
    let mut boards = 0;
    for path in checked_boards() {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let rules = package.records("/Rules6/Data").unwrap().items;
        let is_edge = |r: &altium_io::Record| {
            let kind = r.params().and_then(|p| p.get("RULEKIND"));
            kind.is_some_and(|k| k == "BoardOutlineClearance")
        };
        if !rules.iter().any(is_edge) {
            continue;
        }
        let document = Document::open(&path).unwrap();
        let page = &document.pages[0];
        let found = page.check_rules().into_iter();
        let own = found.filter(|v| v.rule == "BoardOutlineClearance");
        // The plotted board identifier on this sample is closer than the edge rule.
        let mut copper = 0;
        for violation in own.filter(|v| !v.text.ends_with("Overlay")) {
            let object = &page.objects[violation.objects[0] as usize];
            if object.kind == "Text" && path.ends_with("CANOPi_Topboard.PcbDoc") {
                assert_eq!(object.name, "TopBoard V1.1");
                assert!(violation.mark.is_some_and(|m| (1..=32).contains(&m.layer)));
            } else {
                copper += 1;
            }
        }
        // Two fills there are 7.9 mil from the edge, where the rule wants 10. That board has no list.
        let is_known = path.ends_with("Port Deployable Solar Panel.PcbDoc");
        assert_eq!(copper, if is_known { 2 } else { 0 }, "{}", path.display());
        boards += 1;
    }
    assert!(boards >= 5, "{boards}");

    // Without what was accepted, exactly those five are back.
    let paths = checked_boards();
    let path = paths.iter().find(|p| p.ends_with("EL6905.PcbDoc")).unwrap();
    let mut package = Package::open(std::fs::read(path).unwrap()).unwrap();
    assert!(found(path, "BoardOutlineClearance").is_empty());
    package.put("/WaivedViolations/Data", Some(Vec::new()));
    let theirs = stored(&package, "TBoardOutlineClearanceViolation");
    let file = std::env::temp_dir().join(format!("altidumb-edge-{}.PcbDoc", std::process::id()));
    std::fs::write(&file, package.save().unwrap()).unwrap();
    let own = found(&file, "BoardOutlineClearance");
    std::fs::remove_file(&file).unwrap();
    assert_eq!((own, theirs.len()), (theirs, 5));
}

/// A board with rules, and what the check says about it: texts, without the places.
#[test]
fn heights_lengths_edges_and_missing_copper() {
    use engine::{Clipboard, DesignRule, Edit, Editor, ItemKind, NewItem, Value};
    let none = Clipboard::default();
    let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let square = |side: f64| vec![[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]];
    let shape = Edit::BoardShape {
        objects: Vec::new(),
        points: square(2000.0),
    };
    board.apply(0, &shape, &none).unwrap();
    let rule = |kind: &str, fields: &[(&str, f64)]| DesignRule {
        position: None,
        kind: kind.to_owned(),
        name: kind.to_owned(),
        comment: String::new(),
        unique_id: String::new(),
        enabled: true,
        priority: 1,
        scopes: ["All".to_owned(), "All".to_owned()],
        fields: fields
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Value::Length(*value)))
            .collect(),
    };
    let mut rules = board.rules().unwrap();
    rules.retain(|r| r.kind != "UnpouredPolygon");
    rules.push(rule("BoardOutlineClearance", &[("GAP", 20.0)]));
    rules.push(rule("UnpouredPolygon", &[]));
    board.apply(0, &Edit::Rules { rules }, &none).unwrap();
    let place = |board: &mut Editor, kind, points: Vec<[f64; 2]>, layer| {
        let item = NewItem {
            kind,
            points,
            fields: vec![("Layer".to_owned(), Value::Choice(layer))],
            motions: Vec::new(),
        };
        board.apply(0, &Edit::Place { item }, &none).unwrap();
    };
    let said = |board: &Editor, rule: &str| -> Vec<String> {
        let found = board.pages()[0].check_rules().into_iter();
        let own = found.filter(|v| v.rule == rule);
        let head = |text: String| {
            text.split(") Between")
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        own.map(|v| head(v.text)).collect()
    };
    let edge = "BoardOutlineClearance";
    // 10 mil wide, so 25 mil from the edge is exactly enough, on any layer.
    place(
        &mut board,
        ItemKind::Track,
        vec![[25.0, 100.0], [25.0, 900.0]],
        1,
    );
    assert!(said(&board, edge).is_empty());
    place(
        &mut board,
        ItemKind::Track,
        vec![[24.0, 1000.0], [24.0, 1900.0]],
        32,
    );
    assert_eq!(
        said(&board, edge),
        ["Board Outline Clearance(Outline Edge): (19mil < 20mil"]
    );
    // Silkscreen counts as well, and what goes across. Mechanical layers don't.
    place(
        &mut board,
        ItemKind::Track,
        vec![[500.0, -50.0], [500.0, 50.0]],
        33,
    );
    place(
        &mut board,
        ItemKind::Track,
        vec![[600.0, -50.0], [600.0, 50.0]],
        57,
    );
    let mut both = said(&board, edge);
    both.sort();
    assert_eq!(
        both,
        [
            "Board Outline Clearance(Outline Edge): (19mil < 20mil",
            "Board Outline Clearance(Outline Edge): (Collision < 20mil"
        ]
    );
    // Too small for its neck, so nothing is poured.
    assert!(said(&board, "UnpouredPolygon").is_empty());
    let sliver = vec![[1000.0, 1000.0], [1100.0, 1000.0], [1100.0, 1001.0]];
    place(&mut board, ItemKind::PolygonPour, sliver, 1);
    let found = said(&board, "UnpouredPolygon");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("Modified Polygon: Polygon Not Poured"));

    // On a real board: the highest part, and the longest net.
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (_, mut board) = common::open(path);
    let base: Vec<_> = board.rules().unwrap();
    let limited = |board: &mut Editor, new: DesignRule| {
        let mut rules = base.clone();
        rules.retain(|r| r.kind != new.kind);
        let kind = new.kind.clone();
        rules.push(new);
        board
            .apply(0, &Edit::Rules { rules }, &Clipboard::default())
            .unwrap();
        let count = said(board, &kind).len();
        board.undo().unwrap();
        count
    };
    let height = |low, high| rule("Height", &[("MINHEIGHT", low), ("MAXHEIGHT", high)]);
    let all = common::objects(&board.pages()[0], "Component").len();
    assert_eq!(limited(&mut board, height(0.0, 5000.0)), 0);
    let over: Vec<_> = [10.0, 50.0, 100.0]
        .map(|h| limited(&mut board, height(0.0, h)))
        .into();
    assert!(
        over[0] >= over[1] && over[1] >= over[2] && over[0] > 0,
        "{over:?}"
    );
    let under = limited(&mut board, height(50.001, 5000.0));
    assert_eq!(under + over[1], all, "each is higher or lower than 50 mil");
    let length = |low, high| rule("Length", &[("MINLIMIT", low), ("MAXLIMIT", high)]);
    assert_eq!(limited(&mut board, length(0.0, 100_000.0)), 0);
    let (long, short) = (
        limited(&mut board, length(0.0, 300.0)),
        limited(&mut board, length(300.001, 100_000.0)),
    );
    let nets = limited(&mut board, length(100_000.0, 200_000.0));
    // Including via height at both limits puts every net on exactly one side.
    let both = long > 5 && short > 5 && long + short == nets;
    assert!(both, "{long}, {short}, {nets}");
}

/// Our letters differ from Altium's, so only what has no text has to be the same.
#[test]
fn silkscreen_is_checked_as_altium_does() {
    let kinds = [
        ("SilkToSilkClearance", "TSilkToSilkClearanceViolation"),
        // Longer names are cut off.
        (
            "SilkToSolderMaskClearance",
            "TSilkToSolderMaskClearanceViola",
        ),
    ];
    let (mut same, mut different, mut exact) = (0, 0, 0);
    for path in checked_boards() {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        for (kind, storage) in kinds {
            let theirs = stored(&package, storage);
            // The oldest board has a list without some of its texts.
            if theirs.is_empty() || path.ends_with("PCBFireflyCase.PcbDoc") {
                continue;
            }
            let own = found(&path, kind);
            let has_text = |p: &&Pair| p.0 >> 24 == 5 || p.1 >> 24 == 5;
            for pair in own.symmetric_difference(&theirs) {
                assert!(has_text(&pair), "{kind} {pair:?} on {}", path.display());
                different += 1;
            }
            same += own.intersection(&theirs).count();
            exact += own.iter().filter(|p| !has_text(p)).count();
        }
    }
    assert!(exact > 250, "{exact}");
    assert!(same > 800 && different * 20 < same, "{same} {different}");
}

/// ODrive's rules make exceptions for parts that belong together, which would be reported otherwise.
#[test]
fn components_need_room_unless_a_rule_says_otherwise() {
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("odrive/v2/Inverter.PcbDoc"));
    let (_, mut editor) = common::open(path.unwrap());
    let count = |editor: &engine::Editor| {
        let page = editor.pages()[0].clone();
        let found = page.check_rules().into_iter();
        let found = found.filter(|v| v.rule == "ComponentClearance");
        let texts = found.map(|v| v.text);
        texts.collect::<BTreeSet<_>>()
    };
    let before = count(&editor);
    assert!(before.is_empty(), "{before:?}");
    let mut rules = editor.rules().unwrap();
    for rule in &mut rules {
        rule.enabled &= rule.name != "ScrewTerminals";
    }
    let edit = engine::Edit::Rules { rules };
    editor
        .apply(0, &edit, &engine::Clipboard::default())
        .unwrap();
    let after = count(&editor);
    // A hole inside the frame of each of three screw terminals.
    assert_eq!(after.len(), 3, "{after:?}");
}

/// Where Altium drew its markers.
#[test]
fn marks_are_where_altium_has_them() {
    let (mut count, mut odd) = (0, 0);
    for path in checked_boards() {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let found = Document::open(&path).unwrap().pages[0].check_rules();
        let kinds = [
            ("Clearance", "TClearanceViolation"),
            ("HoleToHoleClearance", "THoleToHoleViolation"),
            ("MinimumSolderMaskSliver", "TMinSolderMaskSliverViolation"),
            (
                "SilkToSolderMaskClearance",
                "TSilkToSolderMaskClearanceViola",
            ),
        ];
        for (kind, storage) in kinds {
            for theirs in places(&package, storage) {
                let mut marks = found
                    .iter()
                    .filter(|v| v.rule == kind)
                    .filter_map(|v| v.mark);
                let size = gap(theirs[0], theirs[1]);
                let is_there = marks.any(|m| {
                    // Sides that are parallel are as close in many places.
                    let is_as_long = (gap(m.from, m.to) - size).abs() < 0.05;
                    away(m, theirs) < 0.5 || is_as_long && away(m, theirs) < 150.0
                });
                // What overlaps has many places to choose from, and texts have other letters.
                let is_vague = size == 0.0 || kind.starts_with("Silk");
                odd += usize::from(!is_there && !is_vague);
                count += usize::from(is_there);
            }
        }
    }
    // A via and a pad of version 4, for which version 3 has the same distance as we do.
    assert_eq!(odd, 1);
    assert!(count > 1000, "{count}");
}

/// The two ends of each marker that Altium stored.
fn places(package: &Package, storage: &str) -> Vec<[[f64; 2]; 2]> {
    let records = package.records(&format!("/{storage}/Data"));
    let records = records.map(|r| r.items).unwrap_or_default();
    let places = records.iter().map(|record| {
        let fields = record.params().unwrap();
        [1, 2].map(|n| {
            ["X", "Y"].map(|axis| {
                let text = fields.get(&format!("LOCATION{n}.{axis}")).unwrap();
                text.trim_end_matches("mil").parse().unwrap()
            })
        })
    });
    places.collect()
}

/// How far a mark is from where it should be, whichever end comes first.
fn away(mark: engine::Mark, [a, b]: [[f64; 2]; 2]) -> f64 {
    let off = |a, b| gap(mark.from, a).max(gap(mark.to, b));
    off(a, b).min(off(b, a))
}

/// What someone accepted isn't reported, and comes back if the list of that is gone.
#[test]
fn waived_violations_are_left_out() {
    let mut count = 0;
    for path in common::libraries("PcbDoc") {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let waived = waived(&package);
        if waived.is_empty() {
            continue;
        }
        let kinds = ["SilkToSolderMaskClearance", "BoardOutlineClearance"];
        for kind in kinds {
            assert!(
                found(&path, kind).is_disjoint(&waived),
                "{}",
                path.display()
            );
        }
        count += waived.len();
    }
    assert!(count >= 8, "{count}");
}

/// Records of objects and rules move when others are removed. What was accepted has to move along.
#[test]
fn waivers_follow_what_they_are_about() {
    let waived = |editor: &engine::Editor| {
        let package = Package::open(editor.to_bytes().unwrap()).unwrap();
        let rules = package.records("/Rules6/Data").unwrap().items;
        let records = package.records("/WaivedViolations/Data").unwrap().items;
        let fields = records.iter().map(|r| r.params().unwrap());
        // By what the records say, which doesn't depend on where they are.
        let about = |kind: &str, at: &str| {
            let storage = match kind {
                "Board" => return None,
                "PolyRegion" => "Regions6".to_owned(),
                _ => format!("{kind}s6"),
            };
            let records = package.records(&format!("/{storage}/Data")).unwrap();
            let record = &records.items[at.trim().parse::<usize>().unwrap()];
            Some(
                record
                    .blocks
                    .iter()
                    .map(|b| b.data.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let all = fields.map(|f| {
            let get = |key: &str| f.get(key).unwrap_or_default();
            let rule: usize = get("RULEINDEX").trim().parse().unwrap();
            let rule = rules[rule].params().unwrap().get("NAME").unwrap();
            let a = about(&get("PRIM1KIND"), &get("PRIM1INDEX"));
            (rule, a, about(&get("PRIM2KIND"), &get("PRIM2INDEX")))
        });
        all.collect::<Vec<_>>()
    };
    let mut moved = 0;
    for path in common::libraries("PcbDoc") {
        let (bytes, mut editor) = common::open(&path);
        if self::waived(&Package::open(bytes).unwrap()).is_empty() {
            continue;
        }
        let before = waived(&editor);
        let page = editor.pages()[0].clone();
        // The first free object of each kind, and the first rule that nothing was accepted of.
        let kinds = ["Track", "Arc", "Via", "Pad"];
        let first = |kind: &&str| {
            let mut all = page.objects.iter();
            let free = all.position(|o| o.kind == *kind && o.owner.is_none() && o.record.is_some());
            free.map(|at| at as u32)
        };
        let objects: Vec<_> = kinds.iter().filter_map(first).collect();
        assert!(objects.len() > 1);
        let none = engine::Clipboard::default();
        editor
            .apply(0, &engine::Edit::Delete { objects }, &none)
            .unwrap();
        assert_eq!(waived(&editor), before, "{}", path.display());
        let mut rules = editor.rules().unwrap();
        let unused = |r: &engine::DesignRule| before.iter().all(|b| b.0 != r.name);
        let first = rules.iter().position(unused).unwrap();
        rules.remove(first);
        editor
            .apply(0, &engine::Edit::Rules { rules }, &none)
            .unwrap();
        assert_eq!(waived(&editor), before, "{}", path.display());
        moved += before.len();
    }
    assert!(moved >= 13, "{moved}");
}

/// Boards whose makers published what Altium's check said: nothing, apart from what they had accepted. Rules that
/// we don't check aren't counted.
#[test]
fn published_boards_are_as_clean_as_altium_said() {
    let mut boards = 0;
    for name in ["slave.PcbDoc", "foxbms2-interface-ltc6820.PcbDoc"] {
        let files = common::files_in("more", "PcbDoc");
        // The server they come from may have been down.
        let Some(path) = files.iter().find(|p| p.ends_with(name)) else {
            continue;
        };
        let document = Document::open(path).unwrap();
        // With the kinds of rule that were switched on for it.
        let found = document.pages[0].check_rule_set(engine::RuleSet::Batch);
        let texts = found.iter().map(|v| &v.text);
        // Our letters aren't exactly as large, so some texts come too close to lines around them: 24 on a Mac. Other
        // systems have other fonts.
        let is_letters = |t: &&String| t.contains("Silk Text to Silk");
        let (letters, mut others): (Vec<_>, Vec<_>) = texts.partition(is_letters);
        // The letters that stand in for Arial on Linux reach a little further. One designator is close to the edge.
        if !altium::render::text::is_installed("Arial") {
            others.retain(|t| !(t.contains("Outline Edge") && t.ends_with("And R201_1")));
        }
        // On this board the two inner-layer labels fall inside the 6 mil gap
        // around the pour. Their exact outlines depend on the available font.
        if name == "foxbms2-interface-ltc6820.PcbDoc" {
            others.retain(|t| {
                !(t.starts_with("Clearance Constraint:")
                    && t.contains("Between Polygon Region")
                    && (t.ends_with("Supply And L3") || t.ends_with("GND And L2")))
            });
        }
        assert!(others.is_empty(), "{name}: {others:#?}");
        assert!(letters.len() <= 40, "{name}: {}", letters.len());
        boards += 1;
    }
    println!("{boards} boards");
}

/// Rules for the area of a processor only apply there, and the boards that have them are finished.
#[test]
fn rules_can_be_about_rooms() {
    let files = common::files_in("more", "PcbDoc");
    let path = files.iter().find(|p| p.ends_with("PiMX8MP_r0.3.PcbDoc"));
    let document = Document::open(path.unwrap()).unwrap();
    let page = &document.pages[0];
    let kinds = [
        "Clearance",
        "Width",
        "ShortCircuit",
        "BoardOutlineClearance",
    ];
    let found = page.check_rules().into_iter();
    let texts: Vec<_> = found
        .filter(|v| kinds.contains(&&*v.rule))
        .map(|v| v.text)
        .collect();
    assert!(texts.is_empty(), "{texts:#?}");
    let touching = page.matching("TouchesRoom('ROOM_CPU')").unwrap();
    let within = page.matching("WithinRoom('ROOM_CPU')").unwrap();
    assert!(!within.is_empty() && within.len() < touching.len());
    assert!(within.iter().all(|o| touching.contains(o)));
    assert!(touching.len() < page.objects.len() / 2);
}

#[test]
fn all_tracks_includes_copper_without_a_net() {
    use engine::{Clipboard, DesignRule, Edit, Editor, ItemKind, NewItem, Value};
    let mut board = Editor::create("Width.PcbDoc".as_ref()).unwrap();
    let none = Clipboard::default();
    let mut rules = board.rules().unwrap();
    rules.retain(|r| r.kind != "Width");
    rules.push(DesignRule {
        position: None,
        kind: "Width".into(),
        name: "Width".into(),
        comment: String::new(),
        unique_id: String::new(),
        enabled: true,
        priority: 1,
        scopes: ["All".into(), "All".into()],
        fields: vec![("MINLIMIT".into(), Value::Length(10.0))],
    });
    board.apply(0, &Edit::Rules { rules }, &none).unwrap();
    for (y, width) in [(100.0, 2.0), (200.0, 10.0)] {
        let item = NewItem {
            kind: ItemKind::Track,
            points: vec![[100.0, y], [500.0, y]],
            fields: vec![
                ("Layer".into(), Value::Choice(1)),
                ("Width".into(), Value::Length(width)),
            ],
            motions: vec![],
        };
        board.apply(0, &Edit::Place { item }, &none).unwrap();
    }
    // A signal-layer keepout is a boundary, not a copper trace.
    let item = NewItem {
        kind: ItemKind::Track,
        points: vec![[100., 300.], [500., 300.]],
        fields: vec![
            ("Layer".into(), Value::Choice(1)),
            ("Keepout".into(), Value::Flag(true)),
            ("Width".into(), Value::Length(2.0)),
        ],
        motions: vec![],
    };
    board.apply(0, &Edit::Place { item }, &none).unwrap();
    let page = &board.pages()[0];
    let tracks = common::objects(page, "Track");
    assert_eq!(tracks.len(), 3);
    assert!(
        tracks
            .iter()
            .all(|&o| page.objects[o as usize].net.is_none())
    );
    let found: Vec<_> = page
        .check_rules()
        .into_iter()
        .filter(|v| v.rule == "Width")
        .map(|v| v.objects)
        .collect();
    assert_eq!(found, [vec![tracks[0]]]);
}

/// A Net Tie connects its own pads, but can't give a third net permission to touch either one.
#[test]
fn unrelated_tracks_must_clear_net_ties() {
    use engine::{Clipboard, Edit, ItemKind, NewItem, Value};
    let files = common::files_in("more", "PcbDoc");
    let path = files
        .iter()
        .find(|p| p.ends_with("PiMX8MP_r0.3.PcbDoc"))
        .unwrap();
    let (_, mut editor) = common::open(path);
    let page = editor.pages()[0].clone();
    let pad = page.find("Pad", "NT1-1").unwrap();
    let other = page.find("Pad", "NT1-2").unwrap();
    let nets = [pad, other].map(|i| page.objects[i as usize].net.unwrap());
    let third = page
        .nets
        .iter()
        .enumerate()
        .find(|(i, n)| !nets.contains(&(*i as u32)) && !n.name.is_empty())
        .unwrap();
    let copper = page.copper().iter().find(|p| p.object == pad).unwrap();
    let [left, bottom, right, top] = copper.bounds;
    let layer = copper.layers.trailing_zeros() as i32 + 1;
    for (y, rule) in [
        ((bottom + top) / 2.0, "ShortCircuit"),
        (top + 1.5, "Clearance"),
    ] {
        let item = NewItem {
            kind: ItemKind::Track,
            points: vec![[left - 5.0, y], [right + 5.0, y]],
            fields: vec![
                ("Layer".into(), Value::Choice(layer)),
                ("Width".into(), Value::Length(2.0)),
                ("Net".into(), Value::Text(third.1.name.clone())),
            ],
            motions: vec![],
        };
        let outcome = editor
            .apply(0, &Edit::Place { item }, &Clipboard::default())
            .unwrap();
        let now = &editor.pages()[0];
        let pad = now.find("Pad", "NT1-1").unwrap();
        let track = outcome.objects[0];
        assert_eq!(now.objects[track as usize].net, Some(third.0 as u32));
        let violations = now.check_rules();
        assert!(
            violations
                .iter()
                .any(|v| v.rule == rule && v.objects.contains(&pad) && v.objects.contains(&track)),
            "missing {rule}"
        );
        editor.undo().unwrap();
    }
}
