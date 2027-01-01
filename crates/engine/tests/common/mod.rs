//! What the tests of libraries share.
#![allow(dead_code)] // Each test file uses its own selection.

pub mod rules;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::Package;
use engine::{Clipboard, Edit, Editor, ItemKind, NewItem, Page};

/// All files of a kind, without the large ones in `corpus/more`, unless `ALL_SAMPLES` is set.
pub fn libraries(extension: &str) -> Vec<PathBuf> {
    let mut found = files_in("", extension);
    if std::env::var_os("ALL_SAMPLES").is_none() {
        let is_large = |p: &PathBuf| p.components().any(|c| c.as_os_str() == "more");
        found.retain(|p| !is_large(p));
    }
    found
}

/// All files of a kind in a folder of `corpus`.
pub fn files_in(folder: &str, extension: &str) -> Vec<PathBuf> {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let corpus = corpus.join(folder);
    assert!(
        corpus.is_dir(),
        "no sample files: run scripts/fetch-corpus.sh"
    );
    let mut found = Vec::new();
    let mut pending = vec![corpus];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(extension))
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Runs `check` on every library and reports all failures together.
pub fn for_each(extension: &str, check: impl Fn(&Path) -> Result<(), String> + Sync) {
    let files = libraries(extension);
    assert!(files.len() > 20);
    check_all(&files, check);
}

