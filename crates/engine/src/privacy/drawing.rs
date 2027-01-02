//! Draftsman drawings, which are one packed XML text. Each element with a text is a field.

use altium_io::Package;
use altium_io::xml::Element;
use base64::Engine as _;

use super::{Personal, Search, clean};

/// What is in a drawing, or `None` if these bytes are something else.
pub fn open(bytes: &[u8]) -> Option<Package> {
    // Packed files never start like this, and other kinds of files always do.
    let is_other = bytes.starts_with(&super::compound::MAGIC)
        || bytes.first().is_none_or(u8::is_ascii_graphic);
    if is_other {
        None
    } else {
        Package::open(bytes.to_vec()).ok()
    }
}

/// What an element calls its text: its own name, or that of the parameter that it is the value of.
fn parameter_of(element: &Element) -> Option<String> {
    let name = element.at("Name").or_else(|| element.at("ParameterName"))?;
    (element.at("Value").is_some()).then(|| name.text())
}

pub fn search(search: &mut Search, package: &Package) {
    for stream in package.contents().streams.values() {
        let element = std::str::from_utf8(stream).ok().and_then(Element::parse);
        if let Some(element) = element {
            look(search, &element, None, element.local());
        }
    }
}

fn look(search: &mut Search, element: &Element, parameter: Option<&str>, place: &str) {
    let text = element.text();
    if !text.trim().is_empty() {
        let name = element.local();
        if name == "LastUpdate" && !text.starts_with("0001") {
            search.add(Personal::Time, &text, place);
        }
        if let Some(picture) = picture(&text) {
            search.picture(&picture, place);
            return;
        }
        search.field(name, &text, parameter, place);
    }
    let own = parameter_of(element);
    for child in element.children() {
        look(search, child, own.as_deref(), place);
    }
}

/// Pictures are numbers in letters. Theirs begin in one of two ways.
fn picture(text: &str) -> Option<Vec<u8>> {
    let is_picture = text.starts_with("iVBOR") || text.starts_with("/9j/");
    is_picture.then(|| {
        base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .ok()
    })?
}

/// Takes out what was chosen, and packs the rest again.
pub fn cleaned(cleaner: &clean::Cleaner, mut package: Package) -> Option<Vec<u8>> {
    let mut changed = Vec::new();
    for (path, stream) in &package.contents().streams {
        let Some(mut element) = std::str::from_utf8(stream).ok().and_then(Element::parse) else {
            continue;
        };
        let before = element.to_string();
        change(cleaner, &mut element, None);
        let after = element.to_string();
        if before != after {
            changed.push((path.clone(), after.into_bytes()));
        }
    }
    for (path, stream) in changed {
        package.put(&path, Some(stream));
    }
    package.save().ok()
}

fn change(cleaner: &clean::Cleaner, element: &mut Element, parameter: Option<&str>) {
    let text = element.text();
    if !text.trim().is_empty() {
        let name = element.local().to_owned();
        if name == "LastUpdate" && cleaner.has(Personal::Time) {
            element.set_text(clean::NO_TIME);
        } else if let Some(mut picture) = picture(&text) {
            cleaner.pictures(&mut picture);
            element.set_text(&base64::engine::general_purpose::STANDARD.encode(picture));
        } else if let Some(new) = cleaner.text(
            parameter.filter(|_| name == "Value").unwrap_or(&name),
            &text,
        ) {
            element.set_text(&new);
        }
    }
    let own = parameter_of(element);
    for child in element.children_mut() {
        change(cleaner, child, own.as_deref());
    }
}
