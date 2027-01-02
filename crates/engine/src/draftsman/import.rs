//! Brings a drawing up to date with its board: *Import Changes*.

use std::collections::{BTreeMap, BTreeSet};

use altium_io::xml::Element;

use super::canvas::around;
use super::facts::{
    BomRow, Contour, Curve, Edge, Facts, Hole, Pad, Part, PartKind, Projection, Shape, StackRow,
};
use super::plan::{element as planned, elements};
use super::values::{At, bounds, group, leaf, nil, paint, set, text, written, xy};
use super::{SOURCES, element, put};
use crate::edit::Transaction;
use crate::library::Outcomes;
use crate::{Netlist, Page, StackLayer, Variant};

/// Where the document has pictures of its board.
const PICTURES: &str = "BoardProjectionInformation";

/// What a board says now, with the parts and parameters of its project if it is in one.
pub fn facts_of(
    page: &Page,
    stack: &[StackLayer],
    netlist: Option<&Netlist>,
    variant: Option<&Variant>,
    sides: &[String],
) -> Option<Facts> {
    let mut facts = page.content.drawing(page, stack, variant, sides)?;
    let mut rows: BTreeMap<Vec<(String, String)>, Vec<String>> = BTreeMap::new();
    let listed = netlist.map(crate::parts_of).unwrap_or_default();
    let mut known: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for part in listed {
        let mut values = part.parameters;
        values.retain(|(name, _)| !name.eq_ignore_ascii_case("Comment"));
        values.push(("Comment".to_owned(), part.comment));
        known.insert(part.designator, values);
    }
    for kind in &mut facts.kinds {
        for part in &mut kind.parts {
            let own = known.get(&part.designator).cloned();
            // Without its project, a board only knows what its components were called.
            let mut values =
                own.unwrap_or_else(|| vec![("Comment".to_owned(), part.comment.clone())]);
            values.push(("Pattern".to_owned(), kind.name.clone()));
            values.push(("SourceLibReference".to_owned(), part.reference.clone()));
            values.sort();
            values.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
            if let Some((_, comment)) = values.iter().find(|(n, _)| n == "Comment") {
                part.comment.clone_from(comment);
            }
            part.parameters.clone_from(&values);
            rows.entry(values)
                .or_default()
                .push(part.designator.clone());
        }
    }
    let mut rows: Vec<BomRow> = rows
        .into_iter()
        .map(|(values, mut designators)| {
            designators.sort_by_cached_key(|d| crate::compile::natural(d));
            BomRow {
                designators,
                values,
            }
        })
        .collect();
    rows.sort_by_cached_key(|r| crate::compile::natural(r.designators.first().map_or("", |d| d)));
    facts.bom = rows;
    if let Some(netlist) = netlist {
        facts
            .parameters
            .extend(netlist.project_parameters.iter().cloned());
    }
    Some(facts)
}

/// Writes what is new about the board into the document. Objects on its pages stay, and are drawn with it.
pub fn update(transaction: &mut Transaction, facts: &Facts) -> Outcomes<()> {
    let old = Facts::read(|name| element(transaction.package, name));
    let facts = with_models(facts, &old);
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    for part in [
        assembly(&facts, &now),
        fabrication(&facts, &now),
        layers(&facts, &now),
        drills(&facts, &now),
        stack(&facts, &now),
        bom(&facts, &now),
        parameters(
            &facts,
            element(transaction.package, "ParametersData").as_ref(),
        ),
    ] {
        debug_assert!(SOURCES.contains(&&*part.name));
        put(transaction, &part);
    }
    if !facts.projections.is_empty() {
        let old = element(transaction.package, PICTURES);
        put(transaction, &pictures(old, &facts.projections));
    }
    Ok(())
}

/// The sides from which isometric views of a document show its board, each once.
pub fn sides_of(package: &altium_io::Package) -> Vec<String> {
    let pages = element(package, super::PAGES);
    let items = pages.iter().flat_map(Element::children);
    let items = items
        .filter_map(|p| p.at("Items"))
        .flat_map(Element::children);
    let views = items.filter(|i| super::draw::kind_of(i) == "BoardProjectionViewData");
    let sides: BTreeSet<String> = views.map(|v| text(v, "ViewSide")).collect();
    sides.into_iter().collect()
}

