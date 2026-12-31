//! Compiles a project: follows its sheets through their hierarchy and joins their nets.
//!
//! Each sheet symbol makes an instance of its sheet, and one that repeats makes several. Nets are
//! traced on each sheet first, then joined where something connects sheets: ports with sheet
//! entries, power ports with each other, buses and harnesses signal by signal.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use altium::CoordPoint;
use altium::render::SchItem;
use altium::sch::{Document as SheetData, HarnessConnector, HarnessEntry, SheetSymbol};

use crate::nets::{Groups, entry_point, key, touches};
use crate::project::{Options, Scope};
use crate::schematic::{Sheet, sheet_file};
use crate::{Document, Page, Project};

/// Sheets inside sheets inside sheets stop here, in case one contains itself.
const DEEPEST: usize = 32;

type At = (i32, i32);

/// The nets of a whole project.
pub struct Netlist {
    /// The sheets as files, each once.
    pub documents: Vec<(PathBuf, Arc<Document>)>,
    /// Path of the owning `.PrjPcb` file, if the project came from one.
    pub project_path: Option<PathBuf>,
    /// Project parameters from the `.PrjPcb` file.
    pub project_parameters: Vec<(String, String)>,
    /// How names connect, with what the project leaves to its sheets worked out.
    pub scope: Scope,
    pub sheets: Vec<SheetInstance>,
    pub parts: Vec<PartInstance>,
    pub nets: Vec<ProjectNet>,
}

/// A sheet, once for each symbol that stands for it.
#[derive(Debug, Clone)]
pub struct SheetInstance {
    /// Index into [`Netlist::documents`].
    pub document: usize,
    /// Which sheet symbol of its parent it is for.
    pub symbol: usize,
    /// Unique ids of the sheet symbols above it.
    pub ids: Vec<String>,
    /// The channel, for a sheet symbol that repeats.
    pub channel: Option<i32>,
    /// The name of its sheet symbol, which is empty for a top sheet.
    pub room: String,
    pub parent: Option<usize>,
    /// What the names of its parts have before and after them, if it is in a channel.
    pub around: (String, String),
    /// Parameters attached to this instance's sheet symbol (`RECORD=41`).
    pub symbol_parameters: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct PartInstance {
    /// As on a board, so with the channel for sheets that repeat.
    pub designator: String,
    /// The ids of the sheet symbols above it and its own, as boards store them.
    pub id: String,
    /// Index into [`Netlist::sheets`].
    pub sheet: usize,
    /// Its object number on the sheet.
    pub object: u32,
}

#[derive(Debug, Clone)]
pub struct ProjectNet {
    pub name: String,
    /// Whether the name was made from a pin's, because nothing names the net.
    pub unnamed: bool,
    /// The nets of single sheets it is made of, by sheet and by number.
    pub parts: Vec<(usize, u32)>,
    pub pins: Vec<PinInstance>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PinInstance {
    /// Index into [`Netlist::parts`].
    pub part: usize,
    pub number: String,
    /// Its object number on the part's sheet.
    pub object: u32,
}

/// Something with a name that nets can be joined by, on one instance of a sheet or everywhere.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    /// A net of the sheet, by its index.
    Net(u32),
    /// Whatever has this net label.
    Label(String),
    /// A port, or one signal of a port that stands for a bus.
    Port(String, Option<i32>),
    /// The same for an entry of a sheet symbol.
    Entry(usize, String, Option<i32>),
    /// A signal of a harness, by the harness and the signal's name.
    Signal(usize, String),
}

/// Where a key counts.
const EVERYWHERE: usize = usize::MAX;

#[derive(Default)]
struct Nodes {
    numbers: HashMap<(usize, Key), usize>,
    groups: Groups,
}

impl Nodes {
    fn of(&mut self, instance: usize, key: Key) -> usize {
        let next = self.groups.0.len();
        let number = *self.numbers.entry((instance, key)).or_insert(next);
        if number == next {
            self.groups.0.push(next);
        }
        number
    }

    fn join(&mut self, a: (usize, Key), b: (usize, Key)) {
        let (a, b) = (self.of(a.0, a.1), self.of(b.0, b.1));
        self.groups.join(a, b);
    }
}

/// A name for several signals, such as `DATA[0..7]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bus {
    name: String,
    first: i32,
    last: i32,
}

impl Bus {
    pub fn parse(text: &str) -> Option<Self> {
        let (name, range) = text.trim().strip_suffix(']')?.split_once('[')?;
        let (first, last) = range.split_once("..")?;
        Some(Self {
            name: name.to_uppercase(),
            first: first.trim().parse().ok()?,
            last: last.trim().parse().ok()?,
        })
    }

    fn len(&self) -> i32 {
        ((self.last - self.first).abs() + 1).min(4096)
    }

    /// The numbers of its signals, in their order.
    pub fn numbers(&self) -> impl Iterator<Item = i32> {
        let step = if self.last < self.first { -1 } else { 1 };
        let first = self.first;
        (0..self.len()).map(move |i| first + step * i)
    }

    /// The name of a signal by its place in the range.
    fn signal(&self, place: i32) -> String {
        let step = if self.last < self.first {
            -place
        } else {
            place
        };
        format!("{}{}", self.name, self.first + step)
    }
}

