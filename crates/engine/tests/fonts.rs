//! Letters are drawn with the fonts that a board has in its file, so they are the same on every computer.

mod common;

use altium::render::cosmic_text::ttf_parser::{Face, OutlineBuilder};
use engine::{Clipboard, Document, Edit, Editor, FontSource, Page, Value};

/// A font of a board, unpacked without any code of the engine: the one that follows the name of its family.
fn stored(path: &std::path::Path, family: &str, bold: bool) -> Vec<u8> {
    use std::io::Read;
    let package = altium_io::Package::open(std::fs::read(path).unwrap()).unwrap();
    let data = &package.contents().streams["/EmbeddedFonts6/Data"];
    let name: Vec<u8> = family
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let places = data.windows(name.len()).enumerate();
    let places = places.filter(|(_, bytes)| *bytes == name).map(|(at, _)| at);
    let fonts = places.filter_map(|at| {
        let rest = &data[at + name.len()..];
        let packed = rest.windows(2).take(80).position(|b| b == [0x78, 0xda])?;
        let flags = &rest[..packed][packed - 7..];
        let mut font = Vec::new();
        let mut reader = flate2::read::ZlibDecoder::new(&rest[packed..]);
        reader.read_to_end(&mut font).ok()?;
        (flags[0] == u8::from(bold) && flags[1] == 0).then_some(font)
    });
    fonts.into_iter().next().unwrap()
}

/// The box around the ink of a line, and its area, from the outlines in the font.
struct Ink {
    x: f32,
    scale: f32,
    from: [f32; 2],
    ring: [f32; 2],
    bounds: [f32; 4],
    area: f64,
}

impl Ink {
    fn add(&mut self, x: f32, y: f32) {
        let to = [self.x + x * self.scale, y * self.scale];
        let [a, b] = [self.from, to].map(|p| p.map(f64::from));
        self.area += (a[0] * b[1] - b[0] * a[1]) / 2.0;
        self.from = to;
        let [left, low, right, high] = self.bounds;
        self.bounds = [
            left.min(to[0]),
            low.min(to[1]),
            right.max(to[0]),
            high.max(to[1]),
        ];
    }
}

impl OutlineBuilder for Ink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.from = [self.x + x * self.scale, y * self.scale];
        self.ring = [x, y];
        let area = self.area;
        self.add(x, y);
        self.area = area;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let from = [
            (self.from[0] - self.x) / self.scale,
            self.from[1] / self.scale,
        ];
        for i in 1..=16 {
            let t = i as f32 / 16.0;
            let at = |a: f32, b: f32, c: f32| (1.0 - t) * ((1.0 - t) * a + 2.0 * t * b) + t * t * c;
            self.add(at(from[0], x1, x), at(from[1], y1, y));
        }
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        panic!("TrueType fonts have no such curves");
    }
    fn close(&mut self) {
        let [x, y] = self.ring;
        self.add(x, y);
    }
}

/// What a text should look like: the width and height of its ink, and its area.
fn expected(font: &[u8], content: &str, height: f32) -> [f64; 3] {
    let face = Face::parse(font, 0).unwrap();
    let hhea = face.tables().hhea;
    let scale = height / f32::from(hhea.ascender - hhea.descender);
    let mut ink = Ink {
        x: 0.0,
        scale,
        from: [0.0; 2],
        ring: [0.0; 2],
        bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        area: 0.0,
    };
    for letter in content.chars() {
        let glyph = face.glyph_index(letter).unwrap();
        face.outline_glyph(glyph, &mut ink);
        ink.x += f32::from(face.glyph_hor_advance(glyph).unwrap()) * scale;
    }
    let [left, low, right, high] = ink.bounds.map(f64::from);
    [right - left, high - low, ink.area.abs()]
}

/// The same, as it is drawn on a page.
fn drawn(page: &Page, object: u32) -> [f64; 3] {
    let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
    let own = shapes.filter(|s| s.object == object);
    let triangles: Vec<_> = own.filter_map(|s| s.as_triangle()).collect();
    assert!(!triangles.is_empty());
    let points = || triangles.iter().flatten();
    let side = |i: usize| {
        let low = points().map(|p| p[i]).fold(f32::MAX, f32::min);
        f64::from(points().map(|p| p[i]).fold(f32::MIN, f32::max) - low)
    };
    let area = triangles.iter().map(|t| {
        let [a, b, c] = t.map(|p| p.map(f64::from));
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
    });
    [side(0), side(1), area.sum()]
}

fn titan() -> std::path::PathBuf {
    let files = common::files_in("more/titan", "PcbDoc");
    files
        .into_iter()
        .find(|p| p.ends_with("003-00004.PcbDoc"))
        .unwrap()
}

