//! Styles of lines, letters, areas and arrows. Each document has lists of them, and its objects name them by number.

use std::collections::HashMap;

use altium_io::xml::Element;
use scene::Color;

use super::canvas::{Filling, Lettering, Stroke};
use super::values::{color, group, leaf, number, paint, text, whole, written};

pub const BLACK: Color = [0, 0, 0, 255];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrow {
    pub length: f64,
    pub width: f64,
    /// 1 is a filled arrow. Anything else is drawn as two lines.
    pub head: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Styles {
    lines: HashMap<i64, Stroke>,
    letters: HashMap<i64, Lettering>,
    fills: HashMap<i64, Filling>,
    arrows: HashMap<i64, Arrow>,
    /// What is behind the lines of hatched areas.
    backs: HashMap<i64, Color>,
    /// The number of the pattern of each line.
    dashes: HashMap<i64, i64>,
    document_font: i64,
}

/// The elements of a document that have styles.
pub const SOURCES: [&str; 4] = ["LineStyles", "FontStyles", "FillStyles", "ArrowStyles"];

fn is_bold(decorations: &str) -> bool {
    decorations.contains("Bold")
}

pub fn lettering(style: &Element) -> Lettering {
    let decorations = text(style, "Decorations");
    Lettering {
        family: text(style, "FamilyName"),
        size: number(style, "Size").filter(|s| *s > 0.0).unwrap_or(12.0),
        bold: is_bold(&decorations),
        italic: decorations.contains("Italic"),
        underlined: decorations.contains("Underline"),
        color: BLACK,
    }
}

pub fn filling(style: &Element) -> Filling {
    let paint = color(style, "Color").unwrap_or([255; 4]);
    let pattern = text(style, "Pattern");
    if pattern == "Solid" || pattern.is_empty() {
        return Filling::Solid(paint);
    }
    let turn = number(style, "Rotation").unwrap_or(0.0);
    let width = number(style, "HatchLineThickness").unwrap_or(0.4);
    // Measured in two PDF files that Altium made: this is how far apart the lines are along the edge of the paper.
    let scale = number(style, "HatchSpacingScale").unwrap_or(1.0).max(0.1);
    let along = (scale + width) * 4.0 / 3.0;
    Filling::Hatch {
        angles: [45.0 + turn, 135.0 + turn],
        both: pattern.eq_ignore_ascii_case("Ansi37"),
        gap: along * std::f64::consts::FRAC_1_SQRT_2,
        width,
        color: paint,
    }
}

impl Styles {
    pub fn read(part: impl Fn(&str) -> Option<Element<'static>>) -> Self {
        let options = part("DocumentOptions");
        let setting = |path: &str| options.as_ref().and_then(|o| o.at(path));
        let presets: HashMap<i64, Vec<f64>> = setting("LineStyleSettings/DashPatternPresets")
            .into_iter()
            .flat_map(Element::children)
            .filter_map(|preset| {
                let lengths = preset.at("DashPattern")?.children();
                let lengths = lengths.filter_map(|l| l.text().parse::<f64>().ok());
                Some((whole(preset, "Id")?, lengths.collect()))
            })
            .collect();
        let mut styles = Self {
            document_font: options
                .as_ref()
                .and_then(|o| whole(o, "FontStyleId"))
                .unwrap_or(0),
            ..Self::default()
        };
        let [lines, letters, fills, arrows] = SOURCES.map(part);
        for style in lines.iter().flat_map(Element::children) {
            let width = number(style, "Thickness").unwrap_or(1.0);
            let own = style.at("DashPattern").map(|d| {
                let lengths = d.children().filter_map(|l| l.text().parse::<f64>().ok());
                lengths.collect::<Vec<_>>()
            });
            let preset = whole(style, "DashPatternPresetId").and_then(|id| presets.get(&id));
            let dash = own.filter(|d| !d.is_empty()).or_else(|| preset.cloned());
            // As many times as long as the line is thick.
            let dash = dash.unwrap_or_default().iter().map(|d| d * width).collect();
            let stroke = Stroke {
                width,
                color: color(style, "Color").unwrap_or(BLACK),
                dash,
            };
            let Some(id) = whole(style, "Id") else {
                continue;
            };
            styles.lines.insert(id, stroke);
            styles
                .dashes
                .extend(whole(style, "DashPatternPresetId").map(|dash| (id, dash)));
        }
        for style in letters.iter().flat_map(Element::children) {
            styles
                .letters
                .extend(whole(style, "Id").map(|id| (id, lettering(style))));
        }
        for style in fills.iter().flat_map(Element::children) {
            let Some(id) = whole(style, "Id") else {
                continue;
            };
            styles.fills.insert(id, filling(style));
            if let Some(back) = color(style, "HatchBackColor") {
                styles.backs.insert(id, back);
            }
        }
        for style in arrows.iter().flat_map(Element::children) {
            let arrow = Arrow {
                length: number(style, "Length").unwrap_or(12.0),
                width: number(style, "Width").unwrap_or(4.0),
                head: whole(style, "HeadStyleV2").unwrap_or(1),
            };
            styles
                .arrows
                .extend(whole(style, "Id").map(|id| (id, arrow)));
        }
        styles
    }

    /// The line that an object names, or a thin black one.
    pub fn line(&self, item: &Element, path: &str) -> Stroke {
        let known = whole(item, path).and_then(|id| self.lines.get(&id));
        known.cloned().unwrap_or(Stroke {
            width: 0.75,
            color: BLACK,
            dash: Vec::new(),
        })
    }

    /// The pattern that Altium has for such a line.
    pub fn dash_of(&self, item: &Element, path: &str) -> i64 {
        let known = whole(item, path).and_then(|id| self.dashes.get(&id));
        known.copied().unwrap_or(0)
    }

    pub fn fill(&self, item: &Element, path: &str) -> Option<(Filling, Option<Color>)> {
        let id = whole(item, path)?;
        Some((*self.fills.get(&id)?, self.backs.get(&id).copied()))
    }

    pub fn arrow(&self, item: &Element, path: &str) -> Arrow {
        let known = whole(item, path).and_then(|id| self.arrows.get(&id));
        known.copied().unwrap_or(Arrow {
            length: 12.0,
            width: 4.0,
            head: 1,
        })
    }

    /// The letters that an object names with `font`, or those of the document if `document` says so, in a color that it
    /// has itself.
    pub fn letters(&self, item: &Element, font: &str, document: &str, paint: &str) -> Lettering {
        let own = whole(item, font).unwrap_or(0);
        let id = if text(item, document) == "true" {
            self.document_font
        } else {
            own
        };
        let known = self.letters.get(&id).or_else(|| self.letters.get(&own));
        let mut letters = known.cloned().unwrap_or(Lettering {
            family: "Arial".to_owned(),
            size: 12.0,
            bold: false,
            italic: false,
            underlined: false,
            color: BLACK,
        });
        letters.color = color(item, paint).unwrap_or(BLACK);
        letters
    }
}

/// Finds a style that is the same, or adds it. `style` has the number 0, which is replaced.
pub fn number_of(list: &mut Element<'static>, mut style: Element<'static>) -> i64 {
    let same = |other: &Element| {
        let parts = |e: &Element| -> Vec<String> {
            e.children()
                .filter(|c| c.local() != "Id")
                .map(ToString::to_string)
                .collect()
        };
        parts(other) == parts(&style)
    };
    if let Some(id) = list
        .children()
        .find(|c| same(c))
        .and_then(|c| whole(c, "Id"))
    {
        return id;
    }
    let id = list
        .children()
        .filter_map(|c| whole(c, "Id"))
        .max()
        .unwrap_or(0)
        + 1;
    super::values::set(&mut style, "Id", &id.to_string());
    list.push(style);
    id
}

pub fn new_letters(letters: &Lettering) -> Element<'static> {
    let named = [
        (letters.bold, "Bold", 2),
        (letters.italic, "Italic", 1),
        (letters.underlined, "Underline", 4),
    ];
    let names: Vec<_> = named
        .iter()
        .filter(|(on, ..)| *on)
        .map(|(_, name, _)| *name)
        .collect();
    let code: i32 = named
        .iter()
        .filter(|(on, ..)| *on)
        .map(|(.., code)| code)
        .sum();
    let names = if names.is_empty() {
        "None".to_owned()
    } else {
        names.join(" ")
    };
    let parts = vec![
        leaf("Decorations", &names),
        leaf("DecorationsV2", &code.to_string()),
        leaf("FamilyName", &letters.family),
        leaf("Id", "0"),
        leaf("Size", &written(letters.size)),
    ];
    group("FontStyleData", parts)
}

