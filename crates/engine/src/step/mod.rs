//! Reads the shapes in STEP files, which is how boards keep the 3D models of parts.
//!
//! Only what is needed to draw them: solids and surfaces, how assemblies are put together, units and colors.
//! `records` takes the text apart, `curves` and `surfaces` know the shapes, and `faces` makes triangles.

mod curves;
mod faces;
mod records;
mod space;
mod spline;
mod surfaces;
pub mod write;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use curves::Geometry;
use faces::Corner;
use records::{Record, Records, Value};
pub use space::{Frame, Point, cross, dot, minus, unit};

/// Triangles of one color. Positions are in mils.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Patch {
    /// Red, green, blue and opacity, as in the file, if it says.
    pub color: Option<[u8; 4]>,
    /// Three for each triangle, counterclockwise as seen from outside.
    pub points: Vec<[f32; 3]>,
    /// Which way the surface looks at each of them.
    pub normals: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub patches: Vec<Patch>,
    /// How many faces there are, and how many of them couldn't be drawn.
    pub faces: usize,
    pub missing: usize,
}

const MILS_IN_MM: f64 = 1.0 / 0.0254;
/// How far a drawing may be from the real shape, in millimeters.
const TOLERANCE: f64 = 0.01;
/// An assembly in an assembly, and so on.
const DEEPEST: usize = 24;
/// More copies of parts than any model has.
const MOST_PARTS: usize = 20_000;
/// Steps through assemblies, also those that have no part in them.
const MOST_STEPS: usize = 200_000;
/// Triangles of a whole model. More take longer to draw than anyone waits, and could fill the memory.
const MOST_TRIANGLES: usize = 8_000_000;
/// Records from a surface to its color. Real ones have about ten.
const MOST_IN_STYLE: usize = 200;
/// Points around a face, and those around all faces. A file can name the same edge again and again.
const MOST_IN_FACE: usize = 1_000_000;
const MOST_POINTS: usize = 50_000_000;
/// Steps from a solid to its shells. Real ones have a few.
const MOST_TO_SHELLS: usize = 100_000;

