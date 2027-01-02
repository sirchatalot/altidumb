//! Compares what is made here with two drawings that Altium made of a board whose files are there too.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use altium_io::xml::Element;

use super::facts::{Contour, Hole, Part, PartKind};
use super::{Facts, SOURCES, around, element};
use crate::edit::FieldValue;
use crate::{Clipboard, Document, DrawingStart, Edit, Editor, ItemKind, Motion, NewItem};

pub const DRAWINGS: [&str; 2] = [
    "PiDP11IOExpander_Assembly.PCBDwf",
    "PiDP11IOExpander_Fabrication.PCBDwf",
];
/// Those with the rarer kinds of objects.
const OTHERS: [&str; 4] = [
    "old.PCBDwf",
    "round.PCBDwf",
    "tekprobe.PCBDwf",
    "uSD_Module_fabrication.PCBDwf",
];

/// Runs something for each sample, all at once, and puts together what it finds.
fn for_all<T: Ord + Send>(find: impl Fn(&str) -> BTreeSet<T> + Sync) -> BTreeSet<T> {
    std::thread::scope(|scope| {
        let all = DRAWINGS.into_iter().chain(OTHERS);
        let all: Vec<_> = all
            .map(|name| {
                scope.spawn({
                    let find = &find;
                    move || find(name)
                })
            })
            .collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    })
}

/// The first objects of each kind on a page that aren't from its template.
fn some_of_each(page: &crate::Page, most: usize) -> Vec<u32> {
    let mut counts = BTreeMap::new();
    let all = 0..page.objects.len() as u32;
    let chosen = all.filter(|o| {
        let count: &mut usize = counts.entry(page.objects[*o as usize].kind).or_default();
        let is_own = !page.content.is_template(*o);
        *count += usize::from(is_own);
        is_own && *count <= most
    });
    chosen.collect()
}

fn sample(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/more/draftsman");
    assert!(
        folder.is_dir(),
        "no sample files: run scripts/fetch-corpus.sh"
    );
    folder.join(name)
}

pub fn open(name: &str) -> Editor {
    let path = sample(name);
    Editor::open(&path, std::fs::read(&path).unwrap())
        .unwrap()
        .unwrap()
}

fn stored(editor: &Editor) -> Facts {
    Facts::read(|name| element(editor.package(), name))
}

/// Everything in a document. The same contents can be packed in different ways.
fn contents(editor: &Editor) -> BTreeMap<String, Vec<u8>> {
    let all = &editor.package().contents().streams;
    all.iter()
        .map(|(name, data)| (name.clone(), data.to_vec()))
        .collect()
}

/// What the board says, with its project.
pub fn now() -> Facts {
    let project = crate::Project::open(&sample("PCB-PiDP11IOExpander.PrjPcb")).unwrap();
    let netlist = crate::compile(&project, |path| Document::open(path).ok().map(Arc::new));
    open("PiDP11IOExpander.PcbDoc")
        .drawing_facts(
            Some(&netlist),
            project.variants.first(),
            &["ISOTop".to_owned()],
        )
        .unwrap()
}