/// Puts views without hidden lines in the place of those from the same sides. Everything else stays: realistic
/// pictures, and the parts that Altium has drawn.
fn pictures(old: Option<Element<'static>>, all: &[Projection]) -> Element<'static> {
    const PAIR: &str = "KeyValuePairOfstringBoardAssemblyProjectionDataA8rmZfqX";
    // New documents have the element without anything in it.
    let old = old.filter(|o| o.at("ProjectionData").is_some());
    let mut made = old.unwrap_or_else(|| {
        planned(&format!(
            "{PICTURES}{{BoardOrigin{{X=0;Y=0}};ComponentProjections;LastUpdate=0001-01-01T00:00:00;MbaProjections~;\
             ProjectionData@generic;RealisticBitmaps}}"
        ))
    });
    let Some(list) = made.at_mut("ProjectionData") else {
        return made;
    };
    list.remove(|pair| all.iter().any(|p| text(pair, "key") == p.side));
    for one in all {
        let [l, b, r, t] = one.area;
        let bound = vec![
            size("Height", t - b),
            size("Width", r - l),
            size("X", l),
            size("Y", b),
        ];
        let mut pair = planned(&format!("a:{PAIR}{{a:key;a:value}}"));
        set(&mut pair, "key", &one.side);
        if let Some(value) = pair.at_mut("value") {
            value.push(group("Bound", bound));
            value.push(many("DrawingLines", one.lines.iter().map(drawing_line)));
        }
        list.push(pair);
    }
    made
}

/// What Altium has drawn after 3D models stays for the parts that are still the same. Boxes from a part without a model
/// don't, if there is one now.
fn with_models(new: &Facts, old: &Facts) -> Facts {
    let mut facts = new.clone();
    for kind in &mut facts.kinds {
        let Some(before) = old
            .kinds
            .iter()
            .find(|k| k.name == kind.name && !k.bodies.is_empty())
        else {
            continue;
        };
        let points =
            |bodies: &[Contour]| around(bodies.iter().flat_map(|c| c.points.iter().copied()));
        let (Some(a), Some(b)) = (points(&kind.bodies), points(&before.bodies)) else {
            continue;
        };
        if a.iter().zip(b).any(|(a, b)| (a - b).abs() > 1.0) {
            continue;
        }
        if before.details.is_empty() && !before.is_layered && !kind.details.is_empty() {
            continue;
        }
        kind.bodies.clone_from(&before.bodies);
        kind.details.clone_from(&before.details);
        for part in &mut kind.parts {
            let same = |p: &&Part| {
                let turned = (p.degrees - part.degrees).rem_euclid(360.0);
                p.is_bottom == part.is_bottom && (turned < 0.01 || turned > 359.99)
            };
            if let Some(before) = before
                .parts
                .iter()
                .find(same)
                .filter(|p| p.sides.iter().any(|s| !s.contours.is_empty()))
            {
                part.sides.clone_from(&before.sides);
            }
        }
    }
    facts
}

fn flag(name: &str, on: bool) -> Element<'static> {
    leaf(name, if on { "true" } else { "false" })
}

fn count(name: &str, number: i64) -> Element<'static> {
    leaf(name, &number.to_string())
}

fn size(name: &str, number: f64) -> Element<'static> {
    leaf(name, &written(number))
}

fn many(name: &str, all: impl Iterator<Item = Element<'static>>) -> Element<'static> {
    group(name, all.collect())
}

fn line_segment(p: At) -> Element<'static> {
    group(
        "Segment",
        vec![
            leaf("Angle1", "0"),
            leaf("Angle2", "0"),
            xy("Center", [0.0; 2]),
            leaf("Kind", "Line"),
            leaf("KindV2", "0"),
            xy("Point", p),
            leaf("Radius", "0"),
        ],
    )
}

fn segments(points: &[At]) -> Element<'static> {
    many("Segments", points.iter().map(|p| line_segment(*p)))
}

