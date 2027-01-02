//! Open files and the pages they show.

use crate::board::pour::{Fill, Settings};
use crate::net_color::NetColor;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use altium_io::Package;
use scene::Scene;
use serde::{Deserialize, Serialize};

use crate::board;
use crate::draftsman::DrawingFile;
use crate::footprint_library::Footprints;
use crate::library::{Editable, Library};
use crate::schematic::{self, Sheet};
use crate::symbol_library::Symbols;
use crate::{Error, Result, Section, Value, properties};

/// The kinds of file with an editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Schematic,
    SymbolLibrary,
    Board,
    FootprintLibrary,
    IntegratedLibrary,
    /// A Draftsman document: drawings of a board.
    Drawing,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "schdoc" => Self::Schematic,
            "schlib" => Self::SymbolLibrary,
            "pcbdoc" => Self::Board,
            "pcblib" => Self::FootprintLibrary,
            "intlib" => Self::IntegratedLibrary,
            "pcbdwf" => Self::Drawing,
            _ => return None,
        })
    }
}

/// An open file: one page for a sheet or board, one page per component for a library.
pub struct Document {
    pub path: PathBuf,
    pub kind: Kind,
    pub pages: Vec<Arc<Page>>,
    /// Problems met while reading.
    pub warnings: Vec<String>,
}

/// What similar objects have to have in common, or not.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Condition {
    pub section: String,
    pub row: String,
    /// Whether the value has to be the same, rather than another.
    pub same: bool,
}

/// Objects that the Select menu finds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Group {
    /// Everything of which no part is in an area: left, bottom, right and top.
    Outside { area: [f32; 4] },
    /// Drawn objects of a board that belong to no component or polygon.
    Free,
    /// Whatever has its Locked property on.
    Locked,
    /// What is within the shape of the board.
    Board,
    /// The tracks, arcs and vias of the nets that some objects are on, or of all nets. A component stands
    /// for its pads.
    Routes { objects: Option<Vec<u32>> },
    /// What is connected to some objects.
    Connected {
        objects: Vec<u32>,
        reach: crate::Reach,
    },
}

/// Something shown in the design space.
pub struct Page {
    pub name: String,
    /// The component's name without its part, in a symbol library.
    pub component: String,
    pub description: String,
    pub scene: Scene,
    /// What fitting the document shows, relative to the scene's origin.
    pub area: [f32; 4],
    /// Matches the scene's layers one to one. Empty for schematics, which have no layers to choose.
    pub layers: Vec<LayerInfo>,
    /// Areas that count as part of an object when clicked, though nothing is drawn there.
    pub zones: Vec<Zone>,
    /// What displayed positions are measured from, in mils.
    pub datum: [f64; 2],
    /// Whether the file was last used with metric units.
    pub metric: bool,
    /// Indexed by the object numbers in the scene.
    pub objects: Vec<Object>,
    pub nets: Vec<Net>,
    pub(crate) content: Box<dyn PageContent>,
    pub(crate) hit_index: std::sync::Arc<std::sync::OnceLock<scene::HitIndex>>,
    pub(crate) children: std::sync::Arc<std::sync::OnceLock<HashMap<u32, Vec<u32>>>>,
}

/// The space a component takes up, relative to the scene's origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    pub object: u32,
    pub bounds: [f32; 4],
    /// Index into the scene's layers of the side it is on.
    pub layer: Option<usize>,
}

/// What to make for manufacturers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutputKind {
    Gerbers,
    Drills,
    /// Where the parts go.
    Positions,
    /// A page that shows where the parts go, for soldering by hand.
    Soldering,
}

/// Answers questions that need the file's own data.
/// A point or line where a wire or track can snap, in mils.
#[derive(Debug, Clone)]
pub(crate) struct Connection {
    pub points: Vec<[f64; 2]>,
    pub line: bool,
    /// Board layer range `(low, high)` if limited to specific layers, or `None` for all layers
    /// (schematics and multi-layer pads).
    pub layers: Option<(i32, i32)>,
    /// Object category for PCB "Objects for Snapping" filtering, or `"all"` on schematics.
    pub kind: &'static str,
}

impl Connection {
    pub(crate) fn on_layer(&self, layer: i32) -> bool {
        self.layers
            .is_none_or(|(low, high)| layer >= low && layer <= high)
    }

    pub(crate) fn matches_kinds(&self, kinds: Option<&[String]>) -> bool {
        self.kind == "all" || kinds.is_none_or(|allowed| allowed.iter().any(|k| k == self.kind))
    }
}

/// What the Properties panel shows when nothing is selected.
pub(crate) trait PageContent: Send + Sync {
    /// Template objects retain their numbers and text for printing and privacy checks.
    fn is_template(&self, _: u32) -> bool {
        false
    }

    fn properties(&self, page: &Page, object: u32) -> Vec<Section>;

    /// Large menus shared by a column are filled in after collecting its values.
    fn fill_choices(&self, _: &Page, _: &mut properties::Field) {}

    /// Whether an object is a component or polygon, or copper that was poured for one.
    fn is_group(&self, _: u32) -> bool {
        false
    }

    fn is_locked(&self, _: u32) -> bool {
        false
    }

    /// The array of boards that something from another file is in.
    fn array_of(&self, _: u32) -> Option<u32> {
        None
    }

    /// Finds a way for a track.
    fn route(&self, _: &Page, _: &crate::Request) -> crate::Route {
        crate::Route::default()
    }

    /// The copper of polygons, as outlines with their holes.
    fn pour(&self, _: &Page, _: &[Settings]) -> Vec<Fill> {
        Vec::new()
    }

    /// Tracks that are attached to objects that move, and where they go.
    fn follow(&self, _: &Page, _: &[u32], _: &dyn Fn([f64; 2]) -> [f64; 2]) -> Vec<crate::Pushed> {
        Vec::new()
    }

    /// Moves a track sideways, with what it is connected to.
    fn drag(&self, _: &Page, _: &crate::Dragged) -> Option<Vec<crate::Pushed>> {
        None
    }

    /// Files for making a board.
    fn solid(&self) -> crate::Solid {
        crate::Solid::default()
    }

