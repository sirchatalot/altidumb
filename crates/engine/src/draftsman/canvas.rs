//! Draws on a sheet of paper, in the units of a drawing: 1/96 inch, with Y up.

use scene::{Color, Font, Painter, Picture, Point, Scene, Shape, Word};

use super::values::At;

/// How many mils the unit of a drawing is.
pub const MIL: f64 = 1000.0 / 96.0;

/// Turns (x, y) into (a x + c y + e, b x + d y + f).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement(pub [f64; 6]);

impl Placement {
    pub const NONE: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn moved([x, y]: At) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub fn scaled(x: f64, y: f64) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    /// Counterclockwise. Quarters of a turn are exact.
    pub fn turned(degrees: f64) -> Self {
        let (sin, cos) = match degrees.rem_euclid(360.0) {
            0.0 => (0.0, 1.0),
            90.0 => (1.0, 0.0),
            180.0 => (0.0, -1.0),
            270.0 => (-1.0, 0.0),
            other => other.to_radians().sin_cos(),
        };
        Self([cos, sin, -sin, cos, 0.0, 0.0])
    }

    pub fn apply(self, [x, y]: At) -> At {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    /// Does this, and then `next`.
    pub fn then(self, next: Self) -> Self {
        let Self([a, b, c, d, e, f]) = self;
        let [o, x, y] = [[e, f], [a + e, b + f], [c + e, d + f]].map(|p| next.apply(p));
        Self([
            x[0] - o[0],
            x[1] - o[1],
            y[0] - o[0],
            y[1] - o[1],
            o[0],
            o[1],
        ])
    }

    /// Takes back what this does, or nothing if that can't be.
    pub fn back(self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let size = a * d - b * c;
        if size.abs() < 1e-12 {
            return None;
        }
        let [a, b, c, d] = [d / size, -b / size, -c / size, a / size];
        Some(Self([a, b, c, d, -(a * e + c * f), -(b * e + d * f)]))
    }

    /// The bounds of a box after this: left, bottom, right and top.
    pub fn bounds(self, [l, b, r, t]: [f64; 4]) -> [f64; 4] {
        around([[l, b], [r, b], [r, t], [l, t]].map(|p| self.apply(p))).unwrap_or_default()
    }
}

/// Left, bottom, right and top of some points.
pub fn around(points: impl IntoIterator<Item = At>) -> Option<[f64; 4]> {
    let boxes = points.into_iter().map(|[x, y]| [x, y, x, y]);
    boxes.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lettering {
    pub family: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub color: Color,
}

impl Lettering {
    /// The distance between lines, and how far above the lower edge of its line a text stands, for a font size of 1.
    /// Each font has its own. For Arial, Roboto and GOST they were measured in PDF files that Altium made, and for the
    /// others the distance is what the makers of the fonts say.
    fn spacing(&self) -> [f64; 2] {
        let family = self.family.to_lowercase();
        match family.as_str() {
            "roboto" => [1.2, 0.225],
            "calibri" | "cambria" | "century gothic" => [1.22, 0.225],
            "segoe ui" => [1.33, 0.25],
            "arial black" => [1.41, 0.3],
            name if name.contains("gost") => [1.407, 0.39],
            _ => [1.15, 0.225],
        }
    }

    /// The distance between lines.
    pub fn line(&self) -> f64 {
        self.spacing()[0] * self.size
    }

    /// How far the letters of the first line are below its top.
    pub fn ascent(&self) -> f64 {
        let [line, below] = self.spacing();
        (line - below) * self.size
    }

    fn font(&self) -> Font<'_> {
        Font {
            family: &self.family,
            bold: self.bold,
            italic: self.italic,
        }
    }

    pub fn width(&self, text: &str) -> f64 {
        scene::text_width(self.font(), self.size, text)
    }

    /// Breaks a text into lines that are no wider than `width`, at its spaces and between the parts of a name.
    pub fn wrapped(&self, text: &str, width: f64) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let mut line = String::new();
            let words = paragraph.split_whitespace().flat_map(|word| {
                let parts = parts_of(word).into_iter().enumerate();
                parts.map(|(i, part)| (if i == 0 { " " } else { "" }, part))
            });
            for (space, word) in words {
                let longer = if line.is_empty() {
                    word.to_owned()
                } else {
                    format!("{line}{space}{word}")
                };
                if line.is_empty() || self.width(&longer) <= width {
                    line = longer;
                } else {
                    lines.push(std::mem::replace(&mut line, word.to_owned()));
                }
                // A word that is too long by itself, such as the name of a footprint, goes on below.
                while width > 0.0 && self.width(&line) > width {
                    let fits = |end: &usize| self.width(&line[..*end]) <= width;
                    let ends = line.char_indices().map(|(i, _)| i).skip(1);
                    let end = ends.take_while(fits).last();
                    let end = end.unwrap_or_else(|| line.chars().next().map_or(0, char::len_utf8));
                    if end >= line.len() {
                        break;
                    }
                    let rest = line.split_off(end);
                    lines.push(std::mem::replace(&mut line, rest));
                }
            }
            lines.push(line);
        }
        lines
    }
}

