//! The TrueType fonts that a board or footprint library has in its file. With them, its letters are the same on every
//! computer. See "Fonts in boards" in docs/FILE_FORMAT.md.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::ops::Range;

use altium::PcbTextKind;
use altium::pcb::Text;
use altium::render::text;
use scene::Font;
use serde::Serialize;

use super::{Board, Item};

/// Where the fonts of a board are.
pub(crate) const STREAM: &str = "/EmbeddedFonts6/Data";
/// The same in a library, where their number comes first.
pub(crate) const IN_LIBRARY: &str = "/Library/EmbeddedFonts";

/// More than any font needs, so that a damaged file can't fill the memory.
const LARGEST: u64 = 64 << 20;

/// A font in a file.
#[derive(Debug, Clone)]
struct Stored {
    family: String,
    bold: bool,
    italic: bool,
    /// Where it is, packed.
    packed: Range<usize>,
    /// What it is called for drawing, once something uses it. `Some(None)` if it can't be read.
    name: Option<Option<String>>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Fonts(Vec<Stored>);

/// Where the letters of a font come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FontSource {
    /// From the file, so they are the same on every computer.
    File,
    /// From the computer.
    Computer,
    /// From another font, because this one is in neither. They have other shapes.
    Replacement,
}

/// A TrueType font that texts of a board use.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsedFont {
    /// Such as `Arial Bold`.
    pub name: String,
    pub source: FontSource,
    /// The texts and dimensions that use it.
    pub objects: Vec<u32>,
}

/// What a text asks for: a family, bold and italic.
type Face = (String, bool, bool);

impl Fonts {
    /// Finds the fonts in a stream. What can't be understood, and all after it, is left out.
    pub fn read(data: &[u8]) -> Self {
        let mut found = Vec::new();
        let mut rest = Reader { data, at: 0 };
        while let Some(font) = rest.font() {
            found.push(font);
        }
        Self(found)
    }

    /// The same for a library.
    pub fn of_library(data: &[u8]) -> Self {
        let mut fonts = Self::read(data.get(4..).unwrap_or_default());
        for font in &mut fonts.0 {
            font.packed = font.packed.start + 4..font.packed.end + 4;
        }
        fonts
    }

    /// Unpacks what texts need, because most of the others are large and never used.
    pub fn prepare(&mut self, data: &[u8], texts: &[Text], others: impl Iterator<Item = String>) {
        // Our own stroke letters are only the usual ones. Others are taken from the font.
        let texts = texts.iter().filter(|t| match t.text_kind {
            PcbTextKind::TrueType => true,
            PcbTextKind::Stroke => !t.text.is_ascii(),
            PcbTextKind::BarCode => false,
        });
        let wanted = texts.map(face_of).chain(others.map(|f| (f, false, false)));
        let wanted: BTreeSet<Face> = wanted.collect();
        for (family, bold, italic) in &wanted {
            let Some(i) = self.find(family, *bold, *italic) else {
                continue;
            };
            let font = &mut self.0[i];
            if font.name.is_none() {
                let packed = data.get(font.packed.clone()).unwrap_or_default();
                let unpacked = unpack(packed);
                let add = |data| text::add_font(&font.family, font.bold, font.italic, data);
                font.name = Some(unpacked.and_then(add));
            }
        }
    }

    /// The font in the file that is closest to what a text asks for. Another style of the same family is only taken if the
    /// computer doesn't have that family.
    fn find(&self, family: &str, bold: bool, italic: bool) -> Option<usize> {
        let own = self.0.iter().enumerate();
        let own = own.filter(|(_, font)| {
            font.family.eq_ignore_ascii_case(family) && font.name != Some(None)
        });
        let differs = |font: &Stored| (font.italic != italic, font.bold != bold);
        let (i, best) = own.min_by_key(|(_, font)| differs(font))?;
        (differs(best) == (false, false) || !text::is_installed(family)).then_some(i)
    }

    /// The font to draw a text with.
    pub fn face<'a>(&'a self, family: &'a str, bold: bool, italic: bool) -> Font<'a> {
        let stored = self.find(family, bold, italic).map(|i| &self.0[i]);
        let own = stored.and_then(|font| {
            Some(Font {
                family: font.name.as_ref()?.as_deref()?,
                bold: font.bold,
                italic: font.italic,
            })
        });
        own.unwrap_or(Font {
            family,
            bold,
            italic,
        })
    }

    fn source_of(&self, (family, bold, italic): &Face) -> FontSource {
        // Fonts of a file have other names here.
        if self.face(family, *bold, *italic).family != family {
            FontSource::File
        } else if text::is_reliable(family) {
            FontSource::Computer
        } else {
            FontSource::Replacement
        }
    }

    /// Whether the letters of a text have the shapes, or at least the widths, that they should have.
    pub fn is_known(&self, text: &Text) -> bool {
        text.text_kind != PcbTextKind::TrueType
            || self.source_of(&face_of(text)) != FontSource::Replacement
    }
}

