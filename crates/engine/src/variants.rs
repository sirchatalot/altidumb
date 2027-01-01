//! Variants of a project: the same board with some parts left out, or with others in their place. They
//! are kept in the project file, in a section for each.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::compile::Netlist;
use crate::project::{Project, decode};
use crate::project_options::Lines;
use crate::{Error, Result};

/// What becomes of a part. Files have the numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fitting {
    #[default]
    Fitted = 0,
    NotFitted = 1,
    Alternate = 2,
}

/// What a variant says about one part. Those that it says nothing about are fitted.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Variation {
    pub designator: String,
    /// The ids of the sheet symbols above the part and its own, as in [`crate::PartInstance`].
    pub id: String,
    pub fitting: Fitting,
    /// The other fields as they are, such as where the alternate part is from.
    #[serde(default)]
    pub rest: String,
}

/// A parameter that a part has another value of.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VariedParameter {
    pub designator: String,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    /// The number of its section, or `None` if it is new.
    pub number: Option<usize>,
    pub name: String,
    pub variations: Vec<Variation>,
    pub parameters: Vec<VariedParameter>,
}

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut fields = text.split('|');
    fields.find_map(|f| f.strip_prefix(name)?.strip_prefix('='))
}

impl Variation {
    fn parse(text: &str) -> Self {
        let kind = field(text, "Kind").map(str::trim);
        let known = ["Designator=", "UniqueId=", "Kind="];
        let rest = text
            .split('|')
            .filter(|f| !known.iter().any(|k| f.starts_with(k)));
        Self {
            designator: field(text, "Designator").unwrap_or_default().to_owned(),
            id: field(text, "UniqueId").unwrap_or_default().to_owned(),
            fitting: match kind {
                Some("1") => Fitting::NotFitted,
                Some("2") => Fitting::Alternate,
                _ => Fitting::Fitted,
            },
            rest: rest.collect::<Vec<_>>().join("|"),
        }
    }

    fn write(&self) -> String {
        // Altium writes the field for the alternate part even if there is none.
        let rest = match self.rest.as_str() {
            "" => "AlternatePart= ",
            rest => rest,
        };
        let kind = self.fitting as u8;
        let (designator, id) = (&self.designator, &self.id);
        format!("Designator={designator}|UniqueId={id}|Kind={kind}|{rest}")
    }
}

impl Variant {
    fn variation(&self, designator: &str, id: &str) -> Option<&Variation> {
        let by_id = |v: &&Variation| !id.is_empty() && v.id.eq_ignore_ascii_case(id);
        // Only fall back to matching by designator when either side has no UniqueId, so swapping
        // designators during reannotation never binds a fitted part to another part's variation (#45).
        let by_name = |v: &&Variation| {
            (id.is_empty() || v.id.is_empty()) && v.designator.eq_ignore_ascii_case(designator)
        };
        let mut all = self.variations.iter();
        all.clone().find(by_id).or_else(|| all.find(by_name))
    }

    /// Whether a component of a board isn't fitted.
    pub fn leaves_out(&self, designator: &str, component: &altium::pcb::Component) -> bool {
        let id = component.source_unique_id.as_deref().unwrap_or_default();
        self.fitting(designator, id) == Fitting::NotFitted
    }

    pub fn fitting(&self, designator: &str, id: &str) -> Fitting {
        let variation = self.variation(designator, id);
        variation.map_or(Fitting::Fitted, |v| v.fitting)
    }

    /// The value of a part's parameter, if this variant has another. A value like `=Voltage` stands for
    /// that of another parameter, here or on the sheet.
    pub fn parameter(&self, designator: &str, name: &str) -> Option<&str> {
        let own = |name: &str| {
            let mut all = self.parameters.iter();
            let is_it = |p: &&VariedParameter| {
                p.designator.eq_ignore_ascii_case(designator) && p.name.eq_ignore_ascii_case(name)
            };
            all.find(is_it).map(|p| p.value.as_str())
        };
        let value = own(name)?;
        let target = value.strip_prefix('=').and_then(|name| own(name.trim()));
        Some(target.unwrap_or(value).trim())
    }

    /// A field about the alternate part, such as `AltLibLink_Footprint`.
    pub fn alternate(&self, designator: &str, id: &str, name: &str) -> Option<&str> {
        let variation = self.variation(designator, id)?;
        let is_other = variation.fitting == Fitting::Alternate;
        let value = field(&variation.rest, name).map(str::trim);
        value.filter(|v| is_other && !v.is_empty())
    }
}

/// The number of a section such as `[ProjectVariant2]`.
fn number(title: &[u8]) -> Option<usize> {
    let title = std::str::from_utf8(title).ok()?.to_ascii_lowercase();
    title.strip_prefix("projectvariant")?.parse().ok()
}

