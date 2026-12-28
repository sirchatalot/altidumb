//! Reads Gerber and drill files and draws them, to compare ours with others. It shares no code with
//! what writes them.

use std::collections::HashMap;

use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use i_overlay::float::single::SingleFloatOverlay;

pub type At = [f64; 2];

/// Something plotted, as outlines in mils that may overlap.
struct Plot {
    outlines: Vec<Vec<At>>,
    clear: bool,
}

#[derive(Default)]
pub struct Gerber {
    plots: Vec<Plot>,
    /// `%TF.FileFunction,...` and the like, without the signs around them.
    pub attributes: Vec<String>,
    /// Pads that were plotted at once.
    pub flashes: usize,
}

fn circle(center: At, radius: f64) -> Vec<At> {
    let point = |i: usize| {
        let (sin, cos) = (i as f64 / 48.0 * std::f64::consts::TAU).sin_cos();
        [center[0] + radius * cos, center[1] + radius * sin]
    };
    (0..48).map(point).collect()
}

/// A line with round ends.
fn stroke(from: At, to: At, width: f64) -> Vec<Vec<At>> {
    let r = width / 2.0;
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx.hypot(dy);
    let mut out = vec![circle(from, r)];
    if length > 0.0 {
        let (nx, ny) = (-dy / length * r, dx / length * r);
        out.push(vec![
            [from[0] - nx, from[1] - ny],
            [to[0] - nx, to[1] - ny],
            [to[0] + nx, to[1] + ny],
            [from[0] + nx, from[1] + ny],
        ]);
        out.push(circle(to, r));
    }
    out
}

fn bar(center: At, width: f64, height: f64) -> Vec<At> {
    let (x, y) = (width / 2.0, height / 2.0);
    [[-x, -y], [x, -y], [x, y], [-x, y]]
        .map(|p| [center[0] + p[0], center[1] + p[1]])
        .to_vec()
}

fn turned(points: Vec<At>, degrees: f64) -> Vec<At> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    points
        .into_iter()
        .map(|[x, y]| [x * cos - y * sin, x * sin + y * cos])
        .collect()
}

/// The outlines of a macro, which has numbers separated by commas for each part. Parts can clear what
/// those before them have drawn.
fn made_of(parts: &str) -> Vec<Vec<At>> {
    let mut areas: Vec<Vec<Vec<At>>> = Vec::new();
    let mut out = Vec::new();
    let mut is_cut = false;
    for part in parts
        .split('*')
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.starts_with("0 "))
    {
        let n: Vec<f64> = part.split(',').map(|v| v.trim().parse().unwrap()).collect();
        let rotation = |i: usize| n.get(i).copied().unwrap_or(0.0);
        let shapes = match n[0] as i32 {
            1 => vec![turned(circle([n[3], n[4]], n[2] / 2.0), rotation(5))],
            4 => {
                let count = n[2] as usize;
                let points = (0..count).map(|i| [n[3 + 2 * i], n[4 + 2 * i]]).collect();
                vec![turned(points, n[5 + 2 * count])]
            }
            // A ring in four pieces.
            7 => {
                let ring = vec![vec![circle([n[1], n[2]], n[3] / 2.0)]];
                let hole = vec![vec![circle([n[1], n[2]], n[4] / 2.0)]];
                let bars = [
                    bar([n[1], n[2]], n[5], 2.0 * n[3]),
                    bar([n[1], n[2]], 2.0 * n[3], n[5]),
                ];
                let bars = bars.map(|b| vec![turned(b, n[6])]).to_vec();
                let ring = ring.overlay(&hole, OverlayRule::Difference, FillRule::NonZero);
                areas.extend(ring.overlay(&bars, OverlayRule::Difference, FillRule::NonZero));
                is_cut = true;
                continue;
            }
            20 => {
                let (from, to) = ([n[3], n[4]], [n[5], n[6]]);
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                let half = n[2] / 2.0 / dx.hypot(dy).max(1e-12);
                let (nx, ny) = (-dy * half, dx * half);
                let ring = vec![
                    [from[0] - nx, from[1] - ny],
                    [to[0] - nx, to[1] - ny],
                    [to[0] + nx, to[1] + ny],
                    [from[0] + nx, from[1] + ny],
                ];
                vec![turned(ring, n[7])]
            }
            21 => vec![turned(bar([n[4], n[5]], n[2], n[3]), rotation(6))],
            other => panic!("part {other} of a macro isn't read"),
        };
        let own: Vec<_> = shapes.iter().map(|s| vec![s.clone()]).collect();
        let rule = match n[1] == 0.0 {
            true => OverlayRule::Difference,
            false => OverlayRule::Union,
        };
        is_cut |= n[1] == 0.0;
        areas = areas.overlay(&own, rule, FillRule::NonZero);
        out.extend(shapes);
    }
    if is_cut {
        assert!(
            areas.iter().all(|a| a.len() == 1),
            "holes in macros aren't read"
        );
        return areas.into_iter().flatten().collect();
    }
    out
}

