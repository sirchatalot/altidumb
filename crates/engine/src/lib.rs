//! Projects, documents and what can be done with them, without a user interface.

mod align;
mod annotate;
mod back;
mod board;
mod board_file;
mod bom;
mod check;
mod compile;
mod connected;
pub mod copper;
mod cross_probe;
mod document;
mod edit;
mod footprint;
mod footprint_library;
mod handles;
mod layers;
mod library;
mod net_color;
mod nets;
mod pcb;
mod print;
mod privacy;
mod project;
mod project_files;
mod project_options;
mod properties;
mod save;
mod schematic;
mod sheet;
mod sheet_file;
pub mod step;
mod stroke_font;
mod swap;
mod symbol;
mod symbol_library;
mod variants;
pub mod wizard;

pub use align::{Along, Arrangement};
pub use annotate::{Annotation, annotate};
pub use back::{BackChange, BackKind, PartUpdate, back_changes};
pub use board::{
    Body, Conflicts, Corners, Dragged, Fact, Failed, Flat, Hole, NetLength, Output, OutputFile,
    PairEnd, PairRequest, PairRoute, PlanePart, Pushed, Request, Route, Size, Sizes, Solid,
    StepOptions, TeardropOptions, Teardrops, TuneRequest, Tuned, ViaSize, export_step,
};
pub use bom::{BomLine, ListedPart, bill_of_materials, parts_of};
pub use check::{Mark, Violation, check};
pub use compile::{Netlist, PartInstance, PinInstance, ProjectNet, SheetInstance, compile};
pub use connected::Reach;
pub use cross_probe::counterpart;
pub use document::{
    Condition, Document, Group, Kind, LayerGroup, LayerInfo, Listed, Listing, Net, Object,
    OutputKind, Page, RuleSet, Zone,
};
pub use edit::{BorderChange, Clipboard, Edit, Editor, Fault, Outcome, Preview};
pub use footprint::{Stance, StepModel};
pub use net_color::{Colored, NetColor, Rgb};
pub use pcb::{
    BoardArray, Change, Checks, DesignRule, FootprintLibraries, LayerKind, NewDimension,
    ObjectClass, Pair, PasteOptions, PolygonEntry, RuleField, RuleKind, StackLayer, Target, Wanted,
    relative_name, rule_kinds, wanted,
};
pub use print::{PdfColors, PdfOptions, Printed, print};
pub use privacy::{Finding, Personal, Privacy, inspect};
pub use project::{Level, Matrix, Options, Project, ProjectDocument, Scope};
pub use project_options::{CheckLevel, ProjectSettings};
pub use properties::{Field, Row, Section, Value};
pub use schematic::{Sheet, Shown};
pub use sheet::smart::{
    Copied, Increment, PasteArray, PasteAs, PortWidth, SignalNames, SmartPaste, SortOrder,
};
pub use sheet::{
    Identifiers, PartRow, PartValue, Picture, Replaced, Replacement, SheetPort, SheetSymbol,
};
pub use symbol::{ItemKind, Motion, NewItem, PinEntry};
pub use variants::{Fitting, Variant, Variation, VariedParameter, left_out};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Altium(#[from] altium::Error),
    #[error("{0}")]
    File(#[from] altium_io::Error),
    #[error("{0}")]
    Fault(#[from] Fault),
    #[error("Altidumb can't open this kind of file")]
    UnknownKind,
    #[error("this project file has no [Design] section")]
    NotAProject,
    #[error("a project file can't have this option")]
    Setting,
}

pub type Result<T> = std::result::Result<T, Error>;
