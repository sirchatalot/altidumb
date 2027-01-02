//! New symbol objects, with the fields and values Altium gives them.

use std::hash::{BuildHasher, RandomState};

use altium_io::Params;
use serde::{Deserialize, Serialize};

use super::pin::Pin;
use super::{Item, Motion, fields, raw};
use crate::edit::{Fault, FieldValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Pin,
    Line,
    Polygon,
    Rectangle,
    RoundRectangle,
    /// Center, a point on the edge, start and end.
    Arc,
    FullCircle,
    /// Center, then a point for each radius.
    Ellipse,
    Pie,
    Bezier,
    Text,
    TextFrame,
    // In footprints, along with arcs and full circles.
    Pad,
    Via,
    Track,
    Fill,
    Region,
    /// An area that is filled with copper around everything else.
    PolygonPour,
    /// An area that polygons leave free: a region without copper.
    PolygonCutout,
    /// A hole in the board of any shape.
    BoardCutout,
    /// The body of a part: an outline with a height.
    Body,
    /// A string on a board, which isn't like one on a sheet.
    PcbText,
    // On sheets, along with lines, shapes and texts.
    /// A sheet of paper with a text, for what readers should know.
    Note,
    Wire,
    Bus,
    BusEntry,
    Junction,
    NetLabel,
    PowerPort,
    Port,
    NoErc,
    SheetSymbol,
    SheetEntry,
    OffSheetConnector,
    /// A directive that says something about the net it is on.
    ParameterSet,
    /// The same for a pair of nets.
    DifferentialPair,
    /// An area whose nets a parameter set is about.
    Blanket,
    HarnessConnector,
    HarnessEntry,
    SignalHarness,
    // On drawings, along with lines, rectangles, texts and notes.
    AssemblyView,
    FabricationView,
    DrillView,
    DrillTable,
    LayerStackLegend,
    BillOfMaterials,
    /// What it points at, and where its text begins.
    Callout,
    /// What it measures between, and where its line is.
    LinearDimension,
    /// An arc or a round hole, and where the line to its text bends. The same for the next.
    RadialDimension,
    DiametralDimension,
    /// Two edges, and where its text is.
    AngularDimension,
    /// What is zero, then what is measured from there, and where the numbers are.
    OrdinateDimension,
    CenterMark,
    SurfaceFinish,
    /// The middle of what it shows, a point of the edge of that, and where it goes.
    DetailView,
    /// The part in another view, and where it goes.
    ComponentView,
    RealisticView,
    IsometricView,
    RegionView,
    ViaTypeView,
    TransmissionLineTable,
    /// A table for any texts.
    Table,
}

/// An object to add: its points, then any fields the user set beforehand, then how it was turned
/// while placing it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewItem {
    pub kind: ItemKind,
    /// In mils.
    pub points: Vec<[f64; 2]>,
    #[serde(default)]
    pub motions: Vec<Motion>,
    #[serde(default)]
    pub fields: Vec<(String, FieldValue)>,
}

/// Blue, as Altium draws new lines.
const LINE: i32 = 0x00FF_0000;
const BORDER: i32 = 0x0000_0080;
const BODY: i32 = 0x00B0_FFFF;

/// Eight capital letters, as Altium identifies records.
pub fn unique_id() -> String {
    // Randomly seeded each time, which is all the randomness this needs.
    let mut number = RandomState::new().hash_one(std::time::SystemTime::now());
    let letter = |_| {
        let letter = b'A' + (number % 26) as u8;
        number /= 26;
        char::from(letter)
    };
    (0..8).map(letter).collect()
}

impl NewItem {
    /// Builds the object for one part of a symbol.
    pub fn build(&self, part: i32) -> Result<Item, Fault> {
        let mut item = self.shape(part)?;
        for (key, value) in &self.fields {
            item.set_field(key, value)?;
        }
        for motion in &self.motions {
            motion.apply(&mut item);
        }
        Ok(item)
    }

    fn point(&self, index: usize) -> Result<[f64; 2], Fault> {
        self.points.get(index).copied().ok_or(Fault::Points)
    }

