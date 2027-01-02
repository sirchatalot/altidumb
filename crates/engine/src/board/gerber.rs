//! Writes Gerber X2 files, by the public specification from Ucamco.

use std::collections::HashMap;
use std::fmt::Write;

use crate::copper::{At, Outline};

/// Something to plot, in mils.
#[derive(Debug, Clone)]
pub(super) struct Mark {
    pub form: Form,
    /// What an aperture is for, such as `SMDPad,CuDef`. Empty where it doesn't matter.
    pub function: &'static str,
    pub net: String,
    /// Whether it removes what was plotted before it.
    pub clear: bool,
    /// Whether it belongs to a component.
    pub in_part: bool,
}

#[derive(Debug, Clone)]
pub(super) enum Form {
    /// A pad, which is plotted at once instead of being drawn.
    Flash(At, Outline),
    /// Lines and areas.
    Drawn(Outline),
    /// A counterclockwise arc, by its center, radius, angles in degrees and width.
    Arc(At, f64, [f64; 2], f64),
}

/// What a file is, for the machines that read it.
pub(super) struct Function<'a> {
    /// Such as `Copper,L1,Top`.
    pub file: &'a str,
    /// Whether what is plotted are the openings, as for a solder mask.
    pub is_negative: bool,
}

/// Millimeters with six decimals, as whole numbers.
fn steps(mils: f64) -> i64 {
    (mils * 0.0254 * 1e6).round() as i64
}

/// The same, as decimals.
fn mm(mils: f64) -> String {
    let steps = steps(mils);
    let sign = if steps < 0 { "-" } else { "" };
    let (whole, rest) = (steps.abs() / 1_000_000, steps.abs() % 1_000_000);
    let text = format!("{sign}{whole}.{rest:06}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Letters that mean something in a Gerber file are written as numbers.
fn safe(text: &str) -> String {
    let mut out = String::new();
    for letter in text.chars() {
        match letter {
            '%' | '*' | ',' | '\\' => {
                let _ = write!(out, "\\u{:04X}", letter as u32);
            }
            letter if letter.is_ascii_graphic() || letter == ' ' => out.push(letter),
            letter => {
                let mut units = [0; 2];
                for unit in letter.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04X}");
                }
            }
        }
    }
    out
}

struct Writer {
    /// What positions are measured from.
    datum: At,
    apertures: HashMap<String, usize>,
    definitions: String,
    macros: usize,
    body: String,
    current: Option<usize>,
    net: String,
    clear: bool,
}

pub(super) fn write(marks: &[Mark], function: &Function, datum: At) -> String {
    let mut writer = Writer {
        datum,
        apertures: HashMap::new(),
        definitions: String::new(),
        macros: 0,
        body: String::new(),
        current: None,
        net: String::new(),
        clear: false,
    };
    for mark in marks {
        writer.mark(mark);
    }
    let polarity = if function.is_negative {
        "Negative"
    } else {
        "Positive"
    };
    format!(
        "%TF.GenerationSoftware,Altidumb,Altidumb,{}*%\n%TF.FileFunction,{}*%\n\
         %TF.FilePolarity,{polarity}*%\n%FSLAX46Y46*%\n%MOMM*%\n{}G01*\nG75*\n%LPD*%\n{}M02*\n",
        crate::VERSION,
        function.file,
        writer.definitions,
        writer.body
    )
}

impl Writer {
    fn mark(&mut self, mark: &Mark) {
        if mark.clear != self.clear {
            self.clear = mark.clear;
            self.body += if mark.clear { "%LPC*%\n" } else { "%LPD*%\n" };
        }
        if mark.net != self.net {
            self.net.clone_from(&mark.net);
            if mark.net.is_empty() {
                self.body += "%TD.N*%\n";
            } else {
                let _ = writeln!(self.body, "%TO.N,{}*%", safe(&mark.net));
            }
        }
        match &mark.form {
            Form::Flash(at, outline) => self.flash(*at, outline, mark.function),
            Form::Drawn(outline) => self.draw(outline, mark.function),
            Form::Arc(center, radius, [start, end], width) => {
                self.choose_round(*width, mark.function);
                let point = |degrees: f64| {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    [center[0] + radius * cos, center[1] + radius * sin]
                };
                let (from, to) = (point(*start), point(*end));
                self.go(from, "D02");
                // To the center, from where the arc really starts after rounding.
                let place = |p: At, axis: usize| steps(p[axis] - self.datum[axis]);
                let [i, j] = [0, 1].map(|axis| place(*center, axis) - place(from, axis));
                let [x, y] = [0, 1].map(|axis| place(to, axis));
                let _ = writeln!(self.body, "G03X{x}Y{y}I{i}J{j}D01*\nG01*");
            }
        }
    }

