//! Teardrops: their shape compared with Altium's and with their sizes, and that they break nothing.

mod common;

use std::collections::BTreeSet;

use engine::copper::{Copper, Outline};
use engine::{
    Clipboard, Edit, Editor, ItemKind, Motion, NewItem, Page, Size, TeardropOptions, Value,
};
use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use i_overlay::float::single::SingleFloatOverlay;

fn drops(page: &Page) -> Vec<Copper> {
    let own = page.teardrops_on(None);
    let copper = page.copper().iter().cloned();
    copper.filter(|c| own.contains(&c.object)).collect()
}

fn apply(editor: &mut Editor, edit: Edit) -> engine::Result<engine::Outcome> {
    editor.apply(0, &edit, &Clipboard::default())
}

fn place(editor: &mut Editor, kind: ItemKind, points: &[[f64; 2]], fields: &[(&str, Value)]) {
    let mut fields: Vec<_> = fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    fields.push(("Net".to_owned(), Value::Text("GND".to_owned())));
    let item = NewItem {
        kind,
        points: points.to_vec(),
        motions: Vec::new(),
        fields,
    };
    apply(editor, Edit::Place { item }).unwrap();
}

/// A sample with everything taken away but its nets, one of which is `GND`.
fn board() -> Editor {
    let path = common::libraries("PcbDoc");
    let path = path.iter().find(|p| p.ends_with("USB2CAN.PcbDoc")).unwrap();
    let (_, mut editor) = common::open(path);
    let page = editor.pages()[0].clone();
    let objects = page.in_area([-1e9, -1e9, 1e9, 1e9], true, |_| true);
    apply(&mut editor, Edit::Delete { objects }).unwrap();
    assert!(editor.pages()[0].copper().is_empty());
    editor
}