/// Corbel comes with Windows only.
#[test]
fn letters_have_the_shapes_of_the_boards_own_font() {
    let path = titan();
    let document = Document::open(&path).unwrap();
    let page = &document.pages[0];
    let font = stored(&path, "Corbel", false);
    for (content, height) in [("Titan", 200.0), ("003-00004-C", 90.0)] {
        let object = page.find("Text", content).unwrap();
        let (own, wanted) = (drawn(page, object), expected(&font, content, height));
        println!("{content}: {own:?}, and {wanted:?} in the font");
        // Some letters are moved closer to each other, such as `Ti`. The shapes stay the same.
        let [width, height, area] = [0, 1, 2].map(|i| own[i] / wanted[i]);
        assert!((0.93..1.005).contains(&width), "{content}: {width}");
        assert!((height - 1.0).abs() < 0.005, "{content}: {height}");
        assert!((area - 1.0).abs() < 0.01, "{content}: {area}");
    }
}

#[test]
fn stored_fonts_are_written_back_and_kept_by_edits() {
    let path = titan();
    let (bytes, mut editor) = common::open(&path);
    let stream = "/EmbeddedFonts6/Data";
    let before = common::streams(bytes)[stream].clone();
    let page = editor.pages()[0].clone();
    let text = page.find("Text", "Titan").unwrap();
    let old = drawn(&page, text);
    let edit = Edit::Set {
        objects: vec![text],
        record: None,
        key: "Text".into(),
        value: Value::Text("TitanTitan".into()),
    };
    editor.apply(0, &edit, &Clipboard::default()).unwrap();
    let page = editor.pages()[0].clone();
    let text = page.find("Text", "TitanTitan").unwrap();
    let new = drawn(&page, text);
    assert!((new[2] / old[2] - 2.0).abs() < 0.01, "{old:?} {new:?}");
    let saved = editor.to_bytes().unwrap();
    assert!(common::streams(saved.clone())[stream] == before);
    // It looks the same after opening it again.
    let again = Editor::open(&path, saved).unwrap().unwrap();
    assert_eq!(drawn(&again.pages()[0], text), new);
}

/// Nearly all boards have the fonts of their texts with them.
#[test]
fn boards_say_where_their_letters_come_from() {
    let mut counts = [0; 3];
    for path in common::files_in("", "PcbDoc") {
        let page = &Document::open(&path).unwrap().pages[0];
        for font in page.used_fonts() {
            let kind = match font.source {
                FontSource::File => 0,
                FontSource::Computer => 1,
                FontSource::Replacement => 2,
            };
            if kind > 0 {
                println!(
                    "{}: {} {:?}",
                    path.file_name().unwrap().display(),
                    font.name,
                    font.source
                );
            }
            counts[kind] += 1;
            let package = altium_io::Package::open(std::fs::read(&path).unwrap()).unwrap();
            let data = &package.contents().streams["/EmbeddedFonts6/Data"];
            let name: Vec<u8> = font
                .name
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            let is_stored = data.windows(name.len()).any(|bytes| bytes == name);
            assert!(
                kind == 0 || !is_stored,
                "{} in {}",
                font.name,
                path.display()
            );
            assert!(!font.objects.is_empty());
        }
    }
    println!("{counts:?} fonts in the file, on the computer, and replaced");
    assert!(counts[0] > 30);
}

/// Titan, with texts in a font that nobody has.
#[test]
fn missing_fonts_are_reported() {
    let path = titan();
    let mut package = altium_io::Package::open(std::fs::read(&path).unwrap()).unwrap();
    let utf16 =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let (old, new) = (utf16("Corbel"), utf16("Qorbel"));
    let stream = "/Texts6/Data";
    let mut texts = package.contents().streams[stream].clone();
    for at in 0..texts.len() - old.len() {
        if texts[at..at + old.len()] == old {
            texts[at..at + old.len()].copy_from_slice(&new);
        }
    }
    package.put(stream, Some(texts));
    let bytes = package.save().unwrap();
    let editor = Editor::open(&path, bytes).unwrap().unwrap();
    let page = &editor.pages()[0];
    let used = page.used_fonts();
    let missing: Vec<_> = used
        .iter()
        .filter(|f| f.source == FontSource::Replacement)
        .collect();
    let found: Vec<_> = missing
        .iter()
        .map(|f| (&*f.name, f.objects.len()))
        .collect();
    assert_eq!(found, [("Qorbel", 1), ("Qorbel Italic", 2)]);
    let advice = page.readiness().advice;
    let line = advice.iter().find(|a| a.what == "Fonts").unwrap();
    assert!(
        line.verdict == engine::Verdict::Look && line.text.contains(": Qorbel, Qorbel Italic. ")
    );
    assert_eq!(line.objects.len(), 3);
}
