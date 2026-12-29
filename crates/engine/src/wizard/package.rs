//! Footprints of common packages. All lengths are in millimeters, as in datasheets.

use serde::{Deserialize, Serialize};

use super::ipc::{Density, Goals, Land, Range, Rows, Terminal, Tolerances, ball_pad};
use super::{Design, place};
use crate::edit::{Edit, FieldValue};
use crate::layers;
use crate::symbol::ItemKind;

/// Kinds of package, by Altium's names for them where it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Family {
    /// Two terminals: resistors, capacitors, inductors.
    Chip,
    /// Two flat leads bent under a body: tantalum capacitors, SMA diodes.
    Molded,
    Melf,
    /// Two rows of gull-wing leads: SOIC, SSOP, TSSOP, MSOP.
    Sop,
    /// The same with 3, 5, 6 or 8 leads, some of which can be missing.
    Sot23,
    /// Leads on the left and a wide tab on the right.
    Sot223,
    /// Leads on one side, and a large tab under the body on the other.
    Dpak,
    Qfp,
    Qfn,
    /// Two rows without leads.
    Son,
    Bga,
    /// Two rows of holes.
    Dip,
    /// Pin headers.
    Header,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub family: Family,
    pub density: Density,
    /// What the name of a two-terminal part begins with, such as `RESC`.
    pub prefix: String,
    /// From the end of one lead to that of the opposite one. For chips it is their length, for holes the
    /// distance between the rows.
    pub span: Range,
    /// The same in the other direction, for leads on four sides.
    pub span_y: Range,
    /// The body along and across the leads of the first side.
    pub body_x: Range,
    pub body_y: Range,
    pub height: f64,
    pub standoff: f64,
    /// How much of a lead lies on the board.
    pub lead_length: Range,
    /// How wide a lead is, or how thick a ball or a pin.
    pub lead_width: Range,
    /// How wide the tab is, if there is one.
    #[serde(default)]
    pub tab_width: Range,
    /// How long the tab of a DPAK is, with what is under the body, and how much of it sticks out.
    #[serde(default)]
    pub tab_length: Range,
    #[serde(default)]
    pub tab_out: Range,
    pub pitch: f64,
    /// All of them, without a thermal pad.
    pub pins: usize,
    /// How many of them are on the left side, for those with four. Half of what is not on the other two.
    pub pins_left: usize,
    /// Of grids and headers.
    pub rows: usize,
    pub thermal: Option<[f64; 2]>,
    /// Instead of what IPC says.
    pub goals: Option<Goals>,
    pub tolerances: Tolerances,
    pub rounded: bool,
    pub courtyard: bool,
    pub assembly: bool,
    pub model: bool,
    /// Of lines on the overlay.
    pub silkscreen: f64,
}

const COURTYARD: i32 = 71; // Mechanical 15
const ASSEMBLY: i32 = 69; // Mechanical 13
/// Balls have letters for their rows, but not those that look like numbers.
const ROWS: &[u8] = b"ABCDEFGHJKLMNPRTUVWY";

fn mil(mm: f64) -> f64 {
    mm / 0.0254
}

fn mils([x, y]: [f64; 2]) -> [f64; 2] {
    [mil(x), mil(y)]
}

/// A name such as `BA` for the row after `Y`.
fn row_name(row: usize) -> String {
    let letter = |i: usize| ROWS[i % ROWS.len()] as char;
    match row / ROWS.len() {
        0 => letter(row).to_string(),
        n => format!("{}{}", letter(n - 1), letter(row)),
    }
}

pub(super) struct Pad {
    pub name: String,
    pub at: [f64; 2],
    pub size: [f64; 2],
    pub hole: Option<f64>,
    pub round: bool,
}

impl Pad {
    /// How far apart two are, and less than 0 if they overlap.
    pub fn gap(&self, other: &Self) -> f64 {
        let away =
            |i: usize| (self.at[i] - other.at[i]).abs() - (self.size[i] + other.size[i]) / 2.0;
        let (x, y) = (away(0), away(1));
        if x > 0.0 && y > 0.0 {
            x.hypot(y)
        } else {
            x.max(y)
        }
    }
}

