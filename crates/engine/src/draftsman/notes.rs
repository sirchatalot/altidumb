//! Notes, callouts and dimensions.

use altium_io::xml::Element;

use super::canvas::{Align, Filling, LINE, Lettering, Placement, Stroke};
use super::draw::{Drawer, kind_of};
use super::styles::Arrow;
use super::values::{At, flag, number, point, text, whole};

/// The end of a dimension or a callout, in the positions of the view that it belongs to.
#[derive(Debug, Clone)]
struct Anchor {
    /// One point, or the two ends of a line.
    points: Vec<At>,
    /// The line or point itself, by name.
    name: String,
    view: Option<i64>,
    page: At,
}

fn anchor(element: &Element) -> Option<Anchor> {
    let all = element
        .at("Snap/Points")
        .into_iter()
        .flat_map(Element::children);
    let points: Vec<At> = all
        .filter_map(|p| Some([number(p, "X")?, number(p, "Y")?]))
        .collect();
    let view = whole(element, "SnapTargetItemId").filter(|id| *id > 0);
    Some(Anchor {
        points,
        name: text(element, "SnapId"),
        view,
        page: point(element, "PointOnPage")?,
    })
}

fn minus(a: At, b: At) -> At {
    [a[0] - b[0], a[1] - b[1]]
}

fn along(a: At, [x, y]: At, far: f64) -> At {
    [a[0] + x * far, a[1] + y * far]
}

fn dot(a: At, b: At) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn unit(a: At) -> Option<At> {
    let length = a[0].hypot(a[1]);
    (length > 1e-9).then(|| [a[0] / length, a[1] / length])
}

/// Where a dimension is on the paper.
pub struct Measured {
    /// The points that it measures between.
    pub ends: [At; 2],
    /// The ends of the line with the arrows.
    pub line: [At; 2],
    /// The lower or left end, from which the place of the line is counted.
    pub base: At,
    /// The middle of the text, which is somewhere along the line.
    pub text: At,
    /// In the units of the drawing, as large as in reality.
    pub length: f64,
}

/// The direction along a line in which one reads: from left to right, or from the bottom up.
fn reading(way: At) -> At {
    if way[0] < -1e-6 || (way[0].abs() <= 1e-6 && way[1] < 0.0) {
        way.map(|v| -v)
    } else {
        way
    }
}

