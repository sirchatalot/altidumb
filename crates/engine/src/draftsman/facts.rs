//! What a drawing knows about its board. Each document has a copy, which *Import Changes* replaces, so that a drawing
//! stays as it is until somebody wants it to change.
//!
//! Positions are in 1/96 inch from the origin of the board. Heights start at the top side, and go up.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use altium_io::xml::Element;

use super::canvas::around;
use super::values::{At, flag, leaf, number, point, rectangle, text, whole};

/// Lines with a width, or the edge of something if that is 0.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contour {
    pub points: Vec<At>,
    pub width: f64,
}

/// A line that Altium drew after a 3D model, which is often one of thousands.
pub type Edge = [At; 2];

/// What something looks like from the side: its outline, and the lines within that.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub contours: Vec<Contour>,
    pub details: Vec<Edge>,
    /// In older files there are contours at all depths instead of lines, each of which covers those before it.
    pub is_layered: bool,
}

/// A view from one side with everything in it, where hidden lines are left out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Projection {
    /// `Left`, or `ISOFront` and the like.
    pub side: String,
    /// The component if it is only of that.
    pub designator: String,
    /// Left, bottom, right and top.
    pub area: [f64; 4],
    pub lines: Vec<Edge>,
}

/// A picture of the board that looks real.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Photo {
    /// 0 is from the top, 1 from the bottom, and 2 as somebody had turned the board.
    pub side: i64,
    pub variant: String,
    pub width: i64,
    pub data: Arc<Vec<u8>>,
}

/// A row of the table of transmission lines.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TransmissionLine {
    pub id: String,
    pub kind: String,
    pub target: String,
    pub calculated: String,
    pub layer: String,
    /// The lower and the upper width of the track.
    pub widths: [Option<f64>; 2],
    pub gap: Option<f64>,
    pub references: Vec<String>,
    pub stack: String,
    pub clearance: Option<f64>,
    pub tolerance: String,
}

/// One kind of component, with positions from its own origin as it lies on the top side.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PartKind {
    /// The name of the footprint.
    pub name: String,
    /// What makes it a kind of its own.
    pub id: String,
    pub assembly: Vec<Contour>,
    pub silkscreen: Vec<Contour>,
    /// The edges of its bodies from above.
    pub bodies: Vec<Contour>,
    /// What one sees within those edges.
    pub details: Vec<Edge>,
    /// See [`Look::is_layered`].
    pub is_layered: bool,
    pub pads: Vec<Pad>,
    /// The highest and the lowest point, from the side of the board. Files have the distance between them.
    pub top: f64,
    pub bottom: f64,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pad {
    pub name: String,
    pub is_smd: bool,
    pub at: At,
    pub shape: Shape,
}

/// A component on the board.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Part {
    pub designator: String,
    pub comment: String,
    pub is_bottom: bool,
    pub at: At,
    pub degrees: f64,
    pub unique_id: String,
    pub reference: String,
    pub parameters: Vec<(String, String)>,
    /// Its bodies from the front, the right, the back and the left, as the width and the height of each point. They
    /// are turned already, but not at the place of the component. All are as one sees them through the board from the
    /// front or from the right. Heights start at the side of the board that the part is on. At the
    /// bottom they go below zero.
    pub sides: [Look; 4],
    /// Where its designator is on the silkscreen and on the assembly drawing, from the origin of the board: where the
    /// letters start, how high they are, and how far they are turned.
    pub names: [Option<(At, f64, f64)>; 2],
}

impl Part {
    /// How it looks from a side, in the order of `sides`. Older files only have two, and the others are their backs.
    pub fn look(&self, side: usize) -> Cow<'_, Look> {
        let own = &self.sides[side % 4];
        if !own.contours.is_empty() || !own.details.is_empty() {
            return Cow::Borrowed(own);
        }
        let mut back = self.sides[(side + 2) % 4].clone();
        back.contours.reverse();
        Cow::Owned(back)
    }
}