    fn go(&mut self, to: At, how: &str) {
        let [x, y] = [0, 1].map(|axis| steps(to[axis] - self.datum[axis]));
        let _ = writeln!(self.body, "X{x}Y{y}{how}*");
    }

    /// Uses an aperture, and defines it if it is new. `define` gets its number.
    fn choose(&mut self, key: String, function: &str, define: impl FnOnce(&mut Self, usize)) {
        let key = format!("{function}|{key}");
        let number = match self.apertures.get(&key) {
            Some(number) => *number,
            None => {
                let number = self.apertures.len() + 10;
                self.apertures.insert(key, number);
                if !function.is_empty() {
                    let _ = writeln!(self.definitions, "%TA.AperFunction,{function}*%");
                }
                define(self, number);
                if !function.is_empty() {
                    self.definitions += "%TD*%\n";
                }
                number
            }
        };
        if self.current != Some(number) {
            self.current = Some(number);
            let _ = writeln!(self.body, "D{number}*");
        }
    }

    fn choose_round(&mut self, width: f64, function: &str) {
        let size = mm(width);
        self.choose(format!("C,{size}"), function, |own, number| {
            let _ = writeln!(own.definitions, "%ADD{number}C,{size}*%");
        });
    }

    fn flash(&mut self, at: At, outline: &Outline, function: &str) {
        let points: Vec<At> = outline
            .points
            .iter()
            .map(|p| [p[0] - at[0], p[1] - at[1]])
            .collect();
        let round = 2.0 * outline.radius;
        let [left, bottom, right, top] = bounds(&points);
        let is_centered = steps(left + right).abs() <= 2 && steps(bottom + top).abs() <= 2;
        let (width, height) = (right - left + round, top - bottom + round);
        let is_level = points.iter().all(|p| {
            let on = |a: f64, b: f64| steps(a - b).abs() <= 1;
            (on(p[0], left) || on(p[0], right)) && (on(p[1], bottom) || on(p[1], top))
        });
        let size = format!("{}X{}", mm(width), mm(height));
        let plain = match points.len() {
            1 if is_centered => Some(format!("C,{}", mm(round))),
            2 if is_centered && is_level && !outline.filled => {
                // Level or upright, and as round as it can be.
                let is_thin = steps(right - left) == 0 || steps(top - bottom) == 0;
                is_thin.then(|| format!("O,{size}"))
            }
            4 if is_centered && is_level && steps(round) == 0 => Some(format!("R,{size}")),
            _ => None,
        };
        let shape = plain.unwrap_or_else(|| {
            // Any other shape is made of an area, and round lines along its edges.
            let mut parts = String::new();
            let place = |p: &At| format!("{},{}", mm(p[0]), mm(p[1]));
            if points.len() > 2 {
                let _ = write!(parts, "4,1,{}", points.len());
                for point in points.iter().chain(points.first()) {
                    let _ = write!(parts, ",{}", place(point));
                }
                parts += ",0*\n";
            }
            if steps(round) > 0 {
                let round = mm(round);
                let sides = if points.len() > 2 { points.len() } else { 1 };
                for i in 0..sides {
                    let (a, b) = (&points[i], &points[(i + 1) % points.len()]);
                    let _ = writeln!(parts, "20,1,{round},{},{},0*", place(a), place(b));
                }
                for point in &points {
                    let _ = writeln!(parts, "1,1,{round},{}*", place(point));
                }
            }
            parts
        });
        let is_plain = shape.as_bytes().get(1) == Some(&b',') && !shape.contains('*');
        self.choose(shape.clone(), function, |own, number| {
            if is_plain {
                let _ = writeln!(own.definitions, "%ADD{number}{shape}*%");
            } else {
                let name = format!("SHAPE{}", own.macros);
                own.macros += 1;
                let shape = shape.trim_end();
                let _ = writeln!(
                    own.definitions,
                    "%AM{name}*\n{shape}%\n%ADD{number}{name}*%"
                );
            }
        });
        self.go(at, "D03");
    }