/// A sheet symbol that repeats, such as `Repeat(M,1,3)`, or an entry of one, `Repeat(DATA)`.
pub(crate) fn repeat(text: &str) -> Option<Vec<String>> {
    let text = text.trim();
    let (word, inside) = text.strip_suffix(')')?.split_once('(')?;
    let parts = || inside.split(',').map(|p| p.trim().to_owned()).collect();
    word.trim().eq_ignore_ascii_case("repeat").then(parts)
}

pub(crate) fn has_harness(kind: Option<&str>) -> bool {
    kind.is_some_and(|k| !k.is_empty())
}

/// What a sheet has that connects to other sheets, worked out once per file.
pub(crate) struct Facts<'a> {
    pub page: &'a Page,
    pub data: &'a SheetData,
    pub objects: HashMap<SchItem, u32>,
    /// Lines of a harness or bus that touch, and what is on them.
    buses: Vec<Bundle>,
    harnesses: Vec<Bundle>,
}

#[derive(Default)]
struct Bundle {
    ports: Vec<usize>,
    /// Sheet symbols and their entries.
    entries: Vec<(usize, usize)>,
    labels: Vec<String>,
    connectors: Vec<usize>,
}

pub(crate) fn port_ends(port: &altium::sch::Port) -> [At; 2] {
    let CoordPoint { x, y } = port.location;
    let far = if port.style >= 4 {
        CoordPoint::new(x, y + port.width)
    } else {
        CoordPoint::new(x + port.width, y)
    };
    [key(port.location), key(far)]
}

/// Where the wire for a signal of a harness starts.
pub(crate) fn harness_entry_point(
    connector: &HarnessConnector,
    entry: &HarnessEntry,
) -> CoordPoint {
    let (x, y) = (connector.location.x, connector.location.y);
    let along = entry.distance_from_top;
    match entry.side {
        1 => CoordPoint::new(x + connector.x_size, y - along),
        2 => CoordPoint::new(x + along, y),
        3 => CoordPoint::new(x + along, y - connector.y_size),
        _ => CoordPoint::new(x, y - along),
    }
}

/// Where a connector's harness attaches, at the tip of its brace.
fn tip(c: &HarnessConnector) -> At {
    let (x, y, along) = (c.location.x, c.location.y, c.primary_connection_position);
    key(match c.side {
        1 => CoordPoint::new(x + c.x_size, y - along),
        2 => CoordPoint::new(x + along, y),
        3 => CoordPoint::new(x + along, y - c.y_size),
        _ => CoordPoint::new(x, y - along),
    })
}

fn at_entry(symbol: &SheetSymbol, entry: usize) -> At {
    let entry = &symbol.entries[entry];
    key(entry_point(
        symbol.location,
        symbol.x_size,
        symbol.y_size,
        entry,
    ))
}

impl<'a> Facts<'a> {
    pub fn of(page: &'a Page, sheet: &'a Sheet) -> Self {
        let data = &sheet.document;
        let objects = sheet.items.iter().enumerate();
        let mut facts = Self {
            page,
            data,
            objects: objects.map(|(i, item)| (*item, i as u32)).collect(),
            buses: Vec::new(),
            harnesses: Vec::new(),
        };
        let points = |v: &Vec<CoordPoint>| v.iter().map(|p| key(*p)).collect::<Vec<_>>();
        let buses = data.buses.iter().map(|b| points(&b.vertices));
        let harnesses = data.signal_harnesses.iter().map(|h| points(&h.vertices));
        facts.buses = facts.bundles(buses.collect(), false);
        facts.harnesses = facts.bundles(harnesses.collect(), true);
        facts
    }

    /// For each harness, its connectors and the types they say it has.
    pub fn harness_types(&self) -> Vec<Vec<(usize, String)>> {
        let of = |b: &Bundle| {
            let connectors = b.connectors.iter().filter_map(|&c| {
                let kind = self.data.harness_connectors[c].harness_type.as_ref()?;
                (!kind.text.is_empty()).then(|| (c, kind.text.clone()))
            });
            connectors.collect()
        };
        self.harnesses.iter().map(of).collect()
    }

