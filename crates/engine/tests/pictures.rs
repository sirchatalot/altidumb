//! Pictures on sheets.

mod common;

use std::path::Path;

use common::{objects, streams};
use engine::{Clipboard, Edit, Editor, Picture};

/// A bitmap of one color, with 24 bits for each point.
fn bitmap(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let row = (width * 3).next_multiple_of(4);
    let size = 54 + row * height;
    let mut out = b"BM".to_vec();
    for number in [size, 0, 54, 40, width, height] {
        out.extend(number.to_le_bytes());
    }
    out.extend([1, 0, 24, 0]);
    out.extend([0; 24]);
    for _ in 0..height {
        let mut line: Vec<u8> = color.repeat(width as usize);
        line.resize(row as usize, 0);
        out.extend(line);
    }
    out
}

#[test]
fn pictures_are_placed_kept_and_taken_away() {
    let mut sheet = Editor::create(Path::new("a.SchDoc")).unwrap();
    let before = streams(sheet.to_bytes().unwrap());
    let red = Picture::new("C:\\pictures\\Logo.png", bitmap(30, 20, [0, 0, 255])).unwrap();
    assert_eq!(red.name, "Logo.png", "nobody needs to know where it was");
    let blue = Picture::new("Logo.png", bitmap(8, 8, [255, 0, 0])).unwrap();
    let place = |sheet: &mut Editor, picture: &Picture, x: f64| {
        let edit = Edit::PlacePicture {
            corners: [[x, 1000.0], [x + 600.0, 1400.0]],
        };
        let chosen = Clipboard::default().with_picture(picture.clone());
        sheet.apply(0, &edit, &chosen).unwrap().objects[0]
    };
    place(&mut sheet, &red, 1000.0);
    place(&mut sheet, &red, 2000.0);
    place(&mut sheet, &blue, 3000.0);
    let bytes = sheet.to_bytes().unwrap();
    let mut again = Editor::open(Path::new("a.SchDoc"), bytes).unwrap().unwrap();
    let page = again.pages()[0].clone();
    let pictures = objects(&page, "Image");
    let names: Vec<_> = pictures
        .iter()
        .map(|&o| page.objects[o as usize].name.clone())
        .collect();
    assert_eq!(names, ["Logo.png", "Logo.png", "Logo (2).png"]);
    // They are drawn, and not only their frames.
    assert_eq!(page.scene.pictures.len(), 3);
    // The same picture is in the file once.
    let kept = |sheet: &Editor| {
        let all = streams(sheet.to_bytes().unwrap());
        let records =
            altium_io::Records::parse(altium_io::Layout::Blocks, &all["/Storage"]).unwrap();
        let weight = records.items[0].params().unwrap().get("Weight");
        (records.items.len() - 1, weight)
    };
    assert_eq!(kept(&again), (2, Some("2".into())));
    let delete = |sheet: &mut Editor, at: usize| {
        let object = objects(&sheet.pages()[0], "Image")[at];
        sheet
            .apply(
                0,
                &Edit::Delete {
                    objects: vec![object],
                },
                &Clipboard::default(),
            )
            .unwrap();
    };
    delete(&mut again, 0);
    assert_eq!(kept(&again).0, 2, "the other one still shows it");
    delete(&mut again, 0);
    assert_eq!(kept(&again).0, 1);
    delete(&mut again, 0);
    assert_eq!(kept(&again), (0, None));
    for _ in 0..3 {
        sheet.undo().unwrap();
    }
    assert_eq!(streams(sheet.to_bytes().unwrap()), before);
    assert!(Picture::new("a.png", b"\x89PNG".to_vec()).is_none());
}
