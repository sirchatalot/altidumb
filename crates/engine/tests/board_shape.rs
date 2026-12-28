//! Gives real boards other shapes.

mod common;

use common::{changed, check_lists, place, streams};
use engine::{Clipboard, Edit, Editor, ItemKind, Value};

fn boards() -> Vec<std::path::PathBuf> {
    let mut paths = common::libraries("PcbDoc");
    let again = ["CaseV2", "CaseV3", "45attempt", "Blank4L", "Blank6L"];
    paths.retain(|p| !again.iter().any(|a| p.to_string_lossy().contains(a)));
    paths
}

/// The area of the board as it is drawn, by filling a raster of points.
fn size(editor: &Editor) -> [f64; 2] {
    let page = &editor.pages()[0];
    // Not the lines for connections, which reach parts that are outside now.
    let board = page.scene.layers.iter().filter(|l| l.id == 0);
    let board = board.flat_map(|l| &l.shapes);
    let areas = board
        .filter(|s| s.object == scene::NO_OBJECT)
        .map(|s| s.bounds());
    let whole = areas.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, s| {
        [
            b[0].min(s[0]),
            b[1].min(s[1]),
            b[2].max(s[2]),
            b[3].max(s[3]),
        ]
    });
    [
        f64::from(whole[2] - whole[0]),
        f64::from(whole[3] - whole[1]),
    ]
}

#[test]
fn a_board_gets_a_drawn_shape() {
    let none = Clipboard::default();
    for path in boards() {
        let (bytes, mut editor) = common::open(&path);
        let original = streams(bytes);
        let points = vec![
            [1000.0, 1000.0],
            [3500.0, 1000.0],
            [3500.0, 2200.0],
            [1800.0, 2800.0],
            [1000.0, 2800.0],
        ];
        let shape = Edit::BoardShape {
            objects: Vec::new(),
            points,
        };
        editor.apply(0, &shape, &none).unwrap();
        let [width, height] = size(&editor);
        assert!(
            (width - 2500.0).abs() < 1.0 && (height - 1800.0).abs() < 1.0,
            "{width} {height}"
        );
        let after = streams(editor.to_bytes().unwrap());
        check_lists(&after).unwrap();
        let mut differ = changed(&original, &after);
        if !editor.pages()[0].planes().is_empty() {
            // Planes follow the edge: the tracks and arcs along it, and the outlines of their parts.
            let own = ["Arcs6", "Tracks6", "Polygons6", "PrimitiveGuids"];
            differ.retain(|path| !own.iter().any(|o| path.starts_with(&format!("/{o}/"))));
            let far = |at: &[f64; 2]| at[0] > 3500.0 || at[1] > 2800.0;
            let parts = editor.pages()[0].planes();
            assert!(!parts.iter().any(|p| p.outline.iter().any(far)));
        }
        assert_eq!(
            differ,
            ["/Board6/Data", "/BoardRegions/Data"],
            "{}",
            path.display()
        );
        editor.undo().unwrap();
        assert!(streams(editor.to_bytes().unwrap()) == original);
    }
}

#[test]
fn a_board_gets_the_shape_of_tracks_and_arcs() {
    let none = Clipboard::default();
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let mut draw = |kind, points: &[[f64; 2]]| {
        let mut edit = place(kind, points);
        if let Edit::Place { item } = &mut edit {
            item.fields.push(("Layer".to_owned(), Value::Choice(57)));
        }
        editor.apply(0, &edit, &none).unwrap();
    };
    // A rectangle with one round corner, not drawn in order.
    draw(ItemKind::Track, &[[2000.0, 1000.0], [5000.0, 1000.0]]);
    draw(ItemKind::Track, &[[2000.0, 3000.0], [2000.0, 1000.0]]);
    draw(ItemKind::Track, &[[2000.0, 3000.0], [4500.0, 3000.0]]);
    draw(ItemKind::Track, &[[5000.0, 2500.0], [5000.0, 1000.0]]);
    draw(
        ItemKind::Arc,
        &[
            [4500.0, 2500.0],
            [5000.0, 2500.0],
            [5000.0, 2500.0],
            [4500.0, 3000.0],
        ],
    );
    let page = editor.pages()[0].clone();
    let lines: Vec<u32> = ["Track", "Arc"]
        .iter()
        .flat_map(|k| common::objects(&page, k))
        .collect();
    assert_eq!(lines.len(), 5);
    let shape = |objects: &[u32]| Edit::BoardShape {
        objects: objects.to_vec(),
        points: Vec::new(),
    };
    editor.apply(0, &shape(&lines), &none).unwrap();
    assert_eq!(size(&editor).map(f64::round), [3000.0, 2000.0]);
    let fields = altium_io::Package::open(editor.to_bytes().unwrap()).unwrap();
    let fields = fields.records("/Board6/Data").unwrap().items[0]
        .params()
        .unwrap();
    let arcs = (0..5).filter(|i| fields.get(&format!("KIND{i}")).as_deref() == Some("1"));
    assert_eq!(arcs.count(), 1);
    // With a side missing it isn't a shape.
    let before = streams(editor.to_bytes().unwrap());
    assert!(editor.apply(0, &shape(&lines[1..]), &none).is_err());
    assert!(streams(editor.to_bytes().unwrap()) == before);
}
