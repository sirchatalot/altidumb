//! Design rules as the rule editor shows them, and changing their records.

use std::collections::BTreeSet;

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::Board;
use crate::edit::{Fault, FieldValue};
use crate::footprint::mil;
use crate::library::Outcomes;
use crate::symbol::unique_id;

pub(super) const RULES: &str = "Rules6";

/// What a field of a rule holds.
#[derive(Debug, Clone, Copy)]
enum Form {
    /// Mils.
    Length,
    Flag,
    /// A number or a text, as it is in the file.
    Text,
    /// What the file says, and what the user sees.
    Choice(&'static [(&'static str, &'static str)]),
}

/// A field: its key, Altium's words for it, what it holds and what a new rule has. Keys with a dot are
/// for one kind of object. Newer files have them instead of the plain ones, if they were set apart.
type Field = (&'static str, &'static str, Form, &'static str);

/// A kind of rule.
struct Kind {
    /// What the file calls it.
    name: &'static str,
    /// The number in front of its records.
    head: u8,
    /// Its number in the list of guids.
    guid: u8,
    /// Where it is in the rule editor.
    group: &'static str,
    label: &'static str,
    /// Whether it is about two objects.
    is_pair: bool,
    fields: &'static [Field],
}

use Form::{Choice, Flag, Length, Text};

const RELIEF: &[(&str, &str)] = &[
    ("Relief", "Relief Connect"),
    ("Direct", "Direct Connect"),
    ("NoConnect", "No Connect"),
];
const ENTRIES: &[(&str, &str)] = &[("2", "2"), ("4", "4")];
const ANGLES: &[(&str, &str)] = &[("90 Angle", "90 Angle"), ("45 Angle", "45 Angle")];
// Altium knows more of these, but how it writes them isn't known.
const VIAS: &[(&str, &str)] = &[("Through Hole", "Through Hole")];
const TOPOLOGIES: &[(&str, &str)] = &[("Shortest", "Shortest"), ("Daisy_Simple", "Daisy-Simple")];
const CORNERS: &[(&str, &str)] = &[("45-Degree", "45 Degrees")];
const TESTPOINT: &[Field] = &[
    ("MINSIZE", "Min Size", Length, "40mil"),
    ("MAXSIZE", "Max Size", Length, "100mil"),
    ("PREFEREDSIZE", "Preferred Size", Length, "60mil"),
    ("MINHOLESIZE", "Min Hole Size", Length, "0mil"),
    ("MAXHOLESIZE", "Max Hole Size", Length, "40mil"),
    ("PREFEREDHOLESIZE", "Preferred Hole Size", Length, "32mil"),
    ("USEGRID", "Use Grid", Flag, "TRUE"),
    ("TESTPOINTGRID", "Grid Size", Length, "1mil"),
    ("GRIDTOLERANCE", "Tolerance", Length, "0.01mil"),
    (
        "TESTPOINTUNDERCOMPONENT",
        "Allow Testpoint Under Component",
        Flag,
        "TRUE",
    ),
    ("ALLOWSIDETOP", "Allow Top Side", Flag, "TRUE"),
    ("ALLOWSIDEBOTTOM", "Allow Bottom Side", Flag, "TRUE"),
];

macro_rules! kinds {
    ($($name:literal $head:literal $guid:literal $group:literal $label:literal $pair:literal $fields:expr;)*) => {
        &[$(Kind { name: $name, head: $head, guid: $guid, group: $group, label: $label,
            is_pair: $pair, fields: $fields }),*]
    };
}

/// The kinds in the sample files, in the order of Altium's rule editor. Numbers and fields are from
/// there too, and values that aren't in the samples from AltiumSharp. Its authors found that Altium
/// crashes if the number in front of a rule is that of another kind. Rules of other kinds are kept,
/// and can be turned off and on.
#[rustfmt::skip]
const KINDS: &[Kind] = kinds![
    "Clearance" 0 23 "Electrical" "Clearance" true &[
        ("GAP", "Minimum Clearance", Length, "10mil"),
        ("IGNOREPADTOPADCLEARANCEINFOOTPRINT", "Ignore Pad to Pad clearances within a footprint", Flag, "FALSE"),
    ];
    "ShortCircuit" 15 38 "Electrical" "Short-Circuit" true &[
        ("ALLOWED", "Allow Short Circuit", Flag, "FALSE"),
    ];
    "UnRoutedNet" 16 39 "Electrical" "Un-Routed Net" false &[];
    "UnpouredPolygon" 62 104 "Electrical" "Modified Polygon" false &[];
    "Width" 2 25 "Routing" "Width" false &[
        ("MINLIMIT", "Min Width", Length, "10mil"),
        ("PREFEREDWIDTH", "Preferred Width", Length, "10mil"),
        ("MAXLIMIT", "Max Width", Length, "10mil"),
    ];
    "RoutingTopology" 7 30 "Routing" "Routing Topology" false &[
        ("TOPOLOGY", "Topology", Choice(TOPOLOGIES), "Shortest"),
    ];
    "RoutingPriority" 8 31 "Routing" "Routing Priority" false &[
        ("ROUTINGPRIORITY", "Routing Priority", Text, "0"),
    ];
    "RoutingLayers" 9 32 "Routing" "Routing Layers" false &[];
    "RoutingCorners" 10 33 "Routing" "Routing Corners" false &[
        ("CORNERSTYLE", "Style", Choice(CORNERS), "45-Degree"),
        ("MINSETBACK", "Setback", Length, "100mil"),
        ("MAXSETBACK", "To", Length, "100mil"),
    ];
    "RoutingVias" 11 34 "Routing" "Routing Via Style" false &[
        ("VIASTYLE", "Via Style", Choice(VIAS), "Through Hole"),
        ("MINWIDTH", "Via Diameter Minimum", Length, "50mil"),
        ("MAXWIDTH", "Via Diameter Maximum", Length, "50mil"),
        ("WIDTH", "Via Diameter Preferred", Length, "50mil"),
        ("MINHOLEWIDTH", "Via Hole Size Minimum", Length, "28mil"),
        ("MAXHOLEWIDTH", "Via Hole Size Maximum", Length, "28mil"),
        ("HOLEWIDTH", "Via Hole Size Preferred", Length, "28mil"),
    ];
    "FanoutControl" 49 72 "Routing" "Fanout Control" false &[];
    "DiffPairsRouting" 51 74 "Routing" "Differential Pairs Routing" false &[
        ("MINLIMIT", "Min Gap", Length, "10mil"),
        ("MOSTFREQGAP", "Preferred Gap", Length, "10mil"),
        ("MAXLIMIT", "Max Gap", Length, "10mil"),
        ("MAXUNCOUPLEDLENGTH", "Max Uncoupled Length", Length, "500mil"),
    ];
    "SolderMaskExpansion" 13 36 "Mask" "Solder Mask Expansion" false &[
        ("EXPANSION", "Expansion", Length, "4mil"),
        ("ISTENTINGTOP", "Tented Top", Flag, "FALSE"),
        ("ISTENTINGBOTTOM", "Tented Bottom", Flag, "FALSE"),
    ];
    "PasteMaskExpansion" 14 37 "Mask" "Paste Mask Expansion" false &[
        ("EXPANSION", "Expansion", Length, "0mil"),
    ];
    "PlaneConnect" 6 29 "Plane" "Power Plane Connect Style" false &[
        ("PLANECONNECTSTYLE", "Connect Style", Choice(RELIEF), "Relief"),
        ("RELIEFENTRIES", "Conductors", Choice(ENTRIES), "4"),
        ("RELIEFCONDUCTORWIDTH", "Conductor Width", Length, "10mil"),
        ("RELIEFAIRGAP", "Air-Gap", Length, "10mil"),
        ("RELIEFEXPANSION", "Expansion", Length, "20mil"),
        ("PAD.PLANECONNECTSTYLE", "Pad Connect Style", Choice(RELIEF), "Relief"),
        ("PAD.RELIEFENTRIES", "Pad Conductors", Choice(ENTRIES), "4"),
        ("PAD.RELIEFCONDUCTORWIDTH", "Pad Conductor Width", Length, "10mil"),
        ("PAD.RELIEFAIRGAP", "Pad Air-Gap", Length, "10mil"),
        ("PAD.RELIEFEXPANSION", "Pad Expansion", Length, "20mil"),
        ("VIA.PLANECONNECTSTYLE", "Via Connect Style", Choice(RELIEF), "Relief"),
        ("VIA.RELIEFENTRIES", "Via Conductors", Choice(ENTRIES), "4"),
        ("VIA.RELIEFCONDUCTORWIDTH", "Via Conductor Width", Length, "10mil"),
        ("VIA.RELIEFAIRGAP", "Via Air-Gap", Length, "10mil"),
        ("VIA.RELIEFEXPANSION", "Via Expansion", Length, "20mil"),
    ];
    "PlaneClearance" 12 35 "Plane" "Power Plane Clearance" false &[
        ("CLEARANCE", "Clearance", Length, "20mil"),
    ];
    "PolygonConnect" 20 43 "Plane" "Polygon Connect Style" true &[
        ("CONNECTSTYLE", "Connect Style", Choice(RELIEF), "Relief"),
        ("RELIEFENTRIES", "Conductors", Choice(ENTRIES), "4"),
        ("POLYGONRELIEFANGLE", "Rotation", Choice(ANGLES), "90 Angle"),
        ("AIRGAPWIDTH", "Air Gap Width", Length, "10mil"),
        ("RELIEFCONDUCTORWIDTH", "Conductor Width", Length, "10mil"),
        ("THPAD.CONNECTSTYLE", "Thru-Hole Pad Connect Style", Choice(RELIEF), "Relief"),
        ("THPAD.RELIEFENTRIES", "Thru-Hole Pad Conductors", Choice(ENTRIES), "4"),
        ("THPAD.POLYGONRELIEFANGLE", "Thru-Hole Pad Rotation", Choice(ANGLES), "90 Angle"),
        ("THPAD.AIRGAPWIDTH", "Thru-Hole Pad Air Gap Width", Length, "10mil"),
        ("THPAD.RELIEFCONDUCTORWIDTH", "Thru-Hole Pad Conductor Width", Length, "10mil"),
        ("SMDPAD.CONNECTSTYLE", "SMD Pad Connect Style", Choice(RELIEF), "Relief"),
        ("SMDPAD.RELIEFENTRIES", "SMD Pad Conductors", Choice(ENTRIES), "4"),
        ("SMDPAD.POLYGONRELIEFANGLE", "SMD Pad Rotation", Choice(ANGLES), "90 Angle"),
        ("SMDPAD.AIRGAPWIDTH", "SMD Pad Air Gap Width", Length, "10mil"),
        ("SMDPAD.RELIEFCONDUCTORWIDTH", "SMD Pad Conductor Width", Length, "10mil"),
        ("VIA.CONNECTSTYLE", "Via Connect Style", Choice(RELIEF), "Relief"),
        ("VIA.RELIEFENTRIES", "Via Conductors", Choice(ENTRIES), "4"),
        ("VIA.POLYGONRELIEFANGLE", "Via Rotation", Choice(ANGLES), "90 Angle"),
        ("VIA.AIRGAPWIDTH", "Via Air Gap Width", Length, "10mil"),
        ("VIA.RELIEFCONDUCTORWIDTH", "Via Conductor Width", Length, "10mil"),
    ];
    "FabricationTestpoint" 43 66 "Testpoint" "Fabrication Testpoint Style" false TESTPOINT;
    "FabricationTestPointUsage" 44 67 "Testpoint" "Fabrication Testpoint Usage" false &[];
    "AssemblyTestpoint" 57 91 "Testpoint" "Assembly Testpoint Style" false TESTPOINT;
    "AssemblyTestPointUsage" 58 92 "Testpoint" "Assembly Testpoint Usage" false &[];
    "MinimumAnnularRing" 19 42 "Manufacturing" "Minimum Annular Ring" false &[
        ("MINIMUMRING", "Minimum Annular Ring (x-y)", Length, "5mil"),
    ];
    "HoleSize" 42 65 "Manufacturing" "Hole Size" false &[
        ("MINLIMIT", "Minimum", Length, "1mil"),
        ("MAXLIMIT", "Maximum", Length, "100mil"),
    ];
    "LayerPairs" 48 71 "Manufacturing" "Layer Pairs" false &[
        ("ENFORCE", "Enforce layer pairs settings", Flag, "TRUE"),
    ];
    "HoleToHoleClearance" 52 75 "Manufacturing" "Hole To Hole Clearance" true &[
        ("GAP", "Hole To Hole Clearance", Length, "10mil"),
        ("ALLOWSTACKEDMICROVIAS", "Allow Stacked Micro Vias", Flag, "TRUE"),
    ];
    "MinimumSolderMaskSliver" 53 76 "Manufacturing" "Minimum Solder Mask Sliver" true &[
        ("MINSOLDERMASKWIDTH", "Minimum Solder Mask Sliver", Length, "10mil"),
    ];
    "SilkToSolderMaskClearance" 54 77 "Manufacturing" "Silk To Solder Mask Clearance" true &[
        ("MINSILKSCREENTOMASKGAP", "Silkscreen To Object Minimum Clearance", Length, "10mil"),
        ("CLEARANCETOEXPOSEDCOPPER", "Check Clearance To Exposed Copper", Flag, "TRUE"),
    ];
    "SilkToSilkClearance" 55 78 "Manufacturing" "Silk To Silk Clearance" true &[
        ("SILKTOSILKCLEARANCE", "Silkscreen Text to Any Silkscreen Object Clearance", Length, "10mil"),
    ];
    "NetAntennae" 56 79 "Manufacturing" "Net Antennae" false &[
        ("NETANTENNAETOLERANCE", "Net Antennae Tolerance", Length, "0mil"),
    ];
    "SilkToBoardRegionClearance" 59 99 "Manufacturing" "Silk to Board Region Clearance" false &[];
    "BoardOutlineClearance" 63 106 "Manufacturing" "Board Outline Clearance" false &[
        ("GAP", "Minimum Clearance", Length, "10mil"),
    ];
    "MatchedLengths" 4 27 "High Speed" "Matched Lengths" false &[
        ("TOLERANCE", "Tolerance", Length, "1000mil"),
    ];
    "Length" 3 26 "High Speed" "Length" false &[
        ("MINLIMIT", "Minimum", Length, "0mil"),
        ("MAXLIMIT", "Maximum", Length, "100000mil"),
    ];
    "ComponentClearance" 24 47 "Placement" "Component Clearance" true &[
        ("GAP", "Minimum Horizontal Clearance", Length, "10mil"),
        ("VERTICALGAP", "Minimum Vertical Clearance", Length, "10mil"),
    ];
    "Height" 50 73 "Placement" "Height" false &[
        ("MINHEIGHT", "Minimum", Length, "0mil"),
        ("PREFHEIGHT", "Preferred", Length, "500mil"),
        ("MAXHEIGHT", "Maximum", Length, "1000mil"),
    ];
    "SupplyNets" 41 64 "Signal Integrity" "Supply Nets" false &[
        ("VOLTAGE", "Voltage", Text, " 0.000"),
    ];
];

/// The kinds of rule that are checked while the user works, and those that are checked on demand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checks {
    pub online: Vec<String>,
    pub batch: Vec<String>,
}

const CHECKS: &str = "Design Rule Checker Options6";
const ONLINE: &str = "ONLINERULESETTOCHECK";
const BATCH: &str = "RULESETTOCHECK";

impl Checks {
    /// Files list the numbers of the kinds, the same that are in front of the rules' records.
    pub fn read(fields: &Params) -> Self {
        let read = |key: &str| {
            let list = fields.get(key).unwrap_or_default();
            let numbers: Vec<u8> = list
                .split(',')
                .filter_map(|n| n.trim().parse().ok())
                .collect();
            let kinds = KINDS.iter().filter(|k| numbers.contains(&k.head));
            kinds.map(|k| k.name.to_owned()).collect()
        };
        Self {
            online: read(ONLINE),
            batch: read(BATCH),
        }
    }

