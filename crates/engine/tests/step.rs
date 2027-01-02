//! 3D models: shapes whose volumes are known, and those of the sample files against the outlines and
//! heights that Altium stored for them.

mod common;

use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, SQRT_2};

use engine::step::{Model, read};
use engine::{Body, Document};

const MM: f64 = 1.0 / 0.0254;

/// Writes the records of a STEP file.
struct Writer {
    text: String,
    count: u32,
    length: &'static str,
}

impl Writer {
    fn new() -> Self {
        Self {
            text: String::new(),
            count: 0,
            length: "(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))",
        }
    }

    fn add(&mut self, record: impl AsRef<str>) -> String {
        self.count += 1;
        let id = format!("#{}", self.count);
        self.text += &format!("{id} = {};\r\n", record.as_ref());
        id
    }

    fn point(&mut self, [x, y, z]: [f64; 3]) -> String {
        self.add(format!(
            "CARTESIAN_POINT ( 'a; b''c', ( {x:?}, {y:?}, {z:?} ) )"
        ))
    }

    fn direction(&mut self, [x, y, z]: [f64; 3]) -> String {
        self.add(format!("DIRECTION('',({x:?},{y:?},{z:?}))"))
    }

    fn frame(&mut self, at: [f64; 3], z: [f64; 3], x: [f64; 3]) -> String {
        let (at, z, x) = (self.point(at), self.direction(z), self.direction(x));
        self.add(format!("AXIS2_PLACEMENT_3D('',{at},{z},{x})"))
    }

    /// A whole circle around Z, as an edge.
    fn circle(&mut self, radius: f64, z: f64) -> String {
        let corner = self.point([radius, 0.0, z]);
        let corner = self.add(format!("VERTEX_POINT('',{corner})"));
        let frame = self.frame([0.0, 0.0, z], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let circle = self.add(format!("CIRCLE('',{frame},{radius:?})"));
        self.add(format!("EDGE_CURVE('',{corner},{corner},{circle},.T.)"))
    }

    fn bound(&mut self, edges: &[(&str, bool)]) -> String {
        let flag = |is: bool| if is { ".T." } else { ".F." };
        let edges: Vec<_> = edges
            .iter()
            .map(|(e, forward)| self.add(format!("ORIENTED_EDGE('',*,*,{e},{})", flag(*forward))))
            .collect();
        let edges = self.add(format!("EDGE_LOOP('',({}))", edges.join(",")));
        self.add(format!("FACE_BOUND('',{edges},.T.)"))
    }

    fn face(&mut self, surface: &str, bounds: &[String], outwards: bool) -> String {
        let flag = if outwards { ".T." } else { ".F." };
        self.add(format!(
            "ADVANCED_FACE('',({}),{surface},{flag})",
            bounds.join(",")
        ))
    }

    /// A round lid that looks up or down.
    fn lid(&mut self, edge: &str, z: f64, up: bool) -> String {
        let frame = self.frame([0.0, 0.0, z], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let plane = self.add(format!("PLANE('',{frame})"));
        let bound = self.bound(&[(edge, up)]);
        self.face(&plane, &[bound], up)
    }

    fn solid(&mut self, faces: &[String]) -> String {
        let shell = self.add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
        self.add(format!("MANIFOLD_SOLID_BREP('',{shell})"))
    }

    fn shape(&mut self, name: &str, items: &[String]) -> String {
        let length = self.add(self.length);
        let angle = self.add("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))");
        let context = self.add(format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT(({length},{angle})) \
             REPRESENTATION_CONTEXT('',''))"
        ));
        self.add(format!("{name}('',({}),{context})", items.join(",")))
    }

    fn finish(self) -> Model {
        let text = format!("ISO-10303-21;\r\nDATA;\r\n{}ENDSEC;", self.text);
        read(text.as_bytes()).expect("nothing was read")
    }

