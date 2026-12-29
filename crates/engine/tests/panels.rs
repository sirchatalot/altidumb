//! Panels: boards that have other boards in them.

mod common;

use std::path::{Path, PathBuf};

use altium_io::{Layout, Records};
use engine::{BoardArray, Clipboard, Document, Edit, Editor, Motion, Page, Value};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

/// The panels whose boards are in the samples too, with how many arrays they have.
const PANELS: [(&str, usize); 4] = [
    ("lorawan/HW/lorawan_gateway/panel.PcbDoc", 2),
    (
        "kuksa/EDA/PiOBD_CM4_MultiBoard_V1.1/TopBoard/CANOPi_Topboard_Panel.PcbDoc",
        1,
    ),
    ("altiumsharp/TestData/SPI Isolator Panel.PcbDoc", 1),
    ("altiumsharp/TestData/Power Adapter Panel.PcbDoc", 1),
];

/// What Altium wrote about an array of boards.
#[derive(Debug)]
struct Array {
    board: PathBuf,
    /// Left, bottom, right and top, before it is turned.
    bounds: [f64; 4],
    around: [f64; 2],
    rotation: f64,
    count: [i32; 2],
    spacing: [f64; 2],
}

fn arrays(path: &Path) -> Vec<Array> {
    let streams = common::streams(std::fs::read(path).unwrap());
    let records = Records::parse(Layout::Blocks, &streams["/EmbeddedBoards6/Data"]).unwrap();
    let read = |record: &altium_io::Record| {
        let fields = record.params().unwrap();
        let get = |key: &str| fields.get(key).unwrap();
        let mils = |key: &str| get(key).trim_end_matches("mil").parse::<f64>().unwrap();
        Array {
            board: path.with_file_name(get("DOCUMENTPATH")),
            bounds: ["X1", "Y1", "X2", "Y2"].map(mils),
            around: ["X", "Y"].map(mils),
            rotation: get("ROTATION").trim().parse().unwrap(),
            count: ["COLCOUNT", "ROWCOUNT"].map(|k| get(k).trim().parse().unwrap()),
            spacing: ["COLSPACING", "ROWSPACING"].map(mils),
        }
    };
    records.items.iter().map(read).collect()
}

/// The middle of each via.
fn vias(page: &Page) -> Vec<[f64; 2]> {
    let bounds = common::bounds(page);
    let vias = page.objects.iter().zip(bounds);
    let bounds = vias.filter_map(|(o, bounds)| bounds.filter(|_| o.kind == "Via"));
    let middle = |[a, b, c, d]: [f32; 4]| [(a + c) / 2.0, (b + d) / 2.0].map(f64::from);
    bounds.map(middle).collect()
}

/// The lower left corner of a board's shape.
fn corner(path: &Path) -> [f64; 2] {
    let streams = common::streams(std::fs::read(path).unwrap());
    let records = Records::parse(Layout::Blocks, &streams["/Board6/Data"]).unwrap();
    let fields = records.items[0].params().unwrap();
    ["VX", "VY"].map(|key| {
        let values = (0..).map_while(|n| fields.get(&format!("{key}{n}")));
        let mils = values.map(|v| v.trim_end_matches("mil").parse::<f64>().unwrap());
        mils.fold(f64::MAX, f64::min)
    })
}

/// The boards are where Altium's own bounds of the arrays say.
#[test]
fn boards_are_in_their_places() {
    let mut count = 0;
    for (name, expected) in PANELS {
        let path = corpus().join(name);
        let panel = Document::open(&path).unwrap();
        let found = vias(&panel.pages[0]);
        let arrays = arrays(&path);
        assert_eq!(arrays.len(), expected, "{name}");
        for array in arrays {
            let board = Document::open(&array.board).unwrap();
            let corner = corner(&array.board);
            let (sin, cos) = array.rotation.to_radians().sin_cos();
            for via in vias(&board.pages[0]).into_iter().step_by(7) {
                for (column, row) in
                    (0..array.count[0]).flat_map(|c| (0..array.count[1]).map(move |r| (c, r)))
                {
                    let steps = [column, row].map(f64::from);
                    let flat = [0, 1].map(|i| {
                        array.bounds[i] + steps[i] * array.spacing[i] + via[i]
                            - corner[i]
                            - array.around[i]
                    });
                    let at = [
                        array.around[0] + flat[0] * cos - flat[1] * sin,
                        array.around[1] + flat[0] * sin + flat[1] * cos,
                    ];
                    let off = |p: &[f64; 2]| (p[0] - at[0]).hypot(p[1] - at[1]);
                    let nearest = found.iter().map(off).fold(f64::MAX, f64::min);
                    assert!(
                        nearest < 0.02,
                        "{name}: {nearest} mil off, {via:?} at {at:?} in {array:?}"
                    );
                    count += 1;
                }
            }
        }
    }
    println!("{count} places");
    assert!(count > 300);
}

fn array_on(page: &Page) -> u32 {
    let mut objects = page.objects.iter();
    let array = objects.position(|o| o.kind == "Embedded Board Array");
    array.unwrap() as u32
}

fn record(editor: &Editor, at: usize) -> String {
    let streams = common::streams(editor.to_bytes().unwrap());
    let records = Records::parse(Layout::Blocks, &streams["/EmbeddedBoards6/Data"]).unwrap();
    String::from_utf8_lossy(&records.items[at].blocks[0].data).into_owned()
}

