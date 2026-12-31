//! What keepouts keep out: chosen, checked, routed around and poured around.

mod common;

use engine::copper::Copper;
use engine::{
    Clipboard, Conflicts, DesignRule, Document, Edit, Editor, ItemKind, NewItem, Page, Request,
    Value, ViaSize,
};

const EVERYTHING: [&str; 5] = [
    "KeepoutVias",
    "KeepoutTracks",
    "KeepoutCopper",
    "KeepoutSmdPads",
    "KeepoutThPads",
];

fn square([x, y]: [f64; 2], side: f64) -> Vec<[f64; 2]> {
    vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]]
}

fn item(kind: ItemKind, points: Vec<[f64; 2]>, layer: i32) -> NewItem {
    NewItem {
        kind,
        points,
        fields: vec![("Layer".to_owned(), Value::Choice(layer))],
        motions: Vec::new(),
    }
}

fn keepout(kind: ItemKind, points: Vec<[f64; 2]>, layer: i32) -> NewItem {
    let mut item = item(kind, points, layer);
    item.fields.push(("Keepout".to_owned(), Value::Flag(true)));
    item
}

fn place(board: &mut Editor, item: NewItem, clipboard: &Clipboard) -> u32 {
    let done = board.apply(0, &Edit::Place { item }, clipboard).unwrap();
    done.objects[0]
}

fn set(board: &mut Editor, object: u32, key: &str, on: bool) {
    let edit = Edit::Set {
        objects: vec![object],
        record: None,
        key: key.to_owned(),
        value: Value::Flag(on),
    };
    board.apply(0, &edit, &Clipboard::default()).unwrap();
}

/// The boxes that Properties has ticked.
fn ticked(page: &Page, object: u32) -> Vec<String> {
    let sections = page.properties_of(&[object]);
    let own = sections
        .iter()
        .filter(|s| s.title == "Keepout Restrictions");
    let rows = own.flat_map(|s| &s.rows);
    let on = rows.filter(|r| r.value == Value::Flag(true));
    on.map(|r| r.field.as_ref().unwrap().key.clone()).collect()
}

fn wall(kind: ItemKind) -> Vec<[f64; 2]> {
    match kind {
        ItemKind::Track => vec![[1000.0, 0.0], [1000.0, 1000.0]],
        ItemKind::Fill => vec![[995.0, 0.0], [1005.0, 1000.0]],
        _ => vec![
            [995.0, 0.0],
            [1005.0, 0.0],
            [1005.0, 1000.0],
            [995.0, 1000.0],
        ],
    }
}