    pub fn read_stream(bytes: &[u8]) -> Option<Self> {
        let records = altium_io::Records::parse(altium_io::Layout::Blocks, bytes)?;
        Some(Self::read(&records.items.first()?.params()?))
    }
}

/// What the rule editor calls a kind of rule.
pub(crate) fn rule_label(name: &str) -> &str {
    kind_of(name).map_or(name, |k| k.label)
}

fn kind_of(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.name == name)
}

/// What the rule editor has to know about a field.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleField {
    pub key: &'static str,
    pub label: &'static str,
    /// What the file says and what the user sees, if it is a choice.
    pub choices: Vec<(&'static str, &'static str)>,
    /// What a new rule has.
    pub value: FieldValue,
    /// For one kind of object. Only some rules have it, and new ones don't.
    pub is_special: bool,
}

/// A kind of rule that the rule editor knows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleKind {
    pub name: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub is_pair: bool,
    /// Whether the rule check knows it.
    pub is_checked: bool,
    pub fields: Vec<RuleField>,
}

pub fn rule_kinds() -> Vec<RuleKind> {
    let field = |(key, label, form, default): &Field| RuleField {
        key,
        label,
        choices: match form {
            Choice(choices) => choices.to_vec(),
            _ => Vec::new(),
        },
        value: read(*form, default),
        is_special: key.contains('.'),
    };
    let kind = |k: &Kind| RuleKind {
        name: k.name,
        group: k.group,
        label: k.label,
        is_pair: k.is_pair,
        is_checked: crate::board::CHECKED.contains(&k.name),
        fields: k.fields.iter().map(field).collect(),
    };
    KINDS.iter().map(kind).collect()
}

