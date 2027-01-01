//! Changing polygons of real boards: their outlines, their order, putting them away, and hatching.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use common::{check_lists, streams};
use engine::copper::{Copper, Outline, gap, inside};
use engine::{BorderChange, Clipboard, Edit, Editor, Page, PolygonEntry, Value};

type At = [f64; 2];

fn boards() -> Vec<PathBuf> {
    common::libraries("PcbDoc")
}

fn board(name: &str) -> Editor {
    let path = boards().into_iter().find(|p| p.ends_with(name)).unwrap();
    common::open(&path).1
}

fn apply(editor: &mut Editor, edit: &Edit) -> Vec<u32> {
    let none = Clipboard::default();
    editor.apply(0, edit, &none).unwrap().objects
}

/// How many violations there are of poured copper that is too near to other copper, and how many
/// connections are missing.
fn problems(page: &Page) -> (usize, usize) {
    let found = page.check_rules();
    let count = |kinds: &[&str]| {
        let own = found.iter().filter(|v| kinds.contains(&v.rule.as_str()));
        own.count()
    };
    (
        count(&["Clearance", "ShortCircuit"]),
        count(&["UnRoutedNet"]),
    )
}

/// Copper that was poured, by the objects that are part of a polygon.
fn poured(page: &Page) -> Vec<Copper> {
    let pieces = page.copper().iter().cloned();
    pieces.filter(|c| c.anchors.is_empty()).collect()
}

/// One object of a polygon that has copper.
fn object_of(page: &Page, entry: &PolygonEntry) -> Option<u32> {
    (0..page.objects.len() as u32).find(|o| page.polygon_of(*o) == Some(entry.index))
}

fn area(ring: &[At]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    let sum = ring
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1]);
    (sum.sum::<f64>() / 2.0).abs()
}

/// The largest polygon with copper and straight sides.
fn largest(page: &Page) -> Option<(PolygonEntry, u32)> {
    let mut all = page.polygons();
    all.retain(|p| !p.shelved && !p.modified);
    all.sort_by(|a, b| b.area.total_cmp(&a.area));
    all.into_iter()
        .find_map(|p| object_of(page, &p).map(|object| (p, object)))
}