/// A flat shape of copper.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shape {
    /// The outline and its holes.
    pub areas: Vec<Vec<Vec<At>>>,
    pub lines: Vec<Contour>,
    /// Boxes with round corners: the middle, the size, the direction of the width, and the radius.
    pub boxes: Vec<(At, At, At, f64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Hole {
    pub at: At,
    pub size: f64,
    pub shape: Shape,
    pub is_via: bool,
    pub is_plated: bool,
    /// 0 is round, 1 square, and 2 a slot.
    pub kind: i64,
    pub length: f64,
    pub degrees: f64,
    pub layers: [String; 2],
    pub layer_ids: [i64; 2],
    pub template: String,
    pub description: String,
    pub designator: String,
    pub tolerance: [Option<f64>; 2],
    /// 0 is round, 1 rectangular.
    pub pad_shape: i64,
}

/// What is drawn on a layer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Art {
    pub id: i64,
    pub name: String,
    pub color: [u8; 4],
    pub thickness: f64,
    pub is_copper: bool,
    pub things: Vec<Drawn>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawn {
    pub kind: String,
    pub in_component: bool,
    pub copper: Vec<Shape>,
    pub gaps: Vec<Shape>,
}

/// A layer of the stack.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StackRow {
    pub id: i64,
    pub name: String,
    pub material: String,
    pub thickness: f64,
    /// In Altium's words: Signal, InternalPlane, Dielectric, SolderMask, Legend, PasteMask or Other.
    pub goal: String,
    pub dielectric: i64,
    pub constant: f64,
    pub loss: f64,
    pub gerber: String,
    pub number: i64,
    /// The other columns that Altium's table can have.
    pub more: Vec<(String, String)>,
}

/// A row of the bill of materials.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BomRow {
    pub designators: Vec<String>,
    pub values: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Facts {
    pub outline: Vec<At>,
    pub cutouts: Vec<Vec<At>>,
    /// How far the board and its parts reach: left, bottom, right and top from above, and the heights.
    pub area: [f64; 4],
    pub heights: [f64; 2],
    pub thickness: f64,
    pub kinds: Vec<PartKind>,
    pub holes: Vec<Hole>,
    pub art: Vec<Art>,
    pub stack: Vec<StackRow>,
    /// Which layers the drills go between, by their ids.
    pub pairs: Vec<[i64; 2]>,
    pub bom: Vec<BomRow>,
    pub projections: Vec<Projection>,
    pub photos: Vec<Photo>,
    pub lines: Vec<TransmissionLine>,
    /// The regions of the board, each with the id of its stack of layers.
    pub regions: Vec<(String, Vec<At>)>,
    /// Designators of parts that the variant of the document leaves out.
    pub left_out: BTreeSet<String>,
    /// The same for each variant of the board, by its name.
    pub variants: Vec<(String, BTreeSet<String>)>,
    /// What the project and the board say, by name.
    pub parameters: Vec<(String, String)>,
}

/// The points of a shape made of lines and arcs.
pub fn segments(element: &Element) -> Vec<At> {
    let mut points = Vec::new();
    for segment in element.children() {
        let curve = || {
            let center = point(segment, "Center")?;
            let radius = number(segment, "Radius").filter(|r| *r > 0.0)?;
            let [from, to] = [number(segment, "Angle1")?, number(segment, "Angle2")?];
            Some(arc(center, radius, from, to))
        };
        let curve = (text(segment, "Kind") == "Arc").then(curve).flatten();
        match curve {
            Some(mut curve) => {
                // Angles always go counterclockwise, but the outline can go the other way.
                let start = point(segment, "Point");
                let far = |p: &At| start.map_or(0.0, |s| (p[0] - s[0]).hypot(p[1] - s[1]));
                if curve.last().map(far) < curve.first().map(far) {
                    curve.reverse();
                }
                points.extend(curve);
            }
            None => points.extend(point(segment, "Point")),
        }
    }
    points
}

/// A round piece of an outline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub center: At,
    pub radius: f64,
    /// Where it starts, a point in its middle, and where it ends.
    pub ends: [At; 3],
    /// Which of the points it has: the first and the last. The last can be after the end, if it goes around.
    pub range: [usize; 2],
}

