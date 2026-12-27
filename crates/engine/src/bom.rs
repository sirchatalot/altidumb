//! Lists the parts to buy for a project.

use std::collections::{BTreeMap, BTreeSet};

use altium::sch::Component;
use serde::Serialize;

use crate::compile::{Netlist, natural};
use crate::schematic::{designator, parameter, resolve};

/// Parts that are the same, with the columns a new report has in Altium. It also has their values,
/// because parts whose comment only says "Cap" would be merged otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BomLine {
    pub comment: String,
    pub value: String,
    pub description: String,
    pub designators: Vec<String>,
    pub footprint: String,
    pub lib_ref: String,
    pub quantity: usize,
}

/// Graphical parts, net ties and others that are marked as not to be bought.
const NOT_IN_BOM: [i32; 3] = [2, 4, 5];

fn footprint(component: &Component) -> &str {
    let mut models = component.implementations.iter().filter(|m| {
        let kind = m.model_type.as_deref().unwrap_or_default();
        m.is_current && kind.eq_ignore_ascii_case("PCBLIB")
    });
    let name = models.next().and_then(|m| m.model_name.as_deref());
    name.unwrap_or_default()
}

pub fn bill_of_materials(netlist: &Netlist) -> Vec<BomLine> {
    type Key = [String; 5];
    // By how they sort, so that `C9` comes before `C10`.
    type Designators = BTreeSet<(Vec<(String, u64)>, String)>;
    let mut lines: BTreeMap<Key, Designators> = BTreeMap::new();
    // By the object number of each part, for every sheet.
    let components: Vec<BTreeMap<u32, &Component>> = netlist
        .documents
        .iter()
        .map(|(_, document)| {
            let sheet = document.pages.first().and_then(|p| p.content.sheet());
            sheet.map(|s| s.components().collect()).unwrap_or_default()
        })
        .collect();
    for part in &netlist.parts {
        let document = netlist.sheets[part.sheet].document;
        let Some(component) = components[document].get(&part.object) else {
            continue;
        };
        if NOT_IN_BOM.contains(&component.component_kind) {
            continue;
        }
        let text = |name: &str| {
            let found = parameter(component, name).map(|v| resolve(component, v));
            found.unwrap_or_default().to_owned()
        };
        let key = [
            text("Comment"),
            text("Value"),
            component.description.clone().unwrap_or_default(),
            footprint(component).to_owned(),
            component.lib_reference.clone().unwrap_or_default(),
        ];
        // Parts of one component share a designator. Those without a number are all different.
        let name = part.designator.clone();
        let mut order = natural(&name);
        if designator(component).contains('?') {
            order.push((part.id.clone(), 0));
        }
        lines.entry(key).or_default().insert((order, name));
    }
    let mut lines: Vec<_> = lines
        .into_iter()
        .map(
            |([comment, value, description, footprint, lib_ref], parts)| BomLine {
                quantity: parts.len(),
                designators: parts.into_iter().map(|(_, name)| name).collect(),
                comment,
                value,
                description,
                footprint,
                lib_ref,
            },
        )
        .collect();
    lines.sort_by_cached_key(|l| natural(l.designators.first().map_or("", |d| d)));
    lines
}

impl BomLine {
    /// A table that spreadsheets open, with a line of titles.
    pub fn to_csv(lines: &[Self]) -> String {
        let quoted = |text: &str| {
            // Spreadsheets would run a text such as `=A1` as a formula.
            let is_formula = text.starts_with(['=', '@', '+', '-']) && text.parse::<f64>().is_err();
            let mark = if is_formula { "'" } else { "" };
            format!("\"{mark}{}\"", text.replace('"', "\"\""))
        };
        let titles = [
            "Comment",
            "Value",
            "Description",
            "Designator",
            "Footprint",
            "LibRef",
            "Quantity",
        ];
        let mut out = titles.map(quoted).join(",") + "\r\n";
        for line in lines {
            let designators = line.designators.join(", ");
            let quantity = line.quantity.to_string();
            let texts = [
                &line.comment,
                &line.value,
                &line.description,
                &designators,
                &line.footprint,
                &line.lib_ref,
                &quantity,
            ];
            out += &(texts.map(|t| quoted(t)).join(",") + "\r\n");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::BomLine;

    #[test]
    fn tables_are_quoted() {
        let line = BomLine {
            comment: "0.1\" pin, 2x5".into(),
            value: String::new(),
            description: "=HYPERLINK(1)".into(),
            designators: vec!["J1".into(), "J2".into()],
            footprint: String::new(),
            lib_ref: "HDR".into(),
            quantity: 2,
        };
        let table = BomLine::to_csv(&[line]);
        let line = "\"0.1\"\" pin, 2x5\",\"\",\"'=HYPERLINK(1)\",\"J1, J2\",\"\",\"HDR\",\"2\"";
        assert_eq!(table.lines().nth(1), Some(line));
    }
}
