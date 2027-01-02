//! Draws a page of a drawing.

use std::collections::HashMap;

use altium_io::xml::Element;
use scene::{NO_OBJECT, Scene};

use super::canvas::{Align, Canvas, Filling, LINE, Lettering, MIL, Placement, Stroke};
use super::facts::Facts;
use super::styles::{BLACK, Styles};
use super::units::Units;
use super::values::{color, flag, number, point, rectangle, text, whole};
use crate::special::Scope;

const GREY: scene::Color = [128, 128, 128, 255];

/// What all pages of a document share.
pub struct Shared {
    pub facts: Facts,
    pub styles: Styles,
    pub options: Element<'static>,
    /// `DrillTableLogic` and `LayerStackLogic`.
    pub drills: Option<Element<'static>>,
    pub stack: Option<Element<'static>>,
    pub units: Units,
}

/// Where a view is: how positions on the board become positions on the paper, and its left, bottom, right and top.
#[derive(Debug, Clone, Copy)]
pub struct ViewPlace {
    pub place: Placement,
    pub scale: f64,
    pub area: [f64; 4],
}

pub struct Drawer<'a> {
    pub canvas: Canvas,
    pub shared: &'a Shared,
    pub scope: Scope,
    pub views: HashMap<i64, ViewPlace>,
    /// The items of the page, for callouts that say what is in a note.
    pub items: Vec<&'a Element<'static>>,
}

/// The kind of an item, as the file calls it.
pub fn kind_of<'a>(item: &'a Element) -> &'a str {
    let kind = item.attribute("type").unwrap_or_default();
    kind.rsplit(':').next().unwrap_or_default()
}

pub fn size_of(page: &Element) -> [f64; 2] {
    let side = |name: &str| number(page, name).filter(|v| (10.0..200_000.0).contains(v));
    [
        side("Size/Width").unwrap_or(1122.5),
        side("Size/Height").unwrap_or(793.7),
    ]
}

/// How many times as large as in reality something is drawn.
pub fn scale_of(item: &Element, path: &str) -> f64 {
    let custom = flag(item, "UseCustomScale")
        .then(|| number(item, "CustomScale"))
        .flatten();
    let parts = || {
        let [top, bottom] =
            ["Numenator", "Denominator"].map(|n| number(item, &format!("{path}/{n}")));
        Some(top? / bottom.filter(|b| *b > 0.0)?)
    };
    let scale = custom.or_else(parts).unwrap_or(1.0);
    if (0.001..=1000.0).contains(&scale) {
        scale
    } else {
        1.0
    }
}