    /// Groups lines that touch with everything on them. Things that touch each other without a
    /// line are a bundle too.
    fn bundles(&self, lines: Vec<Vec<At>>, harness: bool) -> Vec<Bundle> {
        let d = self.data;
        let mut spots: Vec<(Vec<At>, Bundle)> = Vec::new();
        for (i, port) in d.ports.iter().enumerate() {
            let is_bus = Bus::parse(&port.name).is_some();
            let is_harness = has_harness(port.harness_type.as_deref());
            if if harness {
                is_harness
            } else {
                is_bus && !is_harness
            } {
                let ports = vec![i];
                let bundle = Bundle {
                    ports,
                    ..Bundle::default()
                };
                spots.push((port_ends(port).to_vec(), bundle));
            }
        }
        for (i, symbol) in d.sheet_symbols.iter().enumerate() {
            for (j, entry) in symbol.entries.iter().enumerate() {
                let is_bus = Bus::parse(&entry.name).is_some() || repeat(&entry.name).is_some();
                let is_harness = has_harness(entry.harness_type.as_deref());
                if if harness {
                    is_harness
                } else {
                    is_bus && !is_harness
                } {
                    let entries = vec![(i, j)];
                    let bundle = Bundle {
                        entries,
                        ..Bundle::default()
                    };
                    spots.push((vec![at_entry(symbol, j)], bundle));
                }
            }
        }
        for label in &d.net_labels {
            if harness || Bus::parse(&label.text).is_some() {
                let labels = vec![label.text.clone()];
                let bundle = Bundle {
                    labels,
                    ..Bundle::default()
                };
                spots.push((vec![key(label.location)], bundle));
            }
        }
        if harness {
            for (i, connector) in d.harness_connectors.iter().enumerate() {
                let connectors = vec![i];
                let bundle = Bundle {
                    connectors,
                    ..Bundle::default()
                };
                spots.push((vec![tip(connector)], bundle));
            }
        }
        let count = lines.len();
        let mut groups = Groups((0..count + spots.len()).collect());
        let on = |line: &[At], at: At| line.windows(2).any(|l| touches(at, l[0], l[1]));
        for (i, line) in lines.iter().enumerate() {
            for (j, other) in lines.iter().enumerate().filter(|(j, _)| *j != i) {
                let ends = other.first().into_iter().chain(other.last());
                if ends.into_iter().any(|end| on(line, *end)) {
                    groups.join(i, j);
                }
            }
            for (j, (points, _)) in spots.iter().enumerate() {
                if points.iter().any(|p| on(line, *p)) {
                    groups.join(i, count + j);
                }
            }
        }
        for (i, (a, _)) in spots.iter().enumerate() {
            for (j, (b, _)) in spots.iter().enumerate().take(i) {
                if a.iter().any(|p| b.iter().any(|q| touches(*p, *q, *q))) {
                    groups.join(count + i, count + j);
                }
            }
        }
        let mut found: BTreeMap<usize, Bundle> = BTreeMap::new();
        for (j, (_, spot)) in spots.into_iter().enumerate() {
            let bundle = found.entry(groups.root(count + j)).or_default();
            bundle.ports.extend(spot.ports);
            bundle.entries.extend(spot.entries);
            bundle.labels.extend(spot.labels);
            bundle.connectors.extend(spot.connectors);
        }
        found.into_values().collect()
    }

    fn net_of(&self, item: SchItem) -> Option<u32> {
        self.page.object(*self.objects.get(&item)?)?.net
    }

    /// The net labels on the net of something.
    fn labels_with(&self, item: SchItem) -> impl Iterator<Item = &str> {
        let net = self.net_of(item);
        let labels = self.data.net_labels.iter().enumerate();
        labels
            .filter(move |(i, _)| net.is_some() && self.net_of(SchItem::NetLabel(*i)) == net)
            .map(|(_, label)| label.text.as_str())
    }

    /// The net of the wire that ends at a harness connector's entry.
    fn net_at(&self, at: At) -> Option<u32> {
        let wires = self.data.wires.iter().enumerate().filter(|(_, w)| {
            let points: Vec<_> = w.vertices.iter().map(|v| key(*v)).collect();
            points.windows(2).any(|l| touches(at, l[0], l[1]))
        });
        let mut nets = wires.filter_map(|(i, _)| self.net_of(SchItem::Wire(i)));
        nets.next().or_else(|| {
            let labels = self.data.net_labels.iter().enumerate();
            let mut here = labels.filter(|(_, l)| touches(key(l.location), at, at));
            here.find_map(|(i, _)| self.net_of(SchItem::NetLabel(i)))
        })
    }
}

/// Compiles the sheets of a project. `open` gives the documents, so that changes that aren't saved
/// count.
pub fn compile(project: &Project, open: impl Fn(&Path) -> Option<Arc<Document>>) -> Netlist {
    let schematics = project
        .documents
        .iter()
        .filter(|d| d.exists && d.kind == Some(crate::Kind::Schematic));
    let documents = schematics.filter_map(|d| Some((d.path.clone(), open(&d.path)?)));
    let documents: Vec<_> = documents
        .filter(|(_, d)| d.pages.first().is_some_and(|p| p.content.sheet().is_some()))
        .collect();
    let sheets = documents.iter().filter_map(|(path, document)| {
        let page: &Page = document.pages.first()?;
        Some((path.clone(), Facts::of(page, page.content.sheet()?)))
    });
    let facts: Vec<_> = sheets.collect();
    let scope = scope(&project.options, &facts);
    let compiler = Compiler {
        options: &project.options,
        scope,
        facts,
        sheets: Vec::new(),
        parts: Vec::new(),
        nodes: Nodes::default(),
        harnesses: HashMap::new(),
        named_harnesses: HashMap::new(),
        bundles: Groups::default(),
    };
    let (sheets, parts, nets) = compiler.run();
    let project_path = project
        .path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"))
        .then(|| project.path.clone());
    Netlist {
        documents,
        project_path,
        project_parameters: project.parameters.clone(),
        scope,
        sheets,
        parts,
        nets,
    }
}

