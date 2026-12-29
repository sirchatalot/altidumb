//! Boards as STEP files, read back again.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{check_all, libraries, open};
use engine::{StepOptions, export_step, step};

type Bounds = [[f64; 2]; 3];

fn bounds(points: impl Iterator<Item = [f64; 3]>) -> Bounds {
    points.fold([[f64::MAX, f64::MIN]; 3], |mut all, p| {
        for (axis, v) in p.into_iter().enumerate() {
            all[axis] = [all[axis][0].min(v), all[axis][1].max(v)];
        }
        all
    })
}

/// What comes back has every triangle of every part, where the part is on the board.
#[test]
fn boards_come_back_with_their_parts() {
    let (tried, parts) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let boards = libraries("PcbDoc").into_iter();
    let small: Vec<_> = boards
        .filter(|b| b.metadata().is_ok_and(|m| m.len() < 9_000_000))
        .collect();
    check_all(&small, |path| {
        let (_, board) = open(path);
        let page = board.pages()[0].clone();
        let stack = board.stack().unwrap_or_default();
        let (solid, thickness) = page.solid().stacked(&stack);
        let ids: BTreeSet<_> = solid
            .bodies
            .iter()
            .filter_map(|b| Some(b.model.as_ref()?.id.clone()))
            .collect();
        if solid.board.rings.is_empty() || ids.is_empty() || solid.bodies.len() > 400 {
            return Ok(());
        }
        let models: BTreeMap<_, _> = page
            .models(&ids.into_iter().collect::<Vec<_>>())
            .into_iter()
            .collect();
        let (file, warnings) = export_step(&page, &stack, &StepOptions::default());
        // Without what one of the readers can't see, there is nothing to compare.
        let with_model = solid.bodies.iter().filter(|b| b.model.is_some());
        if !with_model
            .clone()
            .all(|b| models.contains_key(&b.model.as_ref().unwrap().id))
        {
            return Ok(());
        }
        let back = step::read(&file).ok_or("nothing can be read")?;
        if back.missing > models.values().map(|m| m.missing).sum::<usize>() * solid.bodies.len() {
            return Err(format!("{} faces are missing", back.missing));
        }
        let mut wanted = 0;
        let mut points = Vec::new();
        for body in with_model {
            let own = body.model.as_ref().unwrap();
            let base = if body.is_bottom { 0.0 } else { thickness };
            for p in models[&own.id].patches.iter().flat_map(|p| &p.points) {
                let [x, y, z, at] = own.frame;
                let place = |i: usize| {
                    f64::from(p[0]) * x[i] + f64::from(p[1]) * y[i] + f64::from(p[2]) * z[i] + at[i]
                };
                points.push([place(0), place(1), place(2) + base]);
                wanted += 1;
            }
        }
        let found: Vec<_> = back
            .patches
            .iter()
            .flat_map(|p| &p.points)
            .map(|p| p.map(f64::from))
            .collect();
        if warnings.is_empty() && found.len() < wanted {
            return Err(format!(
                "{} corners instead of at least {wanted}",
                found.len()
            ));
        }
        // The board itself, and outlines of parts without a model, are there as well.
        for body in solid.bodies.iter().filter(|b| b.model.is_none()) {
            let z = if body.is_bottom {
                [-body.high, -body.low]
            } else {
                [thickness + body.low, thickness + body.high]
            };
            points.extend(
                body.shape.rings[0]
                    .chunks(2)
                    .flat_map(|p| z.map(|z| [p[0].into(), p[1].into(), z])),
            );
        }
        let edge = &solid.board.rings[0];
        points.extend(
            edge.chunks(2)
                .flat_map(|p| [0.0, thickness].map(|z| [p[0].into(), p[1].into(), z])),
        );
        let (own, other) = (bounds(points.into_iter()), bounds(found.into_iter()));
        let is_near = own
            .iter()
            .flatten()
            .zip(other.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 1.0);
        if !is_near {
            return Err(format!("{other:?} instead of {own:?}"));
        }
        let colors: BTreeSet<_> = back.patches.iter().filter_map(|p| p.color).collect();
        if colors.len() < 2 {
            return Err("the colors are gone".into());
        }
        tried.fetch_add(1, Ordering::Relaxed);
        parts.fetch_add(solid.bodies.len(), Ordering::Relaxed);
        Ok(())
    });
    let (tried, parts) = (tried.into_inner(), parts.into_inner());
    assert!(tried > 5 && parts > 200, "{tried} boards, {parts} parts");
}

/// Holes are there from the size on that was asked for, and a board without parts has none.
#[test]
fn the_board_alone_has_its_holes() {
    let path = libraries("PcbDoc")
        .into_iter()
        .find(|p| p.ends_with("USB Power Adapter.PcbDoc"))
        .unwrap();
    let (_, board) = open(&path);
    let page = &board.pages()[0];
    let stack = board.stack().unwrap();
    let faces = |smallest_hole: f64| {
        let how = StepOptions {
            parts: false,
            smallest_hole,
        };
        let (file, warnings) = export_step(page, &stack, &how);
        assert!(warnings.is_empty());
        let text = String::from_utf8(file.clone()).unwrap();
        assert_eq!(text.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE").count(), 1);
        let model = step::read(&file).unwrap();
        assert_eq!(model.missing, 0);
        (model.faces, text.matches("CYLINDRICAL_SURFACE").count())
    };
    let (none, few, all) = (faces(10_000.0), faces(100.0), faces(0.0));
    assert_eq!(none.1, 0);
    assert!(few.1 >= 2, "{few:?}");
    assert!(all.0 > few.0 && all.1 >= few.1, "{all:?}");
}