/// The same for what belongs to the board, with its arcs, so that dimensions can measure them.
fn round_segments(points: &[At]) -> Element<'static> {
    let arc = |curve: &Curve| {
        let [from, middle, to] = curve.ends.map(|p| {
            let [x, y] = [0, 1].map(|i| p[i] - curve.center[i]);
            y.atan2(x).to_degrees().rem_euclid(360.0)
        });
        // Its angles go counterclockwise, whichever way the outline goes.
        let goes_on = |a: f64, b: f64| (b - a).rem_euclid(360.0);
        let (low, high) = if goes_on(from, middle) < goes_on(middle, from) {
            (from, to)
        } else {
            (to, from)
        };
        let high = if high <= low { high + 360.0 } else { high };
        group(
            "Segment",
            vec![
                leaf("Angle1", &written(low)),
                leaf("Angle2", &written(high)),
                xy("Center", curve.center),
                leaf("Kind", "Arc"),
                leaf("KindV2", "1"),
                xy("Point", curve.ends[0]),
                leaf("Radius", &written(curve.radius)),
            ],
        )
    };
    let curves = super::facts::curves(points);
    let first = curves.first().map_or(0, |c| c.range[0]);
    let mut all = Vec::new();
    let mut i = first;
    while i < first + points.len() {
        if let Some(curve) = curves.iter().find(|c| c.range[0] == i) {
            all.push(arc(curve));
            // Where it ends, the next piece starts.
            i = curve.range[1];
            if i < first + points.len() {
                let is_start = curves.iter().any(|c| c.range[0] == i);
                if !is_start {
                    all.push(line_segment(points[i % points.len()]));
                    i += 1;
                }
            }
        } else {
            all.push(line_segment(points[i % points.len()]));
            i += 1;
        }
    }
    many("Segments", all.into_iter())
}

fn contour(contour: &Contour) -> Element<'static> {
    group(
        "Contour",
        vec![segments(&contour.points), size("Thickness", contour.width)],
    )
}

fn drawing_line([from, to]: &Edge) -> Element<'static> {
    group("DrawingLineData", vec![xy("End", *to), xy("Start", *from)])
}

/// The outline of a body, as it is for one direction.
fn projection(
    name: &str,
    contours: &[Contour],
    details: &[Edge],
    degrees: f64,
) -> Element<'static> {
    let one = |c: &Contour| {
        group(
            "Contour",
            vec![
                flag("IsSection", false),
                leaf("Offset", "0"),
                segments(&c.points),
            ],
        )
    };
    group(
        name,
        vec![
            leaf("ComponentRotationX", "0"),
            size("ComponentRotationZ", degrees),
            many("Contours", contours.iter().map(one)),
            many("DetailLines", details.iter().map(drawing_line)),
        ],
    )
}

/// A box with round corners: its middle, size, direction and radius.
fn uni((at, [width, height], way, radius): (At, At, At, f64)) -> Element<'static> {
    group(
        "Uni",
        vec![
            xy("Direction", way),
            xy("Location", at),
            size("Radius", radius),
            group("Size", vec![size("Height", height), size("Width", width)]),
        ],
    )
}

fn item(shape: &Shape) -> Element<'static> {
    let poly = |rings: &Vec<Vec<At>>| {
        let ring =
            |ring: &Vec<At>| many("ArrayOfPointData", ring.iter().map(|p| xy("PointData", *p)));
        group("Poly", vec![many("Contours", rings.iter().map(ring))])
    };
    // Lines are boxes as round as they can be, one for each side.
    let sides = shape.lines.iter().flat_map(|line| {
        line.points.windows(2).map(|ends| {
            let (from, to) = (ends[0], ends[1]);
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let long = dx.hypot(dy);
            let way = if long > 1e-9 {
                [dx / long, dy / long]
            } else {
                [1.0, 0.0]
            };
            let middle = [f64::midpoint(from[0], to[0]), f64::midpoint(from[1], to[1])];
            uni((
                middle,
                [long + line.width, line.width],
                way,
                line.width / 2.0,
            ))
        })
    });
    group(
        "PrimitiveItem",
        vec![
            Element::new("Arcs"),
            many("Polygons", shape.areas.iter().map(poly)),
            many("Unis", shape.boxes.iter().map(|b| uni(*b)).chain(sides)),
        ],
    )
}

fn ltrb(name: &str, [l, b, r, t]: [f64; 4]) -> Element<'static> {
    bounds(name, [l, b, r - l, t - b])
}

