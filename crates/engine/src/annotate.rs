//! Numbers the parts of a project.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use altium::sch::Component;
use serde::Deserialize;

use crate::compile::Netlist;
use crate::project::{Options, Order};
use crate::schematic::{designator, parameter};

/// Which parts get other designators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Annotation {
    /// Those with a question mark.
    New,
    /// All of them, counting from one again.
    All,
    /// All of them lose their number.
    Reset,
}

/// New texts for the records of designators, by sheet.
pub type Designators = Vec<(PathBuf, Vec<(u32, String)>)>;

/// Parts that can go into the same component.
type Family = (String, String, String);

struct Part<'a> {
    document: usize,
    record: u32,
    component: &'a Component,
    prefix: String,
    /// As it is now, without the number if it is to get another.
    number: Option<u32>,
}

impl Part<'_> {
    fn family(&self) -> Family {
        let comment = parameter(self.component, "Comment").unwrap_or_default();
        let reference = self.component.lib_reference.clone().unwrap_or_default();
        (self.prefix.to_uppercase(), comment.to_owned(), reference)
    }

    /// Which part of its component it is, for those that have several.
    fn own(&self) -> i32 {
        self.component.current_part_id.max(1)
    }
}

/// Splits a designator into its letters and its number. A question mark stands for no number.
fn split(designator: &str) -> (&str, Option<u32>) {
    let prefix = designator.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?');
    (prefix, designator[prefix.len()..].parse().ok())
}

/// Works out designators without changing anything.
pub fn annotate(options: &Options, netlist: &Netlist, how: Annotation) -> Designators {
    let mut parts = Vec::new();
    // In the order of the hierarchy, with sheets that are used more than once in their first place.
    let mut seen = HashSet::new();
    let order = netlist.sheets.iter().map(|s| s.document);
    for document in order.filter(|d| seen.insert(*d)) {
        let page = &netlist.documents[document].1.pages[0];
        let Some(sheet) = page.content.sheet() else {
            continue;
        };
        let mut components: Vec<_> = sheet.document.components.iter().collect();
        components.sort_by_key(|c| {
            let (x, y) = (c.location.x.to_raw(), c.location.y.to_raw());
            match options.annotation_order {
                Order::UpThenAcross => (x, y),
                Order::DownThenAcross => (x, -y),
                Order::AcrossThenUp => (y, x),
                Order::AcrossThenDown => (-y, x),
            }
        });
        for component in components {
            let named = |p: &&altium::sch::Parameter| p.name.eq_ignore_ascii_case("Designator");
            let own = component.parameters.iter().find(named);
            let record = own.and_then(|p| p.common.source_index);
            let Some(record) = record.and_then(|r| u32::try_from(r).ok()) else {
                continue;
            };
            let text = designator(component);
            let (prefix, number) = split(text);
            // Names such as `DC+` have no number to change.
            if number.is_none() && !text.contains('?') {
                continue;
            }
            let keep = how == Annotation::New || component.designator_locked;
            parts.push(Part {
                document,
                record,
                component,
                prefix: prefix.to_owned(),
                number: number.filter(|_| keep),
            });
        }
    }

    let mut used: HashMap<String, HashSet<u32>> = HashMap::new();
    // Components with several parts, and which of them are placed.
    let mut open: HashMap<Family, BTreeMap<u32, HashSet<i32>>> = HashMap::new();
    for part in &parts {
        if let Some(number) = part.number {
            let numbers = used.entry(part.prefix.to_uppercase()).or_default();
            numbers.insert(number);
            let family = open.entry(part.family()).or_default();
            family.entry(number).or_default().insert(part.own());
        }
    }
    let mut found: BTreeMap<usize, Vec<(u32, String)>> = BTreeMap::new();
    for part in parts.iter().filter(|p| p.number.is_none()) {
        let text = if how == Annotation::Reset {
            format!("{}?", part.prefix)
        } else {
            let family = open.entry(part.family()).or_default();
            let several = part.component.part_count > 1;
            let free = |(_, placed): &(&u32, &HashSet<i32>)| !placed.contains(&part.own());
            let place = family.iter().find(free).filter(|_| several);
            let number = place.map(|(number, _)| *number).unwrap_or_else(|| {
                let numbers = used.entry(part.prefix.to_uppercase()).or_default();
                let next = (1..).find(|n| !numbers.contains(n)).unwrap_or(1);
                numbers.insert(next);
                next
            });
            family.entry(number).or_default().insert(part.own());
            format!("{}{number}", part.prefix)
        };
        if text != designator(part.component) {
            let sheet = found.entry(part.document).or_default();
            sheet.push((part.record, text));
        }
    }
    let path = |document: usize| netlist.documents[document].0.clone();
    found
        .into_iter()
        .map(|(d, texts)| (path(d), texts))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn designators_split() {
        assert_eq!(split("R12"), ("R", Some(12)));
        assert_eq!(split("U?"), ("U", None));
        assert_eq!(split("2V5_1"), ("2V5_", Some(1)));
        assert_eq!(split("DC+"), ("DC+", None));
    }
}