fn track(editor: &mut Editor, from: [f64; 2], to: [f64; 2], width: f64) {
    let fields = [("Layer", Value::Choice(1)), ("Width", Value::Length(width))];
    place(editor, ItemKind::Track, &[from, to], &fields);
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn sizes_are_percentages_of_pads_and_tracks() {
    let only = TeardropOptions {
        vias: None,
        pads: None,
        tracks: None,
        junctions: None,
        ..TeardropOptions::default()
    };
    let size = |length, width| Some(Size { length, width });
    for curved in [false, true] {
        // A via of 50 mil with 30 and 70 percent: 15 mil past where the track's edges leave it,
        // which is 24.495 mil from its middle, and 35 mil wide.
        let mut editor = board();
        let via = [
            ("Diameter", Value::Length(50.0)),
            ("HoleSize", Value::Length(28.0)),
        ];
        place(&mut editor, ItemKind::Via, &[[1000.0, 1000.0]], &via);
        track(&mut editor, [1000.0, 1000.0], [1300.0, 1000.0], 10.0);
        let options = TeardropOptions {
            vias: size(30.0, 70.0),
            curved,
            ..only.clone()
        };
        apply(&mut editor, Edit::Teardrops { options }).unwrap();
        let page = editor.pages()[0].clone();
        let found = drops(&page);
        let [drop] = &found[..] else {
            panic!("{} teardrops", found.len());
        };
        let [left, bottom, right, top] = drop.bounds;
        assert!(close(right, 1039.495), "{:?}", drop.bounds);
        assert!(
            close(top - bottom, 35.0) && left < 1025.0,
            "{:?}",
            drop.bounds
        );
        // At the tip, it is as wide as the track.
        let tip = drop.outline.points.iter().filter(|p| p[0] > 1039.4);
        let tip: Vec<f64> = tip.map(|p| p[1]).collect();
        assert!(tip.len() == 2 && close((tip[0] - tip[1]).abs(), 10.0));
        // Straight sides are wider in the middle than curved ones.
        let dot = Outline::line(vec![[1030.0, 1009.0]], 0.0);
        assert_eq!(drop.outline.distance(&dot, 1.0) > 0.0, curved);

        // A track of 10 mil into one of 30 mil: 10 mil past where it leaves the round end of that.
        let mut editor = board();
        track(&mut editor, [1000.0, 1000.0], [1000.0, 1300.0], 30.0);
        track(&mut editor, [1000.0, 1000.0], [1000.0, 700.0], 10.0);
        let options = TeardropOptions {
            tracks: Some(100.0),
            curved,
            ..only.clone()
        };
        apply(&mut editor, Edit::Teardrops { options }).unwrap();
        let found = drops(&editor.pages()[0]);
        let [drop] = &found[..] else {
            panic!("{} teardrops", found.len());
        };
        let [left, bottom, right, _] = drop.bounds;
        assert!(close(bottom, 975.858), "{:?}", drop.bounds);
        assert!((right - left - 30.0).abs() < 0.2, "{:?}", drop.bounds);

        // A track that ends on another of 20 mil: half of that further on both sides, and as far
        // along itself as it is wide.
        // It's the same whether the other one is in one piece or in two.
        for pieces in [&[800.0, 1200.0][..], &[800.0, 1000.0, 1200.0]] {
            let mut editor = board();
            for ends in pieces.windows(2) {
                track(&mut editor, [ends[0], 1000.0], [ends[1], 1000.0], 20.0);
            }
            track(&mut editor, [1000.0, 1000.0], [1000.0, 1300.0], 10.0);
            let options = TeardropOptions {
                junctions: size(100.0, 300.0),
                curved,
                ..only.clone()
            };
            apply(&mut editor, Edit::Teardrops { options }).unwrap();
            let found = drops(&editor.pages()[0]);
            let [drop] = &found[..] else {
                panic!("{} teardrops", found.len());
            };
            let [left, _, right, top] = drop.bounds;
            assert!(
                close(right - left, 30.0) && close(top, 1020.0),
                "{:?}",
                drop.bounds
            );
        }
    }
}

#[test]
fn a_short_track_has_a_short_teardrop_or_none() {
    for (adjust, count) in [(true, 1), (false, 0)] {
        let mut editor = board();
        let via = [
            ("Diameter", Value::Length(50.0)),
            ("HoleSize", Value::Length(28.0)),
        ];
        place(&mut editor, ItemKind::Via, &[[1000.0, 1000.0]], &via);
        track(&mut editor, [1000.0, 1000.0], [1032.0, 1000.0], 10.0);
        let options = TeardropOptions {
            adjust,
            ..TeardropOptions::default()
        };
        let found = editor.pages()[0].teardrops(&options);
        assert_eq!((found.added.len(), found.failed.len()), (count, 1 - count));
        apply(&mut editor, Edit::Teardrops { options }).unwrap();
        let found = drops(&editor.pages()[0]);
        assert!(found.iter().all(|d| close(d.bounds[2], 1032.0)));
    }
}

/// Texts of violations, without those that don't depend on teardrops.
fn problems(page: &Page) -> BTreeSet<String> {
    let found = page.check_rules().into_iter();
    let kinds = [
        "Clearance",
        "ShortCircuit",
        "UnRoutedNet",
        "BoardOutlineClearance",
    ];
    let found = found.filter(|v| kinds.contains(&v.rule.as_str()));
    found.map(|v| v.text).collect()
}

fn check(names: &[&str]) {
    let paths = common::libraries("PcbDoc");
    let paths: Vec<_> = paths
        .into_iter()
        .filter(|p| names.iter().any(|n| p.ends_with(n)))
        .collect();
    assert_eq!(paths.len(), names.len());
    let (mut count, mut refused, mut moved) = (0, 0, 0);
    for path in paths {
        let name = path.display();
        let (bytes, mut editor) = common::open(&path);
        let original = common::streams(bytes);
        let before = editor.pages()[0].clone();
        let options = TeardropOptions::default();
        let planned = before.teardrops(&options);
        let edit = Edit::Teardrops { options };
        apply(&mut editor, edit.clone()).unwrap();
        let page = editor.pages()[0].clone();
        common::check_lists(&common::streams(editor.to_bytes().unwrap())).unwrap();
        let own = drops(&page);
        assert_eq!(own.len(), planned.added.len(), "{name}");
        count += own.len();
        refused += planned.failed.len();

        // Nothing is too close that wasn't before.
        let (old, new) = (problems(&before), problems(&page));
        let more = new.len().saturating_sub(old.len());
        assert_eq!(
            more,
            0,
            "{name}: {:#?}",
            new.difference(&old).take(5).collect::<Vec<_>>()
        );

        // Each touches a track and what that leads to, all on its net.
        let copper = page.copper();
        let kind = |c: &Copper| page.objects[c.object as usize].kind;
        for drop in own.iter().step_by((own.len() / 60).max(1)) {
            let touching = copper
                .iter()
                .filter(|c| c.net == drop.net && drop.touches(c));
            let touching: Vec<_> = touching.map(kind).collect();
            let tracks = touching.iter().filter(|k| **k == "Track").count();
            let pads = touching
                .iter()
                .filter(|k| matches!(**k, "Pad" | "Via"))
                .count();
            assert!(tracks > 0 && tracks + pads > 1, "{name}: {touching:?}");
        }

        // Doing it again changes nothing, and removing them leaves what was there.
        apply(&mut editor, edit).unwrap();
        assert_eq!(drops(&editor.pages()[0]).len(), own.len(), "{name}");
        let options = TeardropOptions {
            remove: true,
            ..TeardropOptions::default()
        };
        apply(&mut editor, Edit::Teardrops { options }).unwrap();
        assert!(drops(&editor.pages()[0]).is_empty());
        let now = common::streams(editor.to_bytes().unwrap());
        for storage in ["Tracks6", "Pads6", "Vias6", "Components6", "Board6"] {
            let stream = format!("/{storage}/Data");
            assert_eq!(now.get(&stream), original.get(&stream), "{name}: {storage}");
        }
        editor.undo().unwrap();

        // A via or pad that moves loses its own, and nothing else does.
        let page = editor.pages()[0].clone();
        let own = drops(&page);
        let on_via = common::objects(&page, "Via")
            .into_iter()
            .find(|via| !page.teardrops_on(Some(&[*via])).is_empty());
        if let Some(via) = on_via {
            let lost = page.teardrops_on(Some(&[via])).len();
            let edit = Edit::Transform {
                objects: vec![via],
                motions: vec![Motion::Move { by: [3.0, 0.0] }],
                keep: false,
                side: false,
            };
            apply(&mut editor, edit).unwrap();
            let left = drops(&editor.pages()[0]).len();
            assert_eq!(left + lost, own.len(), "{name}");
            editor.undo().unwrap();
            moved += 1;
        }
        editor.undo().unwrap();
        editor.undo().unwrap();
        assert_eq!(
            common::streams(editor.to_bytes().unwrap()),
            original,
            "{name}"
        );
    }
    println!("{count} teardrops, {refused} refused, {moved} vias moved");
    assert!(count > 200 && moved > 0);
}

#[test]
fn they_break_nothing_on_small_boards() {
    check(&[
        "USB2CAN.PcbDoc",
        "VCOCXO Breakout.PcbDoc",
        "MAX5719 Breakout.PcbDoc",
    ]);
}

#[test]
fn they_break_nothing_on_large_boards() {
    check(&["v3/PCB.PcbDoc", "BG0250TG.PcbDoc"]);
}

#[test]
fn they_break_nothing_on_newer_boards() {
    check(&["EL6905.PcbDoc"]);
}

/// The part of all that two areas cover which both do.
fn overlap(a: &Copper, b: &Copper) -> f64 {
    let ring = |r: &Vec<[f64; 2]>| {
        let sides = r.iter().zip(r.iter().cycle().skip(1));
        sides
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum::<f64>()
            .abs()
            / 2.0
    };
    let (a, b) = (
        vec![a.outline.points.clone()],
        vec![b.outline.points.clone()],
    );
    let size = |rule| -> f64 {
        let shapes = a.overlay(&b, rule, FillRule::NonZero);
        shapes.iter().flatten().map(ring).sum()
    };
    size(OverlayRule::Intersect) / size(OverlayRule::Union)
}

/// One sample has teardrops that Altium made.
#[test]
fn they_look_like_altiums() {
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (_, mut editor) = common::open_as_it_is(path);
    let theirs = drops(&editor.pages()[0]);
    assert_eq!(theirs.len(), 201);
    let options = TeardropOptions::default();
    apply(&mut editor, Edit::Teardrops { options }).unwrap();
    let ours = drops(&editor.pages()[0]);
    let like = |drop: &Copper| {
        let near = ours
            .iter()
            .filter(|o| o.layers == drop.layers && o.touches(drop));
        near.map(|o| overlap(o, drop)).fold(0.0, f64::max)
    };
    let mut found: Vec<f64> = theirs.iter().map(like).collect();
    found.sort_by(f64::total_cmp);
    let count = |least: f64| found.iter().filter(|f| **f > least).count();
    println!(
        "{} of ours; of theirs, {} over 99%, {} over 95%, {} over 80%, {} have none",
        ours.len(),
        count(0.99),
        count(0.95),
        count(0.8),
        found.len() - count(0.0)
    );
    // Those that differ are mostly at tracks that bend right after the pad.
    assert!(count(0.99) >= 100 && count(0.95) >= 150 && count(0.8) >= 180);
    assert!(count(0.0) >= 190 && ours.len().abs_diff(theirs.len()) < 10);
}