/// Finds the arcs in a closed outline of points. Files and boards have them, but here they are lines already.
pub fn curves(ring: &[At]) -> Vec<Curve> {
    /// How far a point may be from the circle, for what is rounded in files.
    const OFF: f64 = 0.01;
    /// Corners that turn more than this, in degrees, aren't meant as a curve.
    const TURN: f64 = 25.0;
    /// So many points at least. A few that happen to be on a circle are nothing.
    const LEAST: usize = 5;
    let count = ring.len();
    let at = |i: usize| ring[i % count];
    let far = |a: At, b: At| (a[0] - b[0]).hypot(a[1] - b[1]);
    let circle = |i: usize| -> Option<(At, f64, f64)> {
        let ([ax, ay], [bx, by], [cx, cy]) = (at(i), at(i + 1), at(i + 2));
        let (bx, by, cx, cy) = (bx - ax, by - ay, cx - ax, cy - ay);
        let d = 2.0 * (bx * cy - by * cx);
        if d.abs() < 1e-9 {
            return None;
        }
        let (b, c) = (bx * bx + by * by, cx * cx + cy * cy);
        let (x, y) = ((cy * b - by * c) / d, (bx * c - cx * b) / d);
        let radius = x.hypot(y);
        let step = far(at(i), at(i + 1));
        let turn = 2.0 * (step / 2.0 / radius).min(1.0).asin().to_degrees();
        let is_even = (far(at(i + 1), at(i + 2)) - step).abs() < 0.02 * step + OFF;
        (turn <= TURN && is_even).then_some(([ax + x, ay + y], radius, step))
    };
    let mut found = Vec::new();
    if count < LEAST {
        return found;
    }
    // Not in the middle of an arc, if there is anything else.
    let is_start = |i: &usize| circle(*i + count - 1).is_none();
    let first = (0..count).find(is_start).unwrap_or(0);
    let mut i = first;
    while i < first + count {
        let Some((center, radius, step)) = circle(i) else {
            i += 1;
            continue;
        };
        let mut last = i + 2;
        while last < first + count
            && (far(at(last + 1), center) - radius).abs() < OFF
            && (far(at(last), at(last + 1)) - step).abs() < 0.02 * step + OFF
        {
            last += 1;
        }
        if last - i + 1 < LEAST {
            i += 1;
            continue;
        }
        found.push(Curve {
            center,
            radius,
            ends: [at(i), at(i.midpoint(last)), at(last)],
            range: [i, last],
        });
        i = last;
    }
    found
}

/// Points along an arc, counterclockwise, with angles in degrees.
pub fn arc([x, y]: At, radius: f64, from: f64, to: f64) -> Vec<At> {
    let mut sweep = to - from;
    if sweep <= 0.0 {
        sweep += 360.0;
    }
    let sweep = sweep.clamp(-360.0, 360.0);
    // Many more than can be seen, also on a view that is ten times as large.
    let steps =
        scene::arc_steps(radius * super::canvas::MIL * 4.0, sweep.to_radians()).clamp(4, 360);
    let at = |i: usize| (from + sweep * i as f64 / steps as f64).to_radians();
    let along = (0..=steps).map(|i| [x + radius * at(i).cos(), y + radius * at(i).sin()]);
    along.collect()
}

fn contours(element: Option<&Element>) -> Vec<Contour> {
    let all = element.into_iter().flat_map(Element::children);
    let read = |contour: &Element| Contour {
        points: contour.at("Segments").map(segments).unwrap_or_default(),
        width: number(contour, "Thickness").unwrap_or(0.0),
    };
    all.map(read).filter(|c| c.points.len() > 1).collect()
}

/// What a body looks like from one side.
fn look(drawing: &Element) -> Look {
    let depths = drawing
        .at("Contours")
        .into_iter()
        .flat_map(Element::children);
    let depths: Vec<f64> = depths.map(|c| number(c, "Offset").unwrap_or(0.0)).collect();
    let is_layered = drawing.at("DetailLines").is_none() && depths.iter().any(|d| *d != 0.0);
    let mut contours = contours(drawing.at("Contours"));
    if is_layered && contours.len() == depths.len() {
        let mut sorted: Vec<_> = depths.into_iter().zip(contours).collect();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        contours = sorted.into_iter().map(|(_, contour)| contour).collect();
    }
    Look {
        contours,
        details: edges(drawing.at("DetailLines")),
        is_layered,
    }
}

fn edges(element: Option<&Element>) -> Vec<Edge> {
    let all = element.into_iter().flat_map(Element::children);
    all.filter_map(|l| Some([point(l, "Start")?, point(l, "End")?]))
        .collect()
}

