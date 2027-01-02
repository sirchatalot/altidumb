//! Tables of drills, layers and parts.

use std::collections::BTreeMap;

use altium_io::xml::Element;
use scene::Color;

use super::canvas::{Align, Canvas, Filling, LINE, Lettering, Placement, Stroke};
use super::draw::Drawer;
use super::facts::{Facts, Hole, StackRow};
use super::styles::{BLACK, filling};
use super::values::{At, color, flag, number, point, text, whole};

/// Space on both sides of what is in a cell, and above and below it.
const PAD: f64 = 4.0;

#[derive(Debug, Clone, PartialEq)]
enum Cell {
    Text(String),
    Symbol(i64, f64),
}

struct Column {
    title: String,
    /// As wide as its texts need if it is 0.
    width: f64,
    align: Align,
}

/// The lines of a cell, or its symbol with a size.
type Filled = (Vec<String>, Option<(i64, f64)>);

struct Table<'a> {
    columns: Vec<Column>,
    rows: Vec<Vec<Cell>>,
    letters: &'a Lettering,
    line: Stroke,
    stripes: [Color; 2],
}

impl Table<'_> {
    fn widths(&self) -> Vec<f64> {
        let width = |(i, column): (usize, &Column)| {
            // What a file says is the width between the lines.
            if column.width > 0.0 {
                return column.width + self.line.width;
            }
            let cells = self.rows.iter().filter_map(|row| row.get(i));
            let widest = cells.map(|cell| match cell {
                Cell::Text(text) => text
                    .lines()
                    .map(|l| self.letters.width(l))
                    .fold(0.0, f64::max),
                Cell::Symbol(_, size) => *size,
            });
            widest.fold(self.letters.width(&column.title), f64::max) + 2.0 * PAD + self.line.width
        };
        self.columns.iter().enumerate().map(width).collect()
    }

    /// Draws the table with its lower left corner at a point, and returns its bounds and the height of the middle of
    /// each row.
    fn draw(&self, canvas: &mut Canvas, at: At) -> ([f64; 4], Vec<f64>) {
        canvas.place = Placement::NONE;
        let widths = self.widths();
        let wide: f64 = widths.iter().sum();
        let titles = self
            .columns
            .iter()
            .map(|c| Cell::Text(c.title.clone()))
            .collect();
        let rows: Vec<Vec<Filled>> = std::iter::once(&titles)
            .chain(&self.rows)
            .map(|row| {
                let cells = row.iter().zip(&widths);
                let cells = cells.map(|(cell, width)| match cell {
                    Cell::Text(text) => (self.letters.wrapped(text, width - 2.0 * PAD), None),
                    Cell::Symbol(symbol, size) => (Vec::new(), Some((*symbol, *size))),
                });
                cells.collect()
            })
            .collect();
        let step = self.letters.size * LINE;
        let height = |row: &Vec<Filled>| {
            let lines = row
                .iter()
                .map(|(lines, _)| lines.len())
                .max()
                .unwrap_or(1)
                .max(1);
            let symbols = row.iter().filter_map(|(_, symbol)| *symbol);
            let symbol = symbols.map(|(_, size)| size + 8.0).fold(0.0, f64::max);
            // Measured in PDF files that Altium made: between the lines there is only the text.
            (lines as f64 * step).max(symbol) + self.line.width
        };
        let heights: Vec<f64> = rows.iter().map(height).collect();
        // The lines are inside of what the table takes up.
        let [left, bottom] = at.map(|v| v + self.line.width / 2.0);
        let top = bottom + heights.iter().sum::<f64>();
        let mut middles = Vec::new();
        let mut y = top;
        for (i, (row, height)) in rows.iter().zip(&heights).enumerate() {
            let low = y - height;
            let space = [left, low, left + wide, y];
            canvas.rectangle(space, Filling::Solid(self.stripes[i % 2]));
            if i > 0 {
                middles.push(f64::midpoint(low, y));
            }
            let mut x = left;
            for (((lines, symbol), width), column) in row.iter().zip(&widths).zip(&self.columns) {
                let space = [x + PAD, low, x + width - PAD, y];
                if let Some((symbol, size)) = symbol {
                    let middle = [x + width / 2.0, f64::midpoint(low, y)];
                    drill_symbol(canvas, *symbol, middle, size.min(height - 2.0), &self.line);
                }
                canvas.lines(lines, self.letters, space, column.align, Align::Middle);
                x += width;
            }
            canvas.line(&[[left, y], [left + wide, y]], &self.line);
            y = low;
        }
        canvas.line(&[[left, bottom], [left + wide, bottom]], &self.line);
        let mut x = left;
        for width in std::iter::once(0.0).chain(widths) {
            x += width;
            canvas.line(&[[x, bottom], [x, top]], &self.line);
        }
        ([left, bottom, left + wide, top], middles)
    }
}