/// Kinds of objects on the wall, and the box that keeps each of them out.
fn intruders() -> [(NewItem, &'static str); 5] {
    let mut via = item(ItemKind::Via, vec![[1000.0, 100.0]], 74);
    via.fields.clear();
    let mut hole = item(ItemKind::Pad, vec![[1000.0, 500.0]], 74);
    hole.fields
        .push(("HoleSize".to_owned(), Value::Length(20.0)));
    [
        (via, EVERYTHING[0]),
        (
            item(ItemKind::Track, vec![[900.0, 200.0], [1100.0, 200.0]], 1),
            EVERYTHING[1],
        ),
        (
            item(ItemKind::Fill, vec![[900.0, 300.0], [1100.0, 320.0]], 1),
            EVERYTHING[2],
        ),
        (item(ItemKind::Pad, vec![[1000.0, 400.0]], 1), EVERYTHING[3]),
        (hole, EVERYTHING[4]),
    ]
}

/// The objects that the check finds in keepouts.
fn caught(page: &Page) -> Vec<u32> {
    let found = page.check_rules().into_iter();
    let own = found.filter(|v| v.rule == "Clearance" && v.text.contains("Between Keepout"));
    let mut own: Vec<_> = own.map(|v| v.objects[1]).collect();
    own.sort_unstable();
    own
}

#[test]
fn each_box_keeps_one_kind_of_thing_out() {
    let none = Clipboard::default();
    for kind in [ItemKind::Track, ItemKind::Fill, ItemKind::Region] {
        for layer in [1, 56] {
            let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
            for (item, _) in intruders() {
                place(&mut board, item, &none);
            }
            assert!(caught(&board.pages()[0]).is_empty());
            let wall = place(&mut board, keepout(kind, wall(kind), layer), &none);
            // Objects are listed by kind, so they are found again by their record.
            let record = board.pages()[0].objects[wall as usize].record;
            let find = |board: &Editor| {
                let page = board.pages()[0].clone();
                let at = page.objects.iter().position(|o| o.record == record);
                (page, at.unwrap() as u32)
            };
            let (page, own) = find(&board);
            assert_eq!(ticked(&page, own), EVERYTHING, "{kind:?} on {layer}");
            assert_eq!(caught(&page).len(), 5, "{kind:?} on {layer}");

            // Without one of them, all others are still kept out, and the file says so.
            for (i, key) in EVERYTHING.iter().enumerate() {
                set(&mut board, own, key, false);
                let saved = Editor::open("New.PcbDoc".as_ref(), board.to_bytes().unwrap());
                let (page, own) = find(&saved.unwrap().unwrap());
                let left: Vec<_> = EVERYTHING.iter().filter(|k| *k != key).collect();
                assert_eq!(ticked(&page, own).iter().collect::<Vec<_>>(), left);
                let kinds: Vec<_> = caught(&page)
                    .iter()
                    .map(|o| {
                        let object = &page.objects[*o as usize];
                        let has_hole = page.properties_of(&[*o]).iter().any(|s| {
                            let mut rows = s.rows.iter();
                            rows.any(|r| r.name == "Hole Size" && r.value != Value::Length(0.0))
                        });
                        match object.kind {
                            "Via" => 0,
                            "Track" => 1,
                            "Fill" => 2,
                            "Pad" if !has_hole => 3,
                            _ => 4,
                        }
                    })
                    .collect();
                let mut kinds = kinds;
                kinds.sort_unstable();
                let expected: Vec<_> = (0..5).filter(|k| *k != i).collect();
                assert_eq!(kinds, expected, "{kind:?} on {layer} without {key}");
                set(&mut board, own, key, true);
            }
        }
    }
}

/// What Altium stored as checked has nothing in a keepout. One finished board has copper near one, but no list.
#[test]
fn finished_boards_have_nothing_in_keepouts() {
    let mut boards = 0;
    for path in common::libraries("PcbDoc") {
        let document = Document::open(&path).unwrap();
        let count = caught(&document.pages[0]).len();
        let is_known = path.ends_with("Port Deployable Solar Panel.PcbDoc");
        assert_eq!(count, if is_known { 2 } else { 0 }, "{}", path.display());
        boards += 1;
    }
    assert!(boards >= 29, "{boards}");
}

#[test]
fn routes_only_heed_what_keeps_them_out() {
    let none = Clipboard::default();
    let request = |to: [f64; 2], via| Request {
        from: [500.0, 500.0],
        to,
        layer: 1,
        net: None,
        width: 10.0,
        conflicts: Conflicts::Stop,
        slanted_first: false,
        corners: Default::default(),
        via,
        replaces: None,
        boundaries: false,
    };
    let size = ViaSize {
        diameter: 50.0,
        hole: 28.0,
    };
    for (key, tracks, vias) in [
        ("KeepoutCopper", false, false),
        ("KeepoutTracks", true, false),
        ("KeepoutVias", false, true),
    ] {
        let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
        let points = wall(ItemKind::Track);
        let own = place(&mut board, keepout(ItemKind::Track, points, 1), &none);
        set(&mut board, own, key, false);
        let page = board.pages()[0].clone();
        assert_eq!(page.route(&request([1500.0, 500.0], None)).reached, tracks);
        // The track ends before the wall, but its via would be in it.
        let near = page.route(&request([975.0, 500.0], Some(size)));
        assert_eq!(
            (near.reached, near.via),
            (true, vias),
            "without {key}: {near:?}"
        );
    }
}

fn poured(page: &Page) -> f64 {
    let area = |ring: &[[f64; 2]]| {
        let next = ring.iter().cycle().skip(1);
        let sides = ring.iter().zip(next);
        (sides.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0).abs()
    };
    let is_poured = |c: &Copper| page.polygon_of(c.object).is_some();
    let pieces = page.copper().iter().filter(|&x| is_poured(x)).cloned();
    let own =
        |c: Copper| area(&c.outline.points) - c.outline.holes.iter().map(|h| area(h)).sum::<f64>();
    pieces.map(own).sum()
}

/// With the preference on, polygons follow keepouts, cutouts and the board's shape, and undo is one step.
#[test]
fn polygons_follow_what_limits_them() {
    let repouring = Clipboard::default().repouring(true);
    let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let shape = |side: f64| Edit::BoardShape {
        objects: Vec::new(),
        points: square([0.0, 0.0], side),
    };
    board.apply(0, &shape(3000.0), &repouring).unwrap();
    let polygon = item(ItemKind::PolygonPour, square([500.0, 500.0], 1000.0), 1);
    place(&mut board, polygon, &repouring);
    let whole = poured(&board.pages()[0]);
    assert!((whole - 1e6).abs() < 1.0, "{whole}");

    let hole = square([900.0, 900.0], 200.0);
    let limits = [
        // The rules of a new board ask for 10 mil around it.
        (keepout(ItemKind::Region, hole.clone(), 1), 220.0 * 220.0),
        (keepout(ItemKind::Region, hole.clone(), 56), 220.0 * 220.0),
        (keepout(ItemKind::Region, hole.clone(), 32), 0.0),
        (
            item(ItemKind::PolygonCutout, hole.clone(), 1),
            200.0 * 200.0,
        ),
        (item(ItemKind::PolygonCutout, hole, 74), 200.0 * 200.0),
    ];
    for (item, gone) in limits {
        let what = format!("{item:?}");
        let own = place(&mut board, item, &repouring);
        let left = poured(&board.pages()[0]);
        // Corners may be round.
        assert!((whole - gone - left).abs() < 150.0, "{what}: {left}");
        let delete = Edit::Delete { objects: vec![own] };
        board.apply(0, &delete, &repouring).unwrap();
        let again = poured(&board.pages()[0]);
        assert!((again - whole).abs() < 1.0, "{what}: {again}");
        board.undo().unwrap();
        assert_eq!(poured(&board.pages()[0]), left);
        board.undo().unwrap();
        assert_eq!(poured(&board.pages()[0]), whole);
    }

    // The edge goes through it, and then around it again.
    let edge = DesignRule {
        position: None,
        kind: "BoardOutlineClearance".to_owned(),
        name: "Edge".to_owned(),
        comment: String::new(),
        unique_id: String::new(),
        enabled: true,
        priority: 1,
        scopes: ["All".to_owned(), "All".to_owned()],
        fields: vec![("GAP".to_owned(), Value::Length(10.0))],
    };
    let rules = [board.rules().unwrap(), vec![edge]].concat();
    board.apply(0, &Edit::Rules { rules }, &repouring).unwrap();
    board.apply(0, &shape(1000.0), &repouring).unwrap();
    let cut = whole - poured(&board.pages()[0]);
    // Copper stays 10 mil away from the edge on both sides, for 500 mil up and 500 mil across.
    assert!((cut - 20_000.0).abs() < 200.0, "{cut}");
    board.apply(0, &shape(3000.0), &repouring).unwrap();
    let again = poured(&board.pages()[0]);
    assert!((again - whole).abs() < 1.0, "{again}");
}