/// Reads views with hidden lines left out. They are in the document, and in older ones in the views themselves.
pub fn projections(information: &Element) -> Vec<Projection> {
    let list = |name: &str| information.at(name).into_iter().flat_map(Element::children);
    let read = |element: &Element, area: Option<[f64; 4]>, side: String| {
        let [x, y, w, h] = area?;
        Some(Projection {
            side,
            designator: text(element, "Designator"),
            area: [x, y, x + w, y + h],
            lines: edges(element.at("DrawingLines")),
        })
    };
    let whole = list("ProjectionData").filter_map(|pair| {
        let value = pair.at("value")?;
        read(value, rectangle(value, "Bound"), text(pair, "key"))
    });
    let single = list("ComponentProjections").filter_map(|one| {
        let bound = one.at("Bound")?;
        let sides = ["_x", "_y", "_width", "_height"].map(|n| number(bound, n));
        let bound = [sides[0]?, sides[1]?, sides[2]?, sides[3]?];
        read(one, Some(bound), text(one, "ViewSide"))
    });
    // Without any lines there is nothing to show.
    whole
        .chain(single)
        .filter(|p| !p.lines.is_empty())
        .collect()
}

fn photo(element: &Element) -> Option<Photo> {
    Some(Photo {
        side: whole(element, "ViewSideDataV2").unwrap_or(0),
        variant: text(element, "Variant"),
        width: whole(element, "Width").unwrap_or(0),
        data: Arc::new(super::draw::picture(&text(element, "Bitmap"))?),
    })
}

fn transmission_line(element: &Element) -> TransmissionLine {
    let references = element.at("ReferenceLayers").into_iter();
    TransmissionLine {
        id: text(element, "Id"),
        kind: text(element, "LineType"),
        target: text(element, "TargetImpedance"),
        calculated: text(element, "CalculatedImpedance"),
        layer: text(element, "TraceLayer"),
        widths: ["LowerTraceWidth", "UpperTraceWidth"].map(|n| number(element, n)),
        gap: number(element, "Gap"),
        references: references
            .flat_map(Element::children)
            .map(Element::text)
            .collect(),
        stack: text(element, "SubStack"),
        clearance: number(element, "Clearance"),
        tolerance: text(element, "TargetTolerance"),
    }
}

fn shape(item: &Element) -> Shape {
    let list = |name: &str| item.at(name).into_iter().flat_map(Element::children);
    let rings = |poly: &Element| -> Vec<Vec<At>> {
        let all = poly.at("Contours").into_iter().flat_map(Element::children);
        let ring = |ring: &Element| {
            let points = ring
                .children()
                .filter_map(|p| Some([number(p, "X")?, number(p, "Y")?]));
            points.collect::<Vec<At>>()
        };
        all.map(ring).filter(|r| r.len() > 2).collect()
    };
    let curve = |curve: &Element| {
        let [from, to] = [number(curve, "StartAngle")?, number(curve, "EndAngle")?];
        // A whole circle can be a little more than that.
        let to = if to - from > 359.9 { from + 360.0 } else { to };
        Some(Contour {
            points: arc(point(curve, "Center")?, number(curve, "Radius")?, from, to),
            width: number(curve, "Thickness")?,
        })
    };
    let uni = |uni: &Element| {
        let size = [number(uni, "Size/Width")?, number(uni, "Size/Height")?];
        let radius = number(uni, "Radius").unwrap_or(0.0);
        Some((
            point(uni, "Location")?,
            size,
            point(uni, "Direction")?,
            radius,
        ))
    };
    Shape {
        areas: list("Polygons")
            .map(rings)
            .filter(|r| !r.is_empty())
            .collect(),
        lines: list("Arcs").filter_map(curve).collect(),
        boxes: list("Unis").filter_map(uni).collect(),
    }
}

fn shapes(element: Option<&Element>) -> Vec<Shape> {
    element
        .into_iter()
        .flat_map(Element::children)
        .map(shape)
        .collect()
}