    fn model(mut self, faces: &[String]) -> Model {
        let solid = self.solid(faces);
        self.shape("ADVANCED_BREP_SHAPE_REPRESENTATION", &[solid]);
        self.finish()
    }
}

/// The volume inside triangles that look outwards, in cubic mils, or millimeters if they are.
fn volume(model: &Model) -> f64 {
    let triangles = model.patches.iter().flat_map(|p| p.points.chunks(3));
    let six = triangles.map(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|p| p.map(|v| f64::from(v) / MM));
        a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
    });
    six.sum::<f64>() / 6.0
}

/// The part of the area that looks another way than its corners go around. Beside curved edges there are
/// some triangles like that, too thin to be seen.
fn turned(model: &Model) -> f64 {
    let (mut wrong, mut all) = (0.0, 0.0);
    for patch in &model.patches {
        for (t, n) in patch.points.chunks(3).zip(patch.normals.chunks(3)) {
            let [u, v] = [1, 2].map(|i| [0, 1, 2].map(|k| f64::from(t[i][k] - t[0][k])));
            let across = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let area = across.iter().map(|v| v * v).sum::<f64>().sqrt();
            let looks = |i: usize| (0..3).map(|k| across[k] * f64::from(n[i][k])).sum::<f64>();
            all += area;
            if (0..3).map(looks).sum::<f64>() < 0.0 {
                wrong += area;
            }
        }
    }
    wrong / all
}

/// Lines that only one triangle has. A solid has none, if its faces meet.
fn open_lines(model: &Model) -> usize {
    let mut lines: HashMap<[[i32; 3]; 2], i32> = HashMap::new();
    for t in model.patches.iter().flat_map(|p| p.points.chunks(3)) {
        let corners = [t[0], t[1], t[2]].map(|p| p.map(|v| (v * 100.0).round() as i32));
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (corners[a], corners[b]);
            // In one direction for each of the two.
            *lines.entry([a.min(b), a.max(b)]).or_default() += if a < b { 1 } else { -1 };
        }
    }
    lines.values().filter(|n| **n != 0).count()
}

fn check(model: &Model, wanted: f64) {
    let got = volume(model);
    assert!(
        (got - wanted).abs() < 0.03 * wanted,
        "{got} instead of {wanted}"
    );
    assert_eq!(model.missing, 0);
    assert!(turned(model) < 0.005, "{wanted}: {}", turned(model));
}

/// The same, for one whose faces meet everywhere.
fn check_closed(model: &Model, wanted: f64) {
    check(model, wanted);
    assert_eq!(open_lines(model), 0, "{wanted}");
}

/// A tube around Z, which is a cylinder with a hole.
fn tube(w: &mut Writer, outer: f64, inner: f64, height: f64) -> Vec<String> {
    let home = w.frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let mut faces = Vec::new();
    let mut rings = Vec::new();
    for (radius, outwards) in [(outer, true), (inner, false)] {
        let (low, high) = (w.circle(radius, 0.0), w.circle(radius, height));
        let surface = w.add(format!("CYLINDRICAL_SURFACE('',{home},{radius:?})"));
        let bounds = [w.bound(&[(&low, outwards)]), w.bound(&[(&high, !outwards)])];
        faces.push(w.face(&surface, &bounds, outwards));
        rings.push([low, high]);
    }
    for (side, up) in [(0, false), (1, true)] {
        let frame = w.frame(
            [0.0, 0.0, height * side as f64],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        );
        let plane = w.add(format!("PLANE('',{frame})"));
        let bounds = [
            w.bound(&[(&rings[0][side], up)]),
            w.bound(&[(&rings[1][side], !up)]),
        ];
        faces.push(w.face(&plane, &bounds, up));
    }
    faces
}

#[test]
fn tubes_have_their_hole() {
    let mut w = Writer::new();
    let faces = tube(&mut w, 2.0, 1.0, 5.0);
    check_closed(&w.model(&faces), PI * (4.0 - 1.0) * 5.0);
}