    pub(crate) fn shape(&self, part: i32) -> Result<Item, Fault> {
        if self.kind == ItemKind::Pin {
            let mut item = Item::from_pin(&Pin::new(part as i16));
            Motion::Move { by: self.point(0)? }.apply(&mut item);
            return Ok(item);
        }
        let record = match self.kind {
            ItemKind::Pin => 2,
            ItemKind::Text => 4,
            ItemKind::Bezier => 5,
            ItemKind::Line => 6,
            ItemKind::Polygon => 7,
            ItemKind::Ellipse => 8,
            ItemKind::Pie => 9,
            ItemKind::RoundRectangle => 10,
            ItemKind::Arc | ItemKind::FullCircle => 12,
            ItemKind::Rectangle => 14,
            ItemKind::TextFrame => 28,
            _ => return Err(Fault::Field("This object".to_owned())),
        };
        let start =
            format!("|RECORD={record}|IsNotAccesible=T|IndexInSheet=0|OwnerPartId={part}\0");
        let mut p = Params::parse(start.as_bytes());
        let p = &mut p;
        match self.kind {
            ItemKind::Line | ItemKind::Polygon | ItemKind::Bezier => self.path(p)?,
            ItemKind::Rectangle | ItemKind::RoundRectangle | ItemKind::TextFrame => self.area(p)?,
            ItemKind::Arc | ItemKind::FullCircle | ItemKind::Pie => self.arc(p)?,
            ItemKind::Ellipse => {
                let [center, across, up] = [self.point(0)?, self.point(1)?, self.point(2)?];
                locate(p, "Location", center);
                fields::set_length(p, "Radius", raw((across[0] - center[0]).abs()));
                fields::set_length(p, "SecondaryRadius", raw((up[1] - center[1]).abs()));
                fields::set_int(p, "LineWidth", 1);
                colors(p, LINE, Some(0x00C0_C0C0));
            }
            ItemKind::Text => {
                locate(p, "Location", self.point(0)?);
                fields::set_int(p, "Color", 0x0080_0000);
                fields::set_int(p, "FontID", 1);
                fields::set(p, "Text", "Text");
            }
            // Refused above, or not made of text.
            _ => {}
        }
        fields::set(p, "UniqueID", &unique_id());
        Ok(Item::text(p))
    }

    fn path(&self, p: &mut Params) -> Result<(), Fault> {
        let least = match self.kind {
            ItemKind::Line => 2,
            ItemKind::Polygon => 3,
            _ => 4,
        };
        // Altium keeps points past the fiftieth elsewhere.
        if !(least..=50).contains(&self.points.len()) {
            return Err(Fault::Points);
        }
        fields::set_int(p, "LineWidth", 1);
        if self.kind == ItemKind::Polygon {
            colors(p, LINE, Some(0x00C0_C0C0));
        } else {
            fields::set_int(p, "Color", LINE);
        }
        fields::set_int(p, "LocationCount", self.points.len() as i32);
        for (i, [x, y]) in self.points.iter().enumerate() {
            fields::set_length(p, &format!("X{}", i + 1), raw(*x));
            fields::set_length(p, &format!("Y{}", i + 1), raw(*y));
        }
        Ok(())
    }

    fn area(&self, p: &mut Params) -> Result<(), Fault> {
        let (a, b) = (self.point(0)?, self.point(1)?);
        locate(p, "Location", [a[0].min(b[0]), a[1].min(b[1])]);
        locate(p, "Corner", [a[0].max(b[0]), a[1].max(b[1])]);
        match self.kind {
            ItemKind::TextFrame => {
                fields::set_int(p, "AreaColor", 0x00FF_FFFF);
                fields::set_int(p, "FontID", 1);
                for key in ["ShowBorder", "WordWrap", "ClipToRect"] {
                    fields::set_flag(p, key, true);
                }
                fields::set_int(p, "Alignment", 1);
                fields::set(p, "Text", "Text");
            }
            ItemKind::RoundRectangle => {
                fields::set_int(p, "CornerXRadius", 2);
                fields::set_int(p, "CornerYRadius", 2);
                fields::set_int(p, "LineWidth", 1);
                colors(p, BORDER, Some(BODY));
            }
            _ => colors(p, BORDER, Some(BODY)),
        }
        Ok(())
    }

