//! Reads and changes the fields of schematic text records the way Altium writes them: zeros are
//! left out, lengths are split in two, and fields keep to a fixed order.

use altium_io::Params;

use super::pin::{UNIT, split};

/// The order in which Altium writes fields, from the records of the sample libraries.
const ORDER: &[&str] = &[
    "RECORD",
    "OWNERINDEX",
    "ISNOTACCESIBLE",
    "INDEXINSHEET",
    "OWNERPARTID",
    "OWNERPARTDISPLAYMODE",
    "SIDE",
    "DISTANCEFROMTOP",
    "SYMBOL",
    "STYLE",
    "IOTYPE",
    "SHOWNETNAME",
    "WIDTH",
    "WIDTH_FRAC",
    "LOCATION.X",
    "LOCATION.X_FRAC",
    "LOCATION.Y",
    "LOCATION.Y_FRAC",
    "CORNER.X",
    "CORNER.X_FRAC",
    "CORNER.Y",
    "CORNER.Y_FRAC",
    "CORNERXRADIUS",
    "CORNERXRADIUS_FRAC",
    "CORNERYRADIUS",
    "CORNERYRADIUS_FRAC",
    "SCALEFACTOR",
    "SCALEFACTOR_FRAC",
    "XSIZE",
    "XSIZE_FRAC",
    "YSIZE",
    "YSIZE_FRAC",
    "RADIUS",
    "RADIUS_FRAC",
    "SECONDARYRADIUS",
    "SECONDARYRADIUS_FRAC",
    "ORIENTATION",
    "JUSTIFICATION",
    "LINEWIDTH",
    "LINESTYLE",
    "STARTLINESHAPE",
    "ENDLINESHAPE",
    "LINESHAPESIZE",
    "STARTANGLE",
    "ENDANGLE",
    "ISMIRRORED",
    "COLOR",
    "AREACOLOR",
    "TEXTCOLOR",
    "FONTID",
    "ISSOLID",
    "TRANSPARENT",
    "SHOWBORDER",
    "ISHIDDEN",
    "ALIGNMENT",
    "WORDWRAP",
    "CLIPTORECT",
    "LOCATIONCOUNT",
    "TEXT",
    "NAME",
    "READONLYSTATE",
    "TEXTMARGIN",
    "TEXTMARGIN_FRAC",
    "UNIQUEID",
    "NOTAUTOPOSITION",
];

/// A field's place in [`ORDER`]. The points of a line, `X1`, `X1_Frac`, `Y1` and so on, follow
/// their count in turn.
fn rank(key: &str) -> Option<(usize, u32)> {
    let key = key.to_ascii_uppercase();
    let place = |key: &str| ORDER.iter().position(|k| *k == key);
    if let Some(place) = place(&key) {
        return Some((place, 0));
    }
    let (point, fraction) = key.strip_suffix("_FRAC").map_or((&*key, 0), |k| (k, 1));
    let (axis, number) = match point.strip_prefix('X') {
        Some(number) => (0, number),
        None => (2, point.strip_prefix('Y')?),
    };
    Some((
        place("LOCATIONCOUNT")?,
        number.parse::<u32>().ok()? * 4 + axis + fraction,
    ))
}

/// Sets a field, placing a new one where Altium would. Follows the record's use of capitals.
pub fn set(params: &mut Params, key: &str, value: &str) {
    let key = if params.uses_capitals() {
        key.to_uppercase()
    } else {
        key.to_owned()
    };
    let before = match (params.has(&key), rank(&key)) {
        (false, Some(rank_of_key)) => {
            let later = |k: &String| rank(k).is_some_and(|r| r > rank_of_key);
            params.keys().find(later)
        }
        _ => None,
    };
    match before {
        Some(next) => params.insert_before(&next, &key, value),
        None => params.set(&key, value),
    }
}