impl Drawer<'_> {
    pub fn note(&mut self, item: &Element<'static>) {
        let Some([x, mut y]) = point(item, "StartPoint") else {
            return;
        };
        let styles = &self.shared.styles;
        /// How large the space for a number is.
        const NUMBER: f64 = 18.0;
        let wide = number(item, "Width").unwrap_or(300.0).max(20.0);
        let [side, below] =
            ["HorizontalSpacing", "VerticalSpacing"].map(|n| number(item, n).unwrap_or(7.5));
        let title = text(item, "Title");
        if flag(item, "TitleVisible") && !title.is_empty() {
            let letters = styles.letters(
                item,
                "TitleFontStyleId",
                "UseDocumentFontForTitle",
                "TitleTextColor",
            );
            // It stands above the place of the note, like the titles of views.
            let lines = letters.wrapped(&self.resolved(&title), wide);
            for (i, line) in lines.iter().rev().enumerate() {
                let y = y + letters.size * (0.35 + LINE * i as f64);
                self.canvas
                    .letters(line, &letters, [x, y], 0.0, Align::Start);
            }
        }
        let letters = styles.letters(
            item,
            "ElementFontStyleId",
            "UseDocumentFontForElements",
            "ElementTextColor",
        );
        let step = letters.size * LINE;
        let border = Stroke {
            width: 0.6,
            color: letters.color,
            dash: Vec::new(),
        };
        // Measured in a PDF file that Altium made, like all that follows.
        let text_at = x + side + NUMBER + side;
        // The font that stands in for a missing one can have wider letters.
        let room = (x + wide - text_at).max(20.0) * 1.04;
        let middle = x + side + NUMBER / 2.0;
        y -= below / 2.0;
        let elements = item.at("Elements").into_iter().flat_map(Element::children);
        for (i, element) in elements.enumerate() {
            let words = self.resolved(&text(element, "Text"));
            let lines = letters.wrapped(&words, room);
            let tall = (step * lines.len() as f64).max(NUMBER);
            let first = y - (tall - step * lines.len().max(1) as f64) / 2.0 - 0.95 * letters.size;
            let digits = (i + 1).to_string();
            let left = middle - letters.width(&digits) / 2.0;
            if text(element, "BorderStyle") == "None" {
                let number = digits + &text(element, "Postfix");
                self.canvas
                    .letters(&number, &letters, [left, first], 0.0, Align::Start);
            } else {
                let top = y - below / 2.0;
                let space = [x + side, top - NUMBER, x + side + NUMBER, top];
                self.canvas.frame(space, &border);
                let at = [left, top - NUMBER / 2.0 - 0.36 * letters.size];
                self.canvas
                    .letters(&digits, &letters, at, 0.0, Align::Start);
            }
            let more = number(element, "FirstLineIndent").unwrap_or(0.0);
            for (row, line) in lines.iter().enumerate() {
                let indent = if row == 0 { more } else { 0.0 };
                let at = [text_at + indent, first - step * row as f64];
                self.canvas.letters(line, &letters, at, 0.0, Align::Start);
            }
            y -= tall + below;
        }
    }

    /// Where an anchor is on the paper now. Views may have moved since it was written.
    fn on_page(&self, anchor: &Anchor) -> At {
        let view = anchor.view.and_then(|id| self.views.get(&id));
        match (view, anchor.points.first()) {
            (Some(view), Some(at)) => view.place.apply(*at),
            _ => anchor.page,
        }
    }

    fn arrow(&mut self, tip: At, from: At, arrow: Arrow, line: &Stroke) {
        let Some(way) = unit(minus(tip, from)) else {
            return;
        };
        let back = along(tip, way, -arrow.length);
        let side = [-way[1], way[0]];
        let corners = [
            along(back, side, arrow.width / 2.0),
            along(back, side, -arrow.width / 2.0),
        ];
        if arrow.head == 1 {
            self.canvas.area(
                &[vec![tip, corners[0], corners[1]]],
                Filling::Solid(line.color),
            );
        } else {
            self.canvas.line(&[corners[0], tip, corners[1]], line);
        }
    }

    /// What a callout points at, and where its line bends.
    pub fn callout_points(&self, item: &Element<'static>) -> Option<[At; 2]> {
        let tip = self.on_page(&item.at("TargetAnchor").and_then(anchor)?);
        let leader = point(item, "Leader").unwrap_or([30.0, 30.0]);
        Some([tip, [tip[0] + leader[0], tip[1] + leader[1]]])
    }

    pub fn callout(&mut self, item: &Element<'static>) {
        let styles = &self.shared.styles;
        let line = styles.line(item, "LineStyleId");
        let arrow = styles.arrow(item, "ArrowStyleId");
        let letters = styles.letters(
            item,
            "FontStyleId",
            "UseDocumentFont",
            "ForegroundTextColor",
        );
        let Some([tip, elbow]) = self.callout_points(item) else {
            return;
        };
        let goes_left = text(item, "ElbowPosition") != "Right";
        let way = if goes_left { -1.0 } else { 1.0 };
        let long = number(item, "ElbowLength").unwrap_or(7.5);
        let end = [elbow[0] + way * long, elbow[1]];
        // All targets lead to the same text.
        let others = item
            .at("TargetAnchors/Anchors")
            .into_iter()
            .flat_map(Element::children);
        let mut tips: Vec<At> = others
            .filter_map(anchor)
            .map(|a| self.on_page(&a))
            .collect();
        if tips.is_empty() {
            tips.push(tip);
        }
        for tip in tips {
            self.canvas.line(&[tip, elbow], &line);
            self.arrow(tip, elbow, arrow, &line);
        }
        self.canvas.line(&[elbow, end], &line);
        let sources = item.at("Sources").into_iter().flat_map(Element::children);
        let sources: Vec<(String, bool)> = sources.map(|s| self.callout_text(s)).collect();
        let lines: Vec<String> = sources
            .iter()
            .flat_map(|(t, _)| t.lines().map(str::to_owned))
            .collect();
        let wide = lines.iter().map(|l| letters.width(l)).fold(0.0, f64::max);
        // Two millimeters around the text, and never narrower than high.
        let around = 4.0 * 96.0 / 25.4;
        let tall = letters.size * LINE * lines.len() as f64 + around;
        let wide = (wide + around).max(tall);
        let left = if goes_left { end[0] - wide } else { end[0] };
        let space = [left, end[1] - tall / 2.0, left + wide, end[1] + tall / 2.0];
        self.canvas
            .lines(&lines, &letters, space, Align::Middle, Align::Middle);
        if sources.iter().any(|(_, framed)| *framed) {
            self.canvas
                .frame(space, &styles.line(item, "BorderLineStyleId"));
        }
    }

    /// What a callout says, and whether there is a box around it.
    fn callout_text(&self, source: &Element) -> (String, bool) {
        let own = text(source, "BorderStyle") != "None";
        if text(source, "SourceType") != "NoteItem" {
            return (self.resolved(&text(source, "CustomText")), own);
        }
        let wanted = text(source, "NoteElementId");
        for note in self.items.iter().filter(|i| kind_of(i) == "Note") {
            let elements = note.at("Elements").into_iter().flat_map(Element::children);
            for (i, element) in elements.enumerate() {
                if text(element, "Id") == wanted {
                    return (
                        (i + 1).to_string(),
                        own || text(element, "BorderStyle") != "None",
                    );
                }
            }
        }
        ("?".to_owned(), own)
    }

    pub fn measured(&self, item: &Element) -> Option<Measured> {
        let [start, end] = ["StartAnchor", "EndAnchor"].map(|n| item.at(n).and_then(anchor));
        let (start, end) = (start?, end?);
        let view = start.view.or(end.view).and_then(|id| self.views.get(&id));
        let reference = point(item, "DimensionReferencePoint")?;
        let out = unit(point(item, "ExtensionsDirection")?)?;
        let (place, scale) = view.map_or((Placement::NONE, 1.0), |v| (v.place, v.scale));
        let way = reading([out[1], -out[0]]);
        // Both ends of one line, or the ends of two things that are closest to the dimension.
        let side = dot(reference, out);
        let pick = |anchor: &Anchor, which: usize| -> At {
            if anchor.points.is_empty() || view.is_none() {
                return anchor.page;
            }
            let points = || anchor.points.iter().map(|p| place.apply(*p));
            if start.name == end.name && anchor.points.len() > 1 {
                return points().nth(which).unwrap_or(anchor.page);
            }
            let far = |p: &At| dot(*p, out) * side;
            let nearest = points().max_by(|a, b| far(a).total_cmp(&far(b)));
            nearest.unwrap_or(anchor.page)
        };
        let ends = [pick(&start, 0), pick(&end, 1)];
        // The reference is counted on the paper, whatever the scale of the view is.
        let base = if dot(ends[1], way) < dot(ends[0], way) {
            ends[1]
        } else {
            ends[0]
        };
        let on = [base[0] + reference[0], base[1] + reference[1]];
        let line = ends.map(|p| along(p, out, dot(minus(on, p), out)));
        Some(Measured {
            ends,
            line,
            base,
            text: on,
            length: dot(minus(line[1], line[0]), way).abs() / scale,
        })
    }

    pub fn linear_dimension(&mut self, item: &Element<'static>) {
        let Some(measured) = self.measured(item) else {
            return;
        };
        let styles = &self.shared.styles;
        let (line, extension) = (
            styles.line(item, "DimensionLineStyleId"),
            styles.line(item, "ExtensionLineStyleId"),
        );
        let arrow = styles.arrow(item, "ArrowStyleId");
        let letters = styles.letters(item, "FontStyleId", "UseDocumentFont", "TextColor");
        let [gap, over] =
            ["ExtensionLinesGap", "ExtensionLinesOffset"].map(|n| number(item, n).unwrap_or(1.5));
        for (end, on) in measured.ends.into_iter().zip(measured.line) {
            if let Some(way) = unit(minus(on, end)) {
                self.canvas
                    .line(&[along(end, way, gap), along(on, way, over)], &extension);
            }
        }
        let words = self.dimension_lines(item, measured.length);
        let wide = words.iter().map(|w| letters.width(w)).fold(0.0, f64::max);
        let tall = letters.size * LINE * words.len() as f64;
        let [from, to] = measured.line;
        let Some(way) = unit(minus(to, from)) else {
            return;
        };
        let long = dot(minus(to, from), way);
        let is_aligned = text(item, "TextPosition").ends_with("Aligned");
        let reading = reading(way);
        let turn = if is_aligned {
            reading[1].atan2(reading[0]).to_degrees()
        } else {
            0.0
        };
        let taken = if is_aligned || way[1].abs() < 0.5 {
            wide
        } else {
            tall
        };
        let fits_arrows = long > 2.5 * arrow.length;
        let fits_text = long > taken + 2.5 * arrow.length;
        // Altium leaves two millimeters free on both sides of the text.
        let free = taken / 2.0 + 2.0 * 96.0 / 25.4;
        let middle = dot(minus(measured.text, from), way);
        let is_between = (0.0..=long).contains(&middle);
        let at = if fits_text || !is_between {
            // The line has a gap for the text, or goes on to a text that is beyond its end.
            let parts = [
                [middle.min(0.0), (middle - free).min(long)],
                [(middle + free).max(0.0), middle.max(long)],
            ];
            for [a, b] in parts.into_iter().filter(|[a, b]| a < b) {
                self.canvas
                    .line(&[along(from, way, a), along(from, way, b)], &line);
            }
            measured.text
        } else {
            self.canvas.line(&[from, to], &line);
            let up = [-reading[1], reading[0]];
            let level = if is_aligned {
                tall / 2.0 + 0.4 * letters.size
            } else {
                (tall / 2.0 + 0.4 * letters.size).max(up[0].abs() * (wide / 2.0 + 3.0))
            };
            along(measured.text, up, level)
        };
        let inside = fits_arrows && text(item, "ArrowPosition") != "Outside";
        for (tip, other, sign) in [(from, to, -1.0), (to, from, 1.0)] {
            if inside {
                self.arrow(tip, other, arrow, &line);
            } else {
                let outside = along(tip, way, sign * arrow.length * 2.0);
                self.canvas.line(&[tip, outside], &line);
                self.arrow(tip, outside, arrow, &line);
            }
        }
        let down = Placement::turned(turn).apply([0.0, -letters.size * LINE]);
        for (i, line) in words.iter().enumerate() {
            let by = i as f64 - (words.len() - 1) as f64 / 2.0;
            let at = [at[0] + by * down[0], at[1] + by * down[1]];
            self.write_at(line, &letters, at, turn);
        }
    }

    /// Writes a line with its middle at a point.
    fn write_at(&mut self, words: &str, letters: &Lettering, at: At, turn: f64) {
        let down = Placement::turned(turn).apply([0.0, -0.36 * letters.size]);
        self.canvas.letters(
            words,
            letters,
            [at[0] + down[0], at[1] + down[1]],
            turn,
            Align::Middle,
        );
    }

    /// What a dimension says, in one line.
    pub fn dimension_text(&self, item: &Element, measured: f64) -> String {
        match &self.dimension_lines(item, measured)[..] {
            [other, main] => format!("{main} {other}"),
            lines => lines.concat(),
        }
    }

    /// The same as it is drawn: the other unit is above, in brackets.
    fn dimension_lines(&self, item: &Element, measured: f64) -> Vec<String> {
        let format = self.shared.units.of(item);
        let length = match flag(item, "IsValueOverridden") {
            true => number(item, "OverriddenValue").unwrap_or(measured),
            false => measured,
        };
        let [more, less] =
            ["PositiveTolerance", "NegativeTolerance"].map(|n| number(item, n).unwrap_or(0.0));
        let [main, other] = match text(item, "ToleranceType").as_str() {
            "None" | "" => format.lengths(length, None),
            "Symmetric" => format.lengths(length, Some([more, more])),
            "Limit" => {
                let high = format.lengths(length + more, None);
                let low = format.lengths(length - less, None);
                let [main, other] = [0, 1].map(|i| {
                    let both = high[i].as_ref().zip(low[i].as_ref());
                    both.map(|(high, low)| format!("{high} / {low}"))
                });
                [main, other]
            }
            _ => format.lengths(length, Some([more, less])),
        };
        let [before, after] = ["TextPrefix", "TextSuffix"].map(|n| text(item, n));
        let mut words = format!("{before}{}{after}", main.unwrap_or_default());
        if flag(item, "ShowAdditionalText") {
            words = format!("{words} {}", self.resolved(&text(item, "AdditionalText")));
        }
        let other = other.map(|o| format!("[{o}]"));
        other.into_iter().chain([words]).collect()
    }
}
