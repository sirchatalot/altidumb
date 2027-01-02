//! Checks a compiled project the way "Validate PCB Project" does, by the project's own levels.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use altium::CoordPoint;
use altium::enums::PinElectricalType;
use altium::render::SchItem;
use serde::Serialize;

use crate::compile::{Bus, Facts, Netlist, ProjectNet, harness_entry_point, natural, repeat};
use crate::nets::{Contact, contacts, key, touches};
use crate::project::{Level, Matrix, Options, Scope};
use crate::project_options::CheckLevel;
use crate::schematic::{designator, electrical_type, io_type, sheet_file, sheet_symbol_name};

/// Where on a board something is wrong, to be shown there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Mark {
    /// The two nearest points of what is too close, for example. The same point twice if there is
    /// only one place.
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub layer: i32,
    /// The length that the rule asks for, and whether it is the most instead of the least.
    pub limit: Option<(f64, bool)>,
}

/// Something that a project's rules don't allow.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Violation {
    pub level: Level,
    pub text: String,
    /// The sheet, unless it is about the whole project.
    pub path: Option<PathBuf>,
    /// Object numbers on that sheet.
    pub objects: Vec<u32>,
    /// The kind of design rule, for boards.
    pub rule: String,
    pub mark: Option<Mark>,
}

/// The kinds that are checked. Altium numbers them this way in project files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    OffGrid = 1,
    MissingSheet = 3,
    PortNotLinked = 5,
    EntryNotLinked = 6,
    UnconnectedWire = 8,
    NoDrivingSource = 10,
    FloatingInput = 11,
    MultipleNames = 14,
    Undesignated = 31,
    DuplicateDesignator = 32,
    DuplicateNets = 34,
    DuplicateEntries = 36,
    DuplicatePorts = 37,
    FloatingLabel = 57,
    FloatingPower = 58,
    SinglePin = 59,
    SeveralTopSheets = 65,
    // The numbers that Altium has for these aren't known, so projects can't say how to report them. They
    // are warnings, and these numbers are ours.
    BusSyntax = 1000,
    DuplicatePins,
    UnusedSubPart,
    SeveralHarnessTypes,
    UnconnectedHarnessEntry,
    FloatingDirective,
    OutsideSheet,
    MissingPositiveNet,
    MissingNegativeNet,
    ParameterWithoutValue,
    UnreadableSheet,
    UnclearNoErc,
    NamesDifferInSpaces,
}

/// Those that projects can set, with Altium's names and groups for them.
const NAMED: [(Kind, &str, &str); 17] = [
    (
        Kind::DuplicateDesignator,
        "Components",
        "Duplicate Part Designators",
    ),
    (
        Kind::DuplicateEntries,
        "Components",
        "Sheet Symbol with duplicate entries",
    ),
    (
        Kind::Undesignated,
        "Components",
        "Un-Designated parts requiring annotation",
    ),
    (
        Kind::MissingSheet,
        "Documents",
        "Missing child sheet for sheet symbol",
    ),
    (
        Kind::SeveralTopSheets,
        "Documents",
        "Multiple Top-Level Documents",
    ),
    (
        Kind::PortNotLinked,
        "Documents",
        "Port not linked to parent sheet symbol",
    ),
    (
        Kind::EntryNotLinked,
        "Documents",
        "Sheet Entry not linked to child sheet",
    ),
    (Kind::DuplicateNets, "Nets", "Duplicate Nets"),
    (Kind::FloatingLabel, "Nets", "Floating net labels"),
    (Kind::FloatingPower, "Nets", "Floating power objects"),
    (
        Kind::FloatingInput,
        "Nets",
        "Nets containing floating input pins",
    ),
    (Kind::MultipleNames, "Nets", "Nets with multiple names"),
    (Kind::NoDrivingSource, "Nets", "Nets with no driving source"),
    (Kind::SinglePin, "Nets", "Nets with only one pin"),
    (
        Kind::DuplicatePorts,
        "Nets",
        "Sheets containing duplicate ports",
    ),
    (Kind::UnconnectedWire, "Nets", "Unconnected wires"),
    (Kind::OffGrid, "Others", "Off-grid object"),
];

/// How a project wants the kinds reported that it can say this about.
pub(crate) fn levels(options: &Options) -> Vec<CheckLevel> {
    let named = NAMED.iter().map(|(kind, group, name)| CheckLevel {
        number: *kind as usize,
        group: (*group).to_owned(),
        name: (*name).to_owned(),
        level: kind.level(options),
    });
    named.collect()
}

