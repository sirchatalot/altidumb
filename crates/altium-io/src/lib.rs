//! Lossless access to Altium files.
//!
//! A [`Package`] keeps the file as it was opened. Its streams can be split into [`Records`],
//! where each record holds its original bytes until one of its fields is changed. Saving writes
//! only the changed streams back into the original container.
//!
//! The `altium` crate decodes the same bytes into typed objects for display. Its writers are not
//! used to save opened files, because they rebuild every record.

mod package;
mod params;
mod records;

pub use package::{Contents, Difference, Package, compare};
pub use params::Params;
pub use records::{Block, Layout, Record, Records};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Altium(#[from] altium::Error),
    #[error("no stream named {0}")]
    NoStream(String),
    #[error("the saved file did not read back correctly: {0:?}")]
    BadSave(Vec<Difference>),
}

pub type Result<T> = std::result::Result<T, Error>;