/// The ring around a box with round corners.
pub fn ring_of(&([x, y], [width, height], [c, s], radius): &(At, At, At, f64)) -> Vec<At> {
    let (w, h) = (width / 2.0, height / 2.0);
    let r = radius.clamp(0.0, w.min(h));
    let place = |[px, py]: At| [x + px * c - py * s, y + px * s + py * c];
    let corner = |[cx, cy]: At, from: f64| {
        // Smaller than this can't be seen.
        if r < 0.01 {
            return vec![[cx, cy]];
        }
        arc([cx, cy], r, from, from + 90.0)
    };
    let corners = [
        ([w - r, h - r], 0.0),
        ([r - w, h - r], 90.0),
        ([r - w, r - h], 180.0),
        ([w - r, r - h], 270.0),
    ];
    corners
        .into_iter()
        .flat_map(|(at, from)| corner(at, from))
        .map(place)
        .collect()
}

fn hole(element: &Element) -> Option<Hole> {
    let old_or_new = |new: &str, old: &str| {
        whole(element, new)
            .or_else(|| whole(element, old))
            .unwrap_or_default()
    };
    let tolerance = |name: &str| {
        let value = number(element, name)?;
        (value != 0.0 || flag(element, &format!("{name}Defined"))).then_some(value)
    };
    Some(Hole {
        at: point(element, "CenterPoint")?,
        size: number(element, "HoleSize")?,
        shape: shapes(element.at("Geometry"))
            .into_iter()
            .next()
            .unwrap_or_default(),
        is_via: text(element, "HoleType") == "Via",
        is_plated: flag(element, "Plated"),
        kind: whole(element, "StateHoleType").unwrap_or(0),
        length: number(element, "Lenght").unwrap_or(0.0),
        degrees: number(element, "Rotation").unwrap_or(0.0),
        layers: ["TopLayerName", "BottomLayerName"].map(|n| text(element, n)),
        layer_ids: [
            old_or_new("TopLayerId", "TopLayer"),
            old_or_new("BottomLayerId", "BottomLayer"),
        ],
        template: text(element, "Template"),
        description: text(element, "Description"),
        designator: text(element, "Designator"),
        tolerance: [tolerance("PlusTolerance"), tolerance("MinusTolerance")],
        pad_shape: whole(element, "TopShape").unwrap_or(0),
    })
}

/// Where the drawings from the side are, in the order of [`Part::sides`].
const SIDES: [&str; 4] = [
    "AssemblyDrawingsFront",
    "AssemblyDrawingsRight",
    "AssemblyDrawingsBack",
    "AssemblyDrawingsLeft",
];

/// What several bodies look like.
fn together<'a>(drawings: impl Iterator<Item = &'a Element<'a>>) -> Look {
    let mut all = Look::default();
    for one in drawings.map(look) {
        all.contours.extend(one.contours);
        all.details.extend(one.details);
        all.is_layered |= one.is_layered;
    }
    all
}

fn kind(element: &Element) -> PartKind {
    let list = |path: &str| element.at(path).into_iter().flat_map(Element::children);
    let body = |name: &'static str| {
        let bodies = list("Bodies");
        bodies.filter_map(move |b| b.at(name))
    };
    // Each body has one drawing from the side for every component.
    let side = |name: &'static str, place: usize| -> Look {
        together(body(name).filter_map(|all| all.children().nth(place)))
    };
    let part = |(place, part): (usize, &Element)| {
        let values = part
            .at("Parameters")
            .into_iter()
            .flat_map(Element::children);
        // There is one value for each variant. The first is that of the board.
        let mut parameters: Vec<(String, String)> = Vec::new();
        for value in values {
            let name = text(value, "ParameterName");
            if !parameters.iter().any(|(n, _)| *n == name) {
                parameters.push((name, text(value, "Value")));
            }
        }
        Some(Part {
            designator: text(part, "Designator"),
            comment: text(part, "Comment"),
            is_bottom: text(part, "BoardSide") == "Bottom",
            at: point(part, "Location")?,
            degrees: number(part, "Rotation").unwrap_or(0.0),
            unique_id: text(part, "UniqueId"),
            reference: text(part, "SourceLibReference"),
            parameters,
            sides: SIDES.map(|name| side(name, place)),
            names: ["DesignatorPosition", "AssemblyDrawingDesignatorPosition"].map(|name| {
                let name = part.at(name)?;
                let high = number(name, "Height").filter(|h| *h > 0.0)?;
                let turn = number(name, "Rotation").unwrap_or(0.0);
                Some((point(name, "Location")?, high, turn))
            }),
        })
    };
    let pad = |pad: &Element| {
        Some(Pad {
            name: text(pad, "Designator"),
            is_smd: text(pad, "PadType") == "Smd",
            at: point(pad, "CenterPoint")?,
            shape: shapes(pad.at("Geometry"))
                .into_iter()
                .next()
                .unwrap_or_default(),
        })
    };
    let above = together(body("AssemblyDrawingTop"));
    let bottom = number(element, "MinZ").unwrap_or(0.0);
    PartKind {
        name: text(element, "DisplayName"),
        id: text(element, "FootprintId"),
        assembly: contours(element.at("AssemblyDrawing")),
        silkscreen: contours(element.at("Silkscreen")),
        bodies: above.contours,
        details: above.details,
        is_layered: above.is_layered,
        pads: list("TopLayerPads").filter_map(pad).collect(),
        top: number(element, "Height").unwrap_or(0.0) + bottom,
        bottom,
        parts: list("Components").enumerate().filter_map(part).collect(),
    }
}

