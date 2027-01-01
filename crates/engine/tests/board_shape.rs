//! Gives real boards other shapes.

mod common;

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;

use common::{changed, check_lists, place, streams};
use engine::{
    BorderChange, Clipboard, Edit, Editor, ItemKind, Motion, Object, OutlineTracks, Stance,
    StepModel, Value,
};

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

#[test]
fn borders_can_be_cut_and_extended() {
    let none = Clipboard::default();
    let count = AtomicUsize::new(0);
    common::check_all(&boards(), |path| {
        let (bytes, mut editor) = common::open(path);
        let original = streams(bytes);
        let name = path.display();
        let handles = editor.border().unwrap();
        let sides = handles.len() / 2;
        let size = inside(
            &editor
                .border_after(&BorderChange::Transform {
                    motions: Vec::new(),
                })
                .unwrap(),
        );
        // The longest straight side gets a tongue, 20 mil to each side of its middle and 30 mil out.
        let end = |n: usize| handles[n % sides];
        let long = |n: &usize| {
            let (a, b) = (end(*n), end(n + 1));
            let half = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let off = (half[0] - handles[sides + n][0]).hypot(half[1] - handles[sides + n][1]);
            (off < 1e-6).then_some((b[0] - a[0]).hypot(b[1] - a[1]))
        };
        let side = (0..sides)
            .max_by(|a, b| long(a).partial_cmp(&long(b)).unwrap())
            .unwrap();
        let length = long(&side).unwrap();
        let (a, b) = (end(side), end(side + 1));
        let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        let middle = handles[sides + side];
        let at = |far: f64, out: f64| {
            [
                middle[0] + along[0] * far + along[1] * out,
                middle[1] + along[1] * far - along[0] * out,
            ]
        };
        for out in [30.0, -30.0] {
            let points = vec![at(20.0, 0.0), at(20.0, out), at(-20.0, out), at(-20.0, 0.0)];
            let change = BorderChange::Replace { points };
            let new = inside(&editor.border_after(&change).unwrap());
            // Which way is out depends on which way the border goes.
            assert!(
                ((new - size).abs() - 1200.0).abs() < 0.1,
                "{name}: {}",
                new - size
            );
            editor.apply(0, &Edit::Border { change }, &none).unwrap();
            let border = editor.border().unwrap();
            assert_eq!(border.len() / 2, sides + 4, "{name}");
            let saved = editor.to_bytes().unwrap();
            check_lists(&streams(saved.clone())).unwrap();
            let again = Editor::open(path, saved).unwrap().unwrap();
            assert_eq!(again.border().unwrap(), border, "{name}");
            editor.undo().unwrap();
        }
        assert!(streams(editor.to_bytes().unwrap()) == original, "{name}");
        count.fetch_add(1, Relaxed);
        Ok(())
    });
    assert!(count.into_inner() > 12);
}

#[test]
fn a_rounded_corner_is_an_arc_in_the_file() {
    let none = Clipboard::default();
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let shape = Edit::BoardShape {
        objects: Vec::new(),
        points: vec![[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]],
    };
    editor.apply(0, &shape, &none).unwrap();
    let change = BorderChange::Cut {
        handle: 2,
        to: [4200.0, 3000.0],
        size: 250.0,
        round: true,
    };
    // The corner was moved first, so its angle isn't a right one any more.
    editor.apply(0, &Edit::Border { change }, &none).unwrap();
    let fields = fields_of(&streams(editor.to_bytes().unwrap()));
    let arcs: Vec<_> = (0..6)
        .filter(|i| fields.get(&format!("KIND{i}")).as_deref() == Some("1"))
        .collect();
    assert_eq!(arcs, [2]);
    let radius = fields.get("R2").unwrap();
    let radius: f64 = radius.trim_end_matches("mil").parse().unwrap();
    assert!((radius - 250.0).abs() < 0.001);
    // The arc touches the top side, and its center is a radius below.
    let center: f64 = fields
        .get("CY2")
        .unwrap()
        .trim_end_matches("mil")
        .parse()
        .unwrap();
    assert!((center - 2750.0).abs() < 0.001);
}

fn editor_has_holes(streams: &common::Streams) -> bool {
    let all = streams
        .get("/Regions6/Data")
        .map(|b| regions(b))
        .unwrap_or_default();
    all.iter()
        .any(|(_, text)| text.contains("|ISBOARDCUTOUT=TRUE|"))
}

/// A flexible board with four bending lines, the only one among the samples.
fn flexible_board() -> std::path::PathBuf {
    let all = common::files_in("more/pi-mx8", "PcbDoc").into_iter();
    let mut own = all.filter(|p| p.to_string_lossy().contains("BRIDGE_FPC"));
    own.next().unwrap()
}

/// The record of the board's only region, and what it says.
fn region_of(streams: &common::Streams) -> (Vec<u8>, String) {
    regions(&streams["/BoardRegions/Data"]).pop().unwrap()
}

