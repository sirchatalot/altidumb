//! Moving, turning and mirroring symbol objects.

use altium_io::Params;
use serde::{Deserialize, Serialize};

use super::reshape::{BLANKET, put_bounds};
use super::{Item, fields, pin, raw};

/// Positions are in mils.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Motion {
    Move {
        by: [f64; 2],
    },
    /// Quarter turns counterclockwise.
    Turn {
        quarters: u8,
        around: [f64; 2],
    },
    /// Any angle, in degrees counterclockwise. Only for boards and footprints.
    Rotate {
        degrees: f64,
        around: [f64; 2],
    },
    /// Swaps left and right.
    FlipX {
        around: [f64; 2],
    },
    /// Swaps up and down.
    FlipY {
        around: [f64; 2],
    },
}

type At = (i32, i32);

impl Motion {
    /// Moves a point that isn't in whole units.
    pub fn exact(self, (x, y): (f64, f64)) -> (f64, f64) {
        let units = |[x, y]: [f64; 2]| (f64::from(raw(x)), f64::from(raw(y)));
        match self {
            Self::Move { by } => (x + units(by).0, y + units(by).1),
            Self::Turn { quarters, around } => {
                let (cx, cy) = units(around);
                (0..quarters % 4).fold((x, y), |(x, y), _| (cx - (y - cy), cy + (x - cx)))
            }
            Self::Rotate { degrees, around } => {
                let (cx, cy) = units(around);
                let (sin, cos) = degrees.to_radians().sin_cos();
                let (dx, dy) = (x - cx, y - cy);
                (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
            }
            Self::FlipX { around } => (2.0 * units(around).0 - x, y),
            Self::FlipY { around } => (x, 2.0 * units(around).1 - y),
        }
    }

    /// How far things turn, in degrees counterclockwise.
    pub fn degrees(self) -> f64 {
        match self {
            Self::Turn { quarters, .. } => f64::from(quarters % 4) * 90.0,
            Self::Rotate { degrees, .. } => degrees,
            _ => 0.0,
        }
    }

    /// A turn to do instead, which is exact, if the angle is a multiple of 90 degrees.
    pub fn simple(self) -> Self {
        match self {
            Self::Rotate { degrees, around } if degrees % 90.0 == 0.0 => Self::Turn {
                quarters: (degrees / 90.0).rem_euclid(4.0) as u8,
                around,
            },
            _ => self,
        }
    }

    pub fn point(self, (x, y): At) -> At {
        // Places at the edge of what fits stay there, and don't come back on the other side.
        let fit = |v: i64| v.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
        let about = |center: f64, v: i32| fit(2 * i64::from(raw(center)) - i64::from(v));
        match self {
            Self::Move { by } => (x.saturating_add(raw(by[0])), y.saturating_add(raw(by[1]))),
            Self::Turn { quarters, around } => {
                let [x, y, cx, cy] = [x, y, raw(around[0]), raw(around[1])].map(i64::from);
                let turn = |(x, y), _| (cx - (y - cy), cy + (x - cx));
                let (x, y) = (0..quarters % 4).fold((x, y), turn);
                (fit(x), fit(y))
            }
            Self::Rotate { .. } => {
                let (x, y) = self.exact((x.into(), y.into()));
                (x.round() as i32, y.round() as i32)
            }
            Self::FlipX { around } => (about(around[0], x), y),
            Self::FlipY { around } => (x, about(around[1], y)),
        }
    }

    /// A direction in quarter turns.
    fn direction(self, quarters: i32) -> i32 {
        match self {
            Self::Move { .. } => quarters,
            Self::Turn { quarters: by, .. } => {
                (quarters.rem_euclid(4) + i32::from(by)).rem_euclid(4)
            }
            Self::FlipX { .. } if quarters % 2 == 0 => (quarters + 2) % 4,
            Self::FlipY { .. } if quarters % 2 == 1 => (quarters + 2) % 4,
            _ => quarters,
        }
    }

    fn turns_sideways(self) -> bool {
        matches!(self, Self::Turn { quarters, .. } if quarters % 2 == 1)
    }

    pub fn apply(self, item: &mut Item) {
        if item.is_pin() {
            item.change_pin(|pin, extras| {
                let [fx, fy, length] = pin::fractions(extras);
                let whole = |units: i16, rest: i32| i32::from(units) * pin::UNIT + rest;
                let (x, y) = self.point((whole(pin.x, fx), whole(pin.y, fy)));
                let ((ux, fx), (uy, fy)) = (pin::split(x), pin::split(y));
                pin.x = ux.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
                pin.y = uy.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
                pin.set_orientation(self.direction(pin.orientation().into()) as u8);
                pin::set_fractions(extras, [fx, fy, length]);
            });
        } else {
            let kind = item.kind();
            item.change(|params| self.apply_to_text(kind, params));
        }
    }

    pub fn apply_to_text(self, kind: i32, params: &mut Params) {
        // Lines, areas and curves given by their corners.
        if matches!(kind, 5 | 6 | 7 | 26 | 27 | 218 | BLANKET) {
            for i in 1..=fields::count(params, "LocationCount") {
                self.move_point(params, &format!("X{i}"), &format!("Y{i}"));
            }
            // Points past the fiftieth have other names, but keep counting.
            for i in 51..=50 + fields::count(params, "ExtraLocationCount") {
                self.move_point(params, &format!("EX{i}"), &format!("EY{i}"));
            }
            if kind == BLANKET {
                put_bounds(params);
            }
            return;
        }
        self.move_point(params, "Location.X", "Location.Y");
        if matches!(kind, 10 | 13 | 14 | 28 | 30 | 37 | 209) {
            self.move_point(params, "Corner.X", "Corner.Y");
        }
        if matches!(self, Self::Move { .. }) {
            return;
        }
        if matches!(kind, 10 | 14 | 28 | 30 | 209) {
            // Boxes keep their first corner at the bottom left.
            for axis in ["X", "Y"] {
                let (low, high) = (format!("Location.{axis}"), format!("Corner.{axis}"));
                let (a, b) = (fields::length(params, &low), fields::length(params, &high));
                fields::set_length(params, &low, a.min(b));
                fields::set_length(params, &high, a.max(b));
            }
        }
        if self.turns_sideways() {
            let swap = match kind {
                8 | 11 => Some(("Radius", "SecondaryRadius")),
                10 => Some(("CornerXRadius", "CornerYRadius")),
                _ => None,
            };
            if let Some((a, b)) = swap {
                let (x, y) = (fields::length(params, a), fields::length(params, b));
                fields::set_length(params, a, y);
                fields::set_length(params, b, x);
            }
        }
        if matches!(kind, 9 | 11 | 12) {
            self.turn_angles(params);
        }
        match kind {
            4 | 25 | 34 | 41 => self.turn_text(params),
            3 => {
                let (mirrored, turned) = self.placement(
                    fields::flag(params, "Mirror"),
                    fields::int(params, "Orientation"),
                );
                fields::set_int(params, "Orientation", turned);
                fields::set_flag(params, "Mirror", mirrored);
            }
            // These point somewhere, and their texts follow.
            17 | 22 | 43 => {
                let orientation = self.direction(fields::int(params, "Orientation"));
                fields::set_int(params, "Orientation", orientation);
            }
            2 => {
                let flags = fields::int(params, "PinConglomerate");
                let flags = flags & !3 | self.direction(flags & 3);
                fields::set_int(params, "PinConglomerate", flags);
            }
            18 => self.turn_port(params),
            _ => {}
        }
    }

    pub fn move_point(self, params: &mut Params, x: &str, y: &str) {
        let from = (fields::length(params, x), fields::length(params, y));
        let to = self.point(from);
        if to.0 != from.0 {
            fields::set_length(params, x, to.0);
        }
        if to.1 != from.1 {
            fields::set_length(params, y, to.1);
        }
    }

    fn turn_angles(self, params: &mut Params) {
        let (start, end) = (
            fields::angle(params, "StartAngle"),
            fields::angle(params, "EndAngle"),
        );
        if (end - start).abs() >= 359.999 {
            return; // A full circle looks the same.
        }
        let (start, end) = match self {
            Self::Move { .. } | Self::Rotate { .. } => return,
            Self::Turn { quarters, .. } => {
                let by = f64::from(quarters) * 90.0;
                (start + by, end + by)
            }
            // Arcs run counterclockwise, so mirroring swaps their ends.
            Self::FlipX { .. } => (180.0 - end, 180.0 - start),
            Self::FlipY { .. } => (-end, -start),
        };
        fields::set_angle(params, "StartAngle", start.rem_euclid(360.0));
        let end = end.rem_euclid(360.0);
        fields::set_angle(params, "EndAngle", if end == 0.0 { 360.0 } else { end });
    }

    /// How something that can be mirrored lies afterwards. It is turned first and mirrored after
    /// that.
    pub fn placement(self, mirrored: bool, turned: i32) -> (bool, i32) {
        let (mirrored, turned) = match self {
            Self::Move { .. } | Self::Rotate { .. } => (mirrored, turned),
            Self::Turn { quarters, .. } if mirrored => (true, turned - i32::from(quarters)),
            Self::Turn { quarters, .. } => (false, turned + i32::from(quarters)),
            Self::FlipX { .. } => (!mirrored, turned),
            Self::FlipY { .. } => (!mirrored, turned + 2),
        };
        (mirrored, turned.rem_euclid(4))
    }

    /// Ports lie along an axis from their left or bottom end. Their style says which ends point
    /// outwards, and which axis it is.
    fn turn_port(self, params: &mut Params) {
        let style = fields::int(params, "Style");
        let width = fields::length(params, "Width");
        let (upright, ends) = (style >= 4, style % 4);
        let swapped = match ends {
            1 => 2,
            2 => 1,
            same => same,
        };
        let quarters = match self {
            Self::Turn { quarters, .. } => i32::from(quarters % 4),
            _ => 0,
        };
        let flipped = match self {
            Self::FlipX { .. } => !upright,
            Self::FlipY { .. } => upright,
            // Turning right to up keeps the order of the ends. Up to left swaps them.
            _ => (quarters + i32::from(upright)) / 2 % 2 == 1,
        };
        if flipped {
            // The other end is now the first.
            let still_upright = upright != (quarters % 2 == 1);
            let axis = if still_upright {
                "Location.Y"
            } else {
                "Location.X"
            };
            let at = fields::length(params, axis);
            fields::set_length(params, axis, at - width);
        }
        // Upright ports count their ends from the top.
        let turned = upright != (quarters % 2 == 1);
        let swap = flipped != (upright != turned);
        let ends = if swap { swapped } else { ends };
        fields::set_int(params, "Style", if turned { 4 + ends } else { ends });
    }

    /// Text is never drawn mirrored. Its anchor moves to the other side instead.
    fn turn_text(self, params: &mut Params) {
        let orientation = fields::int(params, "Orientation");
        if let Self::Turn { .. } = self {
            fields::set_int(params, "Orientation", self.direction(orientation));
            return;
        }
        // Rows of three, from the bottom left.
        let anchor = fields::int(params, "Justification");
        let (row, column) = (anchor / 3, anchor % 3);
        let along = matches!(self, Self::FlipX { .. }) == (orientation % 2 == 0);
        let (row, column) = if along {
            (row, 2 - column)
        } else {
            (2 - row, column)
        };
        fields::set_int(params, "Justification", row * 3 + column);
    }
}

#[cfg(test)]
mod tests {
    use super::super::pin::Pin;
    use super::*;

