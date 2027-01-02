//! Font resolution, vertical metrics and text measurement shared by the raster and SVG
//! backends.
//!
//! Altium schematic font sizes are GDI cell heights (ascent + descent), not em sizes, so a
//! renderer needs each face's real vertical metrics to draw text at the size Altium does. The
//! helpers here resolve a requested family against the installed fonts (falling back to a
//! generic family of the same kind), read the face's ascent/descent, and measure
//! shaped advance widths.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Stretch, Style, SwashCache, Weight, fontdb,
};

/// A font face request: family name plus style bits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontFace<'a> {
    pub family: &'a str,
    pub bold: bool,
    pub italic: bool,
}

impl Default for FontFace<'_> {
    fn default() -> Self {
        Self {
            family: "Times New Roman",
            bold: false,
            italic: false,
        }
    }
}

/// Vertical metrics of a resolved face, as fractions of its em size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceMetrics {
    /// Distance from the baseline up to the top of the cell.
    pub ascent: f64,
    /// Distance from the baseline down to the bottom of the cell (positive).
    pub descent: f64,
}

impl FaceMetrics {
    /// Em size that gives a cell (ascent + descent) of `cell` units.
    pub fn em_for_cell(&self, cell: f64) -> f64 {
        cell / (self.ascent + self.descent).max(0.1)
    }
}

/// Generic CSS-style family that best stands in for `family` when it isn't installed.
pub fn generic_family(family: &str) -> &'static str {
    let f = family.to_ascii_lowercase();
    if [
        "mono", "courier", "code", "consol", "console", "fixed", "terminal",
    ]
    .iter()
    .any(|k| f.contains(k))
    {
        "monospace"
    } else if [
        "times", "serif", "roman", "georgia", "garamond", "cambria", "book",
    ]
    .iter()
    .any(|k| f.contains(k) && !f.contains("sans"))
    {
        "serif"
    } else {
        "sans-serif"
    }
}

/// Process-wide font database. Loading system fonts is slow, so it happens once.
pub fn font_system() -> &'static Mutex<FontSystem> {
    static FS: OnceLock<Mutex<FontSystem>> = OnceLock::new();
    FS.get_or_init(|| {
        let mut fonts = FontSystem::new();
        choose_stand_ins(fonts.db_mut());
        Mutex::new(fonts)
    })
}

/// Stand-ins for fonts that aren't installed, best first. After those of Windows come some with the same
/// widths, which most Linux distributions have, and then what is there in any case.
const SANS: &[&str] = &["Arial", "Liberation Sans", "Arimo", "Helvetica", "DejaVu Sans", "Noto Sans"];
const SERIF: &[&str] =
    &["Times New Roman", "Liberation Serif", "Tinos", "Times", "DejaVu Serif", "Noto Serif"];
const MONO: &[&str] =
    &["Courier New", "Liberation Mono", "Cousine", "Courier", "DejaVu Sans Mono", "Noto Sans Mono"];

fn choose_stand_ins(db: &mut fontdb::Database) {
    let choose = |names: &[&'static str]| {
        let is_there = |name: &&&str| {
            let families = &[fontdb::Family::Name(name)];
            db.query(&fontdb::Query { families, ..Default::default() }).is_some()
        };
        names.iter().find(is_there).copied()
    };
    let (sans, serif, mono) = (choose(SANS), choose(SERIF), choose(MONO));
    if let Some(name) = sans {
        db.set_sans_serif_family(name);
    }
    if let Some(name) = serif {
        db.set_serif_family(name);
    }
    if let Some(name) = mono {
        db.set_monospace_family(name);
    }
}

pub(crate) fn swash_cache() -> &'static Mutex<SwashCache> {
    static SC: OnceLock<Mutex<SwashCache>> = OnceLock::new();
    SC.get_or_init(|| Mutex::new(SwashCache::new()))
}

/// Lock one of the shared caches. A panic while one was held leaves it poisoned; its
/// contents are caches that stay usable, so carry on rather than drop all text.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The installed family a request resolves to, and its metrics.
#[derive(Debug, Clone)]
struct Resolved {
    /// Installed family name, or `None` to use the generic family.
    family: Option<String>,
    generic: &'static str,
    metrics: FaceMetrics,
}

type ResolveKey = (String, bool, bool);

fn resolve_cache() -> &'static Mutex<HashMap<ResolveKey, Resolved>> {
    static C: OnceLock<Mutex<HashMap<ResolveKey, Resolved>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn generic_db_family(generic: &str) -> fontdb::Family<'static> {
    match generic {
        "monospace" => fontdb::Family::Monospace,
        "serif" => fontdb::Family::Serif,
        _ => fontdb::Family::SansSerif,
    }
}