/// The shape of an aperture, around its middle, and its width if it is round.
type Aperture = (Vec<Vec<At>>, Option<f64>);

pub fn read(text: &str) -> Gerber {
    let mut gerber = Gerber::default();
    let mut macros: HashMap<String, String> = HashMap::new();
    let mut apertures: HashMap<u32, Aperture> = HashMap::new();
    // Mils for a unit and for the last decimal.
    let (mut unit, mut decimals) = (1000.0, 5);
    let (mut at, mut mode, mut current, mut clear) = ([0.0; 2], 1, 0, false);
    let mut region: Option<Vec<Vec<At>>> = None;
    let mut last = 2;
    let text = text.replace(['\r', '\n'], "");
    let mut rest = text.as_str();
    while !rest.is_empty() {
        if let Some(inside) = rest.strip_prefix('%') {
            let end = inside.find('%').unwrap();
            let command = &inside[..end];
            rest = &inside[end + 1..];
            if let Some(definition) = command.strip_prefix("AM") {
                let (name, parts) = definition.split_once('*').unwrap();
                macros.insert(name.to_owned(), parts.to_owned());
                continue;
            }
            for command in command.split('*').filter(|c| !c.is_empty()) {
                if let Some(format) = command.strip_prefix("FSLA") {
                    decimals = format[2..3].parse().unwrap();
                } else if command == "MOMM" {
                    unit = 1000.0 / 25.4;
                } else if command == "MOIN" {
                    unit = 1000.0;
                } else if command == "LPC" || command == "LPD" {
                    clear = command == "LPC";
                } else if let Some(definition) = command.strip_prefix("ADD") {
                    let digits = definition.find(|c: char| !c.is_ascii_digit()).unwrap();
                    let number: u32 = definition[..digits].parse().unwrap();
                    let (name, sizes) = definition[digits..]
                        .split_once(',')
                        .unwrap_or((&definition[digits..], ""));
                    let n: Vec<f64> = sizes
                        .split('X')
                        .filter(|s| !s.is_empty())
                        .map(|s| s.parse::<f64>().unwrap() * unit)
                        .collect();
                    let shape: Aperture = match name {
                        "C" => (vec![circle([0.0; 2], n[0] / 2.0)], Some(n[0])),
                        "R" => (vec![bar([0.0; 2], n[0], n[1])], None),
                        "O" => {
                            let thin = n[0].min(n[1]);
                            let half = [(n[0] - thin) / 2.0, (n[1] - thin) / 2.0];
                            (stroke([-half[0], -half[1]], half, thin), None)
                        }
                        // The size across its corners, how many there are, and an angle.
                        "P" => {
                            let count = (n[1] / unit).round() as usize;
                            let start = n.get(2).map_or(0.0, |a| (a / unit).to_radians());
                            let corner = |i: usize| {
                                let turn = i as f64 / count as f64 * std::f64::consts::TAU;
                                let (sin, cos) = (start + turn).sin_cos();
                                [n[0] / 2.0 * cos, n[0] / 2.0 * sin]
                            };
                            (vec![(0..count).map(corner).collect()], None)
                        }
                        name => {
                            let parts = macros
                                .get(name)
                                .unwrap_or_else(|| panic!("no aperture {name}"));
                            let mut shape = made_of(parts);
                            shape
                                .iter_mut()
                                .flatten()
                                .flatten()
                                .for_each(|v| *v *= unit);
                            (shape, None)
                        }
                    };
                    apertures.insert(number, shape);
                } else if command.starts_with(['T', 'I']) {
                    gerber.attributes.push(command.to_owned());
                } else {
                    panic!("{command} isn't read");
                }
            }
            continue;
        }
        let end = rest.find('*').unwrap();
        let mut command = &rest[..end];
        rest = &rest[end + 1..];
        if command.starts_with("G04") {
            continue;
        }
        while let Some(code) = command.strip_prefix('G') {
            let number: u32 = code[..2].parse().unwrap();
            match number {
                1..=3 => mode = number,
                36 => region = Some(Vec::new()),
                37 => {
                    let outlines = region.take().unwrap();
                    // Each is an area of its own, so they mustn't cancel each other out.
                    for outline in outlines.into_iter().filter(|o| o.len() > 2) {
                        gerber.plots.push(Plot {
                            outlines: vec![outline],
                            clear,
                        });
                    }
                }
                54 | 70 | 71 | 74 | 75 | 90 => {}
                other => panic!("G{other} isn't read"),
            }
            command = &code[2..];
        }
        if command.is_empty() || command.starts_with('M') {
            continue;
        }
        if let Some(number) = command.strip_prefix('D')
            && let Ok(number @ 10..) = number.parse()
        {
            current = number;
            continue;
        }
        // Positions that aren't given stay as they were.
        let mut to = at;
        let mut offset = [0.0; 2];
        let mut how = last;
        let mut letters = command;
        while let Some(letter) = letters.chars().next() {
            let end = letters[1..].find(|c: char| c.is_ascii_alphabetic());
            let end = end.map_or(letters.len(), |e| e + 1);
            let number = &letters[1..end];
            let value = || number.parse::<f64>().unwrap() / 10f64.powi(decimals) * unit;
            match letter {
                'X' => to[0] = value(),
                'Y' => to[1] = value(),
                'I' => offset[0] = value(),
                'J' => offset[1] = value(),
                'D' => how = number.parse().unwrap(),
                other => panic!("{other} isn't read in {command}"),
            }
            letters = &letters[end..];
        }
        last = how;
        match how {
            1 => {
                let mut points = vec![at];
                if mode == 1 {
                    points.push(to);
                } else {
                    let center = [at[0] + offset[0], at[1] + offset[1]];
                    let angle = |p: At| (p[1] - center[1]).atan2(p[0] - center[0]);
                    let radius = offset[0].hypot(offset[1]);
                    let (start, end) = (angle(at), angle(to));
                    let whole = std::f64::consts::TAU;
                    let mut sweep = if mode == 3 { end - start } else { start - end };
                    sweep = sweep.rem_euclid(whole);
                    if sweep < 1e-9 {
                        sweep = whole;
                    }
                    let count = (sweep / whole * 180.0).ceil().max(2.0) as usize;
                    let sign = if mode == 3 { 1.0 } else { -1.0 };
                    points.extend((1..=count).map(|i| {
                        let (sin, cos) = (start + sign * sweep * i as f64 / count as f64).sin_cos();
                        [center[0] + radius * cos, center[1] + radius * sin]
                    }));
                }
                match &mut region {
                    Some(outlines) => outlines.last_mut().unwrap().extend(&points[1..]),
                    None => {
                        let (shape, width) = &apertures[&current];
                        for side in points.windows(2) {
                            let outlines = match width {
                                Some(width) => stroke(side[0], side[1], *width),
                                // Drawn with a square one, which is as wide as it is along lines
                                // that are level or upright.
                                None => swept(shape, side[0], side[1]),
                            };
                            gerber.plots.push(Plot { outlines, clear });
                        }
                    }
                }
            }
            2 => {
                if let Some(outlines) = &mut region {
                    outlines.push(vec![to]);
                }
            }
            3 => {
                let place =
                    |ring: &Vec<At>| ring.iter().map(|p| [p[0] + to[0], p[1] + to[1]]).collect();
                let outlines = apertures[&current].0.iter().map(place).collect();
                gerber.plots.push(Plot { outlines, clear });
                gerber.flashes += 1;
            }
            other => panic!("D{other} isn't read"),
        }
        at = to;
    }
    gerber
}

