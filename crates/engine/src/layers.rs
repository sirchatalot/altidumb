//! Board layers: numbers, names, colors and drawing order.
//!
//! Layers keep the numbers of the older file format, 1 (top) to 74 (multi-layer), which most
//! records use. Mechanical layers above 16 don't have one, so they get 1000 plus their number.

use std::collections::BTreeMap;

use altium::render::layer_colors::color_for;

use crate::{LayerGroup, LayerInfo};

/// The board's own area, below everything.
pub const BOARD: i32 = 0;
pub const TOP: i32 = 1;
pub const BOTTOM: i32 = 32;
pub const TOP_OVERLAY: i32 = 33;
pub const BOTTOM_OVERLAY: i32 = 34;
pub const TOP_PASTE: i32 = 35;
pub const BOTTOM_PASTE: i32 = 36;
pub const TOP_SOLDER: i32 = 37;
pub const BOTTOM_SOLDER: i32 = 38;
pub const KEEP_OUT: i32 = 56;
pub const MULTI: i32 = 74;

/// Whether what is on a layer is an opening in the solder mask or paste.
pub fn is_mask(layer: i32) -> bool {
    (TOP_PASTE..=BOTTOM_SOLDER).contains(&layer)
}

pub const PAD_HOLES: i32 = 81;
pub const VIA_HOLES: i32 = 82;
/// Pad numbers and net names, which show only when zoomed in. Those on the bottom go below the
/// copper above them.
pub const LABELS: i32 = 83;
pub const BOTTOM_LABELS: i32 = 84;
/// Lines for connections that aren't routed yet.
pub const CONNECTIONS: i32 = 85;
pub const HIGH_MECHANICAL: i32 = 1000;

/// Turns a layer id of the newer format into ours.
pub fn from_v7(id: i64) -> Option<i32> {
    let number = (id & 0xFFFF) as i32;
    match id >> 16 {
        0x0100 if number == 0xFFFF => Some(BOTTOM),
        0x0100 if (1..=31).contains(&number) => Some(number),
        0x0101 if (1..=16).contains(&number) => Some(38 + number),
        0x0102 if (1..=16).contains(&number) => Some(56 + number),
        0x0102 if number > 16 => Some(HIGH_MECHANICAL + number),
        0x0103 => Some(match number {
            6..=11 => 27 + number,
            12 => 55,
            13 => 56,
            14 => 73,
            15 => MULTI,
            _ => return None,
        }),
        _ => None,
    }
}

/// The layer of an object, from its old number and its newer id, if it has one.
pub fn of_object(old: i32, v7: u32) -> i32 {
    if v7 == 0 {
        old
    } else {
        from_v7(v7.into()).unwrap_or(old)
    }
}

/// The layer called `name` in a record, such as `MECHANICAL17`.
pub fn by_name(name: &str, old: i32) -> i32 {
    let number = name.to_ascii_uppercase();
    match number
        .strip_prefix("MECHANICAL")
        .and_then(|n| n.trim().parse::<i32>().ok())
    {
        Some(n @ 1..=16) => 56 + n,
        Some(n) => HIGH_MECHANICAL + n,
        None => old,
    }
}

fn default_name(layer: i32) -> String {
    match layer {
        TOP => "Top Layer".into(),
        2..=31 => format!("Mid-Layer {}", layer - 1),
        BOTTOM => "Bottom Layer".into(),
        TOP_OVERLAY => "Top Overlay".into(),
        BOTTOM_OVERLAY => "Bottom Overlay".into(),
        TOP_PASTE => "Top Paste".into(),
        BOTTOM_PASTE => "Bottom Paste".into(),
        TOP_SOLDER => "Top Solder".into(),
        BOTTOM_SOLDER => "Bottom Solder".into(),
        39..=54 => format!("Internal Plane {}", layer - 38),
        55 => "Drill Guide".into(),
        56 => "Keep-Out Layer".into(),
        57..=72 => format!("Mechanical {}", layer - 56),
        73 => "Drill Drawing".into(),
        MULTI => "Multi-Layer".into(),
        PAD_HOLES => "Pad Holes".into(),
        VIA_HOLES => "Via Holes".into(),
        LABELS | BOTTOM_LABELS => "Pad Labels".into(),
        BOARD => "Board Area".into(),
        CONNECTIONS => "Connection Lines".into(),
        _ => format!("Mechanical {}", layer - HIGH_MECHANICAL),
    }
}