#[test]
fn cylinders_can_have_a_seam() {
    // Up along the same edge that is gone down after a turn.
    let mut w = Writer::new();
    let (low, high) = (w.circle(1.5, 0.0), w.circle(1.5, 4.0));
    let ends = [[1.5, 0.0, 0.0], [1.5, 0.0, 4.0]].map(|p| {
        let point = w.point(p);
        w.add(format!("VERTEX_POINT('',{point})"))
    });
    let (at, way) = (w.point([1.5, 0.0, 0.0]), w.direction([0.0, 0.0, 1.0]));
    let vector = w.add(format!("VECTOR('',{way},1.)"));
    let line = w.add(format!("LINE('',{at},{vector})"));
    let seam = w.add(format!("EDGE_CURVE('',{},{},{line},.T.)", ends[0], ends[1]));
    let home = w.frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let surface = w.add(format!("CYLINDRICAL_SURFACE('',{home},1.5)"));
    let bound = w.bound(&[(&low, true), (&seam, true), (&high, false), (&seam, false)]);
    let side = w.face(&surface, &[bound], true);
    let lids = [w.lid(&low, 0.0, false), w.lid(&high, 4.0, true)];
    let [a, b] = lids;
    check_closed(&w.model(&[side, a, b]), PI * 2.25 * 4.0);
}

#[test]
fn spheres_cones_and_rings_are_whole() {
    let mut w = Writer::new();
    let home = w.frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let pole = w.point([0.0, 0.0, -3.0]);
    let pole = w.add(format!("VERTEX_POINT('',{pole})"));
    let all = w.add(format!("VERTEX_LOOP('',{pole})"));
    let all = w.add(format!("FACE_BOUND('',{all},.T.)"));
    let sphere = w.add(format!("SPHERICAL_SURFACE('',{home},3.)"));
    let face = w.face(&sphere, &[all], true);
    check_closed(&w.model(&[face]), 4.0 / 3.0 * PI * 27.0);

    // Half of a sphere, with a lid, on either side.
    for up in [true, false] {
        let mut w = Writer::new();
        let edge = w.circle(3.0, 0.0);
        let home = w.frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let sphere = w.add(format!("SPHERICAL_SURFACE('',{home},3.)"));
        let bound = w.bound(&[(&edge, up)]);
        let faces = [w.face(&sphere, &[bound], true), w.lid(&edge, 0.0, !up)];
        check_closed(&w.model(&faces), 2.0 / 3.0 * PI * 27.0);
    }

    // A cone down to its tip, which is 2 below. Triangles that are too thin to see are left out there.
    let mut w = Writer::new();
    let edge = w.circle(2.0, 0.0);
    let home = w.frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let cone = w.add(format!("CONICAL_SURFACE('',{home},2.,{:?})", PI / 4.0));
    let bound = w.bound(&[(&edge, false)]);
    let faces = [w.face(&cone, &[bound], true), w.lid(&edge, 0.0, true)];
    check(&w.model(&faces), PI * 4.0 * 2.0 / 3.0);

    // The outer half of a ring that is 4 wide and 1 thick, closed on the inside by a cylinder.
    let mut w = Writer::new();
    let (low, high) = (w.circle(4.0, -1.0), w.circle(4.0, 1.0));
    let home = w.frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let torus = w.add(format!("TOROIDAL_SURFACE('',{home},4.,1.)"));
    let bounds = [w.bound(&[(&low, true)]), w.bound(&[(&high, false)])];
    let outside = w.face(&torus, &bounds, true);
    let tube = w.add(format!("CYLINDRICAL_SURFACE('',{home},4.)"));
    let bounds = [w.bound(&[(&low, false)]), w.bound(&[(&high, true)])];
    let inside = w.face(&tube, &bounds, false);
    // Half a circle, times the way that its middle goes.
    let middle = 4.0 + 4.0 / (3.0 * PI);
    check(&w.model(&[outside, inside]), PI / 2.0 * 2.0 * PI * middle);
}