/// The columns of the layer stack that only go through, as they are called in the file.
const MORE: [&str; 11] = [
    "Process",
    "Manufacturer",
    "Frequency",
    "GlassTransTemp",
    "Comment",
    "Note",
    "Weight",
    "Description",
    "Constructions",
    "Solid",
    "Resin",
];

fn stack_row(layer: &Element) -> StackRow {
    StackRow {
        id: whole(layer, "Id").unwrap_or(0),
        name: text(layer, "Name"),
        material: text(layer, "Material"),
        thickness: number(layer, "Thickness").unwrap_or(0.0),
        goal: text(layer, "GoalType"),
        dielectric: whole(layer, "DielectricType").unwrap_or(0),
        constant: number(layer, "Dk").unwrap_or(0.0),
        loss: number(layer, "Df").unwrap_or(0.0),
        gerber: text(layer, "GerberExtension"),
        number: whole(layer, "ElectricalLayerNumber").unwrap_or(0),
        more: MORE.map(|n| (n.to_owned(), text(layer, n))).to_vec(),
    }
}

/// What the columns of a part are called, with its values.
fn values_of(part: &Element) -> Vec<(String, String)> {
    let all = part
        .at("NamedParameters/DisplayValues")
        .into_iter()
        .flat_map(Element::children);
    let value = |pair: &Element| {
        let own = text(pair, "m_Item1/SchematicParameter");
        let name = if own.is_empty() {
            text(pair, "m_Item1/BomColumnType")
        } else {
            own
        };
        (name, text(pair, "m_Item2"))
    };
    all.map(value).collect()
}

/// The parts list of older files, which only have the parts and by what they are to be sorted.
fn sorted_rows(information: &Element, options: &Element) -> Vec<BomRow> {
    let by = options.at("BomGroupPattern");
    let by = by.into_iter().flat_map(Element::children);
    let by = by.map(|c| text(c, "BomColumnType"));
    let by: Vec<String> = by.filter(|name| !name.is_empty()).collect();
    let mut groups: Vec<(Vec<String>, BomRow)> = Vec::new();
    let parts = information.at("BoardComponents");
    for part in parts.into_iter().flat_map(Element::children) {
        let names = ["Comment", "Description", "Pattern", "DesignItemId"];
        let values: Vec<_> = names.map(|n| (n.to_owned(), text(part, n))).into();
        let key: Vec<String> = by.iter().map(|name| text(part, name)).collect();
        let designator = text(part, "Designator");
        if let Some((_, row)) = groups.iter_mut().find(|(k, _)| *k == key) {
            row.designators.push(designator);
        } else {
            let row = BomRow {
                designators: vec![designator],
                values,
            };
            groups.push((key, row));
        }
    }
    let mut rows: Vec<BomRow> = groups.into_iter().map(|(_, row)| row).collect();
    for row in &mut rows {
        row.designators
            .sort_by_cached_key(|d| crate::compile::natural(d));
    }
    rows.sort_by_cached_key(|row| row.designators.first().map(|d| crate::compile::natural(d)));
    for (i, row) in rows.iter_mut().enumerate() {
        row.values.push(("Item".to_owned(), (i + 1).to_string()));
    }
    rows
}

