//! Prints samples to PDFs, and reads those with a small reader that shares no code with the writer.

mod common;

use std::collections::HashMap;
use std::io::Read;

use engine::{Document, PaperChoice, PdfColors, PdfOptions, Printed, print};
use tiny_skia::{FillRule, LineCap, Mask, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

struct Pdf {
    bytes: Vec<u8>,
    /// Where each object starts.
    places: Vec<usize>,
}

fn after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.split_once(key).map(|(_, rest)| rest)
}

fn first_number(text: &str) -> usize {
    let digits = text.trim_start().chars().take_while(char::is_ascii_digit);
    digits.collect::<String>().parse().unwrap()
}

impl Pdf {
    /// Finds objects the way viewers do: from the end of the file.
    fn read(bytes: Vec<u8>) -> Self {
        assert!(bytes.starts_with(b"%PDF-1.7\n") && bytes.ends_with(b"%%EOF\n"));
        let tail = String::from_utf8_lossy(&bytes[bytes.len() - 60..]).into_owned();
        let start = first_number(after(&tail, "startxref").unwrap());
        let table = String::from_utf8(bytes[start..].to_vec()).unwrap();
        let mut lines = table.lines();
        assert_eq!(lines.next(), Some("xref"));
        let count = first_number(lines.next().unwrap().split_once(' ').unwrap().1);
        let entries: Vec<_> = lines.take(count).collect();
        assert!(
            entries.iter().all(|e| e.len() == 19),
            "entries have 20 bytes"
        );
        let places: Vec<_> = entries.iter().map(|e| first_number(e)).collect();
        for (number, place) in places.iter().enumerate().skip(1) {
            let head = format!("{number} 0 obj\n");
            assert!(
                bytes[*place..].starts_with(head.as_bytes()),
                "object {number}"
            );
        }
        Self { bytes, places }
    }

    /// The fields of an object, and what is in its stream.
    fn object(&self, number: usize) -> (String, Vec<u8>) {
        let bytes = &self.bytes[self.places[number]..];
        let find = |what: &[u8]| bytes.windows(what.len()).position(|w| w == what);
        let end = find(b"endobj").unwrap();
        let Some(stream) = find(b"stream\n").filter(|s| *s < end) else {
            return (
                String::from_utf8(bytes[..end].to_vec()).unwrap(),
                Vec::new(),
            );
        };
        let fields = String::from_utf8(bytes[..stream].to_vec()).unwrap();
        let length = first_number(after(&fields, "/Length").unwrap());
        let data = &bytes[stream + 7..stream + 7 + length];
        assert!(bytes[stream + 7 + length..].starts_with(b"\nendstream"));
        let mut out = Vec::new();
        if fields.contains("/FlateDecode") {
            flate2::read::ZlibDecoder::new(data)
                .read_to_end(&mut out)
                .unwrap();
        }
        (fields, out)
    }

    fn pages(&self) -> Vec<usize> {
        let kids = (1..self.places.len()).map(|n| self.object(n).0);
        let kids = kids
            .filter(|o| o.contains("/Type /Pages"))
            .collect::<String>();
        let list = after(&kids, "/Kids [").unwrap().split(']').next().unwrap();
        list.split(" 0 R")
            .filter(|k| !k.trim().is_empty())
            .map(first_number)
            .collect()
    }
}

struct Drawn {
    image: Pixmap,
    words: Vec<String>,
}

fn letters(hex: &str) -> String {
    let units = hex
        .as_bytes()
        .chunks(4)
        .map(|c| u16::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap());
    String::from_utf16(&units.collect::<Vec<_>>()).unwrap()
}

