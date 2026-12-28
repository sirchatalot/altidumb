//! Smart Paste: signals become other objects, and copies stand in rows and columns.

mod common;

use engine::{
    Clipboard, Edit, Editor, Increment, ItemKind, NewItem, PasteArray, PasteAs, PortWidth,
    SignalNames, SmartPaste, SortOrder, Value,
};

fn how(paste_as: PasteAs) -> SmartPaste {
    SmartPaste {
        kinds: vec!["Net Label".to_owned(), "Port".to_owned()],
        lines: Vec::new(),
        paste_as,
        sort: SortOrder::Location,
        names: SignalNames::Keep,
        port_width: PortWidth::Default,
        wire_length: 300.0,
        array: None,
    }
}

fn sheet() -> Editor {
    Editor::create("New.SchDoc".as_ref()).unwrap()
}

fn place(editor: &mut Editor, kind: ItemKind, at: [f64; 2], key: &str, name: &str) {
    let item = NewItem {
        kind,
        points: vec![at, [at[0] + 500.0, at[1]]],
        motions: Vec::new(),
        fields: vec![(key.to_owned(), Value::Text(name.to_owned()))],
    };
    let none = Clipboard::default();
    editor.apply(0, &Edit::Place { item }, &none).unwrap();
}

/// Kinds, names and places of everything on a sheet, from the top.
fn there(editor: &Editor) -> Vec<(&'static str, String, [i64; 2])> {
    let page = editor.pages()[0].clone();
    let bounds = common::bounds(&page);
    let objects = page.objects.iter().zip(bounds);
    let mut all: Vec<_> = objects
        .filter_map(|(o, b)| Some((o.kind, o.name.clone(), b?)))
        .map(|(k, n, b)| (k, n, [b[0].round() as i64, b[1].round() as i64]))
        .collect();
    // Letters reach down by different amounts.
    all.sort_by_key(|(_, _, [x, y])| (-(y + 25) / 50, *x));
    all
}

fn names(editor: &Editor, kind: &str) -> Vec<String> {
    let all = there(editor).into_iter().filter(|(k, ..)| *k == kind);
    all.map(|(_, name, _)| name).collect()
}

/// Four labels, copied from a sheet.
fn copied() -> Clipboard {
    let mut from = sheet();
    for (i, name) in ["D1", "CLK", "D0", "A[0..1]"].iter().enumerate() {
        let at = [1000.0, 3000.0 - 100.0 * i as f64];
        place(&mut from, ItemKind::NetLabel, at, "Text", name);
    }
    let page = from.pages()[0].clone();
    let labels = common::objects(&page, "Net Label");
    assert_eq!(labels.len(), 4);
    let clipboard = from.copy(0, &labels).unwrap();
    let contents = clipboard.contents();
    assert!(
        contents
            .iter()
            .all(|c| c.kind == "Net Label" && c.is_signal)
    );
    clipboard
}

fn pasted(clipboard: &Clipboard, how: SmartPaste) -> Editor {
    let mut editor = sheet();
    let motions = Vec::new();
    let edit = Edit::SmartPaste { how, motions };
    let done = editor.apply(0, &edit, clipboard).unwrap();
    assert!(!done.objects.is_empty());
    editor
}

#[test]
fn labels_become_ports_and_text() {
    let clipboard = copied();
    let editor = pasted(&clipboard, how(PasteAs::Ports));
    assert_eq!(names(&editor, "Port"), ["D1", "CLK", "D0", "A[0..1]"]);
    assert!(names(&editor, "Net Label").is_empty());

    let sorted = SmartPaste {
        sort: SortOrder::AlphaNumeric,
        names: SignalNames::ExpandBuses,
        ..how(PasteAs::TextStrings)
    };
    let editor = pasted(&clipboard, sorted);
    assert_eq!(
        names(&editor, "Text String"),
        ["A0", "A1", "CLK", "D0", "D1"]
    );

    let grouped = SmartPaste {
        names: SignalNames::GroupLowerFirst,
        ..how(PasteAs::NetLabels)
    };
    let editor = pasted(&clipboard, grouped);
    assert_eq!(names(&editor, "Net Label"), ["D[0..1]", "CLK", "A[0..1]"]);

    let editor = pasted(&clipboard, how(PasteAs::TextFrame));
    let frames = common::objects(&editor.pages()[0], "Text Frame");
    assert_eq!(frames.len(), 1);

    // Lines of text from elsewhere are signals too.
    let lines = SmartPaste {
        lines: vec!["TX".to_owned(), " RX ".to_owned(), String::new()],
        ..how(PasteAs::NetLabels)
    };
    let editor = pasted(&Clipboard::default(), lines);
    assert_eq!(names(&editor, "Net Label"), ["TX", "RX"]);
}