/// A rule, as it is or as it should be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignRule {
    /// Its place in the file. `None` for a new one.
    pub position: Option<usize>,
    pub kind: String,
    pub name: String,
    pub comment: String,
    pub unique_id: String,
    pub enabled: bool,
    /// 1 comes first among rules of the kind.
    pub priority: i32,
    pub scopes: [String; 2],
    pub fields: Vec<(String, FieldValue)>,
}

const SCOPES: [&str; 2] = ["SCOPE1EXPRESSION", "SCOPE2EXPRESSION"];

fn read(form: Form, text: &str) -> FieldValue {
    let text = text.trim();
    match form {
        Length => FieldValue::Length(text.trim_end_matches("mil").parse().unwrap_or(0.0)),
        Flag => FieldValue::Flag(text.eq_ignore_ascii_case("TRUE")),
        Text | Choice(_) => FieldValue::Text(text.to_owned()),
    }
}

fn flag(on: bool) -> &'static str {
    if on { "TRUE" } else { "FALSE" }
}

fn rule(position: usize, fields: &Params) -> DesignRule {
    let get = |key: &str| fields.get(key).unwrap_or_default();
    let kind = get("RULEKIND");
    let known = kind_of(&kind).map_or(&[][..], |k| k.fields);
    // Older files don't have every field.
    let known = known.iter().filter(|(key, ..)| fields.has(key));
    let values = known.map(|(key, _, form, _)| ((*key).to_owned(), read(*form, &get(key))));
    DesignRule {
        position: Some(position),
        name: get("NAME"),
        comment: get("COMMENT"),
        unique_id: get("UNIQUEID"),
        enabled: !get("ENABLED").eq_ignore_ascii_case("FALSE"),
        priority: get("PRIORITY").trim().parse().unwrap_or(1),
        scopes: SCOPES.map(get),
        fields: values.collect(),
        kind,
    }
}

