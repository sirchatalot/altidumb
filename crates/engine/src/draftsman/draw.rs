//! Draws a page of a drawing.

use std::collections::HashMap;

use altium_io::xml::Element;
use scene::{NO_OBJECT, Scene};

use super::canvas::{Align, Canvas, Filling, Lettering, MIL, Placement, Stroke};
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
    /// Where a view goes that is drawn as a detail, instead of where it is itself.
    pub within: Option<ViewPlace>,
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
/// By how many quarters a view is turned. Older files only have it by name.
pub fn quarters_of(item: &Element) -> i64 {
    let name = text(item, "Rotation");
    let named = || Some(name.strip_prefix("Ccw")?.parse::<i64>().ok()? / 90);
    let quarters = whole(item, "RotationV2").or_else(named);
    quarters.unwrap_or(0).rem_euclid(4)
}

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

/// How many degrees a text or a picture was turned counterclockwise around its middle.
pub fn turn_of(item: &Element) -> f64 {
    let named = || text(item, "Rotation").strip_prefix("Ccw")?.parse().ok();
    number(item, "Rotation2").or_else(named).unwrap_or(0.0)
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
            within: None,
        };
        let places = drawer
            .items
            .iter()
            .filter_map(|i| Some((whole(i, "Id")?, drawer.view_place(i)?)));
        drawer.views = places.collect();
        drawer
    }
}

/// No parameter that is used within a text has a name with more letters.
const LONGEST_NAME: usize = 64;