fn hole(hole: &Hole, name: &str) -> Element<'static> {
    let is_old = name == "Hole";
    let layer =
        |old: &str, new: &str, i: usize| count(if is_old { old } else { new }, hole.layer_ids[i]);
    let [more, less] = hole.tolerance;
    let mut parts = vec![
        layer("BottomLayer", "BottomLayerId", 1),
        leaf("BottomLayerName", &hole.layers[1]),
        count("BottomShape", hole.pad_shape),
        xy("CenterPoint", hole.at),
        leaf("Description", &hole.description),
        leaf("Designator", &hole.designator),
        group("Geometry", vec![item(&hole.shape)]),
        size("HoleSize", hole.size),
        leaf("HoleType", if hole.is_via { "Via" } else { "Pad" }),
        count("HoleTypeV2", hole.is_via.into()),
        flag("IsBackdrill", false),
        size("Lenght", hole.length),
        size("MinusTolerance", less.unwrap_or(0.0)),
        flag("MinusToleranceDefined", less.is_some()),
        leaf("ParentIndex", "-1"),
        flag("Plated", hole.is_plated),
        size("PlusTolerance", more.unwrap_or(0.0)),
        flag("PlusToleranceDefined", more.is_some()),
        nil("PreferredDrillSymbolCode"),
        nil("PrimitiveName"),
        size("Rotation", hole.degrees),
        count("StateHoleType", hole.kind),
        leaf("Template", &hole.template),
        layer("TopLayer", "TopLayerId", 0),
        leaf("TopLayerName", &hole.layers[0]),
        count("TopShape", hole.pad_shape),
    ];
    if is_old {
        let newer = [
            "IsBackdrill",
            "MinusToleranceDefined",
            "ParentIndex",
            "PlusToleranceDefined",
        ];
        parts.retain(|p| !newer.contains(&&*p.name));
    } else {
        // Altium has a symbol in mind for each hole here, and the ones of the document count.
        for part in &mut parts {
            if part.name == "PreferredDrillSymbolCode" {
                *part = leaf("PreferredDrillSymbolCode", "0");
            }
        }
        parts.push(leaf("ViaType", "1"));
    }
    group(name, parts)
}

fn pad(pad: &Pad) -> Element<'static> {
    group(
        "Pad",
        vec![
            xy("CenterPoint", pad.at),
            leaf("Designator", &pad.name),
            group("Geometry", vec![item(&pad.shape)]),
            leaf("PadType", if pad.is_smd { "Smd" } else { "ThroughHole" }),
        ],
    )
}

fn component(
    part: &Part,
    kind: &PartKind,
    id: usize,
    classes: &Element<'static>,
) -> Element<'static> {
    let place = super::placing(part);
    let points = kind
        .bodies
        .iter()
        .chain(&kind.assembly)
        .chain(&kind.silkscreen)
        .flat_map(|c| &c.points);
    let space = around(points.copied()).unwrap_or_default();
    let side = if part.is_bottom { "Bottom" } else { "Top" };
    let values = part.parameters.iter().map(|(name, value)| {
        let parts = vec![
            leaf("ParameterName", name),
            leaf("Value", value),
            leaf("VariantName", "Default"),
        ];
        group("ComponentParameterValue", parts)
    });
    group(
        "Component",
        vec![
            count("Id", id as i64),
            nil("AssemblyDrawingDesignatorPosition"),
            planned("AssemblyDrawingParameterPositions@system"),
            leaf("BoardSide", side),
            count("BoardSideV2", part.is_bottom.into()),
            nil("BodyBoundingBox"),
            ltrb("BoundingBox", place.bounds(space)),
            leaf("Comment", &part.comment),
            nil("CommentPosition"),
            classes.clone(),
            leaf("Designator", &part.designator),
            nil("DesignatorPosition"),
            leaf("LayerID", if part.is_bottom { "32" } else { "1" }),
            xy("Location", part.at),
            many("Parameters", values),
            size("Rotation", part.degrees),
            leaf("SourceLibReference", &part.reference),
            leaf("UniqueId", &part.unique_id),
        ],
    )
}