impl Kind {
    fn level(self, options: &Options) -> Level {
        let set = options.levels.get(&(self as usize)).copied();
        set.unwrap_or(match self {
            Self::SinglePin => Level::NoReport,
            Self::MissingSheet
            | Self::PortNotLinked
            | Self::EntryNotLinked
            | Self::FloatingInput
            | Self::DuplicateDesignator
            | Self::DuplicateNets
            | Self::DuplicateEntries
            | Self::SeveralTopSheets
            | Self::UnreadableSheet => Level::Error,
            _ => Level::Warning,
        })
    }
}

/// One sheet with its contacts.
struct Checked<'a> {
    path: &'a PathBuf,
    facts: Facts<'a>,
    contacts: Vec<Contact>,
    items: HashMap<u32, SchItem>,
    /// Nets with a No ERC directive on them.
    excused: HashSet<u32>,
    /// No ERC directives on several nets, where wires cross. Nobody can tell which is meant, so they excuse none (#73).
    unclear: Vec<u32>,
}

struct Checker<'a> {
    options: &'a Options,
    netlist: &'a Netlist,
    sheets: Vec<Checked<'a>>,
    found: Vec<Violation>,
}

/// Lists what is wrong with a project, with the worst first.
pub fn check(options: &Options, netlist: &Netlist) -> Vec<Violation> {
    let sheets = netlist.documents.iter().filter_map(|(path, document)| {
        let page = document.pages.first()?;
        let sheet = page.content.sheet()?;
        Some(Checked::of(path, Facts::of(page, sheet)))
    });
    let mut checker = Checker {
        options,
        netlist,
        sheets: sheets.collect(),
        found: Vec::new(),
    };
    checker.check_hierarchy();
    for sheet in 0..checker.sheets.len() {
        checker.check_sheet(sheet);
    }
    checker.check_parts();
    for net in &netlist.nets {
        checker.check_net(net);
    }
    checker.check_pairs();
    checker.check_names();
    checker.check_spaces();
    checker.check_documents();
    let mut found = checker.found;
    found.sort_by_key(|v| std::cmp::Reverse(v.level));
    let mut seen = HashSet::new();
    found.retain(|v| seen.insert((v.path.clone(), v.text.clone())));
    found
}

/// A place on a sheet, as `3400mil,500mil`.
pub(crate) fn place(at: (i32, i32)) -> String {
    let mils = |v: i32| (f64::from(v) / 10.0).round() / 1000.0;
    format!("{}mil,{}mil", mils(at.0), mils(at.1))
}

impl<'a> Checked<'a> {
    fn of(path: &'a PathBuf, facts: Facts<'a>) -> Self {
        let found = contacts(facts.data, |item| {
            facts.objects.get(&item).copied().unwrap_or(u32::MAX)
        });
        let items = facts.objects.iter().map(|(item, n)| (*n, *item)).collect();
        let mut sheet = Self {
            path,
            facts,
            contacts: found,
            items,
            excused: HashSet::new(),
            unclear: Vec::new(),
        };
        for (number, mark) in sheet.facts.data.no_ercs.iter().enumerate() {
            if !mark.is_active {
                continue;
            }
            let at = key(mark.location);
            let on = sheet.contacts.iter().filter(|c| is_on(c, at));
            let nets = on.filter_map(|c| sheet.facts.page.object(c.object)?.net);
            let nets: BTreeSet<_> = nets.collect();
            if nets.len() > 1 {
                let object = sheet.facts.objects.get(&SchItem::NoErc(number)).copied();
                sheet.unclear.extend(object);
            } else {
                sheet.excused.extend(nets);
            }
        }
        sheet
    }

    fn contact(&self, object: u32) -> Option<&Contact> {
        self.contacts.iter().find(|c| c.object == object)
    }

    fn at(&self, object: u32) -> String {
        let point = self.contact(object).and_then(|c| c.points.first());
        point.map(|p| place(*p)).unwrap_or_default()
    }

    /// Whether anything else is where this is.
    fn is_alone(&self, contact: &Contact) -> bool {
        let others = self.contacts.iter().filter(|c| c.object != contact.object);
        let touching = |c: &Contact| {
            contact.points.iter().any(|p| is_on(c, *p))
                || contact.line && c.points.iter().any(|p| is_on(contact, *p))
        };
        !others.into_iter().any(touching) && !contact.points.iter().any(|p| self.on_bundle(*p))
    }

    /// Whether a bus, a bus entry or part of a harness is at a place.
    fn on_bundle(&self, at: (i32, i32)) -> bool {
        let d = self.facts.data;
        let on = |line: &[CoordPoint]| line.windows(2).any(|l| touches(at, key(l[0]), key(l[1])));
        d.buses.iter().any(|b| on(&b.vertices))
            || d.signal_harnesses.iter().any(|h| on(&h.vertices))
            || d.bus_entries.iter().any(|b| on(&[b.location, b.corner]))
            || d.harness_connectors.iter().any(|h| {
                let (x, y) = (h.location.x, h.location.y);
                let (right, bottom) = (x + h.x_size, y - h.y_size);
                let (px, py) = at;
                let [x, y, right, bottom] = [
                    key(CoordPoint::new(x, y)).0,
                    key(CoordPoint::new(x, y)).1,
                    key(CoordPoint::new(right, bottom)).0,
                    key(CoordPoint::new(right, bottom)).1,
                ];
                (x..=right).contains(&px) && (bottom..=y).contains(&py)
            })
    }