/// Writes a field, and others that say the same.
fn write(fields: &mut Params, kind: &Kind, key: &str, value: &FieldValue) -> Outcomes<()> {
    let unknown = || Fault::Field(key.to_owned());
    let (_, _, form, _) = kind
        .fields
        .iter()
        .find(|f| f.0 == key)
        .ok_or_else(unknown)?;
    let text = match (form, value) {
        (Length, FieldValue::Length(mils)) if mils.is_finite() => mil(*mils),
        (Flag, FieldValue::Flag(on)) => flag(*on).to_owned(),
        (Text, FieldValue::Text(text)) if !text.contains('|') => text.clone(),
        (Choice(choices), FieldValue::Text(text)) if choices.iter().any(|c| c.0 == *text) => {
            text.clone()
        }
        _ => return Err(unknown()),
    };
    fields.set(key, &text);
    if key == "GAP" && fields.has("GENERICCLEARANCE") {
        fields.set("GENERICCLEARANCE", &text);
    }
    // Widths and gaps can differ between layers. Setting one for the rule sets it for all of them.
    let ending = match (kind.name, key) {
        ("Width", "MINLIMIT") => "_MINWIDTH",
        ("Width", "MAXLIMIT") => "_MAXWIDTH",
        ("Width", "PREFEREDWIDTH") => "_PREFWIDTH",
        ("DiffPairsRouting", "MINLIMIT") => "_MINGAP",
        ("DiffPairsRouting", "MAXLIMIT") => "_MAXGAP",
        ("DiffPairsRouting", "MOSTFREQGAP") => "_PREFGAP",
        _ => return Ok(()),
    };
    let layers: Vec<_> = fields.keys().filter(|k| k.ends_with(ending)).collect();
    for layer in layers {
        fields.set(&layer, &text);
    }
    Ok(())
}