impl Board {
    /// The fonts that the board's texts and dimensions use.
    pub(super) fn used_fonts(&self) -> Vec<UsedFont> {
        let mut used: BTreeMap<Face, Vec<u32>> = BTreeMap::new();
        for (object, item) in (0..).zip(&self.items) {
            let face = match *item {
                Item::Text(i) => {
                    let text = &self.parts.texts[i];
                    (text.text_kind == PcbTextKind::TrueType).then(|| face_of(text))
                }
                Item::Dimension(i) => {
                    let font = self.dimensions.get(i).and_then(|d| d.font());
                    font.map(|family| (family.to_owned(), false, false))
                }
                _ => None,
            };
            if let Some(face) = face {
                used.entry(face).or_default().push(object);
            }
        }
        let describe = |(face, objects): (Face, Vec<u32>)| {
            let source = self.parts.fonts.source_of(&face);
            let (mut name, bold, italic) = face;
            for (_, style) in [(bold, " Bold"), (italic, " Italic")]
                .iter()
                .filter(|s| s.0)
            {
                name.push_str(style);
            }
            UsedFont {
                name,
                source,
                objects,
            }
        };
        used.into_iter().map(describe).collect()
    }
}

/// The font that a text asks for.
pub(crate) fn family_of(text: &Text) -> &str {
    let name = text.font_name.as_deref().unwrap_or("Arial");
    name.trim_matches('"')
}

fn face_of(text: &Text) -> Face {
    (family_of(text).to_owned(), text.font_bold, text.font_italic)
}

fn unpack(packed: &[u8]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut font = flate2::read::ZlibDecoder::new(packed).take(LARGEST);
    font.read_to_end(&mut data).ok()?;
    Some(out_of_collection(data))
}

/// A font from a collection (`.ttc`), such as Cambria Math, is stored without what is before it there. But its list of
/// tables still has their places in the collection, so they are all off by the same distance.
fn out_of_collection(mut data: Vec<u8>) -> Vec<u8> {
    let Some(tables) = tables(&data) else {
        return data;
    };
    let named = |name: &[u8; 4]| tables.iter().find(|t| t.name == *name);
    let (Some(head), Some(most)) = (named(b"head"), named(b"maxp")) else {
        return data;
    };
    if most.is_at(&data, 0) {
        return data;
    }
    // The table `head` has a fixed number in it. Collections have one for each font, so the sum of a table decides.
    const MAGIC: [u8; 4] = [0x5f, 0x0f, 0x3c, 0xf5];
    let places = data.windows(4).enumerate();
    let places = places.filter(|(_, bytes)| *bytes == MAGIC);
    let mut distances = places.filter_map(|(at, _)| (head.start + 12).checked_sub(at));
    let Some(distance) = distances.find(|d| most.is_at(&data, *d)) else {
        return data;
    };
    for (i, table) in tables.iter().enumerate() {
        let moved = table.start.checked_sub(distance);
        if let Some(moved) = moved.and_then(|at| u32::try_from(at).ok()) {
            data[20 + 16 * i..24 + 16 * i].copy_from_slice(&moved.to_be_bytes());
        }
    }
    data
}

/// A table of a TrueType file, as its list says.
struct Table {
    name: [u8; 4],
    sum: u32,
    start: usize,
    length: usize,
}

impl Table {
    /// Whether it is `distance` before where the list says.
    fn is_at(&self, data: &[u8], distance: usize) -> bool {
        let start = self.start.checked_sub(distance);
        let bytes = start.and_then(|at| data.get(at..at.checked_add(self.length)?));
        bytes.is_some_and(|bytes| {
            let words = bytes.chunks(4).map(|word| {
                let mut whole = [0; 4];
                whole[..word.len()].copy_from_slice(word);
                u32::from_be_bytes(whole)
            });
            words.fold(0, u32::wrapping_add) == self.sum
        })
    }
}