#[test]
fn outlines_are_reshaped_and_poured_again() {
    let counts = Mutex::new((0, 0));
    // Where a side is off the board, a corner more on it can change nothing about the copper.
    let (unchanged, cut_off) = (Mutex::new(0), Mutex::new(0));
    common::check_all(&boards(), |path: &Path| {
        let (bytes, mut editor) = common::open(path);
        let original = streams(bytes);
        if editor.pages()[0].polygons().is_empty() {
            return Ok(());
        }
        // What the pour itself would change isn't what this is about.
        apply(&mut editor, &Edit::Repour { objects: None });
        let page = editor.pages()[0].clone();
        let Some((polygon, object)) = largest(&page) else {
            editor.undo().ok();
            return Ok(());
        };
        let before = problems(&page);
        let handles = editor.handles(0, object);
        let count = handles.len() / 2;
        assert!(count >= 3 && handles.len() == 2 * count, "{path:?}");
        let corners = &handles[..count];
        // Toward the middle, so that it doesn't leave the board.
        let sum = corners
            .iter()
            .fold([0.0; 2], |s, c| [s[0] + c[0], s[1] + c[1]]);
        let middle = sum.map(|v| v / count as f64);
        let toward = |p: At| [0, 1].map(|i| p[i] + (middle[i] - p[i]) * 0.1);
        let edits = [
            Edit::Reshape {
                object,
                handle: 0,
                to: toward(handles[0]),
            },
            Edit::Reshape {
                object,
                handle: count,
                to: toward(handles[count]),
            },
            Edit::SplitSide {
                object,
                handle: count,
                to: toward(handles[count]),
            },
            Edit::Outline {
                object,
                change: BorderChange::Cut {
                    handle: 0,
                    to: toward(handles[0]),
                    size: 20.0,
                    round: false,
                },
            },
        ];
        for edit in &edits {
            // While it is dragged one sees the new outline, and not the copper of the old one.
            let shown = editor.preview(0, edit, &Clipboard::default()).unwrap();
            let layers = shown.scene.layers.iter();
            let drawn: Vec<[f32; 4]> = layers
                .flat_map(|l| l.shapes.iter().map(scene::Shape::bounds))
                .collect();
            let ends = drawn
                .iter()
                .flat_map(|b| [[b[0], b[1]], [b[2], b[3]], [b[0], b[3]], [b[2], b[1]]]);
            let ends: Vec<At> = ends.map(|p| p.map(f64::from)).collect();
            let selected = apply(&mut editor, edit);
            let new = editor.handles(0, selected[0]);
            for corner in &new[..new.len() / 2] {
                let far = ends.iter().map(|p| gap(*p, *corner));
                let far = far.fold(f64::INFINITY, f64::min);
                assert!(far < 30.0, "{}: {far} from {corner:?}", path.display());
            }
            assert!(!drawn.is_empty());
            let after = editor.pages()[0].clone();
            let of = |page: &Page| {
                let all = page.polygons();
                all.into_iter().find(|p| p.index == polygon.index).unwrap()
            };
            let new = editor.handles(0, selected[0]);
            // Both have a corner more.
            let is_split = matches!(edit, Edit::SplitSide { .. } | Edit::Outline { .. });
            // Some files have the first corner twice. Cut off, it is there once.
            let is_twin = |n: usize| gap(handles[0], handles[n]) < 0.01;
            let twins = [1, count - 1].into_iter().filter(|n| is_twin(*n)).count();
            // Beside an arc it can't be cut off, and only moves.
            let is_straight = |n: usize| {
                let (a, b) = (handles[n], handles[(n + 1) % count]);
                gap(
                    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
                    handles[count + n],
                ) < 0.01
            };
            let is_cut = is_straight(0) && is_straight(count - 1);
            let wanted = match edit {
                Edit::Outline { .. } => count - twins + usize::from(is_cut),
                Edit::SplitSide { .. } => count + 1,
                _ => count,
            };
            *cut_off.lock().unwrap() += usize::from(is_cut);
            assert_eq!(new.len() / 2, wanted);
            if (of(&after).area - polygon.area).abs() < 1.0 {
                if !is_split {
                    return Err(format!("{edit:?} changed nothing"));
                }
                *unchanged.lock().unwrap() += 1;
            }
            // All copper is inside the outline, which has no arcs that matter on these boards.
            let ring = &new[..new.len() / 2];
            let slack = 2.0 + (of(&after).area - area(ring)).abs().sqrt();
            for &piece in &selected {
                let copper = after.copper();
                let own = copper.iter().filter(|c| c.object == piece);
                for point in own.flat_map(|c| &c.outline.points) {
                    let edge = Outline::area(ring.to_vec(), Vec::new());
                    let at = Outline::line(vec![*point], 0.0);
                    if !inside(ring, *point) && edge.distance(&at, slack) >= slack {
                        return Err(format!("{point:?} is outside after {edit:?}"));
                    }
                }
            }
            let now = problems(&after);
            if now.0 > before.0 {
                return Err(format!("{edit:?}: {now:?} instead of {before:?}"));
            }
            check_lists(&streams(editor.to_bytes().unwrap()))?;
            editor.undo().unwrap();
        }
        editor.undo().unwrap();
        if streams(editor.to_bytes().unwrap()) != original {
            return Err("undo left something".to_owned());
        }
        let mut counts = counts.lock().unwrap();
        *counts = (counts.0 + 1, counts.1 + edits.len());
        Ok(())
    });
    let (polygons, edits) = *counts.lock().unwrap();
    assert!(*unchanged.lock().unwrap() <= 1);
    // Each edit counts it.
    assert!(*cut_off.lock().unwrap() >= 4 * 12);
    assert!(
        polygons >= 14 && edits == 4 * polygons,
        "{polygons} {edits}"
    );
}

