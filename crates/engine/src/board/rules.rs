//! Design rules and what they apply to.

use std::collections::{HashMap, HashSet};

/// A design rule. Its fields keep the names they have in files.
#[derive(Debug, Clone)]
pub(super) struct Rule {
    pub kind: String,
    pub name: String,
    /// 1 comes first.
    pub priority: i32,
    pub scopes: [Query; 2],
    fields: HashMap<String, String>,
}

/// An expression that says what a rule applies to, such as `InNet('GND') And Not IsVia`.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Query {
    All,
    Is(&'static str),
    In(&'static str, String),
    Pins(std::cmp::Ordering, usize),
    Not(Box<Query>),
    And(Vec<Query>),
    Or(Vec<Query>),
    /// Something that isn't understood, which applies to nothing.
    Unknown(String),
}

/// What queries can ask about an object.
#[derive(Debug, Clone, Default)]
pub(super) struct Subject {
    pub kind: &'static str,
    pub net: String,
    /// The differential pair its net belongs to.
    pub pair: String,
    pub component: String,
    pub footprint: String,
    /// How many pads its component has.
    pub pins: usize,
    pub layer: String,
    pub poured: bool,
    /// The name of the polygon it was poured for.
    pub polygon: String,
    /// A pad's component and number, such as `U1-3`.
    pub pad: String,
    pub stitching: bool,
    pub keepout: bool,
    /// The rooms that it touches, and whether all of it is inside.
    pub rooms: Vec<(String, bool)>,
}

impl Subject {
    /// What clearances between kinds of objects call it.
    fn clearance_name(&self) -> &'static str {
        match self.kind {
            "Pad" if self.layer.eq_ignore_ascii_case("Multi-Layer") => "THPad",
            "Pad" => "SMDPad",
            "Region" | "Polygon Region" if self.poured => "Poly",
            kind => kind,
        }
    }
}

/// The members of classes, by kind (`0` for nets, `1` for components, and so on) and name.
#[derive(Debug, Default)]
pub(super) struct Classes(pub HashMap<(i32, String), HashSet<String>>);

const NETS: i32 = 0;
const COMPONENTS: i32 = 1;
const PADS: i32 = 3;
const PAIRS: i32 = 6;
const POLYGONS: i32 = 7;

impl Classes {
    fn has(&self, kind: i32, class: &str, member: &str) -> bool {
        let members = self.0.get(&(kind, class.to_uppercase()));
        !member.is_empty() && members.is_some_and(|m| m.contains(&member.to_uppercase()))
    }
}

/// Queries without a name in brackets, by their lower case spelling.
const FLAGS: [(&str, &str); 18] = [
    // Asks for pairs themselves, not for what is on their nets.
    ("isdifferentialpair", "DifferentialPairItself"),
    ("indifferentialpair", "DifferentialPair"),
    ("isvia", "Via"),
    ("ispad", "Pad"),
    ("istrack", "Track"),
    ("isarc", "Arc"),
    ("isfill", "Fill"),
    ("isregion", "Region"),
    ("ispoly", "Polygon"),
    ("ispolygon", "Polygon"),
    ("inpoly", "Polygon"),
    ("inpolygon", "Polygon"),
    ("isstitchingvia", "Stitching"),
    ("iskeepout", "Keepout"),
    ("keepout", "Keepout"),
    ("incomponent", "Component"),
    ("innet", "Net"),
    ("iscomponent", "Component"),
];

const NAMED: [(&str, &str); 13] = [
    ("inpadclass", "PadClass"),
    ("inpolygonclass", "PolygonClass"),
    ("innamedpolygon", "NamedPolygon"),
    ("indifferentialpair", "DifferentialPair"),
    ("indifferentialpairclass", "DifferentialPairClass"),
    ("innet", "Net"),
    ("innetclass", "NetClass"),
    ("incomponent", "Component"),
    ("incomponentclass", "ComponentClass"),
    ("hasfootprint", "Footprint"),
    ("onlayer", "Layer"),
    ("touchesroom", "RoomTouched"),
    ("withinroom", "RoomAround"),
];

impl Query {
    pub fn parse(text: &str) -> Self {
        let tokens = tokens(text);
        let mut rest = tokens.as_slice();
        if rest.is_empty() {
            return Self::All;
        }
        let query = any(&mut rest, 0);
        match (query, rest) {
            (Some(query), []) => query,
            _ => Self::Unknown(text.to_owned()),
        }
    }

