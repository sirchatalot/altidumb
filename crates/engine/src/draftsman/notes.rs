//! Notes, callouts and dimensions.

use altium_io::xml::Element;

use super::canvas::{Align, Filling, Lettering, Placement, Stroke};
use super::draw::{Drawer, kind_of};
use super::facts::{BomRow, ring_of};
use super::styles::Arrow;
use super::values::{At, flag, number, point, text, whole};

/// How far the line goes on behind an arrow that is outside. Measured in PDF files that Altium made.
const TAIL: f64 = 5.1;

/// The end of a dimension or a callout, in the positions of the view that it belongs to.
#[derive(Debug, Clone)]
pub struct Anchor {
    /// One point, or the two ends of a line.
    pub points: Vec<At>,
    /// The middle and the radius of an arc, and then where it starts, its middle, and where it ends.
    pub arc: Option<(At, f64, [At; 3])>,
    /// The line or point itself, by name.
    pub name: String,
    pub view: Option<i64>,
    pub page: At,
}

pub fn anchor(element: &Element) -> Option<Anchor> {
    let all = element
        .at("Snap/Points")
        .into_iter()
        .flat_map(Element::children);
    let points: Vec<At> = all
        .filter_map(|p| Some([number(p, "X")?, number(p, "Y")?]))
        .collect();
    let view = whole(element, "SnapTargetItemId").filter(|id| *id > 0);
    let arc = || {
        let arc = element.at("Snap/Arc")?;
        let ends = ["StartPoint", "MiddlePoint", "EndPoint"].map(|n| point(arc, n));
        let radius = number(arc, "Radius").filter(|r| *r > 0.0)?;
        Some((
            point(arc, "Center")?,
            radius,
            [ends[0]?, ends[1]?, ends[2]?],
        ))
    };
    // Older files only have it in the name: where it starts, where it ends, its middle, and its center.
    let named = || {
        let name = text(element, "SnapId");
        let numbers = name.split("|Arc:").nth(1)?.split(',');
        let numbers: Vec<f64> = numbers
            .map(|n| n.trim().parse())
            .collect::<Result<_, _>>()
            .ok()?;
        let [[ax, ay], [bx, by], [mx, my], [cx, cy]] =
            *<&[At; 4]>::try_from(numbers.as_chunks::<2>().0).ok()?;
        let radius = (ax - cx).hypot(ay - cy);
        let is_right = radius > 0.0 && radius.is_finite();
        is_right.then_some(([cx, cy], radius, [[ax, ay], [mx, my], [bx, by]]))
    };
    Some(Anchor {
        points,
        arc: arc().or_else(named),
        name: text(element, "SnapId"),
        view,
        page: point(element, "PointOnPage")?,
    })
}

