//! Dimensions of arcs and angles, scales along an edge, marks for centers, and symbols for surfaces.
//!
//! How large everything is was measured in PDF files that Altium made.

use altium_io::xml::Element;

use super::canvas::{Align, Lettering, Placement, Stroke};
use super::draw::{Drawer, ViewPlace};
use super::notes::{Anchor, along, anchor, dot, minus, reading, unit};
use super::values::{At, flag, number, point, text, whole};

/// Two millimeters, which Altium often leaves free.
const FREE: f64 = 2.0 * 96.0 / 25.4;
/// More lines than this on one scale are not readable, and only come from damaged files.
const MOST_MARKS: f64 = 2000.0;

fn angle(way: At) -> f64 {
    way[1].atan2(way[0]).to_degrees()
}

fn on([x, y]: At, radius: f64, degrees: f64) -> At {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [x + radius * cos, y + radius * sin]
}

fn leader_is_left(elbow: At, center: At) -> bool {
    elbow[0] < center[0]
}

fn measured_across(item: &Element, radius: f64) -> f64 {
    let is_diameter =
        super::draw::kind_of(item) == "DiametralDimension" || text(item, "ValueMode") == "Diameter";
    if is_diameter { 2.0 * radius } else { radius }
}

/// Where two endless lines cross.
pub fn crossing(a: [At; 2], b: [At; 2]) -> Option<At> {
    let (p, r) = (a[0], unit(minus(a[1], a[0]))?);
    let (q, s) = (b[0], unit(minus(b[1], b[0]))?);
    let turned = r[0] * s[1] - r[1] * s[0];
    if turned.abs() < 1e-6 {
        return None;
    }
    let between = minus(q, p);
    Some(along(
        p,
        r,
        (between[0] * s[1] - between[1] * s[0]) / turned,
    ))
}

/// An arc on the paper.
#[derive(Debug, Clone, Copy)]
struct Round {
    center: At,
    radius: f64,
    /// The angles between which it is really there, counterclockwise.
    from: f64,
    sweep: f64,
}

/// Where an angular dimension is.
pub struct Angled {
    pub center: At,
    pub radius: f64,
    /// The directions of its two sides, counterclockwise.
    pub sides: [f64; 2],
    /// The ends of the lines that it measures.
    pub ends: [[At; 2]; 2],
    pub text: f64,
}

