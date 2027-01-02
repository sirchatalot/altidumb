//! Reading and writing plain values in the XML of a drawing.

use altium_io::xml::Element;
use scene::Color;

pub type At = [f64; 2];

pub fn text(element: &Element, path: &str) -> String {
    element.at(path).map(Element::text).unwrap_or_default()
}

pub fn number(element: &Element, path: &str) -> Option<f64> {
    let value: f64 = text(element, path).trim().parse().ok()?;
    value.is_finite().then_some(value)
}

pub fn whole(element: &Element, path: &str) -> Option<i64> {
    text(element, path).trim().parse().ok()
}

pub fn flag(element: &Element, path: &str) -> bool {
    text(element, path) == "true"
}

pub fn point(element: &Element, path: &str) -> Option<At> {
    let at = element.at(path)?;
    Some([number(at, "X")?, number(at, "Y")?])
}

/// Left, bottom, width and height.
pub fn rectangle(element: &Element, path: &str) -> Option<[f64; 4]> {
    let at = element.at(path)?;
    let all = ["X", "Y", "Width", "Height"].map(|name| number(at, name));
    Some([all[0]?, all[1]?, all[2]?, all[3]?])
}

pub fn color(element: &Element, path: &str) -> Option<Color> {
    let at = element.at(path)?;
    let part = |name: &str| whole(at, name).map(|v| v.clamp(0, 255) as u8);
    Some([part("R")?, part("G")?, part("B")?, part("A").unwrap_or(255)])
}

/// A number as .NET writes it, or near enough: the shortest text that is read back as the same.
pub fn written(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}

/// An element with elements in it.
pub fn group(name: &str, inside: Vec<Element<'static>>) -> Element<'static> {
    let mut element = Element::new(name.to_owned());
    for child in inside {
        element.push(child);
    }
    element
}

pub fn leaf(name: &str, value: &str) -> Element<'static> {
    Element::with_text(name.to_owned(), value)
}

pub fn nil(name: &str) -> Element<'static> {
    let mut element = Element::new(name.to_owned());
    element.attributes = " i:nil=\"true\"".into();
    element
}

pub fn xy(name: &str, [x, y]: At) -> Element<'static> {
    group(name, vec![leaf("X", &written(x)), leaf("Y", &written(y))])
}

/// From left, bottom, width and height.
pub fn bounds(name: &str, [x, y, width, height]: [f64; 4]) -> Element<'static> {
    let parts = [("Height", height), ("Width", width), ("X", x), ("Y", y)];
    group(name, parts.map(|(n, v)| leaf(n, &written(v))).to_vec())
}

pub fn paint(name: &str, [r, g, b, a]: Color) -> Element<'static> {
    let parts = [("A", a), ("B", b), ("G", g), ("R", r)];
    group(name, parts.map(|(n, v)| leaf(n, &v.to_string())).to_vec())
}

/// A color that is also there as the light it stands for, as some of Altium's are.
pub fn paint_with_light(name: &str, color: Color) -> Element<'static> {
    let light = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut element = paint(name, color);
    let [r, g, b, a] = color;
    for (name, value) in [
        ("ScA", f32::from(a) / 255.0),
        ("ScB", light(b)),
        ("ScG", light(g)),
        ("ScR", light(r)),
    ] {
        element.push(leaf(name, &value.to_string()));
    }
    element
}

/// Changes a text inside an element, if it has one there.
pub fn set(element: &mut Element<'static>, path: &str, value: &str) -> bool {
    let Some(at) = element.at_mut(path) else {
        return false;
    };
    at.set_text(value);
    true
}

pub fn set_point(element: &mut Element<'static>, path: &str, [x, y]: At) -> bool {
    set(element, &format!("{path}/X"), &written(x))
        && set(element, &format!("{path}/Y"), &written(y))
}

/// Changes what a color is made of, and leaves the names that it has for that.
pub fn set_color(element: &mut Element<'static>, path: &str, color: Color) -> bool {
    let Some(at) = element.at_mut(path) else {
        return false;
    };
    let wanted = paint_with_light("Color", color);
    for part in at.children_mut() {
        if let Some(value) = wanted.at(part.local()).map(Element::text) {
            part.set_text(&value);
        }
    }
    true
}

/// Changes a choice that is there by its name and, in newer files, by its number too. A number that isn't known is
/// left out, because a wrong one would count for more than the name.
pub fn choose(element: &mut Element<'static>, name: &str, value: &str, code: Option<i32>) {
    set(element, name, value);
    let twin = format!("{name}V2");
    match code {
        Some(code) => _ = set(element, &twin, &code.to_string()),
        None => element.remove(|c| c.local() == twin),
    }
}
