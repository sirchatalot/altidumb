//! Lengths as texts.

use altium_io::xml::Element;

use super::values::{text, whole};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimeters,
    Mils,
    Inches,
}

impl Unit {
    /// As files call them.
    pub fn of(name: &str) -> Self {
        match name {
            "Imperial" => Self::Mils,
            "Inches" => Self::Inches,
            _ => Self::Millimeters,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Millimeters => "mm",
            Self::Mils => "mil",
            Self::Inches => "in",
        }
    }

    /// How many of them a unit of a drawing is.
    fn size(self) -> f64 {
        match self {
            Self::Millimeters => 25.4 / 96.0,
            Self::Mils => 1000.0 / 96.0,
            Self::Inches => 1.0 / 96.0,
        }
    }
}

/// What the document says about lengths.
#[derive(Debug, Clone)]
pub struct Units {
    pub main: Unit,
    pub other: Unit,
    /// How many digits are after the separator, in values and in tolerances, for both units.
    digits: [[usize; 2]; 2],
    separator: String,
}

/// How an object writes lengths.
#[derive(Debug, Clone)]
pub struct Format<'a> {
    units: &'a Units,
    main: (Unit, usize, usize),
    other: Option<(Unit, usize, usize)>,
    pub is_named: bool,
}

impl Units {
    pub fn read(system: &str, options: &Element) -> Self {
        let digits = |name: &str, usual: i64| {
            whole(options, name)
                .filter(|d| (0..=8).contains(d))
                .unwrap_or(usual) as usize
        };
        let separator = text(options, "DecimalSeparator");
        Self {
            main: Unit::of(system),
            other: Unit::of(&text(options, "DualUnits")),
            digits: [
                [
                    digits("PrimaryNominalPrecision", 2),
                    digits("PrimaryTolerancePrecision", 2),
                ],
                [
                    digits("DualNominalPrecision", 3),
                    digits("DualTolerancePrecision", 3),
                ],
            ],
            separator: if separator.is_empty() {
                ".".to_owned()
            } else {
                separator
            },
        }
    }

    /// An angle in degrees, as an object writes it.
    pub fn angle(&self, item: &Element, degrees: f64) -> String {
        let (_, digits, _) = self.of(item).main;
        let text = format!("{degrees:.digits$}°");
        text.replace('.', &self.separator)
    }

    /// What an object says, with what the document says where the object leaves it open.
    pub fn of(&self, item: &Element) -> Format<'_> {
        let is_open = |name: &str| text(item, name) != "false";
        let digits = |name: &str, usual: usize| {
            whole(item, name)
                .filter(|d| (0..=8).contains(d))
                .map_or(usual, |d| d as usize)
        };
        let main = if is_open("UseDocumentUnits") {
            self.main
        } else {
            Unit::of(&text(item, "Units"))
        };
        let other = if is_open("UseDocumentDualUnits") {
            self.other
        } else {
            Unit::of(&text(item, "DualUnits"))
        };
        let [[value, tolerance], [dual, dual_tolerance]] = self.digits;
        let has_other = text(item, "ShowDualUnits") == "true";
        Format {
            units: self,
            main: (
                main,
                digits("ValuePrecision", value),
                digits("TolerancePrecision", tolerance),
            ),
            other: has_other.then(|| {
                let (d, t) = (
                    digits("DualValuePrecision", dual),
                    digits("DualTolerancePrecision", dual_tolerance),
                );
                (other, d, t)
            }),
            is_named: text(item, "ShowUnitNames") != "false",
        }
    }
}

impl Format<'_> {
    fn number(&self, length: f64, unit: Unit, digits: usize) -> String {
        let text = format!("{:.digits$}", length * unit.size());
        text.replace('.', &self.units.separator)
    }

    fn one(
        &self,
        length: f64,
        tolerance: Option<&dyn Fn(Unit, usize) -> String>,
        (unit, value, fine): (Unit, usize, usize),
    ) -> String {
        let name = if self.is_named { unit.name() } else { "" };
        let more = tolerance.map(|t| t(unit, fine)).unwrap_or_default();
        format!("{}{name}{more}", self.number(length, unit, value))
    }

    /// A length, with the other unit in brackets if it is wanted.
    pub fn length(&self, length: f64) -> String {
        match self.lengths(length, None) {
            [Some(main), Some(other)] => format!("{main} [{other}]"),
            [main, _] => main.unwrap_or_default(),
        }
    }

    /// A length in the main unit, and in the other if it is wanted. It can have how much more and how much less is
    /// allowed.
    pub fn lengths(&self, length: f64, tolerance: Option<[f64; 2]>) -> [Option<String>; 2] {
        let allowed = tolerance.map(|both| {
            move |unit: Unit, digits: usize| {
                let [more, less] = both.map(|v| self.number(v.abs(), unit, digits));
                if more == less {
                    format!("±{more}")
                } else {
                    format!("+{more}/-{less}")
                }
            }
        });
        let allowed = allowed
            .as_ref()
            .map(|a| a as &dyn Fn(Unit, usize) -> String);
        let one = |how| self.one(length, allowed, how);
        [Some(one(self.main)), self.other.map(one)]
    }
}