fn group(layer: i32) -> LayerGroup {
    match layer {
        1..=32 => LayerGroup::Signal,
        39..=54 => LayerGroup::Plane,
        33..=38 => LayerGroup::ComponentPair,
        57..=72 | HIGH_MECHANICAL.. => LayerGroup::Mechanical,
        LABELS | BOTTOM_LABELS => LayerGroup::Labels,
        _ => LayerGroup::Other,
    }
}

pub fn color(layer: i32) -> [u8; 3] {
    match layer {
        BOARD => [0; 3],
        LABELS | BOTTOM_LABELS => [255; 3],
        // The color Altium gives new nets.
        CONNECTIONS => [158, 161, 117],
        _ => {
            // High mechanical layers repeat the colors of the first ones.
            let like = if layer > HIGH_MECHANICAL {
                57 + (layer - HIGH_MECHANICAL - 1) % 15
            } else {
                layer
            };
            let c = color_for(like);
            [c.r, c.g, c.b]
        }
    }
}

/// Position in the drawing order, from the bottom up. Mask layers go below their copper so that
/// they show as a border around pads.
fn rank(layer: i32) -> i32 {
    match layer {
        BOARD => 0,
        BOTTOM_SOLDER => 100,
        BOTTOM_PASTE => 101,
        BOTTOM_OVERLAY => 102,
        BOTTOM => 103,
        BOTTOM_LABELS => 104,
        // Inner copper, deepest first.
        39..=54 => 200 - layer,
        2..=31 => 250 - layer,
        TOP_SOLDER => 300,
        TOP_PASTE => 301,
        TOP => 302,
        TOP_OVERLAY => 303,
        55 => 400,
        73 => 401,
        56 => 402,
        MULTI => 500,
        PAD_HOLES => 501,
        VIA_HOLES => 502,
        LABELS => 503,
        57..=72 => 50 - (layer - 56),
        _ => 40 - (layer - HIGH_MECHANICAL).min(39),
    }
}

/// Sorts layers into drawing order.
pub fn sort(layers: &mut [i32]) {
    layers.sort_by_key(|&l| (rank(l), l));
}

/// What a board says about its layers.
#[derive(Debug, Default)]
pub struct BoardLayers {
    names: BTreeMap<i32, String>,
    shown: BTreeMap<i32, bool>,
    /// Layers in use, whether or not anything is drawn on them.
    enabled: Vec<i32>,
}

impl BoardLayers {
    /// Says that copper layers are in use, from the top. Older files only have them in lists that
    /// aren't read here.
    pub fn add(&mut self, copper: impl Iterator<Item = (i32, String)>) {
        for (layer, name) in copper {
            if !self.enabled.contains(&layer) {
                self.enabled.push(layer);
            }
            self.names.entry(layer).or_insert(name);
        }
    }

    /// The internal planes in use, counting from 1.
    pub fn planes(&self) -> impl Iterator<Item = i32> {
        let used = self.enabled.iter().filter(|l| (39..=54).contains(*l));
        used.map(|l| l - 38)
    }

    /// The signal layers in use, from the top.
    pub fn copper(&self) -> Vec<i32> {
        // Inner layers are in the order of the stack, which need not be that of their numbers.
        let inner = self
            .enabled
            .iter()
            .filter(|l| (TOP + 1..BOTTOM).contains(*l));
        let mut copper = vec![TOP];
        for layer in inner {
            if !copper.contains(layer) {
                copper.push(*layer);
            }
        }
        copper.push(BOTTOM);
        copper
    }

    /// Whether a layer is in use.
    pub fn has(&self, layer: i32) -> bool {
        self.enabled.contains(&layer) || matches!(layer, 33..=38 | 56 | MULTI)
    }