/// Where a word can be broken: after a hyphen, unless it belongs to a number.
fn parts_of(word: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for (i, _) in word.match_indices('-').filter(|(i, _)| *i > 0) {
        let next = word[i + 1..].chars().next();
        if next.is_some_and(char::is_alphabetic) {
            parts.push(&word[from..=i]);
            from = i + 1;
        }
    }
    parts.push(&word[from..]);
    parts
}

/// Where a text is along a line or a side: at its start, its middle or its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Middle,
    End,
}

impl Align {
    /// `Top` and `Left` are the start.
    /// By its name, or by its number in some kinds of objects.
    pub fn of(name: &str) -> Self {
        match name {
            "Center" | "1" => Self::Middle,
            "Right" | "Bottom" | "2" => Self::End,
            _ => Self::Start,
        }
    }

    fn part(self) -> f64 {
        match self {
            Self::Start => 0.0,
            Self::Middle => 0.5,
            Self::End => 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub color: Color,
    /// Dashes and gaps in turn, or none for a line without gaps.
    pub dash: Vec<f64>,
}

/// How an area is filled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Filling {
    Solid(Color),
    /// Lines at angles in degrees, with their distance, width and color.
    Hatch {
        angles: [f64; 2],
        both: bool,
        gap: f64,
        width: f64,
        color: Color,
    },
}

pub struct Canvas {
    painter: Painter,
    words: Vec<Word>,
    pictures: Vec<Picture>,
    object: u32,
    pub place: Placement,
    /// How far texts are turned, and around what, besides what each of them asks for.
    pub spin: (f64, At),
}

impl Canvas {
    pub fn new() -> Self {
        Self {
            painter: Painter::new(),
            words: Vec::new(),
            pictures: Vec::new(),
            object: scene::NO_OBJECT,
            place: Placement::NONE,
            spin: (0.0, [0.0; 2]),
        }
    }

    /// What is drawn from here on belongs to an object.
    pub fn set_object(&mut self, object: u32) {
        self.object = object;
        self.painter.set_object(object);
    }

    /// Everything is on one layer, and pictures are in front of it.
    pub fn finish(mut self) -> Scene {
        self.painter.finish_layer(0);
        let mut scene = self.painter.finish();
        scene.words = self.words;
        scene.pictures = self.pictures;
        scene
    }

    fn at(&self, point: At) -> Point {
        self.place.apply(point).map(|v| (v * MIL) as f32)
    }

    /// Joins points with lines. Their width doesn't grow with the scale of a view.
    pub fn line(&mut self, points: &[At], stroke: &Stroke) {
        self.copper(points, stroke, false);
    }

    /// The same. If it is real, as copper is, its width belongs to what is drawn, and grows with the scale.
    pub fn copper(&mut self, points: &[At], stroke: &Stroke, is_real: bool) {
        let [a, b, ..] = self.place.0;
        let scale = if is_real { a.hypot(b) } else { 1.0 };
        let width = (stroke.width.max(0.1) * scale * MIL) as f32;
        let points: Vec<_> = points.iter().map(|p| self.at(*p)).collect();
        if stroke.dash.is_empty() {
            self.painter.draw_lines(&points, width, stroke.color);
            return;
        }
        for [from, to] in dashes(&points, &stroke.dash) {
            self.painter.draw_line(from, to, width, stroke.color);
        }
    }

    pub fn ring(&mut self, points: &[At], stroke: &Stroke) {
        let mut points = points.to_vec();
        points.extend(points.first().copied());
        self.line(&points, stroke);
    }

