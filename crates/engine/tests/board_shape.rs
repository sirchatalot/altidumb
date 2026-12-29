//! Gives real boards other shapes.

mod common;

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;

use common::{changed, check_lists, place, streams};
use engine::{BorderChange, Clipboard, Edit, Editor, ItemKind, Motion, Value};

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
    common::check_all(&boards(), |path| {
        let (bytes, mut editor) = common::open(path);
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
        Ok(())
    });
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

/// The regions of a board as Altium wrote them: their bytes, and what they say.
fn regions(bytes: &[u8]) -> Vec<(Vec<u8>, String)> {
    let mut found = Vec::new();
    let mut rest = bytes;
    while let [11, a, b, c, d, more @ ..] = rest {
        let (record, next) = more.split_at(u32::from_le_bytes([*a, *b, *c, *d]) as usize);
        let length = u32::from_le_bytes(record[18..22].try_into().unwrap()) as usize;
        let text = String::from_utf8_lossy(&record[22..22 + length]);
        found.push((record.to_vec(), text.trim_end_matches('\0').to_owned()));
        rest = next;
    }
    found
}

fn points(record: &[u8], text: &str) -> Vec<[f64; 2]> {
    let start = 22 + text.len() + 1;
    let count = u32::from_le_bytes(record[start..start + 4].try_into().unwrap()) as usize;
    let values = record[start + 4..].as_chunks::<8>().0;
    let values: Vec<f64> = values
        .iter()
        .map(|v| f64::from_le_bytes(*v) / 1e4)
        .collect();
    values.as_chunks::<2>().0[..count].to_vec()
}

/// The area of the board without its holes, from what is drawn in 3D.
fn area(editor: &Editor) -> f64 {
    let solid = editor.pages()[0].solid();
    let triangles = solid.board.triangles.as_chunks::<6>().0;
    let all = triangles.iter().map(|t| {
        let t = t.map(f64::from);
        ((t[2] - t[0]) * (t[5] - t[1]) - (t[4] - t[0]) * (t[3] - t[1])).abs() / 2.0
    });
    all.sum()
}

#[test]
fn cutouts_are_written_as_altium_does() {
    let none = Clipboard::default();
    let (same, boards_with) = (AtomicUsize::new(0), AtomicUsize::new(0));
    // Only those that have some.
    let has_some = |path: &std::path::PathBuf| {
        let bytes = std::fs::read(path).unwrap();
        editor_has_holes(&streams(bytes))
    };
    let paths: Vec<_> = boards().into_iter().filter(has_some).collect();
    common::check_all(&paths, |path| {
        let (bytes, mut editor) = common::open(path);
        let original = streams(bytes);
        let all = &original["/Regions6/Data"];
        let is_cutout = |(_, text): &(Vec<u8>, String)| text.contains("|ISBOARDCUTOUT=TRUE|");
        let own: Vec<_> = regions(all).into_iter().filter(is_cutout).collect();
        // Those of a component have a link to it.
        let own: Vec<_> = own
            .into_iter()
            .filter(|(r, _)| r[7..9] == [0xFF; 2])
            .collect();
        boards_with.fetch_add(usize::from(!own.is_empty()), Relaxed);
        for (record, text) in own {
            let ring = points(&record, &text);
            let edit = place(ItemKind::BoardCutout, &ring);
            let outcome = editor.apply(0, &edit, &none).unwrap();
            let page = editor.pages()[0].clone();
            let new = &page.objects[outcome.objects[0] as usize];
            assert_eq!(new.kind, "Board Cutout");
            let after = streams(editor.to_bytes().unwrap());
            check_lists(&after).unwrap();
            // Altium marks those that came from arcs.
            let plain = |text: &str| {
                let fields = text.split('|').filter(|f| !f.starts_with("UNIONINDEX="));
                fields
                    .collect::<Vec<_>>()
                    .join("|")
                    .replace("SHAPEBASED=TRUE", "SHAPEBASED=FALSE")
            };
            let (made, words) = regions(&after["/Regions6/Data"]).pop().unwrap();
            assert_eq!(plain(&words), plain(&text), "{}", path.display());
            assert_eq!(made[..18], record[..18]);
            let far = points(&made, &words);
            assert_eq!(far.len(), ring.len());
            assert!(
                far.iter()
                    .zip(&ring)
                    .all(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3)
            );
            let twin = regions(&after["/ShapeBasedRegions6/Data"]).pop().unwrap();
            assert_eq!((twin.1, &twin.0[..18]), (words, &made[..18]));
            editor.undo().unwrap();
            same.fetch_add(1, Relaxed);
        }
        assert!(streams(editor.to_bytes().unwrap()) == original);
        Ok(())
    });
    println!("{same:?} cutouts on {boards_with:?} boards");
    assert!(same.into_inner() > 25 && boards_with.into_inner() >= 3);
}