impl Netlist {
    /// Builds the hierarchical special-string parameter scope for one compiled sheet instance.
    /// Precedence (highest to lowest): sheet symbol parameters (nearest first), sheet parameters
    /// (child before parent), project parameters, and predefined strings.
    pub fn scope_for(
        &self,
        sheet_instance: usize,
        variant: Option<&crate::Variant>,
    ) -> crate::special::Scope {
        let mut chain = Vec::new();
        let mut cur = Some(sheet_instance);
        while let Some(idx) = cur {
            chain.push(idx);
            cur = self.sheets.get(idx).and_then(|s| s.parent);
        }
        chain.reverse();

        let doc_path = self
            .sheets
            .get(sheet_instance)
            .and_then(|s| self.documents.get(s.document))
            .map(|(p, _)| p.clone());
        let doc_name = doc_path
            .as_deref()
            .and_then(|p| p.file_name())
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let context = crate::special::Context {
            document_path: doc_path,
            document_name: doc_name,
            project_path: self.project_path.clone(),
            parameters: self.project_parameters.clone(),
            sheet_number: Some(sheet_instance + 1),
            sheet_total: Some(self.sheets.len()),
            variant: variant.map(|v| v.name.clone()),
            modified: None,
            wire_hops: false,
        };
        let mut scope = crate::special::Scope::new(&context);

        // Sheet-level parameters from top ancestor down to this sheet.
        for &idx in &chain {
            let doc_idx = self.sheets[idx].document;
            if let Some(sheet) = self
                .documents
                .get(doc_idx)
                .and_then(|(_, d)| d.pages.first())
                .and_then(|p| p.content.sheet())
            {
                scope.push_sheet(&sheet.document);
            }
        }

        // Sheet symbol parameters and multi-channel metadata override child sheet defaults.
        for &idx in &chain {
            let sheet = &self.sheets[idx];
            let mut layer = BTreeMap::new();
            for (name, value) in &sheet.symbol_parameters {
                layer
                    .entry(name.trim().to_ascii_uppercase())
                    .or_insert_with(|| value.clone());
            }
            if !sheet.room.is_empty() {
                layer
                    .entry("ROOMNAME".to_owned())
                    .or_insert_with(|| sheet.room.clone());
            }
            if let Some(ch) = sheet.channel {
                layer
                    .entry("CHANNELINDEX".to_owned())
                    .or_insert_with(|| ch.to_string());
                if let Some(letter) = u32::try_from(ch - 1)
                    .ok()
                    .and_then(|n| char::from_u32(n + 65))
                {
                    layer
                        .entry("CHANNELALPHA".to_owned())
                        .or_insert_with(|| letter.to_string());
                }
            }
            scope.push_map(layer);
        }

        scope
    }

    /// Resolves a component parameter value for a compiled part instance, taking into account
    /// variant overrides, component parameters, sheet symbol parameters, sheet parameters,
    /// project parameters, formulas, and predefined special strings.
    pub fn resolve_component(
        &self,
        part: &PartInstance,
        component: &altium::sch::Component,
        variant: Option<&crate::Variant>,
        param_name: &str,
        raw: &str,
    ) -> String {
        if !raw.starts_with('=') {
            return raw.to_owned();
        }
        let mut scope = self.scope_for(part.sheet, variant);
        scope.push_component(component);
        let mut own_layer = 0;
        if let Some(variant) = variant {
            let mut varied = BTreeMap::new();
            for vp in variant
                .parameters
                .iter()
                .filter(|vp| vp.designator.eq_ignore_ascii_case(&part.designator))
            {
                varied.insert(vp.name.trim().to_ascii_uppercase(), vp.value.clone());
            }
            if !varied.is_empty() {
                scope.push_map(varied);
                own_layer = 1;
            }
        }
        // When resolving a variant's own override for `param_name`, skip layer 0 if the override
        // came from the variant, or layer `own_layer` if it came from the component.
        let skip_layer =
            if variant.is_some_and(|v| v.parameter(&part.designator, param_name).is_some()) {
                0
            } else {
                own_layer
            };
        scope.resolve_schematic(raw, Some((skip_layer, param_name)))
    }
}

/// Unless the project says so, how names connect depends on what the sheets have.
fn scope(options: &Options, facts: &[(PathBuf, Facts)]) -> Scope {
    if let Some(scope) = options.scope {
        return scope;
    }
    let has = |what: fn(&SheetData) -> bool| facts.iter().any(|(_, f)| what(f.data));
    if has(|d| d.sheet_symbols.iter().any(|s| !s.entries.is_empty())) {
        Scope::Hierarchical
    } else if has(|d| !d.ports.is_empty()) {
        Scope::Flat
    } else {
        Scope::Global
    }
}

struct Compiler<'a> {
    options: &'a Options,
    scope: Scope,
    facts: Vec<(PathBuf, Facts<'a>)>,
    sheets: Vec<SheetInstance>,
    parts: Vec<PartInstance>,
    nodes: Nodes,
    /// Numbers for the harnesses of all instances, for joining them.
    harnesses: HashMap<(usize, usize), usize>,
    /// The first harness on a port of a name, or with a label, for those that connect everywhere.
    named_harnesses: HashMap<(bool, String), usize>,
    bundles: Groups,
}