/// Reads a model. `None` if there is nothing to draw in it.
pub fn read(text: &[u8]) -> Option<Model> {
    let records = Records::read(text);
    let units = Units::read(&records);
    let geometry = Geometry {
        records,
        tolerance: TOLERANCE / units.length,
        angle: units.angle,
    };
    let mut reader = Reader {
        units_of: Units::by_shape(&geometry.records, units),
        units,
        colors: colors(&geometry.records),
        geometry,
        edges: HashMap::new(),
        solids: HashMap::new(),
        model: Model::default(),
        parts: 0,
        steps: 0,
        triangles: 0,
        patch_of: HashMap::new(),
        points: 0,
    };
    reader.assemble();
    let mut model = reader.model;
    model.patches.retain(|p| !p.points.is_empty());
    (!model.patches.is_empty()).then_some(model)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Units {
    /// Millimeters in one unit.
    length: f64,
    /// Radians in one unit.
    angle: f64,
}

impl Units {
    /// Those that a file has first.
    fn read(records: &Records) -> Self {
        let contexts = records.with(&["GLOBAL_UNIT_ASSIGNED_CONTEXT"]);
        let first = contexts.first().map(|(_, context)| context);
        first.map_or(Self::PLAIN, |context| Self::of(records, context))
    }

    /// Millimeters and radians.
    const PLAIN: Self = Self {
        length: 1.0,
        angle: 1.0,
    };

    /// Those of each shape. A file that was put together from others can have several, and each of its shapes
    /// says which ones it is in.
    fn by_shape(records: &Records, usual: Self) -> HashMap<u32, Self> {
        let mut known: HashMap<u32, Self> = HashMap::new();
        let shapes = records.with(&SHAPES);
        let units = shapes.iter().filter_map(|(id, shape)| {
            let context = shape.value(2).reference()?;
            let units = *known.entry(context).or_insert_with(|| {
                let context = records.get(context);
                let context = context.filter(|c| c.part("GLOBAL_UNIT_ASSIGNED_CONTEXT").is_some());
                context.map_or(usual, |context| Self::of(records, &context))
            });
            Some((*id, units))
        });
        units.collect()
    }

    fn of(records: &Records, context: &Record) -> Self {
        let mut units = Self::PLAIN;
        let used = context.part("GLOBAL_UNIT_ASSIGNED_CONTEXT");
        for id in used
            .iter()
            .flat_map(|u| u.first())
            .flat_map(Value::references)
        {
            let Some(unit) = records.get(id) else {
                continue;
            };
            let size = size_of(records, &unit, 0);
            if let (true, Some(size)) = (unit.part("LENGTH_UNIT").is_some(), size) {
                units.length = size * 1000.0;
            } else if let (true, Some(size)) = (unit.part("PLANE_ANGLE_UNIT").is_some(), size) {
                units.angle = size;
            }
        }
        units
    }
}

/// Meters or radians in a unit.
fn size_of(records: &Records, unit: &Record, depth: usize) -> Option<f64> {
    if let Some(si) = unit.part("SI_UNIT") {
        return Some(match si.first() {
            Some(Value::Word("MILLI")) => 1e-3,
            Some(Value::Word("CENTI")) => 1e-2,
            Some(Value::Word("DECI")) => 1e-1,
            Some(Value::Word("MICRO")) => 1e-6,
            Some(Value::Word("KILO")) => 1e3,
            _ => 1.0,
        });
    }
    // Such as an inch, which is 25.4 of another unit.
    let measure = records.get(unit.part("CONVERSION_BASED_UNIT")?.get(1)?.reference()?)?;
    let times = measure
        .value(0)
        .number()
        .filter(|t| *t > 0.0 && t.is_finite())?;
    let other = records.get(measure.value(1).reference()?)?;
    (depth < 4)
        .then(|| size_of(records, &other, depth + 1))?
        .map(|size| size * times)
}

/// The colors of solids and faces, with their opacity.
fn colors(records: &Records) -> HashMap<u32, [u8; 4]> {
    let styled = records.with(&["STYLED_ITEM", "OVER_RIDING_STYLED_ITEM"]);
    let color = |r: &Record| {
        let [red, green, blue] = color_in(records, r.value(1), &mut HashSet::new())?;
        let clear = transparency_in(records, r.value(1), &mut HashSet::new()).unwrap_or(0.0);
        // Some programs say that everything is invisible: 1 where they mean 0.
        let is_clear = clear > 0.0 && clear < 1.0;
        let opacity = if is_clear { 1.0 - clear } else { 1.0 };
        let opacity = (opacity * 255.0).round().max(1.0) as u8;
        Some((r.value(2).reference()?, [red, green, blue, opacity]))
    };
    styled.iter().filter_map(|(_, r)| color(r)).collect()
}

/// How much can be seen through a surface with a style.
fn transparency_in(records: &Records, value: &Value, seen: &mut HashSet<u32>) -> Option<f64> {
    if let Value::List(list) = value {
        let mut values = list.iter();
        return values.find_map(|v| transparency_in(records, v, seen));
    }
    let id = value.reference()?;
    // Records can name each other in circles. A style is never this large.
    if seen.len() >= MOST_IN_STYLE || !seen.insert(id) {
        return None;
    }
    let record = records.get(id)?;
    match record.name() {
        "SURFACE_STYLE_TRANSPARENT" => record.value(0).number(),
        "COLOUR_RGB" | "CURVE_STYLE" | "POINT_STYLE" => None,
        _ => {
            let mut values = record.values().iter();
            values.find_map(|v| transparency_in(records, v, seen))
        }
    }
}

/// The first color of a surface in a style, which is several records away.
fn color_in(records: &Records, value: &Value, seen: &mut HashSet<u32>) -> Option<[u8; 3]> {
    if let Value::List(list) = value {
        return list.iter().find_map(|v| color_in(records, v, seen));
    }
    let id = value.reference()?;
    // Records can name each other in circles. A style is never this large.
    if seen.len() >= MOST_IN_STYLE || !seen.insert(id) {
        return None;
    }
    let record = records.get(id)?;
    match record.name() {
        "COLOUR_RGB" => {
            let part = |i: usize| Some((record.value(i).number()?.clamp(0.0, 1.0) * 255.0) as u8);
            Some([part(1)?, part(2)?, part(3)?])
        }
        // Their names are texts, which aren't read. There are hardly any.
        "DRAUGHTING_PRE_DEFINED_COLOUR" | "CURVE_STYLE" | "POINT_STYLE" => None,
        _ => {
            let mut values = record.values().iter();
            values.find_map(|v| color_in(records, v, seen))
        }
    }
}

/// Triangles of a solid, by their color, in the units of the file.
type Drawn = Vec<(Option<[u8; 4]>, Vec<[Corner; 3]>)>;

struct Reader<'a> {
    geometry: Geometry<'a>,
    colors: HashMap<u32, [u8; 4]>,
    /// The points of each edge, for the faces on both sides of it.
    edges: HashMap<u32, Option<Rc<Vec<Point>>>>,
    solids: HashMap<u32, Rc<Drawn>>,
    model: Model,
    /// Of shapes that say nothing else, and those of each shape.
    units: Units,
    units_of: HashMap<u32, Units>,
    parts: usize,
    steps: usize,
    /// Those that were worked out, and those that were placed.
    triangles: usize,
    /// The place of each color among the patches.
    patch_of: HashMap<Option<[u8; 4]>, usize>,
    /// Points around faces so far.
    points: usize,
}

