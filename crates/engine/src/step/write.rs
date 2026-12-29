//! Writes STEP files (AP214): flat shapes with a height, and other STEP files put in their places. Knows
//! nothing about boards. Lengths are in mils here, and in millimeters in the file.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

use super::records::Records;

const MM: f64 = 0.0254;

/// A shape with a height.
#[derive(Debug, Clone, Default)]
pub struct Prism {
    pub name: String,
    pub color: [u8; 3],
    pub low: f64,
    pub high: f64,
    /// The outline, and then the holes in it. Their direction makes no difference.
    pub rings: Vec<Vec<[f64; 2]>>,
    /// Round holes, by their middle and radius, which touch nothing else.
    pub drills: Vec<([f64; 2], f64)>,
}

/// A model that stands somewhere, by its number in the list.
#[derive(Debug, Clone)]
pub struct Standing {
    pub name: String,
    pub model: usize,
    /// Where its X, Y and Z point, and where its origin is.
    pub frame: [[f64; 3]; 4],
}

/// What a file has to say to be put into another one.
struct Root {
    definition: u32,
    representation: u32,
}

/// The products of a file that are in no other.
fn roots(records: &Records) -> Vec<Root> {
    let inside: HashSet<u32> = records
        .with(&["NEXT_ASSEMBLY_USAGE_OCCURRENCE"])
        .iter()
        .filter_map(|(_, r)| r.value(4).reference())
        .collect();
    let mut found = Vec::new();
    for (_, shown) in records.with(&["SHAPE_DEFINITION_REPRESENTATION"]) {
        let (Some(shape), Some(representation)) =
            (shown.value(0).reference(), shown.value(1).reference())
        else {
            continue;
        };
        let definition = records.get(shape).and_then(|s| s.value(2).reference());
        let Some(definition) = definition.filter(|d| !inside.contains(d)) else {
            continue;
        };
        // Other things have shapes, too, such as the use of a part in an assembly.
        let is_product = records
            .get(definition)
            .is_some_and(|r| r.name().starts_with("PRODUCT_DEFINITION"));
        if is_product && !found.iter().any(|r: &Root| r.definition == definition) {
            found.push(Root {
                definition,
                representation,
            });
        }
    }
    found
}

/// A text as STEP has it. Letters outside of ASCII are written by their numbers.
fn quoted(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            ' '..='~' => out.push(c),
            c if c.is_control() => out.push(' '),
            c => {
                out.push_str("\\X2\\");
                let mut units = [0; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "{unit:04X}");
                }
                out.push_str("\\X0\\");
            }
        }
    }
    out.push('\'');
    out
}

/// Numbers need a point.
fn real(value: f64) -> String {
    let rounded = (value * 1e7).round() / 1e7;
    let text = format!("{}", if rounded == 0.0 { 0.0 } else { rounded });
    if text.contains('.') {
        text
    } else {
        format!("{text}.")
    }
}

fn list(ids: impl IntoIterator<Item = u32>) -> String {
    let all: Vec<_> = ids.into_iter().map(|id| format!("#{id}")).collect();
    format!("({})", all.join(","))
}

/// Something in the assembly.
struct Child {
    name: String,
    definition: u32,
    representation: u32,
    origin: u32,
    frame: [[f64; 3]; 4],
}

struct Writer {
    out: Vec<u8>,
    last: u32,
    context: u32,
    product_context: u32,
    definition_context: u32,
    /// Items with a color.
    styled: Vec<u32>,
}

impl Writer {
    fn add(&mut self, what: &str) -> u32 {
        self.last += 1;
        self.out
            .extend(format!("#{}={what};\n", self.last).as_bytes());
        self.last
    }