fn component_type(kind: &PartKind, number: &mut usize) -> Element<'static> {
    let mut next = || {
        *number += 1;
        count("Id", *number as i64 - 1)
    };
    let id = next();
    let space = |contours: &[Contour]| {
        around(contours.iter().flat_map(|c| c.points.iter().copied())).unwrap_or_default()
    };
    // All bodies of a kind are one here, with a drawing for each component.
    let sides = |name: &str, side: usize| {
        let look = |p: &Part| {
            let look = p.look(side);
            let name = "ComponentBodyProjectionData";
            projection(name, &look.contours, &look.details, p.degrees)
        };
        many(name, kind.parts.iter().map(look))
    };
    let body = group(
        "Body",
        vec![
            next(),
            projection("AssemblyDrawingTop", &kind.bodies, &kind.details, 0.0),
            sides("AssemblyDrawingsBack", 2),
            sides("AssemblyDrawingsFront", 0),
            sides("AssemblyDrawingsLeft", 3),
            sides("AssemblyDrawingsRight", 1),
            leaf("BoardSide", "Top"),
            leaf("BoardSideV2", "0"),
            leaf("BodyType", "Generic"),
            leaf("BodyTypeV2", "0"),
        ],
    );
    let has_bodies = !kind.bodies.is_empty();
    let copper = around(
        kind.pads
            .iter()
            .flat_map(|p| super::views::rings(&p.shape))
            .flatten(),
    );
    let classes = planned("ComponentClasses@arrays");
    let first = *number;
    *number += kind.parts.len();
    let parts = kind.parts.iter().enumerate();
    group(
        "ComponentType",
        vec![
            id,
            many("AssemblyDrawing", kind.assembly.iter().map(contour)),
            ltrb("AssemblyDrawingBoundingBox", space(&kind.assembly)),
            if has_bodies {
                group("Bodies", vec![body])
            } else {
                Element::new("Bodies")
            },
            ltrb("BodiesBoundingBox", space(&kind.bodies)),
            many(
                "BottomLayerPads",
                kind.pads.iter().filter(|p| !p.is_smd).map(pad),
            ),
            many(
                "Components",
                parts.map(|(i, p)| component(p, kind, first + i, &classes)),
            ),
            leaf("DisplayName", &kind.name),
            leaf("FootprintId", &kind.id),
            size("Height", kind.top - kind.bottom),
            size("MinZ", kind.bottom),
            leaf("ModelHash", ""),
            many("Silkscreen", kind.silkscreen.iter().map(contour)),
            ltrb("SilkscreenBoundingBox", space(&kind.silkscreen)),
            ltrb("TopCopperBoundingBox", copper.unwrap_or_default()),
            many("TopLayerPads", kind.pads.iter().map(pad)),
            flag("UseOcc", false),
        ],
    )
}

fn outline(facts: &Facts) -> [Element<'static>; 2] {
    let space = around(facts.outline.iter().copied()).unwrap_or_default();
    [
        group("BoardOutline", vec![round_segments(&facts.outline)]),
        ltrb("BoardOutlineBounds", space),
    ]
}

fn cutouts(facts: &Facts) -> Element<'static> {
    let all = facts.cutouts.iter().map(|ring| {
        let parts = vec![round_segments(ring), size("Thickness", 0.0)];
        group("Contour", parts)
    });
    many("Cutouts", all)
}

fn assembly(facts: &Facts, now: &str) -> Element<'static> {
    let [l, b, r, t] = facts.area;
    let [low, high] = facts.heights;
    let [outline, outer] = outline(facts);
    // From the sides, they are given by their upper edge.
    let side = |name: &str, x: f64, width: f64| bounds(name, [x, high, width, high - low]);
    let mut number = 1;
    group(
        "BoardAssemblyInformation",
        vec![
            leaf("Id", "0"),
            side("BoardBoundsBack", l, r - l),
            side("BoardBoundsRight", t, t - b),
            ltrb("BoardBoundsTop", facts.area),
            outline,
            outer,
            size("BoardThickness", facts.thickness),
            many(
                "ComponentTypes",
                facts.kinds.iter().map(|k| component_type(k, &mut number)),
            ),
            cutouts(facts),
            leaf("DefaultUiFilter", "BomItems"),
            leaf("DefaultUiFilterV2", "3"),
            many("Holes", facts.holes.iter().map(|h| hole(h, "Hole"))),
            leaf("LastUpdate", now),
            nil("LayersGeometry"),
            leaf("RouteToolPathLayerId", "0"),
            variants(facts),
        ],
    )
}

fn fabrication(facts: &Facts, now: &str) -> Element<'static> {
    let [outline, outer] = outline(facts);
    let parts = vec![
        leaf("Id", "0"),
        outline,
        outer,
        cutouts(facts),
        leaf("LastUpdate", now),
        nil("LayersGeometry"),
    ];
    group("BoardFabricationInformation", parts)
}

fn layers(facts: &Facts, now: &str) -> Element<'static> {
    let layers = facts.art.iter().map(|art| {
        let is = |ids: std::ops::RangeInclusive<i64>| ids.contains(&art.id);
        let things = art.things.iter().map(|thing| {
            let kind = [
                ("Arc", 0),
                ("Pad", 2),
                ("Poly", 3),
                ("Region", 4),
                ("Text", 5),
                ("Track", 6),
            ];
            let code = kind
                .iter()
                .find(|(n, _)| *n == thing.kind)
                .map_or(4, |(_, c)| *c);
            group(
                "Primitive",
                vec![
                    Element::new("BoardHoleItems"),
                    many("CopperCutoutItems", thing.gaps.iter().map(item)),
                    many("CopperItems", thing.copper.iter().map(item)),
                    flag("InComponent", thing.in_component),
                    leaf("PrimitiveType", &thing.kind),
                    count("PrimitiveTypeV2", code),
                ],
            )
        });
        group(
            "BoardLayerPrimitivesGeometry",
            vec![
                group(
                    "Layer",
                    vec![
                        paint("Color", art.color),
                        flag("IsElectrical", art.is_copper),
                        flag("IsMechanical", art.id >= 57),
                        flag("IsOverlay", is(33..=34)),
                        flag("IsPasteMask", is(35..=36)),
                        flag("IsSolderMask", is(37..=38)),
                        flag("MaskInverted", false),
                        leaf("Name", &art.name),
                        size("Thickness", art.thickness),
                        count("V6LayerId", art.id),
                        count("V7LayerId", art.id),
                    ],
                ),
                many("Primitives", things),
            ],
        )
    });
    let layers = many("LayersGeometry", layers);
    group(
        "BoardLayersGeometryInformation",
        vec![leaf("Id", "0"), leaf("LastUpdate", now), layers],
    )
}

