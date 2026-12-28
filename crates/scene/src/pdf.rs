//! Writes scenes to a PDF.
//!
//! What is drawn stays lines and areas. Letters are areas too, so that they look the same everywhere
//! and no font has to be embedded. Each text is also there as text that isn't painted, which is what
//! viewers search and copy.

use std::fmt::Write;
use std::io::Write as _;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::{Color, Point, Scene, Shape};

/// How many points a mil is.
const POINTS: f32 = 0.072;
/// A quarter circle as a cubic curve.
const ROUND: f32 = 0.552_285;

/// Changes the colors of what is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Colors {
    #[default]
    Color,
    Greyscale,
    /// Black on white. What is light stays white.
    Monochrome,
}

impl Colors {
    fn apply(self, [r, g, b, a]: Color) -> Color {
        let light = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
        match self {
            Self::Color => [r, g, b, a],
            Self::Greyscale => [light as u8, light as u8, light as u8, a],
            Self::Monochrome if light > 190.0 => [255, 255, 255, a],
            Self::Monochrome => [0, 0, 0, a],
        }
    }
}

/// What a place is called, and its left, bottom, right and top.
pub type Bookmark = (String, [f32; 4]);

/// A page to print.
pub struct Sheet<'a> {
    pub name: String,
    pub scene: &'a Scene,
    /// Left, bottom, right and top, in mils.
    pub area: [f32; 4],
    /// Positions of the scene's layers, in the order they are drawn in.
    pub layers: Vec<usize>,
    /// Takes the place of the color of some layers.
    pub recolor: Vec<(usize, Color)>,
    pub colors: Colors,
    /// Places to list under the page, in groups.
    pub bookmarks: Vec<(String, Vec<Bookmark>)>,
}

/// Objects of a PDF, which are numbered from 1.
#[derive(Default)]
struct Objects(Vec<Vec<u8>>);

impl Objects {
    fn reserve(&mut self) -> usize {
        self.0.push(Vec::new());
        self.0.len()
    }

    fn set(&mut self, number: usize, text: &str) {
        self.0[number - 1] = text.as_bytes().to_vec();
    }

    fn add(&mut self, text: &str) -> usize {
        let number = self.reserve();
        self.set(number, text);
        number
    }

    fn add_stream(&mut self, fields: &str, data: &[u8]) -> usize {
        let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
        // Writing to memory can't fail.
        let _ = packed.write_all(data);
        let packed = packed.finish().unwrap_or_default();
        let mut object = format!(
            "<< {fields} /Filter /FlateDecode /Length {} >>\nstream\n",
            packed.len()
        )
        .into_bytes();
        object.extend(packed);
        object.extend(b"\nendstream");
        self.0.push(object);
        self.0.len()
    }

    /// The whole file, with the place of each object at the end.
    fn finish(self, root: usize, info: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut places = Vec::new();
        for (i, object) in self.0.iter().enumerate() {
            places.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
            out.extend(object);
            out.extend(b"\nendobj\n");
        }
        let start = out.len();
        let count = self.0.len() + 1;
        let mut end = format!("xref\n0 {count}\n0000000000 65535 f \n");
        for place in places {
            let _ = writeln!(end, "{place:010} 00000 n ");
        }
        let _ = write!(
            end,
            "trailer\n<< /Size {count} /Root {root} 0 R /Info {info} 0 R >>\nstartxref\n{start}\n%%EOF\n"
        );
        out.extend(end.into_bytes());
        out
    }
}

/// A text in the form that takes any letter.
fn string(text: &str) -> String {
    let mut out = "<FEFF".to_owned();
    for unit in text.encode_utf16() {
        let _ = write!(out, "{unit:04X}");
    }
    out + ">"
}

/// A number, as short as it can be.
fn number(value: f32) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text {
        "" | "-0" => "0".to_owned(),
        _ => text.to_owned(),
    }
}

/// The drawing commands of a page.
struct Drawing {
    out: String,
    origin: Point,
    /// What was set last, to say it only once.
    fill: Option<[u8; 3]>,
    stroke: Option<[u8; 3]>,
    width: f32,
    opacity: u8,
    /// Whether there is a path that isn't painted yet.
    pending: Option<Pending>,
}

#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Areas(Color),
    Lines(Color, f32),
}

impl Drawing {
    fn new(area: [f32; 4]) -> Self {
        Self {
            out: "1 J 1 j\n".to_owned(),
            origin: [area[0], area[1]],
            fill: None,
            stroke: None,
            width: -1.0,
            opacity: 255,
            pending: None,
        }
    }

    fn at(&self, [x, y]: Point) -> String {
        let (x, y) = (x - self.origin[0], y - self.origin[1]);
        format!("{} {}", number(x * POINTS), number(y * POINTS))
    }

