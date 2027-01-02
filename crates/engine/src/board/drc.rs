//! Checks a board against its design rules.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use altium::pcb::Document;

use super::route::{Sizes, ViaSize};
use super::rules::{Classes, Query, Rule, Subject};
use super::{Board, Item, keeps_out};
use crate::check::{Mark, Violation};
use crate::copper::{self, At, Copper, Index, Outline};
use crate::project::Level;
use crate::{Page, layers};

/// What the checks need from a board, beside its objects.
#[derive(Debug, Default)]
pub(super) struct Design {
    /// By priority, for the rules that are on.
    pub rules: Vec<Rule>,
    pub classes: Classes,
    /// Union numbers of stitching vias.
    stitching: HashSet<i32>,
    pub checks: Option<crate::Checks>,
    pub pairs: Vec<crate::Pair>,
    waived: Vec<Waived>,
}

/// A violation that someone accepted: the kind of rule, and the records it is about.
#[derive(Debug)]
struct Waived {
    kind: String,
    records: Vec<u32>,
}

impl Waived {
    fn read(document: &Document) -> Vec<Self> {
        let streams = &document.additional_streams;
        let records = streams.get(&format!("{}/Data", crate::pcb::WAIVED));
        let records = records.and_then(|w| altium_io::Records::parse(altium_io::Layout::Blocks, w));
        let records = records.map(|r| r.items).unwrap_or_default();
        let read = |record: &altium_io::Record| {
            let fields = record.params()?;
            let number = |key: &str| fields.get(key)?.trim().parse::<usize>().ok();
            let one = |n: u8| {
                // The board itself, which is one too, is no record.
                let kind = crate::pcb::kind_named(&fields.get(&format!("PRIM{n}KIND"))?)?;
                let index = number(&format!("PRIM{n}INDEX"))?;
                Some(crate::pcb::Id(kind, index).number())
            };
            let mut records: Vec<_> = [1, 2].into_iter().filter_map(one).collect();
            records.sort_unstable();
            Some(Self {
                kind: document.rules.get(number("RULEINDEX")?)?.rule_kind.clone(),
                records,
            })
        };
        records.iter().filter_map(read).collect()
    }
}

/// Components that join nets on purpose.
const NET_TIES: [i32; 2] = [3, 4];

/// Rounding in files shouldn't make a violation.
pub(super) const SLACK: f64 = 0.002;
/// The same for curves, which are made of short lines.
const CURVE_SLACK: f64 = 0.05;

/// The kinds of rule that are checked here.
pub(crate) const CHECKED: [&str; 19] = [
    "Clearance",
    "ShortCircuit",
    "UnRoutedNet",
    "Width",
    "HoleSize",
    "RoutingVias",
    "MinimumAnnularRing",
    "HoleToHoleClearance",
    "NetAntennae",
    "MinimumSolderMaskSliver",
    "SilkToSolderMaskClearance",
    "SilkToSilkClearance",
    "ComponentClearance",
    "DiffPairsRouting",
    "MatchedLengths",
    "BoardOutlineClearance",
    "Height",
    "Length",
    "UnpouredPolygon",
];

/// More of one kind than this helps nobody.
const MOST: usize = 500;

impl Design {
    pub fn read(document: &Document) -> Self {
        let mut rules: Vec<_> = document
            .rules
            .iter()
            .filter(|r| r.enabled)
            .map(|r| Rule::read(&r.rule_kind, &r.parameters))
            .collect();
        rules.sort_by_key(|r| r.priority);
        let mut classes = Classes::default();
        for class in &document.classes {
            if let Ok(kind) = class.kind.trim().parse() {
                // Files number the members `M0`, `M1` and so on.
                let is_member = |key: &str| {
                    let number = key.strip_prefix('M').unwrap_or_default();
                    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                };
                let members = class.parameters.iter().filter(|(key, _)| is_member(key));
                let members = members.map(|(_, name)| name.to_uppercase());
                classes
                    .0
                    .insert((kind, class.name.to_uppercase()), members.collect());
            }
        }
        let checks = document
            .additional_streams
            .get("Design Rule Checker Options6/Data");
        let checks = checks.and_then(|c| crate::Checks::read_stream(c));
        let pairs = document.differential_pairs.iter().map(|pair| crate::Pair {
            name: pair.name.clone(),
            positive: pair.positive_net_name.clone(),
            negative: pair.negative_net_name.clone(),
        });
        let unions = document.additional_streams.get("SmartUnions/Data");
        let unions = unions.and_then(|u| altium_io::Records::parse(altium_io::Layout::Blocks, u));
        let unions = unions.map(|u| u.items).unwrap_or_default();
        // Type 2 is via stitching.
        let stitching = unions.iter().filter_map(|record| {
            let fields = record.params()?;
            (fields.get("UNIONTYPE")? == "2").then_some(())?;
            fields.get("UNIONINDEX")?.trim().parse().ok()
        });
        Self {
            rules,
            classes,
            stitching: stitching.collect(),
            checks,
            pairs: pairs.collect(),
            waived: Waived::read(document),
        }
    }
}

/// A hole through the board: a circle, or a line for slots.
struct Hole {
    object: u32,
    outline: Outline,
    /// Across, and the length of a slot.
    size: [f64; 2],
    bounds: [f64; 4],
}

pub(super) struct Check<'a> {
    pub board: &'a Board,
    pub page: &'a Page,
    subjects: HashMap<u32, Subject>,
    /// How many pads each component has.
    pads_of: OnceCell<HashMap<u32, usize>>,
    rooms: OnceCell<HashMap<u32, Vec<(String, bool)>>>,
    /// The kinds of rule to check, or none for all.
    kinds: Option<Vec<String>>,
    found: Vec<Violation>,
}

