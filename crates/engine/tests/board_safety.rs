//! Manufacturing and electrical regressions for boards that passed the rule check (#63).

mod common;

use Value::{Choice, Flag, Length, Text};
use engine::{Clipboard, DesignRule, Edit, Editor, ItemKind, NewItem, Value, Violation};

fn rule(editor: &mut Editor, kind: &str, fields: &[(&str, f64)]) {
    let mut rules = editor.rules().unwrap();
    rules.retain(|r| r.kind != kind);
    rules.push(DesignRule {
        position: None,
        kind: kind.into(),
        name: kind.into(),
        comment: String::new(),
        unique_id: String::new(),
        enabled: true,
        priority: 1,
        scopes: ["All".into(), "All".into()],
        fields: fields.iter().map(|&(k, v)| (k.into(), Length(v))).collect(),
    });
    editor
        .apply(0, &Edit::Rules { rules }, &Clipboard::default())
        .unwrap();
}

fn place(editor: &mut Editor, kind: ItemKind, points: &[[f64; 2]], fields: &[(&str, Value)]) {
    let item = NewItem {
        kind,
        points: points.to_vec(),
        motions: vec![],
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).into(), v.clone()))
            .collect(),
    };
    editor
        .apply(0, &Edit::Place { item }, &Clipboard::default())
        .unwrap();
}

fn violations(editor: &Editor, kind: &str) -> Vec<Violation> {
    editor.pages()[0]
        .check_rules()
        .into_iter()
        .filter(|v| v.rule == kind)
        .collect()
}

fn empty() -> Editor {
    Editor::create("Rules.PcbDoc".as_ref()).unwrap()
}

fn with_nets() -> Editor {
    let files = common::libraries("PcbDoc");
    let path = files
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (_, mut editor) = common::open(path);
    let objects = editor.pages()[0].in_area([-1e9, -1e9, 1e9, 1e9], true, |_| true);
    editor
        .apply(0, &Edit::Delete { objects }, &Clipboard::default())
        .unwrap();
    assert!(editor.pages()[0].copper().is_empty());
    editor
}

#[test]
fn annular_ring_reaches_both_ends_of_a_slot() {
    let mut editor = empty();
    let kind = "MinimumAnnularRing";
    rule(&mut editor, kind, &[("MINIMUMRING", 5.0)]);
    for (x, long, size_x) in [
        (100., 76., 80.),
        (300., 90., 80.),
        (500., 70., 80.),
        (700., 90., 110.),
    ] {
        place(
            &mut editor,
            ItemKind::Pad,
            &[[x, 100.]],
            &[
                ("Layer", Choice(74)),
                ("Shape", Choice(1)),
                ("SizeX", Length(size_x)),
                ("SizeY", Length(80.)),
                ("HoleSize", Length(30.)),
                ("HoleShape", Choice(2)),
                ("HoleLength", Length(long)),
                ("Plated", Flag(true)),
            ],
        );
    }
    let pads = common::objects(&editor.pages()[0], "Pad");
    assert_eq!(pads.len(), 4);
    let found = violations(&editor, kind);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .any(|v| v.objects == [pads[0]] && v.text.contains("2mil"))
    );
    assert!(
        found
            .iter()
            .any(|v| v.objects == [pads[1]] && v.text.contains("0mil"))
    );
}

#[test]
fn pads_outside_the_outline_or_inside_a_cutout_are_off_the_board() {
    let mut editor = empty();
    let kind = "BoardOutlineClearance";
    rule(&mut editor, kind, &[("GAP", 10.0)]);
    let points = vec![[0., 0.], [1000., 0.], [1000., 1000.], [0., 1000.]];
    editor
        .apply(
            0,
            &Edit::BoardShape {
                objects: vec![],
                points,
            },
            &Clipboard::default(),
        )
        .unwrap();
    place(
        &mut editor,
        ItemKind::BoardCutout,
        &[[400., 400.], [600., 400.], [600., 600.], [400., 600.]],
        &[],
    );
    for x in [1500., 500., 200.] {
        place(
            &mut editor,
            ItemKind::Pad,
            &[[x, 500.]],
            &[("Layer", Choice(1))],
        );
    }
    let pads = common::objects(&editor.pages()[0], "Pad");
    assert_eq!(pads.len(), 3);
    let found = violations(&editor, kind);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().any(|v| v.objects == [pads[0]]));
    assert!(
        found
            .iter()
            .any(|v| v.objects[0] == pads[1] && v.objects.len() == 2)
    );
}

#[test]
fn length_uses_the_reported_via_height_for_both_limits() {
    let mut editor = with_nets();
    let net = Text("GND".into());
    for (x, layer) in [(100., 1), (225., 32)] {
        place(
            &mut editor,
            ItemKind::Track,
            &[[x, 100.], [x + 125., 100.]],
            &[("Layer", Choice(layer)), ("Net", net.clone())],
        );
    }
    place(&mut editor, ItemKind::Via, &[[225., 100.]], &[("Net", net)]);
    let lengths = editor.pages()[0].net_lengths();
    let total = lengths.iter().find(|n| n.net == "GND").unwrap().length;
    assert!(total > 251.0);
    for (min, max, count) in [
        (251., total - 0.5, 1),
        (total, total, 0),
        (total + 0.5, total + 1., 1),
    ] {
        rule(
            &mut editor,
            "Length",
            &[("MINLIMIT", min), ("MAXLIMIT", max)],
        );
        assert_eq!(
            violations(&editor, "Length").len(),
            count,
            "{min}..{max}, measured {total}"
        );
    }
}