/// Whether a line is one of those that are written anew for a variant that has changed.
fn is_listed(key: &str) -> bool {
    let words = ["Variation", "ParamVariation", "ParamDesignator"];
    let counts = ["VariationCount", "ParamVariationCount"];
    let is_numbered = |word: &str| {
        let number = key.strip_prefix(word);
        number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    counts.contains(&key) || words.iter().any(|w| is_numbered(w))
}

/// Reads the variants of a project file, in its order.
pub(crate) fn read(text: &str) -> Vec<Variant> {
    let mut found: Vec<Variant> = Vec::new();
    let mut here = false;
    for line in text.lines().map(|l| l.trim_start_matches('\u{feff}')) {
        let trimmed = line.trim();
        if let Some(title) = trimmed.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let number = number(title.as_bytes());
            here = number.is_some();
            found.extend(number.map(|number| Variant {
                number: Some(number),
                ..Variant::default()
            }));
        }
        let Some((key, value)) = line.split_once('=').filter(|_| here) else {
            continue;
        };
        let Some(variant) = found.last_mut() else {
            continue;
        };
        let key = key.trim();
        if key == "Description" {
            value.trim().clone_into(&mut variant.name);
        } else if key.starts_with("Variation") && is_listed(key) && key != "VariationCount" {
            variant.variations.push(Variation::parse(value));
        } else if key.starts_with("ParamVariation")
            && is_listed(key)
            && key != "ParamVariationCount"
        {
            // A value can contain anything but the start of another field.
            let (name, value) = value.split_once("|VariantValue=").unwrap_or((value, ""));
            let name = name.strip_prefix("ParameterName=").unwrap_or(name);
            variant.parameters.push(VariedParameter {
                designator: String::new(),
                name: name.to_owned(),
                value: value.to_owned(),
            });
        } else if key.starts_with("ParamDesignator") && is_listed(key) {
            // It comes right after what it is about.
            if let Some(parameter) = variant.parameters.last_mut() {
                value.trim().clone_into(&mut parameter.designator);
            }
        }
    }
    found
}

impl Project {
    /// Writes variants into a project file. The version before goes to `History`.
    pub fn save_variants(path: &Path, variants: &[Variant]) -> Result<()> {
        let bytes = std::fs::read(path)?;
        let changed = with_variants(&bytes, variants)?;
        if changed != bytes {
            let same = |a: &Variant, b: &Variant| {
                (&a.name, &a.variations.len(), &a.parameters)
                    == (&b.name, &b.variations.len(), &b.parameters)
            };
            let now = Self::parse(path, &decode(&changed))?.variants;
            let is_right =
                now.len() == variants.len() && now.iter().zip(variants).all(|(a, b)| same(a, b));
            if !is_right {
                return Err(Error::Setting);
            }
            crate::save::replace(path, &changed)?;
        }
        Ok(())
    }
}

/// The file with other variants. Those that are as they were keep their lines.
fn with_variants(bytes: &[u8], new: &[Variant]) -> Result<Vec<u8>> {
    let old = read(&decode(bytes));
    let mut file = Lines::of(bytes);
    let of = |n: usize| move |title: &[u8]| number(title) == Some(n);
    for variant in new {
        let is_bad = |text: &str| text.contains(['|', '\r', '\n']);
        let designators = variant.variations.iter().map(|v| &v.designator);
        let names = variant
            .parameters
            .iter()
            .flat_map(|p| [&p.name, &p.designator]);
        if variant.name.trim().is_empty() || designators.chain(names).any(|t| is_bad(t)) {
            return Err(Error::Setting);
        }
        let before = old
            .iter()
            .find(|o| variant.number.is_some() && o.number == variant.number);
        if before == Some(variant) {
            continue;
        }
        let number = match variant.number.filter(|_| before.is_some()) {
            Some(number) => number,
            None => add(&mut file)?,
        };
        let lines = file.section(of(number)).ok_or(Error::Setting)?;
        file.set_in(lines, "Description", variant.name.trim())?;
        let lines = file.section(of(number)).ok_or(Error::Setting)?;
        let key = |line: &[u8]| {
            let at = line.iter().position(|b| *b == b'=')?;
            std::str::from_utf8(&line[..at]).ok().map(str::to_owned)
        };
        let listed: Vec<usize> = lines
            .clone()
            .filter(|&i| key(file.text(i)).is_some_and(|k| is_listed(&k)))
            .collect();
        // Where they were, or at the end of the section.
        let last = lines.clone().rev().find(|&i| !file.text(i).is_empty());
        let at = listed.first().copied();
        let at = at.unwrap_or(last.map_or(lines.start, |i| i + 1));
        for i in listed.iter().rev() {
            file.lines.remove(*i);
        }
        let mut written = vec![file.line("VariationCount", &variant.variations.len().to_string())?];
        for (i, variation) in variant.variations.iter().enumerate() {
            written.push(file.line(&format!("Variation{}", i + 1), &variation.write())?);
        }
        for (i, p) in variant.parameters.iter().enumerate() {
            let text = format!("ParameterName={}|VariantValue={}", p.name, p.value);
            written.push(file.line(&format!("ParamVariation{}", i + 1), &text)?);
            written.push(file.line(&format!("ParamDesignator{}", i + 1), &p.designator)?);
        }
        written.push(file.line("ParamVariationCount", &variant.parameters.len().to_string())?);
        file.lines.splice(at..at, written);
    }
    let kept = |n: usize| new.iter().any(|v| v.number == Some(n));
    for gone in old.iter().filter_map(|v| v.number).filter(|n| !kept(*n)) {
        if let Some(lines) = file.section(of(gone)) {
            file.lines.drain(lines.start - 1..lines.end);
        }
    }
    renumber(&mut file);
    Ok(file.lines.concat())
}