pub fn minus(a: At, b: At) -> At {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn along(a: At, [x, y]: At, far: f64) -> At {
    [a[0] + x * far, a[1] + y * far]
}

pub fn dot(a: At, b: At) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub fn unit(a: At) -> Option<At> {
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
pub fn reading(way: At) -> At {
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
                let y = y + (0.35 * letters.size + letters.line() * i as f64);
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
        let step = letters.line();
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
            let first = y - (tall - step * lines.len().max(1) as f64) / 2.0 - letters.ascent();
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

    pub fn arrow(&mut self, tip: At, from: At, arrow: Arrow, line: &Stroke) {
        // As files number them: 0 is none at all, 1 a filled arrow, 2 a filled circle and 5 an open arrow.
        if arrow.head == 0 {
            return;
        }
        if arrow.head == 2 {
            let radius = arrow.width / 2.0;
            let dot: Vec<At> = (0..24)
                .map(|step| {
                    let (sin, cos) = (f64::from(step) * 15.0).to_radians().sin_cos();
                    [tip[0] + radius * cos, tip[1] + radius * sin]
                })
                .collect();
            self.canvas.area(&[dot], Filling::Solid(line.color));
            return;
        }
        let Some(way) = unit(minus(tip, from)) else {
            return;
        };
        let back = along(tip, way, -arrow.length);
        let side = [-way[1], way[0]];
        let corners = [
            along(back, side, arrow.width / 2.0),
            along(back, side, -arrow.width / 2.0),
        ];
        if arrow.head == 5 {
            self.canvas.line(&[corners[0], tip, corners[1]], line);
        } else {
            self.canvas.area(
                &[vec![tip, corners[0], corners[1]]],
                Filling::Solid(line.color),
            );
        }
    }

    /// Draws the head of an arrow outside of what it points at, with a bit of line behind it.
    pub fn arrow_outside(&mut self, tip: At, way: At, arrow: Arrow, line: &Stroke) {
        let tail = along(tip, way, arrow.length + TAIL);
        self.canvas.line(&[tip, tail], line);
        self.arrow(tip, tail, arrow, line);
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
        let is_on_line = text(item, "ElbowStyle") == "ElbowUnderTag";
        let sources = item.at("Sources").into_iter().flat_map(Element::children);
        let sources: Vec<(String, String)> = sources.map(|s| self.callout_text(item, s)).collect();
        let lines: Vec<String> = sources
            .iter()
            .flat_map(|(t, _)| t.lines().map(str::to_owned))
            .collect();
        let wide = lines.iter().map(|l| letters.width(l)).fold(0.0, f64::max);
        let tall = letters.line() * lines.len() as f64;
        if is_on_line {
            let end = [elbow[0] + way * long.max(wide), elbow[1]];
            self.canvas.line(&[elbow, end], &line);
            let [l, r] = [elbow[0].min(end[0]), elbow[0].max(end[0])];
            let space = [l, end[1], r, end[1] + tall];
            self.canvas
                .lines(&lines, &letters, space, Align::Middle, Align::Middle);
            return;
        }
        self.canvas.line(&[elbow, end], &line);
        let border = sources.iter().map(|(_, border)| border.as_str());
        let border = border.into_iter().find(|b| !b.is_empty() && *b != "None");
        // Two millimeters around the text, and never narrower than high.
        let around = 4.0 * 96.0 / 25.4;
        let (mut high, mut broad) = (tall + around, (wide + around).max(tall + around));
        if border == Some("Circle") {
            high = wide.hypot(tall) + around;
            broad = high;
        } else if border == Some("Square") {
            high = high.max(broad);
        }
        let left = if goes_left { end[0] - broad } else { end[0] };
        let space = [left, end[1] - high / 2.0, left + broad, end[1] + high / 2.0];
        self.canvas
            .lines(&lines, &letters, space, Align::Middle, Align::Middle);
        // Older files have no line of its own for the border.
        let border_line = match item.at("BorderLineStyleId") {
            Some(_) => styles.line(item, "BorderLineStyleId"),
            None => line,
        };
        match border {
            Some("Circle" | "Oblong") => {
                let middle = [f64::midpoint(space[0], space[2]), end[1]];
                let ring = ring_of(&(middle, [broad, high], [1.0, 0.0], high / 2.0));
                self.canvas.ring(&ring, &border_line);
            }
            Some("Underline") => {
                let under = [[space[0], space[1]], [space[2], space[1]]];
                self.canvas.line(&under, &border_line);
            }
            Some(_) => self.canvas.frame(space, &border_line),
            None => {}
        }
    }

    /// What a callout says, and whether there is a box around it.
    fn callout_text(&self, item: &Element, source: &Element) -> (String, String) {
        let own = text(source, "BorderStyle");
        // What it points at starts with what it belongs to, which can be a component.
        let target = text(item, "TargetAnchor/SnapId");
        let target = target.split('|').nth(1).unwrap_or_default();
        let facts = &self.shared.facts;
        match text(source, "SourceType").as_str() {
            "BomItem" => {
                let mut rows = facts.bom.iter().enumerate();
                let row = rows.find(|(_, r)| r.designators.iter().any(|d| d == target));
                let number = |(i, row): (usize, &BomRow)| {
                    row.number().map_or((i + 1).to_string(), str::to_owned)
                };
                return (row.map_or("?".to_owned(), number), own);
            }
            "ComponentParameter" => {
                let mut parts = facts.kinds.iter().flat_map(|k| &k.parts);
                let Some(part) = parts.find(|p| p.designator == target) else {
                    return ("?".to_owned(), own);
                };
                let wanted = text(source, "ComponentParameter/SchematicParameter");
                let words = match text(source, "ComponentParameter/BomColumnType").as_str() {
                    "Comment" => part.comment.clone(),
                    _ if wanted.is_empty() => part.designator.clone(),
                    _ => {
                        let mut all = part.parameters.iter();
                        all.find(|(name, _)| *name == wanted)
                            .map_or("?".to_owned(), |(_, value)| value.clone())
                    }
                };
                return (words, own);
            }
            "NoteItem" => {}
            _ => return (self.resolved(&text(source, "CustomText")), own),
        }
        let wanted = text(source, "NoteElementId");
        for note in self.items.iter().filter(|i| kind_of(i) == "Note") {
            let elements = note.at("Elements").into_iter().flat_map(Element::children);
            for (i, element) in elements.enumerate() {
                if text(element, "Id") == wanted {
                    let border = if own == "None" {
                        text(element, "BorderStyle")
                    } else {
                        own
                    };
                    return ((i + 1).to_string(), border);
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
        let is_one = start.name == end.name && start.points == end.points;
        let pick = |anchor: &Anchor, which: usize| -> At {
            if anchor.points.is_empty() || view.is_none() {
                return anchor.page;
            }
            let points = || anchor.points.iter().map(|p| place.apply(*p));
            if is_one && anchor.points.len() > 1 {
                return points().nth(which).unwrap_or(anchor.page);
            }
            let far = |p: &At| dot(*p, out) * side;
            let nearest = points().max_by(|a, b| far(a).total_cmp(&far(b)));
            nearest.unwrap_or(anchor.page)
        };
        let ends = [pick(&start, 0), pick(&end, 1)];
        // The reference is counted on the paper, whatever the scale of the view is. It starts at the last of two
        // things, but at the first end of a single line.
        let base = ends[usize::from(!is_one)];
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
        let tall = letters.line() * words.len() as f64;
        let [from, to] = measured.line;
        let Some(way) = unit(minus(to, from)) else {
            return;
        };
        let long = dot(minus(to, from), way);
        let position = text(item, "TextPosition");
        let is_aligned = position.ends_with("Aligned");
        // The text stands on the line, instead of in a gap.
        let is_above = position.starts_with("Outside");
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
        let at = if is_above {
            let ends = [
                (middle - free).min(0.0),
                if middle > long { middle + free } else { long },
            ];
            let ends = if is_between { [0.0, long] } else { ends };
            self.canvas.line(&ends.map(|a| along(from, way, a)), &line);
            let up = [-reading[1], reading[0]];
            let level = if is_aligned {
                0.55 * letters.size + tall - letters.line()
            } else {
                (tall / 2.0 + 0.2 * letters.size).max(up[0].abs() * (wide / 2.0 + 3.0))
            };
            along(measured.text, up, level)
        } else if fits_text || !is_between {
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
                self.arrow_outside(tip, way.map(|v| v * sign), arrow, &line);
            }
        }
        let down = Placement::turned(turn).apply([0.0, -letters.line()]);
        for (i, line) in words.iter().enumerate() {
            let by = i as f64 - (words.len() - 1) as f64 / 2.0;
            let at = [at[0] + by * down[0], at[1] + by * down[1]];
            self.write_at(line, &letters, at, turn);
        }
    }

    /// Writes a line with its middle at a point.
    pub fn write_at(&mut self, words: &str, letters: &Lettering, at: At, turn: f64) {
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
    pub fn dimension_lines(&self, item: &Element, measured: f64) -> Vec<String> {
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