/// A bar along a line, for an aperture that isn't round.
fn swept(shape: &[Vec<At>], from: At, to: At) -> Vec<Vec<At>> {
    let points = || shape.iter().flatten();
    let x = points().map(|p| p[0]).fold(0.0, f64::max);
    let y = points().map(|p| p[1]).fold(0.0, f64::max);
    let ring = [
        [from[0].min(to[0]) - x, from[1].min(to[1]) - y],
        [from[0].max(to[0]) + x, from[1].min(to[1]) - y],
        [from[0].max(to[0]) + x, from[1].max(to[1]) + y],
        [from[0].min(to[0]) - x, from[1].max(to[1]) + y],
    ];
    vec![ring.to_vec()]
}

/// A drawing in black and white, one byte for each point.
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub points: Vec<bool>,
}

impl Gerber {
    pub fn bounds(&self) -> [f64; 4] {
        let points = self.plots.iter().flat_map(|p| p.outlines.iter().flatten());
        points.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        })
    }

    /// Draws an area with a point every `step` mils.
    pub fn draw(&self, area: [f64; 4], step: f64) -> Bitmap {
        let width = ((area[2] - area[0]) / step).ceil() as usize;
        let height = ((area[3] - area[1]) / step).ceil() as usize;
        let mut points = vec![false; width * height];
        for plot in &self.plots {
            // An outline of its own each, because their directions differ.
            for ring in &plot.outlines {
                let low = ring.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
                let high = ring.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
                let row = |y: f64| ((y - area[1]) / step - 0.5).clamp(0.0, height as f64);
                for line in row(low).ceil() as usize..(row(high).floor() as usize + 1).min(height) {
                    let y = area[1] + (line as f64 + 0.5) * step;
                    let mut crossed: Vec<(f64, i32)> = Vec::new();
                    for (i, a) in ring.iter().enumerate() {
                        let b = ring[(i + 1) % ring.len()];
                        if (a[1] <= y) != (b[1] <= y) {
                            let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                            crossed.push((x, if a[1] <= y { 1 } else { -1 }));
                        }
                    }
                    crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let mut winding = 0;
                    for pair in crossed.windows(2) {
                        winding += pair[0].1;
                        if winding == 0 {
                            continue;
                        }
                        let column = |x: f64| {
                            ((x - area[0]) / step - 0.5).ceil().clamp(0.0, width as f64) as usize
                        };
                        points[line * width + column(pair[0].0)
                            ..line * width + column(pair[1].0).max(column(pair[0].0))]
                            .fill(!plot.clear);
                    }
                }
            }
        }
        Bitmap {
            width,
            height,
            points,
        }
    }
}