    /// The parts of it that aren't understood.
    pub fn unknown(&self) -> Option<&str> {
        match self {
            Self::Unknown(text) => Some(text),
            Self::Not(inner) => inner.unknown(),
            Self::And(all) | Self::Or(all) => all.iter().find_map(Self::unknown),
            _ => None,
        }
    }

    fn asks_for_rooms(&self) -> bool {
        match self {
            Self::In(about, _) => about.starts_with("Room"),
            Self::Not(inner) => inner.asks_for_rooms(),
            Self::And(all) | Self::Or(all) => all.iter().any(Self::asks_for_rooms),
            _ => false,
        }
    }

    pub fn fits(&self, subject: &Subject, classes: &Classes) -> bool {
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        match self {
            Self::All => true,
            Self::Is("Polygon") => subject.poured,
            Self::Is("Stitching") => subject.stitching,
            Self::Is("Keepout") => subject.keepout,
            Self::Is("Component") => !subject.component.is_empty(),
            Self::Is("Net") => !subject.net.is_empty(),
            Self::Is("DifferentialPair") => !subject.pair.is_empty(),
            Self::Is(kind) => subject.kind == *kind,
            Self::In("Net", name) => same(&subject.net, name),
            Self::In("DifferentialPair", name) => same(&subject.pair, name),
            Self::In("DifferentialPairClass", class) => {
                let all = same(class, "All Differential Pairs") && !subject.pair.is_empty();
                all || classes.has(PAIRS, class, &subject.pair)
            }
            Self::In("Component", name) => same(&subject.component, name),
            Self::In("NamedPolygon", name) => same(&subject.polygon, name),
            Self::In("PadClass", class) => {
                let all = same(class, "All Pads") && subject.kind == "Pad";
                all || classes.has(PADS, class, &subject.pad)
            }
            Self::In("PolygonClass", class) => {
                let all = same(class, "All Polygons") && subject.poured;
                all || classes.has(POLYGONS, class, &subject.polygon)
            }
            Self::In("Footprint", name) => same(&subject.footprint, name),
            Self::In("Layer", name) => same(&subject.layer, name),
            Self::In("RoomTouched", name) => subject.rooms.iter().any(|(room, _)| same(room, name)),
            Self::In("RoomAround", name) => {
                let is_inside = |(room, whole): &(String, bool)| *whole && same(room, name);
                subject.rooms.iter().any(is_inside)
            }
            Self::In("NetClass", class) => {
                same(class, "All Nets") && !subject.net.is_empty()
                    || classes.has(NETS, class, &subject.net)
            }
            Self::In("ComponentClass", class) => {
                let all = same(class, "All Components") && !subject.component.is_empty();
                all || classes.has(COMPONENTS, class, &subject.component)
            }
            Self::Pins(order, count) => subject.pins > 0 && subject.pins.cmp(count) == *order,
            Self::Not(inner) => inner.unknown().is_none() && !inner.fits(subject, classes),
            Self::And(all) => all.iter().all(|q| q.fits(subject, classes)),
            Self::Or(all) => all.iter().any(|q| q.fits(subject, classes)),
            Self::In(..) | Self::Unknown(_) => false,
        }
    }
}

fn tokens(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text.trim_start();
    while let Some(first) = rest.chars().next() {
        let end = match first {
            '\'' => rest[1..].find('\'').map_or(rest.len(), |i| i + 2),
            c if c.is_alphanumeric() || c == '_' => rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(rest.len()),
            c => c.len_utf8(),
        };
        found.push(rest[..end].to_owned());
        rest = rest[end..].trim_start();
    }
    found
}

fn is_word(rest: &[String], words: [&str; 2]) -> bool {
    rest.first()
        .is_some_and(|t| words.iter().any(|w| t.eq_ignore_ascii_case(w)))
}

/// Brackets in brackets. Nobody writes more, and a damaged file could use up the stack.
const DEEPEST: usize = 100;

fn any(rest: &mut &[String], depth: usize) -> Option<Query> {
    let mut parts = vec![every(rest, depth)?];
    while is_word(rest, ["or", "|"]) {
        *rest = &rest[1..];
        if is_word(rest, ["|", "|"]) {
            *rest = &rest[1..];
        }
        parts.push(every(rest, depth)?);
    }
    Some(if parts.len() == 1 {
        parts.remove(0)
    } else {
        Query::Or(parts)
    })
}

fn every(rest: &mut &[String], depth: usize) -> Option<Query> {
    let mut parts = vec![one(rest, depth)?];
    while is_word(rest, ["and", "&"]) {
        *rest = &rest[1..];
        if is_word(rest, ["&", "&"]) {
            *rest = &rest[1..];
        }
        parts.push(one(rest, depth)?);
    }
    Some(if parts.len() == 1 {
        parts.remove(0)
    } else {
        Query::And(parts)
    })
}