/// `kinds` are the kinds of rule to check, or none for all.
pub(super) fn check(board: &Board, page: &Page, kinds: Option<Vec<String>>) -> Vec<Violation> {
    let mut check = Check::new(board, page);
    check.kinds = kinds;
    let pieces = page.copper();
    let index = Index::new(pieces);
    if check.is_on("Clearance") || check.is_on("ShortCircuit") {
        check.clearance(pieces, &index);
    }
    if check.is_on("Clearance") {
        check.keepouts(pieces, &index);
    }
    check.sizes();
    check.holes();
    check.slivers(pieces);
    check.silkscreen(pieces);
    check.component_clearance(pieces);
    check.matched_lengths(pieces);
    check.uncoupled(pieces);
    check.board_edge(pieces);
    check.planes();
    check.heights();
    check.lengths(pieces);
    check.unpoured();
    check.connections(pieces, &index);
    let mut found = std::mem::take(&mut check.found);
    // What someone looked at and accepted isn't shown again.
    found.retain(|violation| {
        let record = |o: &u32| page.objects.get(*o as usize)?.record;
        let mut records: Vec<_> = violation.objects.iter().filter_map(record).collect();
        records.sort_unstable();
        let is_same = |w: &Waived| w.kind == violation.rule && w.records == records;
        records.is_empty() || !board.design.waived.iter().any(is_same)
    });
    let checked = |r: &&Rule| CHECKED.contains(&r.kind.as_str());
    let rules = board.design.rules.iter().filter(checked);
    for rule in rules.filter(|r| check.kinds.as_ref().is_none_or(|k| k.contains(&r.kind))) {
        for query in &rule.scopes {
            if let Some(text) = query.unknown() {
                let text = format!(
                    "Rule {} isn't checked, because of its scope: {text}",
                    rule.name
                );
                found.push(Violation {
                    level: Level::Warning,
                    text,
                    path: None,
                    objects: Vec::new(),
                    rule: rule.kind.clone(),
                    mark: None,
                });
            }
        }
    }
    found
}

/// What fields of rules call a copper layer.
pub(super) fn layer_key(layer: i32) -> String {
    match layer {
        layers::TOP => "TOPLAYER".to_owned(),
        layers::BOTTOM => "BOTTOMLAYER".to_owned(),
        _ => format!("MIDLAYER{}", layer - 1),
    }
}

impl Hole {
    /// From the middle of the hole to its edge.
    fn mark(&self, limit: Option<(f64, bool)>) -> Option<Mark> {
        let from = self.outline.middle();
        Some(Mark {
            from,
            to: [from[0] + self.size[0] / 2.0, from[1]],
            layer: layers::MULTI,
            limit,
        })
    }
}

/// The layer to show something on that is on several copper layers.
fn layer_of(copper: u32) -> i32 {
    match copper.count_ones() {
        1 => copper.trailing_zeros() as i32 + layers::TOP,
        _ => layers::MULTI,
    }
}

pub(super) fn mil(value: f64) -> String {
    format!("{}mil", (value * 10_000.0).round() / 10_000.0)
}

impl<'a> Check<'a> {
    /// Whether an internal plane connects a net.
    pub fn is_on_plane(&self, net: u32) -> bool {
        super::planes::connects(&self.board.planes, net)
    }

    pub fn new(board: &'a Board, page: &'a Page) -> Self {
        Self {
            board,
            page,
            subjects: HashMap::new(),
            pads_of: OnceCell::new(),
            rooms: OnceCell::new(),
            kinds: None,
            found: Vec::new(),
        }
    }

    /// The objects a scope applies to, or the part of it that isn't understood.
    pub fn matching(&self, scope: &str) -> Result<Vec<u32>, String> {
        let query = Query::parse(scope);
        if let Some(text) = query.unknown() {
            return Err(text.to_owned());
        }
        let own = |o: &u32| self.page.objects[*o as usize].record.is_some();
        let numbers = (0..self.page.objects.len() as u32).filter(own);
        let classes = &self.board.design.classes;
        Ok(numbers
            .filter(|o| query.fits(&self.describe(*o), classes))
            .collect())
    }

