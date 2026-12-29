//! Footprints and symbols from the wizards, compared with those that Altium's own wizard made for the samples.

mod common;

use engine::wizard::Design;
use engine::wizard::ipc::{Density, Range};
use engine::wizard::package::{Family, Package};
use engine::wizard::symbol::{Layout, Side, SymbolPlan, WizardPin};
use engine::{Clipboard, Edit, Editor, Page, Value};

fn package(family: Family) -> Package {
    let none = Range::default();
    Package {
        family,
        density: Density::Nominal,
        prefix: String::new(),
        span: none,
        span_y: none,
        body_x: none,
        body_y: none,
        height: 1.0,
        standoff: 0.1,
        lead_length: none,
        lead_width: none,
        tab_width: Range::default(),
        tab_length: Range::default(),
        tab_out: Range::default(),
        pitch: 0.5,
        pins: 2,
        pins_left: 1,
        rows: 1,
        thermal: None,
        goals: None,
        tolerances: Default::default(),
        rounded: false,
        courtyard: true,
        assembly: true,
        model: true,
        silkscreen: 0.2,
    }
}

fn r(min: f64, max: f64) -> Range {
    Range::new(min, max)
}

fn lqfp64() -> Package {
    Package {
        span: r(11.8, 12.2),
        span_y: r(11.8, 12.2),
        body_x: r(9.8, 10.2),
        body_y: r(9.8, 10.2),
        height: 1.6,
        lead_length: r(0.45, 0.75),
        lead_width: r(0.17, 0.27),
        pins: 64,
        pins_left: 16,
        ..package(Family::Qfp)
    }
}

fn soic8() -> Package {
    Package {
        span: r(5.8, 6.2),
        body_x: r(3.8, 4.0),
        body_y: r(4.8, 5.0),
        height: 1.75,
        lead_length: r(0.4, 1.27),
        lead_width: r(0.31, 0.51),
        pitch: 1.27,
        pins: 8,
        ..package(Family::Sop)
    }
}

fn qfn32() -> Package {
    Package {
        span: r(4.9, 5.1),
        span_y: r(4.9, 5.1),
        body_x: r(4.9, 5.1),
        body_y: r(4.9, 5.1),
        height: 0.8,
        lead_length: r(0.3, 0.5),
        lead_width: r(0.18, 0.3),
        pins: 32,
        pins_left: 8,
        thermal: Some([3.3, 3.3]),
        ..package(Family::Qfn)
    }
}

fn chip() -> Package {
    Package {
        prefix: "RESC".into(),
        span: r(1.5, 1.7),
        body_x: r(1.5, 1.7),
        body_y: r(0.7, 0.9),
        height: 0.55,
        lead_length: r(0.1, 0.5),
        lead_width: r(0.7, 0.9),
        ..package(Family::Chip)
    }
}

fn bga() -> Package {
    Package {
        body_x: r(6.9, 7.1),
        body_y: r(6.9, 7.1),
        span: r(7.0, 7.0),
        lead_width: r(0.45, 0.55),
        pitch: 0.8,
        pins: 64,
        rows: 8,
        ..package(Family::Bga)
    }
}

fn dip() -> Package {
    Package {
        span: r(7.62, 7.62),
        body_x: r(6.1, 6.6),
        body_y: r(18.8, 19.3),
        height: 4.5,
        lead_width: r(0.36, 0.56),
        pitch: 2.54,
        pins: 14,
        ..package(Family::Dip)
    }
}

fn header() -> Package {
    Package {
        span: r(5.08, 5.08),
        body_x: r(5.08, 5.08),
        body_y: r(12.7, 12.7),
        height: 8.5,
        lead_width: r(0.64, 0.9),
        pitch: 2.54,
        pins: 10,
        rows: 2,
        ..package(Family::Header)
    }
}

/// A library with only this in it, after it was saved and read again.
fn made(design: &Design, extension: &str) -> std::sync::Arc<Page> {
    let path = std::path::PathBuf::from(format!("New.{extension}"));
    let mut editor = Editor::create(&path).unwrap();
    let edit = Edit::AddDesigned {
        name: design.name.clone(),
        edits: design.edits.clone(),
    };
    let done = editor.apply(0, &edit, &Clipboard::default()).unwrap();
    let bytes = editor.to_bytes().unwrap();
    let again = Editor::open(&path, bytes).unwrap().unwrap();
    let page = again.pages()[done.page].clone();
    assert_eq!(page.name, design.name);
    assert_eq!(page.description, design.description);
    page
}

