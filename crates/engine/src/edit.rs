//! Changes the user can make, and undoing them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use altium_io::Package;
use serde::{Deserialize, Serialize};

use crate::align::Arrangement;
use crate::board_file::BoardFile;
use crate::footprint_library::Footprints;
use crate::library::{Editable, Format, Library};
pub use crate::properties::Value as FieldValue;
use crate::sheet_file::SheetFile;
use crate::symbol::{Motion, NewItem};
use crate::symbol_library::Symbols;
use crate::{Document, Error, Kind, Page, Result, symbol_library};

/// Why a change can't be made.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Fault {
    #[error("this part has data Altidumb can't take apart, so it can only be viewed")]
    Unreadable,
    #[error("{0} can't be changed")]
    Field(String),
    #[error("this needs a different number of points")]
    Points,
    #[error("on sheets and in symbols, things turn by quarters only")]
    Angle,
    #[error("click a round hole or an arc of the board in a view")]
    NothingRound,
    #[error("click a straight edge in a view, and for an angle a second one in another direction")]
    NothingStraight,
    #[error("click inside of a view of the board")]
    NoView,
    #[error("click a part in an assembly view")]
    NoPart,
    #[error("there is no wire here")]
    NoWire,
    #[error("no track is crossed")]
    NoTrack,
    #[error("the model of this 3D body can't be read")]
    NoModel,
    #[error("no library has the footprint for {0}")]
    NoFootprint(String),
    #[error("objects can't be added or removed here, because {0} isn't understood")]
    PinStream(String),
    #[error("this name is too long for a library")]
    LongName,
    #[error("there is already a component called {0}")]
    NameTaken(String),
    #[error("this needs a name")]
    NoName,
    #[error("{0}: {1}")]
    RuleValue(String, &'static str),
    #[error("the layer stack can't be changed: {0}")]
    Stack(&'static str),
    #[error("there is something on the layer {0}, or a via ends there. Delete or move that first")]
    LayerInUse(String),
    #[error("this differential pair isn't possible: {0}")]
    Pair(&'static str),
    #[error("there is no room for bends here, or the net is long enough")]
    Tune,
    #[error("the pair can't be routed: {0}")]
    PairRoute(&'static str),
    #[error("select a polygon first")]
    NoPolygon,
    #[error("there is no internal plane here")]
    NoPlane,
    #[error("the board has no Clearance rule, so poured copper would touch other nets")]
    NoClearance,
    #[error("there is more than one rule called {0}")]
    RuleName(String),
    #[error("a panel can have 1 to {0} boards in each direction")]
    ArrayCount(i32),
    #[error("arrays of boards can't be mirrored or put on the other side yet")]
    ArrayFlip,
    #[error("there is another class called {0}")]
    ClassName(String),
    #[error("a library needs at least one component")]
    LastComponent,
    #[error("this kind of file can't be edited yet")]
    ReadOnly,
    #[error("a component needs its designator and comment, but they can be hidden")]
    Required,
    #[error(
        "this was saved by KiCad 5 or older. Open it in KiCad 6 or newer, save it, and import it again"
    )]
    OldKicad,
    #[error("there is no board (.kicad_pcb) or schematic (.kicad_sch) beside this KiCad project")]
    NothingFromKicad,
    #[error("the sheet {0} can't be read")]
    NoSheet(String),
    #[error("the sheets of this project contain each other")]
    SheetsInCircles,
    #[error("{0} is there already. Choose another name")]
    ThereAlready(String),
    #[error("nothing has been copied")]
    NothingCopied,
    #[error("sheet entries go on a sheet symbol")]
    NoSymbol,
    #[error("harness entries go on a harness connector")]
    NoConnector,
    #[error("this track is held in place, or there is no room for it")]
    Held,
    #[error("a board's shape needs tracks and arcs that meet end to end, all the way around")]
    Shape,
    #[error(
        "this board has several regions with their own layer stacks. Its shape can't be changed yet"
    )]
    Regions,
    #[error("the path has to begin and end on the border")]
    OffBorder,
    #[error("a tool of this width doesn't fit everywhere along the shape. Choose a smaller width")]
    Tool,
    #[error("this 3D body has no flat face that is level with the board")]
    Face,
    #[error("a board with components, or an array of boards, can't be mirrored")]
    Mirrored,
    #[error("the path crosses itself or the border. Only its ends can be on the border")]
    Crossing,
    #[error(
        "the wire would lose a connection here, or get one to another net. Drag it somewhere else"
    )]
    OtherNet,
    #[error(
        "the net label {0} would connect wires that only cross. Keep it away from the crossing, or place a junction there first"
    )]
    LabelOnCrossing(String),
    #[error("this drawing is damaged, or is of a kind that Altidumb doesn't know")]
    BadDrawing,
    #[error("a drawing needs at least one sheet")]
    LastSheet,
    #[error("there is nothing like that here")]
    Missing,
}