/// Follows the commands of a page.
fn draw(pdf: &Pdf, page: usize, width: u32) -> Drawn {
    let (fields, _) = pdf.object(page);
    let size = after(&fields, "/MediaBox [0 0 ")
        .unwrap()
        .split(']')
        .next()
        .unwrap();
    let size: Vec<f32> = size.split(' ').map(|v| v.parse().unwrap()).collect();
    // One object, or several that are read as one.
    let content = after(&fields, "/Contents ").unwrap();
    let contents: Vec<usize> = match content.strip_prefix('[') {
        Some(list) => {
            let list = list.split(']').next().unwrap();
            let numbers = list.split(" 0 R").filter(|n| !n.trim().is_empty());
            numbers.map(first_number).collect()
        }
        None => vec![first_number(content)],
    };
    let states: HashMap<String, f32> = after(&fields, "/ExtGState <<")
        .unwrap()
        .split("/XObject")
        .next()
        .unwrap()
        .split("/O")
        .skip(1)
        .map(|s| {
            let value = after(s, "/ca ").unwrap().split(' ').next().unwrap();
            (first_number(s).to_string(), value.parse().unwrap())
        })
        .collect();
    let content: Vec<u8> = contents.iter().flat_map(|n| pdf.object(*n).1).collect();
    let content = String::from_utf8(content).unwrap();
    let scale = width as f32 / size[0];
    let mut view = Transform::from_row(scale, 0.0, 0.0, -scale, 0.0, size[1] * scale);
    let mut image = Pixmap::new(width, (size[1] * scale).ceil() as u32).unwrap();
    image.fill(tiny_skia::Color::WHITE);
    let mut words = Vec::new();
    let mut clip: Option<Mask> = None;
    let (mut fill, mut stroke, mut line, mut opacity) = ([0.0; 3], [0.0; 3], 1.0, 1.0);
    let mut path = PathBuilder::new();
    let paint = |[r, g, b]: [f32; 3], a: f32| {
        let mut paint = Paint::default();
        paint.set_color(tiny_skia::Color::from_rgba(r, g, b, a).unwrap());
        paint
    };
    for row in content.lines().filter(|r| !r.is_empty()) {
        let parts: Vec<&str> = row.split(' ').collect();
        let (command, given) = parts.split_last().unwrap();
        let v: Vec<f32> = given.iter().filter_map(|t| t.parse().ok()).collect();
        match *command {
            "m" => path.move_to(v[0], v[1]),
            "l" => path.line_to(v[0], v[1]),
            "c" => path.cubic_to(v[0], v[1], v[2], v[3], v[4], v[5]),
            "h" => path.close(),
            "rg" => fill = [v[0], v[1], v[2]],
            "RG" => stroke = [v[0], v[1], v[2]],
            "w" => line = v[0],
            "gs" => opacity = states[parts[0].trim_start_matches("/O")],
            "f" | "S" => {
                let path = std::mem::replace(&mut path, PathBuilder::new())
                    .finish()
                    .unwrap();
                if *command == "f" {
                    let paint = paint(fill, opacity);
                    image.fill_path(&path, &paint, FillRule::Winding, view, clip.as_ref());
                } else {
                    let stroke_of = Stroke {
                        width: line,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    image.stroke_path(
                        &path,
                        &paint(stroke, opacity),
                        &stroke_of,
                        view,
                        clip.as_ref(),
                    );
                }
            }
            "ET" => {
                assert!(row.starts_with("BT 3 Tr "), "texts aren't painted");
                let hex = after(row, "<").unwrap().split('>').next().unwrap();
                words.push(letters(hex));
            }
            // Where the drawing is on paper: what may be drawn on, the scale and the shift.
            "cm" => {
                assert!(row.starts_with("q ") && row.contains(" re W n "), "{row}");
                let area = Rect::from_xywh(v[0], v[1], v[2], v[3]).unwrap();
                let mut mask = Mask::new(image.width(), image.height()).unwrap();
                mask.fill_path(&PathBuilder::from_rect(area), FillRule::Winding, true, view);
                clip = Some(mask);
                view = view.pre_concat(Transform::from_row(v[4], v[5], v[6], v[7], v[8], v[9]));
            }
            "Q" | "j" => {}
            other => panic!("{other} in {row}"),
        }
    }
    Drawn { image, words }
}

fn plain<'a>(name: &str, document: &'a Document) -> Printed<'a> {
    Printed {
        name: name.to_owned(),
        document,
        crossed: Vec::new(),
    }
}

