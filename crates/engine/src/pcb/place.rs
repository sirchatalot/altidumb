//! Moving and turning components and polygons, whose places are fields of text.

use altium_io::Params;

use super::{Board, COMPONENT, COMPONENTS, Id, mils_of, set_mils};
use crate::footprint::shape::scientific;
use crate::library::Outcomes;
use crate::symbol::Motion;

pub(super) fn number(fields: &Params, key: &str) -> f64 {
    let text = fields.get(key).unwrap_or_default();
    text.trim().parse().unwrap_or(0.0)
}

/// Moves a point that is two fields.
fn move_point(fields: &mut Params, x: &str, y: &str, motion: Motion) {
    let units = 10_000.0;
    let at = (mils_of(fields, x) * units, mils_of(fields, y) * units);
    let (to_x, to_y) = motion.exact((at.0.round(), at.1.round()));
    set_mils(fields, x, to_x.round() / units);
    set_mils(fields, y, to_y.round() / units);
}

fn quarters(motion: Motion) -> f64 {
    match motion {
        Motion::Turn { quarters, .. } => f64::from(quarters % 4) * 90.0,
        _ => 0.0,
    }
}

pub(super) fn move_component(fields: &mut Params, motion: Motion) {
    move_point(fields, "X", "Y", motion);
    let old = number(fields, "ROTATION");
    let new = match motion {
        Motion::Move { .. } => return,
        // Seen from the other side, a component turns the other way.
        Motion::FlipX { .. } => -old,
        Motion::FlipY { .. } => 180.0 - old,
        Motion::Turn { .. } => old + quarters(motion),
    };
    fields.set("ROTATION", &scientific(new.rem_euclid(360.0)));
}

/// Puts a polygon on the other side, unless it is on an inner layer.
pub(super) fn flip_polygon(fields: &mut Params) {
    let layer = fields.get("LAYER").unwrap_or_default();
    match layer.trim() {
        "TOP" => fields.set("LAYER", "BOTTOM"),
        "BOTTOM" => fields.set("LAYER", "TOP"),
        _ => {}
    }
}

pub(super) fn flip_component(fields: &mut Params) {
    let is_top = fields
        .get("LAYER")
        .is_some_and(|l| l.eq_ignore_ascii_case("TOP"));
    fields.set("LAYER", if is_top { "BOTTOM" } else { "TOP" });
    // Newer files, which have this field, don't say that a component was flipped.
    if !fields.has("KEEPOUT") {
        let was = fields
            .get("FLIPPED")
            .is_some_and(|f| f.eq_ignore_ascii_case("TRUE"));
        fields.set("FLIPPED", if was { "FALSE" } else { "TRUE" });
        fields.set("FLIPPINGCHANGED", "TRUE");
    }
}

pub(super) fn move_polygon(fields: &mut Params, motion: Motion) {
    let corners = (0..).take_while(|n| fields.has(&format!("VX{n}")));
    for n in corners.collect::<Vec<_>>() {
        let key = |name: &str| format!("{name}{n}");
        move_point(fields, &key("VX"), &key("VY"), motion);
        if fields.get(&key("KIND")).as_deref() != Some("1") {
            continue;
        }
        move_point(fields, &key("CX"), &key("CY"), motion);
        let (from, to) = (number(fields, &key("SA")), number(fields, &key("EA")));
        let (from, to) = match motion {
            Motion::Move { .. } => continue,
            Motion::FlipX { .. } => (180.0 - to, 180.0 - from),
            Motion::FlipY { .. } => (-to, -from),
            Motion::Turn { .. } => (from + quarters(motion), to + quarters(motion)),
        };
        fields.set(&key("SA"), &scientific(from.rem_euclid(360.0)));
        fields.set(&key("EA"), &scientific(to.rem_euclid(360.0)));
    }
}

impl Board<'_> {
    /// Turns a component to an angle, around its reference point.
    pub(super) fn turn_component(&mut self, at: usize, to: f64) -> Outcomes<()> {
        let old = number(&self.fields(COMPONENTS, at)?, "ROTATION");
        let (x, y) = self.origin(at)?;
        let by = (to - old).rem_euclid(360.0);
        let quarters = (by / 90.0).round();
        if (by - quarters * 90.0).abs() > 1e-6 {
            // Any other angle needs shapes that can turn freely.
            return Err(crate::edit::Fault::Field(
                "Angles between quarter turns".to_owned(),
            ));
        }
        let motion = Motion::Turn {
            quarters: quarters as u8 % 4,
            around: [x, y],
        };
        self.transform(&[Id(COMPONENT, at)], &[motion], false)
    }
}

#[cfg(test)]
mod tests {
    use super::scientific;

    #[test]
    fn numbers_look_like_altiums() {
        assert_eq!(scientific(270.0), " 2.70000000000000E+0002");
        assert_eq!(scientific(0.0), " 0.00000000000000E+0000");
        assert_eq!(scientific(0.5), " 5.00000000000000E-0001");
    }
}
