//! Lines, arcs, areas and texts as the objects of a board.

use super::nodes::Node;
use super::settings::MIL;
use crate::edit::FieldValue;
use crate::library::Outcomes;
use crate::pcb::{Thing, Wired, build};
use crate::stroke_font;
use crate::symbol::{ItemKind, NewItem};

pub(super) type At = [f64; 2];

/// Where something is, and how far it is turned counterclockwise, in degrees.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Frame {
    pub at: At,
    pub turn: f64,
}

impl Frame {
    /// A place in it, as a place on the board.
    pub fn place(self, [x, y]: At) -> At {
        let (sin, cos) = match self.turn.rem_euclid(360.0) {
            // So that these stay exact.
            0.0 => (0.0, 1.0),
            90.0 => (1.0, 0.0),
            180.0 => (0.0, -1.0),
            270.0 => (-1.0, 0.0),
            other => other.to_radians().sin_cos(),
        };
        let [own_x, own_y] = self.at;
        [own_x + x * cos - y * sin, own_y + x * sin + y * cos]
    }
}

/// A place in a file, where Y goes down.
pub(super) fn point(node: &Node) -> At {
    let of = |at| node.number(at).unwrap_or_default();
    [of(1) * MIL, -of(2) * MIL]
}

fn place_of(node: &Node, name: &str) -> At {
    node.get(name).map(point).unwrap_or_default()
}

/// A side of an outline: from one place to another, along an arc if it turns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Side {
    pub from: At,
    pub to: At,
    /// In degrees, counterclockwise.
    pub sweep: f64,
}

impl Side {
    pub fn line(from: At, to: At) -> Self {
        Self {
            from,
            to,
            sweep: 0.0,
        }
    }

    pub fn turned(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            sweep: -self.sweep,
        }
    }

    /// The center of its arc, if it has one.
    pub fn center(self) -> Option<At> {
        let half = self.sweep.to_radians() / 2.0;
        (half.abs() > 1e-6).then(|| {
            let [dx, dy] = [self.to[0] - self.from[0], self.to[1] - self.from[1]];
            let by = 0.5 / half.tan();
            let middle = [
                (self.from[0] + self.to[0]) / 2.0,
                (self.from[1] + self.to[1]) / 2.0,
            ];
            [middle[0] - dy * by, middle[1] + dx * by]
        })
    }

    /// Points along it, without its end.
    pub fn points(self) -> Vec<At> {
        let Some(center) = self.center() else {
            return vec![self.from];
        };
        let count = (self.sweep.abs() / 6.0).ceil().max(1.0) as usize;
        let start = Frame {
            at: center,
            turn: 0.0,
        };
        let by = [self.from[0] - center[0], self.from[1] - center[1]];
        let step = |i: usize| self.sweep * i as f64 / count as f64;
        let turned = |i| Frame {
            turn: step(i),
            ..start
        };
        (0..count).map(|i| turned(i).place(by)).collect()
    }
}

/// An arc through three places. What is straight, or damaged, is a line.
pub(super) fn through(from: At, middle: At, to: At) -> Side {
    let [ax, ay] = [middle[0] - from[0], middle[1] - from[1]];
    let [bx, by] = [to[0] - from[0], to[1] - from[1]];
    let cross = ax * by - ay * bx;
    if cross.abs() < 1e-9 * (bx * bx + by * by).max(1e-9) {
        return Side::line(from, to);
    }
    // The angle at the middle stands on the same chord as half of the arc.
    let [cx, cy] = [to[0] - middle[0], to[1] - middle[1]];
    let inner = (ax * cy - ay * cx).atan2(ax * cx + ay * cy);
    let sweep = (2.0 * inner).to_degrees();
    Side { from, to, sweep }
}

/// The sides of a drawn object, and whether they are filled.
pub(super) struct Drawn {
    pub sides: Vec<Side>,
    pub is_filled: bool,
    pub width: f64,
}