fn options() -> PdfOptions {
    PdfOptions {
        sheet_colors: PdfColors::Color,
        board_colors: PdfColors::Color,
        composite: true,
        each_layer: false,
        bookmarks: true,
        paper: None,
    }
}

/// Width and height of a page, in points.
fn size_of(pdf: &Pdf, page: usize) -> [f32; 2] {
    let (fields, _) = pdf.object(page);
    let size = after(&fields, "/MediaBox [0 0 ").unwrap();
    let mut sides = size.split([' ', ']']).map(|v| v.parse().unwrap());
    [sides.next().unwrap(), sides.next().unwrap()]
}

/// The part of what is drawn that differs clearly between two pictures. Edges are smooth in one and
/// not in the other, so each pixel has to be between the darkest and the lightest around it.
fn difference(a: &Pixmap, b: &Pixmap) -> f64 {
    let (width, height) = (a.width() as i32, a.height().min(b.height()) as i32);
    let at = |image: &Pixmap, x: i32, y: i32| {
        let pixel = image.pixel(x as u32, y as u32).unwrap();
        [pixel.red(), pixel.green(), pixel.blue()]
    };
    let paper = at(b, 2, height / 3);
    let (mut count, mut ink) = (0, 1);
    for (x, y) in (1..height - 1).flat_map(|y| (1..width - 1).map(move |x| (x, y))) {
        let own = at(a, x, y);
        if own == paper && at(b, x, y) == paper {
            continue;
        }
        ink += 1;
        let (mut low, mut high) = ([255; 3], [0; 3]);
        for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
            let near = at(b, x + dx, y + dy);
            for i in 0..3 {
                low[i] = near[i].min(low[i]);
                high[i] = near[i].max(high[i]);
            }
        }
        let is_between =
            |i: usize| own[i] >= low[i].saturating_sub(30) && own[i] <= high[i].saturating_add(30);
        count += i32::from(!(0..3).all(is_between));
    }
    f64::from(count) / f64::from(ink)
}

/// Enough for the smallest letters, which `render_png` draws with rough edges.
const WIDTH: u32 = 4500;

#[test]
fn sheets_look_as_on_the_screen() {
    let (mut pages, mut words) = (0, 0);
    let mut paths = common::libraries("SchDoc");
    paths.sort();
    for path in paths.iter().step_by(4) {
        let document = Document::open(path).unwrap();
        let pdf = Pdf::read(print("A title", &[plain("One", &document)], &options()));
        let numbers = pdf.pages();
        assert_eq!(numbers.len(), 1);
        let drawn = draw(&pdf, numbers[0], WIDTH);
        let page = &document.pages[0];
        // Pictures have their own command, which the reader above doesn't follow.
        if page.scene.pictures.is_empty() {
            let layers = 0..page.scene.layers.len();
            let screen = scene::render_png(&page.scene, page.area, WIDTH, [255; 3], layers);
            let screen = Pixmap::decode_png(&screen.unwrap()).unwrap();
            let apart = difference(&drawn.image, &screen);
            assert!(apart < 0.005, "{}: {apart}", path.display());
            pages += 1;
        }
        // Every net label and designator can be searched.
        for object in &page.objects {
            if matches!(object.kind, "Net Label" | "Designator") && !object.name.is_empty() {
                let is_there = drawn.words.iter().any(|w| w.contains(object.name.as_str()));
                assert!(is_there, "{}: {}", path.display(), object.name);
                words += 1;
            }
        }
    }
    println!("{pages} pages, {words} words");
    assert!(pages >= 5 && words > 200);
}