/// How thick the lines are that Altium offers, in millimeters.
pub const THICKNESSES: [f64; 7] = [0.1, 0.2, 0.5, 1.0, 2.0, 3.0, 4.0];

pub fn new_line(width: f64, color: Color, dash: i64) -> Element<'static> {
    let preset = THICKNESSES
        .iter()
        .position(|mm| (mm / 25.4 * 96.0 - width).abs() < 1e-3);
    let parts = vec![
        paint("Color", color),
        super::values::nil("DashPattern"),
        leaf("DashPatternPresetId", &dash.to_string()),
        leaf("Id", "0"),
        leaf("Thickness", &written(width)),
        match preset {
            Some(preset) => leaf("ThicknessPresetId", &preset.to_string()),
            None => super::values::nil("ThicknessPresetId"),
        },
    ];
    group("LineStyleData", parts)
}

pub fn new_fill(color: Color) -> Element<'static> {
    let parts = vec![
        paint("Color", color),
        paint("HatchBackColor", [255; 4]),
        leaf("HatchLineThickness", "0.37795275590551181"),
        leaf("HatchSpacingScale", "5"),
        leaf("Id", "0"),
        leaf("Pattern", "Solid"),
        leaf("PatternV2", "0"),
        leaf("Rotation", "0"),
    ];
    group("FillStyle", parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hatches_are_as_far_apart_as_in_altiums_own_pdf_files() {
        // The scale and width of a pattern, and how many points its lines were apart along the edge of the paper.
        for (scale, width, points) in [(3, 0.529_133_858, 3.529), (5, 0.377_952_756, 5.378)] {
            let style = format!(
                "<FillStyle><Pattern>Ansi31</Pattern><HatchSpacingScale>{scale}</HatchSpacingScale>\
                 <HatchLineThickness>{width}</HatchLineThickness></FillStyle>"
            );
            let Filling::Hatch { gap, both, .. } = filling(&Element::parse(&style).unwrap()) else {
                panic!("not a pattern");
            };
            let along = gap * std::f64::consts::SQRT_2 * 72.0 / 96.0;
            assert!((along - points).abs() < 0.001 && !both, "{along}");
        }
    }
}
