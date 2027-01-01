//! Manufacturing and electrical regressions for boards that passed the rule check (#63).

mod common;

use Value::{Choice, Flag, Length, Text};
use engine::{Clipboard, DesignRule, Edit, Editor, ItemKind, NewItem, Value, Violation};

fn rule(editor: &mut Editor, kind: &str, fields: &[(&str, f64)]) {
    rule_for(editor, kind, "All", fields);
}

/// The only rule of its kind, for what the first scope says and anything else.
fn rule_for(editor: &mut Editor, kind: &str, scope: &str, fields: &[(&str, f64)]) {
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
        scopes: [scope.into(), "All".into()],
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

fn letter(e: &mut Editor, layer: i32) -> [f64; 4] {
    place(
        e,
        ItemKind::PcbText,
        &[[500., 500.]],
        &[
            ("Text", Text("I".into())),
            ("Layer", Choice(layer)),
            ("Height", Length(100.)),
        ],
    );
    let page = &e.pages()[0];
    let object = page.find("Text", "I").unwrap();
    common::bounds(page)[object as usize]
        .unwrap()
        .map(f64::from)
}

#[test]
fn copper_text_blocks_routing_and_shorts_but_only_on_its_own_layer() {
    use engine::{Conflicts, Request};
    for layer in [1, 32] {
        let mut e = empty();
        let [left, bottom, right, top] = letter(&mut e, layer);
        let y = (bottom + top) / 2.;
        let from = [left - 100., y];
        let to = [right + 100., y];
        let request = Request {
            from,
            to,
            layer,
            net: None,
            width: 10.,
            conflicts: Conflicts::Stop,
            slanted_first: false,
            corners: Default::default(),
            via: None,
            replaces: None,
            boundaries: false,
        };
        assert!(!e.pages()[0].route(&request).reached);
        assert!(
            e.pages()[0]
                .route(&Request {
                    layer: 33 - layer,
                    ..request
                })
                .reached
        );
        place(
            &mut e,
            ItemKind::Track,
            &[from, to],
            &[("Layer", Choice(layer))],
        );
        place(
            &mut e,
            ItemKind::Track,
            &[[right + 10., bottom], [right + 10., top]],
            &[("Layer", Choice(layer)), ("Width", Length(10.))],
        );
        let reopened = Editor::open("Text.PcbDoc".as_ref(), e.to_bytes().unwrap())
            .unwrap()
            .unwrap();
        for board in [&e, &reopened] {
            let text = board.pages()[0].find("Text", "I").unwrap();
            for kind in ["ShortCircuit", "Clearance"] {
                assert_eq!(
                    violations(board, kind)
                        .iter()
                        .filter(|v| v.objects.contains(&text))
                        .count(),
                    1,
                    "{kind} layer {layer}"
                );
            }
        }
    }
}

#[test]
fn copper_text_respects_keepouts_and_board_edges() {
    for layer in [1, 32] {
        let mut e = empty();
        let [left, bottom, right, top] = letter(&mut e, layer);
        place(
            &mut e,
            ItemKind::Fill,
            &[[left - 20., bottom - 20.], [right + 20., top + 20.]],
            &[("Layer", Choice(layer)), ("Keepout", Flag(true))],
        );
        assert_eq!(violations(&e, "Clearance").len(), 1);
        let edge = (left + right) / 2.;
        rule(&mut e, "BoardOutlineClearance", &[("GAP", 5.)]);
        let points = vec![[0., 0.], [edge, 0.], [edge, 1000.], [0., 1000.]];
        e.apply(
            0,
            &Edit::BoardShape {
                objects: vec![],
                points,
            },
            &Clipboard::default(),
        )
        .unwrap();
        let text = e.pages()[0].find("Text", "I").unwrap();
        assert!(
            violations(&e, "BoardOutlineClearance")
                .iter()
                .any(|v| v.objects == [text])
        );
    }
}

#[test]
fn lettering_is_an_opening_on_both_solder_masks() {
    for layer in [37, 38] {
        let mut e = empty();
        let kind = "MinimumSolderMaskSliver";
        rule(&mut e, kind, &[("MINSOLDERMASKWIDTH", 10.)]);
        let [_, bottom, right, top] = letter(&mut e, layer);
        place(
            &mut e,
            ItemKind::Track,
            &[[right + 10., bottom], [right + 10., top]],
            &[("Layer", Choice(layer)), ("Width", Length(10.))],
        );
        assert_eq!(violations(&e, kind).len(), 1);
    }
}

#[test]
fn silk_clearance_checks_only_copper_exposed_on_that_face() {
    let kind = "SilkToSolderMaskClearance";
    for (layer, mask, silk) in [(1, 37, 33), (32, 38, 34)] {
        for item in [ItemKind::Via, ItemKind::Track, ItemKind::PolygonPour] {
            let mut e = empty();
            rule(&mut e, kind, &[("MINSILKSCREENTOMASKGAP", 10.)]);
            let mut rules = e.rules().unwrap();
            let own = rules.iter_mut().find(|r| r.kind == kind).unwrap();
            own.fields.retain(|(k, _)| k != "CLEARANCETOEXPOSEDCOPPER");
            own.fields
                .push(("CLEARANCETOEXPOSEDCOPPER".into(), Flag(true)));
            e.apply(0, &Edit::Rules { rules }, &Clipboard::default())
                .unwrap();
            let points = match item {
                ItemKind::Via => vec![[500., 500.]],
                ItemKind::Track => vec![[250., 500.], [750., 500.]],
                _ => vec![[250., 400.], [750., 400.], [750., 600.], [250., 600.]],
            };
            let fields = if matches!(item, ItemKind::Via) {
                vec![("TentedTop", Flag(false)), ("TentedBottom", Flag(false))]
            } else {
                vec![("Layer", Choice(layer))]
            };
            place(&mut e, item, &points, &fields);
            let line = |e: &mut Editor, x: f64| {
                place(
                    e,
                    ItemKind::Track,
                    &[[x, 450.], [x, 550.]],
                    &[("Layer", Choice(silk))],
                )
            };
            line(&mut e, 500.);
            if !matches!(item, ItemKind::Via) {
                assert!(violations(&e, kind).is_empty());
                place(
                    &mut e,
                    ItemKind::Fill,
                    &[[480., 480.], [520., 520.]],
                    &[("Layer", Choice(mask))],
                );
                line(&mut e, 650.);
            }
            let found = violations(&e, kind);
            assert_eq!(found.len(), 1, "{item:?} on layer {layer}: {found:?}");
            assert!(
                found[0]
                    .mark
                    .as_ref()
                    .is_some_and(|m| m.layer == silk && (m.from[0] - 500.).abs() < 25.)
            );
        }
    }
}

#[test]
fn widening_a_non_plated_drill_can_cut_an_existing_track() {
    let mut e = empty();
    place(
        &mut e,
        ItemKind::Track,
        &[[535., 400.], [535., 600.]],
        &[("Layer", Choice(1)), ("Width", Length(10.))],
    );
    drilled(&mut e, 74, 20., 20., 0.);
    assert!(violations(&e, "Clearance").is_empty());
    let edit = Edit::Set {
        objects: common::objects(&e.pages()[0], "Pad"),
        record: None,
        key: "HoleSize".into(),
        value: Length(90.),
    };
    e.apply(0, &edit, &Clipboard::default()).unwrap();
    assert_eq!(violations(&e, "Clearance").len(), 1);
    e.undo().unwrap();
    assert!(violations(&e, "Clearance").is_empty());
}

#[test]
fn a_letter_crossing_two_distinct_nets_reports_both_contacts() {
    for layer in [1, 32] {
        let mut e = with_nets();
        let [left, bottom, right, top] = letter(&mut e, layer);
        let mut names = e.pages()[0]
            .nets
            .iter()
            .filter(|n| !n.name.is_empty())
            .map(|n| n.name.clone())
            .take(2)
            .collect::<Vec<_>>();
        assert_eq!(names.len(), 2);
        for f in [0.25, 0.75] {
            let y = bottom + (top - bottom) * f;
            place(
                &mut e,
                ItemKind::Track,
                &[[left - 100., y], [right + 100., y]],
                &[
                    ("Layer", Choice(layer)),
                    ("Net", Text(names.pop().unwrap())),
                    ("Width", Length(10.)),
                ],
            );
        }
        let page = &e.pages()[0];
        let tracks = common::objects(page, "Track");
        assert_eq!(tracks.len(), 2);
        let nets = tracks
            .iter()
            .map(|&i| page.objects[i as usize].net.unwrap())
            .collect::<Vec<_>>();
        assert_ne!(nets[0], nets[1]);
        let text = page.find("Text", "I").unwrap();
        for mode in [engine::RuleSet::All, engine::RuleSet::Batch] {
            let found = page.check_rule_set(mode);
            for track in &tracks {
                assert!(
                    found.iter().any(|v| v.rule == "ShortCircuit"
                        && v.objects.contains(track)
                        && v.objects.contains(&text)),
                    "{mode:?} layer {layer}: {found:?}"
                );
            }
        }
    }
}

fn via(e: &mut Editor, x: f64, diameter: f64, hole: f64) {
    place(
        e,
        ItemKind::Via,
        &[[x, 500.]],
        &[
            ("Diameter", Length(diameter)),
            ("HoleSize", Length(hole)),
            ("Net", Text("GND".into())),
        ],
    );
}

#[test]
fn routing_near_a_via_of_the_same_net_obeys_drill_clearance() {
    use engine::{Conflicts, Request, ViaSize};
    for clearance in [10., 25.] {
        let mut e = with_nets();
        rule(&mut e, "HoleToHoleClearance", &[("GAP", clearance)]);
        via(&mut e, 500., 50., 28.);
        let reopened = Editor::open("Drill.PcbDoc".as_ref(), e.to_bytes().unwrap())
            .unwrap()
            .unwrap();
        for board in [&e, &reopened] {
            let page = &board.pages()[0];
            for conflicts in [
                Conflicts::Stop,
                Conflicts::WalkAround,
                Conflicts::Push,
                Conflicts::HugAndPush,
                Conflicts::Ignore,
            ] {
                for distance in [35., 28. + clearance - 0.01, 28. + clearance] {
                    let x = 500. + distance;
                    let request = Request {
                        from: [x, 300.],
                        to: [x, 500.],
                        layer: 1,
                        net: Some("GND".into()),
                        width: 10.,
                        conflicts,
                        slanted_first: false,
                        corners: Default::default(),
                        via: Some(ViaSize {
                            diameter: 50.,
                            hole: 28.,
                        }),
                        replaces: None,
                        boundaries: false,
                    };
                    let routed = page.route(&request);
                    assert!(routed.reached);
                    assert_eq!(
                        routed.via,
                        conflicts == Conflicts::Ignore || distance >= 28. + clearance,
                        "{conflicts:?} distance {distance}, gap {clearance}"
                    );
                }
            }
        }
    }
}

#[test]
fn via_style_checks_hole_and_diameter_independently() {
    let mut e = with_nets();
    let kind = "RoutingVias";
    // Imported boards can explicitly omit this rule from batch checks.
    let mut checks = e.pages()[0].checks().unwrap();
    if !checks.batch.iter().any(|k| k == kind) {
        checks.batch.push(kind.into());
        e.apply(0, &Edit::Checks { checks }, &Clipboard::default())
            .unwrap();
    }
    rule(
        &mut e,
        kind,
        &[
            ("MINWIDTH", 50.),
            ("MAXWIDTH", 60.),
            ("MINHOLEWIDTH", 28.),
            ("MAXHOLEWIDTH", 32.),
        ],
    );
    for (i, (diameter, hole)) in [
        (24., 12.),
        (40., 20.),
        (50., 28.),
        (60., 32.),
        (80., 40.),
        (55., 25.),
        (70., 30.),
    ]
    .into_iter()
    .enumerate()
    {
        via(&mut e, 100. + i as f64 * 120., diameter, hole);
    }
    let reopened = Editor::open("Style.PcbDoc".as_ref(), e.to_bytes().unwrap())
        .unwrap()
        .unwrap();
    for editor in [&e, &reopened] {
        let page = &editor.pages()[0];
        let vias = common::objects(page, "Via");
        assert_eq!(vias.len(), 7);
        for mode in [engine::RuleSet::All, engine::RuleSet::Batch] {
            let found = page.check_rule_set(mode);
            let counts: Vec<_> = vias
                .iter()
                .map(|i| {
                    found
                        .iter()
                        .filter(|v| v.rule == kind && v.objects == [*i])
                        .count()
                })
                .collect();
            assert_eq!(counts, [2, 2, 0, 0, 2, 1, 1], "{mode:?}");
        }
    }
}

mod planes {
    use super::*;
    use engine::{LayerKind, Page, StackLayer};
    type At = [f64; 2];
    const PLANE: i32 = 39;
    fn apply(editor: &mut Editor, edit: &Edit) -> Vec<u32> {
        editor
            .apply(0, edit, &Clipboard::default())
            .unwrap()
            .objects
    }

    fn add_plane(editor: &mut Editor, net: &str, pullback: f64) {
        let mut layers = editor.stack().unwrap();
        let top = layers
            .iter()
            .position(|l| l.kind == LayerKind::Signal)
            .unwrap();
        let new = |kind, name: &str, thickness| StackLayer {
            id: None,
            kind,
            name: name.to_owned(),
            thickness: Some(thickness),
            material: None,
            constant: (kind == LayerKind::Core).then_some(4.2),
            loss: None,
            net: (kind == LayerKind::Plane).then(|| net.to_owned()),
            pullback: (kind == LayerKind::Plane).then_some(pullback),
        };
        layers.insert(top + 1, new(LayerKind::Plane, "Power", 1.4));
        layers.insert(top + 1, new(LayerKind::Core, "Core", 8.0));
        apply(editor, &Edit::LayerStack { layers });
    }

    fn missing(page: &Page, net: &str) -> usize {
        let found = page.check_rules().into_iter();
        found
            .filter(|v| v.rule == "UnRoutedNet" && v.text.contains(&format!("Net {net} ")))
            .count()
    }

    fn line(from: At, to: At, width: f64) -> Edit {
        Edit::Place {
            item: NewItem {
                kind: ItemKind::Track,
                points: vec![from, to],
                motions: Vec::new(),
                fields: vec![
                    ("Layer".to_owned(), Value::Choice(PLANE)),
                    ("Width".to_owned(), Value::Length(width)),
                ],
            },
        }
    }

    fn plane_pair() -> (Editor, f64, f64, f64, f64) {
        let mut e = with_nets();
        add_plane(&mut e, "GND", 20.0);
        let ring = e.pages()[0].planes()[0].outline.clone();
        let low = [0, 1].map(|i| ring.iter().map(|p| p[i]).fold(f64::MAX, f64::min));
        let high = [0, 1].map(|i| ring.iter().map(|p| p[i]).fold(f64::MIN, f64::max));
        let [x, y] = [0, 1].map(|i| (low[i] + high[i]) / 2.);
        for dx in [-150., 150.] {
            place(
                &mut e,
                ItemKind::Via,
                &[[x + dx, y]],
                &[("Net", Text("GND".into()))],
            );
        }
        assert_eq!(e.pages()[0].planes()[0].objects.len(), 2);
        assert_eq!(missing(&e.pages()[0], "GND"), 0);
        (e, x, y, low[1], high[1])
    }

    #[test]
    fn plane_fill_severs_connection() {
        let (mut e, x, _, lo, hi) = plane_pair();
        place(
            &mut e,
            ItemKind::Fill,
            &[[x - 25., lo - 5.], [x + 25., hi + 5.]],
            &[("Layer", Choice(PLANE))],
        );
        assert_eq!(missing(&e.pages()[0], "GND"), 1);
    }

    #[test]
    fn plane_track_severs_connection() {
        let (mut e, x, _, lo, hi) = plane_pair();
        apply(&mut e, &line([x, lo - 5.], [x, hi + 5.], 50.));
        assert_eq!(missing(&e.pages()[0], "GND"), 1);
    }

    #[test]
    fn plane_clearance_severs_connection() {
        let (mut e, x, y, _, _) = plane_pair();
        place(
            &mut e,
            ItemKind::Via,
            &[[x, y]],
            &[("Net", Text("+3.3".into()))],
        );
        rule(&mut e, "PlaneClearance", &[("CLEARANCE", 20.)]);
        assert_eq!(missing(&e.pages()[0], "GND"), 0);
        rule(&mut e, "PlaneClearance", &[("CLEARANCE", 250.)]);
        assert_eq!(missing(&e.pages()[0], "GND"), 1);
    }

    /// The vertical line through the middle of the plane, `width` across, and `+3.3` on its left.
    fn split_plane(width: f64) -> Editor {
        let mut e = with_nets();
        add_plane(&mut e, "GND", 20.);
        let (low, high) = bounds(&e);
        let [x, y] = [0, 1].map(|i| (low[i] + high[i]) / 2.);
        apply(&mut e, &line([x, low[1] - 5.], [x, high[1] + 5.], width));
        let at = [x - 150., y];
        set_net(&mut e, at, "+3.3");
        let parts = e.pages()[0].planes();
        assert_eq!(parts.len(), 2);
        assert_ne!(parts[0].net, parts[1].net);
        e
    }

    fn set_net(e: &mut Editor, at: At, net: &str) {
        let net = Some(net.into());
        let layer = PLANE;
        apply(e, &Edit::PlaneNet { layer, at, net });
    }

    fn bounds(e: &Editor) -> (At, At) {
        let ring = e.pages()[0].planes()[0].outline.clone();
        let low = [0, 1].map(|i| ring.iter().map(|p| p[i]).fold(f64::MAX, f64::min));
        let high = [0, 1].map(|i| ring.iter().map(|p| p[i]).fold(f64::MIN, f64::max));
        (low, high)
    }

    fn of_planes(e: &Editor, kind: &str) -> Vec<Violation> {
        let mut found = violations(e, kind);
        found.retain(|v| v.text.contains("Split Plane"));
        found
    }

    #[test]
    fn split_planes_keep_their_clearance() {
        let kind = "Clearance";
        let mut e = split_plane(10.);
        for loose in [5., 10.] {
            rule(&mut e, kind, &[("GAP", loose)]);
            assert!(of_planes(&e, kind).is_empty(), "{loose}");
        }
        rule(&mut e, kind, &[("GAP", 40.)]);
        let found = of_planes(&e, kind);
        let [only] = &found[..] else {
            panic!("{found:?}");
        };
        assert!(only.text.contains("(10mil < 40mil)"), "{}", only.text);
        let mark = only.mark.as_ref().unwrap();
        assert_eq!(mark.layer, PLANE);
        let apart = (mark.from[0] - mark.to[0]).hypot(mark.from[1] - mark.to[1]);
        assert!((apart - 10.).abs() < 0.01, "{apart}");
        // Two parts on one net may be as close as they like.
        for part in e.pages()[0].planes() {
            let sum = |i: usize| part.outline.iter().map(|p| p[i]).sum::<f64>();
            let count = part.outline.len() as f64;
            set_net(&mut e, [sum(0) / count, sum(1) / count], "GND");
        }
        let parts = e.pages()[0].planes();
        assert!(parts.len() == 2 && parts[0].net == parts[1].net);
        assert!(of_planes(&e, kind).is_empty());
    }

    #[test]
    fn split_planes_go_by_the_scope_of_a_rule() {
        let kind = "Clearance";
        let mut e = split_plane(10.);
        for (scope, count) in [
            ("InNet('+3.3')", 1),
            ("InNet('GND')", 1),
            ("InNet('Nothing')", 0),
            ("OnLayer('Power')", 1),
            ("OnLayer('Top Layer')", 0),
            ("IsPad", 0),
        ] {
            rule_for(&mut e, kind, scope, &[("GAP", 40.)]);
            assert_eq!(of_planes(&e, kind).len(), count, "{scope}");
        }
    }

    #[test]
    fn planes_keep_away_from_the_edge_of_the_board() {
        let kind = "BoardOutlineClearance";
        let mut e = with_nets();
        add_plane(&mut e, "GND", 20.);
        for loose in [15., 20.] {
            rule(&mut e, kind, &[("GAP", loose)]);
            assert!(of_planes(&e, kind).is_empty(), "{loose}");
        }
        rule(&mut e, kind, &[("GAP", 50.)]);
        let found = of_planes(&e, kind);
        let text = |v: &Violation| v.text.clone();
        let edge = "Board Outline Clearance(Outline Edge): (20mil < 50mil)";
        let own = found.iter().filter(|v| v.text.starts_with(edge));
        assert_eq!(
            own.count(),
            1,
            "{:?}",
            found.iter().map(text).collect::<Vec<_>>()
        );
        assert!(found.iter().all(|v| v.mark.is_some()));
        rule_for(&mut e, kind, "OnLayer('Top Layer')", &[("GAP", 50.)]);
        assert!(of_planes(&e, kind).is_empty());
    }
}