/// The corners behind the points of a region: a mark for arcs, positions with the radius, and angles.
fn round_corners(record: &[u8], text: &str) -> Vec<(u8, Vec<i32>, [f64; 2])> {
    let start = 22 + text.len() + 1;
    let count = u32::from_le_bytes(record[start..start + 4].try_into().unwrap()) as usize;
    let rest = &record[start + 4 + 16 * count..];
    let corners = rest[4..].as_chunks::<37>().0;
    assert_eq!(
        u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize + 1,
        corners.len()
    );
    let read = |c: &[u8; 37]| {
        let whole = c[1..21].as_chunks::<4>().0.iter();
        let angle = |at: usize| f64::from_le_bytes(c[at..at + 8].try_into().unwrap());
        let whole = whole.map(|v| i32::from_le_bytes(*v)).collect();
        (c[0], whole, [angle(21), angle(29)])
    };
    corners.iter().map(read).collect()
}

fn fields_of(streams: &common::Streams) -> altium_io::Params {
    let bytes = &streams["/Board6/Data"];
    let layout = altium_io::Layout::of("/Board6/Data", false).unwrap();
    let records = altium_io::Records::parse(layout, bytes).unwrap();
    records.items[0].params().unwrap()
}

/// All values of a field that a record can have more than once.
fn every(streams: &common::Streams, key: &str) -> Vec<String> {
    let bytes = &streams["/Board6/Data"][4..];
    let own = bytes.split(|b| *b == b'|' || *b == 0);
    let own = own.filter_map(|p| p.strip_prefix(key.as_bytes())?.strip_prefix(b"="));
    own.map(|v| String::from_utf8_lossy(v).into_owned())
        .collect()
}

/// The board says everything about its region twice, and once more in compressed text. All of it has to agree.
fn check_copies(streams: &common::Streams) {
    use base64::Engine;
    use std::io::Read;
    for key in ["BENDINGLINECOUNT", "BENDINGLINE0", "BENDINGLINE1"] {
        let all = every(streams, key);
        assert!(all.len() == 2 && all[0] == all[1], "{key}: {all:?}");
    }
    assert_eq!(every(streams, "BENDINGLINE4").len(), 0);
    let packed = every(streams, "USERDEFINEDBOARDREGION0");
    assert!(packed.len() == 2 && packed[0] == packed[1]);
    let packed = base64::engine::general_purpose::STANDARD.decode(&packed[0]);
    let mut text = Vec::new();
    let mut unpacked = flate2::read::ZlibDecoder::new(&packed.as_ref().unwrap()[..]);
    unpacked.read_to_end(&mut text).unwrap();
    let region = altium_io::Params::parse(&text);
    let board = fields_of(streams);
    let mut count = 0;
    while region.has(&format!("VX{count}")) {
        for name in ["KIND", "VX", "VY", "CX", "CY", "SA", "EA", "R"] {
            let key = format!("{name}{count}");
            let wanted = board.get(&key).map(|v| v.trim().to_owned());
            assert_eq!(region.get(&key), wanted, "{key}");
        }
        count += 1;
    }
    let wanted = count.to_string();
    assert_eq!(region.get("MAINCONTOURVERTEXCOUNT"), Some(wanted));
    assert!(board.has(&format!("VX{count}")) && !board.has(&format!("VX{}", count + 1)));
    let next = region
        .keys()
        .skip_while(|k| *k != format!("R{}", count - 1));
    assert_eq!(next.take(2).last().as_deref(), Some("V7_LAYER"));
}

