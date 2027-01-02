//! Lists the parts to buy for a project.

use std::collections::{BTreeMap, BTreeSet};

use altium::sch::Component;
use serde::Serialize;

use crate::compile::{Netlist, natural};
use crate::schematic::{designator, parameter};
use crate::{Fitting, Variant};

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
pub(crate) const NOT_IN_BOM: [i32; 3] = [2, 4, 5];

fn footprint(component: &Component) -> &str {
    let mut models = component.implementations.iter().filter(|m| {
        let kind = m.model_type.as_deref().unwrap_or_default();
        m.is_current && kind.eq_ignore_ascii_case("PCBLIB")
    });
    let name = models.next().and_then(|m| m.model_name.as_deref());
    name.unwrap_or_default()
}

/// With a variant, parts that it leaves out aren't listed, and others are as it says.
pub fn bill_of_materials(netlist: &Netlist, variant: Option<&Variant>) -> Vec<BomLine> {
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
        let fitting = variant.map(|v| v.fitting(&part.designator, &part.id));
        if fitting == Some(Fitting::NotFitted) {
            continue;
        }
        let varied = |name: &str| variant?.parameter(&part.designator, name);
        let other = |name: &str| variant?.alternate(&part.designator, &part.id, name);
        let resolve_val =
            |name: &str, raw: &str| netlist.resolve_component(part, component, variant, name, raw);
        let text = |name: &str| {
            let raw = varied(name).or_else(|| parameter(component, name));
            raw.map(|v| resolve_val(name, v)).unwrap_or_default()
        };
        let or_resolved = |name: &str, other: Option<&str>, own: Option<&str>| {
            other
                .or(own)
                .map(|v| resolve_val(name, v))
                .unwrap_or_default()
        };
        let key = [
            text("Comment"),
            text("Value"),
            or_resolved(
                "Description",
                varied("Description"),
                component.description.as_deref(),
            ),
            or_resolved(
                "Footprint",
                other("AltLibLink_Footprint"),
                Some(footprint(component)),
            ),
            or_resolved(
                "Library Reference",
                varied("Library Reference"),
                component.lib_reference.as_deref(),
            ),
        ];
        // Parts of one component share a designator. Those without a number are all different.
        let name = part.designator.clone();
        let mut order = natural(&name);
        if is_unnumbered(component) {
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

/// A component of a project, for choosing what variants do with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedPart {
    pub designator: String,
    /// As in [`PartInstance`](crate::PartInstance).
    pub id: String,
    pub comment: String,
    /// The file of the sheet that it is on.
    pub document: String,
    /// Names and values, as on the sheet.
    pub parameters: Vec<(String, String)>,
}

/// Whether it still needs a number, or has lost its designator. Several of those are several components.
fn is_unnumbered(component: &Component) -> bool {
    let name = designator(component);
    name.contains('?') || name.trim().is_empty()
}

/// Every component of a project once.
pub fn parts_of(netlist: &Netlist) -> Vec<ListedPart> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for part in &netlist.parts {
        let (path, document) = &netlist.documents[netlist.sheets[part.sheet].document];
        let sheet = document.pages.first().and_then(|p| p.content.sheet());
        let component = sheet.and_then(|s| {
            let mut all = s.components();
            all.find(|(object, _)| *object == part.object)
        });
        let Some((_, component)) = component else {
            continue;
        };
        // The parts of one component on a sheet instance share a designator. Those without a number are all different.
        let id = if is_unnumbered(component) {
            &*part.id
        } else {
            ""
        };
        if NOT_IN_BOM.contains(&component.component_kind)
            || !seen.insert((part.sheet, &part.designator, id))
        {
            continue;
        }
        let parameters = component.parameters.iter();
        let mut parameters: Vec<_> = parameters
            .filter(|p| !p.name.eq_ignore_ascii_case("Designator"))
            .map(|p| {
                (
                    p.name.clone(),
                    netlist.resolve_component(part, component, None, &p.name, &p.value),
                )
            })
            .collect();
        let description = component
            .description
            .as_deref()
            .map(|d| netlist.resolve_component(part, component, None, "Description", d))
            .unwrap_or_default();
        parameters.push(("Description".to_owned(), description));
        let comment = parameter(component, "Comment")
            .map(|c| netlist.resolve_component(part, component, None, "Comment", c))
            .unwrap_or_default();
        let file = path.file_name().unwrap_or_default();
        found.push(ListedPart {
            designator: part.designator.clone(),
            id: part.id.clone(),
            comment,
            document: file.to_string_lossy().into_owned(),
            parameters,
        });
    }
    found.sort_by_cached_key(|part| natural(&part.designator));
    found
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