    const HERE: [f64; 2] = [100.0, 50.0];

    fn moved(text: &str, motion: Motion) -> String {
        let mut item = Item::text(&Params::parse(text.as_bytes()));
        motion.apply(&mut item);
        String::from_utf8(item.params().unwrap().to_bytes()).unwrap()
    }

    #[test]
    fn four_turns_or_two_flips_change_nothing() {
        let records = [
            "|RECORD=14|Location.X=-3|Location.Y=2|Location.Y_Frac=50000|Corner.X=9|Corner.Y=7\0",
            "|RECORD=12|Location.X=5|Radius=3|StartAngle=30.000|EndAngle=120.000\0",
            "|RECORD=11|Location.X=5|Radius=3|SecondaryRadius=4|StartAngle=270.000|EndAngle=360.000\0",
            "|RECORD=4|Location.X=5|Orientation=1|Justification=5|Text=a\0",
            "|RECORD=7|LocationCount=3|X1=1|Y2=4|X3=-7|X3_Frac=-20000|Y3=2\0",
        ];
        let turn = |quarters| Motion::Turn {
            quarters,
            around: HERE,
        };
        for record in records {
            let quarter = |t: String, _| moved(&t, turn(1));
            assert_eq!((0..4).fold(record.to_owned(), quarter), record);
            assert_eq!(moved(&moved(record, turn(1)), turn(3)), record);
            for flip in [
                Motion::FlipX { around: HERE },
                Motion::FlipY { around: HERE },
            ] {
                assert_eq!(moved(&moved(record, flip), flip), record);
            }
        }
    }