#[test]
fn regions_say_what_bends() {
    let (bytes, editor) = common::open(&flexible_board());
    let all = editor.regions().unwrap();
    assert_eq!(all.len(), 1);
    let region = &all[0];
    assert_eq!(region.name, "Default Layer Stack Region");
    assert_eq!(region.stack.as_deref(), Some("Flex"));
    assert!(region.is_flexible);
    let names: Vec<_> = region.bends.iter().map(|b| b.name.as_str()).collect();
    let wanted = [
        "Bending Line 1",
        "Bending Line 2",
        "Bending Line 3",
        "Bending Line 4",
    ];
    assert_eq!(names, wanted);
    let first = &region.bends[0];
    assert_eq!((first.angle, first.radius), (-90.0, 51.1811));
    assert_eq!(first.from, [3499.8437, 6105.1179]);
    // A quarter of a circle.
    assert!((first.width - 51.1811 * std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    // The region has them from its corner, which has to be the same places.
    let (_, text) = region_of(&streams(bytes));
    let least = |axis: usize| {
        let values = region.outline.iter().map(|p| p[axis]);
        values.fold(f64::MAX, f64::min)
    };
    for (i, bend) in region.bends.iter().enumerate() {
        let start = format!("|BENDINGLINE{i}=");
        let own = text.split_once(&start).unwrap().1;
        let own = own.split('|').next().unwrap();
        let own: Vec<f64> = own.split(';').map(|v| v.parse().unwrap()).collect();
        let ends = [bend.from[0], bend.from[1], bend.to[0], bend.to[1]];
        for (axis, (own, end)) in own[3..].iter().zip(ends).enumerate() {
            assert!((own / 1e4 + least(axis % 2) - end).abs() < 0.001);
        }
    }
    // Other boards have one region that doesn't bend.
    let mut others = 0;
    for path in boards() {
        let all = common::open(&path).1.regions().unwrap();
        assert_eq!(all.len(), 1, "{}", path.display());
        assert!(!all[0].is_flexible && all[0].stack.is_some() && all[0].bends.is_empty());
        others += 1;
    }
    assert!(others > 12);
}

#[test]
fn a_flexible_board_keeps_what_bends() {
    let none = Clipboard::default();
    let path = flexible_board();
    let (bytes, mut editor) = common::open(&path);
    let original = streams(bytes);
    let before = editor.regions().unwrap().remove(0);
    let (record, text) = region_of(&original);
    let corners = round_corners(&record, &text);
    check_copies(&original);
    // A corner on a straight side, a little further out. Nothing else moves.
    let handles = editor.border().unwrap();
    let side = handles.len() / 2;
    let lowest = (side..2 * side).min_by(|a, b| handles[*a][1].total_cmp(&handles[*b][1]));
    let handle = lowest.unwrap();
    let to = [handles[handle][0], handles[handle][1] - 40.0];
    let change = BorderChange::Split { handle, to };
    editor.apply(0, &Edit::Border { change }, &none).unwrap();
    let now = streams(editor.to_bytes().unwrap());
    check_copies(&now);
    let (record, text) = region_of(&now);
    let more = round_corners(&record, &text);
    assert_eq!(more.len(), corners.len() + 1);
    let same = more.iter().filter(|c| {
        corners.iter().any(|old| {
            let near = |(a, b): (&i32, &i32)| (a - b).abs() <= 2;
            let angles = c.2.iter().zip(&old.2);
            c.0 == old.0
                && c.1.iter().zip(&old.1).all(near)
                && angles.into_iter().all(|(a, b)| (a - b).abs() < 1e-3)
        })
    });
    // The side that was split belonged to a corner, and there is a new one.
    assert_eq!(same.count(), more.len() - 1);
    assert_eq!(editor.regions().unwrap()[0].bends, before.bends);
    // The corner of the region is lower now, so its own list has other numbers.
    let first = text.split_once("|BENDINGLINE0=").unwrap().1;
    let first: Vec<_> = first.split(';').collect();
    let lower = first[4].parse::<i32>().unwrap() - 1_110_240;
    assert!((lower - 400_000).abs() < 10, "{lower}");
    let names = |fields: &altium_io::Params| fields.keys().collect::<Vec<_>>();
    let bends = |fields: &altium_io::Params| fields.get("BENDINGLINE3");
    let (old, new) = (fields_of(&original), fields_of(&now));
    assert_eq!(bends(&old), bends(&new));
    assert_eq!(names(&new).len(), names(&old).len() + 8);
    editor.undo().unwrap();

    // Moved and turned, the lines are at the same places of the board.
    let motions = vec![
        Motion::Move {
            by: [-1000.0, 250.0],
        },
        Motion::Turn {
            quarters: 1,
            around: [0.0, 0.0],
        },
    ];
    let change = BorderChange::Transform { motions };
    editor.apply(0, &Edit::Border { change }, &none).unwrap();
    let after = editor.regions().unwrap().remove(0);
    for (old, new) in before.bends.iter().zip(&after.bends) {
        for (a, b) in [(old.from, new.from), (old.to, new.to)] {
            let wanted = [-(a[1] + 250.0), a[0] - 1000.0];
            assert!((wanted[0] - b[0]).hypot(wanted[1] - b[1]) < 0.001);
        }
        assert_eq!((old.angle, old.radius), (new.angle, new.radius));
    }
    let saved = editor.to_bytes().unwrap();
    check_copies(&streams(saved.clone()));
    let again = Editor::open(&path, saved).unwrap().unwrap();
    assert_eq!(again.regions().unwrap()[0], after);
    editor.undo().unwrap();

    // Without the part of the board that they are on, they are gone from both lists.
    let points = vec![
        [3257.0, 6000.0],
        [4200.0, 6000.0],
        [4200.0, 6700.0],
        [3257.0, 6700.0],
    ];
    let shape = Edit::BoardShape {
        objects: Vec::new(),
        points,
    };
    editor.apply(0, &shape, &none).unwrap();
    let left = editor.regions().unwrap().remove(0).bends;
    assert_eq!(left.len(), 2);
    assert!(
        left.iter()
            .all(|b| b.from[1] == 6000.0 && b.to[1] == 6700.0)
    );
    let now = streams(editor.to_bytes().unwrap());
    check_copies(&now);
    let (record, text) = region_of(&now);
    assert!(text.contains("|BENDINGLINECOUNT=2|") && !text.contains("BENDINGLINE2="));
    assert_eq!(round_corners(&record, &text).len(), 5);
    editor.undo().unwrap();
    assert!(streams(editor.to_bytes().unwrap()) == original);
}

/// The ends of the tracks along the edges of planes, which nobody sees.
fn edges(streams: &common::Streams) -> Vec<Vec<i32>> {
    let layout = altium_io::Layout::of("/Tracks6/Data", false).unwrap();
    let records = altium_io::Records::parse(layout, &streams["/Tracks6/Data"]).unwrap();
    let all = records.items.iter().map(|r| &r.blocks[0].data);
    let own = all.filter(|d| d[5..7] == [0xFE, 0xFF]);
    let ends = own.map(|d| d[13..29].as_chunks::<4>().0.iter());
    ends.map(|e| e.map(|v| i32::from_le_bytes(*v)).collect())
        .collect()
}

/// How far two rings of points are apart at most, if they have as many.
fn apart(a: &[[f64; 2]], b: &[[f64; 2]]) -> f64 {
    assert_eq!(a.len(), b.len());
    let far = a
        .iter()
        .zip(b)
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]));
    far.fold(0.0, f64::max)
}

