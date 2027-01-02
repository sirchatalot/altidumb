//! Parts and drawings on sheets. Symbols are made upright first, and then turned like any other part.

use altium_io::Params;

use super::draw::{At, Side, through};
use super::names::{barred, plain, unmarked};
use super::nodes::Node;
use super::settings::MIL;
use crate::library::Outcomes;
use crate::sheet::{pin_id, pin_record};
use crate::symbol::pin::{self, Pin};
use crate::symbol::{Item, ItemKind, NewItem, fields, raw};

/// Dark red and light yellow, as Altium draws parts.
const LINE: i32 = 0x0000_0080;
const BODY: i32 = 0x00B0_FFFF;

/// A place in a symbol, where Y goes up.
pub(super) fn upright(node: &Node) -> At {
    let of = |at| node.number(at).unwrap_or_default() * MIL;
    [of(1), of(2)]
}

/// How a text is written.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Lettering {
    /// In mils.
    pub height: f64,
    pub is_bold: bool,
    pub is_italic: bool,
    pub face: Option<String>,
    /// -1 if the text begins at its place, 0 if that is its middle, and 1 if it ends there.
    pub across: i32,
    /// The same from the bottom to the top.
    pub up: i32,
}

impl Lettering {
    pub fn of(node: &Node) -> Self {
        let effects = node.get("effects");
        let font = effects.and_then(|e| e.get("font"));
        let size = font.and_then(|f| f.get("size")).and_then(|s| s.number(1));
        let justify = effects.map_or(Vec::new(), |e| e.words("justify"));
        let side = |first: &str, last: &str| {
            i32::from(justify.contains(&last)) - i32::from(justify.contains(&first))
        };
        let face = font.and_then(|f| f.get("face")).map(|f| plain(f.text(1)));
        Self {
            height: size.unwrap_or(1.27) * MIL,
            is_bold: font.is_some_and(|f| f.has("bold")),
            is_italic: font.is_some_and(|f| f.has("italic")),
            face: face.filter(|f| !f.is_empty() && f != "KiCad Font"),
            across: side("left", "right"),
            up: side("bottom", "top"),
        }
    }

    /// Altium's number for where the anchor is: rows of three, from the bottom left.
    pub fn anchor(&self) -> i32 {
        (self.up + 1) * 3 + self.across + 1
    }

    /// The font as a table like that of a sheet, with one entry.
    pub fn font(&self) -> Params {
        // Letters of this font are as high and about as wide as KiCad's at this size.
        let size = (self.height * 0.16).round().clamp(1.0, 500.0);
        let mut p = Params::parse(format!("|FontIdCount=1|Size1={size}\0").as_bytes());
        for (key, on) in [("Bold1", self.is_bold), ("Italic1", self.is_italic)] {
            if on {
                p.set(key, "T");
            }
        }
        p.set("FontName1", self.face.as_deref().unwrap_or("Arial"));
        p
    }
}

/// The color that a line or area has of its own.
fn color(node: Option<&Node>) -> Option<i32> {
    let node = node?.get("color")?;
    let part = |at| node.number(at).unwrap_or(0.0).clamp(0.0, 255.0) as i32;
    (node.number(4).unwrap_or(0.0) > 0.0).then(|| part(1) | part(2) << 8 | part(3) << 16)
}

fn new(kind: ItemKind, points: Vec<At>, part: i32) -> Outcomes<Item> {
    let new = NewItem {
        kind,
        points,
        motions: Vec::new(),
        fields: Vec::new(),
    };
    new.shape(part)
}

/// An arc as Altium's: always counterclockwise.
fn arc(side: Side, part: i32) -> Outcomes<Item> {
    let side = if side.sweep < 0.0 {
        side.turned()
    } else {
        side
    };
    match side.center() {
        Some(center) => new(
            ItemKind::Arc,
            vec![center, side.from, side.from, side.to],
            part,
        ),
        None => new(ItemKind::Line, vec![side.from, side.to], part),
    }
}