pub fn int(params: &Params, key: &str) -> i32 {
    params
        .get(key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

/// How many of something a record says it has: never more than it has fields, as each needs one. Use this for every loop
/// over such a count, because a damaged file can say that there are billions.
pub fn count(params: &Params, key: &str) -> i32 {
    let most = i32::try_from(params.keys().count()).unwrap_or(i32::MAX);
    int(params, key).clamp(0, most)
}

/// Sets a number, or removes the field for 0.
pub fn set_int(params: &mut Params, key: &str, value: i32) {
    if value == 0 {
        params.remove(key);
    } else {
        set(params, key, &value.to_string());
    }
}

pub fn flag(params: &Params, key: &str) -> bool {
    params.get(key).is_some_and(|v| v.eq_ignore_ascii_case("T"))
}

pub fn set_flag(params: &mut Params, key: &str, on: bool) {
    if on {
        set(params, key, "T");
    } else {
        // Some records have a flag twice.
        while params.remove(key) {}
    }
}

/// Places are never further out, which is 107 inches, so that the distance between two always fits. The largest sheets
/// have 65 inches.
pub const FURTHEST: i32 = (1 << 30) - 1;

/// A length in 1/10000 mil, put together from its two fields.
pub fn length(params: &Params, key: &str) -> i32 {
    let units = int(params, key).saturating_mul(UNIT);
    let length = units.saturating_add(int(params, &fraction_of(key)));
    length.clamp(-FURTHEST, FURTHEST)
}

pub fn set_length(params: &mut Params, key: &str, value: i32) {
    let (units, rest) = split(value);
    set_int(params, key, units);
    set_int(params, &fraction_of(key), rest);
}

fn fraction_of(key: &str) -> String {
    format!("{key}_Frac")
}

pub fn angle(params: &Params, key: &str) -> f64 {
    params
        .get(key)
        .and_then(|v| v.trim().parse().ok())
        .filter(|v: &f64| v.is_finite())
        .unwrap_or(0.0)
}

pub fn set_angle(params: &mut Params, key: &str, degrees: f64) {
    if degrees.abs() < 0.0005 {
        params.remove(key);
    } else {
        set(params, key, &format!("{degrees:.3}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(text: &str, change: impl Fn(&mut Params)) -> String {
        let mut params = Params::parse(text.as_bytes());
        change(&mut params);
        String::from_utf8(params.to_bytes()).unwrap()
    }

    #[test]
    fn new_fields_go_where_altium_puts_them() {
        let line = "|RECORD=13|OwnerPartId=1|Location.X=7|Corner.X=5|LineWidth=1|Color=128\0";
        assert_eq!(
            after(line, |p| set_length(p, "Location.Y", -1_250_000)),
            "|RECORD=13|OwnerPartId=1|Location.X=7|Location.Y=-12|Location.Y_Frac=-50000\
             |Corner.X=5|LineWidth=1|Color=128\0"
        );
    }

    #[test]
    fn zeros_are_left_out() {
        let record = "|RECORD=12|Location.X=7|Location.X_Frac=5|Radius=5|StartAngle=90.000\0";
        let changed = after(record, |p| {
            set_length(p, "Location.X", 0);
            set_angle(p, "StartAngle", 0.0);
            set_angle(p, "EndAngle", 45.0);
        });
        assert_eq!(changed, "|RECORD=12|Radius=5|EndAngle=45.000\0");
    }

    #[test]
    fn capitals_are_followed() {
        let changed = after("|RECORD=4|COLOR=1|TEXT=a\0", |p| {
            set_flag(p, "IsHidden", true)
        });
        assert_eq!(changed, "|RECORD=4|COLOR=1|ISHIDDEN=T|TEXT=a\0");
        let twice = "|RECORD=41|ISHIDDEN=T|TEXT=a|ISHIDDEN=T\0";
        assert_eq!(
            after(twice, |p| set_flag(p, "IsHidden", false)),
            "|RECORD=41|TEXT=a\0"
        );
    }
}