    fn point(&mut self, at: Point, command: &str) {
        let at = self.at(at);
        let _ = writeln!(self.out, "{at} {command}");
    }

    /// Paints what was collected. Neighbors of one color are painted at once, because viewers would
    /// show the seams between them otherwise.
    fn flush(&mut self) {
        match self.pending.take() {
            Some(Pending::Areas(_)) => self.out.push_str("f\n"),
            Some(Pending::Lines(..)) => self.out.push_str("S\n"),
            None => {}
        }
    }

    /// Begins or goes on with a path.
    fn collect(&mut self, wanted: Pending) {
        // What is see-through would be painted once instead of twice where it overlaps.
        let color = match wanted {
            Pending::Areas(color) | Pending::Lines(color, _) => color,
        };
        if self.pending == Some(wanted) {
            return;
        }
        self.flush();
        let [r, g, b, opacity] = color;
        let paint = [r, g, b];
        if self.opacity != opacity {
            self.opacity = opacity;
            let _ = writeln!(self.out, "/O{opacity} gs");
        }
        let (last, command) = match wanted {
            Pending::Areas(_) => (&mut self.fill, "rg"),
            Pending::Lines(..) => (&mut self.stroke, "RG"),
        };
        if *last != Some(paint) {
            *last = Some(paint);
            let [r, g, b] = paint.map(|v| number(f32::from(v) / 255.0));
            let _ = writeln!(self.out, "{r} {g} {b} {command}");
        }
        if let Pending::Lines(_, width) = wanted
            && self.width != width
        {
            self.width = width;
            let _ = writeln!(self.out, "{} w", number(width * POINTS));
        }
        self.pending = Some(wanted);
    }

    fn shape(&mut self, shape: &Shape, color: Color) {
        if color[3] == 0 {
            return;
        }
        if let Some([a, b, c]) = shape.as_triangle() {
            self.collect(Pending::Areas(color));
            // All the same way around, so that none of them cancels another.
            let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            let (b, c) = if turn < 0.0 { (c, b) } else { (b, c) };
            self.point(a, "m");
            self.point(b, "l");
            self.point(c, "l");
            self.out.push_str("h\n");
        } else if let Some((from, to, width)) = shape.as_line() {
            self.collect(Pending::Lines(color, width));
            self.point(from, "m");
            self.point(to, "l");
        } else {
            self.collect(Pending::Areas(color));
            let ([x, y], [cos, sin], length, width) = shape.frame();
            let place = |along: f32, across: f32| {
                [
                    x + along * cos - across * sin,
                    y + along * sin + across * cos,
                ]
            };
            self.rounded(place, [length, width], shape.corner_radius(), 1.0);
            let hole = shape.hole_radius();
            if hole > 0.0 {
                // The other way around, which leaves it open.
                self.rounded(place, [hole, hole], hole, -1.0);
            }
        }
    }

    /// A box with round corners, drawn counterclockwise if `way` is 1.
    fn rounded(
        &mut self,
        place: impl Fn(f32, f32) -> Point,
        half: [f32; 2],
        corner: f32,
        way: f32,
    ) {
        let [length, width] = half;
        let corner = corner.min(length).min(width);
        let (inner, outer) = (length - corner, width - corner);
        let near = corner * (1.0 - ROUND);
        let place = |along: f32, across: f32| place(along, across * way);
        self.point(place(-inner, -width), "m");
        let sides = [
            [
                [inner, -width],
                [length - near, -width],
                [length, near - width],
                [length, -outer],
            ],
            [
                [length, outer],
                [length, width - near],
                [length - near, width],
                [inner, width],
            ],
            [
                [-inner, width],
                [near - length, width],
                [-length, width - near],
                [-length, outer],
            ],
            [
                [-length, -outer],
                [-length, near - width],
                [near - length, -width],
                [-inner, -width],
            ],
        ];
        for [end, first, second, to] in sides {
            self.point(place(end[0], end[1]), "l");
            if corner > 0.0 {
                let [first, second] = [first, second].map(|p| self.at(place(p[0], p[1])));
                let to = self.at(place(to[0], to[1]));
                let _ = writeln!(self.out, "{first} {second} {to} c");
            }
        }
        self.out.push_str("h\n");
    }

    /// Text that isn't painted, as long and as high as the letters that are.
    fn word(&mut self, word: &crate::Word) {
        let units = word.text.encode_utf16().count() as f32;
        let [x, y] = word.along;
        let long = x.hypot(y);
        if units == 0.0 || long <= 0.0 || word.height <= 0.0 {
            return;
        }
        self.flush();
        // Each letter of the font is as wide as it is high.
        let stretch = long / (units * word.height) * 100.0;
        let (cos, sin) = (x / long, y / long);
        let at = self.at(word.at);
        let [a, b, c] = [cos, sin, -sin].map(number);
        let size = number(word.height * POINTS);
        let _ = write!(
            self.out,
            "BT 3 Tr /T {size} Tf {} Tz {a} {b} {c} {a} {at} Tm <",
            number(stretch)
        );
        for unit in word.text.encode_utf16() {
            let _ = write!(self.out, "{unit:04X}");
        }
        self.out.push_str("> Tj ET\n");
    }
}