/// A line, area or curve. `place` says where a point of the file is.
pub(super) fn shape(node: &Node, place: &dyn Fn(&Node) -> At, part: i32) -> Outcomes<Vec<Item>> {
    let at = |key: &str| node.get(key).map(place).unwrap_or_default();
    let stroke = node.get("stroke");
    let width = stroke.and_then(|s| s.value("width")).unwrap_or(0.0);
    let fill = node.get("fill");
    let how = fill
        .and_then(|f| f.get("type"))
        .map_or("none", |t| t.text(1));
    let line = color(stroke).unwrap_or(LINE);
    let area = match how {
        "outline" => Some(line),
        "background" => Some(BODY),
        "color" => color(fill),
        _ => None,
    };
    let points = || -> Vec<At> {
        let own = node.get("pts").map_or(&[][..], |p| p.items());
        own.iter().skip(1).map(place).collect()
    };
    let mut items = match node.name() {
        "rectangle" => vec![new(
            ItemKind::Rectangle,
            vec![at("start"), at("end")],
            part,
        )?],
        "circle" => {
            let radius = node.value("radius").unwrap_or(0.0) * MIL;
            let [x, y] = at("center");
            let edge = [x + radius, y];
            let item = match area {
                Some(_) => new(ItemKind::Ellipse, vec![[x, y], edge, [x, y + radius]], part),
                None => new(ItemKind::FullCircle, vec![[x, y], edge], part),
            };
            vec![item?]
        }
        "arc" => vec![arc(through(at("start"), at("mid"), at("end")), part)?],
        "bezier" => {
            let points = points();
            match points.len() {
                4 => vec![new(ItemKind::Bezier, points, part)?],
                _ => Vec::new(),
            }
        }
        "polyline" => {
            let mut points = points();
            match area {
                Some(_) if (3..=50).contains(&points.len()) => {
                    if points.len() > 3 && points.first() == points.last() {
                        points.pop();
                    }
                    vec![new(ItemKind::Polygon, points, part)?]
                }
                // Long ones are cut, and go on where the last one ended.
                _ => (0..points.len().saturating_sub(1))
                    .step_by(49)
                    .map(|from| {
                        let own = points[from..].iter().take(50).copied().collect();
                        new(ItemKind::Line, own, part)
                    })
                    .collect::<Outcomes<_>>()?,
            }
        }
        _ => Vec::new(),
    };
    let style = stroke.and_then(|s| s.get("type")).map_or("", |t| t.text(1));
    let style = match style {
        "dash" => 1,
        "dot" => 2,
        "dash_dot" | "dash_dot_dot" => 3,
        _ => 0,
    };
    for item in &mut items {
        item.change(|p| {
            fields::set_int(p, "Color", line);
            fields::set_int(p, "LineWidth", if width > 0.5 { 2 } else { 1 });
            fields::set_int(p, "LineStyle", style);
            fields::set_flag(p, "IsSolid", area.is_some());
            fields::set_int(p, "AreaColor", area.unwrap_or(0));
        });
    }
    Ok(items)
}

/// Altium's number for a pin of a supply.
pub(super) const SUPPLY: u8 = 7;

/// Altium's number for what a pin does.
fn electrical(kind: &str) -> u8 {
    match kind {
        "input" => 0,
        "bidirectional" => 1,
        "output" => 2,
        "open_collector" => 3,
        "tri_state" => 5,
        "open_emitter" => 6,
        "power_in" | "power_out" => SUPPLY,
        _ => 4,
    }
}

/// Altium's numbers for what is drawn at a pin: inner edge, outer edge, inside and outside.
fn marks(style: &str) -> [u8; 4] {
    const DOT: u8 = 1;
    const CLOCK: u8 = 3;
    const LOW_INPUT: u8 = 4;
    const LOW_OUTPUT: u8 = 17;
    match style {
        "inverted" => [0, DOT, 0, 0],
        "clock" => [CLOCK, 0, 0, 0],
        "inverted_clock" | "edge_clock_high" => [CLOCK, DOT, 0, 0],
        "input_low" => [0, LOW_INPUT, 0, 0],
        "clock_low" => [CLOCK, LOW_INPUT, 0, 0],
        "output_low" => [0, LOW_OUTPUT, 0, 0],
        _ => [0; 4],
    }
}