/// Reads a line, arc, circle, rectangle, polygon or curve. KiCad has the same ones on boards, in footprints
/// and in pads, with other letters in front of their names.
pub(super) fn drawn(node: &Node) -> Option<Drawn> {
    let name = node.name();
    let name = name.strip_prefix("gr_").or(name.strip_prefix("fp_"));
    let name = name.unwrap_or(node.name());
    let stroke = node.get("stroke").and_then(|s| s.value("width"));
    let width = stroke.or_else(|| node.value("width")).unwrap_or(0.0) * MIL;
    let fill = node.get("fill").is_some_and(|f| {
        let how = f.get("type").map_or(f.text(1), |t| t.text(1));
        matches!(how, "yes" | "solid")
    });
    let [from, to] = ["start", "end"].map(|key| place_of(node, key));
    let around = |points: &[At]| -> Vec<Side> {
        let next = points.iter().cycle().skip(1);
        points
            .iter()
            .zip(next)
            .map(|(a, b)| Side::line(*a, *b))
            .collect()
    };
    let (sides, is_filled) = match name {
        "line" | "segment" => (vec![Side::line(from, to)], false),
        "arc" => (vec![through(from, place_of(node, "mid"), to)], false),
        "circle" => {
            let center = place_of(node, "center");
            let other = [2.0 * center[0] - to[0], 2.0 * center[1] - to[1]];
            let half = |from, to| Side {
                from,
                to,
                sweep: 180.0,
            };
            (vec![half(to, other), half(other, to)], fill)
        }
        "rect" => {
            let corners = [from, [to[0], from[1]], to, [from[0], to[1]]];
            (around(&corners), fill)
        }
        "poly" => {
            let mut sides: Vec<Side> = Vec::new();
            for corner in node.get("pts")?.items().iter().skip(1) {
                let arc = (corner.name() == "arc").then(|| {
                    let [a, b, c] = ["start", "mid", "end"].map(|key| place_of(corner, key));
                    through(a, b, c)
                });
                let at = arc.map_or_else(|| point(corner), |a| a.from);
                if let Some(last) = sides.last().map(|s| s.to).filter(|last| *last != at) {
                    sides.push(Side::line(last, at));
                }
                match arc {
                    Some(arc) => sides.push(arc),
                    None if sides.is_empty() => sides.push(Side::line(at, at)),
                    None => {}
                }
            }
            let (first, last) = (sides.first()?.from, sides.last()?.to);
            sides.push(Side::line(last, first));
            sides.retain(|s| s.from != s.to);
            // Before this could be said, every polygon was filled.
            (sides, fill || node.get("fill").is_none())
        }
        "curve" | "bezier" => {
            let points: Vec<_> = node.get("pts")?.all("xy").map(point).collect();
            let [a, b, c, d] = points[..] else {
                return None;
            };
            let at = |i: i32| {
                let t = f64::from(i) / 16.0;
                let parts = [
                    (1.0 - t).powi(3),
                    3.0 * t * (1.0 - t).powi(2),
                    3.0 * t * t * (1.0 - t),
                    t.powi(3),
                ];
                let sum = |axis: usize| {
                    let all = [a, b, c, d].into_iter().zip(parts);
                    all.map(|(p, part)| p[axis] * part).sum::<f64>()
                };
                [sum(0), sum(1)]
            };
            let sides = (0..16).map(|i| Side::line(at(i), at(i + 1)));
            (sides.collect(), false)
        }
        _ => return None,
    };
    Some(Drawn {
        sides,
        is_filled,
        width,
    })
}

impl Drawn {
    pub fn placed(mut self, frame: Frame) -> Self {
        for side in &mut self.sides {
            (side.from, side.to) = (frame.place(side.from), frame.place(side.to));
        }
        self
    }

    pub fn points(&self) -> Vec<At> {
        self.sides.iter().flat_map(|s| s.points()).collect()
    }
}

pub(super) fn choice(key: &str, value: i32) -> (String, FieldValue) {
    (key.to_owned(), FieldValue::Choice(value))
}

pub(super) fn length(key: &str, mils: f64) -> (String, FieldValue) {
    (key.to_owned(), FieldValue::Length(mils))
}

pub(super) fn thing(
    kind: ItemKind,
    points: Vec<At>,
    fields: Vec<(String, FieldValue)>,
) -> Outcomes<Thing> {
    build(&NewItem {
        kind,
        points,
        motions: Vec::new(),
        fields,
    })
}

/// A track or an arc along a side.
pub(super) fn track(side: Side, layer: i32, width: f64) -> Outcomes<Thing> {
    let fields = vec![choice("Layer", layer), length("Width", width)];
    let Some(center) = side.center() else {
        return thing(ItemKind::Track, vec![side.from, side.to], fields);
    };
    let side = if side.sweep < 0.0 {
        side.turned()
    } else {
        side
    };
    let points = vec![center, side.from, side.from, side.to];
    thing(ItemKind::Arc, points, fields)
}

pub(super) fn region(points: Vec<At>, layer: i32) -> Outcomes<Thing> {
    thing(ItemKind::Region, points, vec![choice("Layer", layer)])
}

/// The objects for something drawn, on one layer.
pub(super) fn objects(
    drawn: &Drawn,
    layer: i32,
    net: Option<&String>,
    into: &mut Vec<Wired>,
) -> Outcomes<()> {
    let mut add = |thing| into.push((thing, net.cloned()));
    if drawn.is_filled {
        let points = drawn.points();
        if points.len() >= 3 {
            add(region(points, layer)?);
        }
    }
    if drawn.width <= 0.0 {
        return Ok(());
    }
    if let [one, other] = drawn.sides[..]
        && one.sweep == 180.0
        && other.sweep == 180.0
        && let Some(center) = one.center()
    {
        let fields = vec![choice("Layer", layer), length("Width", drawn.width)];
        add(thing(ItemKind::FullCircle, vec![center, one.from], fields)?);
        return Ok(());
    }
    for side in &drawn.sides {
        add(track(*side, layer, drawn.width)?);
    }
    Ok(())
}