/// An array with the same values has the same record, except for what we don't offer.
#[test]
fn new_arrays_look_like_altiums() {
    let mut count = 0;
    for (name, _) in PANELS {
        let path = corpus().join(name);
        let (_, mut editor) = common::open(&path);
        for (at, old) in arrays(&path).into_iter().enumerate() {
            let size = [0, 1].map(|i| {
                let others = f64::from(old.count[i] - 1) * old.spacing[i];
                old.bounds[i + 2] - old.bounds[i] - others
            });
            let array = BoardArray {
                document: old.board.file_name().unwrap().to_string_lossy().into(),
                size,
                at: [old.bounds[0], old.bounds[1]],
                rotation: old.rotation,
                count: old.count,
                spacing: old.spacing,
            };
            let edit = Edit::BoardArray { array };
            editor.apply(0, &edit, &Clipboard::default()).unwrap();
            let new = record(&editor, arrays(&path).len());
            let was = record(&editor, at);
            let fields = |text: &str| -> Vec<String> {
                let own = text.split('|').map(|f| {
                    let free = ["X=", "Y=", "ORIGINMODE=", "VISIBLELAYERS="];
                    let key = free.iter().find(|k| f.starts_with(**k));
                    key.map_or(f, |k| *k).to_owned()
                });
                own.collect()
            };
            assert_eq!(fields(&new), fields(&was), "{name}");
            editor.undo().unwrap();
            count += 1;
        }
    }
    assert_eq!(count, 5);
}

/// Arrays are one object: they are clicked, moved, turned, changed and removed as a whole.
#[test]
fn arrays_can_be_changed() {
    let path = corpus().join("altiumsharp/TestData/Power Adapter Panel.PcbDoc");
    let (bytes, mut editor) = common::open(&path);
    let original = common::streams(bytes);
    let none = Clipboard::default();
    let pages = editor.pages();
    let before = vias(&pages[0]);
    let object = array_on(&pages[0]);
    // A via of the last board belongs to it.
    let via = before.last().unwrap().map(|v| v as f32);
    assert_eq!(pages[0].hit(via, 1.0, Some), [object]);
    // So do an area, a line and a lasso around it.
    let [x, y] = via;
    let area = [x - 1.0, y - 1.0, x + 1.0, y + 1.0];
    assert_eq!(pages[0].in_area(area, true, |_| true), [object]);
    let line = [[x - 1.0, y], [x + 1.0, y]];
    assert_eq!(pages[0].by_line(&line, None, |_| true), [object]);
    let lasso = [[x - 50.0, y - 50.0], [x + 50.0, y - 50.0], [x, y + 50.0]];
    assert!(pages[0].by_line(&lasso, None, |_| true).is_empty());

    let motions = vec![Motion::Move { by: [100.0, 50.0] }];
    let edit = |motions: Vec<Motion>| Edit::Transform {
        objects: vec![object],
        motions,
        keep: false,
        side: false,
    };
    editor.apply(0, &edit(motions), &none).unwrap();
    let after = vias(&editor.pages()[0]);
    assert_eq!(after.len(), before.len());
    for (a, b) in before.iter().zip(&after) {
        assert!((b[0] - a[0] - 100.0).hypot(b[1] - a[1] - 50.0) < 0.02);
    }
    editor.undo().unwrap();

    let around = [2000.0, 2000.0];
    let turn = vec![Motion::Turn {
        quarters: 1,
        around,
    }];
    editor.apply(0, &edit(turn), &none).unwrap();
    for (a, b) in before.iter().zip(&vias(&editor.pages()[0])) {
        let to = [around[0] - (a[1] - around[1]), around[1] + a[0] - around[0]];
        assert!((b[0] - to[0]).hypot(b[1] - to[1]) < 0.02);
    }
    editor.undo().unwrap();
    let flip = vec![Motion::FlipX { around }];
    assert!(editor.apply(0, &edit(flip), &none).is_err());

    // One column less, of three, and no space between the rows.
    let set = |object: u32, key: &str, value: Value| Edit::Set {
        objects: vec![object],
        record: None,
        key: key.to_owned(),
        value,
    };
    let columns = set(object, "Columns", Value::Text("2".to_owned()));
    editor.apply(0, &columns, &none).unwrap();
    assert_eq!(vias(&editor.pages()[0]).len() * 3, before.len() * 2);
    // The page is a new one, with other numbers.
    let object = array_on(&editor.pages()[0]);
    let margin = set(object, "RowMargin", Value::Length(0.0));
    editor.apply(0, &margin, &none).unwrap();
    let text = record(&editor, 0);
    let height = 885.827;
    assert!(
        text.contains("|COLCOUNT=2|") && text.contains(&format!("|ROWSPACING={height}")),
        "{text}"
    );
    let top = 1751.9685 + 4.0 * height;
    assert!(text.contains(&format!("|Y2={top:.3}")), "{text}");
    let none_left = set(object, "Rows", Value::Text("0".to_owned()));
    assert!(editor.apply(0, &none_left, &none).is_err());

    let remove = Edit::Delete {
        objects: vec![object],
    };
    editor.apply(0, &remove, &none).unwrap();
    assert!(vias(&editor.pages()[0]).len() < before.len() / 10);
    for _ in 0..3 {
        editor.undo().unwrap();
    }
    assert!(common::streams(editor.to_bytes().unwrap()) == original);
}
