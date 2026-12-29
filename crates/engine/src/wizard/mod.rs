//! Makes footprints and symbols from what a datasheet says. The result is a list of ordinary edits, so that
//! a new component is added like one that was drawn by hand.

pub mod drawn;
pub mod ipc;
pub mod package;
pub mod symbol;

use serde::{Deserialize, Serialize};

use crate::edit::{Edit, FieldValue};
use crate::symbol::{ItemKind, NewItem};

/// A component that isn't in a library yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub name: String,
    pub description: String,
    /// What makes it, one after the other, in an empty component.
    pub edits: Vec<Edit>,
    /// What somebody should look at before using it.
    pub warnings: Vec<String>,
}

type Field = (&'static str, FieldValue);

fn place(kind: ItemKind, points: Vec<[f64; 2]>, fields: Vec<Field>) -> Edit {
    let fields = fields.into_iter();
    Edit::Place {
        item: NewItem {
            kind,
            points,
            motions: Vec::new(),
            fields: fields.map(|(key, value)| (key.to_owned(), value)).collect(),
        },
    }
}
