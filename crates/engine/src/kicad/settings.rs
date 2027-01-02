//! What a `.kicad_pro` file says about a board: net classes and the smallest sizes.

use std::collections::BTreeMap;

use serde_json::Value;

/// A millimeter in mils.
pub(super) const MIL: f64 = 1.0 / 0.0254;

/// Sizes in mils. What isn't there, the file doesn't say.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct NetClass {
    pub name: String,
    pub clearance: Option<f64>,
    pub width: Option<f64>,
    pub via: Option<f64>,
    pub hole: Option<f64>,
    pub pair_width: Option<f64>,
    pub pair_gap: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Settings {
    /// The first is for all nets that are in no other.
    pub classes: Vec<NetClass>,
    /// A pattern for names of nets, and the class they are in.
    patterns: Vec<(String, String)>,
    /// The smallest sizes, by KiCad's names for them, in mils.
    limits: BTreeMap<String, f64>,
    /// What `${NAME}` stands for in texts.
    pub variables: BTreeMap<String, String>,
}

impl Settings {
    /// Reads a project file. A damaged one has no settings, which doesn't keep the board from being read.
    pub fn read(text: &str) -> Self {
        let file: Value = serde_json::from_str(text).unwrap_or_default();
        let nets = &file["net_settings"];
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let class = |value: &Value| {
            let size = |key: &str| value[key].as_f64().filter(|v| *v > 0.0).map(|v| v * MIL);
            NetClass {
                name: text(&value["name"]),
                clearance: size("clearance"),
                width: size("track_width"),
                via: size("via_diameter"),
                hole: size("via_drill"),
                pair_width: size("diff_pair_width"),
                pair_gap: size("diff_pair_gap"),
            }
        };
        let mut classes: Vec<_> = list(&nets["classes"]).iter().map(class).collect();
        classes.sort_by_key(|c| c.name != "Default");
        let pattern = |v: &Value| (text(&v["pattern"]), text(&v["netclass"]));
        let mut patterns: Vec<_> = list(&nets["netclass_patterns"])
            .iter()
            .map(pattern)
            .collect();
        // Older files list the nets of each class, and newer ones the classes of a net.
        for class in list(&nets["classes"]) {
            let own = list(&class["nets"]);
            patterns.extend(own.iter().map(|n| (text(n), text(&class["name"]))));
        }
        let assigned = nets["netclass_assignments"].as_object();
        for (net, to) in assigned.into_iter().flatten() {
            let to = match to {
                Value::Array(all) => text(all.first().unwrap_or(&Value::Null)),
                one => text(one),
            };
            patterns.push((net.clone(), to));
        }
        let rules = file["board"]["design_settings"]["rules"].as_object();
        let limits = rules.into_iter().flatten();
        let limits = limits.filter_map(|(key, v)| Some((key.clone(), v.as_f64()? * MIL)));
        let variables = file["text_variables"].as_object().into_iter().flatten();
        Self {
            classes,
            patterns,
            limits: limits.collect(),
            variables: variables.map(|(k, v)| (k.clone(), text(v))).collect(),
        }
    }

    pub fn limit(&self, name: &str) -> Option<f64> {
        self.limits.get(name).copied().filter(|v| *v > 0.0)
    }

    /// The class of a net, if it isn't the one for all.
    pub fn class_of(&self, net: &str) -> Option<&str> {
        let mut own = self.patterns.iter().filter(|(p, _)| is_like(net, p));
        let name = &own.next()?.1;
        let known = self.classes.iter().skip(1).any(|c| c.name == *name);
        known.then_some(name)
    }
}

/// Whether a name follows a pattern, in which `*` stands for anything and `?` for one letter.
fn is_like(name: &str, pattern: &str) -> bool {
    let (name, pattern): (Vec<_>, Vec<_>) = (name.chars().collect(), pattern.chars().collect());
    let (mut n, mut p) = (0, 0);
    // Where the last star was, and how much of the name it has taken so far.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, n));
            p += 1;
        } else if pattern.get(p).is_some_and(|c| *c == '?' || *c == name[n]) {
            (n, p) = (n + 1, p + 1);
        } else if let Some((at, taken)) = star {
            star = Some((at, taken + 1));
            (n, p) = (taken + 1, at + 1);
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_choose_nets() {
        let yes = [
            ("/A/D1", "*/D?"),
            ("GND", "GND"),
            ("abcabd", "*ab?"),
            ("", "*"),
        ];
        let no = [
            ("/A/D12", "*/D?"),
            ("GNDA", "GND"),
            ("GND", "GND?"),
            ("x", ""),
        ];
        assert!(yes.iter().all(|(name, pattern)| is_like(name, pattern)));
        assert!(!no.iter().any(|(name, pattern)| is_like(name, pattern)));
    }

    #[test]
    fn a_damaged_project_file_has_no_settings() {
        assert!(Settings::read("{\"net_settings\": [1").classes.is_empty());
    }
}
