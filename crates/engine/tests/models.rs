//! Placing 3D models on footprints and boards.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{objects, open, streams};
use engine::{Clipboard, Edit, Editor, Page, Stance, StepModel, Value};

/// A box in a STEP file, as other programs write it: 2 by 1 by 0.5 mm, from 0.
fn step_box() -> String {
    let mut text = String::from(
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('',''));\n",
    );
    let mut next = 10;
    let mut add = |what: String| {
        next += 1;
        text.push_str(&format!("#{next}={what};\n"));
        next
    };
    let size = [2.0, 1.0, 0.5];
    let corner = |i: usize| [0, 1, 2].map(|axis| if i >> axis & 1 == 1 { size[axis] } else { 0.0 });
    let point = |[x, y, z]: [f64; 3]| format!("CARTESIAN_POINT('',({x:?},{y:?},{z:?}))");
    let corners: Vec<u32> = (0..8).map(|i| add(point(corner(i)))).collect();
    let mut faces = Vec::new();
    // Counterclockwise as seen from outside.
    for (ring, out) in [
        ([0, 2, 3, 1], [0.0, 0.0, -1.0]),
        ([4, 5, 7, 6], [0.0, 0.0, 1.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([2, 6, 7, 3], [0.0, 1.0, 0.0]),
        ([0, 4, 6, 2], [-1.0, 0.0, 0.0]),
        ([1, 3, 7, 5], [1.0, 0.0, 0.0]),
    ] {
        let ids: Vec<_> = ring.iter().map(|&i| format!("#{}", corners[i])).collect();
        let ring_id = add(format!("POLY_LOOP('',({}))", ids.join(",")));
        let bound = add(format!("FACE_OUTER_BOUND('',#{ring_id},.T.)"));
        let [x, y, z] = out;
        let normal = add(format!("DIRECTION('',({x:?},{y:?},{z:?}))"));
        let along = if x == 0.0 { "1.,0.,0." } else { "0.,1.,0." };
        let along = add(format!("DIRECTION('',({along}))"));
        let frame = add(format!(
            "AXIS2_PLACEMENT_3D('',#{},#{normal},#{along})",
            corners[ring[0]]
        ));
        let plane = add(format!("PLANE('',#{frame})"));
        faces.push(format!(
            "#{}",
            add(format!("ADVANCED_FACE('',(#{bound}),#{plane},.T.)"))
        ));
    }
    let shell = add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
    let solid = add(format!("MANIFOLD_SOLID_BREP('',#{shell})"));
    add(format!(
        "ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{solid}),#3)"
    ));
    text + "ENDSEC;\nEND-ISO-10303-21;\n"
}

fn chosen() -> Clipboard {
    let model = StepModel::read("box.step", step_box().as_bytes()).expect("a box");
    Clipboard::default().with_model(model)
}

/// The box around a body with its heights, in millimeters.
fn space(page: &Page, object: u32) -> [f64; 6] {
    let solid = page.solid();
    let body = solid
        .bodies
        .iter()
        .find(|b| b.object == object && b.model.is_some())
        .expect("a body with a model");
    let ring = &body.shape.rings[0];
    let axis = |axis: usize| ring.iter().skip(axis).step_by(2).map(|v| f64::from(*v));
    let low = |a: usize| axis(a).fold(f64::MAX, f64::min);
    let high = |a: usize| axis(a).fold(f64::MIN, f64::max);
    let [x, y] = [0, 1].map(|a| [low(a), high(a)]);
    [x[0], y[0], x[1], y[1], body.low, body.high].map(|mils| mils * 0.0254)
}

fn is_near(found: [f64; 6], wanted: [f64; 6]) {
    let is_near = found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(is_near, "{found:?} instead of {wanted:?}");
}

/// Goes through placing, turning, raising and saving, on a page of a library or a board. Panels need their real
/// path, because they show the boards beside them.
fn check(editor: &mut Editor, name: &Path) {
    let clipboard = chosen();
    let count = |editor: &Editor| editor.pages()[0].solid().bodies.len();
    let before = streams(editor.to_bytes().unwrap());
    let bodies = count(editor);
    let place = |rotation: [f64; 3], standoff: Option<f64>| Edit::PlaceModel {
        stance: Stance { rotation, standoff },
        motions: Vec::new(),
    };
    let preview = editor.preview(0, &place([0.0; 3], None), &clipboard);
    assert!(preview.is_ok());
    assert_eq!(count(editor), bodies);

    let done = editor.apply(0, &place([0.0; 3], None), &clipboard).unwrap();
    assert_eq!(count(editor), bodies + 1);
    is_near(
        space(&editor.pages()[0], done.objects[0]),
        [0.0, 0.0, 2.0, 1.0, 0.0, 0.5],
    );
    let solid = editor.pages()[0].solid();
    let own = solid.bodies.iter().filter(|b| b.object == done.objects[0]);
    let ids: Vec<_> = own
        .filter_map(|b| Some(b.model.as_ref()?.id.clone()))
        .collect();
    assert_eq!(editor.pages()[0].models(&ids).len(), 1);

    // Turned around X, its depth becomes its height.
    let set = |objects: &[u32], key: &str, value: Value| Edit::Set {
        objects: objects.to_vec(),
        record: None,
        key: key.to_owned(),
        value,
    };
    let turn = set(&done.objects, "MODEL.3D.ROTX", Value::Angle(90.0));
    let done = editor.apply(0, &turn, &clipboard).unwrap();
    is_near(
        space(&editor.pages()[0], done.objects[0]),
        [0.0, -0.5, 2.0, 0.0, 0.0, 1.0],
    );
    let raise = set(
        &done.objects,
        "STANDOFFHEIGHT",
        Value::Length(-0.3 / 0.0254),
    );
    let done = editor.apply(0, &raise, &clipboard).unwrap();
    is_near(
        space(&editor.pages()[0], done.objects[0]),
        [0.0, -0.5, 2.0, 0.0, -0.3, 0.7],
    );

    // The same model again isn't kept twice.
    let models = |editor: &Editor| {
        let all = streams(editor.to_bytes().unwrap());
        let is_model = |p: &&String| {
            let number = p.rsplit('/').next().unwrap_or_default();
            p.contains("Models/") && number.parse::<u32>().is_ok()
        };
        all.keys().filter(is_model).count()
    };
    let kept = models(editor);
    let last = place([0.0, 0.0, 90.0], Some(100.0));
    let done = editor.apply(0, &last, &clipboard).unwrap();
    is_near(
        space(&editor.pages()[0], done.objects[0]),
        [-1.0, 0.0, 0.0, 2.0, 2.54, 3.04],
    );
    assert_eq!(models(editor), kept);

    // It is all there after saving.
    let bytes = editor.to_bytes().unwrap();
    let again = Editor::open(name, bytes);
    let again = again.unwrap().unwrap();
    // Objects have other numbers then.
    let page = &again.pages()[0];
    let solid = page.solid();
    let models = solid.bodies.iter().filter(|b| b.model.is_some());
    let wanted = [-1.0, 0.0, 0.0, 2.0, 2.54, 3.04];
    let is_same = |found: [f64; 6]| found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-3);
    let same = models.filter(|b| is_same(space(page, b.object)));
    assert_eq!(same.count(), 1);
    assert_eq!(count(&again), bodies + 2);
    for _ in 0..4 {
        editor.undo().unwrap();
    }
    assert_eq!(streams(editor.to_bytes().unwrap()), before);
}