    fn arc(&self, p: &mut Params) -> Result<(), Fault> {
        let center = self.point(0)?;
        let from = |to: [f64; 2]| [to[0] - center[0], to[1] - center[1]];
        let edge = from(self.point(1)?);
        locate(p, "Location", center);
        fields::set_length(p, "Radius", raw(edge[0].hypot(edge[1])));
        fields::set_int(p, "LineWidth", 1);
        if self.kind == ItemKind::FullCircle {
            fields::set_angle(p, "EndAngle", 360.0);
        } else {
            let angle = |[x, y]: [f64; 2]| y.atan2(x).to_degrees().rem_euclid(360.0);
            fields::set_angle(p, "StartAngle", angle(from(self.point(2)?)));
            fields::set_angle(p, "EndAngle", angle(from(self.point(3)?)));
        }
        colors(p, LINE, (self.kind == ItemKind::Pie).then_some(0x00C0_C0C0));
        Ok(())
    }
}

fn locate(p: &mut Params, key: &str, at: [f64; 2]) {
    fields::set_length(p, &format!("{key}.X"), raw(at[0]));
    fields::set_length(p, &format!("{key}.Y"), raw(at[1]));
}

/// Sets the line color, and the fill if there is one.
fn colors(p: &mut Params, line: i32, fill: Option<i32>) {
    fields::set_int(p, "Color", line);
    if let Some(fill) = fill {
        fields::set_int(p, "AreaColor", fill);
        fields::set_flag(p, "IsSolid", true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(kind: ItemKind, points: &[[f64; 2]]) -> String {
        let new = NewItem {
            kind,
            points: points.to_vec(),
            motions: vec![],
            fields: vec![],
        };
        let mut item = new.build(2).unwrap();
        item.change(|p| {
            p.remove("UniqueID");
        });
        String::from_utf8(item.params().unwrap().to_bytes()).unwrap()
    }

    /// The expected texts are records Altium saved, from the samples, without their ids.
    #[test]
    fn records_look_like_altiums() {
        assert_eq!(
            text(ItemKind::Rectangle, &[[400.0, 0.0], [0.0, -600.0]]),
            "|RECORD=14|IsNotAccesible=T|IndexInSheet=0|OwnerPartId=2|Location.Y=-60|Corner.X=40\
             |Color=128|AreaColor=11599871|IsSolid=T\0"
        );
        assert_eq!(
            text(ItemKind::Line, &[[-50.0, 40.0], [-10.0, 80.0]]),
            "|RECORD=6|IsNotAccesible=T|IndexInSheet=0|OwnerPartId=2|LineWidth=1|Color=16711680\
             |LocationCount=2|X1=-5|Y1=4|X2=-1|Y2=8\0"
        );
        let circle = text(ItemKind::FullCircle, &[[300.0, -60.0], [310.0, -60.0]]);
        assert_eq!(
            circle,
            "|RECORD=12|IsNotAccesible=T|IndexInSheet=0|OwnerPartId=2|Location.X=30|Location.Y=-6\
             |Radius=1|LineWidth=1|EndAngle=360.000|Color=16711680\0"
        );
    }

    #[test]
    fn ids_are_eight_letters_and_differ() {
        let ids: std::collections::HashSet<_> = (0..100).map(|_| unique_id()).collect();
        assert_eq!(ids.len(), 100);
        assert!(
            ids.iter()
                .all(|i| i.len() == 8 && i.bytes().all(|b| b.is_ascii_uppercase()))
        );
    }

    #[test]
    fn too_few_points_are_refused() {
        let new = NewItem {
            kind: ItemKind::Line,
            points: vec![[0.0; 2]],
            motions: vec![],
            fields: vec![],
        };
        assert!(matches!(new.build(1), Err(Fault::Points)));
    }
}
