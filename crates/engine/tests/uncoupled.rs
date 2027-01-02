//! How far the nets of a differential pair may go without each other.

mod common;

use altium_io::Package;
use common::rules::{place, rule, rule_for, violations, with_nets};
use engine::{Clipboard, Edit, Editor, ItemKind, Value, Violation};

const KIND: &str = "DiffPairsRouting";
const GAP: f64 = 8.0;
const WIDTH: f64 = 6.0;
/// From the middle of one track to that of the other, at the largest gap.
const APART: f64 = GAP + WIDTH;
const LIMIT: f64 = 300.0;

fn board() -> Editor {
    let mut editor = with_nets();
    rule(
        &mut editor,
        KIND,
        &[("MAXLIMIT", GAP), ("MAXUNCOUPLEDLENGTH", LIMIT)],
    );
    editor
}

fn line(editor: &mut Editor, kind: ItemKind, net: &str, layer: i32, points: &[[f64; 2]]) {
    let fields = [
        ("Net", Value::Text(net.into())),
        ("Layer", Value::Choice(layer)),
        ("Width", Value::Length(WIDTH)),
    ];
    place(editor, kind, points, &fields);
}

fn track(editor: &mut Editor, net: &str, layer: i32, from: [f64; 2], to: [f64; 2]) {
    line(editor, ItemKind::Track, net, layer, &[from, to]);
}

/// The length without a partner, from the only violation there is.
fn length(found: &[Violation]) -> Option<f64> {
    assert!(found.len() < 2, "{found:?}");
    let text = &found.first()?.text;
    let value = text.split_once("[Uncoupled Length = ")?.1;
    value.split_once("mil]")?.0.parse().ok()
}

fn found(editor: &Editor) -> Option<f64> {
    length(&violations(editor, KIND))
}

#[track_caller]
fn about(found: Option<f64>, wanted: f64) {
    let near = found.is_some_and(|f| (f - wanted).abs() < 1.5);
    assert!(near, "{found:?} instead of {wanted}");
}

/// Two tracks side by side, 1000 mil long.
fn beside(editor: &mut Editor, layers: [i32; 2], apart: f64) {
    track(editor, "USB3D_P", layers[0], [500., 500.], [1500., 500.]);
    track(
        editor,
        "USB3D_N",
        layers[1],
        [500., 500. + apart],
        [1500., 500. + apart],
    );
}

#[test]
fn a_pair_is_coupled_up_to_the_largest_gap() {
    for (apart, is_wrong) in [
        (APART - 2., false),
        (APART, false),
        (APART + 0.1, true),
        (APART + 50., true),
    ] {
        let mut editor = board();
        beside(&mut editor, [1, 1], apart);
        match is_wrong {
            true => about(found(&editor), 1000.),
            false => assert_eq!(found(&editor), None, "{apart}"),
        }
    }
}

#[test]
fn only_what_goes_on_alone_is_counted() {
    for (alone, is_wrong) in [(LIMIT - 5., false), (LIMIT + 5., true)] {
        let mut editor = board();
        // In two parts, one at each end, and on the longer net only.
        track(
            &mut editor,
            "USB3D_P",
            1,
            [1000. - alone / 2., 500.],
            [2000. + alone / 2., 500.],
        );
        track(
            &mut editor,
            "USB3D_N",
            1,
            [1000., 500. + APART],
            [2000., 500. + APART],
        );
        match is_wrong {
            // Past the end of the other track it is still near for a little.
            true => about(found(&editor), alone - 2.),
            false => assert_eq!(found(&editor), None),
        }
    }
}

#[test]
fn a_partner_can_be_made_of_pieces() {
    let mut editor = board();
    track(&mut editor, "USB3D_P", 1, [500., 500.], [2500., 500.]);
    for n in 0..8 {
        let from = 500. + 250. * f64::from(n);
        let y = 500. + APART * if n % 2 == 0 { 1. } else { -1. };
        track(&mut editor, "USB3D_N", 1, [from, y], [from + 250., y]);
    }
    assert_eq!(found(&editor), None);
}

#[test]
fn a_partner_on_another_layer_is_none() {
    for (layers, is_wrong) in [([32, 32], false), ([1, 32], true)] {
        let mut editor = board();
        beside(&mut editor, layers, APART);
        assert_eq!(found(&editor).is_some(), is_wrong, "{layers:?}");
    }
}

#[test]
fn another_net_is_no_partner() {
    let mut editor = board();
    track(&mut editor, "USB3D_P", 1, [500., 500.], [1500., 500.]);
    track(
        &mut editor,
        "GND",
        1,
        [500., 500. + APART],
        [1500., 500. + APART],
    );
    // While the other net has no track at all, the pair isn't routed yet.
    assert_eq!(found(&editor), None);
    track(&mut editor, "USB3D_N", 1, [500., 3000.], [600., 3000.]);
    about(found(&editor), 1000.);
}