/// Starts a variant after the last one, or after the documents. Returns its number.
fn add(file: &mut Lines) -> Result<usize> {
    let count = file.lines.len();
    let all: Vec<usize> = (0..count).filter_map(|i| number(file.title(i)?)).collect();
    let next = all.iter().max().map_or(1, |n| n + 1);
    let is_document = |title: &[u8]| {
        let title = title.to_ascii_lowercase();
        let digits = title.strip_prefix(b"document");
        digits.is_some_and(|d| !d.is_empty() && d.iter().all(u8::is_ascii_digit))
    };
    let mut titles = (0..count).rev();
    let last = titles.find(|&i| {
        let title = file.title(i);
        title.is_some_and(|t| {
            if all.is_empty() {
                is_document(t)
            } else {
                number(t).is_some()
            }
        })
    });
    let after = last.map_or(count, |last| {
        (last + 1..count)
            .find(|&i| file.title(i).is_some())
            .unwrap_or(count)
    });
    let at = file.add_section(&format!("ProjectVariant{next}"), after);
    let mut lines = Vec::new();
    for (key, value) in [
        ("UniqueID", guid()),
        ("Description", "Variant".to_owned()),
        ("AllowFabrication", "0".to_owned()),
        ("ParameterCount", "0".to_owned()),
    ] {
        lines.push(file.line(key, &value)?);
    }
    if at < file.lines.len() {
        lines.push(file.line("", "")?[1..].to_vec());
    }
    file.lines.splice(at..at, lines);
    Ok(next)
}

/// Sections are counted from 1 without gaps, or those after one would be lost.
fn renumber(file: &mut Lines) {
    let mut next = 1;
    for i in 0..file.lines.len() {
        let Some(old) = file.title(i).and_then(number) else {
            continue;
        };
        if old != next {
            let line = String::from_utf8_lossy(&file.lines[i]).into_owned();
            let line = line.replacen(&format!("{old}]"), &format!("{next}]"), 1);
            file.lines[i] = line.into_bytes();
        }
        next += 1;
    }
}

/// A new id in the form that these files have, such as `3C1A...-....`.
fn guid() -> String {
    let mut letters = String::new();
    while letters.len() < 32 {
        for c in crate::symbol::unique_id().bytes() {
            // Letters from A to P are the sixteen digits, and others are left out.
            if (b'A'..=b'P').contains(&c) && letters.len() < 32 {
                letters.push(char::from_digit(u32::from(c - b'A'), 16).unwrap_or('0'));
            }
        }
    }
    let upper = letters.to_uppercase();
    let parts = [
        &upper[..8],
        &upper[8..12],
        &upper[12..16],
        &upper[16..20],
        &upper[20..],
    ];
    parts.join("-")
}

/// The parts on a sheet that a variant leaves out wherever the sheet is used, by their object numbers.
pub fn left_out(netlist: &Netlist, variant: &Variant, sheet: &Path) -> Vec<u32> {
    let mut found: BTreeMap<u32, bool> = BTreeMap::new();
    for part in &netlist.parts {
        let document = netlist.sheets[part.sheet].document;
        if netlist.documents[document].0 == sheet {
            let is_out = variant.fitting(&part.designator, &part.id) == Fitting::NotFitted;
            *found.entry(part.object).or_insert(true) &= is_out;
        }
    }
    let left_out = found.into_iter().filter(|(_, is_out)| *is_out);
    left_out.map(|(object, _)| object).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reannotated_designator_swap_preserves_variant_fittings_by_unique_id() {
        // R1 (ID_1) was fitted; R2 (ID_2) was NotFitted. After reannotation swaps their designators,
        // ID_1 (now R2) must stay Fitted and ID_2 (now R1) must stay NotFitted (#45).
        let variant = Variant {
            number: Some(1),
            name: "NoPop".to_owned(),
            variations: vec![Variation {
                designator: "R2".to_owned(),
                id: "ID_2".to_owned(),
                fitting: Fitting::NotFitted,
                rest: String::new(),
            }],
            parameters: Vec::new(),
        };
        assert_eq!(variant.fitting("R2", "ID_1"), Fitting::Fitted);
        assert_eq!(variant.fitting("R1", "ID_2"), Fitting::NotFitted);
        // Fallback by designator still works when a component lacks a UniqueId.
        assert_eq!(variant.fitting("R2", ""), Fitting::NotFitted);
    }
}
