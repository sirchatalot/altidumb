//! Compares the rule check with the violations that Altium stored in the samples.

mod common;

use std::collections::{BTreeMap, BTreeSet};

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
        "Fill" => 6,
        "Region" | "PolyRegion" => 11,
        _ => return None,
    };
    Some(kind << 24 | at.trim().parse::<u32>().ok()?)
}

fn stored(package: &Package, storage: &str) -> BTreeSet<Pair> {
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
    pairs.collect()
}

#[test]
fn violations_are_those_that_altium_found() {
    let kinds = [
        ("Clearance Constraint", "TClearanceViolation"),
        ("Short-Circuit Constraint", "TShortCircuitViolation"),
        ("Hole To Hole Clearance Constraint", "THoleToHoleViolation"),
        ("Hole Size Constraint", "TMaxMinPadSlotWidthViolation"),
        ("Minimum Annular Ring", "TMinimumAnnularRingViolation"),
        ("Net Antennae", "TNetAntennaeViolation"),
    ];
    let mut count = 0;
    for path in common::libraries("PcbDoc") {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let document = Document::open(&path).unwrap();
        let page = &document.pages[0];
        let found = page.check_rules();
        let mut ours: BTreeMap<&str, BTreeMap<Pair, &str>> = BTreeMap::new();
        for violation in &found {
            let kind = violation.text.split(':').next().unwrap();
            let of = |i: usize| {
                let object = violation.objects.get(i).and_then(|o| page.object(*o));
                object.and_then(|o| o.record).unwrap_or(0)
            };
            let (a, b) = (of(0), of(1));
            ours.entry(kind)
                .or_default()
                .insert((a.max(b), a.min(b)), &violation.text);
        }
        for (kind, storage) in kinds {
            let theirs = stored(&package, storage);
            let mut own = ours.remove(kind).unwrap_or_default();
            if theirs.is_empty() {
                continue; // It may not have been checked.
            }
            if kind == "Clearance Constraint" {
                // What touches is only reported as a short here.
                let shorts = stored(&package, "TShortCircuitViolation");
                own.extend(theirs.intersection(&shorts).map(|p| (*p, "")));
            }
            let own: BTreeSet<_> = own.into_keys().collect();
            assert_eq!(own, theirs, "{kind} on {}", path.display());
            count += theirs.len();
        }
    }
    assert!(count > 300, "{count}");
}

/// Where Altium drew its markers.
#[test]
fn marks_are_where_altium_has_them() {
    let mut count = 0;
    for path in common::libraries("PcbDoc") {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let found = Document::open(&path).unwrap().pages[0].check_rules();
        let kinds = [
            ("Clearance", "TClearanceViolation"),
            ("HoleToHoleClearance", "THoleToHoleViolation"),
        ];
        for (kind, storage) in kinds {
            for theirs in places(&package, storage) {
                let mut marks = found
                    .iter()
                    .filter(|v| v.rule == kind)
                    .filter_map(|v| v.mark);
                let is_there = marks.any(|m| away(m, theirs) < 0.5);
                // What overlaps has many places to choose from.
                let overlaps = gap(theirs[0], theirs[1]) == 0.0;
                assert!(
                    is_there || overlaps,
                    "{kind} {theirs:?} on {}",
                    path.display()
                );
                count += usize::from(is_there);
            }
        }
    }
    assert!(count > 270, "{count}");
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
