//! How sheets and symbols are drawn can be set in Preferences. The files stay as they are.

mod common;

use engine::{Editor, ItemKind, Page, SheetDisplay, Value};

/// What a page shows, such that two can be compared. Title blocks can have the time, which is left out.
fn drawn(page: &Page) -> Vec<String> {
    let is_time = |text: &str| {
        let numbers: Vec<_> = text.split(':').collect();
        numbers.len() == 3
            && numbers
                .iter()
                .all(|n| n.len() == 2 && n.parse::<u8>().is_ok())
    };
    let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
    let shapes = shapes.filter(|s| !page.object(s.object).is_some_and(|o| is_time(&o.name)));
    let mut all: Vec<_> = shapes
        .map(|s| format!("{} {:?} {:?}", s.object, s.color, s.bounds()))
        .collect();
    let words = page.scene.words.iter().filter(|w| !is_time(&w.text));
    all.extend(words.map(|w| format!("{} {:?}", w.text, w.at)));
    all.sort();
    all
}

/// Every setting changes some sheet, and taking it back restores all of them. Nothing has to be saved.
#[test]
fn each_setting_changes_sheets_and_can_be_taken_back() {
    let usual = SheetDisplay::default();
    let settings = [
        (
            "crossovers",
            SheetDisplay {
                cross_overs: true,
                ..usual
            },
        ),
        (
            "pin direction",
            SheetDisplay {
                pin_direction: false,
                ..usual
            },
        ),
        (
            "entry direction",
            SheetDisplay {
                sheet_entry_direction: false,
                ..usual
            },
        ),
        (
            "port direction",
            SheetDisplay {
                port_direction: false,
                ..usual
            },
        ),
        (
            "free ports",
            SheetDisplay {
                unconnected_left_to_right: false,
                ..usual
            },
        ),
        (
            "harness color",
            SheetDisplay {
                harness_color: false,
                ..usual
            },
        ),
        (
            "pin designators",
            SheetDisplay {
                pin_designators: false,
                ..usual
            },
        ),
        (
            "designator margin",
            SheetDisplay {
                designator_margin: [100.0, 30.0],
                ..usual
            },
        ),
        (
            "name margin",
            SheetDisplay {
                name_margin: [0.0, 30.0],
                ..usual
            },
        ),
    ];
    let mut differ = [0; 9];
    let mut sheets = 0;
    for path in common::files_in("more/titan", "SchDoc")
        .iter()
        .chain(&common::files_in("oak", "SchDoc"))
    {
        let (bytes, mut editor) = common::open_as_it_is(path);
        let mut draw = |display: &SheetDisplay| {
            editor.set_display(*display).unwrap();
            drawn(&editor.pages()[0])
        };
        for (i, (name, display)) in settings.iter().enumerate() {
            let before = draw(&usual);
            differ[i] += usize::from(draw(display) != before);
            assert!(draw(&usual) == before, "{name} in {}", path.display());
        }
        assert!(!editor.is_modified());
        assert!(editor.to_bytes().unwrap() == bytes, "{}", path.display());
        sheets += 1;
    }
    println!("{differ:?} of {sheets} sheets");
    assert!(sheets > 15);
    // No sample has a port that isn't connected and has a type. The test below has one.
    let without_effect: Vec<_> = (0..9).filter(|i| differ[*i] == 0).collect();
    assert_eq!(without_effect, [4]);
}

/// An input that isn't connected points to the right, or to the left without the setting.
#[test]
fn free_ports_point_to_the_right() {
    let mut editor = Editor::create("Ports.SchDoc".as_ref()).unwrap();
    let mut port = common::place(ItemKind::Port, &[[2000.0, 3000.0], [3000.0, 3000.0]]);
    if let engine::Edit::Place { item } = &mut port {
        item.fields.push(("IOType".into(), Value::Choice(2)));
    }
    editor
        .apply(0, &port, &engine::Clipboard::default())
        .unwrap();
    // Where the outline reaches the middle of the port's height: at a point, and nowhere at a flat end.
    let points = |editor: &Editor| {
        let page = &editor.pages()[0];
        let object = common::objects(page, "Port")[0];
        let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
        let areas = shapes
            .filter(|s| s.object == object)
            .filter_map(|s| s.as_triangle());
        let corners: Vec<_> = areas.flatten().collect();
        [2000.0, 3000.0].map(|x| {
            corners
                .iter()
                .any(|p| (p[0] - x).abs() < 1.0 && (p[1] - 3000.0).abs() < 1.0)
        })
    };
    assert_eq!(points(&editor), [false, true]);
    let display = SheetDisplay {
        unconnected_left_to_right: false,
        ..SheetDisplay::default()
    };
    editor.set_display(display).unwrap();
    assert_eq!(points(&editor), [true, false]);
}