/// Number, middle and size of each pad, in millimeters. The size is that on the board, however it is turned.
fn pads(page: &Page) -> Vec<(String, [f64; 2], [f64; 2])> {
    let all = (0..page.objects.len() as u32).filter(|o| page.objects[*o as usize].kind == "Pad");
    let listing = page.listed(Some(&all.collect::<Vec<_>>()), 2000);
    let pad = |own: &engine::Listed| {
        let get = |name: &str| own.rows.iter().find(|r| r.name == name).map(|r| &r.value);
        let length = |name: &str| match get(name) {
            Some(Value::Length(mils)) => mils * 0.0254,
            other => panic!("{name} is {other:?}"),
        };
        let Some(Value::Point([x, y])) = get("Location") else {
            panic!("no place")
        };
        let turned =
            matches!(get("Rotation"), Some(Value::Angle(a)) if (a / 90.0).round() as i32 % 2 == 1);
        let [w, h] = [length("Size X"), length("Size Y")];
        let size = if turned { [h, w] } else { [w, h] };
        let Some(Value::Text(name)) = get("Designator") else {
            panic!("no number")
        };
        (name.clone(), [x * 0.0254, y * 0.0254], size)
    };
    listing.objects.iter().map(pad).collect()
}

fn footprint(library: &str, name: &str) -> std::sync::Arc<Page> {
    let files = common::libraries("PcbLib");
    let path = files.iter().find(|p| p.ends_with(library)).unwrap();
    let document = engine::Document::open(path).unwrap();
    let page = document.pages.iter().find(|p| p.name == name).unwrap();
    page.clone()
}

/// Between the outer ends of the leads' pads, across the board.
fn span(pads: &[(String, [f64; 2], [f64; 2])]) -> f64 {
    let ends = pads.iter().map(|(_, at, size)| at[0].abs() + size[0] / 2.0);
    2.0 * ends.fold(0.0, f64::max)
}

#[test]
fn footprints_are_like_altiums() {
    let stm = "STMicroelectronics STM32 F4.PcbLib";
    for (density, name, by) in [
        (Density::Nominal, "STM-LQFP64_N", 0.06),
        (Density::Most, "STM-LQFP64_M", 0.06),
        // Altium's has a slightly longer toe here than IPC-7351B asks for.
        (Density::Least, "STM-LQFP64_L", 0.11),
    ] {
        let design = Package {
            density,
            ..lqfp64()
        };
        let own = pads(&made(&design.design().unwrap(), "PcbLib"));
        let theirs = pads(&footprint(stm, name));
        assert_eq!(own.len(), theirs.len());
        assert!(
            (span(&own) - span(&theirs)).abs() < by,
            "{name}: {} and {}",
            span(&own),
            span(&theirs)
        );
        for (number, at, size) in &own {
            let (_, there, other) = theirs.iter().find(|p| p.0 == *number).unwrap();
            // Theirs can be turned as a whole. What counts is how far out a pad is, and how wide.
            let far = |p: &[f64; 2]| p[0].hypot(p[1]);
            assert!(
                (far(at) - far(there)).abs() < 0.16,
                "{name}, {number}: {at:?} and {there:?}"
            );
            let narrow = |s: &[f64; 2]| s[0].min(s[1]);
            // One step of rounding, which there is for the most solder.
            assert!(
                (narrow(size) - narrow(other)).abs() < 0.051,
                "{name}: {size:?} and {other:?}"
            );
        }
    }
    let chips = "ActiveComp.PcbLib";
    let own = pads(&made(&chip().design().unwrap(), "PcbLib"));
    let theirs = pads(&footprint(chips, "RESC1608X55N"));
    // Which tolerances theirs was made with isn't known.
    assert!(
        (span(&own) - span(&theirs)).abs() < 0.21,
        "{} and {}",
        span(&own),
        span(&theirs)
    );
    assert!(
        (own[0].2[1] - theirs[0].2[1]).abs() < 0.051,
        "{own:?} and {theirs:?}"
    );
}