/// How to change the border of a board. Handles are corners first, and then the middles of sides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BorderChange {
    /// Moves a corner, or a side with those beside it keeping their directions.
    Reshape {
        handle: usize,
        to: [f64; 2],
    },
    /// Puts a corner into a side.
    Split {
        handle: usize,
        to: [f64; 2],
    },
    Remove {
        handle: usize,
    },
    /// Moves a corner and cuts it off, by an arc with a radius of `size`, or by a side that begins so far from it.
    Cut {
        handle: usize,
        to: [f64; 2],
        size: f64,
        round: bool,
    },
    /// Makes a side an arc that goes as far as a point.
    Bow {
        handle: usize,
        to: [f64; 2],
    },
    /// Puts a path that begins and ends on the border in place of a part of it.
    Replace {
        points: Vec<[f64; 2]>,
    },
    /// Moves, turns or mirrors all of it. What is on the board stays.
    Transform {
        motions: Vec<Motion>,
    },
}

/// A change to one page of a library. Objects are named by their numbers on the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Edit {
    /// Sets a field. With `record`, it is that record's; otherwise each object's own.
    Set {
        objects: Vec<u32>,
        record: Option<u32>,
        key: String,
        value: FieldValue,
    },
    /// Brings a board in line with its schematic. The footprints it needs are chosen beforehand.
    Synchronize {
        changes: Vec<crate::pcb::Change>,
    },
    /// Adds tracks along the way that is found for them, and a via if there is room for it.
    Route {
        request: crate::Request,
    },
    /// Moves a track sideways, while it stays connected.
    Drag {
        dragged: crate::Dragged,
    },
    /// Fills polygons with copper again: those that some objects belong to, or all.
    Repour {
        objects: Option<Vec<u32>>,
    },
    /// Gives parts on a sheet other designators, comments and footprints.
    UpdateParts {
        parts: Vec<crate::PartUpdate>,
    },
    /// Pastes onto a sheet as other kinds of object, or in rows and columns.
    SmartPaste {
        how: crate::SmartPaste,
        motions: Vec<crate::Motion>,
    },
    /// Makes a board's classes of objects what they are here. Those that aren't are removed.
    Classes {
        classes: Vec<crate::ObjectClass>,
    },
    /// Adds a room with an outline. If it is for components, they get a class of their own.
    Room {
        points: Vec<[f64; 2]>,
        objects: Vec<u32>,
    },
    /// Puts the first object in front of all others or behind them. With a second one, just in front
    /// of that or behind it.
    Restack {
        objects: Vec<u32>,
        front: bool,
    },
    /// Adds an array of other boards.
    BoardArray {
        array: crate::BoardArray,
    },
    /// Adds teardrops to pads, vias and tracks, in place of those that are there, or takes them away.
    Teardrops {
        options: crate::TeardropOptions,
    },
    /// Changes polygons to what a list of them says, which may have only some. What has to be
    /// poured again is.
    Polygons {
        polygons: Vec<crate::PolygonEntry>,
    },
    /// Connects an internal plane, or the part of it at a point, to a net or to none.
    PlaneNet {
        layer: i32,
        at: [f64; 2],
        net: Option<String>,
    },
    /// Puts a corner into the side of a polygon that a handle is on.
    SplitSide {
        object: u32,
        handle: usize,
        to: [f64; 2],
    },
    RemoveCorner {
        object: u32,
        handle: usize,
    },
    /// Changes the outline of a polygon in any way that a board's border can change.
    Outline {
        object: u32,
        change: BorderChange,
    },
    /// Sets which kinds of rule are checked.
    Checks {
        checks: crate::Checks,
    },
    /// Gives nets of a board a color, which its connection lines have, and says whether their copper
    /// has it as well.
    NetColors {
        nets: Vec<String>,
        /// `None` is the color that nets usually have.
        #[serde(default)]
        color: Option<crate::Rgb>,
        #[serde(default)]
        recolor: bool,
        #[serde(default)]
        shown: Option<bool>,
    },
    /// Makes the differential pairs of a board what they are here.
    Pairs {
        pairs: Vec<crate::Pair>,
    },
    /// Puts bends into a connection, so that it gets longer.
    Tune {
        request: crate::TuneRequest,
    },
    /// Routes both nets of a differential pair.
    RoutePair {
        request: crate::PairRequest,
    },
    /// Makes the layer stack of a board what it is here.
    LayerStack {
        layers: Vec<crate::StackLayer>,
    },
    /// Makes a board's design rules what they are here. Those that aren't are removed.
    Rules {
        rules: Vec<crate::DesignRule>,
    },
    /// Gives a board another shape: that of tracks and arcs that go around, that of a 3D body, or one with corners at
    /// some points.
    BoardShape {
        #[serde(default)]
        objects: Vec<u32>,
        #[serde(default)]
        points: Vec<[f64; 2]>,
    },
    /// Makes a hole in a board, with the shape that tracks and arcs have.
    BoardCutout {
        objects: Vec<u32>,
    },
    /// Moves the point that positions on a board are counted from, or puts it back to the corner.
    Origin {
        at: Option<[f64; 2]>,
    },
    /// Changes corners and sides of the board's border. Handles are as in [`Editor::border`].
    Border {
        change: BorderChange,
    },
    /// Adds tracks and arcs along the shape of a board.
    TraceShape {
        how: crate::OutlineTracks,
    },
    /// Moves or turns a board with everything on it. What is beside the board stays.
    MoveBoard {
        motions: Vec<Motion>,
    },
    /// Replaces something in the texts of a sheet that were chosen, by their records.
    ReplaceText {
        how: crate::Replacement,
        records: BTreeSet<u32>,
    },
    /// Adds the symbol of another sheet, with an entry for each of its ports.
    PlaceSheetSymbol {
        file: String,
        name: String,
        ports: Vec<crate::SheetPort>,
        motions: Vec<Motion>,
    },
    /// Adds the ports that a symbol of this sheet has entries for.
    AddPorts {
        ports: Vec<crate::SheetPort>,
    },
    /// Gives parts on a sheet other values of parameters, comments and footprints.
    PartValues {
        values: Vec<crate::PartValue>,
    },
    /// Adds the picture that was last chosen to a sheet, between two corners.
    PlacePicture {
        corners: [[f64; 2]; 2],
    },
    /// Gives parts on a sheet other designators.
    Annotate {
        /// Records of designators with their new texts.
        designators: Vec<(u32, String)>,
    },
    Transform {
        objects: Vec<u32>,
        motions: Vec<Motion>,
        /// Whether wires on a sheet stay attached.
        #[serde(default)]
        keep: bool,
        /// Whether it goes to the other side of the board. Mirroring is a motion of its own.
        #[serde(default)]
        side: bool,
    },
    /// Lines objects up or spreads them evenly. What belongs together moves together, and locked
    /// objects stay.
    Arrange {
        objects: Vec<u32>,
        how: Arrangement,
    },
    /// Moves one of an object's handles to a point.
    Reshape {
        object: u32,
        handle: usize,
        to: [f64; 2],
    },
    Delete {
        objects: Vec<u32>,
    },
    Place {
        item: NewItem,
    },
    /// Adds a wire just as it was drawn, also where it connects nothing new: *Optimize Wires & Buses* is off.
    PlaceAsDrawn {
        item: NewItem,
    },
    /// Adds what was last copied, after moving or turning it.
    Paste {
        motions: Vec<Motion>,
        #[serde(default)]
        reset_designators: bool,
    },
    /// The same on a board, with a choice of what the copies have in common with the originals.
    PasteSpecial {
        motions: Vec<Motion>,
        how: crate::PasteOptions,
    },
    /// Adds what was last copied several times, each with motions of its own.
    PasteArray {
        each: Vec<Vec<Motion>>,
        how: crate::PasteOptions,
        /// How far the numbers of pads go up from one copy to the next, in a footprint.
        step: i32,
    },
    /// Takes the side of a wire, bus or harness away that is nearest to a point.
    BreakWire {
        object: u32,
        at: [f64; 2],
    },
    /// Adds a page to a drawing, after this one, or takes this one away.
    AddSheet,
    RemoveSheet,
    /// Brings a drawing up to date with its board.
    ImportBoard,
    /// Adds a linear dimension to a board.
    PlaceDimension {
        dimension: crate::NewDimension,
    },
    /// Cuts a track in two, and moves the ends that were cut to a point.
    BreakTrack {
        object: u32,
        to: [f64; 2],
    },
    /// Cuts tracks in two where a line crosses them: on one layer, or on all.
    Slice {
        from: [f64; 2],
        to: [f64; 2],
        layer: Option<i32>,
    },
    /// Adds the footprint last chosen from a library to a board, as a component.
    PlaceComponent {
        designator: String,
        comment: String,
        motions: Vec<Motion>,
        #[serde(default)]
        side: bool,
    },
    /// Adds a 3D body with the STEP model that was last chosen, whose origin is at the origin.
    PlaceModel {
        stance: crate::Stance,
        motions: Vec<Motion>,
    },
    AddParameter {
        name: String,
        value: String,
        /// The part on a sheet to add it to.
        #[serde(default)]
        object: Option<u32>,
    },
    /// Adds a component with everything that some edits make in an empty one, as wizards do.
    AddDesigned {
        name: String,
        edits: Vec<Edit>,
    },
    /// Makes the pins of a symbol what a table of them says. Those that aren't in it are removed.
    Pins {
        pins: Vec<crate::PinEntry>,
    },
    AddFootprint {
        name: String,
    },
    /// Adds the part last chosen from a library, after moving or turning it.
    PlacePart {
        part: i32,
        motions: Vec<Motion>,
        #[serde(default)]
        fields: Vec<(String, FieldValue)>,
    },
    /// Removes a parameter or footprint link by its record.
    RemoveRecord {
        record: u32,
    },
    AddPart,
    RemovePart,
    AddComponent {
        name: String,
    },
    RemoveComponent,
    Rename {
        name: String,
    },
    /// Adds the component that was last copied, with another name if its own is taken.
    PasteComponent,
    /// Copies this page's component.
    DuplicateComponent {
        name: String,
    },
}

