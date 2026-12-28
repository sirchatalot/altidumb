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