/// Every polygon of every sample: putting a corner where it is changes nothing in the file.
#[test]
fn outlines_are_understood() {
    let mut count = 0;
    for path in boards() {
        let (bytes, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let package = altium_io::Package::open(bytes).unwrap();
        let Some(records) = package.records("/Polygons6/Data") else {
            continue;
        };
        let all = page.polygons();
        for entry in &all {
            let fields = records.items[entry.index].params().unwrap();
            let number = |key: String| -> f64 {
                let text = fields.get(&key).unwrap();
                text.trim().trim_end_matches("mil").parse().unwrap()
            };
            let Some(object) = object_of(&page, entry) else {
                continue;
            };
            let handles = editor.handles(0, object);
            let corners = handles.len() / 2;
            for (n, at) in handles[..corners].iter().enumerate() {
                let stored = [number(format!("VX{n}")), number(format!("VY{n}"))];
                assert!(gap(*at, stored) < 1e-6);
                // The middle of an arc is as far from its center as its ends.
                if number(format!("KIND{n}")) != 0.0 {
                    let center = [number(format!("CX{n}")), number(format!("CY{n}"))];
                    let radius = number(format!("R{n}"));
                    let away = gap(handles[corners + n], center);
                    assert!((away - radius).abs() < 0.01, "{away} instead of {radius}");
                }
            }
            count += 1;
        }
    }
    assert!(count > 100, "{count}");
}

#[test]
fn shelved_polygons_stay_away_until_they_are_restored() {
    let mut editor = board("odrive/v3/PCB.PcbDoc");
    apply(&mut editor, &Edit::Repour { objects: None });
    let page = editor.pages()[0].clone();
    let bytes = streams(editor.to_bytes().unwrap());
    let size = |page: &Page| -> f64 {
        let outline = |c: &Copper| {
            let holes = c.outline.holes.iter().map(|h| area(h)).sum::<f64>();
            area(&c.outline.points) - holes
        };
        poured(page).iter().map(outline).sum()
    };
    let set = |shelved: bool, page: &Page| {
        let mut polygons = page.polygons();
        polygons.iter_mut().for_each(|p| p.shelved = shelved);
        Edit::Polygons { polygons }
    };
    let copper = poured(&page).len();
    assert!(copper > 20);
    apply(&mut editor, &set(true, &page));
    let away = editor.pages()[0].clone();
    let own_regions = poured(&away).len();
    assert!(own_regions < copper / 2, "{own_regions} of {copper}");
    assert!(away.polygons().iter().all(|p| p.shelved && !p.modified));
    assert!(!away.objects.iter().any(|o| o.kind == "Polygon"));
    // Repouring everything leaves shelved polygons alone without failing, while Repour Selected
    // with nothing selected still asks for a polygon.
    let none = Clipboard::default();
    editor
        .apply(0, &Edit::Repour { objects: None }, &none)
        .unwrap();
    let still_away = editor.pages()[0].clone();
    assert_eq!(poured(&still_away).len(), own_regions);
    assert!(
        still_away
            .polygons()
            .iter()
            .all(|p| p.shelved && !p.modified)
    );
    assert!(
        editor
            .apply(
                0,
                &Edit::Repour {
                    objects: Some(Vec::new())
                },
                &none
            )
            .is_err()
    );
    let all = page.polygons().len();
    apply(&mut editor, &set(false, &away));
    let back = editor.pages()[0].clone();
    assert_eq!(back.polygons().iter().filter(|p| !p.shelved).count(), all);
    let (old, new) = (size(&page), size(&back));
    assert!((old - new).abs() < 1.0, "{new} instead of {old}");
    editor.undo().unwrap();
    editor.undo().unwrap();
    assert!(streams(editor.to_bytes().unwrap()) == bytes);
}

/// A small polygon inside a large one gets its room only if it is poured first.
#[test]
fn the_order_decides_who_makes_way() {
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let square = |x: f64, side: f64| {
        let points = [[x, x], [x + side, x], [x + side, x + side], [x, x + side]];
        Edit::Place {
            item: engine::NewItem {
                kind: engine::ItemKind::PolygonPour,
                points: points.to_vec(),
                motions: Vec::new(),
                fields: vec![("Layer".to_owned(), Value::Choice(1))],
            },
        }
    };
    apply(&mut editor, &square(0.0, 1000.0));
    apply(&mut editor, &square(400.0, 200.0));
    // The second one finds no room, because the first covers all of its place.
    let page = editor.pages()[0].clone();
    assert_eq!(poured(&page).len(), 1);
    let mut polygons = page.polygons();
    assert_eq!(polygons.len(), 2);
    let (first, second) = (polygons[0].order, polygons[1].order);
    (polygons[0].order, polygons[1].order) = (second, first);
    apply(&mut editor, &Edit::Polygons { polygons });
    let page = editor.pages()[0].clone();
    let copper = poured(&page);
    assert_eq!(copper.len(), 2);
    let hole = copper.iter().find_map(|c| c.outline.holes.first()).unwrap();
    // 10 mil on each side, with round corners.
    let expected = 220.0 * 220.0 - (4.0 - std::f64::consts::PI) * 100.0;
    assert!((area(hole) - expected).abs() < 20.0, "{}", area(hole));
    // Moving the small one takes the hole along.
    let small = page
        .polygons()
        .into_iter()
        .find(|p| p.area < 50_000.0)
        .unwrap();
    let object = object_of(&page, &small).unwrap();
    let by = [100.0, 50.0];
    let motions = vec![engine::Motion::Move { by }];
    apply(
        &mut editor,
        &Edit::Transform {
            objects: vec![object],
            motions,
            keep: false,
            side: false,
        },
    );
    let moved = poured(&editor.pages()[0]);
    let hole = moved.iter().find_map(|c| c.outline.holes.first()).unwrap();
    let low = hole
        .iter()
        .fold([f64::MAX; 2], |l, p| [l[0].min(p[0]), l[1].min(p[1])]);
    assert!(gap(low, [390.0 + by[0], 390.0 + by[1]]) < 0.5, "{low:?}");
}

#[test]
fn hatched_polygons_keep_the_rules() {
    let set = |objects: Vec<u32>, key: &str, value: Value| Edit::Set {
        objects,
        record: None,
        key: key.to_owned(),
        value,
    };
    let mut lines = 0;
    for name in [
        "USB2CAN.PcbDoc",
        "lorabug/PCBFireflyCaseV4.PcbDoc",
        "TestData/SPI Isolator.PcbDoc",
    ] {
        let mut editor = board(name);
        apply(&mut editor, &Edit::Repour { objects: None });
        let page = editor.pages()[0].clone();
        let before = problems(&page);
        let (polygon, object) = largest(&page).unwrap();
        let solid_bytes = streams(editor.to_bytes().unwrap());
        for mode in 0..4 {
            let selected = apply(
                &mut editor,
                &set(vec![object], "FillMode", Value::Choice(1)),
            );
            // As fine as solid copper gets, so that tracks fit wherever that does.
            let width = set(selected, "HatchWidth", Value::Length(5.0));
            let selected = apply(&mut editor, &width);
            apply(
                &mut editor,
                &set(vec![selected[0]], "HatchMode", Value::Choice(mode)),
            );
            let after = editor.pages()[0].clone();
            let copper = poured(&after);
            let is_poured = |o: u32| copper.iter().any(|c| c.object == o);
            let own: Vec<_> = after
                .objects
                .iter()
                .enumerate()
                .filter(|(i, o)| o.kind == "Track" && is_poured(*i as u32))
                .map(|(i, _)| i as u32)
                .collect();
            assert!(own.len() > 100, "{name}: {}", own.len());
            lines += own.len();
            let nets: Vec<_> = own.iter().map(|o| after.net_name(*o)).collect();
            assert!(nets.iter().all(|n| *n == polygon.net.as_deref()));
            // No rule is broken that wasn't, and everything stays connected.
            let now = problems(&after);
            assert!(
                now.0 <= before.0 && now.1 <= before.1,
                "{name}: {now:?} {before:?}"
            );
            check_lists(&streams(editor.to_bytes().unwrap())).unwrap();
            // The first mode is the one it starts with, which may be no change.
            let mut steps = 0;
            while streams(editor.to_bytes().unwrap()) != solid_bytes && steps < 3 {
                editor.undo().unwrap();
                steps += 1;
            }
            assert!(steps >= 2);
            assert!(streams(editor.to_bytes().unwrap()) == solid_bytes);
        }
        // Only its edges.
        let selected = apply(
            &mut editor,
            &set(vec![object], "FillMode", Value::Choice(2)),
        );
        let edges = editor.pages()[0].clone();
        assert!(
            selected
                .iter()
                .all(|o| edges.objects[*o as usize].kind == "Track")
        );
        let object = selected[0];
        // And back to what it was.
        apply(
            &mut editor,
            &set(vec![object], "FillMode", Value::Choice(0)),
        );
        let solid = editor.pages()[0].clone();
        assert_eq!(poured(&solid).len(), poured(&page).len());
        assert_eq!(problems(&solid), before);
    }
    assert!(lines > 10_000, "{lines}");
}

#[test]
fn a_click_takes_what_is_drawn_in_front() {
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let place = |kind, points: &[At], layer| Edit::Place {
        item: engine::NewItem {
            kind,
            points: points.to_vec(),
            motions: Vec::new(),
            fields: vec![("Layer".to_owned(), Value::Choice(layer))],
        },
    };
    let square = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [0.0, 1000.0]];
    let (polygon, track) = (engine::ItemKind::PolygonPour, engine::ItemKind::Track);
    apply(&mut editor, &place(polygon, &square, 32));
    apply(
        &mut editor,
        &place(track, &[[100.0, 500.0], [900.0, 500.0]], 1),
    );
    let page = editor.pages()[0].clone();
    let first = |shown: &[i32]| {
        let order = |i: usize| shown.iter().position(|id| *id == page.layers[i].id);
        let found = page.hit([500.0, 500.0], 1.0, order);
        page.objects[found[0] as usize].kind
    };
    // The current layer comes last in the drawing order.
    assert_eq!(first(&[32, 1]), "Track");
    assert_eq!(first(&[1, 32]), "Region");
    assert_eq!(first(&[1]), "Track");
}