impl Bitmap {
    pub fn count(&self) -> usize {
        self.points.iter().filter(|p| **p).count()
    }

    /// Where two drawings differ by more than their edges: points that have no equal within
    /// `reach` points. First what only this one has, then what only the other has.
    pub fn differs(&self, other: &Self, reach: usize) -> [Vec<(usize, usize)>; 2] {
        assert_eq!((self.width, self.height), (other.width, other.height));
        let only = |a: &Self, b: &Self| {
            let mut found = Vec::new();
            for y in 0..a.height {
                for x in 0..a.width {
                    if !a.points[y * a.width + x] || b.points[y * a.width + x] {
                        continue;
                    }
                    let rows = y.saturating_sub(reach)..(y + reach + 1).min(a.height);
                    let columns = x.saturating_sub(reach)..(x + reach + 1).min(a.width);
                    let mut near = rows.flat_map(|r| columns.clone().map(move |c| r * a.width + c));
                    if !near.any(|i| b.points[i]) {
                        found.push((x, y));
                    }
                }
            }
            found
        };
        [only(self, other), only(other, self)]
    }

    /// Both drawings in a picture: what they share in gray, this one red, the other blue.
    pub fn save_with(&self, other: &Self, path: &std::path::Path) {
        let mut bytes = format!("P6 {} {} 255\n", self.width, self.height).into_bytes();
        for y in (0..self.height).rev() {
            for x in 0..self.width {
                let i = y * self.width + x;
                bytes.extend(match (self.points[i], other.points[i]) {
                    (true, true) => [170, 170, 170],
                    (true, false) => [230, 0, 0],
                    (false, true) => [0, 0, 230],
                    (false, false) => [255, 255, 255],
                });
            }
        }
        std::fs::write(path, bytes).unwrap();
    }
}