/// A scale as it is written on a drawing.
pub fn named_scale(scale: f64) -> String {
    let short = |v: f64| {
        let text = format!("{v:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    if scale >= 1.0 {
        format!("{}:1", short(scale))
    } else {
        format!("1:{}", short(1.0 / scale))
    }
}

pub fn page(shared: &Shared, page: &Element<'static>, scope: Scope) -> Scene {
    let mut drawer = Drawer::new(shared, page, scope);
    drawer.paper(page);
    for (i, item) in drawer.items.clone().into_iter().enumerate() {
        drawer.canvas.set_object(i as u32);
        drawer.canvas.place = Placement::NONE;
        drawer.item(item);
    }
    drawer.canvas.finish()
}

impl<'a> Drawer<'a> {
    /// Gets ready to draw on a page, and finds where its views are.
    pub fn new(shared: &'a Shared, page: &'a Element<'static>, scope: Scope) -> Self {
        let items: Vec<_> = page
            .at("Items")
            .into_iter()
            .flat_map(Element::children)
            .collect();
        let mut drawer = Drawer {
            canvas: Canvas::new(),
            shared,
            scope,
            views: HashMap::new(),
            items,
        };
        let places = drawer
            .items
            .iter()
            .filter_map(|i| Some((whole(i, "Id")?, drawer.view_place(i)?)));
        drawer.views = places.collect();
        drawer
    }
}

/// Puts values in place of special strings. Unlike on sheets, words can come after one, as in `=ViewSide View`.
pub fn resolved(scope: &Scope, raw: &str) -> String {
    let raw = raw.trim_end();
    let whole = scope.resolve_schematic(raw, None);
    if whole != raw {
        return whole;
    }
    let Some((name, rest)) = raw.strip_prefix('=').and_then(|r| r.split_once(' ')) else {
        return whole;
    };
    let name = format!("={name}");
    let value = scope.resolve_schematic(&name, None);
    if value == name {
        whole
    } else {
        format!("{value} {rest}")
    }
}

impl Drawer<'_> {
    pub fn resolved(&self, raw: &str) -> String {
        resolved(&self.scope, raw)
    }

    /// The paper, the border and the letters of its zones.
    fn paper(&mut self, page: &Element) {
        let [width, height] = size_of(page);
        let options = &self.shared.options;
        let paper = color(options, "SheetColor").unwrap_or([255; 4]);
        self.canvas.set_object(NO_OBJECT);
        self.canvas
            .rectangle([0.0, 0.0, width, height], Filling::Solid(paper));
        let ink = color(options, "BorderColor").unwrap_or(BLACK);
        let edge = Stroke {
            width: 0.4,
            color: [160, 160, 160, 255],
            dash: Vec::new(),
        };
        self.canvas.frame([0.0, 0.0, width, height], &edge);
        if !flag(page, "ShowZones") {
            return;
        }
        let margin = |name: &str| number(page, &format!("Margin/{name}")).unwrap_or(19.2);
        let inner = [
            margin("Left"),
            margin("Bottom"),
            width - margin("Right"),
            height - margin("Top"),
        ];
        let [left, bottom, right, top] = inner;
        if left >= right || bottom >= top {
            return;
        }
        let stroke = Stroke {
            width: 0.75,
            color: ink,
            dash: Vec::new(),
        };
        self.canvas.frame(inner, &stroke);
        let count = |name: &str| whole(page, name).unwrap_or(0).clamp(0, 50) as usize;
        let (across, down) = (count("HorizontalZoneCount"), count("VerticalZoneCount"));
        let letters_down = text(options, "ZoneLetterPosition") != "Columns";
        let from_top = !text(options, "ZoneOrigin").starts_with("Bottom");
        let from_left = !text(options, "ZoneOrigin").ends_with("Right");
        let name = |i: usize, is_letter: bool| match is_letter {
            true => char::from(b'A' + (i % 26) as u8).to_string(),
            false => (i + 1).to_string(),
        };
        let style = |size: f64| Lettering {
            family: "Arial".to_owned(),
            size,
            bold: false,
            italic: false,
            underlined: false,
            color: ink,
        };
        for i in 0..across {
            let at = |i: usize| left + (right - left) * i as f64 / across as f64;
            let name = name(if from_left { i } else { across - 1 - i }, !letters_down);
            for (from, to) in [(0.0, bottom), (top, height)] {
                let style = style(((to - from) * 0.6).clamp(1.0, 12.0));
                let middle = [
                    (at(i) + at(i + 1)) / 2.0,
                    (from + to) / 2.0 - 0.36 * style.size,
                ];
                self.canvas
                    .letters(&name, &style, middle, 0.0, Align::Middle);
                if i > 0 {
                    self.canvas.line(&[[at(i), from], [at(i), to]], &stroke);
                }
            }
        }
        for i in 0..down {
            let at = |i: usize| bottom + (top - bottom) * i as f64 / down as f64;
            let name = name(if from_top { down - 1 - i } else { i }, letters_down);
            for (from, to) in [(0.0, left), (right, width)] {
                let style = style(((to - from) * 0.6).clamp(1.0, 12.0));
                let middle = [
                    (from + to) / 2.0,
                    (at(i) + at(i + 1)) / 2.0 - 0.36 * style.size,
                ];
                self.canvas
                    .letters(&name, &style, middle, 0.0, Align::Middle);
                if i > 0 {
                    self.canvas.line(&[[from, at(i)], [to, at(i)]], &stroke);
                }
            }
        }
    }

    fn item(&mut self, item: &Element<'static>) {
        let styles = &self.shared.styles;
        match kind_of(item) {
            "Line" => {
                let ends = ["StartPoint", "EndPoint"].map(|n| point(item, n));
                if let [Some(from), Some(to)] = ends {
                    self.canvas.line(&[from, to], &styles.line(item, "StyleId"));
                }
            }
            "Rectangle" => {
                let Some(space) = rectangle(item, "Rect") else {
                    return;
                };
                let [x, y, w, h] = space;
                let middle = [x + w / 2.0, y + h / 2.0];
                let turn = number(item, "Rotation").unwrap_or(0.0);
                self.canvas.place = Placement::moved(middle.map(|v| -v))
                    .then(Placement::turned(turn))
                    .then(Placement::moved(middle));
                let space = [x, y, x + w, y + h];
                self.fill(item, "FillStyleId", space);
                self.canvas.frame(space, &styles.line(item, "LineStyleId"));
            }
            "Text" => self.text_box(item),
            "Picture" => {
                let Some([x, y, w, h]) = rectangle(item, "Rect") else {
                    return;
                };
                let data = ["Bitmap2", "Bitmap"]
                    .map(|n| text(item, n))
                    .into_iter()
                    .find(|t| !t.is_empty());
                if let Some(data) = data.and_then(|d| picture(&d)) {
                    self.canvas.picture([x, y, x + w, y + h], data);
                }
            }
            "Note" => self.note(item),
            "Callout" => self.callout(item),
            "LinearDimension" => self.linear_dimension(item),
            "BoardAssemblyViewData" => self.assembly_view(item),
            "BoardFabricationViewData" => self.fabrication_view(item),
            "DrillViewView" => self.drill_view(item),
            "DrillTableBoardView" => self.drill_table(item),
            "LayerStackLegendView" => self.stack_legend(item),
            "BillOfMaterialsView" => self.bill_of_materials(item),
            _ => self.unknown(item),
        }
    }

    /// Says that there is something that can't be drawn yet, so that nobody takes the sheet for complete.
    fn unknown(&mut self, item: &Element<'static>) {
        let known = rectangle(item, "Rect").map(|[x, y, w, h]| [x, y, x + w, y + h]);
        let space = known.or_else(|| {
            let [x, y] = point(item, "Location")?;
            // A view of the board is about as large as the board.
            let [l, b, r, t] = self.shared.facts.area;
            let scale = scale_of(item, "Scale");
            let size = [(r - l) * scale, (t - b) * scale].map(|v| v.clamp(150.0, 2000.0));
            Some([x, y, x + size[0], y + size[1]])
        });
        let Some(space) = space else { return };
        let stroke = Stroke {
            width: 0.75,
            color: GREY,
            dash: vec![6.0, 4.0],
        };
        // Something to click on.
        self.canvas
            .rectangle(space, Filling::Solid([255, 255, 255, 1]));
        self.canvas.frame(space, &stroke);
        let style = Lettering {
            family: "Arial".to_owned(),
            size: 10.0,
            bold: false,
            italic: false,
            underlined: false,
            color: GREY,
        };
        let words = [spaced(kind_of(item)), "not supported yet".to_owned()];
        self.canvas
            .lines(&words, &style, space, Align::Middle, Align::Middle);
        self.title(item, space, &[("ViewSide", text(item, "ViewSide"))]);
    }

    pub fn fill(&mut self, item: &Element, path: &str, space: [f64; 4]) {
        let Some((filling, back)) = self.shared.styles.fill(item, path) else {
            return;
        };
        if let (Filling::Hatch { .. }, Some(back)) = (filling, back) {
            self.canvas.rectangle(space, Filling::Solid(back));
        }
        self.canvas.rectangle(space, filling);
    }

    fn text_box(&mut self, item: &Element<'static>) {
        let Some([x, y, w, h]) = rectangle(item, "Rect") else {
            return;
        };
        self.fill(item, "FillStyleId", [x, y, x + w, y + h]);
        let style = self
            .shared
            .styles
            .letters(item, "FontStyleId", "UseDocumentFont", "Color");
        let raw = text(item, "Text");
        let mut lines: Vec<String> = raw.lines().map(|line| self.resolved(line)).collect();
        // Altium then leaves out lines that don't fit as a whole.
        if flag(item, "ClipToBounds") {
            lines.truncate((h / (style.size * LINE)).floor().max(0.0) as usize);
        }
        let (across, down) = (
            Align::of(&text(item, "HorizontalAlignment")),
            Align::of(&text(item, "VerticalAlignment")),
        );
        self.canvas
            .lines(&lines, &style, [x, y, x + w, y + h], across, down);
    }

    /// The title of a view, just above it at the left.
    pub fn title(&mut self, item: &Element<'static>, area: [f64; 4], special: &[(&str, String)]) {
        let all = item
            .at("ElementItems")
            .into_iter()
            .flat_map(Element::children);
        let title = all.into_iter().find(|e| text(e, "Name") == "Title");
        let shown = ["ShowTitle", "IsShowTitle", "TitleVisible"]
            .iter()
            .any(|n| flag(item, n));
        let raw = text(item, "Title");
        if !shown || raw.is_empty() || title.is_some_and(|t| text(t, "IsShow") == "false") {
            return;
        }
        let paint = if item.at("TitleColor").is_some() {
            "TitleColor"
        } else {
            "TitleTextColor"
        };
        let document = ["UseDocumentFontForTitle", "UseTitleDocumentFont"];
        let document = document
            .into_iter()
            .find(|n| item.at(n).is_some())
            .unwrap_or_default();
        let style = self
            .shared
            .styles
            .letters(item, "TitleFontStyleId", document, paint);
        let pairs: Vec<_> = special
            .iter()
            .map(|(n, v)| ((*n).to_owned(), v.clone()))
            .collect();
        let mut scope = self.scope.clone();
        scope.push_pairs(&pairs);
        let shown = resolved(&scope, &raw);
        let moved = title
            .and_then(|t| point(t, "ManualOffset"))
            .unwrap_or_default();
        let at = [area[0] + moved[0], area[3] + 0.35 * style.size + moved[1]];
        self.canvas.place = Placement::NONE;
        self.canvas.letters(&shown, &style, at, 0.0, Align::Start);
    }
}