fn drilled(editor: &mut Editor, layer: i32, width: f64, length: f64, angle: f64) {
    place(
        editor,
        ItemKind::Pad,
        &[[500., 500.]],
        &[
            ("Layer", Choice(layer)),
            ("Shape", Choice(1)),
            ("SizeX", Length(30.)),
            ("SizeY", Length(30.)),
            ("HoleSize", Length(width)),
            ("HoleShape", Choice(if length > width { 2 } else { 0 })),
            ("HoleLength", Length(length)),
            ("Plated", Flag(false)),
            ("Rotation", Value::Angle(angle)),
        ],
    );
}

#[test]
fn drills_can_cut_tracks_beyond_the_pad_and_on_the_opposite_face() {
    for (layer, width, length, angle, x) in [
        (74, 90., 90., 0., 540.),
        (74, 30., 90., 0., 540.),
        (1, 20., 20., 0., 500.),
        (74, 30., 90., 90., 540.),
    ] {
        let mut e = empty();
        drilled(&mut e, layer, width, length, angle);
        place(
            &mut e,
            ItemKind::Track,
            &[[x, 400.], [x, 600.]],
            &[("Layer", Choice(32)), ("Width", Length(4.))],
        );
        let page = &e.pages()[0];
        let track = common::objects(page, "Track")[0];
        let pad = common::objects(page, "Pad")[0];
        for mode in [engine::RuleSet::All, engine::RuleSet::Batch] {
            let found = page.check_rule_set(mode);
            let count = found
                .iter()
                .filter(|v| {
                    v.rule == "Clearance" && v.objects.contains(&track) && v.objects.contains(&pad)
                })
                .count();
            assert_eq!(
                count,
                usize::from(angle == 0.),
                "{mode:?} layer {layer}, {width} x {length}, angle {angle}: {found:?}"
            );
        }
    }
}

#[test]
fn repour_keeps_both_faces_clear_of_the_whole_slot() {
    use engine::copper::Outline;
    let mut editor = empty();
    drilled(&mut editor, 74, 30., 90., 0.);
    for layer in [1, 32] {
        place(
            &mut editor,
            ItemKind::PolygonPour,
            &[[100., 100.], [900., 100.], [900., 900.], [100., 900.]],
            &[("Layer", Choice(layer))],
        );
    }
    editor
        .apply(0, &Edit::Repour { objects: None }, &Clipboard::default())
        .unwrap();
    let saved = Editor::open("Slot.PcbDoc".as_ref(), editor.to_bytes().unwrap())
        .unwrap()
        .unwrap();
    for e in [&editor, &saved] {
        let page = &e.pages()[0];
        let slot = Outline::rounded([500., 500.], [90., 30.], 0., 15.);
        let mut layers = 0;
        for p in page
            .copper()
            .iter()
            .filter(|p| page.polygon_of(p.object).is_some())
        {
            layers |= p.layers;
            let gap = p.outline.distance(&slot, 20.);
            assert!((gap - 10.).abs() < 0.25, "slot clearance {gap}");
        }
        assert_eq!(layers, 1 | 1 << 31);
    }
}

#[test]
fn only_a_plated_hole_connects_the_two_faces_of_a_pad() {
    for (diameter, plated, missing) in [(20., true, 0), (20., false, 1), (0., true, 1)] {
        let mut e = with_nets();
        let net = Text("GND".into());
        rule(&mut e, "UnRoutedNet", &[]);
        place(
            &mut e,
            ItemKind::Pad,
            &[[500., 500.]],
            &[
                ("Net", net.clone()),
                ("Layer", Choice(74)),
                ("SizeX", Length(60.)),
                ("SizeY", Length(60.)),
                ("HoleSize", Length(diameter)),
                ("Plated", Flag(plated)),
            ],
        );
        for (x, layer) in [(100., 1), (900., 32)] {
            place(
                &mut e,
                ItemKind::Track,
                &[[500., 500.], [x, 500.]],
                &[("Layer", Choice(layer)), ("Net", net.clone())],
            );
        }
        let saved = Editor::open("Join.PcbDoc".as_ref(), e.to_bytes().unwrap())
            .unwrap()
            .unwrap();
        for board in [&e, &saved] {
            assert_eq!(
                violations(board, "UnRoutedNet").len(),
                missing,
                "diameter {diameter}, plated {plated}"
            );
            assert_eq!(
                board.pages()[0]
                    .objects
                    .iter()
                    .filter(|o| o.kind == "Connection" && o.name == "GND")
                    .count(),
                missing
            );
        }
    }
}