/// The same for files that were chosen already.
pub fn check_all(files: &[PathBuf], check: impl Fn(&Path) -> Result<(), String> + Sync) {
    let next = AtomicUsize::new(0);
    let failures: Vec<String> = std::thread::scope(|scope| {
        let work = || {
            let mut failures = Vec::new();
            while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                if let Err(e) = check(path) {
                    failures.push(format!("{}: {e}", path.display()));
                }
            }
            failures
        };
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

pub fn open_as_it_is(path: &Path) -> (Vec<u8>, Editor) {
    let bytes = std::fs::read(path).unwrap();
    (bytes.clone(), Editor::open(path, bytes).unwrap().unwrap())
}

/// Opens a file, a board without its teardrops: those go when what they belong to changes, which
/// tests of other things don't expect. One sample has some.
pub fn open(path: &Path) -> (Vec<u8>, Editor) {
    let (bytes, mut editor) = open_as_it_is(path);
    let pages = editor.pages();
    if pages.iter().all(|p| p.teardrops_on(None).is_empty()) {
        return (bytes, editor);
    }
    let options = engine::TeardropOptions {
        remove: true,
        ..engine::TeardropOptions::default()
    };
    let edit = Edit::Teardrops { options };
    editor
        .apply(0, &edit, &engine::Clipboard::default())
        .unwrap();
    let bytes = editor.to_bytes().unwrap();
    (bytes.clone(), Editor::open(path, bytes).unwrap().unwrap())
}

pub type Streams = BTreeMap<String, Vec<u8>>;

pub fn streams(bytes: Vec<u8>) -> Streams {
    Package::open(bytes).unwrap().contents().streams.clone()
}

pub fn changed(before: &Streams, after: &Streams) -> Vec<String> {
    let names = before
        .keys()
        .chain(after.keys())
        .collect::<std::collections::BTreeSet<_>>();
    names
        .into_iter()
        .filter(|n| before.get(*n) != after.get(*n))
        .cloned()
        .collect()
}

pub fn place(kind: ItemKind, points: &[[f64; 2]]) -> Edit {
    let item = NewItem {
        kind,
        points: points.to_vec(),
        motions: Vec::new(),
        fields: Vec::new(),
    };
    Edit::Place { item }
}

pub fn objects(page: &Page, kind: &str) -> Vec<u32> {
    let all = page.objects.iter().enumerate();
    all.filter(|(_, o)| o.kind == kind && o.record.is_some())
        .map(|(i, _)| i as u32)
        .collect()
}

/// The space each object of a page takes up.
pub fn bounds(page: &Page) -> Vec<Option<[f32; 4]>> {
    let mut found = vec![None; page.objects.len()];
    for shape in page.scene.layers.iter().flat_map(|l| &l.shapes) {
        if let Some(place) = found.get_mut(shape.object as usize) {
            let bounds = shape.bounds();
            *place = Some(place.map_or(bounds, |b| scene::join(b, bounds)));
        }
    }
    found
}

/// Moving a handle to where it is changes nothing, and elsewhere it changes only its object.
pub fn handles_hold(path: &Path) -> Result<(), String> {
    let (_, mut editor) = open(path);
    let none = Clipboard::default();
    for (index, page) in editor.pages().iter().enumerate().take(6) {
        let before = bounds(page);
        for object in (0..page.objects.len() as u32).take(25) {
            let name = || {
                format!(
                    "{} {object} of {}",
                    page.objects[object as usize].kind, page.name
                )
            };
            for (handle, at) in editor
                .handles(index, object)
                .into_iter()
                .enumerate()
                .take(4)
            {
                let edit = |to| Edit::Reshape { object, handle, to };
                editor
                    .apply(index, &edit(at), &none)
                    .map_err(|e| e.to_string())?;
                let after = bounds(&editor.pages()[index]);
                editor.undo().unwrap();
                for (a, b) in before.iter().zip(&after) {
                    let (Some(a), Some(b)) = (a, b) else { continue };
                    if a.iter().zip(b).any(|(a, b)| (a - b).abs() > 0.5) {
                        return Err(format!(
                            "{}: handle {handle} at {at:?}: {a:?} {b:?}",
                            name()
                        ));
                    }
                }
                let away = [at[0] + 20.0, at[1] + 30.0];
                editor
                    .apply(index, &edit(away), &none)
                    .map_err(|e| e.to_string())?;
                let after = bounds(&editor.pages()[index]);
                editor.undo().unwrap();
                let others = before.iter().zip(&after).enumerate();
                let moved: Vec<_> = others
                    .filter(|(_, (a, b))| a != b)
                    .map(|(i, _)| i)
                    .collect();
                // A corner dragged inwards leaves the space a region takes up as it was.
                let region = page.objects[object as usize].kind;
                let inwards = moved.is_empty()
                    && matches!(region, "Region" | "Polygon Pour Cutout" | "Cavity");
                if !inwards && moved != [object as usize] {
                    return Err(format!("{}: handle {handle} moved {moved:?}", name()));
                }
            }
        }
    }
    Ok(())
}

/// What every board of Altium's fulfils about streams that name records by their positions.
pub fn check_lists(streams: &Streams) -> Result<(), String> {
    let list = |storage: &str| {
        let path = format!("/{storage}/Data");
        let layout = altium_io::Layout::of(&path, false).unwrap();
        let bytes = streams.get(&path).map_or(&[][..], Vec::as_slice);
        altium_io::Records::parse(layout, bytes).unwrap().items
    };
    let kinds = [
        (1, "Arcs6"),
        (2, "Pads6"),
        (3, "Vias6"),
        (4, "Tracks6"),
        (5, "Texts6"),
        (6, "Fills6"),
        (8, "Nets6"),
        (9, "Components6"),
        (10, "Polygons6"),
    ];
    let guids = streams
        .get("/PrimitiveGuids/Data")
        .filter(|g| !g.is_empty());
    if let Some(guids) = guids {
        let entries = guids.as_chunks::<24>().0;
        let count = &streams["/PrimitiveGuids/Header"];
        if count[..4] != (entries.len() as u32).to_le_bytes() {
            return Err("the count of guids is wrong".to_owned());
        }
        let at = |e: &[u8; 24]| u32::from_le_bytes([e[4], e[5], e[6], e[7]]);
        for (number, storage) in kinds {
            let mut own: Vec<_> = entries.iter().filter(|e| e[0] == number).map(at).collect();
            own.sort_unstable();
            if !own.iter().copied().eq(0..list(storage).len() as u32) {
                return Err(format!("{storage}: not every record has one guid"));
            }
        }
    }
    let components = list("Components6");
    let parameters = streams.get("/PrimitiveParameters/Data");
    let parameters = parameters.map_or(&[][..], Vec::as_slice);
    let parameters = altium_io::Records::parse(altium_io::Layout::Blocks, parameters).unwrap();
    let mut rest = parameters
        .items
        .iter()
        .filter_map(altium_io::Record::params);
    let mut groups = 0u32;
    while let Some(first) = rest.next() {
        let id = first.get("PRIMITIVEID");
        let of = |c: &altium_io::Record| c.params()?.get("UNIQUEID");
        // Older files name components by their ids only.
        let is_known = match first.get("ID") {
            Some(at) => {
                let at: usize = at.trim_start_matches("Component#").parse().unwrap();
                components.get(at).and_then(of) == id
            }
            None => components.iter().any(|c| of(c) == id),
        };
        if !is_known {
            return Err(format!(
                "the component with the parameters of {id:?} isn't there"
            ));
        }
        let count: usize = first.get("COUNT").unwrap().trim().parse().unwrap();
        rest.by_ref().take(count).for_each(drop);
        groups += 1;
    }
    if let Some(header) = streams.get("/PrimitiveParameters/Header")
        && header[..4] != groups.to_le_bytes()
    {
        return Err("the count of parameters is wrong".to_owned());
    }
    // Violations of one kind are about rules of one kind.
    let rules = list("Rules6");
    let stored = streams.iter().filter(|(p, b)| {
        p.starts_with("/T") && p.contains("Viola") && p.ends_with("/Data") && !b.is_empty()
    });
    for (path, bytes) in stored {
        let records = altium_io::Records::parse(altium_io::Layout::Blocks, bytes).unwrap();
        let mut kinds = std::collections::BTreeSet::new();
        for fields in records.items.iter().filter_map(altium_io::Record::params) {
            let at: usize = fields.get("RULEINDEX").unwrap().trim().parse().unwrap();
            kinds.insert(rules.get(at).and_then(|r| r.params()?.get("RULEKIND")));
        }
        if kinds.len() > 1 || kinds.contains(&None) {
            return Err(format!("{path} is about rules {kinds:?}"));
        }
    }
    Ok(())
}

/// A box in a STEP file, as other programs write it: 2 by 1 by 0.5 mm, from 0.
pub fn step_box() -> String {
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