#[test]
fn bends_and_curves_stay_coupled() {
    let mut editor = board();
    // Around a corner of 45 degrees, with the same gap everywhere.
    let inner = APART * (std::f64::consts::PI / 8.).tan();
    for (net, by, shift) in [("USB3D_P", 0., 0.), ("USB3D_N", APART, -inner)] {
        let corner = [1500. + shift, 500. + by];
        track(&mut editor, net, 1, [500., 500. + by], corner);
        track(
            &mut editor,
            net,
            1,
            corner,
            [corner[0] + 700., corner[1] + 700.],
        );
    }
    assert_eq!(found(&editor), None);

    let mut editor = board();
    for (net, radius) in [("USB3D_P", 1000.), ("USB3D_N", 1000. + APART)] {
        let (from, to) = ([3000. + radius, 3000.], [3000., 3000. + radius]);
        let points = [[3000., 3000.], from, from, to];
        line(&mut editor, ItemKind::Arc, net, 1, &points);
    }
    assert_eq!(found(&editor), None);
    rule(
        &mut editor,
        KIND,
        &[("MAXLIMIT", GAP - 1.), ("MAXUNCOUPLEDLENGTH", LIMIT)],
    );
    about(
        found(&editor),
        (1000. + APART) * std::f64::consts::FRAC_PI_2,
    );
}

#[test]
fn the_rule_decides_for_whom_and_for_which_layer() {
    let fields = [("MAXLIMIT", GAP), ("MAXUNCOUPLEDLENGTH", LIMIT)];
    for (scope, is_wrong) in [
        ("InNet('GND')", false),
        ("InNet('USB3D_P')", true),
        ("InNet('USB3D_N')", true),
        ("OnLayer('Bottom Layer')", false),
    ] {
        let mut editor = board();
        beside(&mut editor, [1, 1], APART + 1.);
        rule_for(&mut editor, KIND, scope, &fields);
        assert_eq!(found(&editor).is_some(), is_wrong, "{scope}");
    }
}

/// The same board, with a field added to its rule for pairs.
fn with_field(editor: &Editor, key: &str, value: &str) -> Editor {
    let mut package = Package::open(editor.to_bytes().unwrap()).unwrap();
    let mut rules = package.records("/Rules6/Data").unwrap();
    let mut changed = 0;
    for record in &mut rules.items {
        let mut fields = record.params().unwrap();
        if fields.get("RULEKIND").as_deref() == Some(KIND) {
            fields.set(key, value);
            record.set_params(&fields);
            changed += 1;
        }
    }
    assert_eq!(changed, 1);
    package.put("/Rules6/Data", Some(rules.to_bytes()));
    let bytes = package.save().unwrap();
    Editor::open("Rules.PcbDoc".as_ref(), bytes)
        .unwrap()
        .unwrap()
}

#[test]
fn a_layer_can_have_a_gap_of_its_own() {
    for (layer, is_wrong) in [(1, false), (32, true)] {
        let mut editor = board();
        beside(&mut editor, [layer, layer], APART + 1.);
        let mut editor = with_field(&editor, "TOPLAYER_MAXGAP", "10mil");
        assert_eq!(found(&editor).is_some(), is_wrong, "{layer}");
        // Changing the gap of the rule changes it for all layers, or the new value would have no effect.
        let mut rules = editor.rules().unwrap();
        let rule = rules.iter_mut().find(|r| r.kind == KIND).unwrap();
        let most = rule
            .fields
            .iter_mut()
            .find(|(k, _)| k == "MAXLIMIT")
            .unwrap();
        most.1 = Value::Length(GAP - 1.);
        editor
            .apply(0, &Edit::Rules { rules }, &Clipboard::default())
            .unwrap();
        assert!(found(&editor).is_some(), "{layer}");
    }
}

#[test]
fn a_violation_says_what_altiums_reports_say_and_lasts() {
    let mut editor = board();
    beside(&mut editor, [1, 1], APART + 20.);
    let before = violations(&editor, KIND);
    assert_eq!(before.len(), 1);
    assert_eq!(
        before[0].text,
        "Differential Pairs Routing: Between Net USB3D_P And Net USB3D_N [Uncoupled Length = 1000mil], \
         [Maximum Uncoupled Length = 300mil]"
    );
    assert_eq!(before[0].objects.len(), 2);
    let bytes = editor.to_bytes().unwrap();
    let again = Editor::open("Rules.PcbDoc".as_ref(), bytes)
        .unwrap()
        .unwrap();
    assert_eq!(violations(&again, KIND).len(), 1);
}