/// Holes that are made in the same way.
pub struct DrillGroup<'a> {
    pub holes: Vec<&'a Hole>,
    pub symbol: i64,
    pub size: f64,
}

/// Puts holes together by size, plating, and whatever else the document says.
pub fn drill_groups<'a>(facts: &'a Facts, logic: Option<&Element>) -> Vec<DrillGroup<'a>> {
    let by = logic
        .and_then(|l| l.at("Grouping"))
        .into_iter()
        .flat_map(Element::children);
    let mut by: Vec<i64> = by.filter_map(|c| c.text().parse().ok()).collect();
    if by.is_empty() {
        by = vec![2, 10, 3];
    }
    let mut groups: BTreeMap<(i64, Vec<String>), Vec<&Hole>> = BTreeMap::new();
    for hole in &facts.holes {
        let keys = by.iter().map(|column| match column {
            // In steps of a tenth of a mil, so that what is the same size in another unit isn't another size.
            2 => String::new(),
            3 => hole.is_plated.to_string(),
            4 => hole.kind.to_string(),
            5 => format!("{:?}", hole.layer_ids),
            6 => hole.is_via.to_string(),
            7 => hole.pad_shape.to_string(),
            8 => hole.template.clone(),
            10 => format!("{:?}", hole.tolerance),
            11 => format!("{:.3}", hole.length),
            _ => String::new(),
        });
        let size = (hole.size / 96.0 * 10_000.0).round() as i64;
        groups.entry((size, keys.collect())).or_default().push(hole);
    }
    let assigned = logic
        .and_then(|l| l.at("AssignedSymbols"))
        .into_iter()
        .flat_map(Element::children);
    let assigned: BTreeMap<i64, (i64, f64)> = assigned
        .filter_map(|s| {
            Some((
                whole(s, "Position")?,
                (whole(s, "Code")?, number(s, "Size")?),
            ))
        })
        .collect();
    let used: Vec<i64> = assigned.values().map(|(code, _)| *code).collect();
    let mut free = (0..).filter(|code| !used.contains(code));
    let groups = groups.into_values().enumerate();
    let groups = groups.map(|(i, holes)| {
        let known = assigned.get(&(i as i64)).copied();
        let (symbol, size) = known.unwrap_or_else(|| (free.next().unwrap_or(0), 8.0));
        DrillGroup {
            holes,
            symbol,
            size: size.clamp(2.0, 100.0),
        }
    });
    groups.collect()
}

/// Draws one of the symbols for drills. The first ones are easy to tell apart, and the others combine them.
pub fn drill_symbol(canvas: &mut Canvas, symbol: i64, [x, y]: At, size: f64, stroke: &Stroke) {
    // Squares are as wide as circles, so their corners are further out.
    let r = match symbol {
        9 => size / std::f64::consts::SQRT_2,
        _ => size / 2.0,
    };
    let on = |degrees: f64, far: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [x + far * cos, y + far * sin]
    };
    let ring = |corners: usize, from: f64| -> Vec<At> {
        (0..corners)
            .map(|i| on(from + 360.0 * i as f64 / corners as f64, r))
            .collect()
    };
    // Three of Altium's numbers are known from a sample: 0 is a circle, 1 a triangle that points down, and 9 a square.
    let symbol = match symbol {
        1 => 4,
        4 => 9,
        9 => 1,
        other => other.rem_euclid(28),
    };
    let border = match symbol % 7 {
        0 => ring(24, 0.0),
        1 => ring(4, 45.0),
        2 => ring(3, 90.0),
        3 => ring(4, 0.0),
        4 => ring(3, 270.0),
        5 => ring(6, 0.0),
        _ => ring(5, 90.0),
    };
    canvas.ring(&border, stroke);
    let crosses: &[f64] = match symbol / 7 {
        0 => &[],
        1 => &[0.0, 90.0],
        2 => &[45.0, 135.0],
        _ => &[90.0],
    };
    for cross in crosses {
        canvas.line(&[on(*cross, r), on(cross + 180.0, r)], stroke);
    }
}