/// What is wrong with the values of a rule.
fn problem(rule: &DesignRule) -> Option<&'static str> {
    let length = |key: &str| {
        let field = rule.fields.iter().find(|(k, _)| k == key)?;
        match field.1 {
            FieldValue::Length(mils) => Some(mils),
            _ => None,
        }
    };
    // Parts may overlap, and so may legends and openings in masks. Nothing else has a size below 0.
    let may_be_less = [
        "ComponentClearance",
        "SilkToSilkClearance",
        "SilkToSolderMaskClearance",
    ];
    let may_be_less = may_be_less.contains(&&*rule.kind) || rule.kind.ends_with("MaskExpansion");
    let mut keys = rule.fields.iter().map(|(key, _)| key);
    if !may_be_less && keys.any(|key| length(key).is_some_and(|mils| mils < 0.0)) {
        return Some("a length can't be less than 0");
    }
    let limits = [
        ("MINLIMIT", "PREFEREDWIDTH", "MAXLIMIT"),
        ("MINLIMIT", "MOSTFREQGAP", "MAXLIMIT"),
        ("MINLIMIT", "MINLIMIT", "MAXLIMIT"),
        ("MINWIDTH", "WIDTH", "MAXWIDTH"),
        ("MINHOLEWIDTH", "HOLEWIDTH", "MAXHOLEWIDTH"),
        ("MINHEIGHT", "PREFHEIGHT", "MAXHEIGHT"),
        ("MINSIZE", "PREFEREDSIZE", "MAXSIZE"),
        ("MINHOLESIZE", "PREFEREDHOLESIZE", "MAXHOLESIZE"),
    ];
    let is_out_of_order = |(least, best, most): (&str, &str, &str)| {
        let (Some(least), Some(best), Some(most)) = (length(least), length(best), length(most))
        else {
            return false;
        };
        least > best || best > most
    };
    let wrong = limits.into_iter().any(is_out_of_order);
    wrong.then_some("the smallest value has to come first, then the preferred, then the largest")
}

