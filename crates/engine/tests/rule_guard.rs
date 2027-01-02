//! Guards against changes to the rule check that nobody meant. See "Changing the rule check" in docs/TESTING.md.
//!
//! A missed violation ends in a board that doesn't work, so these tests are broad rather than deep: every pair of copper
//! objects, every kind of rule, and every sample.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use Value::{Choice, Length, Text};
use common::rules::{depends_on_the_computer, place, rule, violations, with_nets};
use engine::{Editor, ItemKind, Value};

/// Copper that can be next to other copper.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Track,
    Arc,
    Via,
    HolePad,
    FlatPad,
    Fill,
    Region,
}
use Shape::{Arc, Fill, FlatPad, HolePad, Region, Track, Via};

const SHAPES: [Shape; 7] = [Track, Arc, Via, HolePad, FlatPad, Fill, Region];

impl Shape {
    /// Whether it is on all layers.
    fn goes_through(self) -> bool {
        matches!(self, Via | HolePad)
    }

    /// Puts one on a board, 40 mil wide, with its left edge at `x`.
    fn place(self, board: &mut Editor, x: f64, net: &str, layer: i32) {
        let (left, middle, right) = (x, x + 20.0, x + 40.0);
        let (low, high) = (480.0, 520.0);
        let square = [[left, low], [right, low], [right, high], [left, high]];
        let net = ("Net", Text(net.into()));
        let on = ("Layer", Choice(layer));
        let round = [
            ("Shape", Choice(1)),
            ("SizeX", Length(40.0)),
            ("SizeY", Length(40.0)),
        ];
        let [shape, across, up] = round;
        match self {
            Track => place(
                board,
                ItemKind::Track,
                &[[middle, low], [middle, high]],
                &[net, on, ("Width", Length(40.0))],
            ),
            // A whole circle that is 10 mil wide.
            Arc => place(
                board,
                ItemKind::FullCircle,
                &[[middle, 500.0], [middle + 15.0, 500.0]],
                &[net, on, ("Width", Length(10.0))],
            ),
            Via => place(
                board,
                ItemKind::Via,
                &[[middle, 500.0]],
                &[net, ("Diameter", Length(40.0)), ("HoleSize", Length(20.0))],
            ),
            HolePad => place(
                board,
                ItemKind::Pad,
                &[[middle, 500.0]],
                &[
                    net,
                    ("Layer", Choice(74)),
                    shape,
                    across,
                    up,
                    ("HoleSize", Length(20.0)),
                    ("Plated", Value::Flag(true)),
                ],
            ),
            FlatPad => place(
                board,
                ItemKind::Pad,
                &[[middle, 500.0]],
                &[net, on, shape, across, up],
            ),
            Fill => place(
                board,
                ItemKind::Fill,
                &[[left, low], [right, high]],
                &[net, on],
            ),
            Region => place(board, ItemKind::Region, &square, &[net, on]),
        }
    }
}

/// A board with nets and nothing else. It is made once, because that is slow.
fn board() -> Editor {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = BYTES.get_or_init(|| {
        let mut board = with_nets();
        rule(&mut board, "Clearance", &[("GAP", 10.0)]);
        board.to_bytes().unwrap()
    });
    let file = "Guard.PcbDoc".as_ref();
    Editor::open(file, bytes.clone()).unwrap().unwrap()
}

/// How many violations of a rule two objects have that are `gap` apart.
fn between([a, b]: [Shape; 2], gap: f64, nets: [&str; 2], layers: [i32; 2], kind: &str) -> usize {
    let mut board = board();
    a.place(&mut board, 500.0, nets[0], layers[0]);
    b.place(&mut board, 540.0 + gap, nets[1], layers[1]);
    assert!(board.pages()[0].copper().len() >= 2, "{a:?} and {b:?}");
    violations(&board, kind).len()
}

fn keeps_its_clearance(pair: [Shape; 2]) -> Result<(), String> {
    let other = ["GND", "+3.3"];
    let meets = usize::from(pair.iter().any(|s| s.goes_through()));
    for (what, gap, nets, layers, kind, wanted) in [
        ("too close", 9.9, other, [1, 1], "Clearance", 1),
        ("far enough", 10.1, other, [1, 1], "Clearance", 0),
        ("on one net", 9.9, ["GND"; 2], [1, 1], "Clearance", 0),
        ("touching", -5.0, other, [1, 1], "ShortCircuit", 1),
        ("on both faces", 9.9, other, [1, 32], "Clearance", meets),
    ] {
        let found = between(pair, gap, nets, layers, kind);
        if found != wanted {
            return Err(format!("{pair:?} {what}: {found} instead of {wanted}"));
        }
    }
    Ok(())
}