#[test]
fn boards_have_a_page_for_each_layer() {
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let document = Document::open(path).unwrap();
    let page = &document.pages[0];
    let all = PdfOptions {
        each_layer: true,
        ..options()
    };
    let pdf = Pdf::read(print("Board", &[plain("USB2CAN", &document)], &all));
    let pages = pdf.pages();
    // Holes and pads through the board are on the pages of the copper layers.
    let shared = [0, 74, 81, 82, 83, 84, 85];
    let used = page.layers.iter().filter(|l| l.used);
    let used = used.filter(|l| !shared.contains(&l.id)).count();
    assert_eq!(pages.len(), used + 1);
    let outline: String = (1..pdf.places.len()).map(|n| pdf.object(n).0).collect();
    for name in ["USB2CAN: Top Layer", "Components", "Nets", "GND"] {
        let hex: String = name.encode_utf16().map(|u| format!("{u:04X}")).collect();
        assert!(outline.contains(&format!("/Title <FEFF{hex}>")), "{name}");
    }

    let composite = draw(&pdf, pages[0], 3000);
    let names = page.objects.iter().filter(|o| o.kind == "Designator");
    let shown = names.filter(|o| composite.words.contains(&o.name)).count();
    assert!(shown > 20, "{shown} designators");

    // Black and white has nothing else.
    let mono = PdfOptions {
        board_colors: PdfColors::Monochrome,
        ..options()
    };
    let pdf = Pdf::read(print("Board", &[plain("USB2CAN", &document)], &mono));
    let drawn = draw(&pdf, pdf.pages()[0], 800);
    let gray = |p: &[u8]| p[0] == p[1] && p[1] == p[2];
    assert!(drawn.image.data().chunks(4).all(gray));
    let black = drawn.image.data().chunks(4).filter(|p| p[0] == 0).count();
    assert!(black > 1000);
}

#[test]
fn parts_can_be_crossed_out() {
    let path = common::libraries("SchDoc")
        .into_iter()
        .find(|p| p.ends_with("DD2090_4CAM_FFC_EEPROM.SchDoc"));
    let document = Document::open(&path.unwrap()).unwrap();
    let page = &document.pages[0];
    let parts = (0u32..)
        .zip(&page.objects)
        .filter(|(_, o)| o.kind == "Part");
    let crossed: Vec<u32> = parts.map(|(i, _)| i).take(2).collect();
    let printed = |crossed: &[u32]| {
        let mut one = plain("One", &document);
        one.crossed = crossed.to_vec();
        let pdf = Pdf::read(print("A title", &[one], &options()));
        let pages = pdf.pages();
        assert_eq!(pages.len(), 1);
        draw(&pdf, pages[0], WIDTH).image
    };
    let (before, after) = (printed(&[]), printed(&crossed));
    let [left, _, right, top] = page.area;
    let scale = WIDTH as f32 / (right - left);
    // The middle of each part is where its lines meet, and red. Nothing is far from the parts.
    let is_red = |p: &[u8]| p[0] > 180 && p[1] < 60 && p[2] < 60;
    for part in &crossed {
        let [l, b, r, t] = page.box_of(*part).unwrap();
        let [x, y] = [
            ((l + r) / 2.0 - left) * scale,
            (top - (b + t) / 2.0) * scale,
        ];
        let pixel = |image: &Pixmap| {
            let at = (y as usize * image.width() as usize + x as usize) * 4;
            image.data()[at..at + 4].to_vec()
        };
        assert!(is_red(&pixel(&after)) && !is_red(&pixel(&before)), "{part}");
    }
    let count = |image: &Pixmap| image.data().chunks(4).filter(|p| is_red(p)).count();
    let new = count(&after) - count(&before);
    let length: f32 = crossed
        .iter()
        .map(|part| {
            let [l, b, r, t] = page.box_of(*part).unwrap();
            2.0 * (r - l).hypot(t - b) * scale
        })
        .sum();
    // Lines are 10 wide.
    let wanted = length * 10.0 * scale;
    assert!(
        (new as f32 - wanted).abs() < 0.35 * wanted,
        "{new} pixels instead of {wanted}"
    );
}

