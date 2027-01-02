//! Differential pairs of real boards: which there are, and routing them.

mod common;

use std::collections::BTreeMap;

use common::{check_lists, streams};
use engine::copper::{At, between, gap};
use engine::{Clipboard, Conflicts, Edit, Editor, Page, Pair, PairRequest};

fn boards() -> Vec<std::path::PathBuf> {
    common::libraries("PcbDoc")
}

/// How often each kind of rule is violated, and how many connections are missing.
fn violations(page: &Page) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for violation in page.check_rules() {
        // Copper that was poured has to make way first, and tracks may lie on old letters.
        let is_poured = |o: &u32| page.objects[*o as usize].kind.contains("Region");
        let is_track = violation.rule == "Clearance" || violation.rule == "ShortCircuit";
        if violation.rule.starts_with("Silk") || is_track && violation.objects.iter().any(is_poured)
        {
            continue;
        }
        *counts.entry(violation.rule).or_default() += 1;
    }
    counts
}

/// Pads of both nets that are next to each other, with the layers both are on.
fn pads(page: &Page, pair: &Pair) -> Vec<([At; 2], u32)> {
    let copper = page.copper();
    let own = |name: &str| {
        let net = page.nets.iter().position(|n| n.name == name).unwrap() as u32;
        let pads = copper
            .iter()
            .filter(move |p| p.net == Some(net) && page.objects[p.object as usize].kind == "Pad");
        pads.map(|p| (p.anchors[0], p.layers)).collect::<Vec<_>>()
    };
    let (positive, negative) = (own(&pair.positive), own(&pair.negative));
    let mut found = Vec::new();
    for &(at, layers) in &positive {
        let near = negative.iter().filter(|(_, l)| l & layers != 0);
        let near = near.min_by(|a, b| gap(a.0, at).total_cmp(&gap(b.0, at)));
        // Others of the same net that are nearer to it make it no place to start.
        let is_mutual = |other: At| {
            positive
                .iter()
                .all(|(p, _)| gap(*p, other) >= gap(at, other))
        };
        let near = near.filter(|(o, _)| gap(*o, at) < 80.0 && is_mutual(*o));
        if let Some((other, theirs)) = near {
            found.push(([at, *other], layers & theirs));
        }
    }
    found
}

fn request(net: &str, from: At, to: At, layer: i32) -> PairRequest {
    PairRequest {
        net: net.to_owned(),
        from,
        to,
        layer,
        conflicts: Conflicts::WalkAround,
        slanted_first: false,
        via: false,
        goes_on: None,
        replaces: Some([Vec::new(), Vec::new()]),
        boundaries: false,
        width: None,
        gap: None,
        via_size: None,
    }
}

