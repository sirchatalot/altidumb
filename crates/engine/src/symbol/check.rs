//! What the Component Rule Check finds in a symbol.

use std::collections::BTreeMap;

use super::{Symbol, fields, kind};

impl Symbol {
    pub fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        let component = self.component();
        let is_empty = |text: Option<String>| text.is_none_or(|t| matches!(t.trim(), "" | "*"));
        if is_empty(component.get("ComponentDescription")) {
            found.push("Missing description".to_owned());
        }
        let params: Vec<_> = self.items.iter().filter_map(super::Item::params).collect();
        let of_kind = |wanted: i32| {
            params
                .iter()
                .filter(move |p| fields::int(p, "RECORD") == wanted)
        };
        let is_footprint = |p: &&altium_io::Params| {
            let own = p.get("ModelType");
            own.is_some_and(|t| t.eq_ignore_ascii_case("PCBLIB"))
        };
        if !of_kind(kind::MODEL).any(|p| is_footprint(&p)) {
            found.push("Missing footprint".to_owned());
        }
        let designator = of_kind(kind::DESIGNATOR).next().and_then(|p| p.get("Text"));
        if designator.is_none_or(|d| matches!(d.trim(), "" | "*" | "?")) {
            found.push("Missing default designator".to_owned());
        }
        let pins = self.pins();
        // The same pin can be in several display modes, but not twice in one part.
        let mut seen: BTreeMap<(i32, u8, &str), usize> = BTreeMap::new();
        let modes = self
            .items
            .iter()
            .filter_map(|i| Some(i.pin()?.display_mode));
        for (pin, mode) in pins.iter().zip(modes) {
            *seen
                .entry((pin.part, mode, pin.designator.trim()))
                .or_default() += 1;
        }
        let nameless = pins
            .iter()
            .filter(|p| p.designator.trim().is_empty())
            .count();
        if nameless > 0 {
            found.push(format!("Pins without a designator: {nameless}"));
        }
        let twice: Vec<_> = seen
            .iter()
            .filter(|((.., d), n)| !d.is_empty() && **n > 1)
            .collect();
        if !twice.is_empty() {
            let names: Vec<_> = twice.iter().map(|((.., d), _)| *d).collect();
            found.push(format!("Duplicate pins: {}", names.join(", ")));
        }
        let without_name = pins.iter().filter(|p| p.name.trim().is_empty());
        let without_name: Vec<_> = without_name.map(|p| p.designator.trim()).collect();
        if !without_name.is_empty() {
            found.push(format!("Pins without a name: {}", without_name.join(", ")));
        }
        // Only where all of them are numbers: balls are called A1.
        let numbers: Option<Vec<u32>> = pins
            .iter()
            .map(|p| p.designator.trim().parse().ok())
            .collect();
        let mut numbers = numbers.unwrap_or_default();
        numbers.sort_unstable();
        if let (Some(&first), Some(&last)) = (numbers.first(), numbers.last()) {
            let missing: Vec<_> = (first.min(1)..=last.min(first + 5000))
                .filter(|n| numbers.binary_search(n).is_err())
                .map(|n| n.to_string())
                .collect();
            if !missing.is_empty() {
                found.push(format!("Missing pins in sequence: {}", missing.join(", ")));
            }
        }
        found
    }
}