fn stripes(item: &Element, even: &str, odd: &str) -> [Color; 2] {
    [
        color(item, even).unwrap_or([243, 243, 243, 255]),
        color(item, odd).unwrap_or([217, 217, 217, 255]),
    ]
}

/// The same words if all of them are the same.
fn common(texts: impl Iterator<Item = String>) -> String {
    let all: std::collections::BTreeSet<String> = texts.collect();
    all.into_iter().collect::<Vec<_>>().join(", ")
}

impl Drawer<'_> {
    pub fn drill_table(&mut self, item: &Element<'static>) {
        let shared = self.shared;
        let format = shared.units.of(item);
        let letters =
            shared
                .styles
                .letters(item, "LabelFontStyleId", "UseDocumentFont", "TextColor");
        let columns = item.at("Columns").into_iter().flat_map(Element::children);
        let mut columns: Vec<_> = columns
            .filter_map(|c| {
                let key = whole(c, "Key")?;
                let value = c.at("Value").filter(|v| flag(v, "Visible"))?;
                let column = Column {
                    title: text(value, "Name"),
                    width: number(value, "Width").unwrap_or(0.0),
                    align: Align::of(&text(value, "Align")),
                };
                Some((whole(value, "Position").unwrap_or(key), key, column))
            })
            .collect();
        columns.sort_by_key(|(position, key, _)| (*position, *key));
        let groups = drill_groups(&shared.facts, shared.drills.as_ref());
        let cell = |group: &super::tables::DrillGroup, key: i64| -> Cell {
            let all = |of: &dyn Fn(&Hole) -> String| common(group.holes.iter().map(|h| of(h)));
            Cell::Text(match key {
                0 => return Cell::Symbol(group.symbol, group.size),
                1 => group.holes.len().to_string(),
                2 => group
                    .holes
                    .first()
                    .map(|h| format.length(h.size))
                    .unwrap_or_default(),
                3 => all(&|h| if h.is_plated { "Plated" } else { "Non-Plated" }.to_owned()),
                4 => all(&|h| ["Round", "Square", "Slot"][h.kind.clamp(0, 2) as usize].to_owned()),
                5 => all(&|h| h.layers.join(" - ")),
                6 => all(&|h| if h.is_via { "Via" } else { "Pad" }.to_owned()),
                7 => all(&|h| {
                    if h.pad_shape == 0 {
                        "Round"
                    } else {
                        "Rectangular"
                    }
                    .to_owned()
                }),
                8 => all(&|h| h.template.clone()),
                9 => all(&|h| h.description.clone()),
                10 => all(&|h| {
                    let [more, less] = h.tolerance;
                    let one = |sign: &str, v: Option<f64>| {
                        v.map(|v| format!("{sign}{}", format.length(v.abs())))
                    };
                    [one("+", more), one("-", less)]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("/")
                }),
                11 => all(&|h| {
                    if h.length > 0.0 {
                        format.length(h.length)
                    } else {
                        String::new()
                    }
                }),
                _ => String::new(),
            })
        };
        let keys: Vec<i64> = columns.iter().map(|(_, key, _)| *key).collect();
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        for group in &groups {
            rows.push(keys.iter().map(|key| cell(group, *key)).collect());
        }
        if flag(item, "IsShowFooter") {
            let total = format!("{} Total", shared.facts.holes.len());
            let foot = |key: &i64| {
                Cell::Text(if *key == 1 {
                    total.clone()
                } else {
                    String::new()
                })
            };
            rows.push(keys.iter().map(foot).collect());
        }
        let table = Table {
            columns: columns.into_iter().map(|(.., column)| column).collect(),
            rows,
            letters: &letters,
            line: shared.styles.line(item, "LineStyleId"),
            stripes: stripes(item, "EvenLineColor", "NonEvenLineColor"),
        };
        let (area, _) = table.draw(
            &mut self.canvas,
            point(item, "Location").unwrap_or_default(),
        );
        self.title(item, area, &[]);
    }

    pub fn bill_of_materials(&mut self, item: &Element<'static>) {
        let shared = self.shared;
        let letters =
            shared
                .styles
                .letters(item, "LabelFontStyleId", "UseDocumentFont", "TextColor");
        let shown = item
            .at("ShowedColumns")
            .into_iter()
            .flat_map(Element::children);
        let (columns, patterns): (Vec<Column>, Vec<String>) = shown
            .map(|c| {
                let column = Column {
                    title: text(c, "Name"),
                    width: number(c, "Width").unwrap_or(0.0),
                    align: Align::of(&text(c, "Align")),
                };
                (column, text(c, "SourcePattern"))
            })
            .unzip();
        let shows_all = flag(item, "ShowNotFitted");
        let rows = shared.facts.bom.iter().filter_map(|row| {
            let fitted = |d: &&String| shows_all || !shared.facts.left_out.contains(*d);
            let designators: Vec<&String> = row.designators.iter().filter(fitted).collect();
            if designators.is_empty() {
                return None;
            }
            let value = |name: &str| match name {
                "Quantity" => designators.len().to_string(),
                "Designator" => designators
                    .iter()
                    .map(|d| d.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                _ => {
                    // The same by another name in files.
                    let name = if name == "Footprint" { "Pattern" } else { name };
                    let same = |(n, _): &&(String, String)| n.eq_ignore_ascii_case(name);
                    row.values
                        .iter()
                        .find(same)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default()
                }
            };
            Some(
                patterns
                    .iter()
                    .map(|p| Cell::Text(filled(p, &value)))
                    .collect(),
            )
        });
        let table = Table {
            columns,
            rows: rows.collect(),
            letters: &letters,
            line: shared.styles.line(item, "LineStyleId"),
            stripes: stripes(item, "EvenRowColor", "NonEvenRowColor"),
        };
        let (area, _) = table.draw(
            &mut self.canvas,
            point(item, "Location").unwrap_or_default(),
        );
        self.title(item, area, &[]);
    }

    /// The layers on top of each other, with a table of what they are.
    pub fn stack_legend(&mut self, item: &Element<'static>) {
        let shared = self.shared;
        let logic = shared.stack.as_ref();
        let format = shared.units.of(item);
        let letters =
            shared
                .styles
                .letters(item, "TextFontStyleId", "UseDocumentFont", "TextColor");
        let line = shared.styles.line(item, "LineStyleId");
        let keys = logic
            .and_then(|l| l.at("ShowedColumns"))
            .into_iter()
            .flat_map(Element::children);
        let keys: Vec<i64> = keys
            .filter_map(|k| k.text().parse().ok())
            .filter(|k| *k >= 0)
            .collect();
        let names = logic
            .and_then(|l| l.at("ColumnNames"))
            .into_iter()
            .flat_map(Element::children);
        let names: BTreeMap<i64, String> = names
            .filter_map(|n| Some((whole(n, "key")?, text(n, "value"))))
            .collect();
        let layers = &shared.facts.stack;
        let cell = |layer: &StackRow, key: i64| -> String {
            let other = |name: &str| {
                layer
                    .more
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.clone())
            };
            let constant = |v: f64| {
                if v > 0.0 {
                    v.to_string()
                } else {
                    String::new()
                }
            };
            match key {
                // The type says it already.
                0 if layer.name == layer.goal => String::new(),
                0 => layer.name.clone(),
                1 if layer.goal == "SolderMask" => "Surface Material".to_owned(),
                1 if is_dielectric(layer) => String::new(),
                3 if !is_dielectric(layer) => String::new(),
                1 | 3 => layer.material.clone(),
                2 if layer.thickness > 0.0 => format.length(layer.thickness),
                4 if layer.goal == "Other" => "Surface Finish".to_owned(),
                4 => spaced(&layer.goal),
                5 => layer.gerber.clone(),
                6 => constant(layer.loss),
                7 => constant(layer.constant),
                19 if layer.number > 0 => layer.number.to_string(),
                8..=18 => other(
                    [
                        "Process",
                        "Manufacturer",
                        "Frequency",
                        "GlassTransTemp",
                        "Comment",
                        "Note",
                        "Weight",
                        "Description",
                        "Constructions",
                        "Solid",
                        "Resin",
                    ][key as usize - 8],
                )
                .unwrap_or_default(),
                _ => String::new(),
            }
        };
        // Layers of copper, insulation and everything else have texts of their own.
        let style_of = |goal: &str| {
            let (font, paint) = match goal {
                "Signal" | "InternalPlane" => {
                    ("SignalLayerTextFontStyleId", "SignalLayerTextColor")
                }
                "Dielectric" => ("DielectricLayerTextFontStyleId", "DielectricLayerTextColor"),
                _ => ("UsualLayerTextFontStyleId", "UsualLayerTextColor"),
            };
            let own = shared.styles.letters(item, font, "", paint);
            Lettering {
                family: letters.family.clone(),
                size: letters.size,
                ..own
            }
        };
        let rows: Vec<(Vec<String>, Lettering)> = layers
            .iter()
            .map(|l| {
                let cells = keys.iter().map(|k| cell(l, *k)).collect();
                (cells, style_of(&l.goal))
            })
            .collect();
        let title = |key: &i64| names.get(key).cloned().unwrap_or_default();
        let titles: Vec<String> = keys.iter().map(title).collect();
        let value = |name: &str, usual: f64| number(item, name).unwrap_or(usual);
        let at = point(item, "Location").unwrap_or_default();
        let wide = value("ViewWidth", 132.0);
        // Measured in Altium's PDF file, like the rest of this: rows have 4 more than their text, and so does the total.
        let step = letters.size * LINE + 4.0;
        let left = at[0] + wide + value("RelationWidth", 45.0);
        let foot = at[1]
            + if flag(item, "IsShowFooter") {
                step
            } else {
                0.0
            };
        let has_titles = text(item, "IsShowHeader") != "false";
        let top = foot + step * (layers.len() + usize::from(has_titles)) as f64;
        let mut x = left + 4.0;
        for (i, name) in titles.iter().enumerate() {
            let cells = rows.iter().map(|(cells, style)| style.width(&cells[i]));
            let widest = cells.fold(letters.width(name), f64::max);
            let down = 0.36 * letters.size;
            let on = |row: usize| top - step * (row as f64 + 0.5) - down;
            if has_titles {
                self.canvas
                    .letters(name, &letters, [x, on(0)], 0.0, Align::Start);
            }
            for (row, (cells, style)) in rows.iter().enumerate() {
                let y = on(row + usize::from(has_titles));
                self.canvas
                    .letters(&cells[i], style, [x, y], 0.0, Align::Start);
            }
            x += widest + 10.0;
        }
        let right = x - 6.0;
        if foot > at[1] {
            self.canvas.line(&[[left, foot], [right, foot]], &line);
            let total: f64 = layers.iter().map(|l| l.thickness).sum();
            let name = logic
                .map(|l| text(l, "TotalName"))
                .filter(|n| !n.is_empty());
            let words = format!(
                "{}: {}",
                name.unwrap_or_else(|| "Total thickness".to_owned()),
                format.length(total)
            );
            let on = [left, at[1] + step / 2.0 - 0.36 * letters.size];
            self.canvas.letters(&words, &letters, on, 0.0, Align::Start);
        }

        // The picture. Layers are all as high, unless their real thickness is wanted.
        let scale =
            value("ViewScale/Numenator", 100.0) / value("ViewScale/Denominator", 1.0).max(1e-6);
        let (least, most) = (value("MinLayerHeight", 3.8), value("MaxLayerHeight", 113.0));
        let is_true = flag(item, "ShowTrueWidth");
        let height = |l: &StackRow| match (is_true, l.goal.as_str(), l.dielectric) {
            (true, ..) => (l.thickness * scale).clamp(least, most.max(least)),
            (_, "Dielectric", 1) => value("CoreViewLayerHeight", 15.1),
            (_, "Dielectric", 2) => value("PrepregViewLayerHeight", 11.3),
            _ => value("ViewLayerHeight", 7.6),
        };
        let heights: Vec<f64> = layers.iter().map(height).collect();
        let between = value("BetweenLayersSpace", 5.7);
        let tall = heights.iter().sum::<f64>() + between * layers.len().saturating_sub(1) as f64;
        let mut y = f64::midpoint(foot, top) + tall / 2.0;
        let edge = shared.styles.line(item, "ViewLineStyleId").thinner();
        let mut spaces = Vec::new();
        for (i, (layer, height)) in layers.iter().zip(&heights).enumerate() {
            let space = [at[0], y - height, at[0] + wide, y];
            let style = pattern(logic, layer);
            if let Some((Filling::Hatch { .. }, Some(back))) = style {
                self.canvas.rectangle(space, Filling::Solid(back));
            }
            let filling = style.map_or(Filling::Solid(BLACK), |(filling, _)| filling);
            self.canvas.rectangle(space, filling);
            self.canvas.frame(space, &edge);
            let row = (i + usize::from(has_titles)) as f64 + 0.5;
            let ends = [[space[2], y - height / 2.0], [left, top - step * row]];
            self.canvas.line(&ends, &edge);
            spaces.push(space);
            y -= height + between;
        }
        if flag(item, "IsShowDrillPairs") {
            self.drilled_pairs(&spaces, &edge);
        }
        let low = spaces.last().map_or(at[1], |s| s[1]);
        let high = spaces.first().map_or(top, |s| s[3]);
        let drawn = [at[0], at[1].min(low), right, top.max(high)];
        self.title(item, drawn, &[]);
    }

    /// Shows which layers holes join: one hole for each pair, through the pictures of the layers.
    fn drilled_pairs(&mut self, layers: &[[f64; 4]], edge: &Stroke) {
        /// How wide a hole is with its walls, how thick those are, and how far the next one is.
        const WIDE: f64 = 16.0;
        const WALL: f64 = 2.5;
        const NEXT: f64 = 24.0;
        let facts = &self.shared.facts;
        for (i, pair) in facts.pairs.iter().enumerate() {
            let ends = pair.map(|id| facts.stack.iter().position(|l| l.id == id));
            let [Some(first), Some(last)] = ends.map(|e| e.and_then(|e| layers.get(e))) else {
                continue;
            };
            let left = first[0] + 17.0 + NEXT * i as f64;
            if left + WIDE > first[2] {
                break;
            }
            let hole = [left, last[1], left + WIDE, first[3]];
            self.canvas.rectangle(hole, Filling::Solid([255; 4]));
            let walls = [
                [hole[0], hole[1], hole[0] + WALL, hole[3]],
                [hole[2] - WALL, hole[1], hole[2], hole[3]],
            ];
            let copper = pattern(
                self.shared.stack.as_ref(),
                &facts.stack[ends[0].unwrap_or(0)],
            );
            for wall in walls {
                if let Some((filling, back)) = copper {
                    if let Some(back) = back {
                        self.canvas.rectangle(wall, Filling::Solid(back));
                    }
                    self.canvas.rectangle(wall, filling);
                }
                self.canvas.frame(wall, edge);
            }
        }
    }
}