impl Edit {
    /// What the Undo menu calls it.
    fn label(&self) -> &'static str {
        match self {
            Self::Set { .. } => "Change Properties",
            Self::Annotate { .. } => "Annotate",
            Self::AddSheet => "Add New Sheet",
            Self::RemoveSheet => "Remove Sheet",
            Self::ImportBoard => "Import Changes",
            Self::Route { .. } => "Interactive Routing",
            Self::Repour { .. } => "Repour Polygons",
            Self::Teardrops { .. } => "Teardrops",
            Self::Classes { .. } => "Object Classes",
            Self::Room { .. } => "Place Room",
            Self::Restack { front: true, .. } => "Bring To Front",
            Self::Restack { .. } => "Send To Back",
            Self::BoardArray { .. } => "Place Embedded Board Array",
            Self::SmartPaste { .. } => "Smart Paste",
            Self::UpdateParts { .. } => "Update From PCB",
            Self::Polygons { .. } => "Polygon Pour Manager",
            Self::PlaneNet { .. } => "Split Plane",
            Self::AddDesigned { .. } => "Component Wizard",
            Self::Origin { .. } => "Set Origin",
            Self::ReplaceText { .. } => "Replace Text",
            Self::PlaceSheetSymbol { .. } => "Place Sheet Symbol",
            Self::AddPorts { .. } => "Add Ports",
            Self::PartValues { .. } => "Change Parameters",
            Self::PlacePicture { .. } => "Place Graphic",
            Self::PlaceModel { .. } => "Place 3D Body",
            Self::Pins { .. } => "Change Pins",
            Self::NetColors { .. } => "Change Net Color",
            Self::SplitSide { .. } | Self::RemoveCorner { .. } | Self::Outline { .. } => "Reshape",
            Self::Drag { .. } => "Drag Track",
            Self::Pairs { .. } => "Differential Pairs",
            Self::Tune { .. } => "Interactive Length Tuning",
            Self::RoutePair { .. } => "Interactive Differential Pair Routing",
            Self::LayerStack { .. } => "Layer Stack",
            Self::Checks { .. } => "Rules To Check",
            Self::Rules { .. } => "Change Rules",
            Self::BoardShape { .. } | Self::Border { .. } => "Board Shape",
            Self::BoardCutout { .. } => "Board Cutout",
            Self::MoveBoard { .. } => "Move Board",
            Self::TraceShape { .. } => "Create Primitives from Board Shape",
            Self::Synchronize { .. } => "Update PCB",
            Self::Transform { .. } => "Move",
            Self::Arrange { .. } => "Align",
            Self::Reshape { .. } => "Reshape",
            Self::Delete { .. } => "Delete",
            Self::Place { .. } | Self::PlaceAsDrawn { .. } => "Place",
            Self::Paste { .. } | Self::PasteSpecial { .. } => "Paste",
            Self::PasteArray { .. } => "Paste Array",
            Self::BreakWire { .. } => "Break Wire",
            Self::PlaceDimension { .. } => "Place Dimension",
            Self::BreakTrack { .. } => "Break Track",
            Self::Slice { .. } => "Slice Tracks",
            Self::PlaceComponent { .. } => "Place Component",
            Self::PlacePart { .. } => "Place Part",
            Self::AddParameter { .. } => "Add Parameter",
            Self::AddFootprint { .. } => "Add Footprint",
            Self::RemoveRecord { .. } => "Remove",
            Self::AddPart => "Add Part",
            Self::RemovePart => "Remove Part",
            Self::AddComponent { .. } => "Add Component",
            Self::RemoveComponent => "Remove Component",
            Self::Rename { .. } => "Rename Component",
            Self::DuplicateComponent { .. } => "Copy Component",
            Self::PasteComponent => "Paste Component",
        }
    }
}