fn drills(facts: &Facts, now: &str) -> Element<'static> {
    group(
        "DrillTableInformation",
        vec![
            leaf("Id", "0"),
            nil("Holes"),
            many(
                "HolesV2",
                facts.holes.iter().map(|h| hole(h, "LayerStackHole")),
            ),
            leaf("LastUpdate", now),
            leaf("Version", "1"),
        ],
    )
}

/// Names the only layer stack that drawings have here. Rigid-flex boards have more, which are one here.
const STACK: &str = "{00000000-0000-0000-0000-000000000001}";

fn stack(facts: &Facts, now: &str) -> Element<'static> {
    let codes = [
        ("Dielectric", 0),
        ("Signal", 1),
        ("InternalPlane", 2),
        ("PasteMask", 3),
        ("SolderMask", 5),
        ("Legend", 7),
        ("Other", 16),
    ];
    let row = |(i, row): (usize, &StackRow)| {
        let more = |name: &str| {
            let own = row
                .more
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone());
            leaf(name, &own.unwrap_or_default())
        };
        let code = codes
            .iter()
            .find(|(n, _)| *n == row.goal)
            .map_or(16, |(_, c)| *c);
        let color = facts
            .art
            .iter()
            .find(|a| a.id == row.id)
            .map_or([188, 227, 215, 255], |a| a.color);
        group(
            "StackLayerBoardLayerData",
            vec![
                paint("Color", color),
                more("Comment"),
                more("Constructions"),
                more("Description"),
                size("Df", row.loss),
                count("DielectricType", row.dielectric),
                size("Dk", row.constant),
                count("ElectricalLayerNumber", row.number),
                more("Frequency"),
                leaf("GerberExtension", &row.gerber),
                more("GlassTransTemp"),
                leaf("GoalType", &row.goal),
                count("GoalTypeV2", code),
                count("Id", row.id),
                count("IdInBoard", row.id),
                leaf("Key", &format!("{{00000000-0000-0000-0001-{:012}}}", i + 1)),
                count("LayerType", row.id),
                more("Manufacturer"),
                leaf("Material", &row.material),
                leaf("Name", &row.name),
                more("Note"),
                more("Process"),
                more("Resin"),
                more("Solid"),
                size("Thickness", row.thickness),
                more("Weight"),
                leaf("ZBottom", "0"),
                leaf("ZTop", "0"),
            ],
        )
    };
    let rows: Vec<_> = facts.stack.iter().enumerate().map(row).collect();
    let mut regions =
        planned("Regions@system{a:TupleOfstringArrayOfSegmentA8rmZfqX{a:m_Item1=Board;a:m_Item2}}");
    if let Some(shape) = regions.at_mut("TupleOfstringArrayOfSegmentA8rmZfqX/m_Item2") {
        let ring = round_segments(&facts.outline);
        ring.children().for_each(|s| shape.push(s.clone()));
    }
    let board = group(
        "BoardLayerStack",
        vec![
            leaf("Id", STACK),
            flag("IsFlex", false),
            leaf("Name", "Board Layer Stack"),
            regions,
            group("Stack", rows.clone()),
        ],
    );
    let pair = |[high, low]: &[i64; 2]| {
        planned(&format!(
            "LayerPairsData{{HightLayer={high};HightLayerV3={high};IsBackDrill=false;Kind=0;\
             LayerStackGuids@arrays{{a:string}};LayerStackIds@arrays{{a:string=Board Layer Stack}};LowLayer={low};\
             LowLayerV3={low};Version=3}}"
        ))
    };
    let mut pairs = many("LayerPairsData", facts.pairs.iter().map(pair));
    for pair in pairs.children_mut() {
        if let Some(own) = pair.at_mut("LayerStackGuids/string") {
            own.set_text(STACK);
        }
    }
    let mut all = planned(
        "LayerStack@system{a:TupleOfstringArrayOfStackLayerBoardLayerDataA8rmZfqX{a:m_Item1=Board Layer Stack;a:m_Item2}}",
    );
    if let Some(own) = all.at_mut("TupleOfstringArrayOfStackLayerBoardLayerDataA8rmZfqX/m_Item2") {
        rows.into_iter().for_each(|r| own.push(r));
    }
    group(
        "LayerStackInformation",
        vec![
            leaf("Id", "0"),
            group("BoardLayerStackData", vec![board]),
            nil("Holes"),
            many(
                "HolesDatas",
                facts.holes.iter().map(|h| hole(h, "LayerStackHole")),
            ),
            leaf("LastUpdate", now),
            planned("LayerPairs@system~"),
            pairs,
            all,
            planned("TransmissionLineStructure{Lines}"),
            leaf("Version", "2"),
        ],
    )
}