/// The label has to be on the wire, and the wire on the port, or it is only a drawing.
#[test]
fn ports_with_labels_are_connected() {
    let editor = pasted(&copied(), how(PasteAs::PortsAndLabels));
    let page = editor.pages()[0].clone();
    assert_eq!(common::objects(&page, "Wire").len(), 3);
    assert_eq!(common::objects(&page, "Bus").len(), 1);
    for name in ["D1", "CLK", "D0"] {
        let net = page.nets.iter().find(|n| n.name == name);
        let kinds = net.unwrap().objects.iter();
        let kinds: Vec<_> = kinds.map(|o| page.objects[*o as usize].kind).collect();
        for kind in ["Port", "Wire", "Net Label"] {
            assert!(kinds.contains(&kind), "{name}: {kinds:?}");
        }
    }
}

#[test]
fn copies_stand_in_rows_and_count_on() {
    let mut from = sheet();
    place(
        &mut from,
        ItemKind::NetLabel,
        [1000.0, 1000.0],
        "Text",
        "D07",
    );
    let labels = common::objects(&from.pages()[0], "Net Label");
    let clipboard = from.copy(0, &labels).unwrap();
    let array = |increment, remove_zeros| SmartPaste {
        array: Some(PasteArray {
            columns: 2,
            rows: 3,
            spacing: [500.0, -100.0],
            increment,
            step: 1,
            remove_zeros,
        }),
        ..how(PasteAs::Themselves)
    };
    let across = pasted(&clipboard, array(Increment::HorizontalFirst, false));
    assert_eq!(
        names(&across, "Net Label"),
        ["D07", "D08", "D09", "D10", "D11", "D12"]
    );
    let down = pasted(&clipboard, array(Increment::VerticalFirst, true));
    assert_eq!(
        names(&down, "Net Label"),
        ["D7", "D10", "D8", "D11", "D9", "D12"]
    );
    let places: Vec<_> = there(&down).into_iter().map(|(_, _, at)| at).collect();
    let [x, y] = places[0];
    assert!((places[1][1] - y).abs() <= 5);
    assert!((places[1][0] - x - 500).abs() <= 5 && (places[2][1] - y + 100).abs() <= 5);

    // Parts count on as well, and undo gives back the sheet.
    let path = common::libraries("SchDoc");
    let path = path.iter().find(|p| p.ends_with("Power.SchDoc")).unwrap();
    let (bytes, mut editor) = common::open(path);
    let page = editor.pages()[0].clone();
    let part = common::objects(&page, "Part");
    let ends = |o: &&u32| {
        page.objects[**o as usize]
            .name
            .ends_with(|c: char| c.is_ascii_digit())
    };
    let part = *part.iter().find(ends).unwrap();
    let clipboard = editor.copy(0, &[part]).unwrap();
    let mut how = array(Increment::HorizontalFirst, false);
    how.kinds = vec!["Part".to_owned()];
    let motions = Vec::new();
    editor
        .apply(0, &Edit::SmartPaste { how, motions }, &clipboard)
        .unwrap();
    let after = editor.pages()[0].clone();
    let old = &page.objects[part as usize].name;
    let start = old.trim_end_matches(|c: char| c.is_ascii_digit());
    let number: u32 = old[start.len()..].parse().unwrap();
    for by in 0..6 {
        let name = format!("{start}{}", number + by);
        assert!(
            after
                .objects
                .iter()
                .any(|o| o.kind == "Part" && o.name == name),
            "{name}"
        );
    }
    editor.undo().unwrap();
    assert_eq!(
        common::streams(editor.to_bytes().unwrap()),
        common::streams(bytes)
    );
}