/// Puts values in place of special strings. Unlike on sheets, they can be anywhere in a text, as in
/// `View from =ViewSide side`.
pub fn resolved(scope: &Scope, raw: &str) -> String {
    let raw = raw.trim_end();
    let whole = scope.resolve_schematic(raw, None);
    if whole != raw {
        return whole;
    }
    // Names within a text. Whatever comes after a name needs no space in between.
    let mut out = String::new();
    let mut rest = raw;
    while let Some((before, after)) = rest.split_once('=') {
        out.push_str(before);
        let ends = after.char_indices().map(|(i, c)| i + c.len_utf8());
        let mut ends: Vec<usize> = ends.take(LONGEST_NAME).collect();
        ends.reverse();
        let known = ends.into_iter().find_map(|end| {
            let name = &after[..end];
            let goes_on = after[end..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
            if name.trim() != name || (goes_on && end < 3) {
                return None;
            }
            let raw = format!("={name}");
            let value = scope.resolve_schematic(&raw, None);
            (value != raw).then_some((value, end))
        });
        let (value, end) = known.unwrap_or_else(|| ("=".to_owned(), 0));
        out.push_str(&value);
        rest = &after[end..];
    }
    out + rest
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

    pub fn item(&mut self, item: &Element<'static>) {
        let styles = &self.shared.styles;
        match kind_of(item) {
            "Line" => {
                let ends = ["StartPoint", "EndPoint"].map(|n| point(item, n));
                if let [Some(from), Some(to)] = ends {
                    self.canvas.line(&[from, to], &styles.line(item, "StyleId"));
                }
            }
            "Region" => {
                let ring = item.at("Segments").map(super::facts::segments);
                let ring = ring.unwrap_or_default();
                if let Some((filling, back)) = styles.fill(item, "FillStyleId") {
                    if let (Filling::Hatch { .. }, Some(back)) = (filling, back) {
                        let ring = std::slice::from_ref(&ring);
                        self.canvas.area(ring, Filling::Solid(back));
                    }
                    self.canvas.area(std::slice::from_ref(&ring), filling);
                }
                self.canvas.ring(&ring, &styles.line(item, "LineStyleId"));
            }
            "Arc" => {
                let ends = ["StartAngle", "EndAngle", "Radius"].map(|n| number(item, n));
                if let (Some(at), [Some(from), Some(to), Some(radius)]) =
                    (point(item, "CenterPoint"), ends)
                {
                    // It goes clockwise from its start, unless it says otherwise.
                    let (from, to) = match flag(item, "IsClockwiseAngle") {
                        true => (from, to),
                        false => (to, from),
                    };
                    let points = super::facts::arc(at, radius, from, to);
                    self.canvas.line(&points, &styles.line(item, "LineStyleId"));
                }
            }
            "Circle" => {
                let (Some(at), Some(radius)) = (point(item, "Center"), number(item, "Radius"))
                else {
                    return;
                };
                let ring = super::facts::arc(at, radius, 0.0, 360.0);
                if let Some((filling, back)) = styles.fill(item, "FillStyleId") {
                    if let (Filling::Hatch { .. }, Some(back)) = (filling, back) {
                        let ring = vec![ring.clone()];
                        self.canvas.area(&ring, Filling::Solid(back));
                    }
                    self.canvas.area(std::slice::from_ref(&ring), filling);
                }
                self.canvas.line(&ring, &styles.line(item, "LineStyleId"));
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
                    let turns = (turn_of(item) / 90.0).round().rem_euclid(4.0) as u32;
                    // The size is that of the picture before it was turned around its middle.
                    let middle = [x + w / 2.0, y + h / 2.0];
                    let [w, h] = if turns % 2 == 1 { [h, w] } else { [w, h] };
                    let [x, y] = [middle[0] - w / 2.0, middle[1] - h / 2.0];
                    self.canvas.picture([x, y, x + w, y + h], turns, data);
                }
            }
            "Note" => self.note(item),
            "Callout" => self.callout(item),
            "LinearDimension" => self.linear_dimension(item),
            "RadialDimension" => self.round_dimension(item, false),
            "DiametralDimension" => self.round_dimension(item, true),
            "AngularDimension" => self.angular_dimension(item),
            "AxisScale" => self.axis_scale(item),
            "CenterMark" => self.center_mark(item),
            "SurfaceFinish" => self.surface_finish(item),
            "BoardProjectionViewData" => self.isometric_view(item),
            "BoardRealisticViewData" => self.realistic_view(item),
            "ComponentViewData" => self.component_view(item),
            "BoardDetailViewData" => self.detail_view(item),
            "BoardRegionViewData" => self.region_view(item),
            "OrdinateDimensionsItem" => self.ordinate_dimensions(item),
            "ViaTypeViewData" => self.via_type_view(item),
            "Table" => self.free_table(item),
            "TransmissionLineTableData" => self.transmission_lines(item),
            "BoardAssemblyViewData" => self.assembly_view(item),
            "BoardFabricationViewData" => self.fabrication_view(item),
            "DrillViewView" => self.drill_view(item),
            "DrillTableBoardView" => self.drill_table(item),
            "LayerStackLegendView" => self.stack_legend(item),
            "BillOfMaterialsView" => self.bill_of_materials(item),
            _ => self.unknown(item, "not supported yet"),
        }
    }

    /// Says that there is something that can't be drawn yet, so that nobody takes the sheet for complete.
    pub fn unknown(&mut self, item: &Element<'static>, why: &str) {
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
        let words = [spaced(kind_of(item)), why.to_owned()];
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
        let turn = turn_of(item);
        let middle = [x + w / 2.0, y + h / 2.0];
        self.canvas.place = Placement::moved(middle.map(|v| -v))
            .then(Placement::turned(turn))
            .then(Placement::moved(middle));
        self.fill(item, "FillStyleId", [x, y, x + w, y + h]);
        let style = self
            .shared
            .styles
            .letters(item, "FontStyleId", "UseDocumentFont", "Color");
        let raw = text(item, "Text");
        let lines = raw.lines().map(|line| self.resolved(line));
        // Long lines go on below. Letters of another font can be a little wider than Altium's.
        let fits = |line: &String| style.width(line) <= w * 1.02;
        let lines = lines.flat_map(|line| match fits(&line) {
            true => vec![line],
            false => style.wrapped(&line, w),
        });
        let mut lines: Vec<String> = lines.collect();
        // Altium then leaves out lines that don't fit as a whole.
        if flag(item, "ClipToBounds") {
            lines.truncate((h / (style.line())).floor().max(0.0) as usize);
        }
        let (across, down) = (
            Align::of(&text(item, "HorizontalAlignment")),
            Align::of(&text(item, "VerticalAlignment")),
        );
        self.canvas.spin = (turn, middle);
        self.canvas
            .lines(&lines, &style, [x, y, x + w, y + h], across, down);
        self.canvas.spin = (0.0, [0.0; 2]);
    }

    /// The title of a view, just above it at the left.
    pub fn title(&mut self, item: &Element<'static>, area: [f64; 4], special: &[(&str, String)]) {
        let all = item
            .at("ElementItems")
            .into_iter()
            .flat_map(Element::children);
        // A detail has its own.
        if self.within.is_some() {
            return;
        }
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
        let at = [area[0] + moved[0], area[3] + 0.245 * style.size + moved[1]];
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
pub fn picture(text: &str) -> Option<Vec<u8>> {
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
    let length = match kind_of(item) {
        "AngularDimension" => {
            let sides = drawer.angled(item).map_or([0.0; 2], |a| a.sides);
            return drawer.angle_text(item, sides[1] - sides[0]);
        }
        "RadialDimension" | "DiametralDimension" => drawer.round_value(item).unwrap_or(0.0),
        _ => drawer.measured(item).map_or(0.0, |m| m.length),
    };
    drawer.dimension_text(item, length)
}
