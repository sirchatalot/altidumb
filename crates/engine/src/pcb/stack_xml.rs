//! The layer stack as newer versions of the Layer Stack Manager keep it: XML, compressed and written
//! as text. Only what is about layers is changed, and everything else stays as it is.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::stack::{LayerKind, StackLayer};
use crate::edit::Fault;
use crate::footprint::mil;
use crate::library::Outcomes;

const UNREADABLE: Fault = Fault::Stack("its details are in a form that isn't known");

/// Which kind of layer it is. That of planes is from the notes on this format in
/// github.com/gsuberland/altium_js, because no sample has any.
fn type_of(kind: LayerKind) -> Option<&'static str> {
    Some(match kind {
        LayerKind::Signal => "f4eccd87-2cfb-4f37-be50-4f3a272b4d01",
        LayerKind::Plane => "f59fab94-c5ed-467d-94cd-f60a323c5d5b",
        LayerKind::Dielectric => "92b02d5e-8d69-48a8-880e-ac4b77db099d",
        LayerKind::Core => "136c62ef-1fa6-4897-ae71-7e797b632b92",
        LayerKind::Prepreg => "1a79611a-039d-4d40-a204-53c26c50f8b5",
        _ => return None,
    })
}

pub fn unpack(data: &str) -> Option<String> {
    let packed = STANDARD.decode(data.trim()).ok()?;
    let mut text = String::new();
    let mut reader = flate2::read::ZlibDecoder::new(&packed[..]);
    reader.read_to_string(&mut text).ok()?;
    Some(text)
}

fn pack(text: &str) -> Option<String> {
    let mut writer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    writer.write_all(text.as_bytes()).ok()?;
    Some(STANDARD.encode(writer.finish().ok()?))
}

/// An id as the XML has it: `{ABC}` is `abc`.
pub fn plain(guid: &str) -> String {
    guid.trim_matches(['{', '}']).to_ascii_lowercase()
}

/// How long signals take on each layer that has an impedance, by its id: picoseconds for each mil.
pub fn delays(text: &str) -> BTreeMap<String, f64> {
    let lines = text.split("<TransmissionLine ").skip(1);
    let delay = |line: &str| {
        let line = format!(" {line}");
        let id = line[attribute(&line, "LayerId")?].to_ascii_lowercase();
        let time = &line[attribute(&line, "TP")?];
        // Nanoseconds for each meter.
        let time: f64 = time.strip_suffix("ns/m")?.trim().parse().ok()?;
        Some((id, time * 0.0254))
    };
    lines.filter_map(delay).collect()
}

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// Where the value of an attribute is.
fn attribute(tag: &str, name: &str) -> Option<std::ops::Range<usize>> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = start + tag[start..].find('"')?;
    Some(start..end)
}

/// Changes the XML to another stack, with the id of each layer. `gone` are the ids of those that
/// aren't there any more. `None` if nothing changes.
pub fn update(
    data: &str,
    stack: &[(&StackLayer, String)],
    gone: &[String],
) -> Outcomes<Option<String>> {
    let text = unpack(data).ok_or(UNREADABLE)?;
    // Boards with flexible parts have several stacks.
    let whole = |tag: &str| match text.matches(tag).count() {
        1 => text.find(tag),
        _ => None,
    };
    let (Some(start), Some(end)) = (whole("<Layers>"), whole("</Layers>")) else {
        return Err(UNREADABLE);
    };
    let start = start + "<Layers>".len();
    let list = text.get(start..end).ok_or(UNREADABLE)?;
    // Each layer begins with the space in front of it.
    const CLOSE: &str = "</Layer>";
    let mut rest = list;
    let mut old: Vec<(String, &str)> = Vec::new();
    while let Some(end) = rest.find(CLOSE) {
        let (layer, after) = rest.split_at(end + CLOSE.len());
        let id = attribute(layer, "Id").ok_or(UNREADABLE)?;
        old.push((layer[id].to_ascii_lowercase(), layer));
        rest = after;
    }
    // Paste isn't in there.
    let layers = stack.iter().filter(|(l, _)| l.kind != LayerKind::Paste);
    let layers: Vec<_> = layers.map(|(layer, guid)| (*layer, plain(guid))).collect();
    let gone: Vec<_> = gone.iter().map(|g| plain(g)).collect();
    let find = |id: &String| layers.iter().find(|l| l.1 == *id);
    let own: Vec<_> = old
        .iter()
        .map(|o| &o.0)
        .filter(|id| find(id).is_some())
        .collect();
    let is_same = own.iter().copied().eq(layers.iter().map(|l| &l.1));
    let mut new = String::new();
    let is_same = is_same && !old.iter().any(|o| gone.contains(&o.0));
    if is_same {
        // Layers that the lists don't have can stay. One sample has some.
        for (id, own) in &old {
            match find(id) {
                Some((layer, _)) => new += &changed(own, layer)?,
                None => new += own,
            }
        }
    } else {
        if !old
            .iter()
            .all(|o| find(&o.0).is_some() || gone.contains(&o.0))
        {
            return Err(Fault::Stack(
                "the file describes it in two ways that don't agree",
            ));
        }
        for (layer, id) in &layers {
            match old.iter().find(|o| o.0 == *id) {
                Some((_, own)) => new += &changed(own, layer)?,
                None => new += &made(layer, id)?,
            }
        }
    }
    new += rest;
    let mut after = text[end..].to_owned();
    if gone
        .iter()
        .any(|id| after.to_ascii_lowercase().contains(id))
    {
        return Err(Fault::Stack(
            "an impedance profile or a kind of via needs a layer that is gone",
        ));
    }
    if !is_same {
        name_spans(&mut after, stack);
    }
    let new = [&text[..start], &new, &after].concat();
    if new == text {
        return Ok(None);
    }
    pack(&new).map(Some).ok_or(UNREADABLE)
}