fn bom_rows(information: &Element) -> Vec<BomRow> {
    // One list can have the parts that aren't fitted, and another not. The first has all that is needed here.
    let mut sets: Vec<_> = information
        .at("BomData2")
        .into_iter()
        .flat_map(Element::children)
        .collect();
    sets.sort_by_key(|set| text(set, "Options/ShowNotFitted") != "true");
    let groups = sets
        .first()
        .and_then(|set| set.at("Rows"))
        .into_iter()
        .flat_map(Element::children);
    let row = |group: &Element| {
        let parts: Vec<_> = group
            .at("Components")
            .into_iter()
            .flat_map(Element::children)
            .collect();
        let mut designators: Vec<String> = parts.iter().map(|p| text(p, "Designator")).collect();
        designators.sort_by_cached_key(|d| crate::compile::natural(d));
        let mut values = parts.first().map(|p| values_of(p)).unwrap_or_default();
        for (name, value) in parts.first().into_iter().flat_map(|p| {
            ["Comment", "Description", "Pattern", "DesignItemId"].map(|n| (n, text(p, n)))
        }) {
            if !values.iter().any(|(n, _)| n == name) {
                values.push((name.to_owned(), value));
            }
        }
        // The same column has two names. Only files of older versions go without the number.
        let line = parts.iter().map(|p| text(p, "LineNumber"));
        if let Some(line) = line.into_iter().find(|n| !n.is_empty()) {
            values.extend(["Line #", "Item"].map(|name| (name.to_owned(), line.clone())));
        }
        BomRow {
            designators,
            values,
        }
    };
    groups.map(row).collect()
}

fn art(element: &Element) -> Art {
    let layer = element.at("Layer");
    let on = |name: &str| layer.is_some_and(|l| flag(l, name));
    let things = element
        .at("Primitives")
        .into_iter()
        .flat_map(Element::children);
    Art {
        id: layer.and_then(|l| whole(l, "V7LayerId")).unwrap_or(0),
        name: layer.map(|l| text(l, "Name")).unwrap_or_default(),
        color: layer
            .and_then(|l| super::values::color(l, "Color"))
            .unwrap_or([0, 0, 0, 255]),
        thickness: layer.and_then(|l| number(l, "Thickness")).unwrap_or(0.0),
        is_copper: on("IsElectrical"),
        things: things
            .map(|thing| Drawn {
                kind: text(thing, "PrimitiveType"),
                in_component: flag(thing, "InComponent"),
                copper: shapes(thing.at("CopperItems")),
                gaps: ["CopperCutoutItems", "BoardHoleItems"]
                    .into_iter()
                    .flat_map(|name| shapes(thing.at(name)))
                    .collect(),
            })
            .collect(),
    }
}

/// The elements of a document that have facts, in the order in which [`Facts::read`] takes them.
pub const SOURCES: [&str; 7] = [
    "BoardAssemblyInformation",
    "BoardFabricationInformation",
    "BoardLayersGeometryInformation",
    "DrillTableInformation",
    "LayerStackInformation",
    "BillOfMaterialsInformation",
    "ParametersData",
];

impl BomRow {
    /// The number that callouts show for it.
    pub fn number(&self) -> Option<&str> {
        let mut all = self.values.iter();
        let found = all.find(|(name, _)| name == "Item");
        found.map(|(_, number)| number.as_str())
    }
}

impl Facts {
    /// How far the board itself reaches, without its parts.
    pub fn area_of_board(&self) -> [f64; 4] {
        around(self.outline.iter().copied()).unwrap_or(self.area)
    }

    /// What a variant leaves out. Names in square brackets stand for the board without any variant.
    pub fn without(&self, variant: &str) -> BTreeSet<String> {
        let own = self.variants.iter().find(|(name, _)| name == variant);
        // Older files don't say which one it is, but only have that one.
        let only = || {
            self.variants
                .first()
                .filter(|_| !variant.starts_with('[') && self.variants.len() == 1)
        };
        let found = own.or_else(only);
        found.map(|(_, gone)| gone.clone()).unwrap_or_default()
    }