/// On paper, a drawing is in the middle, as large as asked for, and nothing of it is missing between two pages.
#[test]
fn drawings_fit_on_paper() {
    const A4: [f32; 2] = [595.276, 841.89];
    const MARGIN: f32 = 6.0 / 25.4 * 72.0;
    // Pixels for a point.
    const FINE: f32 = 6.0;
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let document = Document::open(path).unwrap();
    let printed = |paper| {
        let options = PdfOptions { paper, ..options() };
        Pdf::read(print("Board", &[plain("USB2CAN", &document)], &options))
    };
    let whole = printed(None);
    let drawing = size_of(&whole, whole.pages()[0]);
    let mut counts = Vec::new();
    for scale in [Some(1.0), None, Some(11.0)] {
        let paper = PaperChoice {
            width: 210.0,
            height: 297.0,
            scale,
        };
        let pdf = printed(Some(paper));
        let pages = pdf.pages();
        counts.push(pages.len());
        let size = size_of(&pdf, pages[0]);
        // Either way up.
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let sorted = [size[0].min(size[1]), size[0].max(size[1])];
        assert!(near(sorted[0], A4[0]) && near(sorted[1], A4[1]), "{size:?}");
        let room = size.map(|v| v - 2.0 * MARGIN);
        let fit = (room[0] / drawing[0]).min(room[1] / drawing[1]);
        let scale = scale.unwrap_or(fit);
        let across = (drawing[0] * scale / room[0] - 0.001).ceil() as usize;
        let down = (drawing[1] * scale / room[1] - 0.001).ceil() as usize;
        assert_eq!(pages.len(), across * down);

        // The same without paper, with as many pixels.
        let wide = (drawing[0] * scale * FINE).round() as u32;
        let one = draw(&whole, whole.pages()[0], wide).image;
        for (i, page) in pages.iter().enumerate() {
            let own = draw(&pdf, *page, (size[0] * FINE).round() as u32).image;
            let (row, column) = (i / across, i % across);
            // Where the upper left corner of the drawing is on this page.
            let left = MARGIN + (across as f32 * room[0] - drawing[0] * scale) / 2.0
                - column as f32 * room[0];
            let above =
                MARGIN + (down as f32 * room[1] - drawing[1] * scale) / 2.0 - row as f32 * room[1];
            let mut moved = Pixmap::new(own.width(), own.height()).unwrap();
            moved.fill(tiny_skia::Color::WHITE);
            let at = [left, above].map(|v| (v * FINE).round() as i32);
            let as_is = tiny_skia::PixmapPaint::default();
            moved.draw_pixmap(
                at[0],
                at[1],
                one.as_ref(),
                &as_is,
                Transform::identity(),
                None,
            );
            // Only what is within the margins.
            let edge = (MARGIN * FINE).ceil() as i32 + 1;
            let inner = |image: &Pixmap| {
                let [w, h] =
                    [image.width() as i32, image.height() as i32].map(|v| (v - 2 * edge) as u32);
                let area = tiny_skia::IntRect::from_xywh(edge, edge, w, h).unwrap();
                image.clone_rect(area).unwrap()
            };
            let apart = difference(&inner(&own), &inner(&moved));
            assert!(apart < 0.01, "page {i} at {scale}: {apart}");
            // And nothing is on them.
            let outside = own.pixel(edge as u32 / 2, own.height() / 2).unwrap();
            assert_eq!([outside.red(), outside.green(), outside.blue()], [255; 3]);
        }
    }
    println!("{counts:?} pages");
    assert!(
        counts[0] == 1 && counts[1] == 1 && counts[2] > 3,
        "{counts:?}"
    );
}

#[test]
fn drawings_have_a_page_for_each_sheet_in_its_size() {
    let drawings = common::files_in("more/draftsman", "PCBDwf");
    assert_eq!(drawings.len(), 2);
    for path in drawings {
        let document = Document::open(&path).unwrap();
        let pdf = Pdf::read(print("A title", &[plain("One", &document)], &options()));
        let numbers = pdf.pages();
        assert_eq!(numbers.len(), document.pages.len());
        for (number, page) in numbers.into_iter().zip(&document.pages) {
            let [l, b, r, t] = page.area;
            let [width, height] = size_of(&pdf, number);
            let close = |a: f32, mils: f32| (a - mils * 0.072).abs() < 0.1;
            assert!(
                close(width, r - l) && close(height, t - b),
                "{width} x {height}"
            );
            assert!(!draw(&pdf, number, 1000).words.is_empty());
        }
    }
}