/// The area that something drawn covers, in parts that may overlap.
pub(super) fn covered(drawn: &Drawn) -> Vec<Vec<At>> {
    const STEPS: u32 = 8;
    let mut out = Vec::new();
    if drawn.is_filled {
        out.push(drawn.points());
    }
    let radius = drawn.width / 2.0;
    for side in drawn.sides.iter().filter(|_| radius > 0.0) {
        let mut points = side.points();
        points.push(side.to);
        for ends in points.windows(2) {
            let [from, to] = [ends[0], ends[1]];
            let angle = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
            let cap = |at: At, start: f64| {
                (0..=STEPS).map(move |step| {
                    let turn = start + 180.0 * f64::from(step) / f64::from(STEPS);
                    Frame { at, turn }.place([radius, 0.0])
                })
            };
            out.push(
                cap(to, angle - 90.0)
                    .chain(cap(from, angle + 90.0))
                    .collect(),
            );
        }
    }
    out.retain(|ring| ring.len() >= 3);
    // All the same way around, or they would take each other away.
    for ring in &mut out {
        let next = ring.iter().cycle().skip(1);
        let area: f64 = ring
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
            .sum();
        if area < 0.0 {
            ring.reverse();
        }
    }
    out
}

/// How a text is written.
#[derive(Debug, Clone)]
pub(super) struct Lettering {
    pub height: f64,
    stroke: f64,
    /// From left to right, and from bottom to top, as parts of the text that are before its place.
    before: [f64; 2],
    is_mirrored: bool,
}

impl Lettering {
    pub fn of(node: &Node) -> Self {
        let effects = node.get("effects");
        let font = effects.and_then(|e| e.get("font"));
        let height = font.and_then(|f| f.value("size")).unwrap_or(1.0) * MIL;
        let stroke = font.and_then(|f| f.value("thickness"));
        let justify = effects.map(|e| e.words("justify")).unwrap_or_default();
        let is = |word: &str| justify.contains(&word);
        let along = |start: &str, end: &str| match (is(start), is(end)) {
            (true, _) => 0.0,
            (_, true) => 1.0,
            _ => 0.5,
        };
        Self {
            height,
            stroke: stroke.map_or(height * 0.15, |s| s * MIL),
            before: [along("left", "right"), along("bottom", "top")],
            is_mirrored: is("mirror"),
        }
    }

    /// The text as an object for each of its lines.
    pub fn write(&self, text: &str, frame: Frame, layer: i32) -> Outcomes<Vec<Thing>> {
        const SPACING: f64 = 1.6;
        let rows: Vec<&str> = text.split('\n').collect();
        let below = (rows.len() - 1) as f64 * SPACING * self.height;
        let bottom = -self.before[1] * (below + self.height);
        let mut out = Vec::new();
        for (row, text) in rows.iter().enumerate() {
            if text.trim().is_empty() && rows.len() > 1 {
                continue;
            }
            let x = -self.before[0] * stroke_font::width(text, self.height);
            let y = bottom + below - row as f64 * SPACING * self.height;
            let at = frame.place([if self.is_mirrored { -x } else { x }, y]);
            let mut thing = thing(ItemKind::PcbText, vec![at], Vec::new())?;
            thing.text = Some((*text).to_owned());
            for (key, value) in self.fields(frame.turn, layer) {
                thing.shape.set_field(&key, &value)?;
            }
            out.push(thing);
        }
        Ok(out)
    }

    fn fields(&self, turn: f64, layer: i32) -> Vec<(String, FieldValue)> {
        let angle = FieldValue::Angle(turn.rem_euclid(360.0));
        vec![
            choice("Layer", layer),
            length("Height", self.height),
            length("StrokeWidth", self.stroke),
            ("Rotation".to_owned(), angle),
            ("Mirrored".to_owned(), FieldValue::Flag(self.is_mirrored)),
        ]
    }

    /// The designator or the comment of a component.
    pub fn label(
        &self,
        text: &str,
        frame: Frame,
        layer: i32,
        is_designator: bool,
    ) -> Outcomes<Thing> {
        let text = text.replace('\n', " ");
        let mut written = self.write(&text, frame, layer)?;
        let mut thing = written.remove(0);
        let at = thing.shape.middle();
        thing.shape.make_label(is_designator, at)?;
        for (key, value) in self.fields(frame.turn, layer) {
            thing.shape.set_field(&key, &value)?;
        }
        Ok(thing)
    }
}