#[test]
fn boards_move_with_everything_on_them() {
    let none = Clipboard::default().repouring(true);
    let (count, pieces) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (along_planes, second) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let mut paths = boards();
    paths.push(flexible_board());
    common::check_all(&paths, |path| {
        // As it is, with teardrops.
        let (bytes, mut editor) = common::open_as_it_is(path);
        let original = streams(bytes);
        let name = path.display();
        let before = editor.pages()[0].clone();
        let border = editor.border().unwrap();
        let shift = Motion::Move {
            by: [1234.5, -678.9],
        };
        let quarter = Motion::Turn {
            quarters: 1,
            around: [1000.0, 2000.0],
        };
        for motions in [vec![shift], vec![shift, quarter]] {
            let is_turned = motions.len() == 2;
            let to = |at: [f64; 2]| {
                let [x, y] = [at[0] + 1234.5, at[1] - 678.9];
                match is_turned {
                    true => [1000.0 - (y - 2000.0), 2000.0 + (x - 1000.0)],
                    false => [x, y],
                }
            };
            let all = |points: &[[f64; 2]]| points.iter().map(|p| to(*p)).collect::<Vec<_>>();
            let edit = Edit::MoveBoard { motions };
            let shown = editor.preview(0, &edit, &none).unwrap();
            assert!(
                before.objects.is_empty() || !shown.hidden.is_empty(),
                "{name}"
            );
            editor.apply(0, &edit, &none).unwrap();
            assert!(
                apart(&all(&border), &editor.border().unwrap()) < 0.01,
                "{name}"
            );
            let after = editor.pages()[0].clone();
            // While it moves, nothing that goes along is shown at its old place.
            let (old, new) = (common::bounds(&before), common::bounds(&after));
            for (object, (a, b)) in old.iter().zip(&new).enumerate() {
                let Object { kind, record, .. } = &before.objects[object];
                let is_hidden = shown.hidden.contains(&(object as u32));
                // What a board in an array has beside its edge isn't known to belong to the array.
                let is_known = is_hidden || record.is_none();
                assert!(a == b || is_known, "{name}: {kind} {object}");
            }
            // Copper lettering beside the board stays there. The individual
            // outlines of a letter can come back in a different order after a turn.
            let board_bounds = engine::copper::Outline::line(border.clone(), 0.0).bounds();
            let mut unmatched = std::collections::HashMap::<u32, Vec<_>>::new();
            for piece in after.copper() {
                if matches!(
                    after.objects[piece.object as usize].kind,
                    "Text" | "Designator" | "Comment"
                ) {
                    unmatched
                        .entry(piece.object)
                        .or_default()
                        .push(piece.bounds);
                }
            }
            let (old, new) = (before.copper(), after.copper());
            assert_eq!(old.len(), new.len(), "{name}");
            for (a, b) in old.iter().zip(new) {
                let kind = before.objects[a.object as usize].kind;
                assert_eq!((a.object, a.net), (b.object, b.net), "{name}: {kind}");
                let [left, bottom, right, top] = a.bounds;
                let (one, other) = (to([left, bottom]), to([right, top]));
                let wanted = [
                    one[0].min(other[0]),
                    one[1].min(other[1]),
                    one[0].max(other[0]),
                    one[1].max(other[1]),
                ];
                if let Some(remaining) = unmatched.get_mut(&a.object) {
                    let wanted = if shown.hidden.contains(&a.object) {
                        wanted
                    } else {
                        assert!(
                            right < board_bounds[0]
                                || top < board_bounds[1]
                                || left > board_bounds[2]
                                || bottom > board_bounds[3],
                            "{name}: stationary copper text on board"
                        );
                        a.bounds
                    };
                    let matched = remaining
                        .iter()
                        .position(|bounds| (0..4).all(|i| (wanted[i] - bounds[i]).abs() < 0.05));
                    remaining.swap_remove(
                        matched.unwrap_or_else(|| panic!("{name}: missing letter at {wanted:?}")),
                    );
                    continue;
                }
                let off = (0..4).map(|i| (wanted[i] - b.bounds[i]).abs());
                let off = off.fold(0.0, f64::max);
                assert!(off < 0.05, "{name}: {kind} {:?} is {off} off", a.bounds);
            }
            assert!(unmatched.values().all(Vec::is_empty));
            pieces.fetch_add(old.len(), Relaxed);
            // So are parts of planes, and what the rule check says.
            let (old, new) = (before.planes(), after.planes());
            assert_eq!(old.len(), new.len(), "{name}");
            for (a, b) in old.iter().zip(&new) {
                assert_eq!((&a.net, a.polygon), (&b.net, b.polygon), "{name}");
                let size = inside(&a.outline);
                assert!((size - inside(&b.outline)).abs() < 1e-3 * size, "{name}");
            }
            let saved = editor.to_bytes().unwrap();
            if !is_turned {
                let (old, new) = (edges(&original), edges(&streams(saved.clone())));
                let by = |v: i32, i: usize| v + if i % 2 == 0 { 12_345_000 } else { -6_789_000 };
                let moved = |t: &Vec<i32>| t.iter().enumerate().map(|(i, v)| by(*v, i)).collect();
                assert_eq!(
                    old.iter().map(moved).collect::<Vec<Vec<i32>>>(),
                    new,
                    "{name}"
                );
                along_planes.fetch_add(old.len(), Relaxed);
                // Some boards have their outline a second time, with round corners.
                let corners = |streams: &common::Streams| {
                    let all = streams.get("/BoardRegions/Data").map(|b| regions(b));
                    let Some((record, text)) = all.and_then(|mut all| all.pop()) else {
                        return Vec::new();
                    };
                    let main = 22 + text.len() + 1 + 4 + 16 * points(&record, &text).len();
                    match record.len() > main {
                        true => round_corners(&record, &text),
                        false => Vec::new(),
                    }
                };
                let (old, new) = (corners(&original), corners(&streams(saved.clone())));
                assert_eq!(old.len(), new.len(), "{name}");
                for (a, b) in old.iter().zip(&new) {
                    let shifted: Vec<i32> = (0..2).map(|i| by(a.1[i], i)).collect();
                    assert_eq!((a.0, &shifted[..]), (b.0, &b.1[..2]), "{name}");
                    // Where there is no arc, nobody knows what its center says.
                    if a.0 != 0 {
                        let shifted: Vec<i32> = (0..2).map(|i| by(a.1[i + 2], i)).collect();
                        assert_eq!((&shifted[..], a.1[4]), (&b.1[2..4], b.1[4]), "{name}");
                    }
                }
                second.fetch_add(old.len(), Relaxed);
            }
            if check_lists(&original).is_ok() {
                check_lists(&streams(saved.clone())).unwrap();
            }
            assert!(Editor::open(path, saved).unwrap().is_some());
            editor.undo().unwrap();
            assert!(streams(editor.to_bytes().unwrap()) == original, "{name}");
        }
        // There and back again, the board says the same in every digit.
        for by in [[1234.5, -678.9], [-1234.5, 678.9]] {
            let motions = vec![Motion::Move { by }];
            editor
                .apply(0, &Edit::MoveBoard { motions }, &none)
                .unwrap();
        }
        let now = streams(editor.to_bytes().unwrap());
        assert!(now["/Board6/Data"] == original["/Board6/Data"], "{name}");
        count.fetch_add(1, Relaxed);
        Ok(())
    });
    println!("{pieces:?} pieces on {count:?} boards, {along_planes:?} tracks along planes");
    assert!(along_planes.into_inner() > 10 && second.into_inner() > 3);
    assert!(count.into_inner() > 13 && pieces.into_inner() > 20_000);
}