/// The values of a part, or of a row of the list, by what their columns are called.
fn named(values: &[(String, String)], designator: &str, quantity: usize) -> Element<'static> {
    let number = quantity.to_string();
    let first = [("Quantity", number.as_str()), ("Designator", designator)];
    let all = first
        .into_iter()
        .chain(values.iter().map(|(n, v)| (n.as_str(), v.as_str())));
    let value = |(name, value): (&str, &str)| {
        // The name, its number, the kind of value, and where it is from.
        let (column, code, kind, source, from) = match name {
            "Quantity" => (name, 3, 2, "psBOM", 7),
            "Designator" => (name, 2, 0, "psSCH", 0),
            "Comment" => (name, 4, 0, "psSCH", 0),
            "Description" => (name, 5, 0, "psSCH", 0),
            "Pattern" => (name, 1, 0, "psSCH", 0),
            "SourceLibReference" => (name, 18, 0, "psSCH", 0),
            _ => ("Parameters", 31, 0, "psSCH", 0),
        };
        let own = if column == "Parameters" { name } else { "" };
        let item = group(
            "a:m_Item1",
            vec![
                leaf("BomColumnType", column),
                count("BomColumnTypeV2", code),
                count("DataType", kind),
                leaf("ParameterSource", source),
                count("ParameterSourceV2", from),
                leaf("SchematicParameter", own),
            ],
        );
        group(
            "a:TupleOfBomColumnstringWwj0USu5",
            vec![item, leaf("a:m_Item2", value)],
        )
    };
    let mut shown = planned("DisplayValues@system");
    all.map(value).for_each(|v| shown.push(v));
    group("NamedParameters", vec![shown])
}

fn board_component(
    row: &BomRow,
    designator: &str,
    part: Option<&(&PartKind, &Part)>,
) -> Element<'static> {
    let value = |name: &str| {
        let own = row.values.iter().find(|(n, _)| n == name);
        own.map(|(_, v)| v.as_str()).unwrap_or_default()
    };
    let is_bottom = part.is_some_and(|(_, p)| p.is_bottom);
    let side = if is_bottom { "Bottom" } else { "Top" };
    let id = part.map(|(_, p)| p.unique_id.clone()).unwrap_or_default();
    let mut made = many("BoardComponent", elements(
        "Comment;ComponentKind=Standard;ComponentKindV2=0;DefaultPcb3DModel;Description;DesignItemId;Designator;\
         Flipped=false;FootprintConfiguration~;FootprintDescription~;FpgaDisplayMode=None;FpgaDisplayModeV2=0;\
         GroupNum=0;Height=0;Id;IsBga=false;IsConfigurableFootPrint=false;ItemGuid~;LineNumber~;Location{X=0;Y=0};\
         NamedParameters;Pattern;Pins;RevisionGuid~;Rotation=0;Side;SideV2;SideV3;SourceComponentLibrary~;\
         SourceDesignator~;SourceFootprintLibrary~;SourceHierarchicalPath~;SourceLibReference;SourceUniqueId;\
         VaultGuid~",
    ).into_iter());
    let pins = part.map_or(0, |(k, _)| k.pads.len()).to_string();
    for (name, value) in [
        ("Comment", value("Comment")),
        ("Description", value("Description")),
        ("DesignItemId", value("SourceLibReference")),
        ("Designator", designator),
        ("Id", &id),
        ("Pattern", value("Pattern")),
        ("Pins", &pins),
        ("Side", side),
        ("SideV2", side),
        ("SideV3", if is_bottom { "1" } else { "0" }),
        ("SourceLibReference", value("SourceLibReference")),
    ] {
        super::values::set(&mut made, name, value);
    }
    if let Some(own) = made.at_mut("NamedParameters") {
        *own = named(&row.values, designator, 1);
    }
    made
}

