//! Tables of drills, layers and parts.

use std::collections::BTreeMap;

use altium_io::xml::Element;
use scene::Color;

use super::canvas::{Align, Canvas, Filling, Lettering, Placement, Stroke};
use super::draw::Drawer;
use super::facts::{Facts, Hole, StackRow, TransmissionLine};
use super::styles::{BLACK, filling};
use super::values::{At, color, flag, number, point, rectangle, text, whole};

/// Space on both sides of what is in a cell.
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
    /// Space on both sides of what is in a cell, and above and below it.
    pad: At,
}

/// Table cells of many kinds need no more than this around them.
const USUAL: At = [PAD, 0.0];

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
                Cell::Symbol(_, size) => *size + 2.0 * PAD,
            });
            widest.fold(self.letters.width(&column.title), f64::max)
                + 2.0 * self.pad[0]
                + self.line.width
        };
        self.columns.iter().enumerate().map(width).collect()
    }

    /// The lines of all cells, with the titles first, and how high each row is.
    fn laid_out(&self, widths: &[f64]) -> (Vec<Vec<Filled>>, Vec<f64>) {
        let titles = self
            .columns
            .iter()
            .map(|c| Cell::Text(c.title.clone()))
            .collect();
        let rows: Vec<Vec<Filled>> = std::iter::once(&titles)
            .chain(&self.rows)
            .map(|row| {
                let cells = row.iter().zip(widths);
                let cells = cells.map(|(cell, width)| match cell {
                    Cell::Text(text) => {
                        (self.letters.wrapped(text, width - 2.0 * self.pad[0]), None)
                    }
                    Cell::Symbol(symbol, size) => (Vec::new(), Some((*symbol, *size))),
                });
                cells.collect()
            })
            .collect();
        let step = self.letters.line();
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
            (lines as f64 * step + 2.0 * self.pad[1]).max(symbol) + self.line.width
        };
        let heights: Vec<f64> = rows.iter().map(height).collect();
        (rows, heights)
    }

    /// Leaves only the rows of one page, where no page may be higher than a limit.
    fn keep_page(&mut self, page: usize, most: f64) {
        let (_, heights) = self.laid_out(&self.widths());
        let title = heights[0] + self.line.width;
        let (mut number, mut used) = (0, title);
        let mut pages = Vec::new();
        for height in &heights[1..] {
            if used + height > most && used > title {
                number += 1;
                used = title;
            }
            used += height;
            pages.push(number);
        }
        let mut pages = pages.into_iter();
        self.rows.retain(|_| pages.next() == Some(page));
    }

    /// Draws the table with its lower left corner at a point, and returns its bounds and the height of the middle of
    /// each row.
    fn draw(&self, canvas: &mut Canvas, at: At) -> ([f64; 4], Vec<f64>) {
        canvas.place = Placement::NONE;
        let widths = self.widths();
        let wide: f64 = widths.iter().sum();
        let (rows, heights) = self.laid_out(&widths);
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
                let space = [x + self.pad[0], low, x + width - self.pad[0], y];
                if let Some((symbol, size)) = symbol {
                    // At the left, with a space of its own around it.
                    let middle = [x + 2.0 * PAD + size / 2.0, f64::midpoint(low, y)];
                    let thin = Stroke {
                        width: 0.4,
                        ..self.line.clone()
                    };
                    drill_symbol(canvas, *symbol, middle, *size, &thin);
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

/// What holes of one group have in common: their size in tenths of a mil, and the values of the chosen columns.
type GroupKey = (i64, Vec<String>);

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
    // The symbols were given out in the order in which the file has the holes.
    let mut groups: Vec<(GroupKey, Vec<&Hole>)> = Vec::new();
    let mut places: BTreeMap<GroupKey, usize> = BTreeMap::new();
    for hole in &facts.holes {
        let keys = by.iter().map(|column| match column {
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
        // What is the same size in another unit isn't another size.
        let size = (hole.size / 96.0 * 10_000.0).round() as i64;
        let key = (size, keys.collect());
        let place = *places.entry(key.clone()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[place].1.push(hole);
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
    let groups = groups.into_iter().enumerate();
    let groups = groups.map(|(i, (key, holes))| {
        let known = assigned.get(&(i as i64)).copied();
        let (symbol, size) = known.unwrap_or_else(|| (free.next().unwrap_or(0), 8.0));
        let group = DrillGroup {
            holes,
            symbol,
            size: size.clamp(2.0, 100.0),
        };
        (key, group)
    });
    let mut groups: Vec<_> = groups.collect();
    groups.sort_by(|(a, _), (b, _)| a.cmp(b));
    groups.into_iter().map(|(_, group)| group).collect()
}

/// The corners of a symbol with a size of 2. `None` is a circle. Their numbers and sizes are those in PDF files that
/// Altium made. Only 8 was in none of them: it is what is missing between its neighbors.
fn corners(symbol: i64) -> Option<Vec<At>> {
    let star = |count: usize, inner: f64| {
        let corner = |i: usize| {
            let far = if i % 2 == 0 { 1.0 } else { inner };
            let (sin, cos) = (std::f64::consts::PI * i as f64 / count as f64).sin_cos();
            [far * sin, far * cos]
        };
        (0..2 * count).map(corner).collect::<Vec<_>>()
    };
    // The same four times around the middle.
    let turned = |part: &[At]| {
        let mut all = part.to_vec();
        for _ in 0..3 {
            let last = all[all.len() - part.len()..].to_vec();
            all.extend(last.into_iter().map(|[x, y]| [y, -x]));
        }
        all
    };
    let side = 0.75f64.sqrt();
    Some(match symbol {
        0 => turned(&[[1.0, 1.0]]),
        2 => turned(&[[0.0, 1.0]]),
        3 => turned(&[[0.0, 0.5], [0.5, 1.0], [1.0, 1.0]]),
        4 => turned(&[[-0.5, 1.0], [0.5, 1.0], [0.5, 0.5]]),
        5 => turned(&[[0.0, 0.5], [1.0, 1.0]]),
        6 => star(5, 0.5),
        7 => vec![
            [0.0, 1.0],
            [0.5, 0.5],
            [1.0, 0.5],
            [0.5, 0.0],
            [1.0, -0.5],
            [0.5, -0.5],
            [0.0, -1.0],
            [-0.5, -0.5],
            [-1.0, -0.5],
            [-0.5, 0.0],
            [-1.0, 0.5],
            [-0.5, 0.5],
        ],
        8 => vec![[0.0, 1.0], [side, -0.5], [-side, -0.5]],
        9 => vec![[0.0, -1.0], [-side, 0.5], [side, 0.5]],
        _ => return None,
    })
}

/// Draws the symbol for the drills of one size.
pub fn drill_symbol(canvas: &mut Canvas, symbol: i64, [x, y]: At, size: f64, stroke: &Stroke) {
    let place = |r: f64| {
        let scaled = Placement::scaled(r, r);
        scaled.then(Placement::moved([x, y]))
    };
    let ring = |shape: i64, r: f64| match corners(shape) {
        Some(corners) => corners.into_iter().map(|p| place(r).apply(p)).collect(),
        None => super::facts::arc([x, y], r, 0.0, 360.0),
    };
    let r = size / 2.0;
    match symbol {
        0..=9 => canvas.ring(&ring(symbol, r), stroke),
        // The same twice, one in the other.
        10..=19 => {
            canvas.ring(&ring(symbol - 10, r), stroke);
            canvas.ring(&ring(symbol - 10, r / 2.0), stroke);
        }
        // A circle with a cross, which for 22 has two dark quarters. The others are in no file that is known.
        20..=27 => {
            let inner = 0.75 * r;
            for from in [0.0, 180.0].into_iter().filter(|_| symbol == 22) {
                let mut part = super::facts::arc([x, y], inner, from, from + 90.0);
                part.push([x, y]);
                canvas.area(&[part], Filling::Solid(stroke.color));
            }
            canvas.ring(&super::facts::arc([x, y], inner, 0.0, 360.0), stroke);
            canvas.line(&[[x - r, y], [x + r, y]], stroke);
            canvas.line(&[[x, y - r], [x, y + r]], stroke);
        }
        _ => {
            let letter = (symbol - 28).rem_euclid(26) as u8;
            let letters = Lettering {
                family: "Times New Roman".to_owned(),
                size: 12.0,
                bold: false,
                italic: false,
                underlined: false,
                color: stroke.color,
            };
            let letter = char::from(b'A' + letter).to_string();
            canvas.letters(&letter, &letters, [x, y - 4.0], 0.0, Align::Middle);
        }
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
            pad: USUAL,
        };
        let (area, _) = table.draw(
            &mut self.canvas,
            point(item, "Location").unwrap_or_default(),
        );
        self.title(item, area, &[]);
    }

    /// The tracks whose impedance matters, as the layer stack of the board has them.
    pub fn transmission_lines(&mut self, item: &Element<'static>) {
        let shared = self.shared;
        let format = shared.units.of(item);
        let styles = &shared.styles;
        let letters = styles.letters(
            item,
            "RowsFontStyle",
            "RowsUseDocumentFont",
            "RowsTextColor",
        );
        let columns = item.at("Columns").into_iter().flat_map(Element::children);
        let mut columns: Vec<_> = columns.filter(|c| flag(c, "Visible")).collect();
        columns.sort_by_key(|c| whole(c, "Order"));
        let length = |v: Option<f64>| {
            v.filter(|v| *v > 0.0)
                .map_or(String::new(), |v| format.length(v))
        };
        let impedance = |v: &str| {
            let short = |v: f64| {
                let text = format!("{v:.2}");
                text.trim_end_matches('0').trim_end_matches('.').to_owned()
            };
            v.parse().map_or(v.to_owned(), short)
        };
        // None chosen means all.
        let chosen: Vec<String> = item
            .at("VisibleLines")
            .into_iter()
            .flat_map(Element::children)
            .map(Element::text)
            .collect();
        let lines = shared.facts.lines.iter();
        let lines = lines.filter(|l| chosen.is_empty() || chosen.contains(&l.id));
        let row = |line: &TransmissionLine| -> Vec<Cell> {
            let cell = |c: &&Element| match whole(c, "Type") {
                Some(0) => line.id.clone(),
                Some(1) => line.kind.clone(),
                Some(2) => impedance(&line.target),
                Some(3) => impedance(&line.calculated),
                Some(4) => line.layer.clone(),
                Some(5) => length(line.widths[0]),
                Some(6) => length(line.widths[1]),
                Some(7) => length(line.gap),
                Some(8) => line.references.join(", "),
                Some(9) => line.stack.clone(),
                Some(10) => length(line.clearance),
                Some(11) => line.tolerance.clone(),
                _ => String::new(),
            };
            columns.iter().map(cell).map(Cell::Text).collect()
        };
        let table = Table {
            rows: lines.map(row).collect(),
            columns: columns
                .iter()
                .map(|c| Column {
                    title: text(c, "Caption"),
                    width: number(c, "Width").unwrap_or(0.0),
                    align: Align::of(&text(c, "Align")),
                })
                .collect(),
            letters: &letters,
            line: styles.line(item, "LineStyle"),
            stripes: stripes(item, "EvenRowColor", "OddRowColor"),
            pad: [2.0, 1.65],
        };
        let at = point(item, "Location").unwrap_or_default();
        let (area, _) = table.draw(&mut self.canvas, at);
        self.title(item, area, &[]);
    }

    /// A table with texts that somebody wrote into it.
    pub fn free_table(&mut self, item: &Element<'static>) {
        let Some([x, y, wide, high]) = rectangle(item, "Rect") else {
            return;
        };
        let styles = &self.shared.styles;
        let rows = item.at("Rows").into_iter().flat_map(Element::children);
        let rows: Vec<Vec<&Element<'static>>> = rows.map(|r| r.children().collect()).collect();
        let Some(first) = rows.first() else { return };
        // The widths in the first row are right. Cells that others cover can have any.
        let width = |c: &&Element| number(c, "ColumnWidth").unwrap_or(0.0).max(1.0);
        let widths: Vec<f64> = first.iter().map(width).collect();
        let fits = wide / widths.iter().sum::<f64>();
        let lefts = widths.iter().scan(x, |left, w| {
            *left += w * fits;
            Some(*left)
        });
        let lefts: Vec<f64> = std::iter::once(x).chain(lefts).collect();
        let (across, down) = (widths.len(), rows.len());
        let mut covered = vec![false; across * down];
        struct Box<'a> {
            cell: &'a Element<'static>,
            place: [usize; 4],
            lines: Vec<String>,
            letters: Lettering,
            pad: At,
        }
        let mut boxes = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate().take(across) {
                if covered[r * across + c] {
                    continue;
                }
                let span = |n: &str, most: usize| {
                    let span = whole(cell, n).unwrap_or(1).max(1) as usize;
                    span.min(most)
                };
                let (w, h) = (span("ColumnSpan", across - c), span("RowSpan", down - r));
                for place in (r..r + h).flat_map(|r| (c..c + w).map(move |c| r * across + c)) {
                    covered[place] = true;
                }
                let letters = styles.letters(cell, "TextFontId", "", "TextColor");
                let pad = ["CellPaddingHorizontal", "CellPaddingVertical"]
                    .map(|n| number(cell, n).unwrap_or(3.0));
                let free = lefts[c + w] - lefts[c] - 2.0 * pad[0];
                let words = text(cell, "Text");
                let lines = words.lines().map(|l| self.resolved(l));
                let lines = lines.flat_map(|l| letters.wrapped(&l, free)).collect();
                let place = [c, r, c + w, r + h];
                boxes.push(Box {
                    cell,
                    place,
                    lines,
                    letters,
                    pad,
                });
            }
        }
        // As high as the texts need, and then all a bit more, up to what the file says.
        let mut heights = vec![0.0f64; down];
        for b in &boxes {
            let need = b.lines.len().max(1) as f64 * b.letters.line() + 2.0 * b.pad[1];
            let own = number(b.cell, "RowHeight").unwrap_or(0.0);
            let [_, from, _, to] = b.place;
            let others: f64 = heights[from + 1..to].iter().sum();
            heights[from] = heights[from].max(need.max(own) - others);
        }
        let fits = high / heights.iter().sum::<f64>().max(1.0);
        let tops = heights.iter().scan(y + high, |top, h| {
            *top -= h * fits;
            Some(*top)
        });
        let tops: Vec<f64> = std::iter::once(y + high).chain(tops).collect();
        let inner = styles.line(item, "InnerLineStyleId");
        for b in &boxes {
            let [l, t, r, d] = b.place;
            let space = [lefts[l], tops[d], lefts[r], tops[t]];
            if space[3] - space[1] < 0.1 {
                continue;
            }
            if let Some(back) = color(b.cell, "CellBackgroundColor") {
                self.canvas.rectangle(space, Filling::Solid(back));
            }
            self.canvas.frame(space, &inner);
            let [h, v] = b.pad;
            let space = [space[0] + h, space[1] + v, space[2] - h, space[3] - v];
            let [across, down] = ["HorizontalTextAlignment", "VerticalTextAlignment"]
                .map(|n| Align::of(&text(b.cell, n)));
            self.canvas.lines(&b.lines, &b.letters, space, across, down);
        }
        let space = [x, y, x + wide, y + high];
        self.canvas.frame(space, &styles.line(item, "LineStyleId"));
        self.title(item, space, &[]);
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
                    // Older files don't say it.
                    align: match text(c, "Align").as_str() {
                        "" => Align::Middle,
                        name => Align::of(name),
                    },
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
        let mut table = Table {
            columns,
            rows: rows.collect(),
            letters: &letters,
            line: shared.styles.line(item, "LineStyleId"),
            stripes: stripes(item, "EvenRowColor", "NonEvenRowColor"),
            pad: USUAL,
        };
        let mut at = point(item, "Location").unwrap_or_default();
        // The top stays where it is when the board gets other parts.
        if let Some(high) = number(item, "Size/Height").filter(|h| *h > 0.0) {
            at[1] += high;
        }
        if flag(item, "LimitPageHeight") {
            let most = number(item, "MaxPageHeight").unwrap_or(240.0) * 96.0 / 25.4;
            let page = whole(item, "CurrentPage").unwrap_or(1).max(1) as usize - 1;
            table.keep_page(page, most);
        }
        if number(item, "Size/Height").is_some_and(|h| h > 0.0) {
            let (_, heights) = table.laid_out(&table.widths());
            at[1] -= heights.iter().sum::<f64>() + table.line.width;
        }
        let (area, _) = table.draw(&mut self.canvas, at);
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
        let step = letters.line() + 4.0;
        let left = at[0] + wide + value("RelationWidth", 45.0);
        let foot = at[1]
            + if flag(item, "IsShowFooter") {
                step
            } else {
                0.0
            };
        let has_titles = text(item, "IsShowHeader") != "false";
        // Layers in the picture are all as high, unless their real thickness is wanted.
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
        // A core comes with its copper, so there is nothing in between if all is as it really is.
        let is_core = |l: &StackRow| l.goal == "Dielectric" && l.dielectric == 1;
        let gaps = layers.windows(2).map(|pair| {
            if is_true && pair.iter().any(is_core) {
                0.0
            } else {
                between
            }
        });
        let gaps: Vec<f64> = gaps.chain([0.0]).collect();
        // How far the middle of each row is below that of the first. If layers are as high as they are, each row is next
        // to its own, or as soon below the last one as it can be.
        let mut downs = Vec::new();
        let mut y = 0.0;
        for (height, gap) in heights.iter().zip(&gaps) {
            let down = y + height / 2.0 - heights[0] / 2.0;
            y += height + gap;
            let last: Option<f64> = downs.last().copied();
            let least = last.map_or(0.0, |last| last + step);
            downs.push(if is_true { least.max(down) } else { least });
        }
        let high = downs.last().map_or(0.0, |last| last + step);
        let top = foot + high + if has_titles { step } else { 0.0 };
        let first = top - step * if has_titles { 1.5 } else { 0.5 };
        let mut x = left + 4.0;
        for (i, name) in titles.iter().enumerate() {
            let cells = rows.iter().map(|(cells, style)| style.width(&cells[i]));
            let widest = cells.fold(letters.width(name), f64::max);
            let down = 0.36 * letters.size;
            if has_titles {
                let on = [x, top - step / 2.0 - down];
                self.canvas.letters(name, &letters, on, 0.0, Align::Start);
            }
            for (row, (cells, style)) in rows.iter().enumerate() {
                let y = first - downs[row] - down;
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

        let tall = heights.iter().chain(&gaps).sum::<f64>();
        let mut y = match heights.first() {
            Some(high) if is_true => first + high / 2.0,
            _ => f64::midpoint(foot, top) + tall / 2.0,
        };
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
            let ends = [[space[2], y - height / 2.0], [left, first - downs[i]]];
            self.canvas.line(&ends, &edge);
            spaces.push(space);
            y -= height + gaps[i];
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
        /// How wide a hole is with its pads, how wide those are, how thick its walls are, and how far the next one is.
        const WIDE: f64 = 17.5;
        const PAD: f64 = 3.75;
        const WALL: f64 = 1.88;
        const NEXT: f64 = 24.0;
        let facts = &self.shared.facts;
        for (i, pair) in facts.pairs.iter().enumerate() {
            let ends = pair.map(|id| facts.stack.iter().position(|l| l.id == id));
            let [Some(first), Some(last)] = ends.map(|e| e.and_then(|e| layers.get(e))) else {
                continue;
            };
            let left = first[0] + 16.0 + NEXT * i as f64;
            if left + WIDE > first[2] {
                break;
            }
            let (low, high) = (last[1], first[3]);
            let bore = [left + PAD, low, left + WIDE - PAD, high];
            let pads = [first, last].map(|l| [left, l[1], left + WIDE, l[3]]);
            let walls = [
                [bore[0] - WALL, low, bore[0], high],
                [bore[2], low, bore[2] + WALL, high],
            ];
            let copper = pattern(
                self.shared.stack.as_ref(),
                &facts.stack[ends[0].unwrap_or(0)],
            );
            for part in walls.into_iter().chain(pads) {
                if let Some((filling, back)) = copper {
                    if let Some(back) = back {
                        self.canvas.rectangle(part, Filling::Solid(back));
                    }
                    self.canvas.rectangle(part, filling);
                }
                self.canvas.frame(part, edge);
            }
            self.canvas.rectangle(bore, Filling::Solid([255; 4]));
            self.canvas.frame(bore, edge);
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
pub fn pattern(logic: Option<&Element>, layer: &StackRow) -> Option<(Filling, Option<Color>)> {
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
        // Symbols go by what comes first in the file, and rows by size.
        assert_eq!(counts, [(2, 1), (1, 2), (1, 0)]);
    }
}