#[test]
fn what_is_beside_a_board_stays_when_it_moves() {
    let none = Clipboard::default();
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let shape = Edit::BoardShape {
        objects: Vec::new(),
        points: vec![[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]],
    };
    editor.apply(0, &shape, &none).unwrap();
    let inside = [[100.0, 100.0], [500.0, 100.0]];
    let over_the_edge = [[3900.0, 100.0], [4300.0, 100.0]];
    let beside = [[4100.0, 500.0], [4500.0, 500.0]];
    for line in [inside, over_the_edge, beside] {
        editor
            .apply(0, &place(ItemKind::Track, &line), &none)
            .unwrap();
    }
    // A frame around the board, all of one piece.
    let frame = place(ItemKind::FullCircle, &[[2000.0, 1500.0], [6000.0, 1500.0]]);
    let frame = editor.apply(0, &frame, &none).unwrap().objects[0];
    let place_of = |editor: &Editor| {
        let page = editor.pages()[0].clone();
        let bounds = common::bounds(&page);
        let tracks = common::objects(&page, "Track");
        let left: Vec<_> = tracks
            .iter()
            .map(|&t| bounds[t as usize].unwrap()[0].round())
            .collect();
        (left, bounds[frame as usize].unwrap()[0].round())
    };
    assert_eq!(place_of(&editor), (vec![95.0, 3895.0, 4095.0], -2005.0));
    // Mirrored around the middle of nothing in particular, which is possible without components.
    let motions = vec![
        Motion::Move { by: [50.0, 0.0] },
        Motion::FlipX { around: [0.0, 0.0] },
    ];
    editor
        .apply(0, &Edit::MoveBoard { motions }, &none)
        .unwrap();
    assert_eq!(place_of(&editor), (vec![-555.0, -4355.0, 4095.0], -2005.0));
    let border = editor.border().unwrap();
    assert!(border[..4].contains(&[-4050.0, 3000.0]));
    assert!(editor.undo().unwrap().is_some());
    assert_eq!(place_of(&editor), (vec![95.0, 3895.0, 4095.0], -2005.0));
    // With components it isn't.
    let (_, mut editor) = common::open(&boards()[0]);
    assert!(!common::objects(&editor.pages()[0], "Component").is_empty());
    let motions = vec![Motion::FlipX { around: [0.0, 0.0] }];
    let done = editor.apply(0, &Edit::MoveBoard { motions }, &none);
    assert!(done.unwrap_err().to_string().contains("mirrored"));
}

