//! What a drawing knows about its board. Each document has a copy, which *Import Changes* replaces, so that a drawing
//! stays as it is until somebody wants it to change.
//!
//! Positions are in 1/96 inch from the origin of the board. Heights start at the top side, and go up.

use std::collections::BTreeSet;

use altium_io::xml::Element;

use super::canvas::around;
use super::values::{At, flag, leaf, number, point, rectangle, text, whole};

/// Lines with a width, or the edge of something if that is 0.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contour {
    pub points: Vec<At>,
    pub width: f64,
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
    pub pads: Vec<Pad>,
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
    /// Its bodies from the front and from the right, as the width and the height of each point. They are turned
    /// already, but not at the place of the component.
    pub front: Vec<Contour>,
    pub right: Vec<Contour>,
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
    /// Designators of parts that the variant leaves out.
    pub left_out: BTreeSet<String>,
    /// What the project and the board say, by name.
    pub parameters: Vec<(String, String)>,
}

/// The points of a shape made of lines and arcs.
fn segments(element: &Element) -> Vec<At> {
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
            Some(curve) => points.extend(curve),
            None => points.extend(point(segment, "Point")),
        }
    }
    points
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

fn kind(element: &Element) -> PartKind {
    let list = |path: &str| element.at(path).into_iter().flat_map(Element::children);
    let body = |name: &'static str| {
        let bodies = list("Bodies");
        bodies.filter_map(move |b| b.at(name))
    };
    // Each body has one drawing from the side for every component.
    let side = |name: &'static str, place: usize| -> Vec<Contour> {
        let own = body(name).filter_map(|all| all.children().nth(place));
        own.flat_map(|drawing| contours(drawing.at("Contours")))
            .collect()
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
            front: side("AssemblyDrawingsFront", place),
            right: side("AssemblyDrawingsRight", place),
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
    PartKind {
        name: text(element, "DisplayName"),
        id: text(element, "FootprintId"),
        assembly: contours(element.at("AssemblyDrawing")),
        silkscreen: contours(element.at("Silkscreen")),
        bodies: body("AssemblyDrawingTop")
            .flat_map(|d| contours(d.at("Contours")))
            .collect(),
        pads: list("TopLayerPads").filter_map(pad).collect(),
        top: number(element, "Height").unwrap_or(0.0),
        bottom: number(element, "MinZ").unwrap_or(0.0),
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

impl Facts {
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
        for variant in list(&bom, "Variants").iter().take(1) {
            let changes = variant
                .at("Variations")
                .into_iter()
                .flat_map(Element::children);
            let gone = changes.filter(|v| text(v, "VariationKind").ends_with("NotFitted"));
            facts.left_out = gone.map(|v| text(v, "Designator")).collect();
        }
        for source in ["PCBParametersV2", "PCBParameters", "ProjectParameters"] {
            let own = list(&parameters, source);
            facts
                .parameters
                .extend(own.iter().map(|p| (text(p, "Name"), text(p, "Value"))));
        }
        facts
    }
}