pub(super) fn is_hidden(node: &Node) -> bool {
    let effects = node.get("effects");
    node.has("hide") || effects.is_some_and(|e| e.has("hide"))
}

/// A pin as KiCad has it.
pub(super) struct OwnPin {
    /// Where it connects.
    pub at: At,
    /// Quarter turns counterclockwise, from there to the part.
    pub inward: i32,
    pub length: f64,
    pub name: String,
    pub number: String,
    pub kind: u8,
    pub marks: [u8; 4],
    pub is_hidden: bool,
}

impl OwnPin {
    pub fn read(node: &Node) -> Self {
        let at = node.get("at");
        let turn = at.and_then(|a| a.number(3)).unwrap_or(0.0);
        let text = |key: &str| node.get(key).map_or("", |n| n.text(1));
        Self {
            at: at.map(upright).unwrap_or_default(),
            inward: ((turn / 90.0).round() as i32).rem_euclid(4),
            length: node.value("length").unwrap_or(0.0) * MIL,
            // A single ~ stands for no name.
            name: Some(text("name"))
                .filter(|n| *n != "~")
                .map_or(String::new(), barred),
            number: plain(text("number")),
            kind: electrical(node.text(1)),
            marks: marks(node.text(2)),
            is_hidden: node.has("hide"),
        }
    }

    /// Its records. Altium's place of a pin is the end at the part.
    fn records(&self, part: i32, shows: [bool; 2], owner: usize) -> Option<[Item; 2]> {
        let [dx, dy] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]][self.inward as usize];
        let end = [self.at[0] + dx * self.length, self.at[1] + dy * self.length];
        let split = |v: f64| {
            let (units, rest) = pin::split(raw(v));
            (units.clamp(i16::MIN.into(), i16::MAX.into()) as i16, rest)
        };
        let ((x, fx), (y, fy), (length, rest)) = (split(end[0]), split(end[1]), split(self.length));
        let mut own = Pin::new(part as i16);
        (own.x, own.y, own.length) = (x, y, length);
        own.electrical = self.kind;
        own.symbols = self.marks;
        own.name = self.name.clone().into_bytes();
        own.designator = self.number.clone().into_bytes();
        own.set_orientation((self.inward + 2) as u8);
        own.show_name(shows[0]);
        own.show_designator(shows[1]);
        own.set_hidden(self.is_hidden);
        let item = Item::pin_record(&own, [fx, fy, rest]);
        let record = pin_record(&item, &Params::parse(b"\0"))?;
        let id = pin_id(&record, owner);
        Some([Item::text(&record), id])
    }
}

/// A symbol of a sheet's own library.
pub(super) struct Symbol<'n> {
    /// The symbol with the drawing. Some take it from another.
    node: &'n Node<'n>,
    pub name: String,
    pub library: String,
    pub is_power: bool,
}

/// What belongs to one unit, and to one of the two ways KiCad can draw a symbol.
fn place_of(node: &Node) -> Option<(i32, i32)> {
    let (rest, style) = node.text(1).rsplit_once('_')?;
    let (_, unit) = rest.rsplit_once('_')?;
    Some((unit.parse().ok()?, style.parse().ok()?))
}

impl<'n> Symbol<'n> {
    pub fn find(library: &'n Node<'n>, name: &str) -> Option<Self> {
        let of = |name: &str| library.all("symbol").find(|s| s.text(1) == name);
        let own = of(name)?;
        let base = own.get("extends").map(|e| e.text(1));
        let (from, short) = name.split_once(':').unwrap_or(("", name));
        let base = base.and_then(|base| of(base).or_else(|| of(&format!("{from}:{base}"))));
        Some(Self {
            node: base.unwrap_or(own),
            name: plain(short),
            library: plain(from),
            is_power: own.get("power").is_some(),
        })
    }

    pub fn property(&self, key: &str) -> &str {
        let own = self.node.all("property").find(|p| p.text(1) == key);
        own.map_or("", |p| p.text(2))
    }