/// How far a point is from a ring of points.
fn off(ring: &[[f64; 2]], at: [f64; 2]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    let all = ring.iter().zip(next).map(|(a, b)| {
        let along = [b[0] - a[0], b[1] - a[1]];
        let square = along[0] * along[0] + along[1] * along[1];
        let part = (at[0] - a[0]) * along[0] + (at[1] - a[1]) * along[1];
        let part = (part / square.max(1e-12)).clamp(0.0, 1.0);
        (a[0] + along[0] * part - at[0]).hypot(a[1] + along[1] * part - at[1])
    });
    all.fold(f64::INFINITY, f64::min)
}

/// Whether a point is inside a ring, by how often a line from it to the right crosses it.
fn is_in(ring: &[[f64; 2]], at: [f64; 2]) -> bool {
    let next = ring.iter().cycle().skip(1);
    let crossed = ring.iter().zip(next).filter(|(a, b)| {
        let x = || a[0] + (at[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
        (a[1] > at[1]) != (b[1] > at[1]) && x() > at[0]
    });
    crossed.count() % 2 == 1
}

#[test]
fn tracks_go_along_the_shape_of_boards() {
    let none = Clipboard::default();
    let (centered, beside) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (refused, holes) = (AtomicUsize::new(0), AtomicUsize::new(0));
    common::check_all(&boards(), |path| {
        let (_, mut editor) = common::open(path);
        let name = path.file_name().unwrap().display();
        if editor.border().unwrap().is_empty() {
            return Ok(());
        }
        // As they are in the file. What is drawn has holes that overlap as one.
        let still = BorderChange::Transform {
            motions: Vec::new(),
        };
        let mut rings = vec![editor.border_after(&still).unwrap()];
        let cutouts = regions(&streams(editor.to_bytes().unwrap())["/Regions6/Data"]);
        let cutouts = cutouts
            .iter()
            .filter(|(_, t)| t.contains("ISBOARDCUTOUT=TRUE"));
        rings.extend(cutouts.map(|(record, text)| points(record, text)));
        for outside in [false, true] {
            let how = OutlineTracks {
                layer: 1,
                width: 12.0,
                cutouts: true,
                outside,
                replace: false,
            };
            let before = editor.pages()[0].objects.len();
            let done = editor.apply(0, &Edit::TraceShape { how }, &none);
            let Ok(done) = done else {
                assert!(outside, "{name}: {done:?}");
                assert!(done.unwrap_err().to_string().contains("tool"), "{name}");
                refused.fetch_add(1, Relaxed);
                continue;
            };
            let page = editor.pages()[0].clone();
            assert_eq!(page.objects.len(), before + done.objects.len(), "{name}");
            let new = page.copper().iter();
            let new: Vec<_> = new.filter(|c| done.objects.contains(&c.object)).collect();
            assert_eq!(new.len(), done.objects.len(), "{name}");
            let mut reached = 0.0;
            for piece in &new {
                assert!(piece.net.is_none() && piece.layers == 1, "{name}");
                assert_eq!(piece.outline.radius, 6.0, "{name}");
                let wanted = if outside { 6.0 } else { 0.0 };
                for &at in &piece.outline.points {
                    let far = rings.iter().map(|ring| (off(ring, at) - wanted).abs());
                    let least = far.fold(f64::INFINITY, f64::min);
                    // The rings have short sides in place of arcs.
                    assert!(least < 0.6, "{name}: {least} {wanted}");
                    if outside {
                        let is_on_board =
                            is_in(&rings[0], at) && !rings[1..].iter().any(|r| is_in(r, at));
                        assert!(!is_on_board, "{name}: {at:?} is on the board");
                    }
                }
                let ends = piece.outline.points.windows(2);
                let length: f64 = ends
                    .map(|p| (p[0][0] - p[1][0]).hypot(p[0][1] - p[1][1]))
                    .sum();
                reached += length;
            }
            // All the way around, not only a part of it.
            let around = |ring: &Vec<[f64; 2]>| {
                let next = ring.iter().cycle().skip(1);
                let sides = ring.iter().zip(next);
                sides
                    .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
                    .sum::<f64>()
            };
            let whole: f64 = rings.iter().map(around).sum();
            let slack = if outside { 0.25 } else { 0.001 };
            assert!(
                (reached / whole - 1.0).abs() < slack,
                "{name}: {reached} of {whole}"
            );
            holes.fetch_add(rings.len() - 1, Relaxed);
            let count = if outside { &beside } else { &centered };
            count.fetch_add(new.len(), Relaxed);
            let saved = editor.to_bytes().unwrap();
            assert!(Editor::open(path, saved).unwrap().is_some());
            editor.undo().unwrap();
        }
        Ok(())
    });
    println!("{centered:?} on the edge, {beside:?} beside, {holes:?} holes, {refused:?} refused");
    assert!(centered.into_inner() > 200 && beside.into_inner() > 200);
    assert!(holes.into_inner() > 10 && refused.into_inner() == 0);
}

#[test]
fn tracks_along_the_shape_replace_only_free_ones() {
    let none = Clipboard::default();
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let shape = Edit::BoardShape {
        objects: Vec::new(),
        points: vec![[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]],
    };
    editor.apply(0, &shape, &none).unwrap();
    let keepout = |width: f64| Edit::TraceShape {
        how: OutlineTracks {
            layer: 56,
            width,
            cutouts: true,
            outside: false,
            replace: true,
        },
    };
    let line = place(ItemKind::Track, &[[100.0, 100.0], [500.0, 100.0]]);
    editor.apply(0, &line, &none).unwrap();
    let count = |editor: &Editor| common::objects(&editor.pages()[0], "Track").len();
    let elsewhere = count(&editor);
    editor.apply(0, &keepout(10.0), &none).unwrap();
    assert_eq!(count(&editor), elsewhere + 4);
    // The four from before go, and the one on another layer stays.
    let done = editor.apply(0, &keepout(8.0), &none).unwrap();
    assert_eq!((count(&editor), done.objects.len()), (elsewhere + 4, 4));
    let page = &editor.pages()[0];
    let rows = page.properties(done.objects[0]).into_iter();
    let is_keepout = rows
        .flat_map(|s| s.rows)
        .any(|r| r.name.contains("Keepout"));
    assert!(is_keepout, "{:?}", page.properties(done.objects[0]));
    assert!(editor.apply(0, &keepout(0.0), &none).is_err());
}

#[test]
fn a_board_gets_the_shape_of_a_model() {
    let model = StepModel::read("Box.step", common::step_box().as_bytes()).unwrap();
    let clipboard = Clipboard::default().with_model(model);
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    // Its largest side is 2 by 1 mm when it lies, and 2 by 0.5 mm when it stands.
    for (rotation, size) in [
        ([0.0, 0.0, 0.0], [2.0, 1.0]),
        ([0.0, 0.0, 90.0], [1.0, 2.0]),
        ([90.0, 0.0, 0.0], [2.0, 0.5]),
    ] {
        let place = Edit::PlaceModel {
            stance: Stance {
                rotation,
                standoff: None,
            },
            motions: vec![Motion::Move { by: [300.0, 500.0] }],
        };
        let objects = editor.apply(0, &place, &clipboard).unwrap().objects;
        let shape = Edit::BoardShape {
            objects,
            points: Vec::new(),
        };
        editor.apply(0, &shape, &clipboard).unwrap();
        let border = editor.border().unwrap();
        let corners = &border[..border.len() / 2];
        assert_eq!(corners.len(), 4, "{corners:?}");
        let across = |axis: usize| {
            let all = || corners.iter().map(|c| c[axis]);
            (
                all().fold(f64::MAX, f64::min),
                all().fold(f64::MIN, f64::max),
            )
        };
        let (x, y) = (across(0), across(1));
        assert!((x.1 - x.0 - size[0] / 0.0254).abs() < 1e-2, "{x:?}");
        assert!((y.1 - y.0 - size[1] / 0.0254).abs() < 1e-2, "{y:?}");
        // Where the body is, not at the origin.
        assert!(x.1 >= 299.9 && x.0 <= 300.1 && y.1 >= 499.9 && y.0 <= 500.1);
    }
    // Leaning over, none of its sides is level.
    let place = Edit::PlaceModel {
        stance: Stance {
            rotation: [30.0, 20.0, 0.0],
            standoff: None,
        },
        motions: Vec::new(),
    };
    let objects = editor.apply(0, &place, &clipboard).unwrap().objects;
    let shape = Edit::BoardShape {
        objects,
        points: Vec::new(),
    };
    let refused = editor.apply(0, &shape, &clipboard).unwrap_err();
    assert!(refused.to_string().contains("flat face"));
}

/// The left, bottom, right and top of a model where it stands.
fn around(page: &engine::Page, id: &String, frame: [[f64; 3]; 4]) -> [f64; 4] {
    let (_, model) = page.models(std::slice::from_ref(id)).remove(0);
    let [x, y, z, middle] = frame;
    let to = |p: &[f32; 3]| {
        let p = p.map(f64::from);
        [0, 1].map(|i| middle[i] + p[0] * x[i] + p[1] * y[i] + p[2] * z[i])
    };
    let points = model.patches.iter().flat_map(|p| &p.points).map(to);
    let none = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    points.fold(none, |b, [x, y]| {
        [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
    })
}

#[test]
fn boards_get_the_shape_of_the_bodies_on_them() {
    let none = Clipboard::default();
    let counts = [const { AtomicUsize::new(0) }; 4];
    let add = |n: usize| counts[n].fetch_add(1, Relaxed);
    common::check_all(&boards(), |path| {
        let (_, mut editor) = common::open(path);
        let name = path.file_name().unwrap().display();
        let page = editor.pages()[0].clone();
        let solid = page.solid();
        let area_of = common::bounds(&page);
        let bodies = common::objects(&page, "3D Body");
        // Some boards have hundreds of the same.
        let step = 1 + bodies.len() / 12;
        for body in bodies.into_iter().step_by(step) {
            let Some(area) = area_of[body as usize].map(|a| a.map(f64::from)) else {
                continue;
            };
            // A component can have several, which are listed as its own.
            let owner = page.objects[body as usize].owner.unwrap_or(body);
            let own = solid.bodies.iter().filter(|b| b.object == owner);
            let own: Vec<_> = own.collect();
            let shape = Edit::BoardShape {
                objects: vec![body],
                points: Vec::new(),
            };
            if let Err(fault) = editor.apply(0, &shape, &none) {
                let why = fault.to_string();
                assert!(
                    why.contains("flat face") || why.contains("model"),
                    "{name}: {why}"
                );
                add(2);
                continue;
            }
            let still = BorderChange::Transform {
                motions: Vec::new(),
            };
            let ring = editor.border_after(&still).unwrap();
            let is_inside = |area: [f64; 4]| {
                ring.iter().all(|at| {
                    at[0] > area[0] - 2.0
                        && at[1] > area[1] - 2.0
                        && at[0] < area[2] + 2.0
                        && at[1] < area[3] + 2.0
                })
            };
            // The box around a body with a model isn't always that of the model it has now.
            let models = own.iter().filter_map(|b| b.model.as_ref());
            let mut areas = models.map(|m| around(&page, &m.id, m.frame)).chain([area]);
            assert!(
                areas.any(is_inside),
                "{name}: {ring:?} is outside of {area:?}"
            );
            add(0);
            // Without a model it is exactly the outline of the body.
            if !own.is_empty() && own.iter().all(|b| b.model.is_none()) {
                let is_same = |b: &&&engine::Body| {
                    let wanted = b.shape.rings[0].as_chunks::<2>().0.iter();
                    let wanted: Vec<_> = wanted.map(|p| p.map(f64::from)).collect();
                    let far = wanted.iter().map(|at| off(&ring, *at)).fold(0.0, f64::max);
                    far < 0.6 && (inside(&wanted) / inside(&ring) - 1.0).abs() < 0.03
                };
                assert!(own.iter().any(|b| is_same(&b)), "{name}: {area:?}");
                add(1);
            }
            editor.undo().unwrap();
            // A component stands for its largest body.
            if owner != body {
                let shape = Edit::BoardShape {
                    objects: vec![owner],
                    points: Vec::new(),
                };
                editor.apply(0, &shape, &none).unwrap();
                let largest = editor.border_after(&still).unwrap();
                assert!(inside(&largest) > 0.999 * inside(&ring), "{name}");
                editor.undo().unwrap();
            }
        }
        add(3);
        Ok(())
    });
    println!("shapes, of them extruded, refused, boards: {counts:?}");
    assert!(counts[0].load(Relaxed) > 20);
}