/// Polygons aren't here, because they keep away from the rest by themselves: see `pour.rs`.
#[test]
fn every_pair_of_copper_keeps_its_clearance() {
    let pairs = SHAPES.iter().flat_map(|a| SHAPES.map(|b| [*a, b]));
    let pairs: Vec<_> = pairs.collect();
    assert_eq!(pairs.len(), 49);
    let next = AtomicUsize::new(0);
    let wrong = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(pair) = pairs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = keeps_its_clearance(*pair) {
                        wrong.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What makes a rule find something, and what doesn't.
enum Case {
    /// Limits for all objects of a sample: nothing is wrong with the first, and something is with the second.
    Limits(&'static str, Fields, Fields),
    /// The same with objects that are put on an empty board. The flag says whether something should be wrong.
    Made(fn(&mut Editor, bool)),
}
type Fields = &'static [(&'static str, f64)];

const FAR: f64 = 100_000.0;
const USB: &str = "USB2CAN.PcbDoc";

/// One for each kind of rule that is checked. If this lacks one that you added, add it here, with exact limits where
/// that is possible, and write a test about its details as well.
const CASES: [(&str, Case); 19] = [
    (
        "Clearance",
        Case::Limits(USB, &[("GAP", 0.0)], &[("GAP", 30.0)]),
    ),
    (
        "ShortCircuit",
        Case::Made(|board, is_wrong| {
            Track.place(board, 500.0, "GND", 1);
            Track.place(board, if is_wrong { 535.0 } else { 545.0 }, "+3.3", 1);
        }),
    ),
    (
        "UnRoutedNet",
        Case::Made(|board, is_wrong| {
            FlatPad.place(board, 500.0, "GND", 1);
            FlatPad.place(board, if is_wrong { 545.0 } else { 535.0 }, "GND", 1);
        }),
    ),
    (
        "Width",
        Case::Limits(
            USB,
            &[("MINLIMIT", 0.0), ("MAXLIMIT", FAR)],
            &[("MINLIMIT", 50.0), ("MAXLIMIT", FAR)],
        ),
    ),
    (
        "HoleSize",
        Case::Limits(
            USB,
            &[("MINLIMIT", 0.0), ("MAXLIMIT", FAR)],
            &[("MINLIMIT", 0.0), ("MAXLIMIT", 20.0)],
        ),
    ),
    (
        "RoutingVias",
        Case::Limits(
            USB,
            &[
                ("MINWIDTH", 0.0),
                ("MAXWIDTH", FAR),
                ("MINHOLEWIDTH", 0.0),
                ("MAXHOLEWIDTH", FAR),
            ],
            &[
                ("MINWIDTH", 0.0),
                ("MAXWIDTH", FAR),
                ("MINHOLEWIDTH", 0.0),
                ("MAXHOLEWIDTH", 1.0),
            ],
        ),
    ),
    (
        "MinimumAnnularRing",
        Case::Limits(USB, &[("MINIMUMRING", 0.0)], &[("MINIMUMRING", 50.0)]),
    ),
    (
        "HoleToHoleClearance",
        Case::Limits(USB, &[("GAP", 0.0)], &[("GAP", 100.0)]),
    ),
    (
        "NetAntennae",
        Case::Made(|board, is_wrong| {
            FlatPad.place(board, 500.0, "GND", 1);
            let to = if is_wrong {
                [700.0, 500.0]
            } else {
                [525.0, 500.0]
            };
            let fields = [
                ("Net", Text("GND".into())),
                ("Layer", Choice(1)),
                ("Width", Length(10.0)),
            ];
            place(board, ItemKind::Track, &[[520.0, 500.0], to], &fields);
        }),
    ),
    (
        "MinimumSolderMaskSliver",
        Case::Limits(
            USB,
            &[("MINSOLDERMASKWIDTH", 0.0)],
            &[("MINSOLDERMASKWIDTH", 30.0)],
        ),
    ),
    (
        "SilkToSolderMaskClearance",
        Case::Limits(
            USB,
            &[("MINSILKSCREENTOMASKGAP", 0.0)],
            &[("MINSILKSCREENTOMASKGAP", 30.0)],
        ),
    ),
    (
        "SilkToSilkClearance",
        Case::Limits(
            USB,
            &[("SILKTOSILKCLEARANCE", 0.0)],
            &[("SILKTOSILKCLEARANCE", 30.0)],
        ),
    ),
    (
        "ComponentClearance",
        Case::Limits(USB, &[("GAP", 0.0)], &[("GAP", 100.0)]),
    ),
    // This is about widths. `uncoupled.rs` has the length without a partner, and the Clearance rule covers the gap.
    (
        "DiffPairsRouting",
        Case::Made(|board, is_wrong| {
            let fields = [
                ("Net", Text("USB3D_P".into())),
                ("Layer", Choice(1)),
                ("Width", Length(if is_wrong { 100.0 } else { 10.0 })),
            ];
            let line = [[500.0, 500.0], [700.0, 500.0]];
            place(board, ItemKind::Track, &line, &fields);
        }),
    ),
    (
        "MatchedLengths",
        Case::Limits(USB, &[("TOLERANCE", FAR)], &[("TOLERANCE", 0.01)]),
    ),
    (
        "BoardOutlineClearance",
        Case::Limits(USB, &[("GAP", 0.0)], &[("GAP", 100.0)]),
    ),
    (
        "Height",
        Case::Limits(
            USB,
            &[("MINHEIGHT", 0.0), ("MAXHEIGHT", FAR)],
            &[("MINHEIGHT", 0.0), ("MAXHEIGHT", 10.0)],
        ),
    ),
    (
        "Length",
        Case::Limits(
            USB,
            &[("MINLIMIT", 0.0), ("MAXLIMIT", FAR)],
            &[("MINLIMIT", 0.0), ("MAXLIMIT", 300.0)],
        ),
    ),
    (
        "UnpouredPolygon",
        Case::Made(|board, is_wrong| {
            // Too small for its neck, so nothing is poured.
            let high = if is_wrong { 501.0 } else { 600.0 };
            let area = [[500.0, 500.0], [600.0, 500.0], [600.0, high]];
            place(board, ItemKind::PolygonPour, &area, &[("Layer", Choice(1))]);
        }),
    ),
];

#[test]
fn every_kind_of_rule_finds_what_is_wrong_and_nothing_else() {
    let checked = engine::rule_kinds().into_iter().filter(|k| k.is_checked);
    let checked: BTreeSet<_> = checked.map(|k| k.name).collect();
    let cases: BTreeSet<_> = CASES.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(checked, cases, "each kind that is checked needs a case");
    let mut wrong = Vec::new();
    for (kind, case) in &CASES {
        let count = |is_wrong: bool| match case {
            Case::Limits(file, good, bad) => {
                let files = common::files_in("", "PcbDoc");
                let path = files.iter().find(|p| p.ends_with(file)).unwrap();
                let (_, mut board) = common::open(path);
                rule(&mut board, kind, if is_wrong { bad } else { good });
                violations(&board, kind).len()
            }
            Case::Made(make) => {
                let mut board = board();
                if !board.rules().unwrap().iter().any(|r| r.kind == *kind) {
                    rule(&mut board, kind, &[]);
                }
                make(&mut board, is_wrong);
                violations(&board, kind).len()
            }
        };
        let (good, bad) = (count(false), count(true));
        if good > 0 || bad == 0 {
            wrong.push(format!(
                "{kind}: {good} found with nothing wrong, and {bad} with something"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// How many violations of each kind the samples have, as `tests/rule_counts.txt` says. That they are right is for the
/// other tests to say: this one only shows that something has changed. Letters from fonts of the computer aren't
/// counted, because each computer has others.
#[test]
fn samples_have_as_many_violations_as_before() {
    let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rule_counts.txt");
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let corpus = corpus.canonicalize().unwrap();
    let found = Mutex::new(BTreeMap::new());
    let files = common::libraries("PcbDoc");
    common::check_all(&files, |path| {
        let (_, board) = common::open_as_it_is(path);
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let name = path.strip_prefix(&corpus).map_err(|e| e.to_string())?;
        let name = name.to_string_lossy().replace('\\', "/");
        let mut counts = BTreeMap::new();
        let page = &board.pages()[0];
        let mut found_here = page.check_rules();
        found_here.retain(|violation| !depends_on_the_computer(page, violation));
        for violation in found_here {
            *counts.entry(violation.rule).or_insert(0) += 1;
        }
        found.lock().unwrap().insert(name, counts);
        Ok(())
    });
    let mut now = String::new();
    for (name, counts) in found.into_inner().unwrap() {
        // Files without any are there, too, or nobody would see that one got its first.
        writeln!(now, "{name}: {} kinds", counts.len()).unwrap();
        for (kind, count) in counts {
            writeln!(now, "{name}: {kind} {count}").unwrap();
        }
    }
    if std::env::var_os("RULE_COUNTS").is_some_and(|v| v == "write") {
        std::fs::write(&list, now).unwrap();
        return;
    }
    let before = std::fs::read_to_string(&list).unwrap().replace('\r', "");
    // With `ALL_SAMPLES` there are more boards than the list has.
    if std::env::var_os("ALL_SAMPLES").is_some() {
        return;
    }
    let (was, is): (Vec<_>, Vec<_>) = (before.lines().collect(), now.lines().collect());
    let gone = was.iter().filter(|l| !is.contains(l));
    let new = is.iter().filter(|l| !was.contains(l));
    assert!(
        was == is,
        "The rule check finds something else in the samples. Before:\n{}\nNow:\n{}\n\
        If you didn't mean that, it is a regression. If you did, look at each difference in the window, and then follow \
        \"Changing the rule check\" in docs/TESTING.md.",
        gone.copied().collect::<Vec<_>>().join("\n"),
        new.copied().collect::<Vec<_>>().join("\n"),
    );
}