/// Where to look after a change.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Outcome {
    pub page: usize,
    /// Objects to select, numbered as they are now.
    pub objects: Vec<u32>,
}

/// What a change would add or alter.
pub struct Preview {
    pub scene: scene::Scene,
    /// Its properties, if it is one object or several of one kind.
    pub sections: Vec<crate::Section>,
    /// Objects that are replaced by what is shown.
    pub hidden: Vec<u32>,
}

/// Streams before and after a change. `None` means there was no such stream.
type Changes = BTreeMap<String, (Option<Vec<u8>>, Option<Vec<u8>>)>;

struct Step {
    label: &'static str,
    changes: Changes,
    /// The page that was changed, by the name of its component and its part.
    before: (String, i32),
    after: (String, i32),
}

/// Collects the changes of one step, so that a step that fails can be taken back.
pub(crate) struct Transaction<'a> {
    pub package: &'a mut Package,
    changes: Changes,
}

impl<'a> Transaction<'a> {
    pub fn new(package: &'a mut Package) -> Self {
        Self {
            package,
            changes: Changes::new(),
        }
    }

    pub fn put(&mut self, path: &str, data: Option<Vec<u8>>) {
        let before = self.package.put(path, data.clone());
        // A stream changed twice was before what it was before the first change.
        let entry = self
            .changes
            .entry(path.to_owned())
            .or_insert((before, None));
        entry.1 = data;
    }

    pub fn stream(&self, path: &str) -> Option<&[u8]> {
        self.package.contents().streams.get(path).map(Vec::as_slice)
    }
}

/// An open library that can be changed.
pub struct Editor {
    path: PathBuf,
    package: Package,
    library: Box<dyn Editable>,
    done: Vec<Step>,
    undone: Vec<Step>,
    /// Whether it has never been saved, so that `path` is only a name.
    is_new: bool,
    /// How many steps were done when the file was last saved. `None` if that state can't be
    /// reached any more.
    saved: Option<usize>,
    /// The project whose parameters it shows, if it was told one. Several can list the same file.
    project: Option<PathBuf>,
}