    /// The row of the connection matrix for something, with its kind and its name in messages.
    fn row(&self, object: u32) -> Option<(usize, String, String)> {
        let d = self.facts.data;
        let direction = |io| match io {
            2 => 0,
            1 => 1,
            3 => 2,
            _ => 3,
        };
        match *self.items.get(&object)? {
            SchItem::Pin(i, j) => {
                let pin = &d.components[i].pins[j];
                let name = &self.facts.page.objects[object as usize].name;
                let kind = format!("{} Pin", electrical_type(pin));
                Some((pin.electrical_type as usize, kind, format!("Pin {name}")))
            }
            SchItem::Port(i) => {
                let port = &d.ports[i];
                let kind = format!("{} Port", io_type(port.io_type));
                Some((
                    8 + direction(port.io_type),
                    kind,
                    format!("Port {}", port.name),
                ))
            }
            SchItem::SheetEntry(i, j) => {
                let entry = &d.sheet_symbols[i].entries[j];
                let kind = format!("{} Sheet Entry", io_type(entry.io_type));
                let name = format!("Sheet Entry {}-{}", sheet_symbol_name(d, i), entry.name);
                Some((12 + direction(entry.io_type), kind, name))
            }
            _ => None,
        }
    }
}

impl Checked<'_> {
    /// The directive for differential pairs that is on a net.
    fn pair_directive_on(&self, net: u32) -> Option<u32> {
        let d = self.facts.data;
        let mut sets = d.parameter_sets.iter().enumerate();
        let (i, _) = sets.find(|(_, set)| {
            let at = key(set.location);
            self.facts.is_for_pair(set)
                && self.contacts.iter().any(|c| {
                    let object = self.facts.page.object(c.object);
                    object.is_some_and(|o| o.net == Some(net)) && is_on(c, at)
                })
        })?;
        self.facts.objects.get(&SchItem::ParameterSet(i)).copied()
    }

    /// Things that look like mistakes, whatever else is in the project.
    fn oddities(&self) -> Vec<(Kind, String, Vec<u32>)> {
        let d = self.facts.data;
        let mut found = Vec::new();
        let object = |item: SchItem| self.facts.objects.get(&item).copied();
        let mut add = |kind: Kind, text: String, item: SchItem| {
            found.push((kind, text, object(item).into_iter().collect()));
        };
        let on_line = |line: &[CoordPoint], at: (i32, i32)| {
            line.windows(2).any(|s| touches(at, key(s[0]), key(s[1])))
        };

        for (i, label) in d.net_labels.iter().enumerate() {
            let text = label.text.trim();
            let looks_like_range = text.contains("..") && text.contains('[');
            let at = key(label.location);
            let on_bus = d.buses.iter().any(|b| on_line(&b.vertices, at));
            if on_bus && looks_like_range && Bus::parse(text).is_none() {
                let text = format!("Bus range syntax error in {text}");
                add(Kind::BusSyntax, text, SchItem::NetLabel(i));
            }
        }

        for (i, component) in d.components.iter().enumerate() {
            let shown = component.pins.iter().filter(|p| component.shows(&p.common));
            let mut seen = HashSet::new();
            let mut twice = BTreeSet::new();
            for number in shown.filter_map(|p| p.designator.as_deref()) {
                if !number.is_empty() && !seen.insert(number) {
                    twice.insert(number);
                }
            }
            if !twice.is_empty() {
                let numbers: Vec<_> = twice.into_iter().collect();
                let text = format!(
                    "Component {} has duplicate pins ({})",
                    designator(component),
                    numbers.join(",")
                );
                add(Kind::DuplicatePins, text, SchItem::Component(i));
            }
        }

        for types in self.facts.harness_types() {
            let names: BTreeSet<_> = types.iter().map(|(_, name)| name.as_str()).collect();
            if names.len() > 1 {
                let names: Vec<_> = names.into_iter().collect();
                let text = format!("Harness has multiple harness types ({})", names.join(","));
                add(
                    Kind::SeveralHarnessTypes,
                    text,
                    SchItem::HarnessConnector(types[0].0),
                );
            }
        }
        for (i, connector) in d.harness_connectors.iter().enumerate() {
            for (j, entry) in connector.entries.iter().enumerate() {
                let at = key(harness_entry_point(connector, entry));
                if !self.contacts.iter().any(|c| is_on(c, at)) {
                    let text = format!("Unconnected Harness Entry {} at {}", entry.name, place(at));
                    add(
                        Kind::UnconnectedHarnessEntry,
                        text,
                        SchItem::HarnessEntry(i, j),
                    );
                }
            }
        }

        for (i, set) in d.parameter_sets.iter().enumerate() {
            let at = key(set.location);
            let on_blanket = d.blankets.iter().any(|b| {
                let mut ring = b.vertices.clone();
                ring.extend(b.vertices.first().copied());
                on_line(&ring, at)
            });
            let name = set.name.as_deref().unwrap_or_default();
            if !on_blanket && !self.contacts.iter().any(|c| is_on(c, at)) && !self.on_bundle(at) {
                let text = format!("Floating Directive {name} at {}", place(at));
                add(Kind::FloatingDirective, text, SchItem::ParameterSet(i));
            }
            for p in self
                .facts
                .parameters_of(set)
                .filter(|p| p.value.trim().is_empty())
            {
                let text = format!("Net Parameter {} of {name} has no value", p.name);
                add(Kind::ParameterWithoutValue, text, SchItem::ParameterSet(i));
            }
        }

        if let Some(sheet) = d.sheet() {
            let rect = sheet.rect();
            let is_out = |p: CoordPoint| {
                p.x < rect.min.x || p.y < rect.min.y || p.x > rect.max.x || p.y > rect.max.y
            };
            let mut add_out = |what: &str, at: CoordPoint, item: SchItem| {
                if is_out(at) {
                    let text = format!("{what} is outside the sheet at {}", place(key(at)));
                    add(Kind::OutsideSheet, text, item);
                }
            };
            for (i, c) in d.components.iter().enumerate() {
                let name = format!("Part {}", designator(c));
                add_out(&name, c.location, SchItem::Component(i));
            }
            for (i, w) in d.wires.iter().enumerate() {
                if let Some(at) = w.vertices.iter().copied().find(|p| is_out(*p)) {
                    add_out("Wire", at, SchItem::Wire(i));
                }
            }
        }
        found
    }
}