    /// The STEP files of some models.
    fn model_texts(&self, _: &[String]) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }

    fn models(&self, _: &[String]) -> Vec<(String, crate::step::Model)> {
        Vec::new()
    }

    fn left_out(&self, _: &Page, _: &crate::Variant) -> Vec<u32> {
        Vec::new()
    }

    fn output(&self, _: &Page, _: OutputKind, _: Option<&crate::Variant>) -> crate::Output {
        crate::Output::default()
    }

    /// What drawings of a board have to know about it, and what it looks like from the sides of isometric views.
    fn drawing(
        &self,
        _: &Page,
        _: &[crate::StackLayer],
        _: Option<&crate::Variant>,
        _: &[String],
    ) -> Option<crate::draftsman::Facts> {
        None
    }

    /// The objects a rule's scope applies to, or the part of it that isn't understood.
    fn matching(&self, _: &Page, _: &str) -> std::result::Result<Vec<u32>, String> {
        Ok(Vec::new())
    }

    /// What the rules prefer for new tracks and vias.
    fn sizes_for(&self, _: &Page, _: &str, _: i32) -> Option<crate::Sizes> {
        None
    }
    fn route_clearance(&self, _: &Page, _: &str, _: i32) -> f64 {
        0.0
    }

    /// What a board's design rules don't allow.
    fn check_rules(&self, _: &Page, _: RuleSet) -> Vec<crate::Violation> {
        Vec::new()
    }

    fn route_pair(&self, _: &Page, _: &crate::PairRequest) -> crate::PairRoute {
        crate::PairRoute::default()
    }

    fn tune(&self, _: &Page, _: &crate::TuneRequest) -> Option<crate::Tuned> {
        None
    }

    fn net_lengths(&self, _: &Page) -> Vec<crate::NetLength> {
        Vec::new()
    }

    fn polygon_of(&self, _: u32) -> Option<usize> {
        None
    }

    /// The parts of the internal planes of a board.
    fn planes(&self, _: &Page) -> Vec<crate::PlanePart> {
        Vec::new()
    }

    /// The polygons of a board, by their positions.
    fn polygons(&self, _: &Page) -> Vec<crate::PolygonEntry> {
        Vec::new()
    }

    /// The differential pairs of a board.
    fn pairs(&self) -> &[crate::Pair] {
        &[]
    }

    /// Whether anything is on a layer, or a via ends there.
    fn uses_layer(&self, _: i32) -> bool {
        false
    }

    /// Which kinds of design rule are checked, if the file says so.
    fn checks(&self) -> Option<crate::Checks> {
        None
    }

    /// The copper of a board, by what it is connected to.
    fn copper(&self) -> &[crate::copper::Copper] {
        &[]
    }

    /// Where polygons may not pour, apart from other copper: keepouts and polygon cutouts.
    fn pour_limits(&self, _: &Page) -> Vec<crate::copper::Copper> {
        Vec::new()
    }

    /// The largest distance that polygons keep from anything.
    fn pour_reach(&self, _: &Page) -> f64 {
        0.0
    }

    /// Whether something is a track, an arc or a via of a net, that may be taken away.
    fn is_route(&self, _: &Page, _: u32) -> bool {
        false
    }

    /// What there is on a board, for a report.
    fn facts(&self, _: &Page) -> Vec<crate::Fact> {
        Vec::new()
    }

    /// The TrueType fonts that a board uses.
    fn used_fonts(&self) -> Vec<crate::UsedFont> {
        Vec::new()
    }

    /// What to look at before the board is ordered.
    fn readiness(&self, _: &Page) -> crate::Readiness {
        crate::Readiness::default()
    }

    /// How long a track or an arc is along its middle, in mils.
    fn length_of(&self, _: u32) -> Option<f64> {
        None
    }

    /// The components that belong to a room, except those that are locked.
    fn components_of_room(&self, _: &Page, _: u32) -> Vec<u32> {
        Vec::new()
    }

    fn teardrops(&self, _: &Page, _: &crate::TeardropOptions) -> crate::Teardrops {
        crate::Teardrops::default()
    }

    fn is_teardrop(&self, _: u32) -> bool {
        false
    }

    fn stale_teardrops(&self, _: &Page, _: &Page) -> Vec<u32> {
        Vec::new()
    }

    /// The outline of a board, and those of its cutouts.
    fn edges(&self) -> &[Vec<[f64; 2]>] {
        &[]
    }

    /// The sheet, if it is one.
    fn sheet(&self) -> Option<&Sheet> {
        None
    }

    /// Where wires or tracks can connect, in mils: points, and lines that take a connection anywhere.
    fn connections(&self) -> &[Connection] {
        &[]
    }

    /// What the Properties panel shows when nothing is selected.
    fn page_properties(&self) -> Vec<Section> {
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Object {
    /// In Altium's words, such as "Net Label".
    pub kind: &'static str,
    /// What the user would call it: a designator, a net name or a text.
    pub name: String,
    /// The component this is part of.
    pub owner: Option<u32>,
    /// Index into [`Page::nets`].
    pub net: Option<u32>,
    /// For components, what ties a symbol to its footprint.
    pub unique_id: Option<String>,
    /// In a library, the position of the object's record.
    pub record: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Net {
    pub name: String,
    pub objects: Vec<u32>,
    /// On boards. For sheets it is in the project: see [`crate::net_color`].
    pub color: NetColor,
}

/// An object with its properties, each by a name of its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub object: u32,
    pub kind: &'static str,
    pub rows: Vec<properties::Row>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listing {
    /// How many there are, also if not all are listed.
    pub total: usize,
    pub objects: Vec<Listed>,
}

/// The List panel shares field descriptions and their menus across the whole page.
/// Two columns can have the same name and different ways to edit them.
#[derive(Debug, Serialize)]
pub struct ObjectTable {
    pub columns: Vec<(String, Option<properties::Field>)>,
    pub objects: Vec<TableObject>,
}

#[derive(Debug, Serialize)]
pub struct TableObject {
    pub object: u32,
    pub kind: &'static str,
    pub cells: Vec<(usize, Value)>,
}

/// Which kinds of design rule to check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleSet {
    All,
    /// Those the board has for a check on demand.
    Batch,
    /// Those, and the ones for checking while the user works.
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LayerGroup {
    /// Copper that is drawn as it will be made.
    Signal,
    /// Copper that is drawn where it will be removed.
    Plane,
    ComponentPair,
    Mechanical,
    /// Pad numbers and net names.
    Labels,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerInfo {
    pub id: i32,
    pub name: String,
    pub group: LayerGroup,
    pub color: [u8; 3],
    pub shown: bool,
    /// Whether anything is drawn on it.
    pub used: bool,
}

impl Document {
    pub fn open(path: &Path) -> Result<Self> {
        let kind = Kind::of(path).ok_or(Error::UnknownKind)?;
        Self::read(path, kind, std::fs::read(path)?)
    }

    fn read(path: &Path, kind: Kind, bytes: Vec<u8>) -> Result<Self> {
        let context = crate::special::Context::for_path(path);
        let (pages, diagnostics) = match kind {
            Kind::Schematic => {
                let document = altium::sch::Document::from_bytes(bytes)?;
                let diagnostics = document.diagnostics.clone();
                (vec![Sheet::page(&context, document)], diagnostics)
            }
            Kind::SymbolLibrary | Kind::FootprintLibrary => {
                let package = Package::open(bytes)?;
                let pages = match kind {
                    Kind::SymbolLibrary => Library::<Symbols>::read(&package)?.pages(),
                    _ => Library::<Footprints>::read(&package)?.pages(),
                };
                return Ok(Self::from_pages(path, kind, pages));
            }
            Kind::Board => {
                let package = Package::open(bytes)?;
                let folder = path.parent().unwrap_or(Path::new("."));
                let source = board::Source::of(&package.contents().streams);
                let read = board::page::read(&context, folder, source, None, true)?;
                (vec![read.page], read.diagnostics)
            }
            Kind::Drawing => {
                let package = Package::open(bytes)?;
                let file = DrawingFile::read(path, &package)?;
                let mut document = Self::from_pages(path, kind, file.pages());
                let unknown = file.unknown();
                if !unknown.is_empty() {
                    let list = unknown.join(", ");
                    let text = format!("These objects are kept, but can't be shown yet: {list}");
                    document.warnings.push(text);
                }
                return Ok(document);
            }
            Kind::IntegratedLibrary => {
                let library = altium::IntegratedLibrary::from_bytes(bytes)?;
                let symbols = library.schematic_libraries.into_iter();
                let mut pages: Vec<_> = symbols
                    .flat_map(|l| schematic::library_pages(l.library))
                    .collect();
                for part in library.footprint_libraries {
                    pages.extend(board::footprint_pages(part.library));
                }
                (pages, library.diagnostics)
            }
        };
        let pages = pages.into_iter().map(Arc::new).collect();
        let warnings = diagnostics.into_iter().map(|d| d.message).collect();
        Ok(Self {
            path: path.to_owned(),
            kind,
            pages,
            warnings,
        })
    }
}

impl Document {
    pub fn from_pages(path: &Path, kind: Kind, pages: Vec<Arc<Page>>) -> Self {
        Self {
            path: path.to_owned(),
            kind,
            pages,
            warnings: Vec::new(),
        }
    }
}

impl Page {
    /// What the Properties panel shows when nothing is selected.
    pub fn own_properties(&self) -> Vec<Section> {
        self.content.page_properties()
    }

    /// How many objects of each kind there are among some.
    pub fn kinds_of(&self, objects: &[u32]) -> BTreeMap<&'static str, usize> {
        let mut kinds = BTreeMap::new();
        for object in objects.iter().filter_map(|&o| self.object(o)) {
            *kinds.entry(object.kind).or_default() += 1;
        }
        kinds
    }

    /// Properties of the selection: of one object, or what several of one kind have in common.
    pub fn properties_of(&self, objects: &[u32]) -> Vec<Section> {
        let mut kinds = objects.iter().filter_map(|&o| Some(self.object(o)?.kind));
        let first = kinds.next();
        if first.is_none() || kinds.any(|k| Some(k) != first) {
            return Vec::new();
        }
        let all = objects.iter().map(|&o| self.sections(o)).collect();
        self.with_choices(properties::combine(all))
    }

    /// The place nearest to a point, within `reach`, that a wire or track can connect to. Ends of
    /// things come before the middle of wires. When `layer` is `Some`, only connections present on
    /// that layer (including multi-layer pads and spanning vias) are considered. When `kinds` is
    /// `Some`, only PCB hotspots whose object category is listed are considered. In mils.
    pub fn connection_near(
        &self,
        at: [f64; 2],
        reach: f64,
        layer: Option<i32>,
        kinds: Option<&[String]>,
    ) -> Option<[f64; 2]> {
        let away = |p: [f64; 2]| (p[0] - at[0]).hypot(p[1] - at[1]);
        let near = |p: &[f64; 2]| away(*p) <= reach;
        let matching =
            |c: &&Connection| layer.is_none_or(|l| c.on_layer(l)) && c.matches_kinds(kinds);
        let ends = self
            .content
            .connections()
            .iter()
            .filter(matching)
            .flat_map(|c| &c.points);
        let end = ends
            .copied()
            .filter(near)
            .min_by(|a, b| away(*a).total_cmp(&away(*b)));
        // On schematics, the Electrical Grid snaps to pins, junctions, and wire vertices — not
        // arbitrary off-grid points along the middle of a wire (#35).
        if self.layers.is_empty() {
            return end;
        }
        let lines = self
            .content
            .connections()
            .iter()
            .filter(|c| c.line && matching(c));
        let middle = lines.flat_map(|c| c.points.windows(2)).filter_map(|line| {
            // Only lines straight up or across, where the nearest place is on the same grid.
            let [a, b] = [line[0], line[1]];
            let along = usize::from(a[0] == b[0]);
            let level = 1 - along;
            let inside = at[along] > a[along].min(b[along]) && at[along] < a[along].max(b[along]);
            let mut on = at;
            on[level] = a[level];
            (a[level] == b[level] && inside).then_some(on)
        });
        end.or_else(|| {
            middle
                .filter(near)
                .min_by(|a, b| away(*a).total_cmp(&away(*b)))
        })
    }

    pub fn properties(&self, object: u32) -> Vec<Section> {
        self.with_choices(self.sections(object))
    }

    fn with_choices(&self, mut sections: Vec<Section>) -> Vec<Section> {
        for row in sections.iter_mut().flat_map(|s| &mut s.rows) {
            if let Some(field) = &mut row.field {
                self.content.fill_choices(self, field);
            }
        }
        sections
    }

    /// Properties without the choices of large menus.
    pub(crate) fn sections(&self, object: u32) -> Vec<Section> {
        if self.objects.get(object as usize).is_none() {
            return Vec::new();
        }
        self.content.properties(self, object)
    }

    /// Leave out what stands for all of a library's component or synthetic ratsnest connections.
    fn listable(&self, objects: Option<&[u32]>) -> Vec<u32> {
        let is_wanted = |o: &u32| {
            let object = self.object(*o);
            object.is_some_and(|o| !matches!(o.kind, "Symbol" | "Footprint" | "Connection"))
        };
        let all = match objects {
            Some(objects) => objects.to_vec(),
            None => (0..self.objects.len() as u32).collect(),
        };
        all.into_iter().filter(is_wanted).collect()
    }

    /// A property that an object has twice goes by its section too.
    fn list_rows(sections: Vec<Section>) -> Vec<properties::Row> {
        let mut rows: Vec<properties::Row> = Vec::new();
        for section in sections {
            for mut row in section.rows {
                if rows.iter().any(|r| r.name == row.name) {
                    row.name = format!("{} {}", section.title, row.name);
                }
                rows.push(row);
            }
        }
        // Shapes have the color of their border as their color, so that all of them can be compared.
        if !rows.iter().any(|r| r.name == "Color") {
            let is_color = |r: &&mut properties::Row| {
                matches!(r.value, properties::Value::Color(_))
                    && ["Border", "Text Color"].contains(&&*r.name)
            };
            if let Some(row) = rows.iter_mut().find(is_color) {
                row.name = "Color".to_owned();
            }
        }
        rows
    }

    /// A bounded list with self-contained rows, for callers such as the MCP server.
    pub fn listed(&self, objects: Option<&[u32]>, most: usize) -> Listing {
        let all = self.listable(objects);
        let list = |&object: &u32| Listed {
            object,
            kind: self.objects[object as usize].kind,
            rows: Self::list_rows(self.properties(object)),
        };
        Listing {
            total: all.len(),
            objects: all.iter().take(most).map(list).collect(),
        }
    }

    /// All objects for sorting and filtering in the List panel.
    pub fn table(&self, objects: Option<&[u32]>) -> ObjectTable {
        let mut indices = HashMap::new();
        let mut columns = Vec::new();
        let objects = self
            .listable(objects)
            .into_iter()
            .map(|object| {
                let rows = Self::list_rows(self.sections(object));
                let cells = rows
                    .into_iter()
                    .map(|row| {
                        let column = (row.name, row.field);
                        let index = *indices.entry(column).or_insert_with_key(|column| {
                            let (name, mut field) = column.clone();
                            if let Some(f) = &mut field {
                                self.content.fill_choices(self, f);
                            }
                            columns.push((name, field));
                            columns.len() - 1
                        });
                        (index, row.value)
                    })
                    .collect();
                TableObject {
                    object,
                    kind: self.objects[object as usize].kind,
                    cells,
                }
            })
            .collect();
        ObjectTable { columns, objects }
    }

    /// Every object of the same kind as one that is like it, or unlike it, in some of its
    /// properties. They are named by section and row.
    pub fn similar(&self, object: u32, conditions: &[Condition]) -> Vec<u32> {
        let Some(kind) = self.object(object).map(|o| o.kind) else {
            return Vec::new();
        };
        let value = |sections: &[Section], condition: &Condition| {
            let mut rows = sections
                .iter()
                .filter(|s| s.title == condition.section)
                .flat_map(|s| &s.rows);
            let row = rows.find(|r| r.name == condition.row)?;
            Some(row.value.clone())
        };
        let model = self.properties(object);
        let wanted: Vec<_> = conditions.iter().map(|c| (c, value(&model, c))).collect();
        let fits = |other: u32| {
            let sections = self.properties(other);
            let same = |(c, wanted): &(&Condition, Option<Value>)| {
                (value(&sections, c) == *wanted) == c.same
            };
            wanted.iter().all(same)
        };
        let all = self.objects.iter().enumerate();
        let of_kind = all.filter(|(_, o)| o.kind == kind).map(|(i, _)| i as u32);
        of_kind.filter(|&o| wanted.is_empty() || fits(o)).collect()
    }

    /// Finds a way for a track on a board.
    pub fn route(&self, request: &crate::Request) -> crate::Route {
        self.content.route(self, request)
    }

    /// Computes the copper of polygons on a board.
    pub(crate) fn pour(&self, polygons: &[Settings]) -> Vec<Fill> {
        self.content.pour(self, polygons)
    }

    /// The tracks on a board that are attached to objects that move, and where they go. `to` moves a
    /// point like the objects.
    pub fn follow(&self, moved: &[u32], to: &dyn Fn([f64; 2]) -> [f64; 2]) -> Vec<crate::Pushed> {
        let mut all = self.members_of(moved);
        all.sort_unstable();
        self.content.follow(self, &all, to)
    }

    /// Moves a track on a board sideways. Gives the tracks to replace, or `None` if it is held in
    /// place.
    pub fn drag(&self, dragged: &crate::Dragged) -> Option<Vec<crate::Pushed>> {
        self.content.drag(self, dragged)
    }

    /// Files for making a board.
    /// What the board and its parts are in space. Nothing for a sheet.
    pub fn solid(&self) -> crate::Solid {
        self.content.solid()
    }

    /// The models that bodies of [`Page::solid`] name, as far as they can be read.
    pub(crate) fn model_texts(&self, ids: &[String]) -> Vec<(String, Vec<u8>)> {
        self.content.model_texts(ids)
    }

    pub fn models(&self, ids: &[String]) -> Vec<(String, crate::step::Model)> {
        self.content.models(ids)
    }

    pub fn output(&self, kind: OutputKind) -> crate::Output {
        self.content.output(self, kind, None)
    }

    /// The same for a variant of the project, which only makes a difference for lists of parts.
    pub fn output_of(&self, kind: OutputKind, variant: Option<&crate::Variant>) -> crate::Output {
        self.content.output(self, kind, variant)
    }

    /// The objects on a board that a rule's scope applies to, or the part of the scope that isn't
    /// understood.
    pub fn matching(&self, scope: &str) -> std::result::Result<Vec<u32>, String> {
        self.content.matching(self, scope)
    }

    /// The left, bottom, right and top of a board's shape.
    pub fn board_bounds(&self) -> Option<[f64; 4]> {
        let border = self.edges().first()?;
        let bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        Some(
            border
                .iter()
                .fold(bounds, |[left, bottom, right, top], [x, y]| {
                    [left.min(*x), bottom.min(*y), right.max(*x), top.max(*y)]
                }),
        )
    }

    /// What a board's rules prefer for new tracks and vias of a net.
    pub fn sizes_for(&self, net: &str, layer: i32) -> Option<crate::Sizes> {
        self.content.sizes_for(self, net, layer)
    }

    /// Clearance required for a new track of `net` on `layer`, from the board's rules.
    pub fn route_clearance(&self, net: &str, layer: i32) -> f64 {
        self.content.route_clearance(self, net, layer)
    }

    /// Checks a board against its design rules.
    pub fn check_rules(&self) -> Vec<crate::Violation> {
        crate::board::shorten(self.content.check_rules(self, RuleSet::All))
    }

    /// The same for some kinds of rule. For `Any`, nothing is left out, however much there is.
    pub fn check_rule_set(&self, which: RuleSet) -> Vec<crate::Violation> {
        let found = self.content.check_rules(self, which);
        match which {
            RuleSet::Any => found,
            _ => crate::board::shorten(found),
        }
    }

    /// Finds ways for both nets of a differential pair.
    pub fn route_pair(&self, request: &crate::PairRequest) -> crate::PairRoute {
        self.content.route_pair(self, request)
    }

    /// Bends that make a connection longer. `None` if the object isn't a track that can have any.
    pub fn tune(&self, request: &crate::TuneRequest) -> Option<crate::Tuned> {
        self.content.tune(self, request)
    }

    /// How long the tracks of each net are, and what the rules ask for.
    pub fn net_lengths(&self) -> Vec<crate::NetLength> {
        self.content.net_lengths(self)
    }

    /// The position of the polygon that an object is, or is the copper of.
    pub fn polygon_of(&self, object: u32) -> Option<usize> {
        self.content.polygon_of(object)
    }

    /// The parts of the internal planes of a board. A plane that isn't split is one part.
    pub fn planes(&self) -> Vec<crate::PlanePart> {
        self.content.planes(self)
    }

    /// The part of an internal plane at a point. In a gap, it is the nearest.
    pub fn plane_at(&self, layer: i32, at: [f64; 2]) -> Option<crate::PlanePart> {
        let parts = self.planes().into_iter().filter(|p| p.layer == layer);
        let away = |part: &crate::PlanePart| part.distance(at);
        parts.min_by(|a, b| away(a).total_cmp(&away(b)))
    }

    /// The outline of a board, and those of its cutouts.
    pub(crate) fn edges(&self) -> &[Vec<[f64; 2]>] {
        self.content.edges()
    }

    /// The components that move with a room.
    pub fn components_of_room(&self, room: u32) -> Vec<u32> {
        self.content.components_of_room(self, room)
    }

    /// The teardrops that a board would get.
    pub fn teardrops(&self, options: &crate::TeardropOptions) -> crate::Teardrops {
        self.content.teardrops(self, options)
    }

    /// The teardrops that are there: all, or those that touch some objects.
    pub fn teardrops_on(&self, objects: Option<&[u32]>) -> Vec<u32> {
        let all = 0..self.objects.len() as u32;
        let mut drops: Vec<u32> = all.filter(|o| self.content.is_teardrop(*o)).collect();
        let Some(objects) = objects.filter(|_| !drops.is_empty()) else {
            return drops;
        };
        let wanted = self.members_of(objects);
        let copper = self.copper();
        let on = |list: &[u32]| -> Vec<&crate::copper::Copper> {
            copper.iter().filter(|p| list.contains(&p.object)).collect()
        };
        let (own, others) = (on(&drops), on(&wanted));
        let is_on = |drop: &u32| {
            let mut pieces = own.iter().filter(|p| p.object == *drop);
            wanted.contains(drop) || pieces.any(|p| others.iter().any(|o| p.touches(o)))
        };
        drops.retain(is_on);
        drops
    }

    /// Teardrops of this page that don't belong to anything any more, given how it was before.
    pub(crate) fn stale_teardrops(&self, before: &Page) -> Vec<u32> {
        self.content.stale_teardrops(self, before)
    }

    /// The polygons of a board, by their positions.
    pub fn polygons(&self) -> Vec<crate::PolygonEntry> {
        self.content.polygons(self)
    }

    /// The differential pairs of a board.
    pub fn pairs(&self) -> &[crate::Pair] {
        self.content.pairs()
    }

    /// Whether anything is on a layer of a board, or a via ends there.
    pub fn uses_layer(&self, layer: i32) -> bool {
        self.content.uses_layer(layer)
    }

    /// Which kinds of design rule are checked, if the file says so.
    pub fn checks(&self) -> Option<crate::Checks> {
        self.content.checks()
    }

    /// What there is on a board, for a report.
    pub fn facts(&self) -> Vec<crate::Fact> {
        self.content.facts(self)
    }

    /// Leaves out objects of some kinds, unless there are no others.
    pub fn without_kinds(&self, objects: Vec<u32>, kinds: &[String]) -> Vec<u32> {
        let is_out = |object: &u32| {
            let kind = self.object(*object).map(|o| o.kind);
            kind.is_some_and(|kind| kinds.iter().any(|k| k == kind))
        };
        let left: Vec<_> = objects.iter().copied().filter(|o| !is_out(o)).collect();
        if left.is_empty() { objects } else { left }
    }

    /// The TrueType fonts that a board uses, and where its letters come from.
    pub fn used_fonts(&self) -> Vec<crate::UsedFont> {
        self.content.used_fonts()
    }

    /// What to look at before the board is ordered.
    pub fn readiness(&self) -> crate::Readiness {
        self.content.readiness(self)
    }

    /// The nearest points of the copper of two objects, in mils. `None` if one of them has no copper.
    pub fn nearest(&self, a: u32, b: u32) -> Option<([f64; 2], [f64; 2])> {
        crate::board::nearest(self.copper(), a, b)
    }

    /// How long the tracks and arcs among some objects are together, in mils, and how many of them there are.
    pub fn length_of(&self, objects: &[u32]) -> (f64, usize) {
        let lengths = objects.iter().filter(|o| self.object(**o).is_some());
        let lengths = lengths.filter_map(|o| self.content.length_of(*o));
        lengths.fold((0.0, 0), |(sum, count), length| (sum + length, count + 1))
    }

    /// The copper of a board as geometry. Empty for anything else.
    pub fn copper(&self) -> &[crate::copper::Copper] {
        self.content.copper()
    }

    pub(crate) fn pour_limits(&self) -> Vec<crate::copper::Copper> {
        self.content.pour_limits(self)
    }

    pub(crate) fn pour_reach(&self) -> f64 {
        self.content.pour_reach(self)
    }

    /// Bounds in the scene as positions in the file.
    pub(crate) fn in_mils(&self, bounds: [f32; 4]) -> [f64; 4] {
        let [x, y] = self.scene.origin;
        let [left, bottom, right, top] = bounds.map(f64::from);
        [left + x, bottom + y, right + x, top + y]
    }

    pub fn object(&self, object: u32) -> Option<&Object> {
        self.objects.get(object as usize)
    }

    pub fn net_name(&self, object: u32) -> Option<&str> {
        let net = self.object(object)?.net?;
        Some(&self.nets.get(net as usize)?.name)
    }

    /// Objects at a point (relative to the scene's origin), in the order repeated clicks go
    /// through them.
    ///
    /// `place` says how far up a layer of the scene is drawn, or `None` if it isn't shown.
    pub fn hit(
        &self,
        at: [f32; 2],
        reach: f32,
        place: impl Fn(usize) -> Option<usize>,
    ) -> Vec<u32> {
        let visible = |layer: usize| place(layer).is_some();
        let mut found: Vec<u32> = Vec::new();
        let mut add = |object: u32| {
            if !found.contains(&object) {
                found.push(object);
            }
        };
        let mut hits = self
            .hit_index
            .get_or_init(|| scene::HitIndex::build(&self.scene))
            .hit(&self.scene, at, reach, visible);
        // What is drawn in front comes first. That is the current layer, not the one on top.
        hits.sort_by_key(|hit| std::cmp::Reverse(place(hit.layer)));
        for hit in &hits {
            if self.content.is_template(hit.object) {
                continue;
            }
            // Clicking the drawing of a component means the component. Pads, pins and texts are
            // useful on their own, so they come before it.
            let object = &self.objects[hit.object as usize];
            if let Some(array) = self.content.array_of(hit.object) {
                add(array);
                continue;
            }
            match object.owner {
                Some(owner) if !matches!(object.kind, "Pad" | "Pin") && !is_text(object.kind) => {
                    add(owner);
                    add(hit.object);
                }
                Some(owner) => {
                    add(hit.object);
                    add(owner);
                }
                None => add(hit.object),
            }
        }
        // The smallest component first, so that one inside another can be reached.
        let inside = |z: &&Zone| {
            let [left, bottom, right, top] = z.bounds;
            (left..=right).contains(&at[0])
                && (bottom..=top).contains(&at[1])
                && z.layer.is_none_or(visible)
        };
        let mut zones: Vec<_> = self.zones.iter().filter(inside).collect();
        let area = |z: &Zone| (z.bounds[2] - z.bounds[0]) * (z.bounds[3] - z.bounds[1]);
        zones.sort_by(|a, b| area(a).total_cmp(&area(b)));
        let whole = |z: &&Zone| self.content.array_of(z.object).unwrap_or(z.object);
        zones.iter().map(whole).for_each(add);
        found
    }

    /// Objects in an area (left, bottom, right, top, relative to the scene's origin). With
    /// `touching`, any part of an object is enough; without it, all of the object must be inside.
    pub fn in_area(
        &self,
        area: [f32; 4],
        touching: bool,
        visible: impl Fn(usize) -> bool,
    ) -> Vec<u32> {
        let inside =
            |b: [f32; 4]| b[0] >= area[0] && b[1] >= area[1] && b[2] <= area[2] && b[3] <= area[3];
        let mut found = std::collections::BTreeSet::new();
        // Parts of components stand for the component, except for texts.
        let mut owners = std::collections::BTreeSet::new();
        for object in self.scene.in_rect(area, touching, visible) {
            if self.content.is_template(object) {
                continue;
            }
            if let Some(array) = self.content.array_of(object) {
                owners.insert(array);
                continue;
            }
            match self.object(object) {
                Some(Object {
                    kind: "Connection", ..
                }) => {}
                Some(Object {
                    owner: Some(owner),
                    kind,
                    ..
                }) if !is_text(kind) => {
                    owners.insert(*owner);
                }
                _ => {
                    found.insert(object);
                }
            }
        }
        found.extend(
            owners
                .into_iter()
                .filter(|&owner| touching || { self.bounds_of(owner).is_some_and(inside) }),
        );
        found.into_iter().collect()
    }

    /// The area of an object, and that of a component with all that belongs to it.
    fn bounds_of(&self, object: u32) -> Option<[f32; 4]> {
        let zone = self.zones.iter().find(|z| z.object == object);
        zone.map(|z| z.bounds)
            .or_else(|| self.scene.bounds_of(|o| o == object))
    }

    /// The area of an object without its texts, which would make it needlessly large.
    pub fn box_of(&self, object: u32) -> Option<[f32; 4]> {
        self.boxes_of(&[object])[0]
    }

    /// Selection filter category name for an object, matching `ui/src/selectionFilter.ts` (#40, #42).
    pub fn selection_category(&self, object: u32) -> &'static str {
        let kind = self.object(object).map_or("", |o| o.kind);
        if !self.layers.is_empty() {
            if self.polygon_of(object).is_some() {
                return "polygons";
            }
            return match kind {
                "Component" => "components",
                "Track" => "tracks",
                "Arc" => "arcs",
                "Pad" => "pads",
                "Via" => "vias",
                "Polygon" | "Polygon Pour" | "Polygon Cutout" | "Polygon Pour Cutout" => "polygons",
                "Region" | "Board Cutout" => "regions",
                "Fill" => "fills",
                "Text" | "Designator" | "Comment" | "Dimension" => "texts",
                "3D Body" => "bodies",
                "Room" => "rooms",
                _ => "other",
            };
        }
        match kind {
            "Part" => "components",
            "Wire" | "Bus" | "Bus Entry" | "Signal Harness" => "wires",
            "Port" | "Power Port" | "Off Sheet Connector" | "Sheet Entry" | "Harness Entry" => {
                "ports"
            }
            "Net Label" => "netLabels",
            "Pin" => "pins",
            "Designator" | "Parameter" | "Text String" | "Text Frame" | "Note" | "Sheet Name"
            | "Sheet File Name" => "texts",
            "Sheet Symbol" | "Harness Connector" => "sheetSymbols",
            "Line" | "Polygon" | "Rectangle" | "Round Rectangle" | "Arc" | "Full Circle"
            | "Ellipse" | "Pie Chart" | "Bezier" | "Image" | "Blanket" => "graphics",
            _ => "other",
        }
    }

    /// Filters a list of objects by enabled Selection Filter categories without any count cap (#40, #41).
    pub fn filter_by_categories(
        &self,
        mut objects: Vec<u32>,
        categories: Option<&[String]>,
    ) -> Vec<u32> {
        objects.retain(|&o| !self.content.is_template(o));
        let Some(allowed) = categories else {
            return objects;
        };
        objects.retain(|&o| {
            let category = self.selection_category(o);
            allowed.iter().any(|c| c == category)
        });
        objects
    }

    /// The green selection rectangle follows a pin's body. Printing still needs its labels.
    pub fn selection_boxes(&self, objects: &[u32]) -> Vec<Option<[f32; 4]>> {
        let mut boxes = self.boxes_of(objects);
        if !self.layers.is_empty() {
            return boxes;
        }
        let mut pins: HashMap<u32, Option<[f32; 4]>> = objects
            .iter()
            .filter(|&&o| self.object(o).is_some_and(|item| item.kind == "Pin"))
            .map(|&o| (o, None))
            .collect();
        if pins.is_empty() {
            return boxes;
        }
        for shape in self.scene.layers.iter().flat_map(|l| &l.shapes) {
            if let Some(bounds) = pins.get_mut(&shape.object)
                && shape.as_line().is_some()
            {
                let line = shape.bounds();
                *bounds = Some(bounds.map_or(line, |old| scene::join(old, line)));
            }
        }
        for (o, bounds) in objects.iter().zip(&mut boxes) {
            if let Some(Some(body)) = pins.get(o) {
                *bounds = Some(*body);
            }
        }
        boxes
    }

    /// The same for several objects, going through the drawing only once.
    pub fn boxes_of(&self, objects: &[u32]) -> Vec<Option<[f32; 4]>> {
        const TEXTS: [&str; 4] = ["Parameter", "Designator", "Comment", "Text"];
        let index = self
            .hit_index
            .get_or_init(|| scene::HitIndex::build(&self.scene));
        let children = self.children_map();
        objects
            .iter()
            .map(|&object| {
                let mut bounds = index.object_bounds(object);
                if let Some(parts) = children.get(&object) {
                    for &part in parts {
                        if let Some(obj) = self.objects.get(part as usize)
                            && !TEXTS.contains(&obj.kind)
                            && let Some(b) = index.object_bounds(part)
                        {
                            bounds = Some(bounds.map_or(b, |a| scene::join(a, b)));
                        }
                    }
                }
                bounds
            })
            .collect()
    }

    /// The components of a board that a variant leaves out. For sheets, see [`crate::left_out`], which knows
    /// how often a sheet is used.
    pub fn left_out(&self, variant: &crate::Variant) -> Vec<u32> {
        self.content.left_out(self, variant)
    }

    /// Which of some objects are in an area, by the same rules as `in_area`. Pads and the like count
    /// for themselves here.
    pub fn among(
        &self,
        objects: &[u32],
        area: [f32; 4],
        touching: bool,
        visible: impl Fn(usize) -> bool,
    ) -> Vec<u32> {
        let mut found = self.scene.in_rect(area, touching, &visible);
        found.extend(self.in_area(area, touching, &visible));
        found.sort_unstable();
        let is_found = |o: &u32| found.binary_search(o).is_ok();
        objects.iter().copied().filter(is_found).collect()
    }

    /// Objects that a line touches, or that are completely inside of a line that goes around them. With two
    /// points it is the first, with more the second. `among` is for objects to choose from. Without it, parts
    /// of a component stand for the component, as in [`Page::in_area`].
    pub fn by_line(
        &self,
        line: &[[f32; 2]],
        among: Option<&[u32]>,
        visible: impl Fn(usize) -> bool,
    ) -> Vec<u32> {
        let is_line = line.len() == 2;
        let found: BTreeMap<u32, bool> = match *line {
            [from, to] => {
                let touched = self.scene.on_line(from, to, visible).into_iter();
                touched.map(|o| (o, true)).collect()
            }
            _ => self.scene.in_lasso(line, visible),
        };
        // A component is touched where any of its parts is, and is inside if all of them are.
        let mut selected: BTreeMap<u32, bool> = BTreeMap::new();
        for (&object, &is) in &found {
            if self.content.is_template(object) {
                continue;
            }
            if self.object(object).is_some_and(|o| o.kind == "Connection") {
                continue;
            }
            let part = self.object(object).filter(|o| !is_text(o.kind));
            let whole = part.and_then(|o| o.owner).unwrap_or(object);
            let whole = self.content.array_of(object).unwrap_or(whole);
            let all = selected.entry(whole).or_insert(!is_line);
            *all = if is_line { *all || is } else { *all && is };
        }
        let is_in = |all: &BTreeMap<u32, bool>, o: u32| all.get(&o) == Some(&true);
        match among {
            Some(among) => {
                let wanted = among.iter().copied();
                wanted
                    .filter(|o| is_in(&found, *o) || is_in(&selected, *o))
                    .collect()
            }
            None => selected
                .into_iter()
                .filter(|(_, is)| *is)
                .map(|(o, _)| o)
                .collect(),
        }
    }

    /// Objects of some kinds that have a name, with their names.
    pub fn named(&self, kinds: &[String]) -> Vec<(u32, String)> {
        let objects = self.objects.iter().enumerate();
        let wanted =
            objects.filter(|(_, o)| !o.name.is_empty() && kinds.iter().any(|k| k == o.kind));
        wanted.map(|(i, o)| (i as u32, o.name.clone())).collect()
    }

    /// The objects of a group, as far as they are on layers on show.
    pub fn group(&self, group: &Group, visible: impl Fn(usize) -> bool) -> Vec<u32> {
        const EVERYWHERE: [f32; 4] = [f32::MIN, f32::MIN, f32::MAX, f32::MAX];
        let mut found = self.in_area(EVERYWHERE, true, &visible);
        match group {
            Group::Outside { area } => {
                let mut touched = self.in_area(*area, true, &visible);
                // An area in the middle of a component may touch nothing of it.
                let around = self.zones.iter().filter(|z| {
                    let [left, bottom, right, top] = z.bounds;
                    left <= area[2] && right >= area[0] && bottom <= area[3] && top >= area[1]
                });
                let whole = |z: &Zone| self.content.array_of(z.object).unwrap_or(z.object);
                touched.extend(around.map(whole));
                touched.sort_unstable();
                found.retain(|o| touched.binary_search(o).is_err());
            }
            Group::Free => {
                let is_part = |o: &u32| self.object(*o).is_none_or(|o| o.owner.is_some());
                found.retain(|o| !is_part(o) && !self.content.is_group(*o));
            }
            Group::Locked => {
                // Pads can be locked one by one, although all of them stand for the component.
                found.extend(self.scene.in_rect(EVERYWHERE, true, &visible));
                found.sort_unstable();
                found.dedup();
                found.retain(|o| self.content.is_locked(*o));
            }
            Group::Board => {
                let edges = self.content.edges();
                let Some((shape, _)) = edges.split_first() else {
                    return Vec::new();
                };
                let [left, bottom, right, top] = crate::copper::bounds(shape);
                // Parts may stand over the edge, but a frame around the board isn't on it.
                found.retain(|&o| {
                    self.bounds_of(o).is_some_and(|b| {
                        let [a, b, c, d] = b.map(f64::from);
                        let fits = c - a <= right - left || d - b <= top - bottom;
                        fits && crate::copper::inside(shape, [(a + c) / 2.0, (b + d) / 2.0])
                    })
                });
            }
            Group::Routes { objects } => {
                let nets = objects.as_ref().map(|objects| {
                    let own = self.members_of(objects).into_iter();
                    let nets = own.filter_map(|o| self.object(o)?.net);
                    nets.collect::<std::collections::BTreeSet<_>>()
                });
                let is_wanted = |o: &u32| {
                    let net = self.object(*o).and_then(|o| o.net);
                    let is_on = net.is_some_and(|n| nets.as_ref().is_none_or(|w| w.contains(&n)));
                    is_on && self.content.is_route(self, *o)
                };
                return (0..self.objects.len() as u32).filter(is_wanted).collect();
            }
            // On layers that aren't on show too: a connection doesn't end there.
            Group::Connected { objects, reach } => {
                return crate::connected::connected(self, objects, *reach);
            }
        }
        found
    }

    /// Which of some objects are locked.
    pub fn locked(&self, objects: &[u32]) -> Vec<u32> {
        let locked = objects.iter().copied();
        locked.filter(|o| self.content.is_locked(*o)).collect()
    }

    /// The object and everything it is made of.
    pub fn members(&self, object: u32) -> Vec<u32> {
        self.members_of(&[object])
    }

    /// The same for several objects: first those themselves, and then all parts of them.
    fn children_map(&self) -> &HashMap<u32, Vec<u32>> {
        self.children.get_or_init(|| {
            let mut map: HashMap<u32, Vec<u32>> = HashMap::new();
            for (i, object) in self.objects.iter().enumerate() {
                if let Some(owner) = object.owner {
                    map.entry(owner).or_default().push(i as u32);
                }
            }
            map
        })
    }

    pub fn members_of(&self, objects: &[u32]) -> Vec<u32> {
        let children = self.children_map();
        let mut members = objects.to_vec();
        for owner in objects {
            if let Some(parts) = children.get(owner) {
                members.extend_from_slice(parts);
            }
        }
        members
    }

    /// Objects of a kind and name, ignoring case.
    pub fn find(&self, kind: &str, name: &str) -> Option<u32> {
        let found = |o: &Object| o.kind == kind && o.name.eq_ignore_ascii_case(name);
        self.objects.iter().position(found).map(|i| i as u32)
    }
}

fn is_text(kind: &str) -> bool {
    matches!(kind, "Text" | "Designator" | "Comment" | "Parameter")
}

#[cfg(test)]
mod connection_tests {
    use super::Connection;

    #[test]
    fn layer_filter_distinguishes_single_layer_multi_layer_and_via_spans() {
        let top_smd = Connection {
            points: vec![[10.0, 10.0]],
            line: false,
            layers: Some((1, 1)),
            kind: "pads",
        };
        let bottom_smd = Connection {
            points: vec![[10.0, 10.0]],
            line: false,
            layers: Some((32, 32)),
            kind: "pads",
        };
        let through_hole = Connection {
            points: vec![[10.0, 10.0]],
            line: false,
            layers: None,
            kind: "pads",
        };
        let blind_via = Connection {
            points: vec![[10.0, 10.0]],
            line: false,
            layers: Some((1, 4)),
            kind: "vias",
        };
        assert!(top_smd.on_layer(1));
        assert!(!top_smd.on_layer(32));
        assert!(!bottom_smd.on_layer(1));
        assert!(bottom_smd.on_layer(32));
        assert!(through_hole.on_layer(1) && through_hole.on_layer(32));
        assert!(blind_via.on_layer(1) && blind_via.on_layer(2) && !blind_via.on_layer(32));
        let only_vias = vec!["vias".to_owned()];
        assert!(!top_smd.matches_kinds(Some(&only_vias)));
        assert!(blind_via.matches_kinds(Some(&only_vias)));
        assert!(top_smd.matches_kinds(None));
    }
}