/// What belongs together without being moved, and what it is put together from.
#[derive(Default)]
struct Group {
    items: Vec<(u32, Units)>,
    parts: Vec<(usize, Frame)>,
}

const SHAPES: [&str; 5] = [
    "SHAPE_REPRESENTATION",
    "ADVANCED_BREP_SHAPE_REPRESENTATION",
    "FACETED_BREP_SHAPE_REPRESENTATION",
    "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
    "GEOMETRICALLY_BOUNDED_SURFACE_SHAPE_REPRESENTATION",
];

const SOLIDS: [&str; 5] = [
    "MANIFOLD_SOLID_BREP",
    "BREP_WITH_VOIDS",
    "FACETED_BREP",
    "SHELL_BASED_SURFACE_MODEL",
    "MAPPED_ITEM",
];

impl Reader<'_> {
    fn assemble(&mut self) {
        let records = &self.geometry.records;
        let shapes = records.with(&SHAPES);
        let mut group_of: HashMap<u32, usize> = HashMap::new();
        for (id, _) in &shapes {
            group_of.insert(*id, group_of.len());
        }
        let links = records.with(&["SHAPE_REPRESENTATION_RELATIONSHIP"]);
        let mut placed = Vec::new();
        // For each group the one that it was added to, which is itself at first.
        let mut joined: Vec<usize> = (0..shapes.len()).collect();
        fn whole(joined: &mut [usize], mut group: usize) -> usize {
            while joined[group] != group {
                // Each time the way gets shorter.
                joined[group] = joined[joined[group]];
                group = joined[group];
            }
            group
        }
        for (id, link) in &links {
            let shape = link.part("REPRESENTATION_RELATIONSHIP");
            let values = shape.unwrap_or(link.values());
            let pair = [2, 3].map(|i| values.get(i).and_then(Value::reference));
            let [Some(one), Some(other)] = pair else {
                continue;
            };
            let transform = link.part("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION");
            if let Some(transform) = transform.and_then(|t| t.first()?.reference()) {
                placed.push((*id, one, other, transform));
            } else if let (Some(&a), Some(&b)) = (group_of.get(&one), group_of.get(&other)) {
                // Two descriptions of the same thing.
                let [a, b] = [a, b].map(|g| whole(&mut joined, g));
                joined[b] = a;
            }
        }
        for group in group_of.values_mut() {
            *group = whole(&mut joined, *group);
        }
        let mut groups: HashMap<usize, Group> = HashMap::new();
        let mut known = HashSet::new();
        for (id, shape) in &shapes {
            let group = groups.entry(group_of[id]).or_default();
            let units = self.units_in(*id);
            let items = shape.value(1).references().filter(|i| known.insert(*i));
            group.items.extend(items.map(|item| (item, units)));
        }
        let children = self.children();
        let mut inner = HashSet::new();
        for (link, one, other, transform) in placed {
            let Some((from, to)) = self.moves(transform, self.units_in(one), self.units_in(other))
            else {
                continue;
            };
            let (Some(&a), Some(&b)) = (group_of.get(&one), group_of.get(&other)) else {
                continue;
            };
            let up = to.holding(&from.inverse());
            // The first is usually the part, but the assembly says for sure.
            let is_first = children
                .get(&link)
                .is_none_or(|child| group_of.get(child) != Some(&b));
            let (child, parent, frame) = if is_first {
                (a, b, up)
            } else {
                (b, a, up.inverse())
            };
            if child != parent {
                groups.entry(parent).or_default().parts.push((child, frame));
                inner.insert(child);
            }
        }
        let mut tops: Vec<_> = groups
            .keys()
            .copied()
            .filter(|g| !inner.contains(g))
            .collect();
        tops.sort_unstable();
        for top in tops {
            self.place(&groups, &group_of, top, Frame::HOME, 0);
        }
        if self.parts == 0 {
            // Solids that no shape speaks of.
            for (id, _) in self.geometry.records.with(&SOLIDS[..4]) {
                self.add(id, Frame::HOME, self.units);
            }
        }
    }

    /// The part of each link between a part and an assembly, as the structure of the product says.
    fn children(&self) -> HashMap<u32, u32> {
        let records = &self.geometry.records;
        let shown = records.with(&["SHAPE_DEFINITION_REPRESENTATION"]);
        let definition = |value: &Value| records.get(value.reference()?)?.value(2).reference();
        let shape_of: HashMap<u32, u32> = shown
            .iter()
            .filter_map(|(_, r)| Some((definition(r.value(0))?, r.value(1).reference()?)))
            .collect();
        let uses = records.with(&["CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"]);
        let child = |r: &Record| {
            let use_ = records.get(definition(r.value(1))?)?;
            let part = use_.value(4).reference()?;
            Some((r.value(0).reference()?, *shape_of.get(&part)?))
        };
        uses.iter().filter_map(|(_, r)| child(r)).collect()
    }

    fn units_in(&self, shape: u32) -> Units {
        self.units_of.get(&shape).copied().unwrap_or(self.units)
    }

    /// Axes with their place in millimeters.
    fn frame(&self, value: &Value, units: Units) -> Option<Frame> {
        let frame = self.geometry.frame(value)?;
        Some(Frame {
            at: frame.at.map(|v| v * units.length),
            ..frame
        })
    }

    /// Two axes that a transformation puts on each other. Each is in the units of its own shape.
    fn moves(&self, transform: u32, one: Units, other: Units) -> Option<(Frame, Frame)> {
        let record = self.geometry.records.get(transform)?;
        let frame = |i: usize, units: Units| self.frame(record.value(i), units);
        (record.name() == "ITEM_DEFINED_TRANSFORMATION")
            .then(|| Some((frame(2, one)?, frame(3, other)?)))?
    }

    fn place(
        &mut self,
        groups: &HashMap<usize, Group>,
        group_of: &HashMap<u32, usize>,
        group: usize,
        at: Frame,
        depth: usize,
    ) {
        let Some(found) = groups.get(&group) else {
            return;
        };
        self.steps += 1;
        if depth > DEEPEST || self.parts > MOST_PARTS || self.steps > MOST_STEPS {
            return;
        }
        for (item, units) in &found.items {
            let Some(record) = self.geometry.records.get(*item) else {
                continue;
            };
            if record.name() != "MAPPED_ITEM" {
                if SOLIDS.contains(&record.name()) {
                    self.add(*item, at, *units);
                }
                continue;
            }
            // A copy of another shape, at another place.
            let copy = || {
                let map = self.geometry.records.get(record.value(1).reference()?)?;
                let shape = map.value(1).reference()?;
                let from = self.frame(map.value(0), self.units_in(shape))?;
                let to = self.frame(record.value(2), *units)?;
                Some((shape, to.holding(&from.inverse())))
            };
            if let Some((shape, frame)) = copy()
                && let Some(&other) = group_of.get(&shape)
            {
                self.place(groups, group_of, other, at.holding(&frame), depth + 1);
            }
        }
        for (part, frame) in &found.parts {
            self.place(groups, group_of, *part, at.holding(frame), depth + 1);
        }
    }

    /// Adds a solid at a place.
    fn add(&mut self, solid: u32, frame: Frame, units: Units) {
        self.parts += 1;
        let drawn = match self.solids.get(&solid) {
            Some(drawn) => drawn.clone(),
            None => {
                self.geometry.angle = units.angle;
                self.geometry.tolerance = TOLERANCE / units.length;
                let drawn = Rc::new(self.solid(solid));
                self.solids.insert(solid, drawn.clone());
                drawn
            }
        };
        for (color, triangles) in drawn.iter() {
            self.triangles += triangles.len();
            if self.triangles > MOST_TRIANGLES {
                self.model.missing += 1;
                return;
            }
            let patches = &mut self.model.patches;
            let patch = *self.patch_of.entry(*color).or_insert_with(|| {
                patches.push(Patch {
                    color: *color,
                    ..Patch::default()
                });
                patches.len() - 1
            });
            let patch = &mut self.model.patches[patch];
            for (at, normal) in triangles.iter().flatten() {
                patch.points.push(
                    frame
                        .out(at.map(|v| v * units.length))
                        .map(|v| (v * MILS_IN_MM) as f32),
                );
                patch.normals.push(frame.turn(*normal).map(|v| v as f32));
            }
        }
    }

    fn solid(&mut self, solid: u32) -> Drawn {
        let mut drawn = Drawn::new();
        let mut place_of: HashMap<Option<[u8; 4]>, usize> = HashMap::new();
        let own = self.colors.get(&solid).copied();
        for (shell, is_reversed) in self.shells(solid, 0, &mut 0) {
            let of_shell = self.colors.get(&shell).copied().or(own);
            let faces = self.geometry.records.get(shell);
            let faces: Vec<_> = faces.iter().flat_map(|s| s.value(1).references()).collect();
            for face in faces {
                self.model.faces += 1;
                let is_full = self.triangles > MOST_TRIANGLES;
                let Some(mut triangles) = (!is_full).then(|| self.face(face)).flatten() else {
                    self.model.missing += 1;
                    continue;
                };
                self.triangles += triangles.len();
                if is_reversed {
                    triangles.iter_mut().for_each(|t| {
                        t.swap(1, 2);
                        t.iter_mut().for_each(|c| c.1 = c.1.map(|v| -v));
                    });
                }
                let color = self.colors.get(&face).copied().or(of_shell);
                let place = *place_of.entry(color).or_insert_with(|| {
                    drawn.push((color, Vec::new()));
                    drawn.len() - 1
                });
                drawn[place].1.extend(triangles);
            }
        }
        drawn
    }

    /// The shells of a solid, and whether each is turned inside out.
    fn shells(&self, item: u32, depth: usize, steps: &mut usize) -> Vec<(u32, bool)> {
        *steps += 1;
        if *steps > MOST_TO_SHELLS {
            return Vec::new();
        }
        let Some(record) = self.geometry.records.get(item).filter(|_| depth < 4) else {
            return Vec::new();
        };
        let mut of = |ids: Vec<u32>| {
            ids.into_iter()
                .flat_map(|i| self.shells(i, depth + 1, steps))
                .collect()
        };
        match record.name() {
            "CLOSED_SHELL" | "OPEN_SHELL" | "CONNECTED_FACE_SET" => vec![(item, false)],
            "ORIENTED_CLOSED_SHELL" | "ORIENTED_OPEN_SHELL" => {
                let mut shells: Vec<_> = of(record.value(2).reference().into_iter().collect());
                let is_reversed = !record.value(3).is_true();
                shells.iter_mut().for_each(|s| s.1 ^= is_reversed);
                shells
            }
            "SHELL_BASED_SURFACE_MODEL" => of(record.value(1).references().collect()),
            _ => {
                let outer = record.value(1).reference().into_iter();
                of(outer.chain(record.value(2).references()).collect())
            }
        }
    }

    fn face(&mut self, face: u32) -> Option<Vec<[Corner; 3]>> {
        let record = self.geometry.records.get(face)?;
        let surface = self.geometry.surface(record.value(2), 0)?;
        let bounds = record.value(1).references();
        let rings: Option<Vec<_>> = bounds.map(|b| self.ring(b)).collect();
        faces::fill(
            &surface,
            &rings?,
            record.value(3).is_true(),
            self.geometry.tolerance,
        )
    }

    /// The points around a face or a hole in it, without the first one again at the end.
    fn ring(&mut self, bound: u32) -> Option<Vec<Point>> {
        let bound = self.geometry.records.get(bound)?;
        let edges = self.geometry.records.get(bound.value(1).reference()?)?;
        let mut points: Vec<Point> = Vec::new();
        match edges.name() {
            "VERTEX_LOOP" => points.push(self.geometry.point(edges.value(1))?),
            "POLY_LOOP" => {
                for corner in edges.value(1).list() {
                    points.push(self.geometry.point(corner)?);
                }
            }
            _ => {
                for id in edges.value(1).references() {
                    let oriented = self.geometry.records.get(id)?;
                    let edge = self.edge(oriented.value(3).reference()?)?;
                    let forward = oriented.value(4).is_true();
                    let along: Box<dyn Iterator<Item = &Point>> = match forward {
                        true => Box::new(edge.iter()),
                        false => Box::new(edge.iter().rev()),
                    };
                    // The last one is the first of the next edge.
                    points.extend(along.take(edge.len().saturating_sub(1)));
                    if points.len() > MOST_IN_FACE {
                        return None;
                    }
                }
            }
        }
        self.points += points.len();
        if self.points > MOST_POINTS {
            return None;
        }
        points.dedup();
        if !bound.value(2).is_true() {
            points.reverse();
        }
        Some(points)
    }

    fn edge(&mut self, id: u32) -> Option<Rc<Vec<Point>>> {
        if let Some(known) = self.edges.get(&id) {
            return known.clone();
        }
        let geometry = &self.geometry;
        let read = || {
            let record = geometry.records.get(id)?;
            let [from, to] = [
                geometry.point(record.value(1))?,
                geometry.point(record.value(2))?,
            ];
            let curve = geometry.curve(record.value(3), 0)?;
            let forward = record.value(4).is_true();
            Some(Rc::new(curve.between(
                from,
                to,
                forward,
                geometry.tolerance,
            )))
        };
        let found = read();
        self.edges.insert(id, found.clone());
        found
    }
}