/// Margins move the texts of pins by what was added, and nothing else.
#[test]
fn margins_move_the_texts_of_pins() {
    let mut editor = Editor::create("Symbols.SchLib".as_ref()).unwrap();
    let clipboard = engine::Clipboard::default();
    let mut pin = common::place(ItemKind::Pin, &[[0.0, 0.0]]);
    if let engine::Edit::Place { item } = &mut pin {
        item.fields
            .push(("Designator".into(), Value::Text("17".into())));
        item.fields
            .push(("Name".into(), Value::Text("RESET".into())));
    }
    editor.apply(0, &pin, &clipboard).unwrap();
    let place = |editor: &Editor, text: &str| {
        let pages = editor.pages();
        let word = pages[0].scene.words.iter().find(|w| w.text == text);
        word.map(|w| w.at)
    };
    let before = ["17", "RESET"].map(|text| place(&editor, text).unwrap());
    let display = SheetDisplay {
        designator_margin: [100.0, 30.0],
        name_margin: [60.0, 0.0],
        ..SheetDisplay::default()
    };
    editor.set_display(display).unwrap();
    let after = ["17", "RESET"].map(|text| place(&editor, text).unwrap());
    let moved = |i: usize| [0, 1].map(|axis| (after[i][axis] - before[i][axis]).abs().round());
    assert_eq!([moved(0), moved(1)], [[20.0, 30.0], [10.0, 0.0]]);
    // Designators move up, away from the line of the pin.
    assert!(after[0][1] > before[0][1]);

    // What else is shown of a library doesn't take the settings back.
    let shown = engine::Shown {
        texts: true,
        ..editor.shown()
    };
    editor.show(shown).unwrap();
    assert_eq!(place(&editor, "17"), Some(after[0]));
    editor
        .set_display(SheetDisplay {
            pin_designators: false,
            ..display
        })
        .unwrap();
    assert_eq!(
        (place(&editor, "17"), place(&editor, "RESET")),
        (None, Some(after[1]))
    );
}

/// The names of kinds that Preferences sends are those that sheets have.
#[test]
fn kinds_can_be_left_out_of_a_copy() {
    let mut editor = Editor::create("Copies.SchDoc".as_ref()).unwrap();
    for (kind, points) in [
        (ItemKind::NoErc, &[[1000.0, 1000.0]][..]),
        (ItemKind::ParameterSet, &[[2000.0, 1000.0]]),
        (ItemKind::Note, &[[3000.0, 1000.0], [4000.0, 2000.0]]),
        (ItemKind::Wire, &[[5000.0, 1000.0], [6000.0, 1000.0]]),
    ] {
        let edit = common::place(kind, points);
        editor
            .apply(0, &edit, &engine::Clipboard::default())
            .unwrap();
    }
    let page = editor.pages()[0].clone();
    let one = |kind| common::objects(&page, kind)[0];
    let extras = ["No ERC", "Parameter Set", "Note"].map(one).to_vec();
    let all = [extras.clone(), vec![one("Wire")]].concat();
    let kinds = ["No ERC", "Parameter Set", "Note"].map(str::to_owned);
    assert_eq!(page.without_kinds(all.clone(), &kinds), [one("Wire")]);
    assert_eq!(page.without_kinds(all.clone(), &kinds[..1]), all[1..]);
    assert_eq!(page.without_kinds(all.clone(), &[]), all);
    assert_eq!(page.without_kinds(extras.clone(), &kinds), extras);
}