/// Says that each code of the font is the letter with that number.
fn letters() -> String {
    let mut out = "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
        /CMapName /Letters def\n/CMapType 2 def\n\
        1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n"
        .to_owned();
    let pages: Vec<u32> = (0..256).collect();
    for part in pages.chunks(100) {
        let _ = writeln!(out, "{} beginbfrange", part.len());
        for page in part {
            let _ = writeln!(out, "<{page:02X}00> <{page:02X}FF> <{page:02X}00>");
        }
        out.push_str("endbfrange\n");
    }
    out + "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
}

/// Pictures that PDFs can hold as they are, or that can be unpacked.
fn picture(objects: &mut Objects, data: &[u8], colors: Colors) -> Option<usize> {
    if data.starts_with(&[0xFF, 0xD8]) && colors == Colors::Color {
        let (width, height, parts) = jpeg_size(data)?;
        let space = match parts {
            1 => "DeviceGray",
            3 => "DeviceRGB",
            _ => return None,
        };
        let mut object = format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /{space} \
             /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            data.len()
        )
        .into_bytes();
        object.extend(data);
        object.extend(b"\nendstream");
        objects.0.push(object);
        return Some(objects.0.len());
    }
    let image = tiny_skia::Pixmap::decode_png(data).ok()?;
    let size = format!(
        "/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent 8",
        image.width(),
        image.height()
    );
    let (mut paint, mut mask) = (Vec::new(), Vec::new());
    for pixel in image.pixels() {
        let plain = pixel.demultiply();
        let color = [plain.red(), plain.green(), plain.blue(), plain.alpha()];
        let [r, g, b, a] = colors.apply(color);
        paint.extend([r, g, b]);
        mask.push(a);
    }
    let mask = objects.add_stream(&format!("{size} /ColorSpace /DeviceGray"), &mask);
    let fields = format!("{size} /ColorSpace /DeviceRGB /SMask {mask} 0 R");
    Some(objects.add_stream(&fields, &paint))
}

/// Width, height and number of colors of a JPEG.
fn jpeg_size(data: &[u8]) -> Option<(u16, u16, u8)> {
    let mut at = 2;
    loop {
        let [0xFF, marker] = *data.get(at..at + 2)? else {
            return None;
        };
        let long = usize::from(u16::from_be_bytes(
            data.get(at + 2..at + 4)?.try_into().ok()?,
        ));
        // Frame headers, without tables that have numbers in between.
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let word = |i: usize| Some(u16::from_be_bytes(data.get(i..i + 2)?.try_into().ok()?));
            return Some((word(at + 7)?, word(at + 5)?, *data.get(at + 9)?));
        }
        at += 2 + long;
    }
}

