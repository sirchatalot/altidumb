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
    /// In the units of the drawing, as large as in reality.
    pub length: f64,
}

impl Drawer<'_> {
    pub fn note(&mut self, item: &Element<'static>) {
        let Some([x, mut y]) = point(item, "StartPoint") else {
            return;
        };
        let styles = &self.shared.styles;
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
            for line in letters.wrapped(&self.resolved(&title), wide) {
                y -= letters.size * LINE;
                self.canvas.letters(
                    &line,
                    &letters,
                    [x, y + 0.25 * letters.size],
                    0.0,
                    Align::Start,
                );
            }
            y -= below;
        }
        let letters = styles.letters(
            item,
            "ElementFontStyleId",
            "UseDocumentFontForElements",
            "ElementTextColor",
        );
        let elements: Vec<_> = item
            .at("Elements")
            .into_iter()
            .flat_map(Element::children)
            .collect();
        let number = |i: usize| format!("{}{}", i + 1, text(elements[i], "Postfix"));
        let widest = (0..elements.len())
            .map(|i| letters.width(&number(i)))
            .fold(0.0, f64::max);
        let step = letters.size * LINE;
        let border = Stroke {
            width: 0.6,
            color: letters.color,
            dash: Vec::new(),
        };
        for (i, element) in elements.iter().enumerate() {
            let words = self.resolved(&text(element, "Text"));
            let lines = letters.wrapped(&words, (wide - widest - side).max(20.0));
            let base = y - 0.95 * letters.size;
            self.canvas
                .letters(&number(i), &letters, [x, base], 0.0, Align::Start);
            if text(element, "BorderStyle") != "None" {
                let plain = letters.width(&(i + 1).to_string());
                self.canvas
                    .frame([x - 2.0, y - step, x + plain + 2.0, y], &border);
            }
            let first = self::number(element, "FirstLineIndent").unwrap_or(0.0);
            for (row, line) in lines.iter().enumerate() {
                let indent = if row == 0 { first } else { 0.0 };
                let at = [x + widest + side + indent, base - step * row as f64];
                self.canvas.letters(line, &letters, at, 0.0, Align::Start);
            }
            y -= step * lines.len().max(1) as f64 + below;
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
        let goes_left = text(item, "ElbowPosition") == "Right";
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
        let tall = letters.size * LINE * lines.len() as f64;
        let left = if goes_left {
            end[0] - wide - 6.0
        } else {
            end[0]
        };
        let space = [
            left,
            end[1] - tall / 2.0,
            left + wide + 6.0,
            end[1] + tall / 2.0,
        ];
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
        // Both ends of one line, or the ends of two things that are closest to the dimension.
        let pick = |anchor: &Anchor, which: usize| -> Option<At> {
            if anchor.points.is_empty() || view.is_none() {
                return Some(place.back()?.apply(anchor.page));
            }
            if start.name == end.name && anchor.points.len() > 1 {
                return anchor.points.get(which).copied();
            }
            let far = |p: &At| dot(minus(*p, reference), out).abs();
            anchor
                .points
                .iter()
                .copied()
                .min_by(|a, b| far(a).total_cmp(&far(b)))
        };
        let ends = [pick(&start, 0)?, pick(&end, 1)?];
        let onto = |p: At| along(p, out, dot(minus(reference, p), out));
        let line = ends.map(|p| place.apply(onto(p)));
        let ends = ends.map(|p| place.apply(p));
        let length = (line[1][0] - line[0][0]).hypot(line[1][1] - line[0][1]) / scale;
        Some(Measured { ends, line, length })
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
        let words = self.dimension_text(item, measured.length);
        let wide = letters.width(&words);
        let [from, to] = measured.line;
        let Some(way) = unit(minus(to, from)) else {
            return;
        };
        let long = dot(minus(to, from), way);
        let is_aligned = text(item, "TextPosition").ends_with("Aligned");
        // From left to right, or from the bottom up.
        let reading = if way[0] < -1e-6 || (way[0].abs() <= 1e-6 && way[1] < 0.0) {
            way.map(|v| -v)
        } else {
            way
        };
        let turn = if is_aligned {
            reading[1].atan2(reading[0]).to_degrees()
        } else {
            0.0
        };
        let taken = if is_aligned || way[1].abs() < 0.5 {
            wide
        } else {
            letters.size * LINE
        };
        let fits_arrows = long > 2.5 * arrow.length;
        let fits_text = long > taken + 2.5 * arrow.length;
        let middle = along(from, way, long / 2.0);
        // The line has a gap for the text, or the text is beside it.
        let free = taken / 2.0 + 3.0;
        let at = if fits_text {
            self.canvas.line(&[from, along(middle, way, -free)], &line);
            self.canvas.line(&[along(middle, way, free), to], &line);
            middle
        } else {
            self.canvas.line(&[from, to], &line);
            let up = [-reading[1], reading[0]];
            let level = if is_aligned {
                letters.size
            } else {
                letters.size.max(up[0].abs() * (wide / 2.0 + 3.0))
            };
            along(middle, up, level)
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
        self.write_at(&words, &letters, at, turn);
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

    pub fn dimension_text(&self, item: &Element, measured: f64) -> String {
        let format = self.shared.units.of(item);
        let length = match flag(item, "IsValueOverridden") {
            true => number(item, "OverriddenValue").unwrap_or(measured),
            false => measured,
        };
        let [more, less] =
            ["PositiveTolerance", "NegativeTolerance"].map(|n| number(item, n).unwrap_or(0.0));
        let body = match text(item, "ToleranceType").as_str() {
            "None" | "" => format.length(length),
            "Symmetric" => format.with_tolerance(length, more, more),
            "Limit" => format!(
                "{} / {}",
                format.length(length + more),
                format.length(length - less)
            ),
            _ => format.with_tolerance(length, more, less),
        };
        let [before, after] = ["TextPrefix", "TextSuffix"].map(|n| text(item, n));
        let mut words = format!("{before}{body}{after}");
        if flag(item, "ShowAdditionalText") {
            words = format!("{words} {}", self.resolved(&text(item, "AdditionalText")));
        }
        words
    }
}