    fn draw(&mut self, outline: &Outline, function: &str) {
        let points = &outline.points;
        if !outline.filled {
            self.choose_round(2.0 * outline.radius, function);
            match &points[..] {
                [] => {}
                [only] => self.go(*only, "D03"),
                [first, rest @ ..] => {
                    self.go(*first, "D02");
                    rest.iter().for_each(|p| self.go(*p, "D01"));
                }
            }
            return;
        }
        if points.len() < 3 {
            return;
        }
        self.body += "G36*\n";
        let ring = joined(points, &outline.holes);
        self.go(ring[0], "D02");
        let rest = ring[1..].iter().chain(&ring[..1]);
        rest.for_each(|p| self.go(*p, "D01"));
        self.body += "G37*\n";
        if outline.radius > 0.0 {
            self.choose_round(2.0 * outline.radius, function);
            for ring in std::iter::once(points).chain(&outline.holes) {
                self.go(ring[0], "D02");
                let rest = ring[1..].iter().chain(&ring[..1]);
                rest.for_each(|p| self.go(*p, "D01"));
            }
        }
    }
}

fn bounds(points: &[At]) -> [f64; 4] {
    let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    points.iter().fold(start, |b, p| {
        [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ]
    })
}

/// One ring that goes around an area and its holes. Gerber areas have no holes, so each is joined to
/// what is left of it by a level cut without any width, as the specification recommends.
fn joined(outline: &[At], holes: &[Vec<At>]) -> Vec<At> {
    let turn = |ring: &[At]| {
        let next = ring.iter().cycle().skip(1);
        let sum: f64 = ring
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        sum
    };
    let mut ring = outline.to_vec();
    if turn(&ring) < 0.0 {
        ring.reverse();
    }
    // Each hole with its leftmost corner first, from left to right. So whatever is left of one has
    // been joined already.
    let mut holes: Vec<Vec<At>> = holes.iter().filter(|h| h.len() > 2).cloned().collect();
    for hole in &mut holes {
        if turn(hole) > 0.0 {
            hole.reverse();
        }
        let order = |a: &usize, b: &usize| hole[*a][0].total_cmp(&hole[*b][0]);
        let first = (0..hole.len()).min_by(order).unwrap_or(0);
        hole.rotate_left(first);
    }
    holes.sort_by(|a, b| a[0][0].total_cmp(&b[0][0]));
    for hole in holes {
        let [x, y] = hole[0];
        let mut best: Option<(f64, usize)> = None;
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if (a[1] <= y) == (b[1] <= y) {
                continue;
            }
            let cross = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if cross <= x + 1e-9 && best.is_none_or(|(at, _)| cross > at) {
                best = Some((cross, i));
            }
        }
        // A hole outside of its area cuts nothing.
        let Some((cross, side)) = best else { continue };
        let gate = [cross, y];
        let cut = [gate]
            .into_iter()
            .chain(hole.iter().copied())
            .chain([hole[0], gate]);
        ring.splice(side + 1..side + 1, cut);
    }
    ring
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holes_are_cut_in_from_the_left() {
        let square = |x: f64, y: f64, r: f64| {
            vec![
                [x - r, y - r],
                [x + r, y - r],
                [x + r, y + r],
                [x - r, y + r],
            ]
        };
        let area = |ring: &[At]| {
            let next = ring.iter().cycle().skip(1);
            let sum: f64 = ring
                .iter()
                .zip(next)
                .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                .sum();
            sum / 2.0
        };
        let holes = [
            square(20.0, 0.0, 5.0),
            square(-10.0, 2.0, 10.0),
            square(20.0, 30.0, 4.0),
        ];
        let ring = joined(&square(0.0, 0.0, 50.0), &holes);
        // Cuts have no area, so what is left is the difference.
        assert_eq!(area(&ring), 10_000.0 - 100.0 - 400.0 - 64.0);
        assert_eq!(ring.len(), 4 + 3 * (4 + 3));
    }

    #[test]
    fn numbers_and_names_are_written_as_the_format_wants() {
        assert_eq!(mm(1000.0), "25.4");
        assert_eq!(mm(-0.5), "-0.0127");
        assert_eq!(mm(0.0), "0");
        assert_eq!(steps(39.370_078_74), 1_000_000);
        assert_eq!(safe("A,B*µ"), "A\\u002CB\\u002A\\u00B5");
    }
}
