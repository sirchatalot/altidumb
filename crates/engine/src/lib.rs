//! Projects, documents and what can be done with them, without a user interface.

mod board;
mod cross_probe;
mod document;
mod layers;
mod nets;
mod project;
mod properties;
mod schematic;
mod stroke_font;

pub use cross_probe::counterpart;
pub use document::{Document, Kind, LayerGroup, LayerInfo, Net, Object, Page, PageContent, Zone};
pub use project::{Project, ProjectDocument};
pub use properties::{Row, Section, Value};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Altium(#[from] altium::Error),
    #[error("Altidumb can't open this kind of file")]
    UnknownKind,
    #[error("this project file has no [Design] section")]
    NotAProject,
}

pub type Result<T> = std::result::Result<T, Error>;