impl Compiler<'_> {
    fn run(mut self) -> (Vec<SheetInstance>, Vec<PartInstance>, Vec<ProjectNet>) {
        self.add_top_sheets();
        for instance in 0..self.sheets.len() {
            self.join_on_sheet(instance);
        }
        for instance in 0..self.sheets.len() {
            self.join_with_parent(instance);
        }
        self.join_harnesses();
        self.collect()
    }

    /// The sheets that a sheet symbol stands for. Usually it is one, but there can be several, with
    /// semicolons between them.
    fn files(&self, names: &str) -> Vec<usize> {
        names
            .split(';')
            .filter_map(|name| self.file(name))
            .collect()
    }

    fn file(&self, name: &str) -> Option<usize> {
        let last = |n: &str| {
            n.rsplit(['\\', '/'])
                .next()
                .unwrap_or_default()
                .to_lowercase()
        };
        let wanted = last(name.trim());
        let mut names = self
            .facts
            .iter()
            .map(|(path, _)| last(&path.to_string_lossy()));
        names.position(|n| !wanted.is_empty() && n == wanted)
    }

    fn add_top_sheets(&mut self) {
        let inside: BTreeSet<_> = self
            .facts
            .iter()
            .flat_map(|(_, f)| (0..f.data.sheet_symbols.len()).map(move |i| sheet_file(f.data, i)))
            .flat_map(|name| self.files(&name))
            .collect();
        for sheet in (0..self.facts.len()).filter(|i| !inside.contains(i)) {
            self.add_sheet(sheet, (None, 0), Vec::new(), None, String::new());
        }
    }

    fn add_sheet(
        &mut self,
        sheet: usize,
        (parent, symbol): (Option<usize>, usize),
        ids: Vec<String>,
        channel: Option<i32>,
        room: String,
    ) {
        if ids.len() > DEEPEST {
            return;
        }
        let instance = self.sheets.len();
        let symbol_parameters = parent
            .map(|p| {
                crate::special::sheet_symbol_parameters(
                    self.facts[self.sheets[p].document].1.data,
                    symbol,
                )
            })
            .unwrap_or_default();
        self.sheets.push(SheetInstance {
            document: sheet,
            symbol,
            ids: ids.clone(),
            channel,
            room,
            parent,
            around: Default::default(),
            symbol_parameters,
        });
        let around = self.in_channel(instance, "\0");
        let around = around.split_once('\0').unwrap_or_default();
        self.sheets[instance].around = (around.0.to_owned(), around.1.to_owned());
        let data = self.facts[sheet].1.data;
        let symbols = data.sheet_symbols.iter().enumerate();
        let symbols = symbols.flat_map(|(i, symbol)| {
            let files = self.files(&sheet_file(data, i)).into_iter();
            files.map(move |child| (i, symbol, child))
        });
        for (i, symbol, child) in symbols.collect::<Vec<_>>() {
            let id = symbol.common.unique_id.clone().unwrap_or_default();
            let name = crate::schematic::sheet_symbol_name(data, i);
            let channels = repeat(&name).and_then(|parts| {
                let [name, first, last] = &parts[..] else {
                    return None;
                };
                let (first, last): (i32, i32) = (first.parse().ok()?, last.parse().ok()?);
                Some((name.clone(), first..=last.min(first + 1000)))
            });
            match channels {
                Some((name, channels)) => {
                    for channel in channels {
                        let mut ids = ids.clone();
                        ids.push(format!("{channel}{id}"));
                        let room = format!("{name}{channel}");
                        self.add_sheet(child, (Some(instance), i), ids, Some(channel), room);
                    }
                }
                None => {
                    let mut ids = ids.clone();
                    ids.push(id);
                    self.add_sheet(child, (Some(instance), i), ids, None, name);
                }
            }
        }
    }

    fn harness(&mut self, instance: usize, bundle: usize) -> usize {
        let next = self.bundles.0.len();
        let number = *self.harnesses.entry((instance, bundle)).or_insert(next);
        if number == next {
            self.bundles.0.push(next);
        }
        number
    }

    /// Joins what has the same name on one sheet, or everywhere for what counts everywhere.
    fn join_on_sheet(&mut self, instance: usize) {
        let facts = &self.facts[self.sheets[instance].document].1;
        let nodes = &mut self.nodes;
        let scope = self.scope;
        let net = |n: u32| (instance, Key::Net(n));
        let global = scope == Scope::Global;
        let own = &self.sheets[instance];
        let is_beside = |s: &SheetInstance| {
            own.parent.is_some() && (s.parent, &s.ids) == (own.parent, &own.ids)
        };
        let beside = self.sheets.iter().position(is_beside).unwrap_or(instance);
        for (i, label) in facts.data.net_labels.iter().enumerate() {
            if let Some(n) = facts.net_of(SchItem::NetLabel(i)) {
                let at = if global { EVERYWHERE } else { instance };
                nodes.join((at, Key::Label(label.text.to_uppercase())), net(n));
            }
        }
        for (i, port) in facts.data.power_objects.iter().enumerate() {
            if let Some(n) = facts.net_of(SchItem::PowerObject(i)) {
                // Labels on the same sheet connect to power ports of the same name.
                let name = port.text.to_uppercase();
                nodes.join((instance, Key::Label(name.clone())), net(n));
                if port.is_cross_sheet_connector {
                    // These connect the sheets that one symbol stands for.
                    nodes.join((beside, Key::Label(format!("\u{1}{name}"))), net(n));
                    continue;
                }
                if scope != Scope::Strict {
                    nodes.join((EVERYWHERE, Key::Label(format!("\0{name}"))), net(n));
                }
            }
        }
        for (i, port) in facts.data.ports.iter().enumerate() {
            let name = port.name.to_uppercase();
            if let Some(n) = facts.net_of(SchItem::Port(i))
                && Bus::parse(&name).is_none()
            {
                nodes.join((instance, Key::Port(name.clone(), None)), net(n));
                if matches!(scope, Scope::Flat | Scope::Global) {
                    nodes.join((EVERYWHERE, Key::Port(name, None)), net(n));
                }
            }
        }
        for (i, symbol) in facts.data.sheet_symbols.iter().enumerate() {
            for (j, entry) in symbol.entries.iter().enumerate() {
                if let Some(n) = facts.net_of(SchItem::SheetEntry(i, j)) {
                    let key = Key::Entry(i, entry.name.to_uppercase(), None);
                    nodes.join((instance, key), net(n));
                }
            }
        }
        for bus in &facts.buses {
            join_bus(nodes, instance, facts, bus);
        }
        for (b, bundle) in facts.harnesses.iter().enumerate() {
            for &c in &bundle.connectors {
                let connector = &facts.data.harness_connectors[c];
                for entry in &connector.entries {
                    let at = harness_entry_point(connector, entry);
                    if let Some(n) = facts.net_at(key(at)) {
                        let signal = Key::Signal(b, entry.name.to_uppercase());
                        nodes.join((instance, signal), net(n));
                    }
                }
            }
        }
        // Harnesses with the same name on one sheet are one.
        let mut named: HashMap<String, usize> = HashMap::new();
        for b in 0..self.facts[self.sheets[instance].document].1.harnesses.len() {
            let number = self.harness(instance, b);
            let facts = &self.facts[self.sheets[instance].document].1;
            let bundle = &facts.harnesses[b];
            let ports = bundle.ports.iter().map(|&p| &facts.data.ports[p].name);
            for name in ports.chain(&bundle.labels) {
                let first = *named.entry(name.to_uppercase()).or_insert(number);
                self.bundles.join(first, number);
            }
            // Ports and labels reach as far with a harness as without one.
            let ports = bundle.ports.iter().map(|&p| &facts.data.ports[p].name);
            let ports = ports.filter(|_| matches!(scope, Scope::Flat | Scope::Global));
            let labels = bundle.labels.iter().filter(|_| global);
            let names = ports.map(|n| (true, n)).chain(labels.map(|n| (false, n)));
            for (is_port, name) in names {
                let key = (is_port, name.to_uppercase());
                let first = *self.named_harnesses.entry(key).or_insert(number);
                self.bundles.join(first, number);
            }
        }
    }

    /// Joins the entries of a sheet symbol with the ports of its sheet.
    fn join_with_parent(&mut self, instance: usize) {
        let SheetInstance {
            parent,
            ids,
            channel,
            ..
        } = self.sheets[instance].clone();
        let (Some(parent), Some(id)) = (parent, ids.last()) else {
            return;
        };
        if matches!(self.scope, Scope::Flat | Scope::Global) {
            return;
        }
        let above = self.sheets[parent].document;
        let data = self.facts[above].1.data;
        let symbols = data.sheet_symbols.iter().enumerate();
        let own = |s: &SheetSymbol| {
            let own = s.common.unique_id.clone().unwrap_or_default();
            *id == channel.map_or(own.clone(), |c| format!("{c}{own}"))
        };
        for (i, symbol) in symbols.filter(|(_, s)| own(s)) {
            let first = repeat(&crate::schematic::sheet_symbol_name(data, i));
            let first = first.and_then(|parts| parts.get(1)?.parse::<i32>().ok());
            for (j, entry) in symbol.entries.iter().enumerate() {
                let name = entry.name.to_uppercase();
                if has_harness(entry.harness_type.as_deref()) {
                    self.join_harness_entry(parent, instance, (i, j), &name);
                    continue;
                }
                let here = |place| (parent, Key::Entry(i, name.clone(), place));
                if let (Some(parts), Some(channel)) = (repeat(&entry.name), channel) {
                    // Each channel gets one signal of the bus.
                    let port = parts.first().map(|p| p.to_uppercase()).unwrap_or_default();
                    let place = channel - first.unwrap_or(channel);
                    let port = (instance, Key::Port(port, None));
                    self.nodes.join(here(Some(place)), port.clone());
                    // Its wire is named after the bus that it stands for all signals of.
                    let above = &self.facts[self.sheets[parent].document].1;
                    for label in above.labels_with(SchItem::SheetEntry(i, j)) {
                        let label = label.to_uppercase();
                        let buses = above.buses.iter().flat_map(|b| &b.labels);
                        let mut buses = buses.filter_map(|l| Bus::parse(l));
                        let bus = buses.find(|b| b.name == label && place < b.len());
                        let signal = bus.map_or(format!("{label}{channel}"), |b| b.signal(place));
                        self.nodes.join((parent, Key::Label(signal)), port.clone());
                    }
                } else if let Some(bus) = Bus::parse(&name) {
                    for place in 0..bus.len() {
                        let port = (instance, Key::Port(name.clone(), Some(place)));
                        self.nodes.join(here(Some(place)), port);
                    }
                } else {
                    let port = (instance, Key::Port(name.clone(), None));
                    self.nodes.join(here(None), port);
                }
            }
        }
    }

    fn join_harness_entry(
        &mut self,
        parent: usize,
        child: usize,
        entry: (usize, usize),
        name: &str,
    ) {
        let above = &self.facts[self.sheets[parent].document].1;
        let below = &self.facts[self.sheets[child].document].1;
        let above = above
            .harnesses
            .iter()
            .position(|b| b.entries.contains(&entry));
        let below = below.harnesses.iter().position(|b| {
            let mut ports = b.ports.iter().map(|&p| &below.data.ports[p].name);
            ports.any(|p| p.eq_ignore_ascii_case(name))
        });
        if let (Some(above), Some(below)) = (above, below) {
            let (a, b) = (self.harness(parent, above), self.harness(child, below));
            self.bundles.join(a, b);
        }
    }

    /// Joins the signals of the same name in harnesses that are connected.
    fn join_harnesses(&mut self) {
        let signals: Vec<_> = self
            .nodes
            .numbers
            .iter()
            .filter_map(|((instance, key), node)| match key {
                Key::Signal(bundle, name) => Some((*instance, *bundle, name.clone(), *node)),
                _ => None,
            })
            .collect();
        let mut first: HashMap<(usize, String), usize> = HashMap::new();
        for (instance, bundle, name, node) in signals {
            let number = self.harness(instance, bundle);
            let harness = self.bundles.root(number);
            let other = *first.entry((harness, name)).or_insert(node);
            self.nodes.groups.join(other, node);
        }
    }

    /// The name something gets when its sheet is one of several channels.
    fn in_channel(&self, instance: usize, name: &str) -> String {
        let mut channel = None;
        let mut at = Some(instance);
        while let Some(i) = at {
            let sheet = &self.sheets[i];
            if let Some(number) = sheet.channel {
                channel = channel.or(Some((number, sheet.room.clone())));
            }
            at = sheet.parent;
        }
        let Some((number, room)) = channel else {
            return name.to_owned();
        };
        let letter = u32::try_from(number - 1)
            .ok()
            .and_then(|n| char::from_u32(n + 65));
        self.options
            .channel_format
            .replace("$ChannelIndex", &number.to_string())
            .replace(
                "$ChannelAlpha",
                &letter.map(String::from).unwrap_or_default(),
            )
            .replace("$RoomName", &room)
            .replace("$Component", name)
    }

    fn collect(mut self) -> (Vec<SheetInstance>, Vec<PartInstance>, Vec<ProjectNet>) {
        let mut found: BTreeMap<usize, Found> = BTreeMap::new();
        for instance in 0..self.sheets.len() {
            let sheet = self.sheets[instance].document;
            let mut parts: HashMap<u32, usize> = HashMap::new();
            let page = self.facts[sheet].1.page;
            for (i, object) in page.objects.iter().enumerate() {
                if object.kind != "Part" {
                    continue;
                }
                parts.insert(i as u32, self.parts.len());
                let own = object.unique_id.clone().unwrap_or_default();
                let ids = self.sheets[instance].ids.iter().chain([&own]);
                let part = PartInstance {
                    designator: self.in_channel(instance, &object.name),
                    id: ids.map(|id| format!("\\{id}")).collect(),
                    sheet: instance,
                    object: i as u32,
                };
                self.parts.push(part);
            }
            for (n, net) in page.nets.iter().enumerate() {
                let node = self.nodes.of(instance, Key::Net(n as u32));
                let root = self.nodes.groups.root(node);
                let Found {
                    names,
                    pins,
                    parts: of,
                } = found.entry(root).or_default();
                of.push((instance, n as u32));
                for &object in &net.objects {
                    let o = &page.objects[object as usize];
                    let owner = o.owner.and_then(|p| parts.get(&p).copied());
                    if let (Some(part), "Pin") = (owner, o.kind) {
                        let number = o.name.rsplit_once('-').map_or(&*o.name, |(_, n)| n);
                        pins.insert(PinInstance {
                            part,
                            number: number.to_owned(),
                            object,
                        });
                    }
                    names.extend(Candidate::of(o.kind, &o.name, instance));
                }
            }
        }
        // Signals of a bus are named after it.
        for instance in 0..self.sheets.len() {
            let facts = &self.facts[self.sheets[instance].document].1;
            let labels = facts.buses.iter().flat_map(|b| &b.labels);
            for bus in labels.filter_map(|l| Bus::parse(l)) {
                for name in (0..bus.len()).map(|place| bus.signal(place)) {
                    let key = (instance, Key::Label(name.clone()));
                    let Some(&node) = self.nodes.numbers.get(&key) else {
                        continue;
                    };
                    let root = self.nodes.groups.root(node);
                    if let Some(Found { names, .. }) = found.get_mut(&root) {
                        let kind = Suggested::Label;
                        names.push(Candidate {
                            kind,
                            name,
                            instance,
                        });
                    }
                }
            }
        }
        let mut nets = Vec::new();
        for Found { names, pins, parts } in found.into_values() {
            let pins: Vec<_> = pins.into_iter().collect();
            let name = self.name(names);
            let unnamed = name.is_none();
            let name = name.unwrap_or_else(|| self.name_from_pin(&pins));
            nets.push(ProjectNet {
                name,
                unnamed,
                parts,
                pins,
            });
        }
        nets.sort_by_cached_key(|net| natural(&net.name));
        (self.sheets, self.parts, nets)
    }

    /// Chooses a net's name from those its labels and ports suggest.
    fn name(&self, mut names: Vec<Candidate>) -> Option<String> {
        let depth = |c: &Candidate| self.sheets[c.instance].ids.len();
        let rank = |c: &Candidate| match c.kind {
            Suggested::Power if self.options.power_first => 0,
            Suggested::Label => 1,
            Suggested::Power | Suggested::Connector => 2,
            Suggested::Entry if self.options.entry_names => 3,
            Suggested::Port if self.options.port_names => 4,
            Suggested::Entry | Suggested::Port => 9,
        };
        names.retain(|c| rank(c) < 9);
        names.sort_by(|a, b| {
            let order = |c: &Candidate| (rank(c), depth(c), c.name.clone());
            order(a).cmp(&order(b))
        });
        let best = names.first()?;
        Some(match best.kind {
            // The same label on each channel means a net of its own.
            Suggested::Label => {
                let name = self.in_channel(best.instance, &best.name);
                let numbered = self.options.number_local_nets;
                match numbered.then_some(best.instance + 1) {
                    Some(sheet) => format!("{name}_{sheet}"),
                    None => name,
                }
            }
            _ => best.name.clone(),
        })
    }

    fn name_from_pin(&self, pins: &[PinInstance]) -> String {
        let first = pins.iter().map(|pin| {
            let part = &self.parts[pin.part].designator;
            format!("Net{part}_{}", pin.number)
        });
        first.min_by_key(|name| natural(name)).unwrap_or_default()
    }
}

