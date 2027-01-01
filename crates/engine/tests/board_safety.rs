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
