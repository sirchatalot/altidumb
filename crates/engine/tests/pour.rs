//! Pours polygons of real boards again, and compares the copper with what is in the files.

mod common;

use engine::copper::{Copper, Outline};
use engine::{Clipboard, Conflicts, Edit, Editor, ItemKind, NewItem, Page, Request, Value};
use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use i_overlay::float::single::SingleFloatOverlay;

type Areas = Vec<Vec<Vec<[f64; 2]>>>;

fn size(areas: &Areas) -> f64 {
    let ring = |r: &Vec<[f64; 2]>| {
        let next = r.iter().cycle().skip(1);
        let sum: f64 = r
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        (sum / 2.0).abs()
    };
    let area = |a: &Vec<Vec<[f64; 2]>>| ring(&a[0]) - a[1..].iter().map(ring).sum::<f64>();
    areas.iter().map(area).sum()
}

/// Copper without anchors is poured, or drawn as a region.
fn regions(page: &Page) -> Vec<Copper> {
    page.copper()
        .iter()
        .filter(|&c| c.anchors.is_empty())
        .cloned()
        .collect()
}

/// All poured copper of a net on a layer.
fn poured(regions: &[Copper], net: Option<u32>, layers: u32) -> Areas {
    let own = regions
        .iter()
        .filter(|c| c.net == net && c.layers == layers);
    let area = |o: &Outline| [std::slice::from_ref(&o.points), &o.holes].concat();
    own.map(|c| area(&c.outline)).collect()
}

fn compare(name: &str, least: f64) {
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.file_name().unwrap() == name)
        .unwrap();
    let (bytes, mut editor) = common::open(path);
    let before = editor.pages()[0].clone();
    let start = std::time::Instant::now();
    editor
        .apply(0, &Edit::Repour { objects: None }, &Clipboard::default())
        .unwrap();
    println!("{name}: {:?}", start.elapsed());
    let after = editor.pages()[0].clone();
    let (old, new) = (regions(&before), regions(&after));
    let mut keys: Vec<_> = old.iter().chain(&new).map(|c| (c.net, c.layers)).collect();
    keys.sort_unstable();
    keys.dedup();
    let (mut common, mut all) = (0.0, 0.0);
    for (net, layers) in keys {
        let (a, b) = (poured(&old, net, layers), poured(&new, net, layers));
        // Pieces of one net may overlap, which is why both are merged.
        let both = size(&a.overlay(&b, OverlayRule::Intersect, FillRule::NonZero));
        let either = size(&a.overlay(&b, OverlayRule::Union, FillRule::NonZero));
        println!(
            "  {net:?} on {layers:x}: {:.2}% of {either:.0}",
            100.0 * both / either
        );
        common += both;
        all += either;
    }
    let same = common / all;
    assert!(same > least, "{name}: {same}");

    // No other copper is closer to what was poured than the rules allow.
    let problems = |page: &Page| {
        let found = page.check_rules().into_iter();
        let found = found.filter(|v| {
            let is_region = |o: &u32| page.objects[*o as usize].kind.contains("Region");
            v.text.contains("Clearance Constraint") && v.objects.iter().any(is_region)
        });
        found.map(|v| v.text).collect::<Vec<_>>()
    };
    let (old, new) = (problems(&before), problems(&after));
    assert!(
        new.len() <= old.len(),
        "{name}: {} instead of {}: {new:#?}",
        new.len(),
        old.len()
    );
    // And nothing became disconnected.
    let missing = |page: &Page| {
        page.check_rules()
            .iter()
            .filter(|v| v.text.contains("Un-Routed"))
            .count()
    };
    assert!(missing(&after) <= missing(&before), "{name}");

    let package = |bytes: Vec<u8>| altium_io::Package::open(bytes).unwrap();
    let original = package(bytes);
    editor.undo().unwrap();
    assert_eq!(
        package(editor.to_bytes().unwrap()).contents().streams,
        original.contents().streams
    );
}

#[test]
fn usb2can_matches() {
    compare("USB2CAN.PcbDoc", 0.99);
}

#[test]
fn odrive_matches() {
    compare("PCB.PcbDoc", 0.99);
}

#[test]
fn four_layers_match() {
    compare("MAX5719 Breakout.PcbDoc", 0.995);
    compare("VCOCXO Breakout.PcbDoc", 0.995);
}

#[test]
fn isolated_sides_match() {
    compare("SPI Isolator.PcbDoc", 0.995);
    compare("USB Power Adapter.PcbDoc", 0.99);
}

