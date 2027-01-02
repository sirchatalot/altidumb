//! Compares drawings with the PDF files that Altium made of them, which their authors published together with the
//! drawings. Places are in units of the paper, from the lower left corner of the sheet.

use super::canvas::MIL;
use super::tests::open;

/// How far a text may be from where Altium put it.
const NEAR: f64 = 1.0;
/// The same in a file whose views were moved by half a millimeter after its PDF file was made.
const MOVED: f64 = 2.5;
/// The same along the line that it stands on, if its middle is what was given. Where it starts then depends on the font,
/// which isn't on every computer.
const WIDTH: f64 = 9.0;

struct Text {
    words: String,
    at: [f64; 2],
    degrees: f64,
}

fn texts(name: &str, page: usize) -> Vec<Text> {
    let page = open(name).pages()[page].clone();
    let words = page.scene.words.iter();
    words
        .map(|w| Text {
            words: w.text.clone(),
            at: w.at.map(|v| f64::from(v) / MIL),
            degrees: f64::from(w.along[1]).atan2(w.along[0].into()).to_degrees(),
        })
        .collect()
}

/// Checks where texts start: what they say, where that is, how far they are turned, and how exactly it is known along the
/// line.
fn check(name: &str, page: usize, wanted: &[(&str, [f64; 2], f64, f64)]) {
    let texts = texts(name, page);
    let near = if name == "tekprobe.PCBDwf" {
        MOVED
    } else {
        NEAR
    };
    for (words, at, degrees, far) in wanted {
        let same: Vec<_> = texts.iter().filter(|t| t.words == *words).collect();
        let is_there = same.iter().any(|t| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (x, y) = (t.at[0] - at[0], t.at[1] - at[1]);
            let turned = (t.degrees - degrees + 180.0).rem_euclid(360.0) - 180.0;
            (x * cos + y * sin).abs() < *far
                && (y * cos - x * sin).abs() < near
                && turned.abs() < 1.0
        });
        let found: Vec<_> = same.iter().map(|t| (t.at, t.degrees)).collect();
        assert!(is_there, "{name}: {words} at {at:?}, not {found:?}");
    }
}

/// How dark the darkest point of an area is, from 0 to 255.
fn darkest(name: &str, page: usize, area: [f64; 4]) -> u8 {
    let page = open(name).pages()[page].clone();
    let area = area.map(|v| (v * MIL) as f32);
    let layers = 0..page.scene.layers.len();
    let image = scene::render_png(&page.scene, area, 400, [255; 3], layers).unwrap();
    let image = tiny_skia::Pixmap::decode_png(&image).unwrap();
    let greens = image.pixels().iter().map(|p| p.green());
    255 - greens.min().unwrap()
}

#[test]
fn designators_are_where_the_view_has_them() {
    check(
        "round.PCBDwf",
        1,
        &[
            // Moved by hand, on the top and on the bottom.
            ("R29", [667.72, 820.75], 0.0, NEAR),
            ("R34", [688.24, 796.74], 90.0, NEAR),
            ("R13", [1559.06, 499.1], 0.0, NEAR),
            ("F7", [1483.79, 844.44], 0.0, NEAR),
            // As on the silkscreen.
            ("X12", [1445.54, 992.92], 139.0, NEAR),
        ],
    );
    check(
        "tekprobe.PCBDwf",
        5,
        &[
            // As large as fits into the part, and twice that in a detail.
            ("T1", [202.1, 618.63], 90.0, MOVED),
            ("T1", [468.72, 516.5], 90.0, MOVED),
            ("U3", [83.18, 659.09], 0.0, MOVED),
        ],
    );
    check(
        "old.PCBDwf",
        0,
        &[
            // At a side or a corner of the part, along its longer side.
            ("R3", [283.17, 732.77], 0.0, WIDTH),
            ("DD2", [455.35, 771.12], 90.0, WIDTH),
            ("C6", [250.42, 808.1], 0.0, WIDTH),
            ("R1", [335.61, 558.13], 90.0, WIDTH),
        ],
    );
}

#[test]
fn dimensions_start_at_the_right_end() {
    check(
        "tekprobe.PCBDwf",
        3,
        &[
            ("7.90mm", [104.89, 343.59], 0.0, WIDTH),
            ("60.00mm", [261.76, 372.91], 0.0, WIDTH),
            ("55.00mm", [449.66, 592.14], 90.0, WIDTH),
            ("12.55mm", [112.61, 487.73], 0.0, WIDTH),
        ],
    );
    check(
        "uSD_Module_fabrication.PCBDwf",
        0,
        &[
            ("42.00mm", [316.62, 754.43], 0.0, WIDTH),
            ("21.99mm", [151.74, 864.05], 90.0, WIDTH),
            ("R1.40mm", [525.35, 910.51], 0.0, WIDTH),
        ],
    );
    // These stand on their line. The older file has more digits here than the PDF file, so they are wider.
    check(
        "old.PCBDwf",
        0,
        &[
            ("43,00mm", [297.77, 694.56], 0.0, 20.0),
            ("21,00mm", [534.57, 810.06], 90.0, 20.0),
            ("23,00mm", [573.23, 488.18], 90.0, 20.0),
        ],
    );
}

#[test]
fn the_legend_has_the_proportions_of_the_board() {
    check(
        "uSD_Module_fabrication.PCBDwf",
        0,
        &[
            ("Material", [747.02, 603.15], 0.0, NEAR),
            ("0.004mm", [1002.69, 542.85], 0.0, WIDTH),
            ("0.112mm", [1002.69, 502.65], 0.0, WIDTH),
            ("0.406mm", [1002.69, 414.04], 0.0, WIDTH),
            ("0.112mm", [1002.69, 317.33], 0.0, WIDTH),
            ("0.004mm", [1002.69, 263.83], 0.0, WIDTH),
            ("Total thickness: 0.829mm", [743.02, 204.77], 0.0, NEAR),
        ],
    );
}

#[test]
fn callouts_and_lists_of_older_files_have_their_numbers() {
    check(
        "old.PCBDwf",
        1,
        &[
            ("10", [284.57, 751.47], 0.0, WIDTH),
            ("3", [501.55, 1015.35], 0.0, WIDTH),
            ("10", [262.96, 119.39], 0.0, WIDTH),
            ("USB B", [430.86, 119.39], 0.0, 20.0),
        ],
    );
}

#[test]
fn what_is_near_covers_what_is_behind_it() {
    // From the front: a nut below the board is within a housing, and the connector above the board isn't.
    assert!(darkest("tekprobe.PCBDwf", 3, [340.0, 240.0, 372.0, 275.0]) < 20);
    assert!(darkest("tekprobe.PCBDwf", 3, [340.0, 300.0, 372.0, 335.0]) > 200);
}