/// A length as names have it: hundredths of a millimeter.
fn code(mm: f64) -> String {
    format!("{}", (mm * 100.0).round() as i64)
}

fn tenths(mm: f64) -> String {
    format!("{:02}", (mm * 10.0).round() as i64)
}

impl Package {
    /// One without any sizes.
    pub(super) fn plain() -> Self {
        let none = Range { min: 0.0, max: 0.0 };
        Self {
            family: Family::Sop,
            density: Density::Nominal,
            prefix: String::new(),
            span: none,
            span_y: none,
            body_x: none,
            body_y: none,
            height: 0.0,
            standoff: 0.0,
            lead_length: none,
            lead_width: none,
            tab_width: none,
            tab_length: none,
            tab_out: none,
            pitch: 0.0,
            pins: 0,
            pins_left: 0,
            rows: 0,
            thermal: None,
            goals: None,
            tolerances: Tolerances::default(),
            rounded: false,
            courtyard: false,
            assembly: false,
            model: false,
            silkscreen: 0.0,
        }
    }

    fn terminal(&self) -> Terminal {
        match self.family {
            Family::Chip if self.span.middle() < 1.55 => Terminal::SmallChip,
            Family::Chip => Terminal::Chip,
            Family::Molded => Terminal::Inward,
            Family::Melf => Terminal::Melf,
            Family::Sot223 | Family::Dpak => Terminal::GullWing,
            Family::Sop | Family::Sot23 | Family::Qfp if self.pitch > 0.625 => Terminal::GullWing,
            Family::Sop | Family::Sot23 | Family::Qfp => Terminal::FineGullWing,
            Family::Qfn | Family::Son => Terminal::NoLead,
            Family::Bga | Family::Dip | Family::Header => Terminal::Ball,
        }
    }

    /// What solder needs, by IPC unless something else was chosen.
    pub fn usual_goals(&self) -> Goals {
        let mut goals = Goals::of(self.terminal(), self.density);
        if matches!(self.family, Family::Dip | Family::Header) {
            goals.courtyard = Goals::of(Terminal::GullWing, self.density).courtyard;
        }
        goals
    }

    fn step(&self) -> f64 {
        if self.terminal() == Terminal::SmallChip {
            0.02
        } else {
            0.05
        }
    }

    fn land(&self, span: Range, body: Range) -> Land {
        self.land_of(span, body, self.lead_width)
    }

    /// Leads on the left, and the tab on the right.
    fn dpak(&self) -> Vec<Pad> {
        let goals = self.goals.unwrap_or_else(|| self.usual_goals());
        let step = self.step();
        let land = |width: Range| {
            let rows = Rows {
                span: self.span,
                terminal: self.lead_length,
                width,
                body: None,
            };
            rows.land(&goals, self.tolerances, step)
        };
        let leads = land(self.lead_width);
        // Outside, the tab needs as much solder as a lead. Under the body its pad ends with the metal.
        let mut tab = land(self.tab_width);
        let outer = tab.away + tab.length / 2.0;
        let inner = self.span.middle() / 2.0 - self.tab_length.middle();
        tab.length = ((outer - inner) / step).round() * step;
        tab.away = outer - tab.length / 2.0;
        let pad = |name: usize, x: f64, y: f64, land: Land| Pad {
            name: name.to_string(),
            at: [x, y],
            size: [land.length, land.width],
            hole: None,
            round: false,
        };
        // With an even number, the lead in the middle is cut off. The tab has its number then.
        let is_cut = self.pins.is_multiple_of(2);
        let places = self.pins + usize::from(is_cut);
        let middle = places.div_ceil(2);
        let mut pads: Vec<_> = (1..)
            .zip(self.along(places))
            .filter(|(number, _)| !is_cut || *number != middle)
            .map(|(number, y)| pad(number, -leads.away, y, leads))
            .collect();
        let number = if is_cut { middle } else { places + 1 };
        pads.push(pad(number, tab.away, 0.0, tab));
        pads
    }