fn one(rest: &mut &[String], depth: usize) -> Option<Query> {
    if depth > DEEPEST {
        return None;
    }
    let (first, after) = rest.split_first()?;
    *rest = after;
    let word = first.to_lowercase();
    if word == "not" {
        return Some(Query::Not(Box::new(one(rest, depth + 1)?)));
    }
    if word == "(" {
        let inner = any(rest, depth + 1)?;
        let (close, after) = rest.split_first()?;
        *rest = after;
        return (close == ")").then_some(inner);
    }
    if word == "all" {
        return Some(Query::All);
    }
    if word == "comppincount" {
        let (order, after) = rest.split_first()?;
        let (number, after) = after.split_first()?;
        *rest = after;
        let order = match order.as_str() {
            "<" => std::cmp::Ordering::Less,
            ">" => std::cmp::Ordering::Greater,
            "=" => std::cmp::Ordering::Equal,
            _ => return None,
        };
        return Some(Query::Pins(order, number.parse().ok()?));
    }
    if let [open, name, close, after @ ..] = rest
        && open == "("
        && close == ")"
        && let Some(name) = name.strip_prefix('\'').and_then(|n| n.strip_suffix('\''))
    {
        *rest = after;
        let known = NAMED.iter().find(|(query, _)| *query == word);
        return Some(match known {
            Some((_, about)) => Query::In(about, name.to_owned()),
            None => Query::Unknown(format!("{first}('{name}')")),
        });
    }
    let known = FLAGS.iter().find(|(query, _)| *query == word);
    Some(match known {
        Some((_, about)) => Query::Is(about),
        None => Query::Unknown(first.clone()),
    })
}

impl Rule {
    pub fn read(kind: &str, fields: &[(String, String)]) -> Self {
        let fields: HashMap<_, _> = fields.iter().cloned().collect();
        let get = |key: &str| fields.get(key).map_or("", |v| v.as_str());
        Self {
            kind: kind.to_owned(),
            name: get("NAME").to_owned(),
            priority: get("PRIORITY").trim().parse().unwrap_or(1),
            scopes: ["SCOPE1EXPRESSION", "SCOPE2EXPRESSION"].map(|k| Query::parse(get(k))),
            fields,
        }
    }

    /// Whether it asks where something is, for which its place has to be compared with all rooms.
    pub fn asks_for_rooms(&self) -> bool {
        self.scopes.iter().any(Query::asks_for_rooms)
    }

    /// Whether it applies between two objects, either way around.
    pub fn applies(&self, a: &Subject, b: &Subject, classes: &Classes) -> bool {
        let is_related = match self.text("NETSCOPE") {
            "DifferentPairs" => {
                !a.pair.is_empty() && !b.pair.is_empty() && !a.pair.eq_ignore_ascii_case(&b.pair)
            }
            "SameNetOnly" => !a.net.is_empty() && a.net.eq_ignore_ascii_case(&b.net),
            _ => true,
        };
        is_related && self.has_in_scope(a, b, classes)
    }

    /// Whether its scopes have two objects, either way around, whatever nets it is limited to.
    pub fn has_in_scope(&self, a: &Subject, b: &Subject, classes: &Classes) -> bool {
        let [first, second] = &self.scopes;
        first.fits(a, classes) && second.fits(b, classes)
            || first.fits(b, classes) && second.fits(a, classes)
    }

    /// Whether it is only for objects of two different pairs.
    pub fn is_among_pairs(&self) -> bool {
        self.text("NETSCOPE") == "DifferentPairs"
    }

    /// A length in mils.
    pub fn length(&self, key: &str) -> Option<f64> {
        let text = self.fields.get(key)?.trim();
        text.trim_end_matches("mil").parse().ok()
    }

    /// The clearance between two objects. Rules can have other values for some kinds of objects.
    pub fn clearance(&self, a: &Subject, b: &Subject) -> Option<f64> {
        self.clearance_of(a.clearance_name(), b.clearance_name())
    }

    /// The distance between an object and a kind of edge, such as `CutoutEdge`.
    pub fn edge_clearance(&self, a: &Subject, edge: &str) -> Option<f64> {
        self.clearance_of(a.clearance_name(), edge)
    }