fn is_on(contact: &Contact, at: (i32, i32)) -> bool {
    if contact.line {
        contact.points.windows(2).any(|l| touches(at, l[0], l[1]))
    } else {
        contact.points.iter().any(|p| touches(at, *p, *p))
    }
}

/// Whether a name stands for more than one signal.
fn is_bundle(name: &str) -> bool {
    Bus::parse(name).is_some() || repeat(name).is_some()
}

impl Checker<'_> {
    fn add(&mut self, kind: Kind, sheet: Option<usize>, text: String, objects: Vec<u32>) {
        self.add_at(kind.level(self.options), sheet, text, objects);
    }

    fn add_at(&mut self, level: Level, sheet: Option<usize>, text: String, objects: Vec<u32>) {
        if level != Level::NoReport {
            self.found.push(Violation {
                level,
                text,
                path: sheet.map(|s| self.sheets[s].path.clone()),
                objects,
                rule: String::new(),
                mark: None,
            });
        }
    }

    /// Checks that sheet symbols and their sheets fit together.
    fn check_hierarchy(&mut self) {
        let netlist = self.netlist;
        let mut found = Vec::new();
        for (s, sheet) in self.sheets.iter().enumerate() {
            let d = sheet.facts.data;
            for i in 0..d.sheet_symbols.len() {
                let mut below = netlist.sheets.iter().filter(|child| {
                    let parent = child.parent.map(|p| netlist.sheets[p].document);
                    parent == Some(s) && child.symbol == i
                });
                let symbol = sheet.facts.objects.get(&SchItem::SheetSymbol(i));
                let objects: Vec<_> = symbol.copied().into_iter().collect();
                let Some(child) = below.next() else {
                    let (file, name) = (sheet_file(d, i), sheet_symbol_name(d, i));
                    let text = format!("Missing child-sheet in {file} in Symbol {name}");
                    found.push((Kind::MissingSheet, s, text, objects));
                    continue;
                };
                if matches!(netlist.scope, Scope::Flat | Scope::Global) {
                    continue;
                }
                let entries = &d.sheet_symbols[i].entries;
                let inside = |name: &str| {
                    let parts = repeat(name);
                    let name = parts.and_then(|p| p.first().cloned());
                    name.map(|n| n.to_uppercase())
                };
                let entry_name = |n: &str| inside(n).unwrap_or_else(|| n.to_uppercase());
                let below = &self.sheets[child.document];
                let ports = &below.facts.data.ports;
                for (j, entry) in entries.iter().enumerate() {
                    let name = entry_name(&entry.name);
                    if !ports.iter().any(|p| p.name.to_uppercase() == name) {
                        let object = sheet.facts.objects.get(&SchItem::SheetEntry(i, j));
                        let object = object.copied().unwrap_or(u32::MAX);
                        let at = sheet.at(object);
                        let text =
                            format!("Sheet-Entry {} not matched to Port at {at}", entry.name);
                        found.push((Kind::EntryNotLinked, s, text, vec![object]));
                    }
                }
                for (j, port) in ports.iter().enumerate() {
                    let name = port.name.to_uppercase();
                    if !entries.iter().any(|e| entry_name(&e.name) == name) {
                        let object = below.facts.objects.get(&SchItem::Port(j));
                        let at = place(key(port.location));
                        let text = format!("Port {} not matched to Sheet-Entry at {at}", port.name);
                        let objects = object.copied().into_iter().collect();
                        found.push((Kind::PortNotLinked, child.document, text, objects));
                    }
                }
            }
        }
        for (kind, sheet, text, objects) in found {
            self.add(kind, Some(sheet), text, objects);
        }
        let top = netlist.sheets.iter().filter(|s| s.parent.is_none());
        let names: Vec<_> = top
            .filter_map(|s| netlist.documents[s.document].0.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .collect();
        let has_children = netlist.sheets.iter().any(|s| s.parent.is_some());
        if has_children && names.len() > 1 {
            let text = format!("Multiple top level documents: {}", names.join(", "));
            self.add(Kind::SeveralTopSheets, None, text, Vec::new());
        }
    }

    /// Checks what can be seen on a sheet alone.
    fn check_sheet(&mut self, s: usize) {
        let sheet = &self.sheets[s];
        let d = sheet.facts.data;
        let page = sheet.facts.page;
        let mut found: Vec<(Level, String, Vec<u32>)> = Vec::new();
        let mut add = |kind: Kind, text: String, objects: Vec<u32>| {
            found.push((kind.level(self.options), text, objects));
        };
        let grid = d
            .sheet()
            .and_then(|s| s.snap_grid)
            .map(|g| key(CoordPoint::new(g, g)).0);
        for object in &sheet.unclear {
            let Some(SchItem::NoErc(mark)) = sheet.items.get(object) else {
                continue;
            };
            let at = place(key(d.no_ercs[*mark].location));
            let text =
                format!("No ERC directive at {at} is on several nets. Move it onto one wire");
            add(Kind::UnclearNoErc, text, vec![*object]);
        }
        for contact in &sheet.contacts {
            let Some(object) = page.object(contact.object) else {
                continue;
            };
            let at = sheet.at(contact.object);
            let objects = vec![contact.object];
            let off = |v: i32| {
                grid.is_some_and(|g| g > 0 && (v % g).abs().min(g - (v % g).abs()) > 1_000)
            };
            if matches!(
                object.kind,
                "Pin" | "Port" | "Net Label" | "Power Port" | "Off Sheet Connector"
            ) && contact.points.first().is_some_and(|p| off(p.0) || off(p.1))
            {
                let text = format!("Off grid {} {} at {at}", object.kind, object.name);
                add(Kind::OffGrid, text, objects.clone());
            }
            if object.net.is_some_and(|n| sheet.excused.contains(&n)) || !sheet.is_alone(contact) {
                continue;
            }
            match object.kind {
                "Net Label" => {
                    let text = format!("Floating Net Label {}", object.name);
                    add(Kind::FloatingLabel, text, objects);
                }
                "Power Port" | "Off Sheet Connector" => {
                    let text = format!("Floating Power Object {}", object.name);
                    add(Kind::FloatingPower, text, objects);
                }
                _ => {}
            }
        }

        // Wires that touch nothing with a name have no net.
        for contact in sheet.contacts.iter().filter(|c| c.line) {
            let is_loose = page.object(contact.object).is_some_and(|o| o.net.is_none());
            if let (true, [from, .., to]) = (is_loose, &contact.points[..])
                && !contact.points.iter().any(|p| sheet.on_bundle(*p))
            {
                let text = format!("Unconnected line {} To {}", place(*from), place(*to));
                add(Kind::UnconnectedWire, text, vec![contact.object]);
            }
        }

        // What nothing is attached to but wires that lead nowhere.
        for (n, net) in page.nets.iter().enumerate() {
            if sheet.excused.contains(&(n as u32)) {
                continue;
            }
            let kind = |o: u32| page.objects[o as usize].kind;
            let others = net.objects.iter().copied();
            let others: Vec<_> = others
                .filter(|&o| !matches!(kind(o), "Wire" | "Junction"))
                .collect();
            let bundled = |o: &u32| {
                let points = sheet
                    .contact(*o)
                    .map(|c| c.points.as_slice())
                    .unwrap_or_default();
                points.iter().any(|p| sheet.on_bundle(*p))
            };
            if net.objects.iter().any(bundled) {
                continue;
            }
            let [object] = others[..] else {
                continue;
            };
            let hidden = matches!(sheet.items.get(&object), Some(&SchItem::Pin(i, j))
                if d.components[i].pins[j].is_hidden);
            if let Some((row, _, name)) = sheet.row(object)
                && !hidden
                && !is_bundle(&page.objects[object as usize].name)
            {
                let level = self.options.matrix.level(row, Matrix::UNCONNECTED);
                let text = format!("Unconnected {name} at {}", sheet.at(object));
                found.push((level, text, vec![object]));
            }
        }

        let mut add = |kind: Kind, text: String, objects: Vec<u32>| {
            found.push((kind.level(self.options), text, objects));
        };
        let mut ports: HashMap<String, usize> = HashMap::new();
        for (i, port) in d.ports.iter().enumerate() {
            if let Some(first) = ports.insert(port.name.to_uppercase(), i) {
                let [a, b] = [first, i].map(|p| place(key(d.ports[p].location)));
                let text = format!(
                    "Sheet contains duplicate ports Port {} at {a} and {b}",
                    port.name
                );
                let both = [first, i].map(|p| sheet.facts.objects.get(&SchItem::Port(p)).copied());
                add(
                    Kind::DuplicatePorts,
                    text,
                    both.into_iter().flatten().collect(),
                );
            }
        }
        for (i, symbol) in d.sheet_symbols.iter().enumerate() {
            let mut entries: HashMap<String, usize> = HashMap::new();
            for (j, entry) in symbol.entries.iter().enumerate() {
                if let Some(first) = entries.insert(entry.name.to_uppercase(), j) {
                    let both = [first, j].map(|e| {
                        let object = sheet.facts.objects.get(&SchItem::SheetEntry(i, e));
                        object.copied().unwrap_or(u32::MAX)
                    });
                    let [a, b] = both.map(|o| sheet.at(o));
                    let (name, io) = (&entry.name, io_type(entry.io_type));
                    let symbol = sheet_symbol_name(d, i);
                    let text = format!(
                        "Sheet Symbol with duplicate entries Sheet Entry {symbol}-{name}({io}) at {a} and {b}"
                    );
                    add(Kind::DuplicateEntries, text, both.into());
                }
            }
        }
        for (kind, text, objects) in sheet.oddities() {
            found.push((kind.level(self.options), text, objects));
        }
        for (level, text, objects) in found {
            self.add_at(level, Some(s), text, objects);
        }
    }

    fn check_parts(&mut self) {
        let netlist = self.netlist;
        // Parts of one component share a designator, but each is there once.
        let mut placed: BTreeMap<(String, i32), Vec<(usize, u32)>> = BTreeMap::new();
        let mut undesignated = BTreeSet::new();
        // Of components with several parts: how many there are, where one is, and which are there.
        let mut parts: BTreeMap<String, (i32, usize, u32, Vec<i32>)> = BTreeMap::new();
        for part in &netlist.parts {
            let s = netlist.sheets[part.sheet].document;
            let sheet = &self.sheets[s];
            let Some(&SchItem::Component(i)) = sheet.items.get(&part.object) else {
                continue;
            };
            let component = &sheet.facts.data.components[i];
            let name = designator(component);
            if name.contains('?') || part.designator.trim().is_empty() {
                let at = place(key(component.location));
                let named = match &*part.designator {
                    name if name.trim().is_empty() => format!("at {at}"),
                    name => name.to_owned(),
                };
                if component.component_kind != crate::pcb::GRAPHICAL
                    && undesignated.insert(named.to_uppercase())
                {
                    let text = format!("Un-Designated Part {named}");
                    self.add(Kind::Undesignated, Some(s), text, vec![part.object]);
                }
                continue;
            }
            let number = component.current_part_id.max(1);
            let own = (part.designator.to_uppercase(), number);
            if component.part_count > 1 {
                let all = parts.entry(own.0.clone());
                let all = all.or_insert_with(|| (component.part_count, s, part.object, Vec::new()));
                all.3.push(number);
            }
            placed.entry(own).or_default().push((s, part.object));
        }
        for (name, (count, s, object, used)) in parts {
            let unused = (1..=count).filter(|n| !used.contains(n));
            let unused: Vec<_> = unused.map(|n| n.to_string()).collect();
            if !unused.is_empty() {
                let text = format!(
                    "Component {name} has unused sub-part ({})",
                    unused.join(",")
                );
                self.add(Kind::UnusedSubPart, Some(s), text, vec![object]);
            }
        }
        for ((name, _), all) in placed {
            for pair in all.windows(2) {
                let at = |(s, object): (usize, u32)| match self.sheets[s].items.get(&object) {
                    Some(&SchItem::Component(i)) => {
                        place(key(self.sheets[s].facts.data.components[i].location))
                    }
                    _ => String::new(),
                };
                let (a, b) = (at(pair[0]), at(pair[1]));
                let text = format!("Duplicate Component Designators {name} at {a} and {b}");
                self.add(
                    Kind::DuplicateDesignator,
                    Some(pair[1].0),
                    text,
                    vec![pair[1].1],
                );
            }
        }
    }

    /// Checks what is connected to a net across all sheets.
    fn check_net(&mut self, net: &ProjectNet) {
        let netlist = self.netlist;
        let document = |sheet: usize| netlist.sheets[sheet].document;
        let excused =
            |&(sheet, n): &(usize, u32)| self.sheets[document(sheet)].excused.contains(&n);
        if net.parts.iter().any(excused) {
            return;
        }
        let name = &net.name;
        let type_of = |pin: &crate::PinInstance| {
            let sheet = &self.sheets[document(netlist.parts[pin.part].sheet)];
            match sheet.items.get(&pin.object) {
                Some(&SchItem::Pin(i, j)) => sheet.facts.data.components[i].pins[j].electrical_type,
                _ => PinElectricalType::Passive,
            }
        };
        let pin_name = |pin: &crate::PinInstance| {
            format!("Pin {}-{}", netlist.parts[pin.part].designator, pin.number)
        };
        let list = |pins: &[&crate::PinInstance]| {
            let mut names: Vec<_> = pins.iter().map(|p| pin_name(p)).collect();
            names.sort_by_cached_key(|n| natural(n));
            names.join(",")
        };
        // Points at the first pin.
        let spot = |pin: &crate::PinInstance| {
            (
                Some(document(netlist.parts[pin.part].sheet)),
                vec![pin.object],
            )
        };
        let mut found: Vec<(Level, Option<usize>, String, Vec<u32>)> = Vec::new();
        let level = |kind: Kind| kind.level(self.options);

        let types: Vec<_> = net.pins.iter().map(type_of).collect();
        let inputs: Vec<_> = (net.pins.iter().zip(&types))
            .filter(|(_, t)| **t == PinElectricalType::Input)
            .map(|(pin, _)| pin)
            .collect();
        let driven = types
            .iter()
            .any(|t| !matches!(t, PinElectricalType::Input | PinElectricalType::Passive));
        if let [pin] = &net.pins[..] {
            let (sheet, objects) = spot(pin);
            if inputs.is_empty() {
                let text = format!("Net {name} has only one pin ({})", pin_name(pin));
                found.push((level(Kind::SinglePin), sheet, text, objects));
            } else {
                let text = format!(
                    "Net {name} contains floating input pins ({})",
                    pin_name(pin)
                );
                found.push((level(Kind::FloatingInput), sheet, text, objects));
            }
        } else if let Some(first) = inputs.first()
            && !driven
        {
            let (sheet, objects) = spot(first);
            let pins = list(&net.pins.iter().collect::<Vec<_>>());
            let text = format!("Net {name} has no driving source ({pins})");
            found.push((level(Kind::NoDrivingSource), sheet, text, objects));
        }

        // Pins count wherever they are, ports and sheet entries only on their own sheet.
        let mut told = BTreeSet::new();
        let mut compare =
            |a: &(usize, String, String), b: &(usize, String, String), sheet, objects: Vec<u32>| {
                let level = self.options.matrix.level(a.0, b.0);
                let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
                if level != Level::NoReport && told.insert((a.0, b.0)) {
                    let text = format!(
                        "{name} contains {} and {} objects ({},{})",
                        a.1, b.1, a.2, b.2
                    );
                    found.push((level, sheet, text, objects));
                }
            };
        let pins: Vec<_> = net
            .pins
            .iter()
            .filter_map(|pin| {
                let sheet = document(netlist.parts[pin.part].sheet);
                let (row, kind, _) = self.sheets[sheet].row(pin.object)?;
                Some((sheet, pin.object, (row, kind, pin_name(pin))))
            })
            .collect();
        for (i, (_, _, a)) in pins.iter().enumerate() {
            for (sheet, object, b) in &pins[i + 1..] {
                compare(a, b, Some(*sheet), vec![*object]);
            }
        }
        for &(sheet, n) in &net.parts {
            let s = document(sheet);
            let on: Vec<_> = self.sheets[s].facts.page.nets[n as usize]
                .objects
                .iter()
                .filter_map(|&o| Some((o, self.sheets[s].row(o)?)))
                .collect();
            for (i, (oa, a)) in on.iter().enumerate() {
                for (ob, b) in &on[i + 1..] {
                    if a.0 >= 8 || b.0 >= 8 {
                        compare(a, b, Some(s), vec![*oa, *ob]);
                    }
                }
            }
        }

        let mut names: BTreeMap<String, String> = BTreeMap::new();
        let mut at = None;
        for &(sheet, n) in &net.parts {
            let s = document(sheet);
            let page = self.sheets[s].facts.page;
            for &o in &page.nets[n as usize].objects {
                let object = &page.objects[o as usize];
                let named = matches!(
                    object.kind,
                    "Net Label" | "Power Port" | "Sheet Entry" | "Off Sheet Connector"
                );
                if named && !is_bundle(&object.name) && !object.name.is_empty() {
                    names
                        .entry(object.name.to_uppercase())
                        .or_insert(object.name.clone());
                    at = at.or(Some((s, o)));
                }
            }
        }
        if let (true, Some((sheet, object))) = (names.len() > 1, at) {
            let names: Vec<_> = names.into_values().collect();
            let text = format!("Nets Wire {name} has multiple names ({})", names.join(","));
            found.push((level(Kind::MultipleNames), Some(sheet), text, vec![object]));
        }
        for (level, sheet, text, objects) in found {
            self.add_at(level, sheet, text, objects);
        }
    }

    /// Nets that a directive says are half of a pair need the other half.
    fn check_pairs(&mut self) {
        let netlist = self.netlist;
        let names: HashSet<String> = netlist.nets.iter().map(|n| n.name.to_uppercase()).collect();
        let mut found = Vec::new();
        for net in &netlist.nets {
            let name = net.name.to_uppercase();
            let (kind, half, other) = if let Some(start) = name.strip_suffix("_P") {
                (Kind::MissingNegativeNet, "Negative", format!("{start}_N"))
            } else if let Some(start) = name.strip_suffix("_N") {
                (Kind::MissingPositiveNet, "Positive", format!("{start}_P"))
            } else {
                continue;
            };
            if names.contains(&other) {
                continue;
            }
            for &(sheet, n) in &net.parts {
                let s = netlist.sheets[sheet].document;
                if let Some(object) = self.sheets[s].pair_directive_on(n) {
                    let text = format!("Missing {half} Net in Differential Pair {}", net.name);
                    found.push((kind, s, text, vec![object]));
                    break;
                }
            }
        }
        for (kind, sheet, text, objects) in found {
            self.add(kind, Some(sheet), text, objects);
        }
    }

    /// Without one of its sheets, a project has fewer parts and nets than it should.
    fn check_documents(&mut self) {
        let level = Kind::UnreadableSheet.level(self.options);
        let absent = self.netlist.missing.iter().map(|p| (p, "isn't there"));
        let unreadable = self.netlist.unreadable.iter();
        for (path, what) in absent.chain(unreadable.map(|p| (p, "can't be read"))) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.add_at(level, None, format!("The sheet {name} {what}"), Vec::new());
        }
    }

    /// Names that look the same, but aren't. The board would have a net for each.
    fn check_spaces(&mut self) {
        let netlist = self.netlist;
        let mut groups: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        for (i, net) in netlist.nets.iter().enumerate() {
            if net.unnamed || net.parts.is_empty() {
                continue;
            }
            let plain = net.name.split_whitespace().collect::<Vec<_>>().join(" ");
            let names = groups.entry(plain.to_uppercase()).or_default();
            names.entry(net.name.to_uppercase()).or_insert(i);
        }
        for names in groups.into_values().filter(|n| n.len() > 1) {
            let shown: Vec<_> = names
                .values()
                .map(|i| netlist.nets[*i].name.as_str())
                .collect();
            for pair in names.values().zip(&shown).collect::<Vec<_>>().windows(2) {
                let (sheet, n) = netlist.nets[*pair[1].0].parts[0];
                let sheet = netlist.sheets[sheet].document;
                let objects = self.sheets[sheet].facts.page.nets[n as usize]
                    .objects
                    .clone();
                let text = format!(
                    "Nets \"{}\" and \"{}\" have names that differ only in spaces",
                    pair[0].1, pair[1].1
                );
                self.add(Kind::NamesDifferInSpaces, Some(sheet), text, objects);
            }
        }
    }

    /// Different nets can't have the same name, or the board would join them.
    fn check_names(&mut self) {
        let netlist = self.netlist;
        let mut names: HashMap<String, usize> = HashMap::new();
        for (i, net) in netlist.nets.iter().enumerate() {
            if net.unnamed || net.pins.is_empty() || is_bundle(&net.name) {
                continue;
            }
            if names.insert(net.name.to_uppercase(), i).is_some() {
                let (sheet, n) = net.parts[0];
                let sheet = netlist.sheets[sheet].document;
                let objects = self.sheets[sheet].facts.page.nets[n as usize]
                    .objects
                    .clone();
                let text = format!("Duplicate Net Names Wire {}", net.name);
                self.add(Kind::DuplicateNets, Some(sheet), text, objects);
            }
        }
    }
}