/// Kinds of vias are named after the layers they join, such as `Thru 1:4`.
fn name_spans(text: &mut String, stack: &[(&StackLayer, String)]) {
    let copper: Vec<_> = stack.iter().filter(|(l, _)| l.kind.is_copper()).collect();
    let mut at = 0;
    while let Some(found) = text[at..].find("<ViaSpan ") {
        let start = at + found;
        let Some(length) = text[start..].find('>') else {
            return;
        };
        let mut tag = text[start..start + length].to_owned();
        let number = |name: &str| {
            let id = tag[attribute(&tag, name)?].to_ascii_lowercase();
            copper
                .iter()
                .position(|(_, guid)| plain(guid) == id)
                .map(|i| i + 1)
        };
        let ends = number("StartLayerId").zip(number("StopLayerId"));
        if let (Some((from, to)), Some(name)) = (ends, attribute(&tag, "AutoName"))
            && let Some((kind, _)) = tag[name.clone()].rsplit_once(' ')
        {
            let new = format!("{kind} {from}:{to}");
            tag.replace_range(name, &new);
        }
        text.replace_range(start..start + length, &tag);
        at = start + tag.len();
    }
}

/// A length in mils, from text with any of the units that are in there.
fn mils(text: &str) -> Option<f64> {
    let text = text.trim();
    let end = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let value: f64 = text[..end].parse().ok()?;
    Some(match &text[end..] {
        "mil" => value,
        "um" => value / 25.4,
        "mm" => value / 0.0254,
        "in" => value * 1000.0,
        _ => return None,
    })
}

/// Where the value of a property is, and its whole tag.
fn property(layer: &str, name: &str) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    let start = layer.find(&format!("<Property Name=\"{name}\" "))?;
    let value = start + layer[start..].find('>')? + 1;
    let end = value + layer[value..].find("</Property>")?;
    Some((value..end, start..end + "</Property>".len()))
}

/// What copper of a thickness in mils weighs. An ounce on a square foot is 1.378 mil.
fn weight(thickness: f64) -> String {
    let ounces = thickness / 1.378;
    let usual = (ounces * 4.0).round() / 4.0;
    // The usual weights are said to be 1.4 mil for an ounce, or 35 um.
    let is_usual = usual > 0.0 && (ounces / usual - 1.0).abs() < 0.03;
    let ounces = if is_usual {
        usual
    } else {
        (ounces * 100.0).round() / 100.0
    };
    format!("{ounces}oz")
}