impl Stroke {
    /// For small things, which thick lines would cover.
    fn thinner(mut self) -> Self {
        self.width = self.width.min(0.5);
        self
    }
}

fn is_dielectric(layer: &StackRow) -> bool {
    matches!(layer.goal.as_str(), "Dielectric" | "SolderMask")
}

/// `SolderMask` is two words for readers.
fn spaced(name: &str) -> String {
    let mut out = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.push(letter);
    }
    out
}

/// How a layer is filled, with what is behind its lines.
fn pattern(logic: Option<&Element>, layer: &StackRow) -> Option<(Filling, Option<Color>)> {
    // The finish of a surface has none of its own in the list.
    if layer.goal == "Other" {
        return None;
    }
    let all = logic?
        .at("Patterns")?
        .children()
        .filter(|p| text(p, "m_Item1") == layer.goal);
    let all: Vec<&Element> = all.collect();
    let own = all
        .iter()
        .find(|p| whole(p, "m_Item2") == Some(layer.dielectric));
    let style = own.or(all.first())?.at("m_Item3/FillStyle")?;
    Some((filling(style), color(style, "HatchBackColor")))
}

/// Puts values in place of names in curly brackets.
fn filled(pattern: &str, value: &dyn Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((name, more)) = after.split_once('}') else {
            return out + "{" + after;
        };
        out.push_str(&value(name));
        rest = more;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_of_columns_are_filled_in() {
        let value = |name: &str| format!("<{name}>");
        assert_eq!(filled("{A} at {B C}!", &value), "<A> at <B C>!");
        assert_eq!(filled("no {end", &value), "no {end");
    }

    #[test]
    fn holes_of_one_size_are_apart_if_only_some_are_plated() {
        let hole = |size: f64, is_plated: bool| Hole {
            size,
            is_plated,
            ..Hole::default()
        };
        let facts = Facts {
            holes: vec![
                hole(4.0, true),
                hole(2.0, true),
                hole(4.0, false),
                hole(2.000_01, true),
            ],
            ..Facts::default()
        };
        let groups = drill_groups(&facts, None);
        let counts: Vec<_> = groups.iter().map(|g| (g.holes.len(), g.symbol)).collect();
        assert_eq!(counts, [(2, 0), (1, 1), (1, 2)]);
    }
}