#[test]
fn assemblies_units_and_colors() {
    let mut w = Writer::new();
    w.length = "(CONVERSION_BASED_UNIT('INCH',#1) LENGTH_UNIT() NAMED_UNIT(*))";
    w.add("LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#2)");
    w.add("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))");
    let faces = tube(&mut w, 1.0, 0.5, 1.0);
    let color = w.add("COLOUR_RGB('',1.,0.5,0.)");
    let color = w.add(format!("FILL_AREA_STYLE_COLOUR('',{color})"));
    let style = w.add(format!("PRESENTATION_STYLE_ASSIGNMENT(({color}))"));
    w.add(format!("STYLED_ITEM('',({style}),{})", faces[0]));
    let solid = w.solid(&faces);
    let brep = w.shape("ADVANCED_BREP_SHAPE_REPRESENTATION", &[solid]);
    let home = w.frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let part = w.shape("SHAPE_REPRESENTATION", std::slice::from_ref(&home));
    w.add(format!(
        "SHAPE_REPRESENTATION_RELATIONSHIP('','',{part},{brep})"
    ));
    // Twice: 10 to the right, and on its side at 45 degrees.
    let places = [
        w.frame([10.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        w.frame([0.0, 20.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    let whole = w.shape("SHAPE_REPRESENTATION", &places);
    for place in &places {
        let moved = w.add(format!("ITEM_DEFINED_TRANSFORMATION('','',{home},{place})"));
        w.add(format!(
            "(REPRESENTATION_RELATIONSHIP('','',{part},{whole}) \
             REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION({moved}) \
             SHAPE_REPRESENTATION_RELATIONSHIP())"
        ));
    }
    let model = w.finish();
    let inch = 25.4_f64.powi(3);
    check_closed(&model, 2.0 * PI * 0.75 * inch);
    let colors: Vec<_> = model.patches.iter().map(|p| p.color).collect();
    assert_eq!(colors, [Some([255, 127, 0, 255]), None]);
    let all = || model.patches.iter().flat_map(|p| &p.points);
    let [left, right] = [f32::min, f32::max].map(|f| all().map(|p| p[0]).reduce(f).unwrap());
    let back = all().map(|p| p[1]).reduce(f32::max).unwrap();
    // One lies with its axis at 45 degrees, from the left of its place to 1 along it.
    let near =
        |got: f32, inches: f64| assert!((f64::from(got) / 1000.0 - inches).abs() < 0.03, "{got}");
    near(right, 11.0);
    near(left, -1.0 / SQRT_2);
    near(back, 20.0 + 2.0 / SQRT_2);
}

#[test]
fn damaged_models_are_no_trouble() {
    let mut w = Writer::new();
    let faces = tube(&mut w, 2.0, 1.0, 5.0);
    let solid = w.solid(&faces);
    w.shape("ADVANCED_BREP_SHAPE_REPRESENTATION", &[solid]);
    let text = w.text.into_bytes();
    let mut read_some = 0;
    for cut in (0..text.len()).step_by(97) {
        read_some += usize::from(read(&text[..cut]).is_some());
        let mut wrong = text.clone();
        wrong[cut] = b"(),;#'.9"[cut % 8];
        read_some += usize::from(read(&wrong).is_some());
    }
    assert!(read_some > 10, "{read_some}");
    // Something that is made of itself.
    let own = b"#1=SHAPE_REPRESENTATION('',(#2),$);#2=MAPPED_ITEM('',#3,#4);#3=REPRESENTATION_MAP(#4,#1);\
        #4=AXIS2_PLACEMENT_3D('',#5,$,$);#5=CARTESIAN_POINT('',(0.,0.,0.));";
    assert_eq!(read(own), None);
}

/// Small files that used to ask for more time or memory than there is (#75).
#[test]
fn models_have_limits() {
    let mut w = Writer::new();
    let faces = tube(&mut w, 2.0, 1.0, 5.0);
    let solid = w.solid(&faces);
    w.shape(
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        std::slice::from_ref(&solid),
    );
    let good = read(w.text.as_bytes()).unwrap();

    // A style that names itself twenty times.
    let own = ["#9001"; 20].join(",");
    let style = format!("#9000=STYLED_ITEM('',(#9001),{solid});#9001=STYLE(({own}));");
    let styled = read((w.text.clone() + &style).as_bytes()).unwrap();
    assert_eq!(styled.patches.len(), good.patches.len());

    // Empty groups, each of which has the next one ten times.
    let mut groups = String::from(
        "#8001=AXIS2_PLACEMENT_3D('',#8002,$,$);#8002=CARTESIAN_POINT('',(0.,0.,0.));\
         #8003=ITEM_DEFINED_TRANSFORMATION('','',#8001,#8001);",
    );
    for i in 0..20 {
        groups += &format!("#{}=SHAPE_REPRESENTATION('',(#8001),$);", 8100 + i);
        for copy in 0..10 {
            groups += &format!(
                "#{}=(REPRESENTATION_RELATIONSHIP('','',#{},#{})\
                 REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#8003)SHAPE_REPRESENTATION_RELATIONSHIP());",
                8200 + i * 10 + copy,
                8101 + i,
                8100 + i,
            );
        }
    }
    read((w.text.clone() + &groups).as_bytes());

    // Many shapes that are the same, each joined to the next one.
    let mut same = String::new();
    for i in 0..60_000 {
        let (shape, link) = (100_000 + i, 200_000 + i);
        same += &format!("#{shape}=SHAPE_REPRESENTATION('',($),$);");
        let next = shape + 1;
        same += &format!("#{link}=SHAPE_REPRESENTATION_RELATIONSHIP('','',#{shape},#{next});");
    }
    let started = std::time::Instant::now();
    let joined = read((w.text.clone() + &same).as_bytes()).unwrap();
    assert_eq!(joined.faces, good.faces);
    // It took minutes when each was compared with all others.
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());

    // A solid whose shells are itself, a thousand times at each level.
    let own = ["#9100"; 1000].join(",");
    let shells = format!(
        "#9100=BREP_WITH_VOIDS('',#9100,({own}));#9101=SHAPE_REPRESENTATION('',(#9100),$);"
    );
    let read_again = read((w.text.clone() + &shells).as_bytes()).unwrap();
    assert_eq!(read_again.faces, good.faces);
}

/// How a part is where Altium's outline and height have it.
#[derive(Debug, PartialEq)]
enum Fit {
    Exact,
    /// It leans, and Altium's outline is then a box with room around it.
    Inside,
    /// Some have been changed since. The covers in WE-SHC.PcbLib, for example, have the outline and the place
    /// of a model that is turned over, though their records say that it isn't. Many parts of `AccShelf.PcbDoc`
    /// got another model, in the same place, and kept their outline.
    Different,
}

fn fit(points: &[[f32; 3]], body: &Body, frame: &[[f64; 3]; 4]) -> Fit {
    let [axes @ .., middle] = frame;
    let ends = |i: usize| {
        let at =
            |p: &[f32; 3]| (0..3).map(|k| axes[k][i] * f64::from(p[k])).sum::<f64>() + middle[i];
        let all = points.iter().map(at);
        all.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| {
            [a.min(v), b.max(v)]
        })
    };
    let ring = body.shape.rings[0].chunks(2);
    let wanted = |i: usize| {
        let all = ring.clone().map(|p| f64::from(p[i]));
        all.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| {
            [a.min(v), b.max(v)]
        })
    };
    let slack = 2.5;
    let near = |a: f64, b: f64| (a - b).abs() < slack;
    let [low, high] = ends(2);
    let top = if body.is_bottom { -low } else { high };
    let pairs = [(ends(0), wanted(0)), (ends(1), wanted(1))];
    let is_same = |([a, b], [c, d]): &([f64; 2], [f64; 2])| near(*a, *c) && near(*b, *d);
    let is_in = |([a, b], [c, d]): &([f64; 2], [f64; 2])| *a > c - slack && *b < d + slack;
    let leans = axes
        .iter()
        .flatten()
        .any(|v| (1e-6..1.0 - 1e-6).contains(&v.abs()));
    if pairs.iter().all(is_same) && near(top, body.high) {
        Fit::Exact
    } else if leans && pairs.iter().all(is_in) {
        Fit::Inside
    } else {
        println!("{body:?} is at {pairs:?} up to {top}");
        Fit::Different
    }
}

/// Models are big, so each is only read once, though boards share them.
#[test]
fn models_of_samples_are_where_altium_has_them() {
    let mut paths = common::libraries("PcbDoc");
    paths.extend(common::libraries("PcbLib"));
    let mut known: HashMap<String, Vec<[f32; 3]>> = HashMap::new();
    let (mut faces, mut worst, mut below) = (0, 0.0, 0);
    let [mut exact, mut inside, mut different] = [0; 3];
    for path in paths {
        let name = path.display();
        let document = Document::open(&path).unwrap();
        for page in &document.pages {
            let solid = page.solid();
            let used = solid
                .bodies
                .iter()
                .filter_map(|b| Some(b.model.as_ref()?.id.clone()));
            let new: HashSet<_> = used.filter(|id| !known.contains_key(id)).collect();
            for (id, model) in page.models(&new.into_iter().collect::<Vec<_>>()) {
                assert_eq!(model.missing, 0, "{name}: {id}");
                faces += model.faces;
                worst = f64::max(worst, turned(&model));
                let points = model.patches.into_iter().flat_map(|p| p.points);
                known.insert(id, points.collect());
            }
            for body in &solid.bodies {
                let Some(model) = &body.model else { continue };
                let Some(points) = known.get(&model.id) else {
                    continue;
                };
                below += usize::from(body.is_bottom);
                match fit(points, body, &model.frame) {
                    Fit::Exact => exact += 1,
                    Fit::Inside => inside += 1,
                    Fit::Different => different += 1,
                }
            }
        }
    }
    let count = known.len();
    println!("{count} models, {faces} faces, {worst} of an area turned, {below} below");
    println!("{exact} exact, {inside} inside, {different} different");
    assert!(count > 150 && faces > 40_000 && worst < 0.01);
    assert!(exact > 1000 && below > 200 && inside < 30 && 40 * different < exact);
}

/// Something can be seen through if its style says so. Inventor 2019 wrote that solid parts are
/// invisible, which doesn't count.
#[test]
fn what_is_clear_is_seen_through() {
    let mut w = Writer::new();
    let faces = tube(&mut w, 1.0, 0.5, 1.0);
    for (face, clear) in faces.iter().zip(["0.25", "0.", "1."]) {
        let color = w.add("COLOUR_RGB('',0.,1.,0.)");
        let clear = w.add(format!("SURFACE_STYLE_TRANSPARENT({clear})"));
        let style = w.add(format!(
            "SURFACE_STYLE_RENDERING_WITH_PROPERTIES($,{color},({clear}))"
        ));
        let style = w.add(format!("SURFACE_SIDE_STYLE('',({style}))"));
        let style = w.add(format!("SURFACE_STYLE_USAGE(.BOTH.,{style})"));
        let style = w.add(format!("PRESENTATION_STYLE_ASSIGNMENT(({style}))"));
        w.add(format!("STYLED_ITEM('',({style}),{face})"));
    }
    let solid = w.solid(&faces);
    w.shape("ADVANCED_BREP_SHAPE_REPRESENTATION", &[solid]);
    let model = w.finish();
    let mut colors: Vec<_> = model.patches.iter().map(|p| p.color).collect();
    colors.sort_unstable();
    let green = |opacity: u8| Some([0, 255, 0, opacity]);
    assert_eq!(colors, [None, green(191), green(255)]);
}