fn tables(data: &[u8]) -> Option<Vec<Table>> {
    let count = u16::from_be_bytes(data.get(4..6)?.try_into().ok()?);
    let list = data.get(12..12 + 16 * usize::from(count))?;
    let of = |entry: &[u8; 16]| {
        let [name, sum, start, length] = [0, 4, 8, 12].map(|at| {
            let word = &entry[at..at + 4];
            [word[0], word[1], word[2], word[3]]
        });
        Table {
            name,
            sum: u32::from_be_bytes(sum),
            start: u32::from_be_bytes(start) as usize,
            length: u32::from_be_bytes(length) as usize,
        }
    };
    Some(list.as_chunks::<16>().0.iter().map(of).collect())
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Option<Range<usize>> {
        let end = self.at.checked_add(count)?;
        (end <= self.data.len()).then(|| std::mem::replace(&mut self.at, end)..end)
    }

    fn number(&mut self) -> Option<usize> {
        let bytes = self.take(4)?;
        let bytes: [u8; 4] = self.data[bytes].try_into().ok()?;
        usize::try_from(u32::from_le_bytes(bytes)).ok()
    }

    fn text(&mut self) -> Option<String> {
        let length = self.number()?;
        // The length of an empty text has its final zero, but that isn't there.
        if length == 2 {
            return Some(String::new());
        }
        let bytes = self.take(length)?;
        let (pairs, _) = self.data[bytes].as_chunks::<2>();
        let units: Vec<_> = pairs.iter().map(|b| u16::from_le_bytes(*b)).collect();
        let text = String::from_utf16_lossy(&units);
        Some(text.trim_end_matches('\0').to_owned())
    }

    fn font(&mut self) -> Option<Stored> {
        let _full_name = self.text()?;
        let family = self.text()?;
        let _style = self.text()?;
        let flags = self.take(3)?;
        let (bold, italic) = (self.data[flags.start] != 0, self.data[flags.start + 1] != 0);
        let size = self.number()?;
        Some(Stored {
            family,
            bold,
            italic,
            packed: self.take(size)?,
            name: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use altium::render::cosmic_text::ttf_parser::{Face, GlyphId};

    use super::*;

    fn all_samples() -> Vec<std::path::PathBuf> {
        let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        let mut pending = vec![corpus];
        let mut found = Vec::new();
        while let Some(folder) = pending.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let is = |kind: &str| {
                    path.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case(kind))
                };
                if path.is_dir() {
                    pending.push(path);
                } else if is("PcbDoc") || is("PcbLib") {
                    found.push(path);
                }
            }
        }
        found
    }

    /// Nothing in the streams is left over, their own count is right, and each font is one.
    #[test]
    fn all_fonts_in_samples_are_understood() {
        let (mut boards, mut count) = (0, 0);
        for path in all_samples() {
            let Ok(package) = altium_io::Package::open(std::fs::read(&path).unwrap()) else {
                continue;
            };
            let streams = &package.contents().streams;
            let (fonts, data, wanted) = if let Some(data) = streams.get(STREAM) {
                let wanted = &streams["/EmbeddedFonts6/Header"];
                (Fonts::read(data), data, wanted)
            } else if let Some(data) = streams.get(IN_LIBRARY) {
                (Fonts::of_library(data), data, data)
            } else {
                continue;
            };
            let wanted = u32::from_le_bytes(wanted[..4].try_into().unwrap());
            assert_eq!(fonts.0.len(), wanted as usize, "{}", path.display());
            if let Some(last) = fonts.0.last() {
                assert_eq!(last.packed.end, data.len(), "{}", path.display());
                boards += 1;
            }
            for font in &fonts.0 {
                let unpacked = unpack(&data[font.packed.clone()]).unwrap();
                let face = Face::parse(&unpacked, 0);
                // A moved table would be found in the wrong place, with the wrong letters.
                let face =
                    face.unwrap_or_else(|e| panic!("{} in {}: {e}", font.family, path.display()));
                // Fonts of symbols have no zero.
                let zero = face.glyph_index('0').map(|g| g.0..g.0 + 1);
                let mut letters = zero.unwrap_or(0..face.number_of_glyphs());
                let letter = letters.find_map(|g| face.glyph_bounding_box(GlyphId(g)));
                assert!(letter.is_some(), "{} in {}", font.family, path.display());
                assert!(!font.family.is_empty());
                count += 1;
            }
        }
        println!("{count} fonts in {boards} files");
        assert!(
            boards >= 37 && count >= 92,
            "{count} fonts in {boards} files"
        );
    }

    #[test]
    fn damaged_fonts_are_left_out() {
        let font = |family: &str, size: u32, data: &[u8]| {
            let mut out = Vec::new();
            for text in [family, family, ""] {
                let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
                out.extend((units.len() as u32 * 2).to_le_bytes());
                if !text.is_empty() {
                    out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
                }
            }
            out.extend([0, 1, 1]);
            out.extend(size.to_le_bytes());
            out.extend(data);
            out
        };
        let good = [font("One", 3, b"abc"), font("Two", 2, b"de")].concat();
        let mut fonts = Fonts::read(&good);
        let found = fonts.0.iter();
        let found: Vec<_> = found
            .map(|f| (f.family.clone(), f.italic, &good[f.packed.clone()]))
            .collect();
        assert_eq!(
            found,
            [
                ("One".into(), true, &b"abc"[..]),
                ("Two".into(), true, b"de")
            ]
        );
        // What is there isn't a font, so texts get another one.
        fonts.prepare(&good, &[], ["One".to_owned()].into_iter());
        assert_eq!(fonts.face("One", false, false).family, "One");
        for end in 0..good.len() {
            assert!(Fonts::read(&good[..end]).0.len() < 2);
        }
        assert!(Fonts::read(&font("Huge", u32::MAX, b"abc")).0.is_empty());
    }
}
