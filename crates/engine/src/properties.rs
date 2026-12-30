//! What the Properties panel shows for an object.

use altium::{Coord, CoordPoint};
use serde::{Deserialize, Serialize};

/// A value with enough meaning for the interface to format it, in the user's units for example.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// One of the choices of the row's field.
    Choice(i32),
    /// Several objects with different values.
    Mixed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    pub value: Value,
    /// How to change the value, if that is possible.
    pub field: Option<Field>,
    /// The record that holds the whole row, if it can be removed.
    pub remove: Option<u32>,
}

/// A value the user can change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Field {
    /// The record to change, if it isn't that of the selected object.
    pub record: Option<u32>,
    pub key: String,
    /// What a [`Value::Choice`] can be.
    pub choices: Vec<(i32, String)>,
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
            field: None,
            remove: None,
        });
        self
    }

    /// Lets `add` decide what to add, without interrupting a chain of rows.
    pub fn with(self, add: impl FnOnce(Self) -> Self) -> Self {
        add(self)
    }

    /// Makes the last row changeable, through the field `key` of the selected object's record.
    pub fn key(self, key: &str) -> Self {
        self.key_of(None, key)
    }

    /// Makes the last row changeable, through a field of a certain record.
    pub fn key_of(mut self, record: Option<u32>, key: &str) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.field = Some(Field {
                record,
                key: key.to_owned(),
                choices: Vec::new(),
            });
        }
        self
    }

    /// Lets the user remove what the last row stands for.
    pub fn removable(mut self, record: Option<u32>) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.remove = record;
        }
        self
    }

    /// Adds a changeable row with a fixed set of values.
    pub fn choice(mut self, name: &str, key: &str, value: i32, choices: &[(i32, &str)]) -> Self {
        let choices = choices
            .iter()
            .map(|&(n, text)| (n, text.to_owned()))
            .collect();
        self.rows.push(Row {
            name: name.to_owned(),
            value: Value::Choice(value),
            field: Some(Field {
                record: None,
                key: key.to_owned(),
                choices,
            }),
            remove: None,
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

/// Combines the properties of several objects of one kind. Values that differ become
/// [`Value::Mixed`], and rows that not all of them have are left out.
pub(crate) fn combine(all: Vec<Vec<Section>>) -> Vec<Section> {
    let mut all = all.into_iter();
    let Some(mut combined) = all.next() else {
        return Vec::new();
    };
    for other in all {
        for section in &mut combined {
            let same = other.iter().find(|s| s.title == section.title);
            section.rows.retain_mut(|row| {
                let found = same.and_then(|s| s.rows.iter().find(|r| r.name == row.name));
                if let Some(found) = found
                    && found.value != row.value
                {
                    row.value = Value::Mixed;
                }
                found.is_some()
            });
        }
    }
    combined.retain(|s| !s.rows.is_empty());
    combined
}