    #[test]
    fn an_arc_turns_with_its_center() {
        let arc = "|RECORD=12|Location.X=10|Radius=3|EndAngle=90.000\0";
        let turned = moved(
            arc,
            Motion::Turn {
                quarters: 1,
                around: [0.0, 0.0],
            },
        );
        assert_eq!(
            turned,
            "|RECORD=12|Location.Y=10|Radius=3|StartAngle=90.000|EndAngle=180.000\0"
        );
        let flipped = moved(arc, Motion::FlipX { around: [0.0, 0.0] });
        assert_eq!(
            flipped,
            "|RECORD=12|Location.X=-10|Radius=3|StartAngle=90.000|EndAngle=180.000\0"
        );
    }

    #[test]
    fn pins_keep_fractions_and_turn() {
        let mut item = Item::from_pin(&Pin::new(1));
        Motion::Move { by: [25.0, -10.0] }.apply(&mut item);
        let pin = item.pin().unwrap();
        assert_eq!(
            (pin.x, pin.y, pin::fractions(&item.extras)),
            (2, -1, [50_000, 0, 0])
        );
        Motion::Turn {
            quarters: 1,
            around: [0.0, 0.0],
        }
        .apply(&mut item);
        let pin = item.pin().unwrap();
        assert_eq!(
            (pin.x, pin.y, pin::fractions(&item.extras)),
            (1, 2, [0, 50_000, 0])
        );
        assert_eq!(pin.orientation(), 1);
        Motion::FlipY { around: [0.0, 0.0] }.apply(&mut item);
        assert_eq!(item.pin().unwrap().orientation(), 3);
    }
}
