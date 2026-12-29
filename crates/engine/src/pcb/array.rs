//! Arrays of other boards in a panel. A record says which file, how many and how far apart, and the
//! boards themselves are always read from that file.

use std::path::{Component, Path};

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::place::{move_point, number};
use super::{ARRAY, Board, Id, mils_of, set_mils};
use crate::edit::{Fault, FieldValue};
use crate::footprint::{mil, scientific};
use crate::library::Outcomes;
use crate::symbol::Motion;

pub(crate) const ARRAYS: &str = "EmbeddedBoards6";
/// More than fits on any panel, and few enough to draw.
const MOST: i32 = 100;

/// An array to place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardArray {
    /// The board's file, as the panel names it.
    pub document: String,
    /// The size of the board.
    pub size: [f64; 2],
    /// The lower left corner, which the array turns around.
    pub at: [f64; 2],
    pub rotation: f64,
    /// Columns and rows.
    pub count: [i32; 2],
    /// From each column to the next, and from each row.
    pub spacing: [f64; 2],
}

/// How a panel names a file: from its own folder, as on Windows. `None` if there is no such way.
pub fn relative_name(folder: &Path, file: &Path) -> Option<String> {
    let (mut from, mut to) = (folder.components().peekable(), file.components().peekable());
    if from.peek() != to.peek() {
        return None;
    }
    while from.peek().is_some() && from.peek() == to.peek() {
        from.next();
        to.next();
    }
    let up = from.map(|_| "..".to_owned());
    let down = to.map(|c| match c {
        Component::Normal(name) => name.to_string_lossy().into_owned(),
        _ => String::new(),
    });
    Some(up.chain(down).collect::<Vec<_>>().join("\\"))
}

fn check_count(count: i32) -> Outcomes<i32> {
    let is_fine = (1..=MOST).contains(&count);
    is_fine.then_some(count).ok_or(Fault::ArrayCount(MOST))
}

/// What Altium's own bounds say about the size of one board.
fn size_of(fields: &Params, axis: usize) -> f64 {
    let (from, to, count, spacing) = KEYS[axis];
    let others = number(fields, count).max(1.0) - 1.0;
    mils_of(fields, to) - mils_of(fields, from) - others * mils_of(fields, spacing)
}

/// The bounds, the count and the spacing, across and up.
const KEYS: [(&str, &str, &str, &str); 2] = [
    ("X1", "X2", "COLCOUNT", "COLSPACING"),
    ("Y1", "Y2", "ROWCOUNT", "ROWSPACING"),
];

/// The corners of a whole array.
pub(crate) fn corners(fields: &Params) -> [[f64; 2]; 4] {
    let [x, y] = ["X", "Y"].map(|k| mils_of(fields, k));
    let [left, bottom, right, top] = ["X1", "Y1", "X2", "Y2"].map(|k| mils_of(fields, k));
    let (sin, cos) = number(fields, "ROTATION").to_radians().sin_cos();
    [[left, bottom], [right, bottom], [right, top], [left, top]].map(|[a, b]| {
        let (a, b) = (a - x, b - y);
        [x + a * cos - b * sin, y + a * sin + b * cos]
    })
}

fn moved(fields: &mut Params, motion: Motion) -> Outcomes<()> {
    let motion = motion.simple();
    if matches!(motion, Motion::FlipX { .. } | Motion::FlipY { .. }) {
        return Err(Fault::ArrayFlip);
    }
    let old = ["X", "Y"].map(|k| mils_of(fields, k));
    move_point(fields, "X", "Y", motion);
    // The bounds are those before it is turned.
    for (axis, key) in ["X", "Y"].into_iter().enumerate() {
        let by = mils_of(fields, key) - old[axis];
        for key in [KEYS[axis].0, KEYS[axis].1] {
            set_mils(fields, key, mils_of(fields, key) + by);
        }
    }
    let by = motion.degrees();
    if by != 0.0 {
        let angle = (number(fields, "ROTATION") + by).rem_euclid(360.0);
        fields.set("ROTATION", &scientific(angle));
    }
    Ok(())
}

/// The margins between boards, across and up.
pub(crate) fn margins(fields: &Params) -> [f64; 2] {
    [0, 1].map(|axis| mils_of(fields, KEYS[axis].3) - size_of(fields, axis))
}