/// Sorts numbers in names by value, so that `R9` comes before `R10`.
pub fn natural(name: &str) -> Vec<(String, u64)> {
    let mut parts = vec![(String::new(), 0_u64)];
    let mut in_number = false;
    for c in name.chars() {
        if let Some(digit) = c.to_digit(10) {
            in_number = true;
            let number = &mut parts.last_mut().expect("there is always one").1;
            *number = number.saturating_mul(10).saturating_add(digit.into());
        } else {
            if std::mem::take(&mut in_number) {
                parts.push((String::new(), 0));
            }
            let text = &mut parts.last_mut().expect("there is always one").0;
            text.extend(c.to_uppercase());
        }
    }
    parts
}

/// What a net is made of, before it has a name.
#[derive(Default)]
struct Found {
    names: Vec<Candidate>,
    pins: BTreeSet<PinInstance>,
    parts: Vec<(usize, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Suggested {
    Label,
    Power,
    /// An off-sheet connector.
    Connector,
    Entry,
    Port,
}

/// Something that suggests a name for its net.
#[derive(Debug, Clone)]
struct Candidate {
    kind: Suggested,
    name: String,
    instance: usize,
}

impl Candidate {
    fn of(kind: &str, name: &str, instance: usize) -> Option<Self> {
        let kind = match kind {
            "Net Label" => Suggested::Label,
            "Power Port" => Suggested::Power,
            "Off Sheet Connector" => Suggested::Connector,
            "Sheet Entry" => Suggested::Entry,
            "Port" => Suggested::Port,
            _ => return None,
        };
        let name = name.to_owned();
        Some(Self {
            kind,
            name,
            instance,
        })
    }
}

/// Joins the signals of a bus with the nets that are named after them.
fn join_bus(nodes: &mut Nodes, instance: usize, facts: &Facts, bus: &Bundle) {
    let label = bus.labels.iter().find_map(|l| Bus::parse(l));
    let ports = bus.ports.iter().map(|&p| {
        let name = facts.data.ports[p].name.to_uppercase();
        (
            Bus::parse(&name),
            Box::new(move |place| Key::Port(name.clone(), Some(place))) as Box<dyn Fn(i32) -> Key>,
        )
    });
    let entries = bus.entries.iter().map(|&(i, j)| {
        let name = facts.data.sheet_symbols[i].entries[j].name.to_uppercase();
        (
            Bus::parse(&name),
            Box::new(move |place| Key::Entry(i, name.clone(), Some(place)))
                as Box<dyn Fn(i32) -> Key>,
        )
    });
    let attached: Vec<_> = ports.chain(entries).collect();
    // Repeated entries say nothing about how many signals there are.
    let ranges = label
        .iter()
        .chain(attached.iter().filter_map(|(range, _)| range.as_ref()));
    let count = ranges.map(Bus::len).max().unwrap_or(0);
    for (range, key) in &attached {
        let names = label.as_ref().or(range.as_ref());
        let names = names.or(attached.iter().find_map(|(r, _)| r.as_ref()));
        let count = range.as_ref().map_or(count, Bus::len);
        for place in 0..count {
            if let Some(names) = names.filter(|n| place < n.len()) {
                let signal = Key::Label(names.signal(place));
                nodes.join((instance, key(place)), (instance, signal));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buses_and_channels_are_read() {
        let bus = Bus::parse("Data[7..0]").unwrap();
        assert_eq!(
            (bus.len(), bus.signal(0), bus.signal(7)),
            (8, "DATA7".into(), "DATA0".into())
        );
        assert_eq!(Bus::parse("DATA[3]"), None);
        assert_eq!(repeat("REPEAT(M, 1,3)").unwrap(), ["M", "1", "3"]);
        assert_eq!(repeat("Motor 1"), None);
    }
}