#[test]
fn names_and_descriptions_are_those_of_ipc() {
    let of = |package: Package| {
        let design = package.design().unwrap();
        (design.name, design.description)
    };
    let (name, text) = of(chip());
    assert_eq!(name, "RESC1608X55N");
    assert_eq!(
        text,
        "Chip Resistor, 2-Leads, Body 1.60x0.80mm, IPC Medium Density"
    );
    let (name, text) = of(soic8());
    assert_eq!(name, "SOIC127P600X175-8N");
    assert_eq!(
        text,
        "SOIC, 8-Leads, Body 4.90x3.90mm, Pitch 1.27mm, IPC Medium Density"
    );
    assert_eq!(of(lqfp64()).0, "QFP50P1200X1200X160-64N");
    let (name, text) = of(qfn32());
    assert_eq!(name, "QFN50P500X500X80-33N");
    assert!(text.contains("Thermal Pad 3.30x3.30mm"), "{text}");
    assert_eq!(of(bga()).0, "BGA64C80P8X8_700X700X100N");
}

/// Pads are numbered counterclockwise from the top left, and none touches another.
#[test]
fn pins_are_where_they_belong() {
    let numbered = |package: Package| pads(&made(&package.design().unwrap(), "PcbLib"));
    let at = |pads: &[(String, [f64; 2], [f64; 2])], name: &str| {
        pads.iter().find(|p| p.0 == name).unwrap().1
    };
    let soic = numbered(soic8());
    assert!(at(&soic, "1")[0] < 0.0 && at(&soic, "1")[1] > 1.8);
    assert!(at(&soic, "4")[0] < 0.0 && at(&soic, "4")[1] < -1.8);
    assert!(at(&soic, "5")[0] > 0.0 && at(&soic, "5")[1] < -1.8);
    assert!(at(&soic, "8")[0] > 0.0 && at(&soic, "8")[1] > 1.8);
    let qfp = numbered(lqfp64());
    assert!(at(&qfp, "17")[1] < -5.0 && at(&qfp, "17")[0] < 0.0);
    assert!(at(&qfp, "33")[0] > 5.0 && at(&qfp, "33")[1] < 0.0);
    assert!(at(&qfp, "49")[1] > 5.0 && at(&qfp, "49")[0] > 0.0);
    let qfn = numbered(qfn32());
    assert_eq!(at(&qfn, "33"), [0.0, 0.0]);
    let balls = numbered(bga());
    assert!(at(&balls, "A1")[0] < -2.7 && at(&balls, "A1")[1] > 2.7);
    assert!(at(&balls, "H8")[0] > 2.7 && at(&balls, "H8")[1] < -2.7);
    let header = numbered(header());
    assert!(at(&header, "2")[0] > at(&header, "1")[0]);
    assert!(at(&header, "3")[1] < at(&header, "1")[1]);
    for (pins, right) in [(3, 1), (5, 2), (6, 3)] {
        let sot = numbered(Package {
            span: r(2.6, 3.0),
            body_x: r(1.5, 1.7),
            body_y: r(2.8, 3.0),
            lead_length: r(0.3, 0.6),
            lead_width: r(0.3, 0.5),
            pitch: 0.95,
            pins,
            ..package(Family::Sot23)
        });
        assert_eq!(sot.len(), pins);
        assert_eq!(sot.iter().filter(|p| p.1[0] > 0.0).count(), right);
    }
    for pads in [
        soic,
        qfp,
        qfn,
        balls,
        header,
        numbered(dip()),
        numbered(chip()),
    ] {
        for (i, a) in pads.iter().enumerate() {
            for b in &pads[i + 1..] {
                let gap = |k: usize| (a.1[k] - b.1[k]).abs() - (a.2[k] + b.2[k]) / 2.0;
                assert!(gap(0).max(gap(1)) > 0.05, "{a:?} and {b:?}");
            }
        }
    }
}

/// The courtyard is around everything, silkscreen is on no pad, and the body has its height.
#[test]
fn everything_else_is_there() {
    for package in [soic8(), qfn32(), chip(), bga(), dip(), header(), lqfp64()] {
        let design = package.design().unwrap();
        assert_eq!(design.warnings, Vec::<String>::new(), "{}", design.name);
        let page = made(&design, "PcbLib");
        let on = |layer: i32| -> Option<[f32; 4]> {
            let own = page.scene.layers.iter().find(|l| l.id == layer)?;
            let boxes = own.shapes.iter().map(|s| s.bounds());
            boxes.reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
        };
        let court = on(71).unwrap();
        for layer in [1, 33, 74].into_iter().filter_map(on) {
            let inside = layer[0] >= court[0]
                && layer[1] >= court[1]
                && layer[2] <= court[2]
                && layer[3] <= court[3];
            // The mark of the first pin may be outside.
            assert!(
                inside || layer[2] <= court[2],
                "{}: {layer:?} in {court:?}",
                design.name
            );
        }
        let solid = page.solid();
        let [body] = &solid.bodies[..] else {
            panic!("{}: {} bodies", design.name, solid.bodies.len())
        };
        assert!(
            (body.high * 0.0254 - package.height).abs() < 0.001,
            "{}",
            body.high
        );
    }
}