    /// Fills what is inside an odd number of rings.
    pub fn area(&mut self, rings: &[Vec<At>], filling: Filling) {
        let placed = rings
            .iter()
            .map(|ring| ring.iter().map(|p| self.at(*p)).collect());
        let placed: Vec<Vec<Point>> = placed.collect();
        match filling {
            Filling::Solid(color) => {
                if let Some((first, holes)) = placed.split_first().filter(|_| color[3] > 0) {
                    self.painter.draw_area(first, holes, color);
                }
            }
            Filling::Hatch {
                angles,
                both,
                gap,
                width,
                color,
            } => {
                let [gap, width] = [gap, width].map(|v| (v * MIL) as f32);
                for angle in angles.iter().take(if both { 2 } else { 1 }) {
                    for [from, to] in hatched(&placed, *angle as f32, gap) {
                        self.painter.draw_line(from, to, width, color);
                    }
                }
            }
        }
    }

    pub fn rectangle(&mut self, [l, b, r, t]: [f64; 4], filling: Filling) {
        self.area(&[vec![[l, b], [r, b], [r, t], [l, t]]], filling);
    }

    pub fn frame(&mut self, [l, b, r, t]: [f64; 4], stroke: &Stroke) {
        self.ring(&[[l, b], [r, b], [r, t], [l, t]], stroke);
    }

    /// Writes a line of text that stands on a point of the paper, whatever the scale and direction of a view are.
    pub fn letters(&mut self, text: &str, style: &Lettering, at: At, degrees: f64, align: Align) {
        if text.is_empty() || style.color[3] == 0 {
            return;
        }
        let width = style.width(text);
        let (more, [x, y]) = self.spin;
        let spin = Placement::moved([-x, -y]).then(Placement::turned(more));
        let at = spin.then(Placement::moved([x, y])).apply(at);
        let turn = Placement::turned(degrees + more);
        let start = turn.apply([-width * align.part(), 0.0]);
        let start = [at[0] + start[0], at[1] + start[1]];
        let place = turn.then(Placement::moved(start));
        let put = |p: At| place.apply(p).map(|v| (v * MIL) as f32);
        for triangle in scene::text_triangles(style.font(), style.size, text) {
            let corners = triangle.map(|[x, y]| put([x.into(), y.into()]));
            self.painter
                .push(Shape::triangle(corners, style.color, self.object));
        }
        if style.underlined {
            let (from, to) = (
                put([0.0, -0.12 * style.size]),
                put([width, -0.12 * style.size]),
            );
            self.painter
                .draw_line(from, to, (0.06 * style.size * MIL) as f32, style.color);
        }
        let (from, to) = (put([0.0, 0.0]), put([width, 0.0]));
        self.words.push(Word {
            layer: 0,
            text: text.to_owned(),
            at: from,
            along: [to[0] - from[0], to[1] - from[1]],
            height: (style.size * MIL) as f32,
        });
    }

    /// Writes lines into a box of the paper, given by its left, bottom, right and top.
    pub fn lines(
        &mut self,
        lines: &[String],
        style: &Lettering,
        space: [f64; 4],
        across: Align,
        down: Align,
    ) {
        let [l, b, r, t] = space;
        let step = style.line();
        let free = (t - b) - step * lines.len() as f64;
        let top = t - free * down.part();
        let x = l + (r - l) * across.part();
        for (i, line) in lines.iter().enumerate() {
            let y = top - step * i as f64 - style.ascent();
            self.letters(line, style, [x, y], 0.0, across);
        }
    }

    /// Remembers how much was drawn, for [`Self::cut_since`].
    pub fn mark(&self) -> [usize; 2] {
        [self.painter.count(), self.words.len()]
    }

    /// Leaves only what is within a ring of what was drawn since a mark. The ring has no dents, and goes
    /// counterclockwise.
    pub fn cut_since(&mut self, [shapes, words]: [usize; 2], ring: &[At]) {
        let edge: Vec<Point> = ring.iter().map(|p| self.at(*p)).collect();
        self.painter.cut_since(shapes, &edge);
        let is_inside = |p: Point| scene::is_within(p, &edge);
        let mut all = self.words.split_off(words);
        all.retain(|w| is_inside(w.at));
        self.words.append(&mut all);
    }