    pub fn read(board: &altium::pcb::Document) -> Self {
        let mut this = Self {
            enabled: vec![TOP, BOTTOM],
            ..Self::default()
        };
        let empty = Vec::new();
        let parameters = board.board_parameters.as_ref().unwrap_or(&empty);

        // `LAYER<n>NAME` and `LAYER<n>MECHENABLED`, by old number.
        let old = |key: &str, end: &str| -> Option<i32> {
            key.strip_prefix("LAYER")?.strip_suffix(end)?.parse().ok()
        };
        // `<prefix><i>_NAME`, `..LAYERID` and `..MECHENABLED`, by position.
        /// Name, layer and whether it is enabled.
        type Entry<'a> = (Option<&'a str>, Option<i32>, bool);
        let mut entries: BTreeMap<(&str, u32), Entry> = BTreeMap::new();
        for (key, value) in parameters {
            if let Some(layer) = old(key, "NAME") {
                this.names.insert(layer, value.clone());
            } else if let Some(layer @ 57..=72) = old(key, "MECHENABLED")
                && value == "TRUE"
            {
                this.enabled.push(layer);
            }
            for prefix in ["LAYERV7_", "V9_CACHE_LAYER"] {
                let Some(rest) = key.strip_prefix(prefix) else {
                    continue;
                };
                let digits = rest
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(rest.len());
                let Ok(position) = rest[..digits].parse() else {
                    continue;
                };
                let entry = entries.entry((prefix, position)).or_default();
                match rest[digits..].trim_start_matches('_') {
                    "NAME" => entry.0 = Some(value),
                    "LAYERID" => entry.1 = value.trim().parse().ok().and_then(from_v7),
                    "MECHENABLED" => entry.2 = value == "TRUE",
                    _ => {}
                }
            }
        }
        for (name, layer, enabled) in entries.into_values() {
            let Some(layer) = layer else { continue };
            if let Some(name) = name {
                this.names.insert(layer, name.to_owned());
            }
            if enabled {
                this.enabled.push(layer);
            }
        }
        if let Some(stack) = board.layer_stack() {
            for entry in stack.layers {
                // Newer stacks give ids, older ones give old numbers.
                let layer = match entry.layer_id {
                    0 => Some(entry.index),
                    id => from_v7(id),
                };
                if let Some(layer @ 1..=54) = layer {
                    if group(layer) != LayerGroup::ComponentPair {
                        this.enabled.push(layer);
                    }
                    this.names.insert(layer, entry.name);
                }
            }
        }
        if let Some(view) = board.view_config_2d() {
            let shown = view.layers_shown.into_iter();
            this.shown
                .extend(shown.filter_map(|(id, on)| Some((from_v7(id)?, on))));
        }
        this
    }

    /// Describes every layer that is enabled or drawn on, in drawing order.
    /// A footprint can use any layer, but these are the usual ones.
    pub fn for_footprint() -> Self {
        Self {
            enabled: vec![TOP, BOTTOM, 57],
            ..Self::default()
        }
    }

    pub fn describe(&self, drawn: impl Iterator<Item = i32>) -> Vec<LayerInfo> {
        let drawn: Vec<_> = drawn.collect();
        let always = [
            BOARD,
            TOP_OVERLAY,
            BOTTOM_OVERLAY,
            TOP_PASTE,
            BOTTOM_PASTE,
            TOP_SOLDER,
        ];
        let more = [BOTTOM_SOLDER, 56, MULTI, PAD_HOLES, VIA_HOLES, CONNECTIONS];
        let mut ids: Vec<_> = [&drawn[..], &self.enabled[..], &always[..], &more[..]].concat();
        ids.sort_unstable();
        ids.dedup();
        sort(&mut ids);
        ids.into_iter()
            .map(|id| LayerInfo {
                id,
                name: self
                    .names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| default_name(id)),
                group: group(id),
                color: color(id),
                shown: self.shown.get(&id).copied().unwrap_or(true),
                used: drawn.contains(&id),
            })
            .collect()
    }

    pub fn name(&self, layer: i32) -> String {
        self.names
            .get(&layer)
            .cloned()
            .unwrap_or_else(|| default_name(layer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_ids_match_older_numbers() {
        let pairs = [
            (0x0100_0001, TOP),
            (0x0100_0002, 2),
            (0x0100_FFFF, BOTTOM),
            (0x0101_0001, 39),
            (0x0102_0001, 57),
            (0x0102_0011, 1017),
            (0x0103_0006, TOP_OVERLAY),
            (0x0103_000B, BOTTOM_SOLDER),
            (0x0103_000D, 56),
            (0x0103_000F, MULTI),
        ];
        for (id, layer) in pairs {
            assert_eq!(from_v7(id), Some(layer), "{id:x}");
        }
        assert_eq!(by_name("Mechanical17", 0), 1017);
        assert_eq!(by_name("TOP", 1), 1);
    }

    #[test]
    fn copper_is_drawn_bottom_to_top() {
        let mut layers = [1, MULTI, 32, 2, 57, 33, 3, 0, 1020];
        sort(&mut layers);
        assert_eq!(layers, [0, 1020, 57, 32, 3, 2, 1, 33, MULTI]);
    }
}