fn close(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

fn all_parts(facts: &Facts) -> BTreeMap<&str, (&PartKind, &Part)> {
    let all = facts
        .kinds
        .iter()
        .flat_map(|k| k.parts.iter().map(move |p| (k, p)));
    all.map(|(k, p)| (p.designator.as_str(), (k, p))).collect()
}

#[test]
fn drawings_are_read_whole_and_saved_as_they_were() {
    for name in DRAWINGS {
        let bytes = std::fs::read(sample(name)).unwrap();
        let editor = open(name);
        assert_eq!(editor.document().warnings, Vec::<String>::new());
        let objects: usize = editor.pages().iter().map(|p| p.objects.len()).sum();
        assert_eq!(objects, 44, "{name}");
        assert!(editor.to_bytes().unwrap() == bytes, "{name} has changed");
    }
}

#[test]
fn a_board_says_the_same_as_altium_wrote_down() {
    let now = now();
    let [assembly, fabrication] = DRAWINGS.map(|name| stored(&open(name)));

    let sizes = |f: &Facts| around(f.outline.iter().copied()).unwrap();
    for (a, b) in sizes(&now).into_iter().zip(sizes(&assembly)) {
        assert!(close(a, b, 0.001), "outline {a} {b}");
    }
    assert!(
        close(now.thickness, assembly.thickness, 0.01),
        "{} {}",
        now.thickness,
        assembly.thickness
    );

    // Views from the side are placed by these, and would move if they were others.
    for (a, b) in now.heights.into_iter().zip(assembly.heights) {
        assert!(close(a, b, 0.1), "{:?} {:?}", now.heights, assembly.heights);
    }

    let key = |h: &Hole| {
        let whole = |v: f64| (v * 100.0).round() as i64;
        (
            whole(h.at[0]),
            whole(h.at[1]),
            whole(h.size),
            h.is_via,
            h.is_plated,
            h.kind,
            h.layers.clone(),
        )
    };
    let holes = |f: &Facts| f.holes.iter().map(key).collect::<BTreeSet<_>>();
    assert_eq!(holes(&now).len(), 95);
    assert_eq!(holes(&now), holes(&fabrication));

    let (ours, theirs) = (all_parts(&now), all_parts(&assembly));
    assert_eq!(ours.len(), 23);
    assert_eq!(
        ours.keys().collect::<Vec<_>>(),
        theirs.keys().collect::<Vec<_>>()
    );
    let space = |all: &[Contour]| around(all.iter().flat_map(|c| c.points.iter().copied()));
    let mut compared = 0;
    for (name, (kind, part)) in &ours {
        let (other_kind, other) = theirs[name];
        assert!(
            close(part.at[0], other.at[0], 0.001) && close(part.at[1], other.at[1], 0.001),
            "{name}"
        );
        assert!(close(part.degrees, other.degrees, 0.001), "{name}");
        assert_eq!(part.is_bottom, other.is_bottom, "{name}");
        assert_eq!(part.unique_id, other.unique_id, "{name}");
        assert_eq!(part.comment, other.comment, "{name}");
        assert_eq!(kind.pads.len(), other_kind.pads.len(), "pads of {name}");
        assert_eq!(
            kind.silkscreen.len(),
            other_kind.silkscreen.len(),
            "silkscreen of {name}"
        );
        if let (Some(a), Some(b)) = (space(&kind.silkscreen), space(&other_kind.silkscreen)) {
            assert!(
                a.iter().zip(b).all(|(a, b)| close(*a, b, 0.01)),
                "{name}: {a:?} {b:?}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 10, "components with something on the silkscreen");

    let rows = |f: &Facts| -> Vec<(i64, String, i64, String)> {
        let row = |r: &super::StackRow| {
            (
                r.id,
                r.goal.clone(),
                (r.thickness * 100.0).round() as i64,
                r.gerber.clone(),
            )
        };
        // The stack got paste and lost its surface finish after the drawings were made.
        f.stack
            .iter()
            .filter(|r| r.goal != "PasteMask" && r.goal != "Other")
            .map(row)
            .collect()
    };
    assert_eq!(rows(&now).len(), 7);
    assert_eq!(rows(&now), rows(&fabrication));

    assert_eq!(now.left_out.len(), 6);
    assert_eq!(now.left_out, assembly.left_out);
    let list = |f: &Facts| -> BTreeSet<Vec<String>> {
        let fitted = |r: &super::facts::BomRow| -> Vec<String> {
            r.designators
                .iter()
                .filter(|d| !now.left_out.contains(*d))
                .cloned()
                .collect()
        };
        f.bom.iter().map(fitted).filter(|r| !r.is_empty()).collect()
    };
    assert_eq!(list(&now).len(), 13);
    assert_eq!(list(&now), list(&assembly));
}

/// The names of what is in each element, by where it is.
fn shapes(element: &Element, path: &str, found: &mut BTreeMap<String, BTreeSet<String>>) {
    let mut names: Vec<String> = Vec::new();
    for child in element.children() {
        // Whether there is a value isn't what this compares.
        let space = child.attributes.replace(" i:nil=\"true\"", "");
        let name = format!("{}{space}", child.name);
        if names.last() != Some(&name) {
            names.push(name);
        }
        shapes(child, &format!("{path}/{}", child.local()), found);
    }
    if !names.is_empty() {
        // Shapes are the same wherever they are.
        let path = path.find("PrimitiveItem").map_or(path, |at| &path[at..]);
        found
            .entry(path.to_owned())
            .or_default()
            .insert(names.join(" "));
    }
}

#[test]
fn what_is_written_about_a_board_has_the_same_structure_as_altiums() {
    let (mut theirs, mut ours) = (BTreeMap::new(), BTreeMap::new());
    for name in DRAWINGS {
        let editor = open(name);
        for source in SOURCES {
            shapes(
                &element(editor.package(), source).unwrap(),
                source,
                &mut theirs,
            );
        }
    }
    let made = Editor::create_drawing(Path::new("New.PCBDwf"), DrawingStart::Blank, now()).unwrap();
    for source in SOURCES {
        shapes(&element(made.package(), source).unwrap(), source, &mut ours);
    }
    assert!(ours.len() > 150, "{}", ours.len());
    let mut wrong = Vec::new();
    for (path, all) in &ours {
        let known = theirs.get(path);
        for one in all
            .iter()
            .filter(|one| known.is_none_or(|k| !k.contains(*one)))
        {
            wrong.push(format!("{path}\n  ours   {one}\n  theirs {known:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        ours.len(),
        wrong.join("\n")
    );
}

#[test]
fn written_facts_are_read_back() {
    let facts = now();
    let made = Editor::create_drawing(Path::new("New.PCBDwf"), DrawingStart::Blank, facts.clone())
        .unwrap();
    let bytes = made.to_bytes().unwrap();
    let again = Editor::open(Path::new("New.PCBDwf"), bytes)
        .unwrap()
        .unwrap();
    let read = stored(&again);
    assert_eq!(read.holes.len(), facts.holes.len());
    assert_eq!(read.left_out, facts.left_out);
    assert_eq!(read.pairs, facts.pairs);
    assert_eq!(read.stack.len(), facts.stack.len());
    assert_eq!(read.art.len(), facts.art.len());
    let rows = |f: &Facts| {
        f.bom
            .iter()
            .map(|r| r.designators.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&read), rows(&facts));
    assert!(read.art.len() >= 10, "{}", read.art.len());
    for (a, b) in read.art.iter().zip(&facts.art) {
        assert_eq!(
            (a.id, &a.name, a.things.len()),
            (b.id, &b.name, b.things.len())
        );
    }
    let (read, facts) = (all_parts(&read), all_parts(&facts));
    for (name, (kind, part)) in facts {
        assert_eq!(read[name].1.at, part.at);
        assert_eq!(read[name].0.assembly, kind.assembly);
        assert_eq!(read[name].0.bodies, kind.bodies);
        assert_eq!(read[name].1.sides[0], part.sides[0]);
    }
}

#[test]
fn new_drawings_have_what_their_names_promise() {
    let kinds = |editor: &Editor| -> Vec<BTreeMap<String, usize>> {
        let count = |page: &Arc<crate::Page>| {
            let mut all = BTreeMap::new();
            for object in &page.objects {
                *all.entry(object.kind.to_string()).or_default() += 1;
            }
            all
        };
        editor.pages().iter().map(count).collect()
    };
    let make = |start| Editor::create_drawing(Path::new("New.PCBDwf"), start, now()).unwrap();
    let blank = kinds(&make(DrawingStart::Blank));
    assert_eq!(blank.len(), 1);
    let fabrication = make(DrawingStart::Fabrication);
    let found = kinds(&fabrication);
    assert_eq!(
        found.len(),
        3,
        "a sheet for holes, and one for each layer of copper: {found:?}"
    );
    let more = |page: usize, kind: &str| {
        found[page].get(kind).copied().unwrap_or(0) - blank[0].get(kind).copied().unwrap_or(0)
    };
    for (page, kind, count) in [
        (0, "Drill Drawing View", 1),
        (0, "Drill Table", 1),
        (0, "Layer Stack Legend", 1),
        (0, "Linear Dimension", 2),
        (0, "Note", 1),
        (1, "Board Fabrication View", 1),
        (2, "Board Fabrication View", 1),
    ] {
        assert_eq!(more(page, kind), count, "{kind} on sheet {page}: {found:?}");
    }
    assert!(
        fabrication.next_steps().0.is_none(),
        "there is nothing to undo in a new document"
    );
    let assembly = kinds(&make(DrawingStart::Assembly));
    assert_eq!(
        assembly.len(),
        2,
        "one side has parts, and there is a list: {assembly:?}"
    );
    assert_eq!(assembly[0]["Board Assembly View"], 1);
    assert_eq!(assembly[1]["Bill Of Materials"], 1);
}

#[test]
fn importing_changes_keeps_the_pages() {
    let mut editor = open(DRAWINGS[0]);
    let before = contents(&editor);
    let pages = element(editor.package(), "Pages").unwrap().to_string();
    let clipboard = Clipboard::default().with_facts(now());
    editor.apply(0, &Edit::ImportBoard, &clipboard).unwrap();
    assert_eq!(
        element(editor.package(), "Pages").unwrap().to_string(),
        pages
    );
    // The outlines that Altium made of 3D models stay, as the parts are still the same.
    let (old, new) = (stored(&open(DRAWINGS[0])), stored(&editor));
    let (old, new) = (all_parts(&old), all_parts(&new));
    let same = old
        .iter()
        .filter(|(name, (kind, _))| !kind.bodies.is_empty() && new[*name].0.bodies == kind.bodies);
    assert!(same.count() >= 15);
    editor.undo().unwrap();
    assert!(contents(&editor) == before);
}

#[test]
fn every_edit_can_be_undone() {
    let none = Clipboard::default();
    let tried = for_all(|name| {
        let mut tried = BTreeSet::new();
        let mut editor = open(name);
        let before = contents(&editor);
        let pages = editor.pages();
        for (index, page) in pages.iter().enumerate() {
            let own = some_of_each(page, if OTHERS.contains(&name) { 1 } else { 9 });
            for object in &own {
                let moved = Edit::Transform {
                    objects: vec![*object],
                    motions: vec![Motion::Move { by: [100.0, 50.0] }],
                    keep: false,
                    side: false,
                };
                let turned = Edit::Transform {
                    objects: vec![*object],
                    motions: vec![Motion::Turn {
                        around: [0.0; 2],
                        quarters: 1,
                    }],
                    keep: false,
                    side: false,
                };
                for edit in [
                    moved,
                    turned,
                    Edit::Delete {
                        objects: vec![*object],
                    },
                ] {
                    // Some things can't be turned. Then nothing may have changed.
                    let done = editor.apply(index, &edit, &none);
                    if let Ok(outcome) = done {
                        assert!(outcome.page == index);
                        if editor.next_steps().0.is_some() {
                            editor.undo().unwrap();
                        }
                        tried.insert(format!("{name} {index} {object} {edit:?}"));
                    }
                    assert!(
                        contents(&editor) == before,
                        "{name} {index} {object} {edit:?}"
                    );
                }
            }
            if own.is_empty() {
                continue;
            }
            let copied = editor.copy(index, &own).unwrap();
            let count = page.objects.len();
            let paste = Edit::Paste {
                motions: vec![Motion::Move { by: [10.0, 10.0] }],
                reset_designators: false,
            };
            editor.apply(index, &paste, &copied).unwrap();
            assert_eq!(editor.pages()[index].objects.len(), count + own.len());
            editor.undo().unwrap();
            assert!(contents(&editor) == before);
        }
        tried
    });
    assert!(tried.len() >= 150, "{}", tried.len());
}

fn bounds(editor: &Editor, index: usize, object: u32) -> Option<[f64; 4]> {
    let page = &editor.pages()[index];
    crate::align::drawn(page, page.objects.len(), |o| Some(o as usize))[object as usize]
}

/// Where a view is on the paper, without its title.
fn view_area(editor: &Editor, index: usize, object: u32) -> [f64; 4] {
    let pages = super::needed(editor.package(), super::PAGES).unwrap();
    let page = pages.children().nth(index).unwrap();
    let mut items = page.at("Items").unwrap().children();
    let shared = super::shared(editor.package(), None);
    let drawer = super::draw::Drawer::new(&shared, page, crate::special::Scope::default());
    drawer
        .view_place(items.nth(object as usize).unwrap())
        .unwrap()
        .area
}

/// What is tied to something in a view goes along with that.
const TIED: [&str; 6] = [
    "Linear Dimension",
    "Radial Dimension",
    "Diametral Dimension",
    "Callout",
    "Center Mark",
    "Board Detail View",
];

#[test]
fn moving_moves_what_is_drawn() {
    let moved = for_all(|name| {
        let mut moved = BTreeSet::new();
        let mut editor = open(name);
        for index in 0..editor.pages().len() {
            let page = Arc::clone(&editor.pages()[index]);
            for object in some_of_each(&page, 2) {
                let kind = page.objects[object as usize].kind.to_string();
                if TIED.contains(&kind.as_str()) {
                    continue;
                }
                let Some(before) = bounds(&editor, index, object) else {
                    continue;
                };
                let edit = |motion| Edit::Transform {
                    objects: vec![object],
                    motions: vec![motion],
                    keep: false,
                    side: false,
                };
                let by = [300.0, -200.0];
                let step = edit(Motion::Move { by });
                editor.apply(index, &step, &Clipboard::default()).unwrap();
                let after = bounds(&editor, index, object).unwrap();
                for (i, by) in by.into_iter().chain(by).enumerate() {
                    assert!(
                        close(after[i] - before[i], by, 0.1),
                        "{name} {kind}: {before:?} {after:?}"
                    );
                }
                editor.undo().unwrap();
                if kind.ends_with("View") && kind != "Board Realistic View" {
                    // Around its middle, a view stays where it is and lies the other way. Titles don't turn.
                    let area = |editor: &Editor| view_area(editor, index, object);
                    let [l, b, r, t] = area(&editor);
                    let middle = [f64::midpoint(l, r), f64::midpoint(b, t)];
                    let around = middle.map(|v| v * super::canvas::MIL);
                    let turn = edit(Motion::Turn {
                        around,
                        quarters: 1,
                    });
                    editor.apply(index, &turn, &Clipboard::default()).unwrap();
                    let (w, h) = ((t - b) / 2.0, (r - l) / 2.0);
                    let wanted = [middle[0] - w, middle[1] - h, middle[0] + w, middle[1] + h];
                    let found = area(&editor);
                    let is_same = found.iter().zip(wanted).all(|(a, b)| close(*a, b, 0.01));
                    assert!(is_same, "{name} {kind}: {found:?} isn't {wanted:?}");
                    editor.undo().unwrap();
                }
                moved.insert(kind);
            }
        }
        moved
    });
    assert!(moved.len() >= 14, "{moved:?}");
}

/// Dragging a handle brings it to where it is dropped, whatever that does to the object.
#[test]
fn handles_go_where_they_are_dropped() {
    let tried = for_all(|name| {
        let mut tried = BTreeSet::new();
        let mut editor = open(name);
        for index in 0..editor.pages().len() {
            let page = Arc::clone(&editor.pages()[index]);
            for object in some_of_each(&page, 1) {
                let kind = page.objects[object as usize].kind;
                let handles = editor.handles(index, object);
                for (handle, at) in handles.iter().enumerate().take(2) {
                    // Away from everything that could attract it.
                    let to = [at[0] + 37.0, at[1] + 23.0];
                    let edit = Edit::Reshape { object, handle, to };
                    if editor.apply(index, &edit, &Clipboard::default()).is_err() {
                        continue;
                    }
                    let now = editor.handles(index, object)[handle];
                    let is_there = close(now[0], to[0], 1.0) && close(now[1], to[1], 1.0);
                    let is_free = matches!(
                        kind,
                        "Line"
                            | "Rectangle"
                            | "Text"
                            | "Region"
                            | "Radial Dimension"
                            | "Diametral Dimension"
                    ) || (kind == "Board Detail View" && handle == 0);
                    assert!(
                        is_there || !is_free,
                        "{name} {kind} {handle}: {to:?} {now:?}"
                    );
                    if is_there {
                        tried.insert(kind);
                    }
                    editor.undo().unwrap();
                }
            }
        }
        tried
    });
    for kind in [
        "Radial Dimension",
        "Diametral Dimension",
        "Board Detail View",
    ] {
        assert!(tried.contains(kind), "{kind} isn't in {tried:?}");
    }
}

/// Places one of each kind on a view of the sample board, and checks that it is drawn and read back.
#[test]
fn every_kind_can_be_placed() {
    let mut editor =
        Editor::create_drawing(Path::new("New.PCBDwf"), DrawingStart::Assembly, now()).unwrap();
    let place = |editor: &mut Editor, kind: ItemKind, points: Vec<[f64; 2]>| {
        let item = NewItem {
            kind,
            points,
            motions: Vec::new(),
            fields: Vec::new(),
        };
        let done = editor.apply(0, &Edit::Place { item }, &Clipboard::default());
        done.map(|_| editor.pages()[0].objects.len() as u32 - 1)
    };
    let page = Arc::clone(&editor.pages()[0]);
    let object = |kind: &str| page.objects.iter().position(|o| o.kind == kind).unwrap();
    let view = object("Board Assembly View") as u32;
    let pages = super::needed(editor.package(), super::PAGES).unwrap();
    let own = pages.children().next().unwrap();
    let item = own
        .at("Items")
        .unwrap()
        .children()
        .nth(view as usize)
        .unwrap();
    let shared = super::shared(editor.package(), None);
    let drawer = super::draw::Drawer::new(&shared, own, crate::special::Scope::default());
    let seen = drawer.view_place(item).unwrap();
    let on = |at: [f64; 2]| seen.place.apply(at).map(|v| v * super::canvas::MIL);
    let hole = shared
        .facts
        .holes
        .iter()
        .filter(|h| h.kind == 0)
        .max_by(|a, b| a.size.total_cmp(&b.size))
        .unwrap();
    let [l, b, r, t] = shared.facts.area_of_board();
    let part = &shared.facts.kinds[0].parts[0];
    let middle = [f64::midpoint(l, r), f64::midpoint(b, t)];
    let free = [300.0, 300.0];
    let corner = on([l, b]);
    let count = page.objects.len();
    let wanted = [
        (
            ItemKind::RadialDimension,
            "Radial Dimension",
            vec![on(hole.at), free],
        ),
        (
            ItemKind::DiametralDimension,
            "Diametral Dimension",
            vec![on(hole.at), free],
        ),
        (
            ItemKind::AngularDimension,
            "Angular Dimension",
            vec![on([middle[0], b]), on([l, middle[1]]), on(middle)],
        ),
        (
            ItemKind::OrdinateDimension,
            "Ordinate Dimension",
            vec![
                corner,
                on(hole.at),
                on([r, b]),
                [corner[0], corner[1] - 500.0],
            ],
        ),
        (ItemKind::CenterMark, "Center Mark", vec![on(hole.at)]),
        (
            ItemKind::SurfaceFinish,
            "Surface Finish",
            vec![on([middle[0], b])],
        ),
        (
            ItemKind::DetailView,
            "Board Detail View",
            vec![on(middle), on([middle[0] + 20.0, middle[1]]), free],
        ),
        (
            ItemKind::ComponentView,
            "Component View",
            vec![on(part.at), free],
        ),
        (ItemKind::RealisticView, "Board Realistic View", vec![free]),
        (ItemKind::IsometricView, "Board Isometric View", vec![free]),
        (ItemKind::RegionView, "Board Region View", vec![free]),
        (ItemKind::ViaTypeView, "Via Type View", vec![free]),
        (
            ItemKind::TransmissionLineTable,
            "Transmission Line Structure Table",
            vec![free],
        ),
        (ItemKind::Table, "Table", vec![free, [1500.0, 900.0]]),
        (
            ItemKind::Arc,
            "Arc",
            vec![free, [400.0, 300.0], [400.0, 300.0], [300.0, 400.0]],
        ),
        (ItemKind::FullCircle, "Circle", vec![free, [400.0, 300.0]]),
        (
            ItemKind::Polygon,
            "Region",
            vec![free, [400.0, 300.0], [300.0, 400.0]],
        ),
    ];
    let mut numbers = BTreeMap::new();
    for (kind, name, points) in wanted.clone() {
        let at = place(&mut editor, kind, points).unwrap_or_else(|e| panic!("{name}: {e}"));
        let page = &editor.pages()[0];
        assert_eq!(page.objects[at as usize].kind, name);
        assert!(bounds(&editor, 0, at).is_some(), "{name} isn't drawn");
        numbers.insert(name, at);
    }
    let text = |object: u32, field: &str| {
        let sections = editor.pages()[0].properties(object);
        let mut rows = sections.iter().flat_map(|s| &s.rows);
        match rows.find(|r| r.name == field).map(|r| r.value.clone()) {
            Some(crate::properties::Value::Text(words)) => words,
            other => panic!("{field}: {other:?}"),
        }
    };
    let size = |of: f64| format!("{:.2}", of * super::canvas::MIL * 0.0254);
    let shown = text(numbers["Diametral Dimension"], "Shown");
    assert!(
        shown.starts_with(&format!("Ø{}", size(hole.size))),
        "{shown}"
    );
    let shown = text(numbers["Angular Dimension"], "Shown");
    assert!(shown.starts_with("90"), "{shown}");
    assert_eq!(
        text(numbers["Component View"], "Component"),
        part.designator
    );

    // A quarter of a turn takes the arc from the first to the second quarter, and dragging makes the others larger.
    let turn = Edit::Transform {
        objects: vec![numbers["Arc"], numbers["Region"], numbers["Circle"]],
        motions: vec![Motion::Turn {
            around: free,
            quarters: 1,
        }],
        keep: false,
        side: false,
    };
    editor.apply(0, &turn, &Clipboard::default()).unwrap();
    let near = |object: u32, wanted: [f64; 4]| {
        let found = bounds(&editor, 0, object).unwrap();
        let is_same = found.iter().zip(wanted).all(|(a, b)| close(*a, b, 6.0));
        assert!(is_same, "{found:?} isn't {wanted:?}");
    };
    near(numbers["Arc"], [200.0, 300.0, 300.0, 400.0]);
    near(numbers["Region"], [200.0, 300.0, 300.0, 400.0]);
    near(numbers["Circle"], [200.0, 200.0, 400.0, 400.0]);
    let drag = |object: u32, handle: usize, to: [f64; 2]| Edit::Reshape { object, handle, to };
    for (name, handle, to) in [
        ("Arc", 1, [300.0, 500.0]),
        ("Circle", 0, [300.0, 500.0]),
        ("Region", 0, [300.0, 200.0]),
    ] {
        let edit = drag(numbers[name], handle, to);
        editor.apply(0, &edit, &Clipboard::default()).unwrap();
    }
    let near = |object: u32, wanted: [f64; 4]| {
        let found = bounds(&editor, 0, object).unwrap();
        let is_same = found.iter().zip(wanted).all(|(a, b)| close(*a, b, 6.0));
        assert!(is_same, "{found:?} isn't {wanted:?}");
    };
    near(numbers["Arc"], [100.0, 300.0, 300.0, 500.0]);
    near(numbers["Circle"], [100.0, 100.0, 500.0, 500.0]);
    near(numbers["Region"], [200.0, 200.0, 300.0, 400.0]);

    // What is round has to be clicked, and so has a view for what shows part of one.
    for (kind, points) in [
        (ItemKind::RadialDimension, vec![free, [500.0, 500.0]]),
        (ItemKind::DetailView, vec![[10.0, 10.0], [20.0, 20.0], free]),
        (ItemKind::ComponentView, vec![[10.0, 10.0], free]),
    ] {
        assert!(place(&mut editor, kind, points).is_err(), "{kind:?}");
    }
    resize_the_table(&mut editor);
    let bytes = editor.to_bytes().unwrap();
    let again = Editor::open(Path::new("New.PCBDwf"), bytes)
        .unwrap()
        .unwrap();
    assert_eq!(again.pages()[0].objects.len(), count + wanted.len());
    assert_eq!(again.document().warnings, Vec::<String>::new());
}

fn resize_the_table(editor: &mut Editor) {
    let page = editor.pages()[0].clone();
    let is_table = |o: &u32| page.properties(*o).iter().any(|s| s.title == "Cells");
    let object = (0..page.objects.len() as u32).find(is_table).unwrap();
    let set = |editor: &mut Editor, key: &str, text: &str| {
        let change = Edit::Set {
            objects: vec![object],
            record: None,
            key: key.to_owned(),
            value: FieldValue::Text(text.to_owned()),
        };
        editor.apply(0, &change, &Clipboard::default()).is_ok()
    };
    let cells = |editor: &Editor| {
        let sections = editor.pages()[0].properties(object);
        let cells = sections.iter().find(|s| s.title == "Cells").unwrap();
        cells.rows.len()
    };
    assert_eq!(cells(editor), 9);
    let area = bounds(editor, 0, object).unwrap();
    assert!(set(editor, "cell:2:2", "last"));
    assert!(set(editor, "count:rows", "5") && set(editor, "count:columns", "2"));
    assert_eq!(cells(editor), 10);
    let now = bounds(editor, 0, object).unwrap();
    assert!(close(now[0], area[0], 1.0) && close(now[3], area[3], 1.0));
    assert!(now[1] < area[1] - 1.0 && now[2] < area[2] - 1.0);
    for wrong in ["0", "-1", "two", "100000", "18446744073709551615"] {
        assert!(!set(editor, "count:rows", wrong), "{wrong}");
    }
}

#[test]
fn arcs_are_found_in_outlines() {
    use super::facts::{arc, curves};
    // A rectangle of 100 by 60 with corners of 10, and a whole circle.
    let corners = [
        ([90.0, 50.0], 0.0),
        ([10.0, 50.0], 90.0),
        ([10.0, 10.0], 180.0),
        ([90.0, 10.0], 270.0),
    ];
    let ring: Vec<_> = corners
        .iter()
        .flat_map(|(c, from)| arc(*c, 10.0, *from, from + 90.0))
        .collect();
    let found = curves(&ring);
    assert_eq!(found.len(), 4);
    for (curve, (center, _)) in found.iter().zip(corners) {
        assert!(close(curve.radius, 10.0, 1e-6));
        assert!(close(curve.center[0], center[0], 1e-6) && close(curve.center[1], center[1], 1e-6));
    }
    let mut circle = arc([5.0, 5.0], 20.0, 0.0, 360.0);
    circle.pop();
    assert_eq!(curves(&circle).len(), 1);
    // Neither a square nor an octagon is round.
    for count in [4, 8] {
        let corner = |i: usize| (i as f64 / f64::from(count) * std::f64::consts::TAU).sin_cos();
        let ring: Vec<_> = (0..count as usize)
            .map(corner)
            .map(|(y, x)| [x * 50.0, y * 50.0])
            .collect();
        assert!(curves(&ring).is_empty());
    }
}

#[test]
fn sheets_are_added_and_removed() {
    let none = Clipboard::default();
    let mut editor = open(DRAWINGS[1]);
    let before = contents(&editor);
    let count = editor.pages().len();
    let added = editor.apply(0, &Edit::AddSheet, &none).unwrap();
    assert_eq!(editor.pages().len(), count + 1);
    let item = NewItem {
        kind: ItemKind::Text,
        points: vec![[1000.0, 1000.0]],
        motions: Vec::new(),
        fields: vec![(
            "text:Text".to_owned(),
            FieldValue::Text("Seen by nobody".to_owned()),
        )],
    };
    let objects = editor.pages()[added.page].objects.len();
    editor
        .apply(added.page, &Edit::Place { item }, &none)
        .unwrap();
    assert_eq!(editor.pages()[added.page].objects.len(), objects + 1);
    editor.apply(added.page, &Edit::RemoveSheet, &none).unwrap();
    assert_eq!(editor.pages().len(), count);
    for _ in 0..3 {
        editor.undo().unwrap();
    }
    assert!(contents(&editor) == before);
    let mut blank = Editor::create(Path::new("New.PCBDwf")).unwrap();
    assert!(
        blank.apply(0, &Edit::RemoveSheet, &none).is_err(),
        "the last sheet can't go"
    );
}

#[test]
fn damaged_drawings_give_errors() {
    let bytes = std::fs::read(sample(DRAWINGS[1])).unwrap();
    let path = Path::new("Damaged.PCBDwf");
    for cut in [0, 1, 7, 100, bytes.len() / 2, bytes.len() - 1] {
        assert!(Editor::open(path, bytes[..cut].to_vec()).is_err(), "{cut}");
    }
    // Numbers and references that make no sense may leave things out, but never stop the program.
    let editor = Editor::create_drawing(path, DrawingStart::Fabrication, now()).unwrap();
    let text = String::from_utf8(editor.package().contents().streams["/Pages"].clone()).unwrap();
    for (from, to) in [
        ("<X>", "<X>-9e307"),
        ("<Id>", "<Id>x"),
        ("StyleId>", "StyleId>77"),
        ("<Y>", "<Y>NaN"),
    ] {
        let mut package = editor.package().clone();
        package.put("/Pages", Some(text.replace(from, to).into_bytes()));
        let _ = Editor::open(path, package.save().unwrap());
    }
}