/// The outlines of samples have rounded corners, corners that are there twice, and both together.
#[test]
fn moving_a_side_changes_nothing_else() {
    let mut count = 0;
    for path in boards() {
        let (_, mut editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let Some((polygon, object)) = largest(&page) else {
            continue;
        };
        let handles = editor.handles(0, object);
        let corners = handles.len() / 2;
        // Its longest side that is level or upright, with sides at right angles behind its corners.
        let ends = |n: usize| (handles[n], handles[(n + 1) % corners]);
        let is_straight = |n: usize| {
            let (a, b) = ends(n);
            let is_middle = gap(
                handles[corners + n],
                [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
            );
            is_middle < 1e-6 && ((a[0] - b[0]).abs() < 0.001 || (a[1] - b[1]).abs() < 0.001)
        };
        let straight = (0..corners).filter(|n| is_straight(*n));
        let size = |n: usize| gap(ends(n).0, ends(n).1);
        let Some(side) = straight.max_by(|a, b| size(*a).total_cmp(&size(*b))) else {
            continue;
        };
        // 20 mil toward the middle of the polygon.
        let (a, b) = ends(side);
        let across = if (a[0] - b[0]).abs() < 0.001 { 0 } else { 1 };
        let all = || handles[..corners].iter().map(|p| p[across]);
        let (low, high) = (
            all().fold(f64::MAX, f64::min),
            all().fold(f64::MIN, f64::max),
        );
        if a[across] != low && a[across] != high || high - low < 200.0 {
            continue;
        }
        let mut to = handles[corners + side];
        to[across] += if a[across] == low { 20.0 } else { -20.0 };
        let edit = Edit::Reshape {
            object,
            handle: corners + side,
            to,
        };
        let selected = apply(&mut editor, &edit);
        let new = editor.handles(0, selected[0]);
        assert_eq!(new.len(), handles.len());
        // Only what is near that side moved.
        let mut slanted = false;
        for (old, new) in handles[..corners].iter().zip(&new) {
            let moved = [new[0] - old[0], new[1] - old[1]];
            // Beside a slanted side, corners slide along it.
            let along = moved[1 - across].abs();
            let is_slanted = (along - 20.0).abs() < 0.001;
            assert!(
                along < 0.001 || is_slanted,
                "{} {old:?} {new:?}",
                path.display()
            );
            slanted |= is_slanted;
            let by = moved[across].abs();
            assert!(
                by < 0.001 || (by - 20.0).abs() < 0.001,
                "{} {by}",
                path.display()
            );
        }
        let after = editor.pages()[0].polygons();
        let after = after.iter().find(|p| p.index == polygon.index).unwrap();
        assert!(after.area < polygon.area - 20.0 * (size(side) - 20.0));
        count += usize::from(!slanted);
    }
    assert!(count >= 8, "{count}");
}

/// Altium leaves the copper of polygons in the file when it shelves them, and only their flag says so.
#[test]
fn polygons_that_altium_shelved_have_no_copper() {
    let mut count = 0;
    for path in common::libraries("PcbDoc") {
        let mut bytes = std::fs::read(&path).unwrap();
        let copper = |editor: &Editor| {
            let page = &editor.pages()[0];
            let own: Vec<_> = page.polygons().iter().map(|p| p.shelved).collect();
            let count = page
                .objects
                .iter()
                .filter(|o| o.kind != "Connection")
                .count();
            (count, own)
        };
        let (before, polygons) = copper(&Editor::open(&path, bytes.clone()).unwrap().unwrap());
        // As long as before, so that nothing else in the file has to change.
        const NO: &[u8] = b"|SHELVED=FALSE|";
        let found = bytes
            .windows(NO.len())
            .enumerate()
            .filter(|(_, w)| *w == NO);
        let found: Vec<usize> = found.map(|(at, _)| at).collect();
        for at in found {
            bytes[at..at + NO.len()].copy_from_slice(b"|SHELVED=TRUE||");
        }
        let mut editor = Editor::open(&path, bytes).unwrap().unwrap();
        let (after, now) = copper(&editor);
        if polygons.is_empty() || now.contains(&false) {
            // Without any, or from a version that has no such flag.
            continue;
        }
        assert!(after < before, "{}: {after} of {before}", path.display());
        // Restoring it pours it again.
        let mut polygons = editor.pages()[0].polygons();
        polygons.iter_mut().for_each(|p| p.shelved = false);
        let edit = Edit::Polygons { polygons };
        editor.apply(0, &edit, &Clipboard::default()).unwrap();
        let (restored, _) = copper(&editor);
        assert!(restored > after, "{}: {restored}", path.display());
        count += 1;
    }
    println!("{count} boards");
    assert!(count > 3);
}

fn via(at: At, net: &str) -> Edit {
    Edit::Place {
        item: engine::NewItem {
            kind: engine::ItemKind::Via,
            points: vec![at],
            motions: Vec::new(),
            fields: vec![("Net".into(), Value::Text(net.into()))],
        },
    }
}

/// With the preference for it, a polygon makes way for what is put into it, and fills the place again.
#[test]
fn polygons_are_poured_again_around_what_changes() {
    let mut tried = 0;
    for name in [
        "odrive/v3/PCB.PcbDoc",
        "PCBFireflyCaseV4.PcbDoc",
        "USB2CAN.PcbDoc",
    ] {
        let mut editor = board(name);
        apply(&mut editor, &Edit::Repour { objects: None });
        let page = editor.pages()[0].clone();
        let bytes = streams(editor.to_bytes().unwrap());
        let before = problems(&page);
        // Somewhere in poured copper with room around it, for a net that isn't the polygon's.
        let copper = page.copper();
        let areas: Vec<_> = copper
            .iter()
            .filter(|c| page.polygon_of(c.object).is_some())
            .collect();
        let others: Vec<_> = copper
            .iter()
            .filter(|c| page.polygon_of(c.object).is_none())
            .collect();
        let places = areas.iter().flat_map(|c| {
            let [left, bottom, right, top] = c.bounds;
            let steps =
                |from: f64, to: f64| (1..12).map(move |i| from + (to - from) * f64::from(i) / 12.0);
            steps(left, right).flat_map(move |x| steps(bottom, top).map(move |y| ([x, y], c.net)))
        });
        let is_free = |(at, _): &(At, Option<u32>)| {
            let disc = Outline::line(vec![*at], 50.0);
            areas.iter().any(|c| c.outline.distance(&disc, 1.0) <= 0.0)
                && others
                    .iter()
                    .all(|c| c.outline.distance(&disc, 60.0) > 40.0)
        };
        let Some((at, own)) = { places }.find(is_free) else {
            continue;
        };
        tried += 1;
        let other = page
            .nets
            .iter()
            .enumerate()
            .find(|(i, n)| Some(*i as u32) != own && n.objects.len() > 3);
        let edit = via(at, &other.unwrap().1.name);
        apply(&mut editor, &edit);
        let plain = problems(&editor.pages()[0]).0;
        assert!(plain > before.0, "{name}: {plain} violations, as before");
        editor.undo().unwrap();

        let repouring = Clipboard::default().repouring(true);
        let done = editor.apply(0, &edit, &repouring).unwrap();
        let now = editor.pages()[0].clone();
        assert_eq!(problems(&now).0, before.0, "{name}");
        // What was added is selected, although other copper has other numbers now.
        let added = &now.objects[done.objects[0] as usize];
        assert_eq!((added.kind, done.objects.len()), ("Via", 1), "{name}");
        check_lists(&streams(editor.to_bytes().unwrap())).unwrap();
        // Once it is gone, the copper is as it was. All of it is a single step to undo each time.
        let gone = Edit::Delete {
            objects: done.objects.clone(),
        };
        editor.apply(0, &gone, &repouring).unwrap();
        let size = |page: &Page| -> f64 {
            let pieces = page
                .copper()
                .iter()
                .filter(|c| page.polygon_of(c.object).is_some());
            pieces
                .map(|c| {
                    area(&c.outline.points) - c.outline.holes.iter().map(|h| area(h)).sum::<f64>()
                })
                .sum()
        };
        let (old, new) = (size(&page), size(&editor.pages()[0]));
        assert!((old - new).abs() < 5.0, "{name}: {new} instead of {old}");
        editor.undo().unwrap();
        editor.undo().unwrap();
        assert!(streams(editor.to_bytes().unwrap()) == bytes, "{name}");
    }
    assert_eq!(tried, 3);
}

#[test]
fn polygons_are_copied_and_poured_where_they_go() {
    let mut editor = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let square = Edit::Place {
        item: engine::NewItem {
            kind: engine::ItemKind::PolygonPour,
            points: vec![
                [1000.0, 1000.0],
                [2000.0, 1000.0],
                [2000.0, 2000.0],
                [1000.0, 2000.0],
            ],
            motions: Vec::new(),
            fields: Vec::new(),
        },
    };
    let own = apply(&mut editor, &square);
    // In the way of the copy.
    apply(
        &mut editor,
        &Edit::Place {
            item: engine::NewItem {
                kind: engine::ItemKind::Pad,
                points: vec![[4500.0, 1500.0]],
                motions: Vec::new(),
                fields: Vec::new(),
            },
        },
    );
    let page = editor.pages()[0].clone();
    let object = object_of(&page, &page.polygons()[0]).unwrap();
    assert_eq!(own.len(), 1);
    let copied = editor.copy(0, &[object]).unwrap();
    let motions = vec![engine::Motion::Move { by: [3000.0, 0.0] }];
    let done = editor
        .apply(
            0,
            &Edit::Paste {
                motions,
                reset_designators: false,
            },
            &copied,
        )
        .unwrap();
    let page = editor.pages()[0].clone();
    let all = page.polygons();
    assert_eq!(all.len(), 2);
    assert!(
        all[0].name != all[1].name && all[0].order != all[1].order,
        "{all:?}"
    );
    assert_eq!(all[1].index, page.polygon_of(done.objects[0]).unwrap());
    let copper = page.copper();
    let new: Vec<_> = copper
        .iter()
        .filter(|c| page.polygon_of(c.object) == Some(1))
        .collect();
    assert_eq!(new.len(), 1);
    let bounds = new[0].bounds.map(f64::round);
    assert_eq!(bounds, [4000.0, 1000.0, 5000.0, 2000.0]);
    assert_eq!(new[0].outline.holes.len(), 1, "it makes way for the pad");
    check_lists(&streams(editor.to_bytes().unwrap())).unwrap();
    editor.undo().unwrap();
    assert_eq!(editor.pages()[0].polygons().len(), 1);
}

/// Another board may have a net of the same name, or not. Without one, the polygon has no net, as tracks do.
#[test]
fn polygons_go_to_another_board() {
    let from = board("PCBFireflyCaseV4.PcbDoc");
    let page = from.pages()[0].clone();
    let (entry, object) = largest(&page).unwrap();
    let net = entry.net.clone().unwrap();
    let copied = from.copy(0, &[object]).unwrap();
    let corners = from.handles(0, object);
    let low = [0, 1].map(|axis| corners.iter().map(|c| c[axis]).fold(f64::MAX, f64::min));
    let new = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let boards = [
        (board("PCBFireflyCaseV2.PcbDoc"), [0.0; 2], Some(&*net)),
        (new, low.map(|v| 1500.0 - v), None),
    ];
    for (mut to, by, net) in boards {
        let before = to.pages()[0].clone();
        let bytes = streams(to.to_bytes().unwrap());
        let motions = vec![engine::Motion::Move { by }];
        let done = to
            .apply(
                0,
                &Edit::Paste {
                    motions,
                    reset_designators: false,
                },
                &copied,
            )
            .unwrap();
        let after = to.pages()[0].clone();
        assert_eq!(after.polygons().len(), before.polygons().len() + 1);
        let new = after.polygon_of(done.objects[0]).unwrap();
        let new = &after.polygons()[new];
        assert_eq!((new.net.as_deref(), new.layer), (net, entry.layer));
        assert_eq!(after.nets.len(), before.nets.len());
        // It has its shape. Without a net it may have no copper, because it removes what is dead.
        let grown = (new.area - entry.area).abs() / entry.area;
        assert!(grown < 0.001, "{} instead of {}", new.area, entry.area);
        check_lists(&streams(to.to_bytes().unwrap())).unwrap();
        to.undo().unwrap();
        assert!(streams(to.to_bytes().unwrap()) == bytes);
    }
}