fn weight(bold: bool) -> Weight {
    if bold { Weight::BOLD } else { Weight::NORMAL }
}

fn style(italic: bool) -> Style {
    if italic { Style::Italic } else { Style::Normal }
}

/// Ascent and descent, from the two places that a font has them in.
///
/// Those of `hhea`, usually. For the classic Windows faces they equal the OS/2 Windows metrics that GDI
/// uses, and some newer builds of other faces pad their Windows metrics, which would shrink the text.
/// But fonts for formulas, such as Cambria Math, have Windows metrics several times as large, and texts
/// in them are set accordingly.
fn choose_metrics(hhea: (f64, f64), windows: Option<(f64, f64)>) -> Option<(f64, f64)> {
    const FORMULAS: f64 = 3.0;
    let high = |(asc, desc): (f64, f64)| asc + desc;
    match windows {
        Some(windows) if hhea.0 <= 0.0 || high(windows) > FORMULAS * high(hhea) => Some(windows),
        _ => (hhea.0 > 0.0).then_some(hhea),
    }
}

fn metrics_of(db: &fontdb::Database, id: fontdb::ID) -> Option<FaceMetrics> {
    db.with_face_data(id, |data, index| {
        let face = cosmic_text::ttf_parser::Face::parse(data, index).ok()?;
        let upm = f64::from(face.units_per_em().max(1));
        let hhea = face.tables().hhea;
        let hhea = (f64::from(hhea.ascender), -f64::from(hhea.descender));
        let windows = face.tables().os2.map(|os2| {
            (f64::from(os2.windows_ascender()), -f64::from(os2.windows_descender()))
        });
        let (asc, desc) = choose_metrics(hhea, windows).unwrap_or((upm * 0.9, upm * 0.22));
        Some(FaceMetrics {
            ascent: asc / upm,
            descent: desc.max(0.0) / upm,
        })
    })
    .flatten()
}

fn resolve(face: FontFace) -> Resolved {
    let key = (face.family.to_string(), face.bold, face.italic);
    if let Some(r) = lock(resolve_cache()).get(&key).cloned() {
        return r;
    }
    let generic = generic_family(face.family);
    let resolved = {
        let fs = lock(font_system());
        let found = (|| {
            let db = fs.db();
            let query = |families: &[fontdb::Family]| {
                db.query(&fontdb::Query {
                    families,
                    weight: weight(face.bold),
                    stretch: Stretch::Normal,
                    style: style(face.italic),
                })
            };
            let named = (!face.family.is_empty())
                .then(|| query(&[fontdb::Family::Name(face.family)]))
                .flatten();
            let id = named.or_else(|| query(&[generic_db_family(generic)]))?;
            // The face's own family name, so a style-only match still shapes with it.
            let family = named
                .and_then(|id| db.face(id))
                .and_then(|info| info.families.first().map(|(name, _)| name.clone()));
            Some((family, metrics_of(db, id)))
        })();
        drop(fs);
        let (family, metrics) = found.unwrap_or((None, None));
        Resolved {
            family,
            generic,
            metrics: metrics.unwrap_or(FaceMetrics {
                ascent: 0.9,
                descent: 0.22,
            }),
        }
    };
    lock(resolve_cache()).insert(key, resolved.clone());
    resolved
}

/// Vertical metrics of `face` (or of the generic family standing in for it).
pub fn face_metrics(face: FontFace) -> FaceMetrics {
    resolve(face).metrics
}

/// Whether texts in a font are as large as they are elsewhere: if it is installed, or is one of those that others
/// with the same widths stand in for.
///
/// The letters of those others are a little different, though: the `1` of Liberation Sans Bold reaches further to the
/// right than that of Arial, by 0.13 of the size.
pub fn is_reliable(family: &str) -> bool {
    let stood_in_for = [SANS[0], SERIF[0], MONO[0]];
    stood_in_for.iter().any(|name| name.eq_ignore_ascii_case(family)) || is_installed(family)
}