    pub fn picture(&mut self, [l, b, r, t]: [f64; 4], turns: u32, data: Vec<u8>) {
        self.pictures.push(Picture {
            before: 1,
            object: self.object,
            bounds: [l, b, r, t].map(|v| (v * MIL) as f32),
            turns,
            data,
        });
    }
}

/// Cuts lines into dashes. The pattern goes on around corners.
fn dashes(points: &[Point], pattern: &[f64]) -> Vec<[Point; 2]> {
    let pattern: Vec<f32> = pattern.iter().map(|v| (v.max(0.0) * MIL) as f32).collect();
    let whole: f32 = pattern.iter().sum();
    let pairs = points.windows(2).map(|p| [p[0], p[1]]);
    // So many dashes that nobody could tell them apart.
    let length: f32 = pairs
        .clone()
        .map(|[a, b]| (b[0] - a[0]).hypot(b[1] - a[1]))
        .sum();
    if !(whole > 1.0 && length / whole < 20_000.0) {
        return pairs.collect();
    }
    let mut found = Vec::new();
    let (mut part, mut left) = (0, pattern[0]);
    for [a, b] in pairs {
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let on = |d: f32| {
            [
                a[0] + (b[0] - a[0]) * d / length,
                a[1] + (b[1] - a[1]) * d / length,
            ]
        };
        let mut at = 0.0;
        while at < length {
            let step = left.min(length - at);
            if part % 2 == 0 {
                found.push([on(at), on(at + step)]);
            }
            at += step;
            left -= step;
            if left <= 0.0 {
                part = (part + 1) % pattern.len();
                left = pattern[part].max(0.01);
            }
        }
    }
    found
}

/// Parallel lines inside some rings.
fn hatched(rings: &[Vec<Point>], degrees: f32, gap: f32) -> Vec<[Point; 2]> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    // Turned so that the lines are level.
    let level = |[x, y]: Point| [x * cos + y * sin, y * cos - x * sin];
    let back = |[x, y]: Point| [x * cos - y * sin, x * sin + y * cos];
    let sides = rings
        .iter()
        .flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1)));
    let sides: Vec<_> = sides.map(|(a, b)| (level(*a), level(*b))).collect();
    let heights = || sides.iter().map(|(a, _)| a[1]);
    let (low, high) = (
        heights().fold(f32::MAX, f32::min),
        heights().fold(f32::MIN, f32::max),
    );
    let mut found = Vec::new();
    if !(gap > 0.0 && (high - low) / gap < 5000.0) {
        return found;
    }
    let mut y = (low / gap).ceil() * gap;
    while y < high {
        let crossed = sides.iter().filter(|(a, b)| (a[1] <= y) != (b[1] <= y));
        let mut xs: Vec<f32> = crossed
            .map(|(a, b)| a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]))
            .collect();
        xs.sort_by(f32::total_cmp);
        found.extend(
            xs.as_chunks::<2>()
                .0
                .iter()
                .map(|[a, b]| [back([*a, y]), back([*b, y])]),
        );
        y += gap;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placements_can_be_taken_back() {
        let place = Placement::scaled(-2.0, 2.0)
            .then(Placement::turned(90.0))
            .then(Placement::moved([5.0, 7.0]));
        assert_eq!(place.apply([1.0, 3.0]), [-1.0, 5.0]);
        let back = place.back().unwrap().apply([-1.0, 5.0]);
        assert!((back[0] - 1.0).abs() < 1e-9 && (back[1] - 3.0).abs() < 1e-9);
        assert_eq!(place.bounds([0.0, 0.0, 1.0, 3.0]), [-1.0, 5.0, 5.0, 7.0]);
        assert!(Placement::scaled(0.0, 1.0).back().is_none());
    }

    #[test]
    fn hatches_stay_inside_and_leave_holes() {
        let square = |l: f32, r: f32| vec![[l, l], [r, l], [r, r], [l, r]];
        let lines = hatched(&[square(0.0, 10.0), square(4.0, 6.0)], 0.0, 2.5);
        // At 0, 2.5, 5 and 7.5. The one at 5 is cut in two.
        assert_eq!(lines.len(), 5);
        let long: f32 = lines.iter().map(|[a, b]| (a[0] - b[0]).abs()).sum();
        assert!((long - 38.0).abs() < 1e-3, "{long}");
    }

    #[test]
    fn dashes_go_on_around_corners() {
        let mil = MIL as f32;
        let points = [[0.0, 0.0], [3.0 * mil, 0.0], [3.0 * mil, 3.0 * mil]];
        let found = dashes(&points, &[2.0, 2.0]);
        let ends: Vec<_> = found
            .iter()
            .map(|d| d.map(|p| p.map(|v| (v / mil).round())))
            .collect();
        assert_eq!(ends, [[[0.0, 0.0], [2.0, 0.0]], [[3.0, 1.0], [3.0, 3.0]]]);
    }
}