    fn new() -> Self {
        let mut own = Self {
            out: Vec::new(),
            last: 0,
            context: 0,
            product_context: 0,
            definition_context: 0,
            styled: Vec::new(),
        };
        let application = own.add("APPLICATION_CONTEXT('automotive design')");
        own.add(&format!(
            "APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{application})"
        ));
        own.product_context = own.add(&format!("PRODUCT_CONTEXT('',#{application},'mechanical')"));
        own.definition_context = own.add(&format!(
            "PRODUCT_DEFINITION_CONTEXT('part definition',#{application},'design')"
        ));
        let length = own.add("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");
        let angle = own.add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");
        let solid = own.add("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())");
        let exact = own.add(&format!(
            "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-03),#{length},'distance_accuracy_value','')"
        ));
        own.context = own.add(&format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{exact}))\
             GLOBAL_UNIT_ASSIGNED_CONTEXT((#{length},#{angle},#{solid}))REPRESENTATION_CONTEXT('','3D'))"
        ));
        own
    }

    fn point(&mut self, [x, y, z]: [f64; 3]) -> u32 {
        self.add(&format!(
            "CARTESIAN_POINT('',({},{},{}))",
            real(x),
            real(y),
            real(z)
        ))
    }

    fn direction(&mut self, [x, y, z]: [f64; 3]) -> u32 {
        self.add(&format!(
            "DIRECTION('',({},{},{}))",
            real(x),
            real(y),
            real(z)
        ))
    }

    /// A place in millimeters, with the directions of Z and X there.
    fn axes(&mut self, at: [f64; 3], z: [f64; 3], x: [f64; 3]) -> u32 {
        let (at, z, x) = (self.point(at), self.direction(z), self.direction(x));
        self.add(&format!("AXIS2_PLACEMENT_3D('',#{at},#{z},#{x})"))
    }

    fn vertex(&mut self, at: [f64; 3]) -> u32 {
        let point = self.point(at);
        self.add(&format!("VERTEX_POINT('',#{point})"))
    }

    fn line(&mut self, (from, a): (u32, [f64; 3]), (to, b): (u32, [f64; 3])) -> u32 {
        let way = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let length = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        let way = self.direction(way.map(|v| v / length));
        let vector = self.add(&format!("VECTOR('',#{way},1.)"));
        let start = self.point(a);
        let line = self.add(&format!("LINE('',#{start},#{vector})"));
        self.add(&format!("EDGE_CURVE('',#{from},#{to},#{line},.T.)"))
    }

    /// A ring of edges, each with whether it is used forward.
    fn ring(&mut self, edges: &[(u32, bool)]) -> u32 {
        let edges: Vec<_> = edges
            .iter()
            .map(|(edge, forward)| {
                let way = if *forward { ".T." } else { ".F." };
                self.add(&format!("ORIENTED_EDGE('',*,*,#{edge},{way})"))
            })
            .collect();
        self.add(&format!("EDGE_LOOP('',{})", list(edges)))
    }

    /// The first ring is the outer one.
    fn face(&mut self, rings: &[u32], surface: u32, same_sense: bool) -> u32 {
        let bounds: Vec<_> = rings
            .iter()
            .enumerate()
            .map(|(i, ring)| {
                let kind = if i == 0 {
                    "FACE_OUTER_BOUND"
                } else {
                    "FACE_BOUND"
                };
                self.add(&format!("{kind}('',#{ring},.T.)"))
            })
            .collect();
        let sense = if same_sense { ".T." } else { ".F." };
        self.add(&format!(
            "ADVANCED_FACE('',{},#{surface},{sense})",
            list(bounds)
        ))
    }

    fn plane(&mut self, at: [f64; 3], normal: [f64; 3], along: [f64; 3]) -> u32 {
        let axes = self.axes(at, normal, along);
        self.add(&format!("PLANE('',#{axes})"))
    }

    fn solid(&mut self, prism: &Prism) -> Option<u32> {
        let [low, high] = [prism.low * MM, prism.high * MM];
        let rings: Vec<Vec<[f64; 2]>> = prism
            .rings
            .iter()
            .enumerate()
            .filter_map(|(i, ring)| one_way(ring, i == 0))
            .collect();
        let first = *rings.first()?.first()?;
        let (up, down, along) = ([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]);
        let (mut faces, mut tops, mut bottoms) = (Vec::new(), Vec::new(), Vec::new());
        for ring in &rings {
            let count = ring.len();
            let at = |i: usize, z: f64| [ring[i % count][0], ring[i % count][1], z];
            let corners: Vec<[u32; 2]> = (0..count)
                .map(|i| [low, high].map(|z| self.vertex(at(i, z))))
                .collect();
            let corner =
                |i: usize, side: usize| (corners[i % count][side], at(i, [low, high][side]));
            let sides: Vec<[u32; 2]> = (0..count)
                .map(|i| [0, 1].map(|side| self.line(corner(i, side), corner(i + 1, side))))
                .collect();
            let uprights: Vec<u32> = (0..count)
                .map(|i| self.line(corner(i, 0), corner(i, 1)))
                .collect();
            for i in 0..count {
                let next = (i + 1) % count;
                let edges = [
                    (sides[i][0], true),
                    (uprights[next], true),
                    (sides[i][1], false),
                    (uprights[i], false),
                ];
                let bound = self.ring(&edges);
                let (a, b) = (at(i, low), at(i + 1, low));
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let length = dx.hypot(dy);
                let (dx, dy) = (dx / length, dy / length);
                let surface = self.plane(a, [dy, -dx, 0.0], [dx, dy, 0.0]);
                faces.push(self.face(&[bound], surface, true));
            }
            let forward: Vec<_> = sides.iter().map(|s| (s[1], true)).collect();
            tops.push(self.ring(&forward));
            let backward: Vec<_> = sides.iter().rev().map(|s| (s[0], false)).collect();
            bottoms.push(self.ring(&backward));
        }
        for ([x, y], radius) in &prism.drills {
            let ([x, y], radius) = ([x * MM, y * MM], radius * MM);
            let [bottom, top] = [low, high].map(|z| {
                let at = [x + radius, y, z];
                let vertex = self.vertex(at);
                let axes = self.axes([x, y, z], up, along);
                let circle = self.add(&format!("CIRCLE('',#{axes},{})", real(radius)));
                let edge = self.add(&format!("EDGE_CURVE('',#{vertex},#{vertex},#{circle},.T.)"));
                (vertex, at, edge)
            });
            let seam = self.line((bottom.0, bottom.1), (top.0, top.1));
            tops.push(self.ring(&[(top.2, false)]));
            bottoms.push(self.ring(&[(bottom.2, true)]));
            let bound = self.ring(&[
                (top.2, true),
                (seam, false),
                (bottom.2, false),
                (seam, true),
            ]);
            let axes = self.axes([x, y, low], up, along);
            let surface = self.add(&format!("CYLINDRICAL_SURFACE('',#{axes},{})", real(radius)));
            faces.push(self.face(&[bound], surface, false));
        }
        let above = self.plane([first[0], first[1], high], up, along);
        faces.push(self.face(&tops, above, true));
        let below = self.plane([first[0], first[1], low], down, along);
        faces.push(self.face(&bottoms, below, true));
        let shell = self.add(&format!("CLOSED_SHELL('',{})", list(faces)));
        let name = quoted(&prism.name);
        let solid = self.add(&format!("MANIFOLD_SOLID_BREP({name},#{shell})"));
        self.paint(solid, prism.color);
        Some(solid)
    }

    fn paint(&mut self, item: u32, color: [u8; 3]) {
        let [r, g, b] = color.map(|c| real(f64::from(c) / 255.0));
        let color = self.add(&format!("COLOUR_RGB('',{r},{g},{b})"));
        let fill = self.add(&format!("FILL_AREA_STYLE_COLOUR('',#{color})"));
        let fill = self.add(&format!("FILL_AREA_STYLE('',(#{fill}))"));
        let fill = self.add(&format!("SURFACE_STYLE_FILL_AREA(#{fill})"));
        let side = self.add(&format!("SURFACE_SIDE_STYLE('',(#{fill}))"));
        let usage = self.add(&format!("SURFACE_STYLE_USAGE(.BOTH.,#{side})"));
        let style = self.add(&format!("PRESENTATION_STYLE_ASSIGNMENT((#{usage}))"));
        let styled = self.add(&format!("STYLED_ITEM('',(#{style}),#{item})"));
        self.styled.push(styled);
    }

    /// A product that looks like a representation. Returns its definition.
    fn product(&mut self, name: &str, representation: u32) -> u32 {
        let name = quoted(name);
        let context = self.product_context;
        let product = self.add(&format!("PRODUCT({name},{name},'',(#{context}))"));
        self.add(&format!(
            "PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,(#{product}))"
        ));
        let formation = self.add(&format!("PRODUCT_DEFINITION_FORMATION('','',#{product})"));
        let context = self.definition_context;
        let definition = self.add(&format!(
            "PRODUCT_DEFINITION('design','',#{formation},#{context})"
        ));
        let shape = self.add(&format!("PRODUCT_DEFINITION_SHAPE('','',#{definition})"));
        self.add(&format!(
            "SHAPE_DEFINITION_REPRESENTATION(#{shape},#{representation})"
        ));
        definition
    }

    /// Copies a file with other numbers. Its products that are in no other come back, each with a place at
    /// its origin.
    fn copy(&mut self, text: &[u8]) -> Vec<(Root, u32)> {
        let records = Records::read(text);
        let roots = roots(&records);
        if roots.is_empty() {
            return Vec::new();
        }
        let by = self.last;
        let mut most = by;
        let mut origins = BTreeMap::new();
        for root in &roots {
            origins.entry(root.representation).or_insert(0);
        }
        // Their numbers come after all that the file has.
        let highest = records.ids().max().unwrap_or(0);
        most = most.saturating_add(highest);
        for (at, origin) in (0..).zip(origins.values_mut()) {
            *origin = most + 4 * at + 4;
        }
        for id in records.ids() {
            let own = records.text_of(id);
            let number = id.saturating_add(by);
            self.out.extend(format!("#{number}=").as_bytes());
            let origin = origins.get(&id).copied();
            renumbered(own, by, origin, &mut self.out);
            self.out.extend(b";\n");
        }
        self.last = most;
        for origin in origins.values() {
            let own = self.axes([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
            debug_assert_eq!(own, *origin);
        }
        let found = roots.into_iter().map(|root| {
            let origin = origins[&root.representation];
            let moved = Root {
                definition: root.definition + by,
                representation: root.representation + by,
            };
            (moved, origin)
        });
        found.collect()
    }
}

/// Counterclockwise for an outline, and clockwise for a hole, in millimeters and without points that are twice.
fn one_way(ring: &[[f64; 2]], is_outline: bool) -> Option<Vec<[f64; 2]>> {
    let mut points: Vec<[f64; 2]> = Vec::new();
    let is_near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4;
    for point in ring.iter().map(|p| p.map(|v| v * MM)) {
        if points.last().is_none_or(|last| !is_near(*last, point)) {
            points.push(point);
        }
    }
    while points.len() > 1 && is_near(points[0], points[points.len() - 1]) {
        points.pop();
    }
    if points.len() < 3 {
        return None;
    }
    let next = points.iter().cycle().skip(1);
    let twice: f64 = points
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    if (twice > 0.0) != is_outline {
        points.reverse();
    }
    Some(points)
}

/// Adds a number to all references in a record. With `origin`, that is put first into its list of items.
fn renumbered(text: &[u8], by: u32, origin: Option<u32>, out: &mut Vec<u8>) {
    let mut origin = origin;
    let (mut i, mut depth) = (0, 0);
    while i < text.len() {
        match text[i] {
            b'\'' => {
                let end = text[i + 1..].iter().position(|b| *b == b'\'');
                let end = end.map_or(text.len(), |at| i + at + 2);
                out.extend(&text[i..end]);
                i = end;
            }
            b'#' => {
                let digits = text[i + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                let number = std::str::from_utf8(&text[i + 1..i + 1 + digits]).unwrap_or_default();
                match number.parse::<u32>() {
                    Ok(number) => out.extend(format!("#{}", number.saturating_add(by)).as_bytes()),
                    Err(_) => out.extend(&text[i..i + 1 + digits]),
                }
                i += 1 + digits;
            }
            byte => {
                out.push(byte);
                i += 1;
                depth += match byte {
                    b'(' => 1,
                    b')' => -1,
                    _ => 0,
                };
                // `SHAPE_REPRESENTATION('',(`: the second list to open is that of the items.
                if byte == b'('
                    && depth == 2
                    && let Some(origin) = origin.take()
                {
                    out.extend(format!("#{origin}").as_bytes());
                    if text[i..].iter().find(|b| !b.is_ascii_whitespace()) != Some(&b')') {
                        out.push(b',');
                    }
                }
            }
        }
    }
}

/// Writes one file with everything in it. Models that can't be put into another file are left out, and their
/// numbers come back.
pub fn write(
    name: &str,
    prisms: &[Prism],
    models: &[Vec<u8>],
    parts: &[Standing],
) -> (Vec<u8>, Vec<usize>) {
    let mut writer = Writer::new();
    // What there is, each with its definition, its representation and the origin in that.
    let mut children = Vec::new();
    let home = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];
    for prism in prisms {
        let Some(solid) = writer.solid(prism) else {
            continue;
        };
        let origin = writer.axes([0.0; 3], home[2], home[0]);
        let (own, context) = (quoted(&prism.name), writer.context);
        let shape = writer.add(&format!(
            "ADVANCED_BREP_SHAPE_REPRESENTATION({own},(#{origin},#{solid}),#{context})"
        ));
        let definition = writer.product(&prism.name, shape);
        children.push(Child {
            name: prism.name.clone(),
            definition,
            representation: shape,
            origin,
            frame: home,
        });
    }
    let mut missing = Vec::new();
    for (number, text) in models.iter().enumerate() {
        let roots = writer.copy(text);
        if roots.is_empty() {
            missing.push(number);
        }
        for part in parts.iter().filter(|p| p.model == number) {
            for (root, origin) in &roots {
                children.push(Child {
                    name: part.name.clone(),
                    definition: root.definition,
                    representation: root.representation,
                    origin: *origin,
                    frame: part.frame,
                });
            }
        }
    }
    let origin = writer.axes([0.0; 3], home[2], home[0]);
    let places: Vec<u32> = children
        .iter()
        .map(|child| {
            let [x, _, z, at] = child.frame;
            writer.axes(at.map(|v| v * MM), z, x)
        })
        .collect();
    let items = list(std::iter::once(origin).chain(places.iter().copied()));
    let (own, context) = (quoted(name), writer.context);
    let whole = writer.add(&format!("SHAPE_REPRESENTATION({own},{items},#{context})"));
    let assembly = writer.product(name, whole);
    for (number, (child, place)) in children.iter().zip(places).enumerate() {
        let Child {
            definition,
            representation: shape,
            origin,
            ..
        } = child;
        let part = quoted(&child.name);
        let use_ = writer.add(&format!(
            "NEXT_ASSEMBLY_USAGE_OCCURRENCE('{number}',{part},'',#{assembly},#{definition},$)"
        ));
        let used = writer.add(&format!("PRODUCT_DEFINITION_SHAPE('','',#{use_})"));
        let moves = writer.add(&format!(
            "ITEM_DEFINED_TRANSFORMATION('','',#{origin},#{place})"
        ));
        let link = writer.add(&format!(
            "(REPRESENTATION_RELATIONSHIP('','',#{shape},#{whole})\
             REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{moves})SHAPE_REPRESENTATION_RELATIONSHIP())"
        ));
        writer.add(&format!(
            "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{link},#{used})"
        ));
    }
    let styled = list(std::mem::take(&mut writer.styled));
    writer.add(&format!(
        "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',{styled},#{context})"
    ));
    // Nothing about who made it, or when.
    let header = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME({own},'',(''),(''),'','Altidumb','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n"
    );
    let mut out = header.into_bytes();
    out.append(&mut writer.out);
    out.extend(b"ENDSEC;\nEND-ISO-10303-21;\n");
    (out, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_change_and_texts_do_not() {
        let mut out = Vec::new();
        renumbered(
            b"SHAPE_REPRESENTATION('see #7, it''s #8',(#1, #22),#3)",
            100,
            Some(900),
            &mut out,
        );
        let text = String::from_utf8(out).unwrap();
        assert_eq!(
            text,
            "SHAPE_REPRESENTATION('see #7, it''s #8',(#900,#101, #122),#103)"
        );
        assert_eq!(
            quoted("Größe 'A'"),
            "'Gr\\X2\\00F6\\X0\\\\X2\\00DF\\X0\\e ''A'''"
        );
        assert_eq!(
            [real(1.0), real(-0.0), real(0.1 + 0.2)],
            ["1.", "0.", "0.3"]
        );
    }

    #[test]
    fn a_prism_with_holes_is_closed() {
        let square = |a: f64, b: f64| vec![[a, a], [b, a], [b, b], [a, b]];
        let prism = Prism {
            name: "Board".into(),
            color: [10, 80, 30],
            low: 0.0,
            high: 62.0,
            rings: vec![square(0.0, 1000.0), square(400.0, 600.0)],
            drills: vec![([200.0, 200.0], 50.0)],
        };
        let (text, missing) = write("Test", &[prism], &[], &[]);
        assert!(missing.is_empty());
        let model = super::super::read(&text).expect("a model");
        assert_eq!((model.faces, model.missing), (4 + 4 + 1 + 2, 0));
        // The volume, by the triangles, says whether every face looks outward.
        let volume: f64 = model
            .patches
            .iter()
            .flat_map(|p| p.points.chunks(3))
            .map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|p| p.map(f64::from));
                let cross = [
                    b[1] * c[2] - b[2] * c[1],
                    b[2] * c[0] - b[0] * c[2],
                    b[0] * c[1] - b[1] * c[0],
                ];
                (a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2]) / 6.0
            })
            .sum();
        let wanted = (1e6 - 4e4 - std::f64::consts::PI * 2500.0) * 62.0;
        assert!(
            (volume - wanted).abs() < wanted * 0.001,
            "{volume} instead of {wanted}"
        );
    }
}