/// Writes pages to a PDF.
pub fn write_pdf(title: &str, sheets: &[Sheet]) -> Vec<u8> {
    let mut objects = Objects::default();
    let (root, pages) = (objects.reserve(), objects.reserve());
    let map = objects.add_stream("", letters().as_bytes());
    let descriptor = objects.add(
        "<< /Type /FontDescriptor /FontName /Letters /Flags 4 /FontBBox [0 -200 1000 800] \
         /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 >>",
    );
    let letter = objects.add(&format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Letters /DW 1000 \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
         /FontDescriptor {descriptor} 0 R >>"
    ));
    let font = objects.add(&format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /Letters /Encoding /Identity-H \
         /DescendantFonts [{letter} 0 R] /ToUnicode {map} 0 R >>"
    ));
    let mut numbers = Vec::new();
    for sheet in sheets {
        let mut drawing = Drawing::new(sheet.area);
        let mut opacities = std::collections::BTreeSet::from([255]);
        let mut pictures = String::new();
        for &index in &sheet.layers {
            for (i, picture) in sheet.scene.pictures.iter().enumerate() {
                if picture.before != index {
                    continue;
                }
                let Some(number_of) = self::picture(&mut objects, &picture.data, sheet.colors)
                else {
                    continue;
                };
                let _ = write!(pictures, "/P{i} {number_of} 0 R ");
                drawing.flush();
                let [left, bottom, right, top] = picture.bounds;
                let at = drawing.at([left, bottom]);
                let (wide, high) = ((right - left) * POINTS, (top - bottom) * POINTS);
                let _ = writeln!(
                    drawing.out,
                    "q {} 0 0 {} {at} cm /P{i} Do Q",
                    number(wide),
                    number(high)
                );
            }
            let Some(layer) = sheet.scene.layers.get(index) else {
                continue;
            };
            let own = sheet.recolor.iter().find(|(i, _)| *i == index);
            for shape in &layer.shapes {
                let color = own.map_or(shape.color, |(_, [r, g, b, _])| {
                    [*r, *g, *b, shape.color[3]]
                });
                let color = sheet.colors.apply(color);
                opacities.insert(color[3]);
                drawing.shape(shape, color);
            }
            // Layers of sheets are one after the other, and texts belong to the page.
            for word in sheet.scene.words.iter().filter(|w| w.layer == layer.id) {
                drawing.word(word);
            }
        }
        drawing.flush();
        let content = objects.add_stream("", drawing.out.as_bytes());
        let states: String = opacities
            .iter()
            .map(|o| {
                let value = number(f32::from(*o) / 255.0);
                format!("/O{o} << /ca {value} /CA {value} >> ")
            })
            .collect();
        let [left, bottom, right, top] = sheet.area;
        numbers.push(objects.add(&format!(
            "<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 {} {}] /Contents {content} 0 R \
             /Resources << /Font << /T {font} 0 R >> /ExtGState << {states}>> \
             /XObject << {pictures}>> >> >>",
            number((right - left) * POINTS),
            number((top - bottom) * POINTS)
        )));
    }
    let kids: Vec<_> = numbers.iter().map(|n| format!("{n} 0 R")).collect();
    let list = format!(
        "<< /Type /Pages /Count {} /Kids [{}] >>",
        kids.len(),
        kids.join(" ")
    );
    objects.set(pages, &list);
    let outline = outline(&mut objects, sheets, &numbers);
    let catalog = format!(
        "<< /Type /Catalog /Pages {pages} 0 R /Outlines {outline} 0 R /PageMode /UseOutlines >>"
    );
    objects.set(root, &catalog);
    let info = objects.add(&format!(
        "<< /Title {} /Producer {} >>",
        string(title),
        string("Altidumb")
    ));
    objects.finish(root, info)
}

/// An entry of the bookmarks, with what is below it.
struct Entry {
    title: String,
    target: Option<String>,
    below: Vec<Entry>,
}

fn outline(objects: &mut Objects, sheets: &[Sheet], pages: &[usize]) -> usize {
    let entries = sheets.iter().zip(pages).map(|(sheet, page)| {
        let place = |[left, bottom, right, top]: [f32; 4]| {
            let x = |v: f32| number((v - sheet.area[0]) * POINTS);
            let y = |v: f32| number((v - sheet.area[1]) * POINTS);
            let [l, b, r, t] = [x(left), y(bottom), x(right), y(top)];
            format!("[{page} 0 R /FitR {l} {b} {r} {t}]")
        };
        let groups = sheet
            .bookmarks
            .iter()
            .filter(|(_, places)| !places.is_empty());
        let groups = groups.map(|(title, places)| Entry {
            title: title.clone(),
            target: None,
            below: places
                .iter()
                .map(|(title, area)| Entry {
                    title: title.clone(),
                    target: Some(place(*area)),
                    below: Vec::new(),
                })
                .collect(),
        });
        Entry {
            title: sheet.name.clone(),
            target: Some(format!("[{page} 0 R /Fit]")),
            below: groups.collect(),
        }
    });
    let entries: Vec<_> = entries.collect();
    let top = objects.reserve();
    let (first, last) = list(objects, &entries, top).unwrap_or((top, top));
    // Only the pages show until the user opens one.
    objects.set(
        top,
        &format!(
            "<< /Type /Outlines /First {first} 0 R /Last {last} 0 R /Count {} >>",
            entries.len()
        ),
    );
    top
}

/// Adds entries under another one. Returns the first and the last.
fn list(objects: &mut Objects, entries: &[Entry], parent: usize) -> Option<(usize, usize)> {
    let numbers: Vec<_> = entries.iter().map(|_| objects.reserve()).collect();
    for (i, (entry, number)) in entries.iter().zip(&numbers).enumerate() {
        let mut text = format!("<< /Title {} /Parent {parent} 0 R", string(&entry.title));
        if let Some(before) = i.checked_sub(1) {
            let _ = write!(text, " /Prev {} 0 R", numbers[before]);
        }
        if let Some(next) = numbers.get(i + 1) {
            let _ = write!(text, " /Next {next} 0 R");
        }
        if let Some(target) = &entry.target {
            let _ = write!(text, " /Dest {target}");
        }
        if let Some((first, last)) = list(objects, &entry.below, *number) {
            let count = entry.below.len();
            let _ = write!(text, " /First {first} 0 R /Last {last} 0 R /Count -{count}");
        }
        objects.set(*number, &(text + " >>"));
    }
    Some((*numbers.first()?, *numbers.last()?))
}