/// The components that aren't fitted.
fn variants(facts: &Facts) -> Element<'static> {
    let gone = facts.left_out.iter().map(|designator| {
        let parts = "Footprint~;Parameters@system~;VariationKind=eVariation_NotFitted";
        let first = vec![leaf("Designator", designator)];
        many("Variation", first.into_iter().chain(elements(parts)))
    });
    let variant = group(
        "Variation",
        vec![leaf("Name", "Default"), many("Variations", gone)],
    );
    group("Variants", vec![variant])
}

fn bom(facts: &Facts, now: &str) -> Element<'static> {
    let places = facts
        .kinds
        .iter()
        .flat_map(|k| k.parts.iter().map(move |p| (k, p)));
    let places: BTreeMap<&str, (&PartKind, &Part)> = places
        .map(|(k, p)| (p.designator.as_str(), (k, p)))
        .collect();
    let components = |row: &BomRow| -> Vec<Element<'static>> {
        let all = row.designators.iter();
        all.map(|d| board_component(row, d, places.get(d.as_str())))
            .collect()
    };
    let all: Vec<_> = facts.bom.iter().flat_map(components).collect();
    let written = |row: &BomRow| {
        let names = row.designators.join(", ");
        let values = named(&row.values, &names, row.designators.len());
        group(
            "BomGroup",
            vec![group("Components", components(row)), values],
        )
    };
    let set = |shows_all: bool| {
        let rows = facts.bom.iter().filter_map(|row| {
            let mut row = row.clone();
            row.designators
                .retain(|d| shows_all || !facts.left_out.contains(d));
            (!row.designators.is_empty()).then(|| written(&row))
        });
        group(
            "BomDataSet",
            vec![
                Element::new("ColumnsAliases"),
                planned("CustomColumns@arrays"),
                planned(&format!(
                    "Options{{DataSource=Plate;DataSourceV2=0;ShowNotFitted={shows_all};Variant=Default;VariantV2=Default;\
                 ViewMode=Base}}"
                )),
                many("Rows", rows),
            ],
        )
    };
    let mut sets = vec![set(false)];
    if !facts.left_out.is_empty() {
        sets.push(set(true));
    }
    group(
        "BillOfMaterialsInformation",
        vec![
            leaf("Id", "0"),
            nil("ActiveBomComponents"),
            group("BoardComponents", all.clone()),
            planned("BomData@system~"),
            group("BomData2", sets),
            leaf("LastUpdate", now),
            group("ProjectComponents", all),
            variants(facts),
        ],
    )
}

/// Counts and sizes of the board are new, and the rest stays.
fn parameters(facts: &Facts, old: Option<&Element<'static>>) -> Element<'static> {
    let (sizes, others): (Vec<_>, Vec<_>) = facts
        .parameters
        .iter()
        .partition(|(n, _)| n.starts_with("Board"));
    let (counts, project): (Vec<_>, Vec<_>) = others.into_iter().partition(|(n, _)| {
        n.ends_with("_Count") || n.starts_with("Pcb_File") || n == "VariantName"
    });
    let one = |(name, value): &(String, String), is_new: bool| {
        let version = match is_new {
            true => "Version@system{a:_Build=-1;a:_Major=20;a:_Minor=1;a:_Revision=-1}",
            false => "Version@system~",
        };
        group(
            "DrawingDocumentParameterData",
            vec![leaf("Name", name), leaf("Value", value), planned(version)],
        )
    };
    let list = |name: &str, own: Vec<&(String, String)>, is_new: bool| {
        let before = old
            .and_then(|o| o.at(name))
            .into_iter()
            .flat_map(Element::children);
        let kept = before.filter(|p| {
            let name = text(p, "Name");
            // Where a board was says who made it, and is of no use elsewhere.
            name != "Pcb_File_Name" && !own.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name))
        });
        let kept: Vec<_> = kept.cloned().collect();
        many(name, own.iter().map(|p| one(p, is_new)).chain(kept))
    };
    group(
        "ParametersData",
        vec![
            leaf("LastUpdate", "0001-01-01T00:00:00"),
            list("PCBParameters", counts, false),
            list("PCBParametersV2", sizes, true),
            list("ProjectParameters", project, false),
        ],
    )
}