    pub fn units(&self) -> i32 {
        let all = self.node.all("symbol").filter_map(place_of);
        all.map(|(unit, _)| unit).max().unwrap_or(1).clamp(1, 1000)
    }

    /// The drawings and pins of a unit, with those that all units have.
    fn members(&self, unit: i32, style: i32) -> impl Iterator<Item = &'n Node<'n>> {
        let own = self.node.items().iter().filter(move |s| {
            let place = (s.name() == "symbol").then(|| place_of(s)).flatten();
            place.is_some_and(|(u, s)| (u == 0 || u == unit) && (s == 0 || s == style))
        });
        own.flat_map(|s| s.items().iter())
    }

    pub fn pins(&self, unit: i32, style: i32) -> Vec<OwnPin> {
        let pins = self.members(unit, style).filter(|m| m.name() == "pin");
        pins.map(OwnPin::read).collect()
    }

    /// Where the lines of a unit are.
    pub fn drawing(&self, unit: i32, style: i32) -> Vec<At> {
        let mut out = Vec::new();
        for node in self.members(unit, style).filter(|m| m.name() != "pin") {
            out.extend(
                ["start", "mid", "end", "center"]
                    .iter()
                    .filter_map(|k| node.get(k))
                    .map(upright),
            );
            let points = node.get("pts").map_or(&[][..], |p| p.items());
            out.extend(points.iter().skip(1).map(upright));
        }
        out
    }

    /// The records of all units, which follow that of the part. `font` gives a font its number on the sheet.
    pub fn records(
        &self,
        style: i32,
        font: &mut dyn FnMut(&Lettering) -> i32,
    ) -> Outcomes<Vec<Item>> {
        let hides = |key: &str| self.node.get(key).is_some_and(|n| n.has("hide"));
        let shows = [!hides("pin_names"), !hides("pin_numbers")];
        let mut shapes = Vec::new();
        let mut pins = Vec::new();
        for unit in 1..=self.units() {
            for node in self.members(unit, style) {
                match node.name() {
                    "pin" => pins.push((unit, OwnPin::read(node))),
                    "text" => shapes.push(written(node, &upright, unit, font)?),
                    _ => shapes.extend(shape(node, &upright, unit)?),
                }
            }
        }
        // What is filled goes behind the rest, as in KiCad.
        let is_filled = |item: &Item| item.params().is_some_and(|p| fields::flag(&p, "IsSolid"));
        shapes.sort_by_key(|item| !is_filled(item));
        for item in &mut shapes {
            item.change(|p| p.set("OwnerIndex", "0"));
        }
        for (unit, pin) in pins {
            let owner = shapes.len() + 1;
            shapes.extend(pin.records(unit, shows, owner).into_iter().flatten());
        }
        Ok(shapes)
    }
}

/// A text that stands by itself.
pub(super) fn written(
    node: &Node,
    place: &dyn Fn(&Node) -> At,
    part: i32,
    font: &mut dyn FnMut(&Lettering) -> i32,
) -> Outcomes<Item> {
    let at = node.get("at");
    let mut item = new(
        ItemKind::Text,
        vec![at.map(place).unwrap_or_default()],
        part,
    )?;
    let letters = Lettering::of(node);
    let turn = at.and_then(|a| a.number(3)).unwrap_or(0.0);
    // Symbols have tenths of a degree here.
    let turn = if turn.abs() > 360.0 {
        turn / 10.0
    } else {
        turn
    };
    let id = font(&letters);
    item.change(|p| {
        fields::set_int(
            p,
            "Color",
            color(node.get("effects").and_then(|e| e.get("font"))).unwrap_or(0x0080_0000),
        );
        fields::set_int(p, "FontID", id);
        fields::set_int(
            p,
            "Orientation",
            i32::from((turn / 90.0).round() as i32 % 2 != 0),
        );
        fields::set_int(p, "Justification", letters.anchor());
        fields::set(p, "Text", &plain(&unmarked(node.text(1))));
    });
    Ok(item)
}