impl Board<'_> {
    pub fn add_array(&mut self, array: &BoardArray) -> Outcomes<Id> {
        let name = array.document.trim();
        if name.is_empty() || name.contains(['|', '\0']) {
            return Err(Fault::NoName);
        }
        let [columns, rows] = array.count;
        let count = [check_count(columns)?, check_count(rows)?];
        let [x, y] = array.at;
        let far = [0, 1].map(|i| {
            let others = f64::from(count[i] - 1) * array.spacing[i];
            array.at[i] + others + array.size[i]
        });
        let text = format!(
            "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|\
             UNIONINDEX=0|X1={x1}|Y1={y1}|X2={x2}|Y2={y2}|ROTATION={rotation}|ISVIEWPORT=FALSE|\
             VIEWPORTX1=0mil|VIEWPORTY1=0mil|VIEWPORTX2=1000mil|VIEWPORTY2=1000mil|VIEWPORTSCALE=1.000|\
             VIEWPORTVISIBLE=TRUE|VIEWPORTTITLE=Title|FONTNAME=Arial|FONTSIZE=500000|FONTCOLOR=16777215|\
             VISIBLELAYERS=Signal.All~-1_Mechanical.All~0_Internal.All~-1_Standard.All~-1_Dielectric.All~0|\
             DOCUMENTPATH={name}|X={x1}|Y={y1}|ROWSPACING={row}|COLSPACING={column}|ROWCOUNT={}|\
             COLCOUNT={}|MIRROR=FALSE|ORIGINMODE=1\0",
            count[1],
            count[0],
            x1 = mil(x),
            y1 = mil(y),
            x2 = mil(far[0]),
            y2 = mil(far[1]),
            rotation = scientific(array.rotation.rem_euclid(360.0)),
            row = mil(array.spacing[1]),
            column = mil(array.spacing[0]),
        );
        let list = self.list(ARRAYS)?;
        let at = list.items.len();
        list.items
            .push(Record::from_params(&Params::parse(text.as_bytes())));
        Ok(Id(ARRAY, at))
    }

    pub(super) fn set_array_field(
        &mut self,
        at: usize,
        key: &str,
        value: &FieldValue,
    ) -> Outcomes<()> {
        let mut own = self.fields(ARRAYS, at)?;
        let fields = &mut own;
        let sizes = [0, 1].map(|axis| size_of(fields, axis));
        let count = |text: &str| check_count(text.trim().parse().unwrap_or(0));
        match (key, value) {
            ("Columns", FieldValue::Text(n)) => fields.set("COLCOUNT", &count(n)?.to_string()),
            ("Rows", FieldValue::Text(n)) => fields.set("ROWCOUNT", &count(n)?.to_string()),
            ("ColumnSpacing", FieldValue::Length(by)) => set_mils(fields, "COLSPACING", *by),
            ("RowSpacing", FieldValue::Length(by)) => set_mils(fields, "ROWSPACING", *by),
            ("ColumnMargin", FieldValue::Length(by)) => {
                set_mils(fields, "COLSPACING", sizes[0] + by);
            }
            ("RowMargin", FieldValue::Length(by)) => {
                set_mils(fields, "ROWSPACING", sizes[1] + by);
            }
            ("Rotation", FieldValue::Angle(angle)) => {
                fields.set("ROTATION", &scientific(angle.rem_euclid(360.0)));
            }
            ("Location", FieldValue::Point(to)) => {
                let by = [to[0] - mils_of(fields, "X"), to[1] - mils_of(fields, "Y")];
                moved(fields, Motion::Move { by })?;
            }
            ("Locked", FieldValue::Flag(on)) => {
                fields.set("LOCKED", if *on { "TRUE" } else { "FALSE" });
            }
            _ => return Err(Fault::Field(key.to_owned())),
        }
        for (size, (from, to, count, spacing)) in sizes.into_iter().zip(KEYS) {
            let others = number(fields, count).max(1.0) - 1.0;
            let far = mils_of(fields, from) + others * mils_of(fields, spacing) + size;
            if (far - mils_of(fields, to)).abs() > 1e-4 {
                set_mils(fields, to, far);
            }
        }
        self.put_array(at, &own)
    }

    /// Moves and turns an array. It can't be mirrored.
    pub(super) fn move_array(&mut self, at: usize, motions: &[Motion]) -> Outcomes<()> {
        let mut fields = self.fields(ARRAYS, at)?;
        for motion in motions {
            moved(&mut fields, *motion)?;
        }
        self.put_array(at, &fields)
    }

    fn put_array(&mut self, at: usize, fields: &Params) -> Outcomes<()> {
        self.list(ARRAYS)?.items[at].set_params(fields);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_named_from_the_folder_of_the_panel() {
        let name = |file: &str| relative_name(Path::new("/work/panel"), Path::new(file));
        assert_eq!(name("/work/panel/A.PcbDoc").as_deref(), Some("A.PcbDoc"));
        assert_eq!(name("/work/b/B.PcbDoc").as_deref(), Some("..\\b\\B.PcbDoc"));
    }
}