    /// How far to the right of the middle between leads and tab the body is.
    fn shift(&self) -> f64 {
        match self.family {
            Family::Dpak => {
                (self.span.middle() - self.body_x.middle()) / 2.0 - self.tab_out.middle()
            }
            _ => 0.0,
        }
    }

    fn land_of(&self, span: Range, body: Range, width: Range) -> Land {
        let goals = self.goals.unwrap_or_else(|| self.usual_goals());
        let has_leads = matches!(
            self.family,
            Family::Sop | Family::Sot23 | Family::Sot223 | Family::Qfp
        );
        let rows = Rows {
            span,
            terminal: self.lead_length,
            width,
            body: has_leads.then_some(body.max),
        };
        rows.land(&goals, self.tolerances, self.step())
    }

    /// Where pads of a side are, from its first one, which is at the top or the left.
    fn along(&self, count: usize) -> impl Iterator<Item = f64> {
        let pitch = self.pitch;
        let first = pitch * (count as f64 - 1.0) / 2.0;
        (0..count).map(move |i| first - pitch * i as f64)
    }

    /// Two rows, numbered down the left and up the right.
    fn two_rows(&self, land: Land) -> Vec<Pad> {
        let half = self.pins.div_ceil(2);
        let pad = |number: usize, x: f64, y: f64| Pad {
            name: number.to_string(),
            at: [x, y],
            size: [land.length, land.width],
            hole: None,
            round: false,
        };
        let places: Vec<f64> = self.along(half).collect();
        // Which places have a lead. With 3 and 5, those in the middle are missing on one side.
        let (left, right): (Vec<usize>, Vec<usize>) = match (self.family, self.pins) {
            (Family::Sot23, 3) => (vec![0, 1], vec![2]),
            (Family::Sot23, 5) => (vec![0, 1, 2], vec![0, 2]),
            _ => ((0..half).collect(), (0..self.pins - half).collect()),
        };
        if (self.family, self.pins) == (Family::Sot23, 3) {
            // Its single lead is between the other two.
            let y = self.pitch;
            return vec![
                pad(1, -land.away, y),
                pad(2, -land.away, -y),
                pad(3, land.away, 0.0),
            ];
        }
        let own = left.iter().enumerate();
        let mut pads: Vec<_> = own
            .map(|(i, p)| pad(i + 1, -land.away, places[*p]))
            .collect();
        let first = left.len() + 1;
        let other = right.iter().rev().enumerate();
        pads.extend(other.map(|(i, p)| pad(first + i, land.away, places[*p])));
        pads
    }

    fn four_rows(&self) -> Vec<Pad> {
        let across = self.land(self.span, self.body_x);
        let up = self.land(self.span_y, self.body_y);
        let side = self.pins_left.clamp(1, (self.pins / 2).max(2) - 1);
        let end = (self.pins / 2).saturating_sub(side).max(1);
        let mut pads: Vec<Pad> = Vec::new();
        let mut add = |at: [f64; 2], size: [f64; 2]| {
            pads.push(Pad {
                name: (pads.len() + 1).to_string(),
                at,
                size,
                hole: None,
                round: false,
            });
        };
        let flat = [across.length, across.width];
        let upright = [up.width, up.length];
        self.along(side).for_each(|y| add([-across.away, y], flat));
        self.along(end).for_each(|x| add([-x, -up.away], upright));
        self.along(side).for_each(|y| add([across.away, -y], flat));
        self.along(end).for_each(|x| add([x, up.away], upright));
        pads
    }

