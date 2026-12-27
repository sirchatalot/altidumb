//! What the Properties panel shows for an object.

use altium::{Coord, CoordPoint};
use serde::Serialize;

/// A value with enough meaning for the interface to format it, in the user's units for example.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum Value {
    Text(String),
    /// In mils.
    Length(f64),
    /// A position in mils, in document coordinates.
    Point([f64; 2]),
    /// In degrees.
    Angle(f64),
    Flag(bool),
    /// Red, green and blue.
    Color([u8; 3]),
    /// A net the user can jump to.
    Net(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
}

impl Section {
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            rows: Vec::new(),
        }
    }

    pub fn row(mut self, name: impl Into<String>, value: Value) -> Self {
        self.rows.push(Row {
            name: name.into(),
            value,
        });
        self
    }

    pub fn text(self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.row(name, Value::Text(value.into()))
    }

    /// Adds the row only if there is something to show.
    pub fn some_text(self, name: &str, value: Option<&str>) -> Self {
        match value {
            Some(value) if !value.is_empty() && value != "*" => self.text(name, value),
            _ => self,
        }
    }

    pub fn length(self, name: &str, value: Coord) -> Self {
        self.row(name, Value::Length(value.to_mils()))
    }

    pub fn point(self, name: &str, at: CoordPoint) -> Self {
        self.row(name, Value::Point([at.x.to_mils(), at.y.to_mils()]))
    }

    pub fn angle(self, name: &str, degrees: f64) -> Self {
        self.row(name, Value::Angle(degrees))
    }

    pub fn flag(self, name: &str, value: bool) -> Self {
        self.row(name, Value::Flag(value))
    }

    /// `color` is an Altium color number, which has blue in the high byte.
    pub fn color(self, name: &str, color: i32) -> Self {
        let [r, g, b, _] = color.to_le_bytes();
        self.row(name, Value::Color([r, g, b]))
    }

    pub fn net(self, name: Option<&str>) -> Self {
        match name {
            Some(name) => self.row("Net", Value::Net(name.to_owned())),
            None => self.text("Net", "No Net"),
        }
    }
}
