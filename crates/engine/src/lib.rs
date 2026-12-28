//! Projects, documents and what can be done with them, without a user interface.

mod align;
mod annotate;
mod board;
mod board_file;
mod bom;
mod check;
mod compile;
pub mod copper;
mod cross_probe;
mod document;
mod edit;
mod footprint;
mod footprint_library;
mod handles;
mod layers;
mod library;
mod nets;
mod pcb;
mod project;
mod properties;
mod save;
mod schematic;
mod sheet;
mod sheet_file;
mod stroke_font;
mod symbol;
mod symbol_library;

pub use align::{Along, Arrangement};
pub use annotate::{Annotation, annotate};
pub use board::{
    Conflicts, Dragged, NetLength, Output, OutputFile, PairEnd, PairRequest, PairRoute, PlanePart,
    Pushed, Request, Route, Sizes, TuneRequest, Tuned, ViaSize,
};
pub use bom::{BomLine, bill_of_materials};
pub use check::{Mark, Violation, check};
pub use compile::{Netlist, PartInstance, PinInstance, ProjectNet, SheetInstance, compile};
pub use cross_probe::counterpart;
pub use document::{
    Condition, Document, Group, Kind, LayerGroup, LayerInfo, Net, Object, OutputKind, Page,
    RuleSet, Zone,
};
pub use edit::{Clipboard, Edit, Editor, Fault, Outcome, Preview};
pub use pcb::{
    Change, Checks, DesignRule, FootprintLibraries, LayerKind, Pair, PolygonEntry, RuleField,
    RuleKind, StackLayer, Target, Wanted, rule_kinds, wanted,
};
pub use project::{Level, Matrix, Options, Project, ProjectDocument, Scope};
pub use properties::{Field, Row, Section, Value};
pub use schematic::Sheet;
pub use symbol::{ItemKind, Motion, NewItem};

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
}

pub type Result<T> = std::result::Result<T, Error>;