    fn grid(&self) -> Vec<Pad> {
        let rows = self.rows.max(1);
        let columns = self.pins.div_ceil(rows).max(1);
        let is_ball = self.family == Family::Bga;
        let pin = self.lead_width.max;
        let (size, hole) = if is_ball {
            (ball_pad(self.lead_width.middle()), None)
        } else {
            let hole = hole_for(pin);
            (hole + ring(self.density), Some(hole))
        };
        let across: Vec<f64> = self.along(columns).map(|x| -x).collect();
        let mut pads = Vec::new();
        if is_ball {
            for (row, y) in self.along(rows).enumerate() {
                for (column, x) in across.iter().enumerate() {
                    pads.push((format!("{}{}", row_name(row), column + 1), [*x, y]));
                }
            }
        } else {
            // Headers are upright: the first pins side by side, and then the next ones below.
            for (step, y) in self.along(columns).enumerate() {
                for (row, x) in self.along(rows).map(|x| -x).enumerate() {
                    pads.push(((step * rows + row + 1).to_string(), [x, y]));
                }
            }
        }
        pads.truncate(self.pins.max(1));
        let own = pads.into_iter().enumerate();
        own.map(|(i, (name, at))| Pad {
            name,
            at,
            size: [size; 2],
            hole,
            round: is_ball || i > 0,
        })
        .collect()
    }

    fn pads(&self) -> Vec<Pad> {
        match self.family {
            Family::Chip | Family::Molded | Family::Melf => {
                let two = Self {
                    pins: 2,
                    ..self.clone()
                };
                two.two_rows(self.land(self.span, self.body_x))
            }
            Family::Sop | Family::Sot23 | Family::Son => {
                self.two_rows(self.land(self.span, self.body_x))
            }
            Family::Sot223 => {
                let land = self.land(self.span, self.body_x);
                let pad = |(i, y): (usize, f64)| Pad {
                    name: (i + 1).to_string(),
                    at: [-land.away, y],
                    size: [land.length, land.width],
                    hole: None,
                    round: false,
                };
                let mut pads: Vec<Pad> = self.along(self.pins).enumerate().map(pad).collect();
                let tab = self.land_of(self.span, self.body_x, self.tab_width);
                pads.push(Pad {
                    name: (self.pins + 1).to_string(),
                    at: [tab.away, 0.0],
                    size: [tab.length, tab.width],
                    hole: None,
                    round: false,
                });
                pads
            }
            Family::Dpak => self.dpak(),
            Family::Qfp | Family::Qfn => self.four_rows(),
            Family::Bga | Family::Header => self.grid(),
            Family::Dip => {
                let hole = hole_for(self.lead_width.max);
                let size = hole + ring(self.density);
                let land = Land {
                    away: self.span.middle() / 2.0,
                    length: size,
                    width: size,
                };
                let mut pads = self.two_rows(land);
                for (i, pad) in pads.iter_mut().enumerate() {
                    (pad.hole, pad.round) = (Some(hole), i > 0);
                }
                pads
            }
        }
    }

    /// The name that IPC-7351 gives it.
    pub fn name(&self) -> String {
        let letter = self.density.letter();
        let [x, y] = [self.span.middle(), self.span_y.middle()];
        let [bx, by] = [self.body_x.middle(), self.body_y.middle()];
        let height = code(self.height);
        let has_tab = matches!(self.family, Family::Sot223 | Family::Dpak);
        let has_more = self.thermal.is_some() || has_tab;
        let pins = self.pins + usize::from(has_more);
        let pitch = code(self.pitch);
        match self.family {
            Family::Chip | Family::Molded | Family::Melf => {
                let size = format!("{}{}", tenths(x), tenths(by));
                format!("{}{size}X{height}{letter}", self.prefix)
            }
            Family::Sop => {
                let kind = if (self.pitch - 1.27).abs() < 0.01 {
                    "SOIC"
                } else {
                    "SOP"
                };
                format!("{kind}{pitch}P{}X{height}-{pins}{letter}", code(x))
            }
            Family::Sot23 | Family::Sot223 => {
                format!("SOT{pitch}P{}X{height}-{pins}{letter}", code(x))
            }
            Family::Dpak => format!("TO{pitch}P{}X{height}-{pins}{letter}", code(x)),
            Family::Qfp => format!("QFP{pitch}P{}X{}X{height}-{pins}{letter}", code(x), code(y)),
            Family::Qfn => format!(
                "QFN{pitch}P{}X{}X{height}-{pins}{letter}",
                code(bx),
                code(by)
            ),
            Family::Son => format!(
                "SON{pitch}P{}X{}X{height}-{pins}{letter}",
                code(bx),
                code(by)
            ),
            Family::Bga => {
                let rows = self.rows.max(1);
                let columns = self.pins.div_ceil(rows);
                let size = format!("{}X{}X{height}", code(bx), code(by));
                format!("BGA{}C{pitch}P{columns}X{rows}_{size}{letter}", self.pins)
            }
            Family::Dip => {
                let width = code(self.lead_width.max);
                format!(
                    "DIP{}W{width}P{pitch}L{}H{height}Q{pins}{letter}",
                    code(x),
                    code(by)
                )
            }
            Family::Header => {
                let rows = self.rows.max(1);
                format!("HDR{rows}X{}P{pitch}{letter}", self.pins.div_ceil(rows))
            }
        }
    }