    /// Reads what there is. Any part can be missing, because documents only have what their views need.
    pub fn read(part: impl Fn(&str) -> Option<Element<'static>>) -> Self {
        let mut facts = Self::default();
        let [
            assembly,
            fabrication,
            layers,
            drills,
            stack,
            bom,
            parameters,
        ] = SOURCES.map(|s| part(s).unwrap_or_else(|| leaf(s, "")));
        for source in [&fabrication, &assembly] {
            if let Some(outline) = source.at("BoardOutline/Segments") {
                facts.outline = segments(outline);
            }
            let cutouts = contours(source.at("Cutouts"));
            if !cutouts.is_empty() {
                facts.cutouts = cutouts.into_iter().map(|c| c.points).collect();
            }
        }
        facts.area = around(facts.outline.iter().copied()).unwrap_or_default();
        if let Some([x, y, w, h]) = rectangle(&assembly, "BoardBoundsTop") {
            facts.area = [x, y, x + w, y + h];
        }
        facts.thickness = number(&assembly, "BoardThickness").unwrap_or(0.0);
        facts.heights = [-facts.thickness, 0.0];
        // From the side, Y is where it begins at the top.
        if let Some([_, top, _, height]) = rectangle(&assembly, "BoardBoundsBack") {
            facts.heights = [top - height, top];
        }
        let list = |element: &Element<'static>, path: &str| -> Vec<Element<'static>> {
            let all = element.at(path).into_iter().flat_map(Element::children);
            all.cloned().collect()
        };
        facts.kinds = list(&assembly, "ComponentTypes").iter().map(kind).collect();
        let sources = [
            (&drills, "HolesV2"),
            (&stack, "HolesDatas"),
            (&assembly, "Holes"),
        ];
        let mut holes = sources.iter().map(|(element, path)| {
            list(element, path)
                .iter()
                .filter_map(hole)
                .collect::<Vec<_>>()
        });
        facts.holes = holes.find(|h| !h.is_empty()).unwrap_or_default();
        facts.art = list(&layers, "LayersGeometry").iter().map(art).collect();
        let first = stack
            .at("BoardLayerStackData")
            .and_then(|all| all.children().next());
        let rows = first
            .and_then(|s| s.at("Stack"))
            .into_iter()
            .flat_map(Element::children);
        facts.stack = rows.map(stack_row).collect();
        let pair = |p: &Element| Some([whole(p, "HightLayerV3")?, whole(p, "LowLayerV3")?]);
        facts.pairs = list(&stack, "LayerPairsData")
            .iter()
            .filter_map(pair)
            .collect();
        facts.bom = bom_rows(&bom);
        for variant in list(&bom, "Variants") {
            let changes = variant
                .at("Variations")
                .into_iter()
                .flat_map(Element::children);
            let gone = changes.filter(|v| text(v, "VariationKind").ends_with("NotFitted"));
            let gone = gone.map(|v| text(v, "Designator")).collect();
            facts.variants.push((text(&variant, "Name"), gone));
        }
        let options = part("DocumentOptions").unwrap_or_else(|| leaf("None", ""));
        let chosen = ["AssemblyVariantV2", "AssemblyVariant"].map(|n| text(&options, n));
        let chosen = chosen.into_iter().find(|n| !n.is_empty());
        facts.left_out = facts.without(&chosen.unwrap_or_default());
        if facts.bom.is_empty() {
            facts.bom = sorted_rows(&bom, &options);
        }
        let pictures = part("BoardProjectionInformation").unwrap_or_else(|| leaf("None", ""));
        facts.projections = projections(&pictures);
        let photos = list(&pictures, "RealisticBitmaps");
        facts.photos = photos.iter().filter_map(photo).collect();
        let lines = list(&stack, "TransmissionLineStructure/Lines");
        for own in list(&stack, "BoardLayerStackData") {
            let rings = own.at("Regions").into_iter().flat_map(Element::children);
            let rings = rings.filter_map(|r| r.at("m_Item2")).map(segments);
            let id = text(&own, "Id");
            facts.regions.extend(rings.map(|ring| (id.clone(), ring)));
        }
        facts.lines = lines.iter().map(transmission_line).collect();
        for source in ["PCBParametersV2", "PCBParameters", "ProjectParameters"] {
            let own = list(&parameters, source);
            facts
                .parameters
                .extend(own.iter().map(|p| (text(p, "Name"), text(p, "Value"))));
        }
        facts
    }
}