    fn clearance_of(&self, a: &str, b: &str) -> Option<f64> {
        let special = self.special_clearances().find_map(|(pair, value)| {
            let (first, second) = pair.split_once('-')?;
            let name = |text: &'_ str| text.trim_start_matches("ClearanceObj_").to_owned();
            let pair = (name(first), name(second));
            let fits = pair.0 == a && pair.1 == b || pair.0 == b && pair.1 == a;
            fits.then_some(value)
        });
        special.or_else(|| self.length("GAP"))
    }

    /// The largest clearance it asks for.
    pub fn largest_clearance(&self) -> f64 {
        let special = self.special_clearances().map(|(_, value)| value);
        special.fold(self.length("GAP").unwrap_or(0.0), f64::max)
    }

    /// Clearances for pairs of kinds, such as `ClearanceObj_Arc-ClearanceObj_Via:78740`.
    fn special_clearances(&self) -> impl Iterator<Item = (&str, f64)> {
        let pairs = self.text("OBJECTCLEARANCES").split(';');
        pairs.filter_map(|p| {
            let (pair, value) = p.split_once(':')?;
            Some((pair.trim(), value.trim().parse::<f64>().ok()? / 10_000.0))
        })
    }

    pub fn text(&self, key: &str) -> &str {
        self.fields.get(key).map_or("", |v| v.trim())
    }

    /// The value of a field that newer rules can have several times, for kinds of objects, such as
    /// `VIA.CONNECTSTYLE` beside `SMDPAD.CONNECTSTYLE`.
    pub fn text_of(&self, parts: &[&str], key: &str) -> &str {
        let mut own = parts.iter().map(|part| self.text(&format!("{part}.{key}")));
        own.find(|text| !text.is_empty())
            .unwrap_or_else(|| self.text(key))
    }

    pub fn length_of(&self, parts: &[&str], key: &str) -> Option<f64> {
        self.text_of(parts, key)
            .trim_end_matches("mil")
            .parse()
            .ok()
    }

    pub fn has(&self, key: &str) -> bool {
        self.fields.contains_key(key)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.fields
            .get(key)
            .is_some_and(|v| v.eq_ignore_ascii_case("TRUE"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scope in a damaged file used up the stack, which ends the program (#75).
    #[test]
    fn scopes_have_a_depth() {
        let inside = |count: usize| "(".repeat(count) + "All" + &")".repeat(count);
        assert_eq!(Query::parse(&inside(50)).unknown(), None);
        for text in [inside(100_000), "Not ".repeat(100_000) + "All"] {
            assert!(Query::parse(&text).unknown().is_some());
        }
    }

    #[test]
    fn scopes_are_understood() {
        let mut classes = Classes::default();
        classes
            .0
            .insert((0, "PWR".into()), HashSet::from(["VCC".to_owned()]));
        let via = Subject {
            kind: "Via",
            net: "GND".into(),
            stitching: true,
            ..Subject::default()
        };
        let pad = Subject {
            kind: "Pad",
            net: "vcc".into(),
            pair: "USB".into(),
            component: "U8".into(),
            pins: 4,
            ..Subject::default()
        };
        for (text, on_via, on_pad) in [
            ("All", true, true),
            ("IsStitchingVia and InNet('GND')", true, false),
            ("(IsVia and (Not IsStitchingVia)) Or IsPad", false, true),
            ("InNetClass('PWR')", false, true),
            ("(CompPinCount < 5)", false, true),
            (
                "InComponent('U8') and (IsPolygon or IsRegion)",
                false,
                false,
            ),
            ("Not InNet('GND')", false, true),
            // Never the opposite of something that isn't understood.
            ("Not SomethingNew", false, false),
            (
                "InPadClass('All Pads') And Not InComponent('J1')",
                false,
                true,
            ),
            ("InPadClass('Large')", false, false),
            ("InDifferentialPair('usb')", false, true),
            (
                "InDifferentialPairClass('All Differential Pairs')",
                false,
                true,
            ),
            ("InDifferentialPairClass('DIFF100')", false, false),
            ("Not Keepout", true, true),
            ("IsKeepOut", false, false),
        ] {
            let query = Query::parse(text);
            assert_eq!(query.fits(&via, &classes), on_via, "{text}: {query:?}");
            assert_eq!(query.fits(&pad, &classes), on_pad, "{text}: {query:?}");
        }
        let keepout = Subject {
            kind: "Track",
            keepout: true,
            ..Subject::default()
        };
        assert!(Query::parse("IsKeepOut").fits(&keepout, &classes));
        assert!(Query::parse("Keepout").fits(&keepout, &classes));
        assert!(!Query::parse("Not Keepout").fits(&keepout, &classes));
        assert_eq!(
            Query::parse("IsVia And ("),
            Query::Unknown("IsVia And (".into())
        );
    }
}