#[test]
fn a_new_polygon_makes_way_for_tracks() {
    let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let request = Request {
        from: [1000.0, 200.0],
        to: [1000.0, 800.0],
        layer: 1,
        net: None,
        width: 10.0,
        conflicts: Conflicts::Ignore,
        slanted_first: false,
        corners: Default::default(),
        via: None,
        replaces: None,
        boundaries: false,
    };
    let none = Clipboard::default();
    board.apply(0, &Edit::Route { request }, &none).unwrap();
    let item = NewItem {
        kind: ItemKind::PolygonPour,
        points: vec![
            [500.0, 0.0],
            [1500.0, 0.0],
            [1500.0, 1000.0],
            [500.0, 1000.0],
        ],
        motions: Vec::new(),
        fields: vec![("Layer".to_owned(), Value::Choice(1))],
    };
    let preview = board
        .preview(0, &Edit::Place { item: item.clone() }, &none)
        .unwrap();
    assert!(preview.scene.layers.iter().any(|l| !l.shapes.is_empty()));
    let outcome = board.apply(0, &Edit::Place { item }, &none).unwrap();
    let page = board.pages()[0].clone();
    let copper = regions(&page);
    assert_eq!((copper.len(), outcome.objects.len()), (1, 1));
    // The track and 10 mil around it stay free.
    let hole = std::f64::consts::PI * 15.0f64.powi(2) + 600.0 * 30.0;
    let area = size(&poured(&copper, None, 1));
    assert!((area - (1_000_000.0 - hole)).abs() < 40.0, "{area}");
    // On the other layer nothing is in the way.
    let to_bottom = Edit::Set {
        objects: outcome.objects,
        record: None,
        key: "Layer".to_owned(),
        value: Value::Choice(32),
    };
    board.apply(0, &to_bottom, &none).unwrap();
    let copper = regions(&board.pages()[0]);
    assert_eq!((copper.len(), copper[0].layers), (1, 1 << 31));
    assert!((size(&poured(&copper, None, 1 << 31)) - 1_000_000.0).abs() < 1.0);
}

#[test]
fn a_cutout_stays_free_once_the_polygon_is_repoured() {
    const SIDE: f64 = 1000.0;
    let square = |[x, y]: [f64; 2], side: f64| {
        vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]]
    };
    let item = |kind, points, layer| NewItem {
        kind,
        points,
        motions: Vec::new(),
        fields: vec![("Layer".to_owned(), Value::Choice(layer))],
    };
    let none = Clipboard::default();
    // On the polygon's layer, on all layers, and on another one.
    for (layer, cut) in [(1, true), (74, true), (32, false)] {
        let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
        let polygon = item(ItemKind::PolygonPour, square([500.0, 0.0], SIDE), 1);
        board
            .apply(0, &Edit::Place { item: polygon }, &none)
            .unwrap();
        let area = |board: &Editor| size(&poured(&regions(&board.pages()[0]), None, 1));
        let whole = area(&board);
        assert!((whole - SIDE * SIDE).abs() < 1.0, "{whole}");

        let before = board.to_bytes().unwrap();
        let cutout = item(
            ItemKind::PolygonCutout,
            square([700.0, 200.0], 300.0),
            layer,
        );
        let placed = board
            .apply(0, &Edit::Place { item: cutout }, &none)
            .unwrap();
        let page = board.pages()[0].clone();
        let object = &page.objects[placed.objects[0] as usize];
        assert_eq!((object.kind, object.net), ("Polygon Pour Cutout", None));
        // As in Altium, nothing changes before the polygon is poured again.
        assert_eq!(area(&board), whole);

        let repour = Edit::Repour { objects: None };
        board.apply(0, &repour, &none).unwrap();
        let expected = if cut { whole - 300.0 * 300.0 } else { whole };
        let left = area(&board);
        assert!((left - expected).abs() < 1.0, "on layer {layer}: {left}");

        // It is the same after saving and opening, and goes away with undo.
        let saved = Editor::open("New.PcbDoc".as_ref(), board.to_bytes().unwrap());
        assert_eq!(area(&saved.unwrap().unwrap()), left);
        board.undo().unwrap();
        board.undo().unwrap();
        assert_eq!(
            common::streams(board.to_bytes().unwrap()),
            common::streams(before)
        );
    }
}

/// Their rules have settings of their own for pads through the board, pads on one side, and vias.
#[test]
fn newer_boards_match() {
    compare("EL6905.PcbDoc", 0.99);
    compare("BG0250TG.PcbDoc", 0.985);
    // Three of its polygons touch their pads all over, though no rule asks for it any more.
    compare("DD2090_4CAM_FFC.PcbDoc", 0.98);
}