/// What was copied: objects of a symbol or a footprint, or a whole component.
#[derive(Debug, Clone, Default)]
pub struct Clipboard {
    pub(crate) items: Vec<crate::symbol::Item>,
    pub(crate) shapes: Vec<crate::footprint::Object>,
    pub(crate) groups: Vec<crate::sheet::Group>,
    /// Objects of a board, and whole components.
    pub(crate) things: Vec<crate::pcb::CopiedThing>,
    pub(crate) components: Vec<crate::pcb::CopiedComponent>,
    /// Footprints for the changes of a board that need one.
    pub(crate) footprints: Vec<Option<crate::pcb::LibraryFootprint>>,
    /// The library part to place, which is chosen and not copied.
    pub(crate) part: Option<crate::sheet::LibraryPart>,
    /// The footprint to place, in the same way.
    pub(crate) footprint: Option<crate::pcb::LibraryFootprint>,
    /// The STEP model to place, in the same way.
    pub(crate) model: Option<crate::StepModel>,
    pub(crate) picture: Option<crate::Picture>,
    /// Objects of a drawing, as its file has them.
    pub(crate) drawn: crate::draftsman::CopiedDrawing,
    /// What a board says now, for bringing a drawing up to date.
    pub(crate) facts: Option<Arc<crate::draftsman::Facts>>,
    /// A whole component: the kind of library it is from, its name and its streams.
    pub(crate) component: Option<(Kind, String, BTreeMap<String, Vec<u8>>)>,
    /// What that component needs from its file.
    pub(crate) carried: crate::library::Carried,
    /// Outlines and settings of polygons.
    pub(crate) polygons: Vec<crate::pcb::CopiedPolygon>,
    /// Whether polygons are poured again when copper near them changes. This is up to the user, and isn't
    /// copied.
    pub(crate) repours: bool,
}

impl Clipboard {
    /// The same, but polygons are poured again after a change near them.
    pub fn repouring(self, repours: bool) -> Self {
        Self { repours, ..self }
    }

    /// What was copied from a sheet, for Smart Paste.
    pub fn contents(&self) -> Vec<crate::Copied> {
        crate::sheet::smart::describe_all(&self.groups)
    }

    /// The footprints for changes of a board, in the order of those that need one.
    pub fn with_footprints(footprints: Vec<Option<crate::pcb::LibraryFootprint>>) -> Self {
        Self {
            footprints,
            ..Self::default()
        }
    }

    /// The same, with the library part and footprint of another.
    pub fn with_part_of(mut self, other: &Self) -> Self {
        self.part.clone_from(&other.part);
        self.footprint.clone_from(&other.footprint);
        self.model.clone_from(&other.model);
        self.picture.clone_from(&other.picture);
        self
    }

    /// The same, with a picture to place.
    pub fn with_picture(mut self, picture: crate::Picture) -> Self {
        self.picture = Some(picture);
        self
    }

    /// The same, with what a board says now, for a drawing of it.
    pub fn with_facts(mut self, facts: crate::DrawingFacts) -> Self {
        self.facts = Some(Arc::new(facts));
        self
    }

    /// The same, with a STEP model to place.
    pub fn with_model(mut self, model: crate::StepModel) -> Self {
        self.model = Some(model);
        self
    }

    /// The same, with a footprint to place.
    pub fn with_footprint(mut self, footprint: crate::pcb::LibraryFootprint) -> Self {
        self.footprint = Some(footprint);
        self
    }
}

fn read(kind: Kind, path: &Path, package: &Package) -> Result<Box<dyn Editable>> {
    Ok(match kind {
        Kind::SymbolLibrary => Box::new(Library::<Symbols>::read(package)?),
        Kind::FootprintLibrary => Box::new(Library::<Footprints>::read(package)?),
        Kind::Schematic => Box::new(SheetFile::read(path, package)?),
        Kind::Board => Box::new(BoardFile::read(path, package)?),
        Kind::Drawing => Box::new(crate::draftsman::DrawingFile::read(path, package)?),
        Kind::IntegratedLibrary => return Err(Fault::ReadOnly.into()),
    })
}

impl Editor {
    /// Opens a file for editing. `None` for kinds that can't be edited yet.
    pub fn open(path: &Path, bytes: Vec<u8>) -> Result<Option<Self>> {
        let kind = Kind::of(path);
        let Some(kind) = kind.filter(|k| *k != Kind::IntegratedLibrary) else {
            return Ok(None);
        };
        let package = Package::open(bytes)?;
        let library = read(kind, path, &package)?;
        let (done, undone) = (Vec::new(), Vec::new());
        Ok(Some(Self {
            path: path.to_owned(),
            package,
            library,
            done,
            undone,
            is_new: false,
            saved: Some(0),
            project: None,
        }))
    }