#[test]
fn pairs_are_routed_between_their_pads() {
    let none = Clipboard::default();
    let (mut tried, mut reached, mut coupled) = (0, 0, 0);
    let (mut stubs, mut twisted) = (0, 0);
    let mut slowest = std::time::Duration::ZERO;
    for path in boards() {
        let (bytes, mut editor) = common::open(&path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let before = violations(&page);
        for pair in page.pairs() {
            let pads = pads(&page, pair);
            for (i, (from, layers)) in pads.iter().enumerate() {
                for (to, others) in &pads[i + 1..] {
                    let shared = layers & others;
                    if shared == 0 {
                        continue;
                    }
                    let layer = shared.trailing_zeros() as i32 + 1;
                    let request = request(&pair.positive, from[0], to[0], layer);
                    let start = std::time::Instant::now();
                    let route = page.route_pair(&request);
                    slowest = slowest.max(start.elapsed());
                    tried += 1;
                    if !route.reached {
                        twisted += usize::from(route.problem.is_some_and(|p| p.contains("cross")));
                        continue;
                    }
                    reached += 1;
                    for (who, line) in route.lines.iter().enumerate() {
                        let ends = [line[0], *line.last().unwrap()];
                        assert!(gap(ends[0], from[who]) < 0.01 && gap(ends[1], to[who]) < 0.01);
                    }
                    // Somewhere they run beside each other, as far apart as the rule says.
                    let sides = |l: &[At]| l.windows(2).map(|p| (p[0], p[1])).collect::<Vec<_>>();
                    let [ones, others] = [sides(&route.lines[0]), sides(&route.lines[1])];
                    let apart = |a: &(At, At)| {
                        others
                            .iter()
                            .map(|b| between(*a, *b))
                            .fold(f64::MAX, f64::min)
                    };
                    let wanted = route.width + route.gap;
                    coupled += usize::from(ones.iter().any(|a| (apart(a) - wanted).abs() < 0.01));

                    editor
                        .apply(0, &Edit::RoutePair { request }, &none)
                        .unwrap();
                    let after = violations(&editor.pages()[0]);
                    for (rule, count) in &after {
                        let old = before.get(rule).copied().unwrap_or(0);
                        if rule == "NetAntennae" {
                            // Old tracks to a third pad can end a little behind it.
                            stubs += count.saturating_sub(old);
                            continue;
                        }
                        assert!(*count <= old, "{name} {} {rule}: {old} {count}", pair.name);
                    }
                    check_lists(&streams(editor.to_bytes().unwrap())).unwrap();
                    editor.undo().unwrap();
                }
            }
        }
        assert!(streams(editor.to_bytes().unwrap()) == original, "{name}");
    }
    println!(
        "{reached} of {tried} routed, {coupled} side by side, {twisted} twisted, {stubs} stubs, {slowest:?} at most"
    );
    assert!(reached >= 25 && coupled == reached, "{reached} of {tried}");
    // The connector and the chip of one board have the nets the other way around.
    assert!(twisted >= 5 && stubs * 5 < reached, "{twisted} {stubs}");
}

#[test]
fn pairs_are_made_and_removed() {
    let none = Clipboard::default();
    let find = |name: &str| boards().into_iter().find(|p| p.ends_with(name)).unwrap();
    let (bytes, mut editor) = common::open(&find("PCBFireflyCaseV4.PcbDoc"));
    let original = streams(bytes);
    let pairs = |editor: &Editor| editor.pages()[0].pairs().to_vec();
    let set = |editor: &mut Editor, pairs: Vec<Pair>| {
        editor.apply(0, &Edit::Pairs { pairs }, &none).map(|_| ())
    };
    let before = pairs(&editor);
    assert_eq!(before.len(), 4);
    assert_eq!(before[3].positive, "USB_D_P");
    // The same again changes nothing.
    set(&mut editor, before.clone()).unwrap();
    assert!(streams(editor.to_bytes().unwrap()) == original);

    let less: Vec<_> = before.iter().filter(|p| p.name != "RF").cloned().collect();
    set(&mut editor, less.clone()).unwrap();
    assert_eq!(pairs(&editor), less);
    let removed = streams(editor.to_bytes().unwrap());
    // Made again it is like the one that Altium made, except for its place and its id.
    set(&mut editor, before.clone()).unwrap();
    let mut now = pairs(&editor);
    now.sort_by(|a, b| a.name.cmp(&b.name));
    let mut wanted = before.clone();
    wanted.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(now, wanted);
    let after = streams(editor.to_bytes().unwrap());
    let data = "/DifferentialPairs6/Data";
    assert_eq!(after[data].len(), original[data].len());
    assert_eq!(common::changed(&original, &after), [data]);
    assert_ne!(removed[data].len(), original[data].len());
    let fields = |streams: &common::Streams| {
        let text = String::from_utf8_lossy(&streams[data]).into_owned();
        let own = text
            .split("SELECTION")
            .find(|t| t.contains("NAME=RF|"))
            .unwrap()
            .to_owned();
        own.split("UNIQUEID=").next().unwrap().to_owned()
    };
    assert_eq!(fields(&after), fields(&original));

    let pair = |name: &str, positive: &str, negative: &str| Pair {
        name: name.into(),
        positive: positive.into(),
        negative: negative.into(),
    };
    for wrong in [
        pair("NEW", "GND", "GND"),
        pair("NEW", "GND", "NOTHING"),
        pair("NEW", "GND", "RF_P"),
        pair("RF", "GND", "NetC45_2"),
        pair("", "GND", "NetC45_2"),
    ] {
        let all = before.iter().cloned().chain([wrong.clone()]).collect();
        assert!(set(&mut editor, all).is_err(), "{wrong:?}");
    }
}

/// Two pieces, the first of which ends in the middle of nowhere, and one with vias at its end.
#[test]
fn pairs_go_on_from_piece_to_piece() {
    let none = Clipboard::default();
    let path = boards()
        .into_iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (bytes, mut editor) = common::open(&path);
    let page = editor.pages()[0].clone();
    let before = violations(&page);
    let (from, to) = ([5460.6298, 2618.1102], [5577.9212, 2866.1552]);
    let mut first = request("USB3D_P", from, [5538.0, 2732.0], 1);
    let route = page.route_pair(&first);
    assert_eq!(route.problem, None);
    assert!(!route.reached);
    let end = route.end.unwrap();
    let wanted = route.width + route.gap;
    assert!((gap(end.ends[0], end.ends[1]) - wanted).abs() < 0.01);
    editor
        .apply(
            0,
            &Edit::RoutePair {
                request: first.clone(),
            },
            &none,
        )
        .unwrap();
    let mut second = request("USB3D_P", first.to, to, 1);
    second.goes_on = Some(end);
    second.replaces = Some(route.lines.clone().map(|l| l[1..].to_vec()));
    let page = editor.pages()[0].clone();
    let route = page.route_pair(&second);
    assert!(route.reached, "{:?}", route.problem);
    assert!(gap(route.lines[1][0], end.ends[1]) < 1e-6);
    editor
        .apply(0, &Edit::RoutePair { request: second }, &none)
        .unwrap();
    let after = violations(&editor.pages()[0]);
    assert!(
        after
            .iter()
            .all(|(rule, n)| *n <= before.get(rule).copied().unwrap_or(0)),
        "{after:?}"
    );
    editor.undo().unwrap();
    editor.undo().unwrap();
    assert!(streams(editor.to_bytes().unwrap()) == streams(bytes));

    first.via = true;
    first.conflicts = Conflicts::Ignore;
    let page = editor.pages()[0].clone();
    let route = page.route_pair(&first);
    let via = route.via.expect("vias");
    let end = route.end.unwrap();
    assert!(gap(end.ends[0], end.ends[1]) >= via.diameter + 6.0 - 0.01);
    editor
        .apply(0, &Edit::RoutePair { request: first }, &none)
        .unwrap();
    let vias = |page: &Page| page.objects.iter().filter(|o| o.kind == "Via").count();
    assert_eq!(vias(&editor.pages()[0]), vias(&page) + 2);
}

#[test]
fn a_layer_can_have_a_gap_of_its_own() {
    let path = boards()
        .into_iter()
        .find(|p| p.ends_with("DD2090_4CAM_FFC.PcbDoc"))
        .unwrap();
    let (_, editor) = common::open(&path);
    let page = &editor.pages()[0];
    let pair = page.pairs().iter().find(|p| p.name == "MIPI2_D0").unwrap();
    let (from, _) = pads(page, pair)[0];
    let route = page.route_pair(&request(&pair.positive, from[0], [3000.0, 2640.0], 1));
    // The rule has 10 mil for all layers, and 5 mil for the top layer.
    assert_eq!(route.gap, 5.0);
}