    pub fn description(&self) -> String {
        let kind = match (self.family, self.prefix.get(..3)) {
            (Family::Chip, Some("RES")) => "Chip Resistor",
            (Family::Chip, Some("CAP")) => "Chip Capacitor",
            (Family::Chip, Some("IND")) => "Chip Inductor",
            (Family::Chip, Some("DIO" | "LED")) => "Chip Diode",
            (Family::Chip, _) => "Chip",
            (Family::Molded, Some("CAP")) => "Molded Capacitor",
            (Family::Molded, Some("DIO")) => "Molded Diode",
            (Family::Molded, _) => "Molded",
            (Family::Melf, _) => "MELF",
            (Family::Sop, _) if (self.pitch - 1.27).abs() < 0.01 => "SOIC",
            (Family::Sop, _) => "SOP",
            (Family::Sot23, _) => "SOT23",
            (Family::Sot223, _) => "SOT223",
            (Family::Dpak, _) => "DPAK",
            (Family::Qfp, _) => "QFP",
            (Family::Qfn, _) => "QFN",
            (Family::Son, _) => "SON",
            (Family::Bga, _) => "BGA",
            (Family::Dip, _) => "DIP",
            (Family::Header, _) => "Header",
        };
        let is_pair = matches!(self.family, Family::Chip | Family::Molded | Family::Melf);
        let pins = match self.family {
            _ if is_pair => 2,
            Family::Sot223 | Family::Dpak => self.pins + 1,
            _ => self.pins,
        };
        let [x, y] = [self.body_x.middle(), self.body_y.middle()];
        // The longer side of a body comes first, as Altium has it.
        let (long, short) = if matches!(
            self.family,
            Family::Sop | Family::Sot23 | Family::Sot223 | Family::Dpak
        ) {
            (y, x)
        } else {
            (x, y)
        };
        let mut text = format!("{kind}, {pins}-Leads, Body {long:.2}x{short:.2}mm");
        if !is_pair {
            text += &format!(", Pitch {:.2}mm", self.pitch);
        }
        if let Some([x, y]) = self.thermal {
            text += &format!(", Thermal Pad {x:.2}x{y:.2}mm");
        }
        if !matches!(self.family, Family::Dip | Family::Header | Family::Bga) {
            text += &format!(", {}", self.density.name());
        }
        text
    }