    /// Starts an empty sheet or board, or a library with one empty component.
    pub fn create(path: &Path) -> Result<Self> {
        let bytes = match Kind::of(path) {
            Some(Kind::SymbolLibrary) => Symbols::new_library()?,
            Some(Kind::FootprintLibrary) => Footprints::new_library()?,
            Some(Kind::Schematic) => crate::sheet::new_sheet()?,
            Some(Kind::Board) => crate::board_file::new_board(),
            Some(Kind::Drawing) => crate::draftsman::new_document(),
            _ => return Err(Fault::ReadOnly.into()),
        };
        let mut editor = Self::open(path, bytes)?.ok_or(Fault::ReadOnly)?;
        (editor.is_new, editor.saved) = (true, None);
        Ok(editor)
    }

    /// Starts a drawing of a board.
    pub fn create_drawing(
        path: &Path,
        start: crate::DrawingStart,
        facts: crate::DrawingFacts,
    ) -> Result<Self> {
        let mut editor = Self::create(path)?;
        let clipboard = Clipboard::default().with_facts(facts);
        editor.apply(0, &Edit::ImportBoard, &clipboard)?;
        if let Some(facts) = &clipboard.facts {
            crate::draftsman::fill(&mut editor, start, facts)?;
        }
        (editor.done, editor.undone) = (Vec::new(), Vec::new());
        editor.saved = None;
        Ok(editor)
    }

    /// What drawings of this board have to know about it, with its project if it has one. `None` if it is no board.
    /// `sides` are those of its isometric views: see [`Self::sides_drawn`].
    pub fn drawing_facts(
        &self,
        netlist: Option<&crate::Netlist>,
        variant: Option<&crate::Variant>,
        sides: &[String],
    ) -> Option<crate::DrawingFacts> {
        let stack = self.stack().unwrap_or_default();
        crate::draftsman::facts_of(self.pages().first()?, &stack, netlist, variant, sides)
    }

    /// The sides from which isometric views in this drawing show the board.
    pub fn sides_drawn(&self) -> Vec<String> {
        crate::draftsman::sides_of(&self.package)
    }

    pub(crate) fn package(&self) -> &Package {
        &self.package
    }

    /// The parts of a sheet or a board as components of a library, in the order of the file.
    pub fn library_parts(&self) -> Result<Vec<Clipboard>> {
        Ok(self.library.library_parts(&self.package)?)
    }

    /// A new library with the first of `parts` that has each name.
    pub fn library_of(path: &Path, parts: &[Clipboard]) -> Result<Self> {
        let mut editor = Self::create(path)?;
        let mut names = BTreeSet::new();
        for part in parts {
            let name = part.component.as_ref().map(|(_, name, _)| name.trim());
            let name = name.filter(|n| !n.is_empty());
            if name.is_some_and(|n| names.insert(n.to_uppercase())) {
                editor.apply(0, &Edit::PasteComponent, part)?;
            }
        }
        if names.is_empty() {
            return Err(Fault::NothingCopied.into());
        }
        // A new library has an empty component, because there has to be one.
        editor.apply(0, &Edit::RemoveComponent, &Clipboard::default())?;
        (editor.done, editor.undone) = (Vec::new(), Vec::new());
        editor.saved = None;
        Ok(editor)
    }

    /// Lists how a board differs from what its schematic wants.
    pub fn compare_with(&self, wanted: &[crate::pcb::Wanted]) -> Result<Vec<crate::pcb::Change>> {
        if self.library.kind() != Kind::Board {
            return Err(Fault::ReadOnly.into());
        }
        Ok(crate::pcb::Board::new(&self.package).compare(wanted)?)
    }

    /// Why each of some changes to a board can't be made, if so. `footprints` are for those that need one, in their order.
    pub fn problems_of(
        &self,
        changes: &[crate::pcb::Change],
        footprints: &[Option<crate::pcb::LibraryFootprint>],
    ) -> Result<Vec<Option<String>>> {
        Ok(crate::pcb::Board::new(&self.package).problems(changes, footprints)?)
    }

    /// Lists the nets that have another color on a project's sheets, which [`Project`](crate::Project)
    /// has.
    pub fn compare_colors(
        &self,
        wanted: &[crate::pcb::Wanted],
        colors: &[(String, crate::Rgb)],
    ) -> Result<Vec<crate::pcb::Change>> {
        Ok(crate::pcb::Board::new(&self.package).compare_colors(wanted, colors)?)
    }