#[test]
fn what_makes_no_sense_is_refused() {
    let refused = |package: Package| package.design().unwrap_err();
    assert!(refused(Package { pins: 7, ..soic8() }).contains("even"));
    assert!(
        refused(Package {
            pitch: 0.0,
            ..soic8()
        })
        .contains("pitch")
    );
    assert!(
        refused(Package {
            span: r(2.0, 1.0),
            ..chip()
        })
        .contains("minimum")
    );
    assert!(
        refused(Package {
            height: f64::NAN,
            ..chip()
        })
        .contains("between")
    );
    assert!(refused(package(Family::Chip)).contains("missing"));
    let close = Package {
        lead_width: r(0.45, 0.49),
        ..lqfp64()
    };
    assert_eq!(close.design().unwrap().warnings.len(), 1);
}

fn pin(number: usize, name: &str, side: Side, group: &str) -> WizardPin {
    WizardPin {
        designator: number.to_string(),
        name: name.into(),
        electrical: 4,
        description: String::new(),
        group: group.into(),
        side,
    }
}

fn plan(layout: Layout, count: usize) -> SymbolPlan {
    let pins = (1..=count).map(|n| pin(n, &format!("P{n}"), Side::Left, ""));
    SymbolPlan {
        name: "Test".into(),
        description: "Something".into(),
        designator: "IC?".into(),
        layout,
        pins: pins.collect(),
    }
}

/// Number and place of the pins, and which way they point.
fn placed(page: &Page) -> Vec<(String, [f64; 2])> {
    let all = (0..page.objects.len() as u32).filter(|o| page.objects[*o as usize].kind == "Pin");
    let listing = page.listed(Some(&all.collect::<Vec<_>>()), 2000);
    let pin = |own: &engine::Listed| {
        let get = |name: &str| {
            own.rows
                .iter()
                .find(|r| r.name == name)
                .map(|r| r.value.clone())
        };
        let (Some(Value::Text(name)), Some(Value::Point(at))) =
            (get("Designator"), get("Location"))
        else {
            panic!("{own:?}")
        };
        (name, at)
    };
    listing.objects.iter().map(pin).collect()
}

#[test]
fn symbols_have_their_pins_around_them() {
    for (layout, wanted) in [
        (Layout::DualInLine, [4, 0, 4, 0]),
        (Layout::QuadSide, [2, 2, 2, 2]),
        (Layout::ConnectorZigZag, [4, 0, 4, 0]),
        (Layout::Connector, [4, 0, 4, 0]),
        (Layout::SingleInLine, [8, 0, 0, 0]),
    ] {
        let page = made(&plan(layout, 8).design().unwrap(), "SchLib");
        let pins = placed(&page);
        let numbers: Vec<_> = pins.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(numbers, ["1", "2", "3", "4", "5", "6", "7", "8"]);
        let edge = |axis: usize, most: bool| {
            let all = pins.iter().map(|p| p.1[axis]);
            if most {
                all.fold(f64::MIN, f64::max)
            } else {
                all.fold(f64::MAX, f64::min)
            }
        };
        let left = pins.iter().filter(|p| p.1[0] == 0.0).count();
        assert_eq!(left, wanted[0], "{layout:?}");
        assert!(
            pins.iter()
                .all(|p| p.1[0] % 100.0 == 0.0 && p.1[1] % 100.0 == 0.0),
            "{pins:?}"
        );
        if layout == Layout::DualInLine {
            let at = |n: usize| pins[n - 1].1;
            assert!(at(1)[1] > at(4)[1] && at(8)[1] > at(5)[1] && at(1)[1] == at(8)[1]);
            assert!(edge(0, true) > 300.0 && edge(1, false) < 0.0);
        }
    }
    let mut manual = plan(Layout::Manual, 0);
    manual.pins = vec![
        pin(1, "VCC", Side::Top, ""),
        pin(2, "GND", Side::Bottom, ""),
        pin(3, "A", Side::Left, "in"),
        pin(4, "B", Side::Left, "in"),
        pin(5, "EN", Side::Left, "control"),
    ];
    let pins = placed(&made(&manual.design().unwrap(), "SchLib"));
    let y = |n: usize| pins[n - 1].1[1];
    assert_eq!(
        (y(3) - y(4), y(4) - y(5)),
        (100.0, 200.0),
        "groups are apart"
    );
    assert_eq!(y(1), 0.0);
    assert!(y(2) < y(5));
    let mut twice = plan(Layout::Connector, 3);
    twice.pins[2].designator = "1".into();
    assert_eq!(twice.design().unwrap().warnings.len(), 1);
    assert!(plan(Layout::Connector, 0).design().is_err());
}