    /// What can't be made, in words for whoever typed it.
    fn problem(&self) -> Option<&'static str> {
        let sizes = [
            self.span.min,
            self.body_x.min,
            self.body_y.min,
            self.lead_width.min,
        ];
        let ranges = [
            self.span,
            self.span_y,
            self.body_x,
            self.body_y,
            self.lead_length,
            self.lead_width,
        ];
        let numbers = ranges.iter().flat_map(|r| [r.min, r.max]);
        let mut numbers = numbers.chain([self.height, self.standoff, self.pitch, self.silkscreen]);
        if numbers.any(|n| !(0.0..=500.0).contains(&n)) {
            return Some("Lengths have to be between 0 and 500 mm");
        }
        if ranges.iter().any(|r| r.min > r.max) {
            return Some("A minimum is larger than its maximum");
        }
        if sizes.contains(&0.0) || self.height <= 0.0 {
            return Some("A length is missing");
        }
        let is_pair = matches!(self.family, Family::Chip | Family::Molded | Family::Melf);
        if !is_pair && !(1..=3000).contains(&self.pins) {
            return Some("There have to be between 1 and 3000 pins");
        }
        if !is_pair && self.pins > 1 && self.pitch <= 0.0 {
            return Some("The pitch is missing");
        }
        match self.family {
            Family::Sot223 | Family::Dpak if self.tab_width.min <= 0.0 => {
                Some("The width of the tab is missing")
            }
            Family::Dpak if self.tab_length.min <= 0.0 => Some("The length of the tab is missing"),
            Family::Dpak if self.tab_length.max >= self.span.min => {
                Some("The tab can't be as long as the package")
            }
            Family::Sot23 if ![3, 5, 6, 8].contains(&self.pins) => {
                Some("SOT23 packages have 3, 5, 6 or 8 leads")
            }
            Family::Sop | Family::Son | Family::Dip if self.pins % 2 == 1 || self.pins < 2 => {
                Some("Two rows need an even number of pins")
            }
            Family::Qfp | Family::Qfn if self.pins % 2 == 1 || self.pins < 4 => {
                Some("Four sides need an even number of pins, and at least 4")
            }
            _ => None,
        }
    }

    pub fn design(&self) -> Result<Design, String> {
        if let Some(problem) = self.problem() {
            return Err(problem.to_owned());
        }
        let mut pads = self.pads();
        if let Some(size) = self.thermal.filter(|_| self.family != Family::Bga) {
            pads.push(Pad {
                name: (pads.len() + 1).to_string(),
                at: [0.0; 2],
                size,
                hole: None,
                round: false,
            });
        }
        let mut warnings = Vec::new();
        if let Some(gap) = smallest_gap(&pads).filter(|gap| *gap < 0.15) {
            warnings.push(if gap <= 0.0 {
                "Some pads touch each other".to_owned()
            } else {
                format!("Pads are only {gap:.2} mm apart")
            });
        }
        let mut edits: Vec<Edit> = pads.iter().map(|p| self.draw_pad(p)).collect();
        edits.extend(self.silkscreen(&pads));
        edits.extend(self.outlines(&pads));
        let set = |key: &str, value| Edit::Set {
            objects: Vec::new(),
            record: Some(0),
            key: key.to_owned(),
            value,
        };
        let description = self.description();
        edits.push(set("Description", FieldValue::Text(description.clone())));
        edits.push(set("Height", FieldValue::Length(mil(self.height))));
        Ok(Design {
            name: self.name(),
            description,
            edits,
            warnings,
        })
    }

    fn draw_pad(&self, pad: &Pad) -> Edit {
        const ROUND: i32 = 1;
        const RECTANGLE: i32 = 2;
        const ROUNDED: i32 = 9;
        let layer = if pad.hole.is_some() {
            layers::MULTI
        } else {
            layers::TOP
        };
        let is_thermal = pad.size[0].min(pad.size[1]) > 1.2 && pad.at == [0.0; 2];
        let shape = match () {
            () if pad.round => ROUND,
            () if self.rounded && pad.hole.is_none() && !is_thermal => ROUNDED,
            () => RECTANGLE,
        };
        let mut fields = vec![
            ("Designator", FieldValue::Text(pad.name.clone())),
            ("Layer", FieldValue::Choice(layer)),
            ("SizeX", FieldValue::Length(mil(pad.size[0]))),
            ("SizeY", FieldValue::Length(mil(pad.size[1]))),
            ("Shape", FieldValue::Choice(shape)),
        ];
        if shape == ROUNDED {
            // A quarter of the shorter side, but no more than a quarter of a millimeter.
            let short = pad.size[0].min(pad.size[1]);
            let percent = (0.25f64.min(short / 4.0) / (short / 2.0) * 100.0).round();
            fields.push(("Corner", FieldValue::Choice(percent as i32)));
        }
        if let Some(hole) = pad.hole {
            fields.push(("HoleSize", FieldValue::Length(mil(hole))));
        }
        place(ItemKind::Pad, vec![mils(pad.at)], fields)
    }

    /// The outline of the body, where no pad is in the way, and a mark at the first pin.
    pub(super) fn silkscreen(&self, pads: &[Pad]) -> Vec<Edit> {
        const ROOM: f64 = 0.2;
        let width = self.silkscreen;
        if width <= 0.0 {
            return Vec::new();
        }
        let [x, y] = [
            self.body_x.max / 2.0 + width / 2.0,
            self.body_y.max / 2.0 + width / 2.0,
        ];
        let room = ROOM + width / 2.0;
        let keep = |p: &Pad| {
            let half = [p.size[0] / 2.0 + room, p.size[1] / 2.0 + room];
            [
                p.at[0] - half[0],
                p.at[1] - half[1],
                p.at[0] + half[0],
                p.at[1] + half[1],
            ]
        };
        let taken: Vec<[f64; 4]> = pads.iter().map(keep).collect();
        let mut lines = Vec::new();
        let shift = self.shift();
        let [left, right] = [shift - x, shift + x];
        let corners = [[left, y], [right, y], [right, -y], [left, -y]];
        for i in 0..4 {
            lines.extend(free_parts(corners[i], corners[(i + 1) % 4], &taken));
        }
        // Tiny pieces between pads only look like dirt.
        lines.retain(|[a, b]| (a[0] - b[0]).hypot(a[1] - b[1]) > 0.15);
        let layer = ("Layer", FieldValue::Choice(layers::TOP_OVERLAY));
        let thick = |mm: f64| ("Width", FieldValue::Length(mil(mm)));
        let mut edits: Vec<_> = lines
            .iter()
            .map(|[a, b]| {
                let fields = vec![layer.clone(), thick(width)];
                place(ItemKind::Track, vec![mils(*a), mils(*b)], fields)
            })
            .collect();
        // Which end of a resistor is which makes no difference.
        let is_even = self.family == Family::Chip
            && matches!(self.prefix.get(..3), Some("RES" | "IND" | "CAP"));
        if let Some(first) = pads.first().filter(|_| !is_even) {
            let radius = 0.15;
            let away = radius + room;
            let [w, h] = [first.size[0] / 2.0, first.size[1] / 2.0];
            // Not on a pad, and not on the outline.
            let near = radius + width / 2.0 + 0.1;
            let lines = lines.iter().map(|[a, b]| {
                [
                    a[0].min(b[0]) - near,
                    a[1].min(b[1]) - near,
                    a[0].max(b[0]) + near,
                    a[1].max(b[1]) + near,
                ]
            });
            let taken: Vec<_> = taken.iter().copied().chain(lines).collect();
            let is_free = |at: &[f64; 2]| {
                let hits =
                    |t: &[f64; 4]| at[0] > t[0] && at[0] < t[2] && at[1] > t[1] && at[1] < t[3];
                !taken.iter().any(hits)
            };
            // Above it if it is on the left, beside it if it is in a grid, or at the corner of the body.
            let above = [first.at[0], first.at[1] + h + away];
            let beside = [first.at[0] - w - away, first.at[1]];
            let corner = [left - near - 0.05, y + near + 0.05];
            let over = [first.at[0], y + near + 0.05];
            let is_grid = matches!(self.family, Family::Bga | Family::Dip | Family::Header);
            let places = if is_grid {
                [beside, above, corner, over]
            } else {
                [above, over, corner, beside]
            };
            let at = places.into_iter().find(is_free).unwrap_or(corner);
            let edge = [at[0] + radius / 2.0, at[1]];
            let fields = vec![layer, thick(radius)];
            edits.push(place(
                ItemKind::FullCircle,
                vec![mils(at), mils(edge)],
                fields,
            ));
        }
        edits
    }

    /// The courtyard, the outline for assembly drawings, and the body.
    pub(super) fn outlines(&self, pads: &[Pad]) -> Vec<Edit> {
        let frame = |[left, bottom, right, top]: [f64; 4], layer: i32, width: f64| {
            let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
            (0..4).map(move |i| {
                let fields = vec![
                    ("Layer", FieldValue::Choice(layer)),
                    ("Width", FieldValue::Length(mil(width))),
                ];
                let ends = vec![mils(corners[i]), mils(corners[(i + 1) % 4])];
                place(ItemKind::Track, ends, fields)
            })
        };
        let [x, y] = [self.body_x.middle() / 2.0, self.body_y.middle() / 2.0];
        let shift = self.shift();
        let [left, right] = [shift - x, shift + x];
        let body = [left, -y, right, y];
        let mut edits = Vec::new();
        if self.courtyard {
            let goals = self.goals.unwrap_or_else(|| self.usual_goals());
            let most = [self.body_x.max / 2.0, self.body_y.max / 2.0];
            let own = [shift - most[0], -most[1], shift + most[0], most[1]];
            let around = pads.iter().fold(own, |a, p| {
                let half = [p.size[0] / 2.0, p.size[1] / 2.0];
                [
                    a[0].min(p.at[0] - half[0]),
                    a[1].min(p.at[1] - half[1]),
                    a[2].max(p.at[0] + half[0]),
                    a[3].max(p.at[1] + half[1]),
                ]
            });
            // Up to the next 0.05 mm.
            let grown =
                |v: f64| ((v.abs() + goals.courtyard) / 0.05 - 1e-6).ceil() * 0.05 * v.signum();
            edits.extend(frame(around.map(grown), COURTYARD, 0.05));
        }
        if self.assembly {
            edits.extend(frame(body, ASSEMBLY, 0.10));
            // A corner is cut at the first pin.
            let cut = (x.min(y) / 2.0).min(1.0);
            let ends = vec![mils([left, y - cut]), mils([left + cut, y])];
            let fields = vec![
                ("Layer", FieldValue::Choice(ASSEMBLY)),
                ("Width", FieldValue::Length(mil(0.10))),
            ];
            if !matches!(self.family, Family::Chip) {
                edits.push(place(ItemKind::Track, ends, fields));
            }
        }
        if self.model {
            let corners = [[left, -y], [right, -y], [right, y], [left, y]].map(mils);
            let fields = vec![
                ("Layer", FieldValue::Choice(ASSEMBLY)),
                (
                    "STANDOFFHEIGHT",
                    FieldValue::Length(mil(self.standoff.min(self.height / 2.0))),
                ),
                ("OVERALLHEIGHT", FieldValue::Length(mil(self.height))),
            ];
            edits.push(place(ItemKind::Body, corners.to_vec(), fields));
        }
        edits
    }
}