    pub fn is_new(&self) -> bool {
        self.is_new
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn pages(&self) -> Vec<Arc<Page>> {
        self.library.pages()
    }

    /// The file as the viewer shows it.
    pub fn document(&self) -> Document {
        Document::from_pages(&self.path, self.library.kind(), self.pages())
    }

    /// The file as it is with a variant, or without one, for output. Only texts with the name of the variant differ.
    pub fn document_of(&self, variant: Option<&str>) -> Result<Document> {
        let pages = self.library.varied(&self.package, variant)?;
        let pages = pages.unwrap_or_else(|| self.pages());
        Ok(Document::from_pages(&self.path, self.library.kind(), pages))
    }

    /// Whether the designator and comment of symbols are drawn.
    pub fn shown(&self) -> crate::Shown {
        self.library.shown()
    }

    pub fn show(&mut self, shown: crate::Shown) -> Result<()> {
        self.library.show(&self.package, shown)
    }

    /// Updates project and file context used to resolve special strings, without altering the file
    /// or its undo history. Saving keeps to the same project.
    pub fn set_context(&mut self, context: crate::special::Context) -> Result<()> {
        self.project.clone_from(&context.project_path);
        self.library.set_context(&self.package, context)
    }

    /// Draws sheets and symbols differently, without altering the file or its undo history.
    pub fn set_display(&mut self, display: crate::SheetDisplay) -> Result<()> {
        self.library.set_display(&self.package, display)
    }

    pub fn is_modified(&self) -> bool {
        self.saved != Some(self.done.len())
    }

    /// Names of the steps that undo and redo would take.
    pub fn next_steps(&self) -> (Option<&'static str>, Option<&'static str>) {
        (
            self.done.last().map(|s| s.label),
            self.undone.last().map(|s| s.label),
        )
    }

    pub fn copy(&self, page: usize, objects: &[u32]) -> std::result::Result<Clipboard, Fault> {
        self.library.copy(&self.package, page, objects)
    }

    /// Takes a symbol from this library, for placing it on a sheet.
    pub fn library_part(&self, page: usize) -> std::result::Result<Clipboard, Fault> {
        let library = self.path.file_name().unwrap_or_default().to_string_lossy();
        let part = symbol_library::part(
            &self.package,
            &self.library.copy_component(&self.package, page)?,
            &library,
        )?;
        Ok(Clipboard {
            part: Some(part),
            ..Clipboard::default()
        })
    }

    /// Lists the components of this library as they are now, for finding one.
    pub fn components(&self) -> Vec<crate::ListedComponent> {
        let footprints = self.library.kind() == Kind::FootprintLibrary;
        crate::find::components(&self.package, &self.path, footprints).unwrap_or_default()
    }

    /// The same as `library_part` for an integrated library, which can't be edited. `page` counts as in its document.
    pub fn integrated_part(path: &Path, mut page: usize) -> Result<Clipboard> {
        let sources = altium::IntegratedLibrary::schematic_sources(std::fs::read(path)?)?;
        for source in sources {
            // Under the integrated library's name, which is what sheets refer to.
            let package = Package::open(source)?;
            let library = Library::<Symbols>::read(&package)?;
            let pages = library.pages().len();
            if page < pages {
                let copied = library.copy_component(&package, page)?;
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let part = symbol_library::part(&package, &copied, &name)?;
                return Ok(Clipboard {
                    part: Some(part),
                    ..Clipboard::default()
                });
            }
            page -= pages;
        }
        Err(Fault::Missing.into())
    }

    pub fn copy_component(&self, page: usize) -> std::result::Result<Clipboard, Fault> {
        self.library.copy_component(&self.package, page)
    }

    /// The points an object can be reshaped by, in mils.
    pub fn handles(&self, page: usize, object: u32) -> Vec<[f64; 2]> {
        self.library.handles(&self.package, page, object)
    }

    /// Other objects that change shape when some are dragged with their wires.
    pub fn followers(&self, objects: &[u32]) -> Vec<u32> {
        self.library.followers(&self.package, objects)
    }

    /// Texts, pins and pictures of schematics have directions, not angles.
    fn check_angles(&self, edit: &Edit) -> std::result::Result<(), Fault> {
        let (Edit::Transform { motions, .. }
        | Edit::Paste { motions, .. }
        | Edit::PlacePart { motions, .. }
        | Edit::SmartPaste { motions, .. }) = edit
        else {
            return Ok(());
        };
        let is_board = matches!(self.library.kind(), Kind::Board | Kind::FootprintLibrary);
        let is_free = |m: &Motion| matches!(m, Motion::Rotate { .. });
        match is_board || !motions.iter().any(is_free) {
            true => Ok(()),
            false => Err(Fault::Angle),
        }
    }

    /// Shows what a change would do.
    pub fn preview(&self, page: usize, edit: &Edit, clipboard: &Clipboard) -> Result<Preview> {
        self.check_angles(edit)?;
        self.library.preview(&self.package, page, edit, clipboard)
    }

    /// The design rules of a board.
    pub fn rules(&self) -> Result<Vec<crate::DesignRule>> {
        Ok(self.library.rules(&self.package)?)
    }

    /// The layer stack of a board.
    pub fn stack(&self) -> Result<Vec<crate::StackLayer>> {
        Ok(self.library.stack(&self.package)?)
    }

    /// The texts of a sheet that Replace Text would change.
    pub fn replaceable(&self, how: &crate::Replacement) -> Result<Vec<crate::Replaced>> {
        Ok(self.library.replaceable(&self.package, how)?)
    }

    /// The parts of a sheet with their parameters and footprints.
    pub fn part_rows(&self) -> Result<Vec<crate::PartRow>> {
        Ok(self.library.part_rows(&self.package)?)
    }

    /// The ports of a sheet, each name once.
    pub fn sheet_ports(&self) -> Result<Vec<crate::SheetPort>> {
        Ok(self.library.sheet_ports(&self.package)?)
    }

    /// The sheet symbol that an object is, or belongs to.
    pub fn sheet_symbol(&self, object: u32) -> Result<crate::SheetSymbol> {
        Ok(self.library.sheet_symbol(&self.package, object)?)
    }

    /// What a Component Rule Check finds in a library, with the page of each component.
    pub fn problems(&self) -> Vec<(usize, String)> {
        self.library.problems(&self.package)
    }

    /// How many parts the component of a page in a library has.
    pub fn parts(&self, page: usize) -> usize {
        let storage = |page: usize| self.library.place(page).map(|(storage, _)| storage);
        let own = storage(page);
        let all = 0..self.library.pages().len();
        all.filter(|&p| own.is_some() && storage(p) == own).count()
    }

    /// The pins of a symbol in a library.
    pub fn pins(&self, page: usize) -> Result<Vec<crate::PinEntry>> {
        Ok(self.library.pins(&self.package, page)?)
    }

    /// The border of a board as handles: its corners, and then the middle of each side.
    pub fn border(&self) -> Result<Vec<[f64; 2]>> {
        Ok(self.library.border(&self.package, None)?.handles())
    }

    /// The regions of a board with their layer stacks, and the lines along which flexible ones are bent.
    pub fn regions(&self) -> Result<Vec<crate::BoardRegion>> {
        Ok(self.library.regions(&self.package)?)
    }

    /// Points around the border of a board, as it would be after a change.
    pub fn border_after(&self, change: &BorderChange) -> Result<Vec<[f64; 2]>> {
        Ok(self.library.border(&self.package, Some(change))?.points())
    }

    /// The classes of objects of a board.
    pub fn classes(&self) -> Result<Vec<crate::ObjectClass>> {
        Ok(self.library.classes(&self.package)?)
    }

    /// What the board says about teardrops, for the dialog.
    pub fn teardrop_options(&self) -> Result<crate::TeardropOptions> {
        Ok(self.library.teardrop_options(&self.package)?)
    }

    /// Makes a change, or changes nothing at all if it can't be made.
    pub fn apply(&mut self, page: usize, edit: &Edit, clipboard: &Clipboard) -> Result<Outcome> {
        self.check_angles(edit)?;
        let before = self.library.place(page).ok_or(Fault::Missing)?;
        let mut transaction = Transaction::new(&mut self.package);
        let result = self.library.apply(&mut transaction, page, edit, clipboard);
        let mut changes = transaction.changes;
        changes.retain(|_, (before, after)| before != after);
        let result = result.map_err(Error::from).and_then(|(place, records)| {
            let touched: Vec<_> = changes.keys().cloned().collect();
            self.library.refresh(&self.package, &touched)?;
            Ok((place, records))
        });
        match result {
            Ok((after, records)) => {
                let outcome = self.library.outcome(&after, &records);
                if !changes.is_empty() {
                    if self.saved.is_some_and(|s| s > self.done.len()) {
                        self.saved = None;
                    }
                    self.undone.clear();
                    self.done.push(Step {
                        label: edit.label(),
                        changes,
                        before,
                        after,
                    });
                }
                Ok(outcome)
            }
            Err(error) => {
                let touched: Vec<_> = changes.keys().cloned().collect();
                for (path, (before, _)) in changes {
                    self.package.put(&path, before);
                }
                self.library.refresh(&self.package, &touched)?;
                Err(error)
            }
        }
    }

    /// Takes back the last change. `None` if there is none.
    pub fn undo(&mut self) -> Result<Option<Outcome>> {
        let Some(step) = self.done.pop() else {
            return Ok(None);
        };
        for (path, (before, _)) in &step.changes {
            self.package.put(path, before.clone());
        }
        let outcome = self.after_step(&step.changes, &step.before)?;
        self.undone.push(step);
        Ok(Some(outcome))
    }

    pub fn redo(&mut self) -> Result<Option<Outcome>> {
        let Some(step) = self.undone.pop() else {
            return Ok(None);
        };
        for (path, (_, after)) in &step.changes {
            self.package.put(path, after.clone());
        }
        let outcome = self.after_step(&step.changes, &step.after)?;
        self.done.push(step);
        Ok(Some(outcome))
    }

    fn after_step(&mut self, changes: &Changes, place: &(String, i32)) -> Result<Outcome> {
        let touched: Vec<_> = changes.keys().cloned().collect();
        self.library.refresh(&self.package, &touched)?;
        Ok(self.library.outcome(place, &[]))
    }

    /// Whether the files have the same contents, whatever can be seen of them.
    pub(crate) fn has_same_contents(&self, other: &Self) -> bool {
        self.package.contents().streams == other.package.contents().streams
    }

    /// The file as it would be saved, checked by reading it back.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.package.save()?)
    }

    /// Saves the file, to a new place if one is given.
    pub fn save(&mut self, to: Option<&Path>) -> Result<()> {
        if self.is_new && to.is_none() {
            return Err(Fault::NoName.into());
        }
        let bytes = self.to_bytes()?;
        let path = to.unwrap_or(&self.path).to_owned();
        // Reading the result the way the viewer does must work, or nothing is replaced.
        let check = Package::open(bytes.clone())?;
        read(self.library.kind(), &path, &check)?;
        crate::save::replace(&path, &bytes)?;
        self.package = check;
        self.path = path;
        self.is_new = false;
        self.saved = Some(self.done.len());
        let project = self.project.as_deref();
        let context = crate::special::Context::in_project(&self.path, project);
        self.library.set_context(&self.package, context)
    }
}
