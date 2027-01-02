//! Reshaping symbol and sheet objects by their handles.

use altium_io::Params;

use super::{Item, TextPin, fields};
use crate::align::{self, Unit};
use crate::edit::Fault;
use crate::handles::{self, At};

/// How the handles of a kind of object work.
enum Form {
    /// Points `X1`, `Y1` and so on.
    Path,
    Area,
    /// Two ends.
    Line,
    Arc,
    /// A radius each way.
    Ellipse,
    /// A top left corner and a size.
    Sized,
}

fn form(kind: i32) -> Option<Form> {
    Some(match kind {
        5 | 6 | 7 | 26 | 27 | 218 | 225 => Form::Path,
        10 | 14 | 28 | 30 | 209 => Form::Area,
        13 | 37 => Form::Line,
        9 | 12 => Form::Arc,
        8 | 11 => Form::Ellipse,
        15 | 215 => Form::Sized,
        _ => return None,
    })
}

fn get(params: &Params, x: &str, y: &str) -> At {
    (fields::length(params, x), fields::length(params, y))
}

fn put(params: &mut Params, x: &str, y: &str, at: At) {
    fields::set_length(params, x, at.0);
    fields::set_length(params, y, at.1);
}

/// The names of a path's points. After the fiftieth they change.
fn point_names(index: i32) -> (String, String) {
    let extra = if index > 50 { "E" } else { "" };
    (format!("{extra}X{index}"), format!("{extra}Y{index}"))
}

/// An outline that also says how much space it takes.
pub(super) const BLANKET: i32 = 225;

/// Sets the corners of a blanket from its outline.
pub(crate) fn put_bounds(params: &mut Params) {
    let count = fields::count(params, "LocationCount");
    let points = (1..=count).map(|i| {
        let (x, y) = point_names(i);
        get(params, &x, &y)
    });
    let bounds = points.fold(None, |bounds: Option<(At, At)>, at| {
        let (low, high) = bounds.unwrap_or((at, at));
        Some((
            (low.0.min(at.0), low.1.min(at.1)),
            (high.0.max(at.0), high.1.max(at.1)),
        ))
    });
    if let Some((low, high)) = bounds {
        put(params, PLACE.0, PLACE.1, low);
        put(params, CORNER.0, CORNER.1, high);
    }
}

const PLACE: (&str, &str) = ("Location.X", "Location.Y");
const CORNER: (&str, &str) = ("Corner.X", "Corner.Y");

impl Item {
    /// The object as something to line up. Its bounds are left out if only drawing it tells them.
    pub(crate) fn unit(&self) -> Unit {
        if let Some(pin) = self.pin() {
            // Without its name and number, which reach far into the symbol.
            let pin = TextPin::of(&pin, &self.extras);
            return Unit {
                bounds: align::around(&handles::in_mils(vec![pin.at, pin.end()])),
                ..Unit::at(pin.end(), false)
            };
        }
        let corners = match form(self.kind()) {
            Some(Form::Path | Form::Area | Form::Line | Form::Sized) => self.handles(),
            _ => Vec::new(),
        };
        let place = self.location();
        let anchor = match form(self.kind()) {
            Some(Form::Path) => corners.first().copied().unwrap_or(place),
            _ => place,
        };
        Unit {
            bounds: align::around(&handles::in_mils(corners)),
            ..Unit::at(anchor, false)
        }
    }

    pub fn handles(&self) -> Vec<At> {
        let (Some(params), Some(form)) = (self.params(), form(self.kind())) else {
            return Vec::new();
        };
        let place = get(&params, PLACE.0, PLACE.1);
        let corner = || get(&params, CORNER.0, CORNER.1);
        match form {
            Form::Path => {
                let count = fields::count(&params, "LocationCount")
                    + fields::count(&params, "ExtraLocationCount");
                let names = (1..=count).map(point_names);
                names.map(|(x, y)| get(&params, &x, &y)).collect()
            }
            Form::Area => handles::of_area(place, corner()),
            Form::Line => vec![place, corner()],
            Form::Arc => handles::of_arc(
                place,
                fields::length(&params, "Radius"),
                fields::angle(&params, "StartAngle"),
                fields::angle(&params, "EndAngle"),
            ),
            Form::Ellipse => vec![
                (place.0 + fields::length(&params, "Radius"), place.1),
                (
                    place.0,
                    place.1 + fields::length(&params, "SecondaryRadius"),
                ),
            ],
            Form::Sized => handles::of_area(place, opposite(&params, place)),
        }
    }