/// A hole: where it starts and ends, and its size, in mils.
pub type Hole = ([i64; 2], [i64; 2], i64);

/// The holes of a drill file, in hundredths of a mil and in order.
pub fn holes(text: &str) -> Vec<Hole> {
    let mut found = Vec::new();
    let mut tools: HashMap<u32, f64> = HashMap::new();
    let (mut unit, mut size, mut at) = (1000.0, 0.0, [0.0; 2]);
    let mut decimals = 5;
    let mut slot: Option<At> = None;
    let hundredths = |v: f64| (v * 100.0).round() as i64;
    let mut add = |from: At, to: At, size: f64| {
        found.push((from.map(hundredths), to.map(hundredths), hundredths(size)));
    };
    let mut in_body = false;
    for line in text.lines().map(str::trim) {
        if let Some(format) = line.strip_prefix(";FILE_FORMAT=") {
            decimals = format.split(':').nth(1).unwrap().parse().unwrap();
        }
        if line.starts_with("METRIC") {
            unit = 1000.0 / 25.4;
        }
        if line == "%" {
            in_body = true;
        }
        let number = |text: &str| -> f64 {
            if text.contains('.') {
                return text.parse::<f64>().unwrap() * unit;
            }
            // Zeros at the end are left out.
            let sign = if text.starts_with('-') { -1.0 } else { 1.0 };
            let digits = text.trim_start_matches(['-', '+']);
            let digits = format!("{digits:0<width$}", width = 2 + decimals);
            sign * digits.parse::<f64>().unwrap() / 10f64.powi(decimals as i32) * unit
        };
        if let Some(tool) = line.strip_prefix('T') {
            let digits = tool
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(tool.len());
            let name = tool[..digits].parse().unwrap();
            match tool.split_once('C') {
                Some((_, value)) if !in_body => {
                    tools.insert(name, value.parse::<f64>().unwrap() * unit);
                }
                _ => size = tools[&name],
            }
            continue;
        }
        if !in_body || line.starts_with(['M', '%', ';']) || matches!(line, "G90" | "G05") {
            continue;
        }
        let place = |text: &str, from: At| -> At {
            let mut to = from;
            let mut rest = text;
            while let Some(letter) = rest.chars().next() {
                let end = rest[1..].find(['X', 'Y']).map_or(rest.len(), |e| e + 1);
                to[usize::from(letter == 'Y')] = number(&rest[1..end]);
                rest = &rest[end..];
            }
            to
        };
        if let Some(to) = line.strip_prefix("G00") {
            at = place(to, at);
            slot = Some(at);
        } else if let Some(to) = line.strip_prefix("G01") {
            let to = place(to, at);
            add(slot.unwrap(), to, size);
            at = to;
        } else if let Some((from, to)) = line.split_once("G85") {
            let from = place(from, at);
            at = place(to, from);
            add(from, at, size);
        } else {
            at = place(line, at);
            add(at, at, size);
        }
    }
    found.sort_unstable();
    found
}