    pub fn pairs(&self) -> &'a [crate::Pair] {
        &self.board.design.pairs
    }

    /// The name of the differential pair that a net belongs to, or nothing.
    fn pair_of(&self, net: &str) -> String {
        let pair = self.pairs().iter().find(|p| !net.is_empty() && p.has(net));
        pair.map(|p| p.name.clone()).unwrap_or_default()
    }

    /// What rules know about a new track.
    pub fn subject_of(&self, net: &str, layer: i32) -> Subject {
        Subject {
            kind: "Track",
            net: net.to_owned(),
            pair: self.pair_of(net),
            layer: self.layer_name(layer),
            ..Subject::default()
        }
    }

    /// The first rule of a kind that applies to something.
    pub fn rule_of(&self, kind: &str, subject: &Subject) -> Option<&'a Rule> {
        let design = &self.board.design;
        let mut rules = design.rules.iter().filter(|r| r.kind == kind);
        rules.find(|r| r.scopes[0].fits(subject, &design.classes))
    }

    pub fn layer_name(&self, layer: i32) -> String {
        self.board.info.name(layer)
    }

    /// How far something has to stay from the edge of the board, or from that of a cutout, if a rule says so.
    pub fn edge_clearance(&self, new: &Subject, is_cutout: bool) -> Option<f64> {
        let rule = self.rule_of("BoardOutlineClearance", new)?;
        let edge = if is_cutout {
            "CutoutEdge"
        } else {
            "OutlineEdge"
        };
        rule.edge_clearance(new, edge)
    }

    /// The first rule of a kind that applies between two things.
    pub fn rule_among(&self, kind: &str, new: &Subject, own: &Subject) -> Option<&'a Rule> {
        let design = &self.board.design;
        let classes = &design.classes;
        let mut rules = design.rules.iter().filter(|r| r.kind == kind);
        rules.find(|r| r.applies(new, own, classes))
    }

    /// How far poured copper stays from something else. Altium also keeps the distance of rules that
    /// are only for different pairs, whatever is poured, so the larger of the two counts.
    pub fn pour_clearance(&self, poured: &Subject, other: &Subject) -> Option<f64> {
        let design = &self.board.design;
        let mut rules = design.rules.iter().filter(|r| r.kind == "Clearance");
        let first = rules.find(|r| {
            r.applies(poured, other, &design.classes)
                || r.is_among_pairs() && r.has_in_scope(poured, other, &design.classes)
        });
        let checked = self.rule_among("Clearance", poured, other);
        let gaps = [first, checked].into_iter().flatten();
        gaps.filter_map(|r| r.clearance(poured, other))
            .reduce(f64::max)
    }

    /// How far a track of `net` on `layer` has to stay from copper of another net, from the board's rules.
    pub fn track_clearance(&self, net: &str, layer: i32) -> f64 {
        let own = self.subject_of(net, layer);
        let other = Subject {
            kind: "Track",
            // A placeholder net name so DifferentNets rules apply even when `net` is empty.
            net: "\0".to_owned(),
            layer: own.layer.clone(),
            ..Subject::default()
        };
        self.rule_among("Clearance", &own, &other)
            .and_then(|r| r.clearance(&own, &other))
            .unwrap_or(0.0)
    }

    /// The sizes that rules prefer for new tracks and vias of a net.
    pub fn sizes_for(&self, net: &str, layer: i32) -> Sizes {
        let design = &self.board.design;
        let find = |kind: &str, subject: &Subject| {
            let mut rules = design.rules.iter().filter(|r| r.kind == kind);
            rules.find(|r| r.scopes[0].fits(subject, &design.classes))
        };
        let subject = |kind, layer| Subject {
            kind,
            net: net.to_owned(),
            pair: self.pair_of(net),
            layer: self.layer_name(layer),
            ..Subject::default()
        };
        let width = find("Width", &subject("Track", layer));
        let own = layer_key(layer);
        let limit = |one: &str, all: &str| {
            let own = width.and_then(|r| r.length(&format!("{own}_{one}")));
            own.or_else(|| width.and_then(|r| r.length(all)))
        };
        let limits = [limit("MINWIDTH", "MINLIMIT"), limit("MAXWIDTH", "MAXLIMIT")];
        let width = limit("PREFWIDTH", "PREFEREDWIDTH");
        let via = find("RoutingVias", &subject("Via", layers::MULTI));
        let size = |key: &str| via.and_then(|r| r.length(key)).filter(|v| *v > 0.0);
        Sizes {
            width: width.filter(|w| *w > 0.0).unwrap_or(10.0),
            limits,
            via: ViaSize {
                diameter: size("WIDTH").unwrap_or(50.0),
                hole: size("HOLEWIDTH").unwrap_or(28.0),
            },
            diameter_limits: [size("MINWIDTH"), size("MAXWIDTH")],
            hole_limits: [size("MINHOLEWIDTH"), size("MAXHOLEWIDTH")],
        }
    }

    /// Whether a kind of rule is to be checked.
    pub fn is_on(&self, kind: &str) -> bool {
        self.kinds
            .as_ref()
            .is_none_or(|k| k.iter().any(|k| k == kind))
    }

    pub fn add(&mut self, rule: &str, text: String, objects: Vec<u32>, mark: Option<Mark>) {
        if self.is_on(rule) {
            self.found.push(Violation {
                level: Level::Error,
                text,
                path: None,
                objects,
                rule: rule.to_owned(),
                mark,
            });
        }
    }

    fn subject(&mut self, object: u32) -> &Subject {
        if !self.subjects.contains_key(&object) {
            let subject = self.describe(object);
            self.subjects.insert(object, subject);
        }
        &self.subjects[&object]
    }

    pub fn describe(&self, number: u32) -> Subject {
        let parts = &self.board.parts;
        let object = &self.page.objects[number as usize];
        // A component is part of itself, for what queries ask.
        let is_component = matches!(self.board.items[number as usize], Item::Component(_));
        let owner_number = object.owner.or(is_component.then_some(number));
        let owner = owner_number.and_then(|o| self.page.object(o));
        let component = owner_number.and_then(|o| match self.board.items[o as usize] {
            Item::Component(i) => parts.components.get(i),
            _ => None,
        });
        let pads = owner_number.and_then(|owner| {
            // All components at once: this is asked for each of their pads.
            let count = || {
                let pads = self.page.objects.iter().filter(|o| o.kind == "Pad");
                let mut counts = HashMap::new();
                for owner in pads.filter_map(|o| o.owner) {
                    *counts.entry(owner).or_insert(0) += 1;
                }
                counts
            };
            self.pads_of.get_or_init(count).get(&owner).copied()
        });
        let name = |layer: i32| self.board.info.name(layer);
        let polygon = parts.polygon_of(&self.board.items[number as usize]);
        let is_poured = polygon.is_some();
        let polygon = polygon.and_then(|p| super::polygon_name(&parts.polygons[p]));
        let (layer, poured, stitching, keepout) = match self.board.items[number as usize] {
            Item::Track(i) => {
                let track = &parts.tracks[i];
                (
                    name(track.layer),
                    is_poured,
                    false,
                    track.is_keepout || track.layer == layers::KEEP_OUT,
                )
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                (
                    name(arc.layer),
                    is_poured,
                    false,
                    arc.is_keepout || arc.layer == layers::KEEP_OUT,
                )
            }
            Item::Pad(i) => (
                name(parts.pads[i].layer),
                false,
                false,
                parts.pads[i].layer == layers::KEEP_OUT,
            ),
            Item::Fill(i) => {
                let fill = &parts.fills[i];
                (
                    name(fill.layer),
                    false,
                    false,
                    fill.is_keepout || fill.layer == layers::KEEP_OUT,
                )
            }
            Item::Text(i) => {
                let text = &parts.texts[i];
                (
                    name(layers::of_object(text.layer, text.layer_v7)),
                    false,
                    false,
                    false,
                )
            }
            Item::Component(i) => (name(parts.components[i].layer), false, false, false),
            Item::Region(i) => {
                let region = &parts.regions[i];
                (
                    name(region.layer),
                    is_poured,
                    false,
                    region.is_keepout || region.layer == layers::KEEP_OUT,
                )
            }
            Item::Via(i) => {
                let union = parts.vias[i].union_index;
                let stitching = self.board.design.stitching.contains(&union);
                (name(layers::MULTI), false, stitching, false)
            }
            _ => (String::new(), false, false, false),
        };
        let net = self.page.net_name(number).unwrap_or_default();
        Subject {
            kind: object.kind,
            net: net.to_owned(),
            pair: self.pair_of(net),
            component: owner.map(|o| o.name.clone()).unwrap_or_default(),
            footprint: component
                .and_then(|c| c.pattern.clone())
                .unwrap_or_default(),
            pins: pads.unwrap_or(0),
            layer,
            poured,
            polygon: polygon.unwrap_or_default(),
            pad: match object.kind {
                "Pad" => object.name.clone(),
                _ => String::new(),
            },
            stitching,
            keepout,
            rooms: self.rooms_of(number),
        }
    }

    /// The rooms that the copper of an object touches, and whether they hold all of it. Only looked up if a
    /// rule asks, because every object is compared with every room.
    fn rooms_of(&self, object: u32) -> Vec<(String, bool)> {
        let find = || {
            let design = &self.board.design;
            let mut found: HashMap<u32, Vec<(String, bool)>> = HashMap::new();
            if !design.rules.iter().any(Rule::asks_for_rooms) {
                return found;
            }
            let pieces = self.page.copper();
            for room in self.board.rooms.iter() {
                let corners = crate::pcb::Contour::read(&room.fields).points();
                let area = Outline::area(corners.clone(), Vec::new());
                let area = Copper::new(0, None, u32::MAX, area, Vec::new());
                let border = corners.iter().chain(corners.first()).copied().collect();
                let border = Outline::line(border, 0.0);
                let border = Copper::new(0, None, u32::MAX, border, Vec::new());
                for piece in pieces.iter().filter(|p| p.distance(&area, 0.0).is_some()) {
                    let is_whole = piece.distance(&border, 0.0).is_none();
                    let own = found.entry(piece.object).or_default();
                    match own.iter_mut().find(|(name, _)| *name == room.name) {
                        Some((_, whole)) => *whole &= is_whole,
                        None => own.push((room.name.clone(), is_whole)),
                    }
                }
            }
            found
        };
        let all = self.rooms.get_or_init(find);
        all.get(&object).cloned().unwrap_or_default()
    }

    /// The first rule of a kind that applies to an object.
    pub fn rule_for(&mut self, kind: &str, object: u32) -> Option<&'a Rule> {
        let design = &self.board.design;
        self.subject(object);
        let subject = &self.subjects[&object];
        let mut rules = design.rules.iter().filter(|r| r.kind == kind);
        rules.find(|r| r.scopes[0].fits(subject, &design.classes))
    }

    /// The first rule of a kind that applies between two objects, either way around.
    pub fn rule_between(&mut self, kind: &str, a: u32, b: u32) -> Option<&'a Rule> {
        let design = &self.board.design;
        self.subject(a);
        self.subject(b);
        let (a, b) = (&self.subjects[&a], &self.subjects[&b]);
        let classes = &design.classes;
        let mut rules = design.rules.iter().filter(|r| r.kind == kind);
        rules.find(|r| r.applies(a, b, classes))
    }

    /// The largest clearance there is, to know how far to look.
    pub fn largest_clearance(&self) -> f64 {
        let rules = self.board.design.rules.iter();
        let rules = rules.filter(|r| r.kind == "Clearance");
        rules.map(Rule::largest_clearance).fold(0.0, f64::max)
    }

    /// The largest value that rules of a kind have, to know how far to look.
    pub fn largest(&self, kind: &str, field: &str) -> f64 {
        let rules = self.board.design.rules.iter().filter(|r| r.kind == kind);
        rules.filter_map(|r| r.length(field)).fold(0.0, f64::max)
    }

    /// An object with its place, the way Altium's messages have it.
    pub fn name(&self, object: u32) -> String {
        let parts = &self.board.parts;
        let layer = |id| self.board.info.name(id);
        let at = |p: altium::CoordPoint| {
            let [x, y] = self.page.datum;
            format!("({},{})", mil(p.x.to_mils() - x), mil(p.y.to_mils() - y))
        };
        match self.board.items[object as usize] {
            Item::Track(i) => {
                let t = &parts.tracks[i];
                format!("Track {}{} on {}", at(t.start), at(t.end), layer(t.layer))
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                format!("Arc {} on {}", at(arc.center), layer(arc.layer))
            }
            Item::Pad(i) => {
                let pad = &parts.pads[i];
                let name = &self.page.objects[object as usize].name;
                format!("Pad {name}{} on {}", at(pad.location), layer(pad.layer))
            }
            Item::Via(i) => {
                let via = &parts.vias[i];
                let (from, to) = (layer(via.start_layer), layer(via.end_layer));
                format!("Via {} from {from} to {to}", at(via.location))
            }
            Item::Fill(i) => {
                let f = &parts.fills[i];
                format!(
                    "Fill {}{} on {}",
                    at(f.corner1),
                    at(f.corner2),
                    layer(f.layer)
                )
            }
            Item::Region(i) => {
                let region = &parts.regions[i];
                let poured = super::Link::of(region).polygon.is_some();
                let kind = if poured { "Polygon Region" } else { "Region" };
                format!(
                    "{kind} ({} hole(s)) {}",
                    region.holes.len(),
                    layer(region.layer)
                )
            }
            Item::Component(i) => {
                let c = &parts.components[i];
                let place = at(altium::CoordPoint::new(c.x, c.y));
                let name = &self.page.objects[object as usize].name;
                format!("Component {name}{place} on {}", layer(c.layer))
            }
            _ => self.page.objects[object as usize].name.clone(),
        }
    }

    /// Whether an object is part of a component that joins nets on purpose.
    fn is_tie(&self, object: u32) -> bool {
        let owner = self.page.objects[object as usize].owner;
        owner.is_some_and(|o| match self.board.items[o as usize] {
            Item::Component(i) => NET_TIES.contains(&self.board.parts.components[i].component_kind),
            _ => false,
        })
    }

    /// A Net Tie may have a fill or track without a net that bridges its pads.
    /// Only the nets on those pads may connect to that bridge from outside.
    fn tie_connects(&self, object: u32, other: u32) -> bool {
        let part = &self.page.objects[object as usize];
        let Some(owner) = part.owner.filter(|_| self.is_tie(object)) else {
            return false;
        };
        let outside = &self.page.objects[other as usize];
        if outside.owner == Some(owner) {
            return true;
        }
        if part.net.is_some() || part.kind == "Pad" || outside.net.is_none() {
            return false;
        }
        self.page.members(owner).into_iter().any(|member| {
            let pad = &self.page.objects[member as usize];
            pad.kind == "Pad" && pad.net == outside.net
        })
    }

    fn clearance(&mut self, pieces: &[Copper], index: &Index) {
        let limit = self.largest_clearance();
        let page = self.page;
        // The distances take the longest, and don't need each other.
        let near = crate::in_parallel(pieces.len(), |range| {
            let (mut close, mut found) = (Vec::new(), Vec::new());
            for i in range {
                let piece = &pieces[i];
                // Altium reports things without a net that touch each other.
                index.near_among(piece.bounds, limit, &mut close, |j| {
                    let other = &pieces[j as usize];
                    let same_net = piece.net.is_some() && piece.net == other.net;
                    (j as usize) < i && !same_net && piece.object != other.object
                });
                let distance =
                    |j: &u32| Some((i, *j, piece.distance(&pieces[*j as usize], limit)?));
                found.extend(close.iter().filter_map(distance));
            }
            found
        });
        // A nearby stroke must not hide a short on the next stroke of the same letter.
        let mut near = near;
        near.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut seen = HashSet::new();
        for (i, j, distance) in near {
            let (piece, other) = (&pieces[i], &pieces[j as usize]);
            let (a, b) = (other.object, piece.object);
            if self.tie_connects(a, b) || self.tie_connects(b, a) || !seen.insert((a, b)) {
                continue;
            }
            let owner = |o: u32| page.objects[o as usize].owner;
            let is_own = owner(a).is_some() && owner(a) == owner(b);
            // Only worked out for what is wrong.
            let mark = |limit| {
                let (from, to) = other.outline.nearest_points(&piece.outline);
                let layer = layer_of(piece.layers & other.layers);
                Some(Mark {
                    from,
                    to,
                    layer,
                    limit,
                })
            };
            if distance <= SLACK {
                let short = self.rule_between("ShortCircuit", a, b);
                if short.is_some_and(|r| !r.flag("ALLOWED")) {
                    let text = format!(
                        "Short-Circuit Constraint: Between {} And {}",
                        self.name(a),
                        self.name(b)
                    );
                    self.add("ShortCircuit", text, vec![a, b], mark(None));
                }
                if short.is_some() {
                    continue;
                }
            }
            let rule = self.rule_between("Clearance", a, b);
            let kind = |o: u32| page.objects[o as usize].kind;
            let are_pads = is_own && kind(a) == "Pad" && kind(b) == "Pad";
            // Older files don't have the choice, and pads of one component aren't checked.
            const CHOICE: &str = "IGNOREPADTOPADCLEARANCEINFOOTPRINT";
            let ignores = |r: &Rule| r.flag(CHOICE) || !r.has(CHOICE);
            if are_pads && rule.is_some_and(ignores) {
                continue;
            }
            let is_curved = |o: u32| matches!(kind(o), "Arc" | "Region");
            let slack = if is_curved(a) || is_curved(b) {
                CURVE_SLACK
            } else {
                SLACK
            };
            let subjects = [a, b].map(|o| &self.subjects[&o]);
            let wanted = rule.and_then(|r| r.clearance(subjects[0], subjects[1]));
            if let Some(wanted) = wanted.filter(|w| distance < w - slack) {
                let text = format!(
                    "Clearance Constraint: ({} < {}) Between {} And {}",
                    mil(distance),
                    mil(wanted),
                    self.name(a),
                    self.name(b)
                );
                self.add("Clearance", text, vec![a, b], mark(Some((wanted, false))));
            }
        }
    }

    /// What keeps a piece of copper out, as a bit of `keeps_out`.
    fn restriction_of(&self, object: u32) -> u8 {
        let item = &self.board.items[object as usize];
        match *item {
            _ if self.board.parts.polygon_of(item).is_some() => keeps_out::COPPER,
            Item::Track(_) | Item::Arc(_) => keeps_out::TRACKS,
            Item::Via(_) => keeps_out::VIAS,
            Item::Pad(i) if self.board.parts.pads[i].layer == layers::MULTI => keeps_out::HOLE_PADS,
            Item::Pad(_) => keeps_out::SMD_PADS,
            _ => keeps_out::COPPER,
        }
    }

    /// Finds what is in a keepout that keeps it out, or closer to one than its clearance.
    fn keepouts(&mut self, pieces: &[Copper], index: &Index) {
        let limit = self.largest_clearance();
        let board = self.board;
        let kept = super::keepouts(&board.parts, &board.items, self.page, keeps_out::EVERYTHING);
        let mut close = Vec::new();
        let mut seen = HashSet::new();
        for violation in &self.found {
            if let [a, b] = violation.objects[..]
                && matches!(violation.rule.as_str(), "Clearance" | "ShortCircuit")
            {
                seen.insert((a, b));
                seen.insert((b, a));
            }
        }
        for (area, bits) in &kept {
            // Cutouts have their own edge rules. Older regions on the keepout layer
            // are only checked if they are marked.
            let drill = match board.items[area.object as usize] {
                Item::Pad(i) => Some(&board.parts.pads[i]),
                _ => None,
            };
            let is_drill = drill.is_some();
            let is_marked = match board.items[area.object as usize] {
                Item::Region(i) => {
                    let region = &board.parts.regions[i];
                    region.is_keepout && !region.is_board_cutout
                }
                _ => true,
            };
            if !is_marked {
                continue;
            }
            // A footprint such as a fiducial keeps others away from its own pads.
            let owner = |o: u32| self.page.objects[o as usize].owner;
            let component = owner(area.object);
            index.near(area.bounds, limit, &mut close);
            for piece in close.iter().map(|i| &pieces[*i as usize]) {
                let (a, b) = (area.object, piece.object);
                // A plated barrel may intentionally connect copper of its own net.
                // Its remaining ring is checked separately, even when it is too small.
                let joins = drill.is_some_and(|pad| pad.is_plated && pad.layer == layers::MULTI)
                    && piece.net.is_some()
                    && piece.net == self.page.objects[a as usize].net;
                let is_own =
                    a == b || joins || (!is_drill && component.is_some() && owner(b) == component);
                if is_own || self.restriction_of(b) & bits == 0 || seen.contains(&(a, b)) {
                    continue;
                }
                let Some(distance) = piece.distance(area, limit) else {
                    continue;
                };
                let rule = self.rule_between("Clearance", a, b);
                let subjects = [a, b].map(|o| &self.subjects[&o]);
                let wanted = rule.and_then(|r| r.clearance(subjects[0], subjects[1]));
                let kind = |o: u32| self.page.objects[o as usize].kind;
                let is_curved = [a, b].iter().any(|o| matches!(kind(*o), "Arc" | "Region"));
                let slack = if is_curved { CURVE_SLACK } else { SLACK };
                // With a clearance of nothing, it still has to stay outside.
                let is_wrong = |w: &f64| distance <= 0.0 || distance < w - slack;
                let Some(wanted) = wanted.filter(is_wrong) else {
                    continue;
                };
                seen.insert((a, b));
                let (from, to) = area.outline.nearest_points(&piece.outline);
                let layer = layer_of(piece.layers & area.layers);
                let obstacle = if is_drill { "" } else { "Keepout " };
                let text = format!(
                    "Clearance Constraint: ({} < {}) Between {obstacle}{} And {}",
                    mil(distance.max(0.0)),
                    mil(wanted),
                    self.name(a),
                    self.name(b)
                );
                let limit = Some((wanted, false));
                self.add(
                    "Clearance",
                    text,
                    vec![a, b],
                    Some(Mark {
                        from,
                        to,
                        layer,
                        limit,
                    }),
                );
            }
        }
    }

    /// Checks widths, holes and the copper around them, one object at a time.
    fn sizes(&mut self) {
        for object in 0..self.page.objects.len() as u32 {
            if self.page.objects[object as usize].record.is_none() {
                continue;
            }
            let parts = &self.board.parts;
            let width = match self.board.items[object as usize] {
                Item::Track(i) if !parts.tracks[i].is_keepout => {
                    let track = &parts.tracks[i];
                    let ends = [super::place(track.start), super::place(track.end)];
                    let at = [0, 1].map(|n| (ends[0][n] + ends[1][n]) / 2.0);
                    Some((&track.width, track.layer, at))
                }
                Item::Arc(i) if !parts.arcs[i].is_keepout => {
                    let arc = &parts.arcs[i];
                    let points = super::arc_line(arc);
                    Some((&arc.width, arc.layer, points[points.len() / 2]))
                }
                _ => None,
            };
            if let Some((width, layer, at)) = width
                && (layers::TOP..=layers::BOTTOM).contains(&layer)
            {
                self.width(object, width.to_mils(), layer, at);
            }
        }
        for hole in self.all_holes() {
            self.hole_size(&hole);
            self.via_style(&hole);
            if self.is_on("MinimumAnnularRing") {
                self.ring(&hole);
            }
        }
    }

    fn width(&mut self, object: u32, width: f64, layer: i32, at: At) {
        // Nets of a pair have widths of their own, in the rule for pairs.
        let is_pair = !self.subject(object).pair.is_empty();
        let own = format!("{}_MAXWIDTH", layer_key(layer));
        let pair_rule = self.rule_for("DiffPairsRouting", object);
        let pair_rule = pair_rule.filter(|r| is_pair && r.length(&own).is_some());
        let kind = if pair_rule.is_some() {
            "DiffPairsRouting"
        } else {
            "Width"
        };
        let Some(rule) = pair_rule.or_else(|| self.rule_for("Width", object)) else {
            return;
        };
        let own = layer_key(layer);
        let limit = |all: &str, one: &str| {
            rule.length(&format!("{own}_{one}"))
                .or_else(|| rule.length(all))
        };
        let least = limit("MINLIMIT", "MINWIDTH").unwrap_or(0.0);
        let most = limit("MAXLIMIT", "MAXWIDTH").unwrap_or(f64::MAX);
        if width < least - SLACK || width > most + SLACK {
            let text = format!(
                "{} Constraint: (Min={}) (Max={}) {} Actual Width = {}",
                if kind == "Width" {
                    "Width"
                } else {
                    "Differential Pairs Routing"
                },
                mil(least),
                mil(most),
                self.name(object),
                mil(width)
            );
            let is_wide = width > most;
            let limit = Some((if is_wide { most } else { least }, is_wide));
            let mark = Mark {
                from: at,
                to: at,
                layer,
                limit,
            };
            self.add(kind, text, vec![object], Some(mark));
        }
    }

    pub(super) fn drill(&self, object: u32) -> Option<(Outline, [f64; 2])> {
        let parts = &self.board.parts;
        match *self.board.items.get(object as usize)? {
            Item::Pad(i) => super::outlines::drill(&parts.pads[i]),
            Item::Via(i) => {
                let via = &parts.vias[i];
                let size = via.hole_size.to_mils();
                let center = super::place(via.location);
                Some((
                    Outline::rounded(center, [size; 2], 0., size / 2.),
                    [size; 2],
                ))
            }
            _ => None,
        }
    }

    fn all_holes(&self) -> Vec<Hole> {
        let mut holes = Vec::new();
        for number in 0..self.board.items.len() {
            if self.page.objects[number].record.is_none() {
                continue;
            }
            let Some((outline, size)) = self.drill(number as u32) else {
                continue;
            };
            holes.push(Hole {
                object: number as u32,
                bounds: outline.bounds(),
                outline,
                size,
            });
        }
        holes
    }

    fn via_style(&mut self, hole: &Hole) {
        const KIND: &str = "RoutingVias";
        let Item::Via(i) = self.board.items[hole.object as usize] else {
            return;
        };
        if !self.is_on(KIND) {
            return;
        }
        let Some(rule) = self.rule_for(KIND, hole.object) else {
            return;
        };
        let diameter = self.board.parts.vias[i].diameter.to_mils();
        for (size, low, high, what) in [
            (diameter, "MINWIDTH", "MAXWIDTH", "Via Diameter"),
            (
                hole.size[0],
                "MINHOLEWIDTH",
                "MAXHOLEWIDTH",
                "Via Hole Size",
            ),
        ] {
            let (limit, sign) =
                if let Some(min) = rule.length(low).filter(|&min| size < min - SLACK) {
                    (min, "<")
                } else if let Some(max) = rule
                    .length(high)
                    .filter(|&max| max > 0. && size > max + SLACK)
                {
                    (max, ">")
                } else {
                    continue;
                };
            let text = format!(
                "Routing Via Style: {what} ({} {sign} {}) {}",
                mil(size),
                mil(limit),
                self.name(hole.object)
            );
            let mut mark = hole.mark(Some((limit, size > limit)));
            if let Some(m) = &mut mark {
                m.to = [m.from[0] + size / 2., m.from[1]];
            }
            self.add(KIND, text, vec![hole.object], mark);
        }
    }

    fn hole_size(&mut self, hole: &Hole) {
        let Some(rule) = self.rule_for("HoleSize", hole.object) else {
            return;
        };
        let least = rule.length("MINLIMIT").unwrap_or(0.0);
        let most = rule.length("MAXLIMIT").unwrap_or(f64::MAX);
        let is_slot = hole.size[1] > hole.size[0] + SLACK;
        let what = if is_slot {
            "Slot Hole Width"
        } else {
            "Hole Size"
        };
        let size = if is_slot { hole.size[1] } else { hole.size[0] };
        if size > most + SLACK || hole.size[0] < least - SLACK {
            let limit = if size > most { most } else { least };
            let sign = if size > most { '>' } else { '<' };
            let text = format!(
                "Hole Size Constraint: ({} {sign} {}) {} Actual {what} = {}",
                mil(size),
                mil(limit),
                self.name(hole.object),
                mil(size)
            );
            let mark = hole.mark(Some((limit, size > most)));
            self.add("HoleSize", text, vec![hole.object], mark);
        }
    }

    /// Checks how much copper is left around a hole.
    fn ring(&mut self, hole: &Hole) {
        let Some(rule) = self.rule_for("MinimumAnnularRing", hole.object) else {
            return;
        };
        let Some(wanted) = rule.length("MINIMUMRING") else {
            return;
        };
        let parts = &self.board.parts;
        let ring = match self.board.items[hole.object as usize] {
            Item::Pad(i) if !parts.pads[i].is_plated => return,
            Item::Pad(_) => copper::of_object(self.page.copper(), hole.object)
                .map(|pad| pad.outline.ring_around(&hole.outline))
                .reduce(f64::min)
                .unwrap_or(0.0)
                .max(0.0),
            Item::Via(i) => ((parts.vias[i].diameter.to_mils() - hole.size[0]) / 2.0).max(0.0),
            _ => return,
        };
        if ring < wanted - SLACK {
            let text = format!(
                "Minimum Annular Ring: ({} < {}) {} (Annular Ring={})",
                mil(ring),
                mil(wanted),
                self.name(hole.object),
                mil(ring)
            );
            let mark = hole.mark(Some((wanted, false)));
            self.add("MinimumAnnularRing", text, vec![hole.object], mark);
        }
    }

    /// Checks that holes aren't too close together.
    fn holes(&mut self) {
        let limit = self.largest("HoleToHoleClearance", "GAP");
        if limit <= 0.0 {
            return;
        }
        let mut holes = self.all_holes();
        // From left to right, so that only neighbours have to be compared.
        holes.sort_by(|a, b| a.bounds[0].total_cmp(&b.bounds[0]));
        for i in 0..holes.len() {
            let a = &holes[i];
            for b in holes[i + 1..]
                .iter()
                .take_while(|b| b.bounds[0] <= a.bounds[2] + limit)
            {
                if a.bounds[1] > b.bounds[3] + limit || b.bounds[1] > a.bounds[3] + limit {
                    continue;
                }
                let distance = a.outline.distance(&b.outline, limit);
                let (first, second) = (a.object.min(b.object), a.object.max(b.object));
                let rule = self.rule_between("HoleToHoleClearance", first, second);
                let wanted = rule.and_then(|r| r.length("GAP")).unwrap_or(0.0);
                if distance < wanted - SLACK {
                    let text = if distance <= 0.0 {
                        "Pad/Via Touching Holes".to_owned()
                    } else {
                        format!("{} < {}", mil(distance), mil(wanted))
                    };
                    let text = format!(
                        "Hole To Hole Clearance Constraint: ({text}) Between {} And {}",
                        self.name(first),
                        self.name(second)
                    );
                    let (from, to) = a.outline.nearest_points(&b.outline);
                    let mark = Mark {
                        from,
                        to,
                        layer: layers::MULTI,
                        limit: Some((wanted, false)),
                    };
                    self.add("HoleToHoleClearance", text, vec![first, second], Some(mark));
                }
            }
        }
    }

    /// Checks that every net is connected, and that no track leads nowhere.
    fn connections(&mut self, pieces: &[Copper], index: &Index) {
        let mut groups = copper::groups(pieces, index);
        super::planes::join(pieces, &mut groups, &self.board.planes);
        let [routed, antennas] = ["UnRoutedNet", "NetAntennae"].map(|kind| {
            let mut rules = self.board.design.rules.iter();
            self.is_on(kind) && rules.any(|r| r.kind == kind)
        });
        if routed {
            let missing = copper::missing(pieces, &groups);
            let mut nets: HashMap<u32, Vec<copper::Missing>> = HashMap::new();
            for line in missing {
                nets.entry(line.net).or_default().push(line);
            }
            let mut nets: Vec<_> = nets.into_iter().collect();
            nets.sort_by_key(|(net, _)| *net);
            for (net, lines) in nets {
                let name = self.page.nets[net as usize].name.clone();
                for line in lines {
                    let at = |p: At| {
                        pieces
                            .iter()
                            .find(|c| c.net == Some(net) && c.anchors.contains(&p))
                    };
                    let ends: Vec<_> = [line.from, line.to].into_iter().filter_map(at).collect();
                    let ends: Vec<_> = ends.iter().map(|c| c.object).collect();
                    let mut names: Vec<_> = ends.iter().map(|o| self.name(*o)).collect();
                    // Something can be in the way between two parts of one object.
                    names.dedup();
                    let text = format!(
                        "Un-Routed Net Constraint: Net {name} Between {}",
                        names.join(" And ")
                    );
                    let mark = Mark {
                        from: line.from,
                        to: line.to,
                        layer: layers::MULTI,
                        limit: None,
                    };
                    self.add("UnRoutedNet", text, ends, Some(mark));
                }
            }
        }
        if antennas {
            self.antennas(pieces, index);
        }
    }

    fn antennas(&mut self, pieces: &[Copper], index: &Index) {
        let mut close = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            let kind = self.page.objects[piece.object as usize].kind;
            if !matches!(kind, "Track" | "Arc") || piece.net.is_none() || self.is_tie(piece.object)
            {
                continue;
            }
            let [from, to] = piece.anchors[..] else {
                continue;
            };
            index.near(piece.bounds, 0.0, &mut close);
            let others: Vec<_> = close
                .iter()
                .filter(|j| **j as usize != i)
                .map(|j| &pieces[*j as usize])
                .filter(|c| c.net == piece.net && c.layers & piece.layers != 0)
                .collect();
            let is_loose = |end: At| {
                let tip = Outline::line(vec![end], 2.0 * piece.outline.radius);
                let tip = Copper::new(0, None, piece.layers, tip, Vec::new());
                let touches =
                    |other: &&Copper| other.distance(&tip, SLACK).is_some_and(|d| d <= 0.0);
                !others.iter().any(touches)
            };
            if let Some(end) = [from, to].into_iter().find(|end| is_loose(*end)) {
                let text = format!("Net Antennae: {}", self.name(piece.object));
                let mark = Mark {
                    from: end,
                    to: end,
                    layer: layer_of(piece.layers),
                    limit: None,
                };
                self.add("NetAntennae", text, vec![piece.object], Some(mark));
            }
        }
    }
}

/// Leaves out what is too much to list, and says so.
pub(crate) fn shorten(found: Vec<Violation>) -> Vec<Violation> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut kept = Vec::new();
    for violation in found {
        let kind = violation
            .text
            .split(':')
            .next()
            .unwrap_or_default()
            .to_owned();
        let count = counts.entry(kind.clone()).or_default();
        *count += 1;
        if *count <= MOST {
            kept.push(violation);
        }
    }
    let mut counts: Vec<_> = counts.into_iter().filter(|(_, n)| *n > MOST).collect();
    counts.sort();
    for (kind, count) in counts {
        kept.push(Violation {
            level: Level::Error,
            text: format!("{kind}: {} more", count - MOST),
            path: None,
            objects: Vec::new(),
            rule: String::new(),
            mark: None,
        });
    }
    kept
}