/// Whether the list of guids uses a number for a kind of rule.
fn is_rule(number: u8) -> bool {
    matches!(number, 23..=79) || KINDS.iter().any(|k| k.guid == number)
}

impl Board<'_> {
    pub fn rules(&mut self) -> Outcomes<Vec<DesignRule>> {
        let items = self.list(RULES)?.items.iter().enumerate();
        let rules = items.filter_map(|(at, r)| Some(rule(at, &r.params()?)));
        Ok(rules.collect())
    }

    /// Sets which kinds are checked. Numbers of other kinds stay in the lists.
    pub fn set_checks(&mut self, checks: &Checks) -> Outcomes<()> {
        self.change_fields(CHECKS, 0, |fields| {
            for (key, wanted) in [(ONLINE, &checks.online), (BATCH, &checks.batch)] {
                let list = fields.get(key).unwrap_or_default();
                let old: BTreeSet<u8> = list
                    .split(',')
                    .filter_map(|n| n.trim().parse().ok())
                    .collect();
                let mut new = old.clone();
                for kind in KINDS {
                    match wanted.iter().any(|w| w == kind.name) {
                        true => new.insert(kind.head),
                        false => new.remove(&kind.head),
                    };
                }
                if new != old {
                    let numbers: Vec<_> = new.iter().map(u8::to_string).collect();
                    fields.set(key, &numbers.join(","));
                }
            }
        })
    }

    /// Makes the rules what they should be. Those that aren't listed are removed.
    pub fn set_rules(&mut self, wanted: &[DesignRule]) -> Outcomes<()> {
        let now = self.rules()?;
        for (at, one) in wanted.iter().enumerate() {
            if one.name.trim().is_empty() {
                return Err(Fault::NoName);
            }
            let is_same = |o: &&DesignRule| o.name.eq_ignore_ascii_case(&one.name);
            // Altium keeps names apart, but not every file does, so only new clashes count.
            let is_new = |o: &DesignRule| now.iter().all(|n| n != o);
            if let Some(other) = wanted[..at].iter().find(is_same)
                && (is_new(one) || is_new(other))
            {
                return Err(Fault::RuleName(one.name.clone()));
            }
            let texts = [&one.name, &one.comment, &one.scopes[0], &one.scopes[1]];
            if texts.iter().any(|t| t.contains(['|', '\0'])) {
                return Err(Fault::Field(one.name.clone()));
            }
            // What was wrong already doesn't keep anyone from changing something else.
            let old = now
                .iter()
                .find(|n| n.position == one.position && n.position.is_some());
            let was_wrong = old.is_some_and(|o| problem(o).is_some());
            if let Some(problem) = problem(one).filter(|_| is_new(one) && !was_wrong) {
                return Err(Fault::RuleValue(one.name.clone(), problem));
            }
        }
        let mut changed = BTreeSet::new();
        for one in wanted {
            let Some(at) = one.position else { continue };
            let old = now
                .iter()
                .find(|r| r.position == Some(at))
                .ok_or(Fault::Missing)?;
            if old != one {
                self.change_rule(at, old, one)?;
                changed.insert(at);
            }
        }
        for one in wanted.iter().filter(|r| r.position.is_none()) {
            self.add_rule(one)?;
        }
        let kept: BTreeSet<_> = wanted.iter().filter_map(|r| r.position).collect();
        let gone: BTreeSet<_> = now.iter().filter_map(|r| r.position).collect();
        let gone: BTreeSet<_> = gone.difference(&kept).copied().collect();
        self.remove_rules(&gone, &changed)
    }

    /// Removes rules, and lets what refers to the others follow. Marks of violations of those that
    /// changed go as well.
    pub(super) fn remove_rules(
        &mut self,
        gone: &BTreeSet<usize>,
        changed: &BTreeSet<usize>,
    ) -> Outcomes<()> {
        super::retain(self.list(RULES)?, gone);
        if !gone.is_empty() {
            self.follow_guids_as(&is_rule, gone);
        }
        self.follow_rules(gone, changed)
    }

    fn change_rule(&mut self, at: usize, old: &DesignRule, new: &DesignRule) -> Outcomes<()> {
        let mut result = Ok(());
        self.change_fields(RULES, at, |fields| {
            let texts = [
                ("NAME", &old.name, &new.name),
                ("COMMENT", &old.comment, &new.comment),
                (SCOPES[0], &old.scopes[0], &new.scopes[0]),
                (SCOPES[1], &old.scopes[1], &new.scopes[1]),
            ];
            for (key, _, to) in texts.into_iter().filter(|(_, from, to)| from != to) {
                fields.set(key, to);
            }
            if old.enabled != new.enabled {
                fields.set("ENABLED", flag(new.enabled));
            }
            if old.priority != new.priority {
                fields.set("PRIORITY", &new.priority.to_string());
            }
            for (key, value) in &new.fields {
                if old.fields.iter().any(|(k, v)| k == key && v == value) {
                    continue;
                }
                let kind = kind_of(&old.kind).ok_or(Fault::Field(key.clone()));
                let written = kind.and_then(|kind| write(fields, kind, key, value));
                if written.is_err() {
                    result = written;
                }
            }
        })?;
        result
    }

    fn add_rule(&mut self, new: &DesignRule) -> Outcomes<()> {
        let kind = kind_of(&new.kind).ok_or(Fault::Field(new.kind.clone()))?;
        let is_newer = self.is_newer()?;
        let list = self.list(RULES)?;
        let starts = list.items.first().and_then(|r| r.blocks.first());
        let bar = starts.is_some_and(|b| b.data.starts_with(b"|"));
        let same = list.items.iter().filter_map(Record::params);
        let same = same
            .into_iter()
            .find(|p| p.get("RULEKIND").as_deref() == Some(kind.name));
        let mut fields = match same {
            // Rules of a kind have the same fields, some of which we don't know.
            Some(like) => like,
            None => {
                let keepout = if is_newer { "KEEPOUT=FALSE|" } else { "" };
                let own = kind
                    .fields
                    .iter()
                    .map(|(key, _, _, value)| format!("|{key}={value}"));
                let text = format!(
                    "{}SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|\
                     USERROUTED=TRUE|{keepout}UNIONINDEX=0|RULEKIND={}|NETSCOPE=AnyNet|\
                     LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME=|\
                     ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=|DEFINEDBYLOGICALDOCUMENT=FALSE{}\0",
                    if bar { "|" } else { "" },
                    kind.name,
                    own.collect::<String>()
                );
                Params::parse(text.as_bytes())
            }
        };
        fields.set("NAME", &new.name);
        fields.set("COMMENT", &new.comment);
        fields.set("UNIQUEID", &unique_id());
        fields.set("ENABLED", flag(new.enabled));
        fields.set("PRIORITY", &new.priority.to_string());
        fields.set("DEFINEDBYLOGICALDOCUMENT", "FALSE");
        for (key, scope) in SCOPES.into_iter().zip(&new.scopes) {
            fields.set(key, scope);
        }
        for (key, value) in &new.fields {
            if fields.has(key) {
                write(&mut fields, kind, key, value)?;
            }
        }
        let mut record = Record::from_params(&fields);
        record.head = vec![kind.head, 0];
        let list = self.list(RULES)?;
        let at = list.items.len();
        list.items.push(record);
        self.add_guid_as(kind.guid, at);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::mils_of;
    use super::*;

    /// The numbers and fields above are what the samples have.
    #[test]
    fn kinds_match_the_samples() {
        let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        let files = [
            "altiumsharp/TestData/MAX5719 Breakout.PcbDoc",
            "altiumsharp/TestData/VCOCXO Breakout.PcbDoc",
            "altiumsharp/TestData/SPI Isolator.PcbDoc",
            "lorabug/PCBFireflyCaseV4.PcbDoc",
            "odrive/v3/PCB.PcbDoc",
            "oak/BG0250TG_DepthAI_Mono_Camera/PCB/BG0250TG.PcbDoc",
        ];
        let mut seen = BTreeSet::new();
        for file in files {
            let bytes = std::fs::read(corpus.join(file)).unwrap();
            let package = altium_io::Package::open(bytes).unwrap();
            let rules = package.records("/Rules6/Data").unwrap().items;
            let guids = package.contents().streams.get("/PrimitiveGuids/Data");
            let guids = guids.map_or(&[][..], |g| g.as_chunks::<24>().0);
            for (at, record) in rules.iter().enumerate() {
                let fields = record.params().unwrap();
                let name = fields.get("RULEKIND").unwrap();
                if name == super::super::room::KIND {
                    let is_own = |g: &[u8; 24]| g[0] == 45 && usize::from(g[4]) == at;
                    assert_eq!(record.head, [22, 0], "{file}: {name}");
                    assert!(
                        guids.is_empty() || guids.iter().any(is_own),
                        "{file}: {name}"
                    );
                    continue;
                }
                let Some(kind) = kind_of(&name) else {
                    // It is here for its rule about the length, and has others that aren't known yet.
                    assert!(file.starts_with("oak"), "{file} has {name}");
                    continue;
                };
                seen.insert(kind.name);
                assert_eq!(record.head, [kind.head, 0], "{file}: {name}");
                let mut listed = guids.iter().filter(|g| g[0] == kind.guid);
                let is_own = |g: &[u8; 24]| usize::from(g[4]) == at;
                assert!(
                    guids.is_empty() || listed.any(is_own),
                    "{file}: guid of {name}"
                );
                for (key, _, form, _) in kind.fields {
                    let Some(text) = fields.get(key) else {
                        continue;
                    };
                    if let Choice(choices) = form {
                        assert!(choices.iter().any(|c| c.0 == text), "{name} {key}: {text}");
                    }
                    if let Length = form {
                        assert!(text.ends_with("mil"), "{name} {key}: {text}");
                        assert!(mils_of(&fields, key).is_finite());
                    }
                }
            }
        }
        assert_eq!(seen.len(), KINDS.len(), "only {seen:?} are in the samples");
    }
}