/// Adds a font that came with a document, and returns what to call it. That isn't its own name, because the computer or
/// another document can have a different font with that. `None` if it is no font.
pub fn add_font(family: &str, bold: bool, italic: bool, data: Vec<u8>) -> Option<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (&data, bold, italic).hash(&mut hasher);
    let name = format!("{family} of a document {:016x}", hasher.finish());
    let mut fonts = lock(font_system());
    let families = &[fontdb::Family::Name(&name)];
    let query = fontdb::Query {
        families,
        weight: weight(bold),
        stretch: Stretch::Normal,
        style: style(italic),
    };
    if fonts.db().query(&query).is_some() {
        return Some(name);
    }
    // Described here, because the database refuses fonts that lack one of their names.
    cosmic_text::ttf_parser::Face::parse(&data, 0).ok()?;
    fonts.db_mut().push_face_info(fontdb::FaceInfo {
        id: fontdb::ID::dummy(),
        source: fontdb::Source::Binary(std::sync::Arc::new(data)),
        index: 0,
        families: vec![(name.clone(), fontdb::Language::English_UnitedStates)],
        post_script_name: name.clone(),
        style: style(italic),
        weight: weight(bold),
        stretch: Stretch::Normal,
        monospaced: false,
    });
    Some(name)
}

pub fn is_installed(family: &str) -> bool {
    resolve(FontFace { family, bold: false, italic: false }).family.is_some()
}

/// Run `f` with cosmic-text attributes for `face` and the locked font system.
pub fn with_attrs<R>(
    face: FontFace,
    f: impl FnOnce(&mut FontSystem, Attrs) -> R,
) -> Option<R> {
    let r = resolve(face);
    let family = match (&r.family, r.generic) {
        (Some(name), _) => Family::Name(name.as_str()),
        (None, "monospace") => Family::Monospace,
        (None, "serif") => Family::Serif,
        (None, _) => Family::SansSerif,
    };
    let attrs = Attrs::new()
        .family(family)
        .weight(weight(face.bold))
        .style(style(face.italic))
        .stretch(Stretch::Normal);
    Some(f(&mut lock(font_system()), attrs))
}

/// Lay `text` out as a single unwrapped line at `em` pixels.
pub fn shape(fs: &mut FontSystem, attrs: Attrs, em: f64, text: &str) -> Buffer {
    let em = em.max(0.01) as f32;
    let mut buffer = Buffer::new(fs, Metrics::new(em, em * 1.2));
    buffer.set_size(fs, None, None);
    buffer.set_text(fs, text, attrs, Shaping::Advanced);
    buffer.shape_until_scroll(fs, false);
    buffer
}

/// Width of the widest laid-out line of a shaped buffer.
pub fn buffer_width(buffer: &Buffer) -> f64 {
    buffer
        .layout_runs()
        .map(|r| f64::from(r.line_w))
        .fold(0.0, f64::max)
}

/// Advance width of `text` set in `face` at an em size of `em`.
pub fn measure(face: FontFace, em: f64, text: &str) -> f64 {
    if text.is_empty() || em <= 0.0 {
        return 0.0;
    }
    with_attrs(face, |fs, attrs| buffer_width(&shape(fs, attrs, em, text)))
        .unwrap_or(text.chars().count() as f64 * em * 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_heights_come_from_the_right_place() {
        let arial = (1854.0, 434.0);
        assert_eq!(choose_metrics(arial, Some(arial)), Some(arial));
        // Padded a little, as in some newer builds.
        assert_eq!(choose_metrics(arial, Some((2200.0, 600.0))), Some(arial));
        // A font for formulas.
        let formulas = (11000.0, 11000.0);
        assert_eq!(choose_metrics(arial, Some(formulas)), Some(formulas));
        assert_eq!(choose_metrics((0.0, 0.0), Some(arial)), Some(arial));
        assert_eq!(choose_metrics((0.0, 0.0), None), None);
    }

    #[test]
    fn generic_family_guesses() {
        assert_eq!(generic_family("Courier New"), "monospace");
        assert_eq!(generic_family("Source Code Pro"), "monospace");
        assert_eq!(generic_family("Times New Roman"), "serif");
        assert_eq!(generic_family("Arial"), "sans-serif");
        assert_eq!(generic_family("Open Sans"), "sans-serif");
    }

    #[test]
    fn metrics_are_sane_for_any_family() {
        let m = face_metrics(FontFace {
            family: "No Such Font Family",
            ..FontFace::default()
        });
        assert!(m.ascent > 0.5 && m.ascent < 1.5, "{m:?}");
        assert!(m.descent >= 0.0 && m.descent < 0.6, "{m:?}");
        assert!(m.em_for_cell(10.0) < 10.0 + 1e-9);
    }

    #[test]
    fn measure_scales_with_em() {
        let face = FontFace::default();
        let a = measure(face, 10.0, "MMMM");
        let b = measure(face, 20.0, "MMMM");
        assert!(a > 0.0);
        assert!((b / a - 2.0).abs() < 0.1, "{a} {b}");
    }
}