/// A hole that a pin fits into with some room for solder.
fn hole_for(pin: f64) -> f64 {
    ((pin + 0.20) / 0.05).round() * 0.05
}

/// How much larger than its hole a pad is.
fn ring(density: Density) -> f64 {
    match density {
        Density::Most => 0.90,
        Density::Nominal => 0.70,
        Density::Least => 0.50,
    }
}

/// The least distance between two pads, if there are two.
pub(super) fn smallest_gap(pads: &[Pad]) -> Option<f64> {
    // Those near each other in the list are near each other in space, and the thermal pad is last.
    let near = pads.windows(2).map(|p| p[0].gap(&p[1]));
    let last = pads.split_last().into_iter();
    let last = last.flat_map(|(last, others)| others.iter().map(move |p| p.gap(last)));
    near.chain(last).reduce(f64::min)
}

/// The parts of a level or upright line that are in none of some areas.
fn free_parts(from: [f64; 2], to: [f64; 2], taken: &[[f64; 4]]) -> Vec<[[f64; 2]; 2]> {
    let axis = usize::from(from[0] == to[0]);
    let other = 1 - axis;
    let (low, high) = (from[axis].min(to[axis]), from[axis].max(to[axis]));
    let mut cuts: Vec<(f64, f64)> = taken
        .iter()
        .filter(|t| t[other] < from[other] && from[other] < t[other + 2])
        .map(|t| (t[axis].max(low), t[axis + 2].min(high)))
        .filter(|(a, b)| a < b)
        .collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut parts = Vec::new();
    let mut at = low;
    let end = |along: f64| {
        let mut point = from;
        point[axis] = along;
        point
    };
    for (start, stop) in cuts.into_iter().chain([(high, high)]) {
        if start > at {
            parts.push([end(at), end(start)]);
        }
        at = at.max(stop);
    }
    parts
}