/// A layer that was there already.
fn changed(own: &str, layer: &StackLayer) -> Outcomes<String> {
    let mut text = own.to_owned();
    let name = attribute(&text, "Name").ok_or(UNREADABLE)?;
    let wanted = escaped(&layer.name);
    if text[name.clone()] != wanted {
        text.replace_range(name, &wanted);
    }
    let set = |text: &mut String,
               name: &str,
               value: Option<f64>,
               read: fn(&str) -> Option<f64>,
               new: String| {
        let Some((place, _)) = property(text, name) else {
            return;
        };
        // The other lists of layers say 0.4mil for the 0.01mm here.
        let rounded = |old: f64| {
            if name == "Thickness" {
                (old * 10.0).round() / 10.0
            } else {
                old
            }
        };
        let is_near = |v: f64, old: f64| (v - old).abs() < 0.0006;
        let is_same = |old: f64| value.is_none_or(|v| is_near(v, old) || is_near(v, rounded(old)));
        if !read(&text[place.clone()]).is_some_and(is_same) {
            text.replace_range(place, &new);
        }
    };
    let plain_number = |text: &str| text.trim().parse().ok();
    let old = property(&text, "Thickness").map(|(place, _)| text[place].to_owned());
    let thickness = layer.thickness.map(mil).unwrap_or_default();
    set(&mut text, "Thickness", layer.thickness, mils, thickness);
    let new = property(&text, "Thickness").map(|(place, _)| &text[place]);
    if new != old.as_deref()
        && let Some(thickness) = layer.thickness
        && let Some((place, _)) = property(&text, "Weight")
    {
        text.replace_range(place, &weight(thickness));
    }
    let pullback = layer.pullback.map(mil).unwrap_or_default();
    set(
        &mut text,
        "PullbackDistance",
        layer.pullback,
        mils,
        pullback,
    );
    let number = |v: Option<f64>| v.unwrap_or_default().to_string();
    set(
        &mut text,
        "DielectricConstant",
        layer.constant,
        plain_number,
        number(layer.constant),
    );
    set(
        &mut text,
        "LossTangent",
        layer.loss,
        plain_number,
        number(layer.loss),
    );
    if let Some(kind) = type_of(layer.kind)
        && let Some(place) = attribute(&text, "TypeId")
        && !text[place.clone()].eq_ignore_ascii_case(kind)
    {
        text.replace_range(place, kind);
    }
    if let (Some(material), Some((place, tag))) = (&layer.material, property(&text, "Material")) {
        // It can refer to an entry of a library, such as `<id>:PP-006`.
        let old = text[place]
            .rsplit(':')
            .next()
            .unwrap_or_default()
            .to_owned();
        let new = escaped(material);
        if old != new && !layer.kind.is_copper() {
            text.replace_range(
                tag,
                &format!("<Property Name=\"Material\" Type=\"String\">{new}</Property>"),
            );
            // What is said about the old material isn't true for the new one.
            while let Some(start) = text.find("<Property Name=\"Material.") {
                let from = text[..start].trim_end().len();
                let Some(end) = text[start..].find("</Property>") else {
                    break;
                };
                text.replace_range(from..start + end + "</Property>".len(), "");
            }
        }
    }
    Ok(text)
}

/// A layer that wasn't there.
fn made(layer: &StackLayer, id: &str) -> Outcomes<String> {
    let kind = type_of(layer.kind);
    let kind = kind.ok_or(UNREADABLE)?;
    let mut lines = vec![
        format!(
            "<Layer Id=\"{id}\" TypeId=\"{kind}\" Name=\"{}\" IsShared=\"True\">",
            escaped(&layer.name)
        ),
        "  <Properties>".to_owned(),
    ];
    let mut add = |name: &str, form: &str, value: String| {
        lines.push(format!(
            "    <Property Name=\"{name}\" Type=\"{form}\">{value}</Property>"
        ));
    };
    if let Some(thickness) = layer.thickness {
        add("Thickness", "LengthValue", mil(thickness));
    }
    if layer.kind.is_copper() {
        add("CopperOrientation", "Int32", "0".to_owned());
    }
    if let Some(pullback) = layer.pullback {
        add("PullbackDistance", "LengthValue", mil(pullback));
    }
    if let Some(material) = layer.material.as_ref().filter(|_| !layer.kind.is_copper()) {
        add("Material", "String", escaped(material));
    }
    if let Some(constant) = layer.constant {
        add(
            "DielectricConstant",
            "DimensionlessValue",
            constant.to_string(),
        );
    }
    if let Some(loss) = layer.loss {
        add("LossTangent", "DimensionlessValue", loss.to_string());
    }
    lines.push("  </Properties>".to_owned());
    lines.push("</Layer>".to_owned());
    Ok(lines.iter().map(|l| format!("\r\n          {l}")).collect())
}
