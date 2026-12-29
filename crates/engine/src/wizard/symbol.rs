//! Symbols from a list of pins. Lengths are in mils, as on sheets.

use serde::{Deserialize, Serialize};

use super::{Design, place};
use crate::edit::{Edit, FieldValue};
use crate::symbol::{ItemKind, Motion};

/// Where the pins go, by Altium's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    /// Down the left side and up the right one.
    #[default]
    DualInLine,
    /// Around all four, counterclockwise from the top left.
    QuadSide,
    /// One on the left, the next on the right, and so on.
    ConnectorZigZag,
    /// Down the left side, and then down the right one.
    Connector,
    SingleInLine,
    /// Each pin says where it is.
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    #[default]
    Left,
    Bottom,
    Right,
    Top,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WizardPin {
    pub designator: String,
    /// The names of its functions, with slashes between them.
    pub name: String,
    /// The number that Altium has for its electrical type.
    pub electrical: i32,
    pub description: String,
    /// Pins on a side that are in different groups have a space between them.
    pub group: String,
    /// Only for `Manual`.
    pub side: Side,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolPlan {
    pub name: String,
    pub description: String,
    /// Such as `U?`.
    pub designator: String,
    pub layout: Layout,
    pub pins: Vec<WizardPin>,
}

const PITCH: f64 = 100.0;
const PIN: f64 = 200.0;
/// How wide a letter of a pin's name is, more or less.
const LETTER: f64 = 55.0;

/// The side of each pin, by the layout.
pub fn sides(layout: Layout, pins: &[WizardPin]) -> Vec<Side> {
    let count = pins.len();
    let half = count.div_ceil(2);
    let quarter = count.div_ceil(4).max(1);
    let side = |(i, pin): (usize, &WizardPin)| match layout {
        Layout::DualInLine | Layout::Connector if i < half => Side::Left,
        Layout::DualInLine | Layout::Connector => Side::Right,
        Layout::QuadSide => match i / quarter {
            0 => Side::Left,
            1 => Side::Bottom,
            2 => Side::Right,
            _ => Side::Top,
        },
        Layout::ConnectorZigZag if i % 2 == 1 => Side::Right,
        Layout::ConnectorZigZag | Layout::SingleInLine => Side::Left,
        Layout::Manual => pin.side,
    };
    pins.iter().enumerate().map(side).collect()
}

/// Steps from the first pin of a side to each, with a free one between groups.
fn steps(pins: &[&WizardPin]) -> Vec<f64> {
    let mut at = 0.0;
    let mut before: Option<&str> = None;
    let mut all = Vec::new();
    for pin in pins {
        if let Some(before) = before {
            at += if before == pin.group {
                PITCH
            } else {
                2.0 * PITCH
            };
        }
        all.push(at);
        before = Some(&pin.group);
    }
    all
}

fn up_to(value: f64, step: f64) -> f64 {
    (value / step - 1e-6).ceil() * step
}

/// How many letters a name shows. Backslashes only draw a line over the one before.
fn letters(name: &str) -> f64 {
    name.chars().filter(|c| *c != '\\').count() as f64
}

impl SymbolPlan {
    pub fn design(&self) -> Result<Design, String> {
        if self.pins.is_empty() {
            return Err("There are no pins".to_owned());
        }
        if self.pins.len() > 3000 {
            return Err("There are too many pins".to_owned());
        }
        let sides = sides(self.layout, &self.pins);
        let on = |side: Side| -> Vec<&WizardPin> {
            let own = self.pins.iter().zip(&sides).filter(|(_, s)| **s == side);
            let mut own: Vec<_> = own.map(|(pin, _)| pin).collect();
            // Counterclockwise around the symbol, unless it is a table of a connector.
            let is_around = matches!(self.layout, Layout::DualInLine | Layout::QuadSide);
            if is_around && matches!(side, Side::Right | Side::Top) {
                own.reverse();
            }
            own
        };
        let [left, bottom, right, top] = [Side::Left, Side::Bottom, Side::Right, Side::Top].map(on);
        let longest =
            |pins: &[&WizardPin]| pins.iter().map(|p| letters(&p.name)).fold(0.0, f64::max);
        let length = |pins: &[&WizardPin]| steps(pins).last().copied().unwrap_or(0.0);
        // Names of both sides fit beside each other, and those of the other two don't reach them.
        let room = |a: &[&WizardPin], b: &[&WizardPin]| (longest(a) + longest(b)) * LETTER + 200.0;
        let deep = |pins: &[&WizardPin]| {
            if pins.is_empty() {
                0.0
            } else {
                longest(pins) * LETTER + 50.0
            }
        };
        let wide = length(&top).max(length(&bottom));
        let high = length(&left).max(length(&right));
        let mut width = up_to(room(&left, &right), 100.0).max(400.0);
        let mut above = PITCH;
        let mut below = PITCH;
        if !(top.is_empty() && bottom.is_empty()) {
            width = width.max(up_to(
                wide + deep(&left) + deep(&right) + 2.0 * PITCH,
                100.0,
            ));
            above = above.max(up_to(deep(&top) + 50.0, PITCH));
            below = below.max(up_to(deep(&bottom) + 50.0, PITCH));
        }
        // Even numbers of steps, so that everything lies on the grid.
        let height = high + above + below;
        let mut placed = Vec::new();
        let start = |pins: &[&WizardPin]| ((width - length(pins)) / 2.0 / PITCH).round() * PITCH;
        let mut warnings = Vec::new();
        for (side, pins) in [
            (Side::Left, &left),
            (Side::Bottom, &bottom),
            (Side::Right, &right),
            (Side::Top, &top),
        ] {
            let first = start(pins);
            for (pin, step) in pins.iter().zip(steps(pins)) {
                let (at, quarters) = match side {
                    Side::Left => ([0.0, -above - step], 2),
                    Side::Right => ([width, -above - step], 0),
                    Side::Top => ([first + step, 0.0], 1),
                    Side::Bottom => ([first + step, -height], 3),
                };
                let number = self.pins.iter().position(|p| std::ptr::eq(p, *pin));
                placed.push((number, draw(pin, at, quarters)));
            }
        }
        let mut numbers: Vec<&str> = self.pins.iter().map(|p| p.designator.trim()).collect();
        if numbers.contains(&"") {
            warnings.push("Some pins have no designator".to_owned());
        }
        numbers.retain(|n| !n.is_empty());
        numbers.sort_unstable();
        if let Some(twice) = numbers.windows(2).find(|n| n[0] == n[1]) {
            warnings.push(format!("Several pins are called {}", twice[0]));
        }
        // The first records of a new symbol are itself and its designator.
        let set = |record: u32, key: &str, text: &str| Edit::Set {
            objects: Vec::new(),
            record: Some(record),
            key: key.to_owned(),
            value: FieldValue::Text(text.trim().to_owned()),
        };
        let mut edits = vec![set(0, "ComponentDescription", &self.description)];
        if !self.designator.trim().is_empty() {
            edits.push(set(1, "Text", &self.designator));
        }
        edits.push(place(
            ItemKind::Rectangle,
            vec![[0.0, 0.0], [width, -height]],
            Vec::new(),
        ));
        // Lists of pins go by their order in the file, so that is the order of the table.
        placed.sort_by_key(|(number, _)| *number);
        edits.extend(placed.into_iter().map(|(_, edit)| edit));
        Ok(Design {
            name: self.name.trim().to_owned(),
            description: self.description.trim().to_owned(),
            edits,
            warnings,
        })
    }
}

fn draw(pin: &WizardPin, at: [f64; 2], quarters: u8) -> Edit {
    let fields = vec![
        (
            "Designator",
            FieldValue::Text(pin.designator.trim().to_owned()),
        ),
        ("Name", FieldValue::Text(pin.name.trim().to_owned())),
        ("Electrical", FieldValue::Choice(pin.electrical.clamp(0, 7))),
        (
            "Description",
            FieldValue::Text(pin.description.trim().to_owned()),
        ),
        ("PinLength", FieldValue::Length(PIN)),
    ];
    let mut edit = place(ItemKind::Pin, vec![at], fields);
    if let (Edit::Place { item }, 1..) = (&mut edit, quarters) {
        item.motions.push(Motion::Turn {
            quarters,
            around: at,
        });
    }
    edit
}