#[test]
fn holes_can_be_cut_and_changed() {
    let none = Clipboard::default();
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let shape = Edit::BoardShape {
        objects: Vec::new(),
        points: vec![[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]],
    };
    editor.apply(0, &shape, &none).unwrap();
    assert!((area(&editor) - 12e6).abs() < 10.0);
    let square = [
        [1000.0, 1000.0],
        [2000.0, 1000.0],
        [2000.0, 1500.0],
        [1000.0, 1500.0],
    ];
    let hole = editor
        .apply(0, &place(ItemKind::BoardCutout, &square), &none)
        .unwrap();
    assert!((area(&editor) - 11.5e6).abs() < 10.0);
    // One of its corners, by its handle.
    let handles = editor.handles(0, hole.objects[0]);
    let corner = handles.iter().position(|h| *h == [2000.0, 1500.0]).unwrap();
    let edit = Edit::Reshape {
        object: hole.objects[0],
        handle: corner,
        to: [2000.0, 2000.0],
    };
    editor.apply(0, &edit, &none).unwrap();
    assert!((area(&editor) - 11.25e6).abs() < 10.0);
    // A round one, from a circle that was drawn.
    let circle = place(ItemKind::FullCircle, &[[3000.0, 1000.0], [3400.0, 1000.0]]);
    let circle = editor.apply(0, &circle, &none).unwrap();
    let edit = Edit::BoardCutout {
        objects: circle.objects,
    };
    let round = editor.apply(0, &edit, &none).unwrap();
    let left = 11.25e6 - std::f64::consts::PI * 400.0 * 400.0;
    assert!((area(&editor) - left).abs() < 1000.0, "{}", area(&editor));
    let edit = Edit::Delete {
        objects: round.objects,
    };
    editor.apply(0, &edit, &none).unwrap();
    assert!((area(&editor) - 11.25e6).abs() < 10.0);
    // And all of it is there again after saving.
    let again = Editor::open("New.PcbDoc".as_ref(), editor.to_bytes().unwrap());
    assert!((area(&again.unwrap().unwrap()) - 11.25e6).abs() < 10.0);
}

/// The area inside a ring of points.
fn inside(ring: &[[f64; 2]]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    let twice = ring
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1]);
    twice.sum::<f64>().abs() / 2.0
}

#[test]
fn borders_can_be_changed_by_their_handles() {
    let none = Clipboard::default();
    let count = AtomicUsize::new(0);
    common::check_all(&boards(), |path| {
        let (bytes, mut editor) = common::open(path);
        let original = streams(bytes);
        let name = path.display();
        let handles = editor.border().unwrap();
        assert!(handles.len() >= 4 && handles.len() % 2 == 0, "{name}");
        let sides = handles.len() / 2;
        // Every change is tried, and one of them is made.
        let after = |change: BorderChange| editor.border_after(&change).unwrap();
        let motions = |motions: &[Motion]| BorderChange::Transform {
            motions: motions.to_vec(),
        };
        let around = [1000.0, 1000.0];
        let same = after(motions(&[]));
        let size = inside(&same);
        let moved = after(motions(&[Motion::Move {
            by: [250.0, -130.0],
        }]));
        assert_eq!(moved.len(), same.len());
        for (a, b) in same.iter().zip(&moved) {
            let off = (b[0] - a[0] - 250.0).hypot(b[1] - a[1] + 130.0);
            assert!(off < 0.01, "{name}: {a:?} and {b:?}");
        }
        let turn = Motion::Turn {
            quarters: 1,
            around,
        };
        let turned = after(motions(&[turn, Motion::FlipX { around }]));
        assert!((inside(&turned) - size).abs() < 1e-3 * size, "{name}");
        // A corner on a straight side changes nothing about the area, and one less does.
        let is_straight = |n: usize| {
            let (a, b) = (handles[n], handles[(n + 1) % sides]);
            let half = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            (half[0] - handles[sides + n][0]).hypot(half[1] - handles[sides + n][1]) < 1e-6
        };
        let straight = (0..sides).find(|n| is_straight(*n)).unwrap();
        let handle = sides + straight;
        let split = after(BorderChange::Split {
            handle,
            to: handles[handle],
        });
        assert_eq!(split.len(), same.len() + 1, "{name}");
        assert!((inside(&split) - size).abs() < 1.0, "{name}");
        if sides > 3 {
            let fewer = after(BorderChange::Remove { handle: 1 });
            assert!(fewer.len() < same.len(), "{name}");
        }
        // Its place is exact, and all other corners stay.
        let to = [handles[0][0] - 77.0, handles[0][1] - 55.0];
        let change = BorderChange::Reshape { handle: 0, to };
        editor.apply(0, &Edit::Border { change }, &none).unwrap();
        let reshaped = editor.border().unwrap();
        assert!(
            (reshaped[0][0] - to[0]).hypot(reshaped[0][1] - to[1]) < 1e-3,
            "{name}"
        );
        assert_eq!(reshaped[1..sides], handles[1..sides], "{name}");
        let saved = editor.to_bytes().unwrap();
        let now = streams(saved.clone());
        check_lists(&now).unwrap();
        if editor.pages()[0].planes().is_empty() {
            assert_eq!(
                changed(&original, &now),
                ["/Board6/Data", "/BoardRegions/Data"],
                "{name}"
            );
        }
        let again = Editor::open(path, saved).unwrap().unwrap();
        assert_eq!(again.border().unwrap(), reshaped, "{name}");
        editor.undo().unwrap();
        assert!(streams(editor.to_bytes().unwrap()) == original, "{name}");
        count.fetch_add(1, Relaxed);
        Ok(())
    });
    println!("{count:?} boards");
    assert!(count.into_inner() > 12);
}

fn editor_has_holes(streams: &common::Streams) -> bool {
    let all = streams
        .get("/Regions6/Data")
        .map(|b| regions(b))
        .unwrap_or_default();
    all.iter()
        .any(|(_, text)| text.contains("|ISBOARDCUTOUT=TRUE|"))
}