impl Drawer<'_> {
    fn target(&self, item: &Element<'static>, name: &str) -> Option<(Anchor, Option<ViewPlace>)> {
        let anchor = anchor(item.at(name)?)?;
        let view = anchor.view.and_then(|id| self.views.get(&id)).copied();
        Some((anchor, view))
    }

    fn round(&self, item: &Element<'static>) -> Option<(Round, f64)> {
        let (anchor, view) = self.target(item, "TargetAnchor")?;
        let (center, radius, ends) = anchor.arc?;
        let (place, scale) = view.map_or((Placement::NONE, 1.0), |v| (v.place, v.scale));
        let center = place.apply(center);
        let [start, middle, end] = ends.map(|p| angle(minus(place.apply(p), center)));
        // A view from below turns arcs around.
        let (from, sweep) = {
            let whole = (end - start).rem_euclid(360.0);
            if start == end {
                (start, 360.0)
            } else if (middle - start).rem_euclid(360.0) <= whole {
                (start, whole)
            } else {
                (end, 360.0 - whole)
            }
        };
        let round = Round {
            center,
            radius: radius * scale,
            from,
            sweep,
        };
        Some((round, radius))
    }

    /// The middle of what a dimension of an arc points at.
    pub fn round_middle(&self, item: &Element<'static>) -> Option<At> {
        Some(self.round(item)?.0.center)
    }

    /// The radius or the diameter that it says.
    pub fn round_value(&self, item: &Element<'static>) -> Option<f64> {
        Some(measured_across(item, self.round(item)?.1))
    }

    /// What a dimension of an arc points at, and where its line bends.
    pub fn round_points(&self, item: &Element<'static>) -> Option<[At; 2]> {
        let (round, _) = self.round(item)?;
        let leader = point(item, "Leader").unwrap_or([30.0, 30.0]);
        // It is how far the bend is from the middle, which can be inside of the arc.
        let tip = along(round.center, unit(leader)?, round.radius);
        let [x, y] = round.center;
        Some([tip, [x + leader[0], y + leader[1]]])
    }

    /// The radius or the diameter of an arc.
    pub fn round_dimension(&mut self, item: &Element<'static>, is_across: bool) {
        let (Some((round, radius)), Some([tip, elbow])) =
            (self.round(item), self.round_points(item))
        else {
            return;
        };
        let styles = &self.shared.styles;
        let line = styles.line(item, "DimensionLineStyleId");
        let extension = styles.line(item, "ExtensionLineStyleId");
        let arrow = styles.arrow(item, "ArrowStyleId");
        let letters = styles.letters(item, "FontStyleId", "UseDocumentFont", "TextColor");
        let Some(way) = unit(minus(tip, round.center)) else {
            return;
        };
        let back = way.map(|v| -v);
        let far = along(round.center, back, round.radius);
        // The arc goes on to where the line meets it.
        let mut tips = vec![tip];
        if is_across {
            tips.push(far);
        }
        for tip in tips {
            let at = angle(minus(tip, round.center));
            let after = (at - round.from).rem_euclid(360.0);
            if after <= round.sweep {
                continue;
            }
            let (from, to) = if after - round.sweep < 360.0 - after {
                (round.from + round.sweep, round.from + after)
            } else {
                (round.from + after, round.from + 360.0)
            };
            let points = super::facts::arc(round.center, round.radius, from, to);
            self.canvas.line(&points, &extension);
        }
        let is_inside = dot(minus(elbow, tip), way) < 0.0;
        self.canvas.line(&[elbow, tip], &line);
        if is_across {
            self.canvas.line(&[tip, far], &line);
            self.arrow(tip, elbow, arrow, &line);
            self.arrow_outside(far, back, arrow, &line);
        } else {
            if round.radius > arrow.length && !is_inside {
                self.canvas.line(&[tip, round.center], &line);
            }
            self.arrow(tip, elbow, arrow, &line);
        }
        let value = measured_across(item, radius);
        let mut above = self.dimension_lines(item, value);
        let more = self.resolved(&text(item, "AdditionalText"));
        let below = flag(item, "ShowAdditionalText") && !more.is_empty();
        if below {
            // It was put behind the value, as in dimensions along a line.
            if let Some(last) = above.last_mut() {
                let short = last.strip_suffix(&format!(" {more}")).map(str::to_owned);
                *last = short.unwrap_or_else(|| last.clone());
            }
        }
        let wide = above.iter().map(|l| letters.width(l)).fold(0.0, f64::max);
        let wide = wide.max(if below { letters.width(&more) } else { 0.0 });
        // The bend is at the left or at the right of the text.
        let sign = match text(item, "ElbowPosition").as_str() {
            "Left" => 1.0,
            "Right" => -1.0,
            _ if leader_is_left(elbow, round.center) => -1.0,
            _ => 1.0,
        };
        let end = [elbow[0] + sign * (wide + FREE), elbow[1]];
        self.canvas.line(&[elbow, end], &line);
        let middle = end[0] - sign * wide / 2.0;
        for (i, words) in above.iter().rev().enumerate() {
            let y = elbow[1] + (0.25 * letters.size + letters.line() * i as f64);
            self.canvas
                .letters(words, &letters, [middle, y], 0.0, Align::Middle);
        }
        if below {
            let y = elbow[1] - letters.size * 1.05;
            self.canvas
                .letters(&more, &letters, [middle, y], 0.0, Align::Middle);
        }
    }

    pub fn angled(&self, item: &Element<'static>) -> Option<Angled> {
        let line = |name: &str| {
            let (anchor, view) = self.target(item, name)?;
            let place = view.map_or(Placement::NONE, |v| v.place);
            let [a, b, ..] = anchor.points[..] else {
                return None;
            };
            Some([place.apply(a), place.apply(b)])
        };
        let ends = [line("LineAnchor1")?, line("LineAnchor2")?];
        let center = crossing(ends[0], ends[1])?;
        let place = point(item, "TextLocation")?;
        let radius = place[0].hypot(place[1]);
        if radius < 1.0 {
            return None;
        }
        let words = angle(place);
        // Each line has two directions from the crossing. The text is between the nearest ones.
        let ways = ends.map(|[a, b]| angle(minus(b, a)));
        let all = ways.into_iter().flat_map(|w| [w, w + 180.0]);
        let after = all.clone().map(|w| (w - words).rem_euclid(360.0));
        let before = all.map(|w| (words - w).rem_euclid(360.0));
        let high = words + after.fold(f64::MAX, f64::min);
        let low = words - before.fold(f64::MAX, f64::min);
        Some(Angled {
            center,
            radius,
            sides: [low, high],
            ends,
            text: words,
        })
    }

    pub fn angular_dimension(&mut self, item: &Element<'static>) {
        let Some(angled) = self.angled(item) else {
            return;
        };
        let styles = &self.shared.styles;
        let line = styles.line(item, "DimensionLineStyleId");
        let extension = styles.line(item, "ExtensionLineStyleId");
        let arrow = styles.arrow(item, "ArrowStyleId");
        let letters = styles.letters(item, "FontStyleId", "UseDocumentFont", "TextColor");
        let [gap, over] =
            ["ExtensionLinesGap", "ExtensionLinesOffset"].map(|n| number(item, n).unwrap_or(1.5));
        let Angled {
            center,
            radius,
            sides: [low, high],
            ..
        } = angled;
        for side in [low, high] {
            let way = on([0.0, 0.0], 1.0, side);
            // From the end that is nearest to the arc, on whichever of the lines is on this side.
            let ends = angled.ends.iter().flatten().filter(|p| {
                let from = minus(**p, center);
                let far = dot(from, way);
                far >= -1e-3 && along(center, way, far).map(f64::round) == p.map(f64::round)
            });
            let reach = ends.map(|p| dot(minus(*p, center), way));
            let reach = reach.fold(0.0, f64::max);
            if reach + gap < radius {
                let ends = [reach + gap, radius + over].map(|far| along(center, way, far));
                self.canvas.line(&ends, &extension);
            }
        }
        let words = self.angle_text(item, high - low);
        let wide = letters.width(&words);
        let free = ((wide / 2.0 + FREE) / radius).to_degrees();
        let head = (arrow.length / radius).to_degrees();
        let is_inside = high - low > 2.0 * (free + head);
        let is_automatic = text(item, "ArrowPosition") != "Outside";
        let parts = if is_inside {
            [[low, angled.text - free], [angled.text + free, high]]
        } else {
            [[low, high], [high, high]]
        };
        for [from, to] in parts.into_iter().filter(|[a, b]| a < b) {
            let points = super::facts::arc(center, radius, from, to);
            self.canvas.line(&points, &line);
        }
        for (side, sign) in [(low, 1.0), (high, -1.0)] {
            let sign = if is_inside && is_automatic {
                sign
            } else {
                -sign
            };
            let tip = on(center, radius, side);
            self.arrow(tip, on(center, radius, side + sign * head), arrow, &line);
        }
        let way = reading(on([0.0, 0.0], 1.0, angled.text - 90.0));
        let far = radius + if is_inside { 0.0 } else { 0.9 * letters.size };
        let at = on(center, far, angled.text);
        self.write_at(&words, &letters, at, angle(way));
    }

    /// What a dimension of an angle says.
    pub fn angle_text(&self, item: &Element, degrees: f64) -> String {
        let value = match flag(item, "IsValueOverridden") {
            true => number(item, "OverriddenValue").unwrap_or(degrees),
            false => degrees,
        };
        let [before, after] = ["TextPrefix", "TextSuffix"].map(|n| text(item, n));
        let value = self.shared.units.angle(item, value);
        format!("{before}{value}{after}")
    }

    /// A ruler along an edge.
    pub fn axis_scale(&mut self, item: &Element<'static>) {
        let Some(measured) = self.measured(item) else {
            return;
        };
        let styles = &self.shared.styles;
        let line = styles.line(item, "DimensionLineStyleId");
        let letters = styles.letters(item, "FontStyleId", "UseDocumentFont", "TextColor");
        let [from, to] = measured.line;
        let (Some(way), Some(out)) = (
            unit(minus(to, from)),
            point(item, "DimensionReferencePoint"),
        ) else {
            return;
        };
        let long = dot(minus(to, from), way);
        let scale = if measured.length > 0.0 {
            long / measured.length
        } else {
            1.0
        };
        // Away from what is measured.
        let side = [-way[1], way[0]];
        let side = if dot(out, side) < 0.0 {
            side.map(|v| -v)
        } else {
            side
        };
        let high = number(item, "LineGap").unwrap_or(18.9);
        let grid = number(item, "LineGrid").unwrap_or(37.8) * scale;
        let more = whole(item, "AdditionalLineNumber")
            .unwrap_or(0)
            .clamp(0, 100);
        let fine = grid / (more + 1) as f64;
        if fine <= 0.0 || long / fine > MOST_MARKS {
            return;
        }
        let count = (long / fine + 1e-6).floor() as i64;
        let format = self.shared.units.of(item);
        for i in 0..=count {
            let at = along(from, way, fine * i as f64);
            let is_main = i % (more + 1) == 0;
            let reach = if is_main { high } else { high / 2.0 };
            self.canvas.line(&[at, along(at, side, reach)], &line);
            if !is_main {
                continue;
            }
            let words = format.length(fine * i as f64 / scale);
            let wide = letters.width(&words);
            let half = [wide / 2.0, letters.size / 2.0];
            let reach = high + side[0].abs() * half[0] + side[1].abs() * (half[1] + 1.8);
            self.write_at(&words, &letters, along(at, side, reach), 0.0);
        }
    }

    /// Distances from one point, each written at the end of a line to what it is measured to.
    pub fn ordinate_dimensions(&mut self, item: &Element<'static>) {
        let Some(out) = point(item, "BaseLineDirection").and_then(unit) else {
            return;
        };
        let place = |element: &Element<'static>| {
            let anchor = anchor(element)?;
            let view = anchor.view.and_then(|id| self.views.get(&id));
            let at = anchor
                .arc
                .map(|(at, ..)| at)
                .or(anchor.points.first().copied());
            match (at, view) {
                (Some(at), Some(view)) => Some((view.place.apply(at), view.scale)),
                _ => Some((anchor.page, 1.0)),
            }
        };
        let Some((zero, scale)) = item.at("ZeroDimensionAnchor").and_then(place) else {
            return;
        };
        let others = item.at("DimensionAnchors").into_iter();
        let others = others.flat_map(Element::children).filter_map(place);
        // Up or to the right counts as more.
        let way = reading([-out[1], out[0]]);
        let mut all: Vec<(At, f64)> = vec![(zero, 0.0)];
        all.extend(others.map(|(at, _)| (at, dot(minus(at, zero), way))));
        let styles = &self.shared.styles;
        let line = styles.line(item, "DimensionLineStyleId");
        let extension = styles.line(item, "ExtensionLineStyleId");
        let arrow = styles.arrow(item, "ArrowStyleId");
        let letters = styles.letters(item, "FontStyleId", "UseDocumentFont", "TextColor");
        let [gap, over, bend] = [
            ("ExtensionLinesGap", 1.5),
            ("ExtensionLinesOffset", 1.5),
            ("ExtentionLineTextTransition", 37.8),
        ]
        .map(|(n, usual)| number(item, n).unwrap_or(usual));
        let offset = number(item, "BaseLineOffset").unwrap_or(0.0);
        let base = along(zero, out, offset);
        let free = number(item, "ArrowStyle/FullLength").unwrap_or(2.0 * arrow.length);
        let free = free.max(letters.line());
        let format = self.shared.units.of(item);
        let [before, after] = ["TextPrefix", "TextSuffix"].map(|n| text(item, n));
        let mut drawn = Vec::new();
        for sign in [1.0, -1.0] {
            // From the zero point outward, so that what comes too close moves away from it.
            let mut side: Vec<_> = all.iter().filter(|(_, far)| far * sign >= 0.0).collect();
            side.sort_by(|a, b| (a.1 * sign).total_cmp(&(b.1 * sign)));
            side.dedup_by(|a, b| (a.1 - b.1).abs() < 0.01);
            let mut last = None;
            for (at, far) in side {
                let wanted = far * sign;
                let place = last.map_or(wanted, |l: f64| wanted.max(l + free));
                let is_zero = last.is_none();
                let end = along(base, way, place * sign);
                if let Some(last) = last {
                    let from = along(base, way, last * sign);
                    self.canvas.line(&[from, end], &line);
                    self.arrow(end, from, arrow, &line);
                }
                last = Some(place);
                if is_zero && !drawn.is_empty() {
                    continue;
                }
                drawn.push(place);
                let straight = along(base, way, *far);
                let edge = along(end, out, over);
                let start = along(*at, out, gap);
                if (place - wanted).abs() < 1e-6 {
                    self.canvas.line(&[start, edge], &extension);
                } else {
                    let reach = dot(minus(straight, start), out).clamp(0.0, bend);
                    let corner = along(straight, out, -reach);
                    self.canvas.line(&[start, corner, end, edge], &extension);
                }
                let words = format!("{before}{}{after}", format.length(far.abs() / scale));
                let turn = angle(reading(out));
                let middle = along(edge, out, 4.0 + letters.width(&words) / 2.0);
                self.write_at(&words, &letters, middle, turn);
            }
        }
    }

    /// A cross in the middle of something round.
    pub fn center_mark(&mut self, item: &Element<'static>) {
        let free = point(item, "FreePoint");
        let found = self
            .target(item, "TargetAnchor")
            .and_then(|(anchor, view)| {
                let at = anchor
                    .arc
                    .map(|(at, ..)| at)
                    .or(anchor.points.first().copied())?;
                let view = view?;
                let hole = self.shared.facts.holes.iter().find(|h| {
                    let [x, y] = minus(h.at, at);
                    x.hypot(y) < 0.05
                });
                let radius = anchor.arc.map(|(_, r, _)| r).or(hole.map(|h| h.size / 2.0));
                Some((view.place.apply(at), radius.unwrap_or(0.0) * view.scale))
            });
        let Some((at, radius)) = found.or(free.map(|at| (at, 0.0))) else {
            return;
        };
        let line = self.shared.styles.line(item, "LineStyleId");
        let reach = radius + FREE;
        let turn = number(item, "Rotation").unwrap_or(0.0);
        for degrees in [turn, turn + 90.0] {
            let ends = [on(at, reach, degrees), on(at, -reach, degrees)];
            self.canvas.line(&ends, &line);
        }
    }

    /// The symbol for how a surface is made, with its tip on the surface.
    pub fn surface_finish(&mut self, item: &Element<'static>) {
        let free = point(item, "FreePoint");
        let found = self
            .target(item, "TargetAnchor")
            .and_then(|(anchor, view)| {
                let [a, b, ..] = anchor.points[..] else {
                    return None;
                };
                let view = view?;
                let middle = [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
                let place = |p: At| view.place.apply(p);
                let way = unit(minus(place(b), place(a)))?;
                let shift = point(item, "FrameShift").unwrap_or_default();
                let at = along(place(middle), way, shift[0] * view.scale);
                // Away from the middle of what it belongs to.
                let [l, b, r, t] = view.area;
                let inside = [f64::midpoint(l, r), f64::midpoint(b, t)];
                let side = [-way[1], way[0]];
                let side = if dot(minus(at, inside), side) < 0.0 {
                    side.map(|v| -v)
                } else {
                    side
                };
                Some((at, angle(side) - 90.0))
            });
        let Some((tip, turn)) = found.or(free.map(|at| (at, 0.0))) else {
            return;
        };
        let styles = &self.shared.styles;
        let line = styles.line(item, "SymbolLineStyleId");
        let letters = styles.letters(item, "FontStyleId", "UseDocumentFontForText", "TextColor");
        self.surface_symbol(item, tip, turn, &line, &letters);
    }

    fn surface_symbol(
        &mut self,
        item: &Element<'static>,
        tip: At,
        turn: f64,
        line: &Stroke,
        letters: &Lettering,
    ) {
        let place = Placement::turned(turn).then(Placement::moved(tip));
        let high = (2.97 * letters.size - 6.0).max(6.0);
        let low = high / 2.0 - 0.7;
        let slope = 60f64.to_radians().tan();
        let (left, right) = ([-low / slope, low], [high / slope, high]);
        let put = |p: At| place.apply(p);
        self.canvas
            .line(&[put(left), put([0.0, 0.0]), put(right)], line);
        match text(item, "Symbol").as_str() {
            "MaterialRemovalRequired" | "MaterialShallBeRemoved" => {
                self.canvas
                    .line(&[put(left), put([low / slope, low])], line);
            }
            "MaterialShallNotBeRemoved" => {
                let middle = put([0.0, low * 2.0 / 3.0]);
                let ring = super::facts::arc(middle, low / 3.0, 0.0, 360.0);
                self.canvas.line(&ring, line);
            }
            _ => {}
        }
        let [first, second, way] = [
            "FirstRequirement",
            "SecondRequirement",
            "ManufacturingMethod",
        ]
        .map(|name| self.resolved(&text(item, name)));
        let all: Vec<String> = [first, second]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect();
        let wide = all.iter().map(|w| letters.width(w)).fold(0.0, f64::max);
        if wide > 0.0 {
            let end = [right[0] + wide + 0.17 * letters.size, high];
            self.canvas.line(&[put(right), put(end)], line);
        }
        // Letters are never upside down.
        let is_over = !(-90.1..90.1).contains(&((turn + 180.0).rem_euclid(360.0) - 180.0));
        for (i, words) in all.iter().rev().enumerate() {
            let middle = [
                right[0] + 0.17 * letters.size + wide / 2.0,
                0.67 * letters.size + letters.line() * i as f64,
            ];
            let turn = if is_over { turn + 180.0 } else { turn };
            self.write_at(words, letters, put(middle), turn);
        }
        if !way.is_empty() {
            let at = [right[0] + 2.0 + letters.width(&way) / 2.0, high];
            let up = [at[0], at[1] + 0.6 * letters.size];
            self.write_at(&way, letters, put(up), turn);
        }
    }
}