#[test]
fn a_model_can_be_placed_on_a_footprint() {
    check(
        &mut Editor::create("a.PcbLib".as_ref()).unwrap(),
        "a.PcbLib".as_ref(),
    );
}

#[test]
fn a_model_can_be_placed_on_a_board() {
    check(
        &mut Editor::create("a.PcbDoc".as_ref()).unwrap(),
        "a.PcbDoc".as_ref(),
    );
    let tried = AtomicUsize::new(0);
    let boards = common::libraries("PcbDoc");
    common::check_all(&boards[..boards.len().min(6)], |path| {
        check(&mut open(path).1, path);
        tried.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    assert!(tried.into_inner() > 3);
}

/// Setting a height to what it is works out all of a body anew. It has to come out as Altium wrote it.
#[test]
fn bodies_are_as_altium_makes_them() {
    let (compared, placed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    common::for_each("PcbLib", |path| {
        let (_, mut editor) = open(path);
        // The largest libraries would take minutes.
        for page in 0..editor.pages().len().min(12) {
            let before = editor.pages()[page].clone();
            let bodies = before.solid().bodies;
            let ids: Vec<_> = bodies
                .iter()
                .filter_map(|b| Some(b.model.as_ref()?.id.clone()))
                .collect();
            let readable = before.models(&ids);
            for (body, object) in bodies.iter().zip(objects(&before, "3D Body")) {
                let Some(model) = &body.model else { continue };
                if !readable
                    .iter()
                    .any(|(id, m)| *id == model.id && m.missing == 0)
                {
                    continue;
                }
                let same = Edit::Set {
                    objects: vec![object],
                    record: None,
                    key: "STANDOFFHEIGHT".to_owned(),
                    value: Value::Length(body.low),
                };
                let done = editor.apply(page, &same, &Clipboard::default());
                done.map_err(|e| e.to_string())?;
                let after = editor.pages()[page].solid().bodies;
                let own = after
                    .iter()
                    .find(|b| b.object == body.object)
                    .ok_or("no body")?;
                let near = |a: f64, b: f64| (a - b).abs() < 2.0;
                let is_same = near(own.low, body.low) && near(own.high, body.high);
                if !is_same {
                    return Err(format!(
                        "page {page}: {} to {} was {} to {}",
                        own.low, own.high, body.low, body.high
                    ));
                }
                let is_there = |axis: usize| {
                    let [now, was] = [own, body].map(|b| {
                        let ring = b.shape.rings[0].iter().skip(axis).step_by(2);
                        let ends =
                            ring.fold([f32::MAX, f32::MIN], |e, v| [e[0].min(*v), e[1].max(*v)]);
                        ends.map(f64::from)
                    });
                    near(now[0], was[0]) && near(now[1], was[1])
                };
                if is_there(0) && is_there(1) {
                    placed.fetch_add(1, Ordering::Relaxed);
                }
                compared.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    });
    let compared = compared.into_inner();
    let placed = placed.into_inner();
    assert!(compared > 40, "{compared}");
    // A few outlines were drawn by hand, or are from an older version of the model.
    assert!(placed * 100 >= compared * 90, "{placed} of {compared}");
}