    pub fn reshape(&mut self, handle: usize, to: At) -> Result<(), Fault> {
        if handle >= self.handles().len() {
            return Err(Fault::Missing);
        }
        let kind = self.kind();
        let form = form(kind).ok_or(Fault::Missing)?;
        self.change(|params| {
            let place = get(params, PLACE.0, PLACE.1);
            match form {
                Form::Path => {
                    let (x, y) = point_names(handle as i32 + 1);
                    put(params, &x, &y, to);
                    if kind == BLANKET {
                        put_bounds(params);
                    }
                }
                Form::Area => {
                    let corner = get(params, CORNER.0, CORNER.1);
                    let (low, high) = handles::reshape_area(place, corner, handle, to);
                    put(params, PLACE.0, PLACE.1, low);
                    put(params, CORNER.0, CORNER.1, high);
                }
                Form::Line => {
                    let (x, y) = if handle == 0 { PLACE } else { CORNER };
                    put(params, x, y, to);
                }
                Form::Arc => match handle {
                    0 => fields::set_length(params, "Radius", handles::distance(place, to)),
                    1 => fields::set_angle(params, "StartAngle", handles::angle(place, to)),
                    _ => fields::set_angle(params, "EndAngle", handles::angle(place, to)),
                },
                Form::Ellipse if handle == 0 => {
                    fields::set_length(params, "Radius", (to.0 - place.0).abs());
                }
                Form::Ellipse => {
                    fields::set_length(params, "SecondaryRadius", (to.1 - place.1).abs());
                }
                Form::Sized => {
                    let other = opposite(params, place);
                    let (low, high) = handles::reshape_area(place, other, handle, to);
                    put(params, PLACE.0, PLACE.1, (low.0, high.1));
                    put(params, "XSize", "YSize", (high.0 - low.0, high.1 - low.1));
                }
            }
        });
        Ok(())
    }
}

/// The bottom right corner of an object with a size.
fn opposite(params: &Params, place: At) -> At {
    let size = get(params, "XSize", "YSize");
    (place.0 + size.0, place.1 - size.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> Item {
        Item::text(&Params::parse(text.as_bytes()))
    }

    #[test]
    fn a_rectangle_grows_at_its_corner() {
        let mut rectangle = item("|RECORD=14|Location.X=1|Location.Y=2|Corner.X=11|Corner.Y=12\0");
        assert_eq!(rectangle.handles()[4], (1_100_000, 1_200_000));
        rectangle.reshape(4, (1_550_000, 1_300_000)).unwrap();
        let params = rectangle.params().unwrap();
        assert_eq!(params.get("Corner.X").as_deref(), Some("15"));
        assert_eq!(params.get("Corner.X_Frac").as_deref(), Some("50000"));
        assert_eq!(params.get("Location.X").as_deref(), Some("1"));
        assert_eq!(rectangle.reshape(8, (0, 0)), Err(Fault::Missing));
    }

    #[test]
    fn sheet_symbols_grow_down_from_their_top() {
        let mut symbol = item("|RECORD=15|Location.X=10|Location.Y=50|XSize=20|YSize=30\0");
        assert_eq!(symbol.handles()[0], (1_000_000, 2_000_000));
        symbol.reshape(0, (1_000_000, 1_000_000)).unwrap();
        let params = symbol.params().unwrap();
        assert_eq!(params.get("YSize").as_deref(), Some("40"));
        assert_eq!(params.get("Location.Y").as_deref(), Some("50"));
    }
}