/// The name of a kind in words: `BoardSectionViewData` is a Board Section View.
fn spaced(kind: &str) -> String {
    let mut words = String::new();
    for letter in kind.strip_suffix("Data").unwrap_or(kind).chars() {
        if letter.is_uppercase() && !words.is_empty() {
            words.push(' ');
        }
        words.push(letter);
    }
    words
}

/// A picture from its text, if it is of a kind that can be shown.
fn picture(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let text: String = text.split_whitespace().collect();
    let data = base64::engine::general_purpose::STANDARD
        .decode(text)
        .ok()?;
    let known: [&[u8]; 3] = [b"\x89PNG", b"\xFF\xD8", b"BM"];
    known.iter().any(|k| data.starts_with(k)).then_some(data)
}

/// The bounds of a page in mils, relative to its corner.
pub fn area_of(page: &Element) -> [f32; 4] {
    let [width, height] = size_of(page).map(|v| (v * MIL) as f32);
    [0.0, 0.0, width, height]
}

/// What a dimension says.
pub fn measured_text(
    shared: &Shared,
    page: &Element<'static>,
    item: &Element<'static>,
    scope: Scope,
) -> String {
    let drawer = Drawer::new(shared, page, scope);
    let length = drawer.measured(item).map_or(0.0, |m| m.length);
    drawer.dimension_text(item, length)
}