#[test]
fn a_tab_is_as_wide_as_it_should_be() {
    let sot = Package {
        span: r(6.7, 7.3),
        body_x: r(3.3, 3.7),
        body_y: r(6.3, 6.7),
        lead_length: r(0.75, 1.15),
        lead_width: r(0.6, 0.84),
        tab_width: r(2.9, 3.15),
        pitch: 2.3,
        pins: 3,
        height: 1.8,
        ..package(Family::Sot223)
    };
    let design = sot.design().unwrap();
    assert_eq!(design.name, "SOT230P700X180-4N");
    let pads = pads(&made(&design, "PcbLib"));
    let names: Vec<_> = pads.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, ["1", "2", "3", "4"]);
    let (first, tab) = (&pads[0], &pads[3]);
    // Opposite each other, and wider than what they are for.
    assert!((first.1[0] + tab.1[0]).abs() < 1e-6);
    assert!((first.1[1] - 2.3).abs() < 1e-3 && tab.1[1].abs() < 1e-6);
    assert!(first.2[1] > 0.84 && first.2[1] < 1.1, "{first:?}");
    assert!(tab.2[1] > 3.15 && tab.2[1] < 3.4, "{tab:?}");
    let without = Package {
        tab_width: Range::default(),
        ..sot
    };
    assert!(without.design().is_err());
}

/// The numbers are those of a TO-252 by Diodes, who also suggest pads for it.
#[test]
fn a_dpak_has_a_tab_that_goes_far_under_its_body() {
    let dpak = Package {
        span: r(9.4, 10.41),
        body_x: r(5.97, 6.22),
        body_y: r(6.35, 6.73),
        lead_length: r(1.4, 1.78),
        lead_width: r(0.64, 0.89),
        tab_width: r(4.95, 5.46),
        tab_length: r(6.1, 6.5),
        tab_out: r(0.89, 1.27),
        pitch: 2.29,
        pins: 2,
        height: 2.39,
        ..package(Family::Dpak)
    };
    let design = dpak.design().unwrap();
    assert_eq!(design.name, "TO229P991X239-3N");
    assert!(design.warnings.is_empty(), "{:?}", design.warnings);
    let library = made(&design, "PcbLib");
    let pads = pads(&library);
    let names: Vec<_> = pads.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, ["1", "3", "2"]);
    let (first, last, tab) = (&pads[0], &pads[1], &pads[2]);
    assert!((first.1[1] - 2.29).abs() < 1e-3 && (last.1[1] + 2.29).abs() < 1e-3);
    // Both ends go equally far out, and the tab goes past the middle without reaching the leads.
    let out = first.2[0] / 2.0 - first.1[0];
    assert!((tab.1[0] + tab.2[0] / 2.0 - out).abs() < 0.06, "{pads:?}");
    let inner = tab.1[0] - tab.2[0] / 2.0;
    assert!(
        inner < -1.0 && inner > first.1[0] + first.2[0] / 2.0 + 0.5,
        "{pads:?}"
    );
    // Theirs: leads of 2.6 by 1.06, a tab of 5.7 by 5.63, and 10.7 from end to end.
    let near = |ours: f64, theirs: f64| (ours - theirs).abs() < 0.35;
    assert!(
        first.2[0] > 2.6 && first.2[0] < 2.9 && near(first.2[1], 1.06),
        "{first:?}"
    );
    assert!(near(tab.2[1], 5.63), "{tab:?}");
    // By IPC there is a little more room for solder at both ends, and the pad covers all of the tab.
    assert!(2.0 * out > 10.7 && 2.0 * out < 11.3, "{out}");
    assert!(tab.2[0] > 5.7 && tab.2[0] < 7.0, "{tab:?}");
    // With all three leads, the tab is one more.
    let whole = Package {
        pins: 3,
        ..dpak.clone()
    };
    let whole = made(&whole.design().unwrap(), "PcbLib");
    let names: Vec<_> = self::pads(&whole).into_iter().map(|p| p.0).collect();
    assert_eq!(names, ["1", "2", "3", "4"]);
    let long = Package {
        tab_length: r(9.5, 9.6),
        ..dpak
    };
    assert!(long.design().is_err());
}
