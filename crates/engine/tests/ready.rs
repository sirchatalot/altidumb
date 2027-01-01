//! The list before a board is ordered: it is quiet about boards that were made, and finds what goes wrong.

mod common;

use common::rules::is_about_a_font;

use engine::{Clipboard, Document, Edit, Editor, Motion, Page, Value, Verdict};

/// What isn't fine, with how bad it is.
fn complaints(page: &Page) -> Vec<(&'static str, Verdict)> {
    let list = page.readiness().advice.into_iter();
    let bad = list.filter(|line| line.verdict != Verdict::Fine);
    bad.map(|line| (line.what, line.verdict)).collect()
}

#[test]
fn finished_boards_have_little_to_look_at() {
    let more = common::files_in("more", "PcbDoc").into_iter();
    let files: Vec<_> = common::libraries("PcbDoc")
        .into_iter()
        .chain(more)
        .collect();
    let mut boards = 0;
    for (name, expected) in [
        ("pci_104.PcbDoc", &[][..]),
        ("003-00004.PcbDoc", &[]),
        // Some copper labels lie outside the board. Two texts are mirrored.
        (
            "PiMX8MP_r0.3.PcbDoc",
            &[
                ("Copper outside the board", Verdict::Look),
                ("Texts", Verdict::Look),
            ],
        ),
        // Its designer left texts of the silkscreen too close to each other.
        ("USB2CAN.PcbDoc", &[("Design rules", Verdict::Look)]),
    ] {
        let path = files.iter().find(|p| p.ends_with(name)).unwrap();
        let page = &Document::open(path).unwrap().pages[0];
        let mut found = complaints(page);
        if name == "003-00004.PcbDoc" {
            // Two texts in copper are in Corbel. They are too close where that font is installed, as on Windows.
            let wrong = page.check_rule_set(engine::RuleSet::Batch).into_iter();
            let wrong = wrong.filter(|v| v.rule != "UnRoutedNet" && !is_about_a_font(page, v));
            let wrong: Vec<_> = wrong.map(|v| v.text).collect();
            assert!(wrong.is_empty(), "{name}: {wrong:#?}");
            found.retain(|(what, _)| *what != "Design rules");
        }
        assert_eq!(found, expected, "{name}");
        if name == "PiMX8MP_r0.3.PcbDoc" {
            let outside = page
                .readiness()
                .advice
                .into_iter()
                .find(|a| a.what == "Copper outside the board")
                .unwrap();
            assert!(!outside.objects.is_empty());
            assert!(
                outside
                    .objects
                    .iter()
                    .all(|&o| page.objects[o as usize].kind == "Text")
            );
        }
        let order = page.readiness().order;
        let names: Vec<_> = order.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names[..4],
            ["Width", "Height", "Copper layers", "Thickness"],
            "{name}"
        );
        assert!(names.contains(&"Smallest hole") && names.contains(&"Narrowest track"));
        boards += 1;
    }
    assert_eq!(boards, 4);
}

fn is_text(kind: &str) -> bool {
    matches!(kind, "Text" | "String")
}

#[test]
fn each_mistake_has_its_line() {
    let none = Clipboard::default();
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("pci_104.PcbDoc"))
        .unwrap();
    let (_, mut board) = common::open(path);
    let page = board.pages()[0].clone();
    assert!(complaints(&page).is_empty());
    let find = |wanted: &dyn Fn(u32, &engine::Object) -> bool| {
        let all = page.objects.iter().enumerate();
        let mut own = all.filter(|(_, o)| o.record.is_some());
        let found = own.find(|(i, o)| wanted(*i as u32, o));
        found.unwrap_or_else(|| panic!("nothing like that")).0 as u32
    };
    let mut check = |edit: Edit, what: &'static str, verdict: Verdict| {
        board.apply(0, &edit, &none).unwrap();
        let page = board.pages()[0].clone();
        let list = page.readiness().advice;
        let line = list.iter().find(|line| line.what == what);
        let line = line.unwrap_or_else(|| panic!("no line about {what}"));
        assert_eq!(line.verdict, verdict, "{}", line.text);
        assert!(
            line.objects
                .iter()
                .all(|o| (*o as usize) < page.objects.len())
        );
        board.undo().unwrap();
        (line.text.clone(), line.objects.len())
    };

    // The only track between two pads.
    let own_net = |net: Option<u32>| net.map_or(0, |n| page.nets[n as usize].objects.len());
    let track = find(&|_, o| o.kind == "Track" && o.owner.is_none() && own_net(o.net) == 3);
    let gone = Edit::Delete {
        objects: vec![track],
    };
    let (text, ends) = check(gone, "Connections", Verdict::Wrong);
    assert_eq!(text, "1 connection is missing, in 1 net.");
    assert!(ends >= 2);

    // A part beside the board.
    let part = find(&|i, o| o.kind == "Component" && page.members(i).len() > 2);
    let away = Edit::Transform {
        objects: vec![part],
        motions: vec![Motion::Move {
            by: [20_000.0, 0.0],
        }],
        side: false,
        keep: false,
    };
    let (text, objects) = check(away, "Parts", Verdict::Look);
    assert!(text.contains(&page.objects[part as usize].name), "{text}");
    assert_eq!(objects, 1);

    // Two parts with one name.
    let set = |object: u32, key: &str, value: Value| Edit::Set {
        objects: vec![object],
        record: None,
        key: key.to_owned(),
        value,
    };
    let other = find(&|i, o| o.kind == "Component" && i != part);
    let name = page.objects[other as usize].name.clone();
    // The name is a text of its own.
    let label = find(&|_, o| o.kind == "Designator" && o.owner == Some(part));
    let twice = set(label, "Text", Value::Text(name.clone()));
    let (text, objects) = check(twice, "Designators", Verdict::Look);
    assert_eq!(
        (text, objects),
        (format!("Missing or there twice: {name}."), 2)
    );

    // A text that can only be read in a mirror.
    let is_on_top = |i: u32| {
        let layer = page.scene.layers.iter().find(|l| l.id == 33);
        layer.is_some_and(|l| l.shapes.iter().any(|s| s.object == i))
    };
    let text =
        find(&|i, o| o.owner.is_none() && is_on_top(i) && o.name.len() > 2 && is_text(o.kind));
    let (text, _) = check(
        set(text, "Mirrored", Value::Flag(true)),
        "Texts",
        Verdict::Look,
    );
    assert_eq!(text, "1 text is the wrong way around.");
}

#[test]
fn a_new_board_is_fine() {
    let board = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let page = &board.pages()[0];
    assert!(complaints(page).is_empty(), "{:?}", complaints(page));
    // Nothing on it yet, so there are no holes to ask for.
    assert!(
        page.readiness()
            .order
            .iter()
            .all(|(name, _)| *name != "Smallest hole")
    );
}
