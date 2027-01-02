//! Projects, documents and what can be done with them, without a user interface.

mod above;
mod align;
mod annotate;
mod back;
mod board;
mod board_file;
mod bom;
mod check;
mod compare;
mod compile;
mod connected;
pub mod copper;
mod cross_probe;
mod document;
mod draftsman;
mod edit;
mod find;
mod footprint;
mod footprint_library;
mod handles;
pub mod kicad;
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
pub mod special;
pub mod step;
mod stroke_font;
mod swap;
mod symbol;
mod symbol_library;
mod variants;
pub mod wizard;

/// The version that files for manufacturers say they were made with. It is that of the program.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use align::{Along, Arrangement};
pub use altium::encoding::set_prefer_korean;
pub use annotate::{Annotation, annotate};
pub use back::{BackChange, BackKind, PartUpdate, back_changes};
pub use board::{
    Advice, Body, Conflicts, Corners, Dragged, Fact, Failed, Flat, FontSource, Hole, NetLength,
    Output, OutputFile, PairEnd, PairRequest, PairRoute, PlanePart, Pushed, Readiness, Request,
    Route, Size, Sizes, Solid, StepOptions, TeardropOptions, Teardrops, TuneRequest, Tuned,
    UsedFont, Verdict, ViaSize, export_step,
};
pub use bom::{BomLine, ListedPart, bill_of_materials, parts_of};
pub use check::{Mark, Violation, check};
pub use compare::{Change as Changed, Compared, Detail, Difference, compare};
pub use compile::{
    Channel, Netlist, PartInstance, PinInstance, ProjectNet, SheetInstance, compile,
};
pub use connected::Reach;
pub use cross_probe::counterpart;
pub use document::{
    Condition, Document, Group, Kind, LayerGroup, LayerInfo, Listed, Listing, Net, Object,
    ObjectTable, OutputKind, Page, RuleSet, TableObject, Zone,
};
pub use draftsman::{Facts as DrawingFacts, Start as DrawingStart};
pub use edit::{BorderChange, Clipboard, Edit, Editor, Fault, Outcome, Preview};
pub use find::{ListedComponent, libraries_in, list_components};
pub use footprint::{Stance, StepModel};
pub use net_color::{Colored, NetColor, Rgb};
pub use pcb::{
    BendingLine, BoardArray, BoardRegion, Change, Checks, DesignRule, FootprintLibraries,
    LayerKind, LibraryFootprint, NewDimension, ObjectClass, OutlineTracks, Pair, PasteOptions,
    PolygonEntry, RuleField, RuleKind, StackLayer, Target, Wanted, duplicate_designators,
    incomplete, obstacle, relative_name, rule_kinds, wanted,
};
pub use print::{PaperChoice, PdfColors, PdfOptions, Printed, print};
pub use privacy::{Finding, Personal, Privacy, clean, inspect};
pub use project::{Level, Matrix, Options, Project, ProjectDocument, Scope};
pub use project_options::{CheckLevel, ProjectSettings};
pub use properties::{Field, Row, Section, Value};
pub use save::{replace as replace_file, replace_output};
pub use schematic::{Sheet, SheetDisplay, Shown};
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

/// Finds the fonts of the system, which otherwise happens when the first text is drawn.
pub fn load_fonts() {
    let _ = altium::render::text::font_system();
}

/// Frees something large without waiting for that, such as a page that was replaced by a newer one.
pub fn let_go<T: Send + 'static>(old: T) {
    #[cfg(not(target_family = "wasm"))]
    std::thread::spawn(move || drop(old));
    #[cfg(target_family = "wasm")]
    drop(old);
}

/// Does something for each of many numbers with several threads, and gives all results in order.
pub(crate) fn in_parallel<T: Send>(
    count: usize,
    work: impl Fn(std::ops::Range<usize>) -> Vec<T> + Sync,
) -> Vec<T> {
    // Fewer than this are done sooner than threads are started.
    const FEW: usize = 500;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    if cfg!(target_family = "wasm") || threads == 1 || count < FEW {
        return work(0..count);
    }
    // Small portions, because some take much longer than others.
    let portion = count.div_ceil(threads * 8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let own = || {
        let mut found = Vec::new();
        loop {
            let from = next.fetch_add(portion, std::sync::atomic::Ordering::Relaxed);
            if from >= count {
                return found;
            }
            found.push((from, work(from..count.min(from + portion))));
        }
    };
    let mut found = std::thread::scope(|scope| {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(own)).collect();
        let mut found = own();
        for other in others {
            match other.join() {
                Ok(more) => found.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        found
    });
    found.sort_unstable_by_key(|(from, _)| *from);
    found.into_iter().flat_map(|(_, part)| part).collect()
}
