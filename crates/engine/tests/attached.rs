//! Moves vias and parts with their tracks, and routes connections again, on real boards.

mod common;

use common::{check_lists, objects, streams};
use engine::copper::gap;
use engine::{Clipboard, Conflicts, Edit, Motion, Page, Request};

fn boards() -> Vec<std::path::PathBuf> {
    let mut paths = common::libraries("PcbDoc");
    let skipped = ["Panel", "Blank", "CaseV2", "CaseV3", "45attempt"];
    paths.retain(|p| !skipped.iter().any(|s| p.to_string_lossy().contains(s)));
    paths
}

/// Connections that are missing, and tracks that end nowhere.
fn loose(page: &Page) -> [usize; 2] {
    let found = page.check_rules();
    let count = |text: &str| found.iter().filter(|v| v.text.contains(text)).count();
    [count("Un-Routed"), count("Net Antennae")]
}

#[test]
fn tracks_follow_what_they_are_attached_to() {
    let none = Clipboard::default();
    let (mut tried, mut followed) = (0, 0);
    for path in boards() {
        let (bytes, mut editor) = common::open(&path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let name = path.display();
        let motions = [
            vec![Motion::Move { by: [7.0, 0.0] }],
            vec![Motion::Move { by: [-4.0, 9.0] }],
        ];
        for (kind, step) in [("Via", 6), ("Component", 4)] {
            let all = objects(&page, kind);
            for (i, &object) in all.iter().enumerate().step_by((all.len() / step).max(1)) {
                let motions = motions[i % 2].clone();
                let to = |at: [f64; 2]| {
                    let Motion::Move { by } = motions[0] else {
                        return at;
                    };
                    [at[0] + by[0], at[1] + by[1]]
                };
                // A via of a component takes all of it along.
                let lines = page.follow(&editor.followers(&[object]), &to);
                let edit = Edit::Transform {
                    objects: vec![object],
                    motions: motions.clone(),
                    keep: true,
                    side: false,
                };
                let preview = editor.preview(0, &edit, &none).unwrap();
                assert_eq!(preview.hidden.len(), lines.len(), "{name}");
                editor.apply(0, &edit, &none).unwrap();
                let after = editor.pages()[0].clone();
                tried += 1;
                followed += lines.len();
                // Every track that was attached has an end at the new place, and one at its old.
                let ends: Vec<_> = after.copper().into_iter().flat_map(|c| c.anchors).collect();
                for line in &lines {
                    for end in [line.points[0], line.points[line.points.len() - 1]] {
                        assert!(ends.iter().any(|e| gap(*e, end) < 0.001), "{name}: {end:?}");
                    }
                }
                check_lists(&streams(editor.to_bytes().unwrap())).unwrap();
                editor.undo().unwrap();
            }
        }
        assert!(streams(editor.to_bytes().unwrap()) == original, "{name}");
    }
    println!("{followed} tracks followed {tried} objects");
    assert!(tried > 40 && followed > 100);
}

/// Taking a component by one of its pads moves all of it, so everything has to follow all the same.
#[test]
fn a_pad_takes_the_tracks_of_its_whole_component() {
    let none = Clipboard::default();
    let mut tried = 0;
    for path in boards() {
        let (bytes, mut editor) = common::open(&path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let mut moved = |object: u32| {
            let edit = Edit::Transform {
                objects: vec![object],
                motions: vec![Motion::Move { by: [7.0, 3.0] }],
                keep: true,
                side: false,
            };
            let hidden = editor.preview(0, &edit, &none).unwrap().hidden;
            editor.apply(0, &edit, &none).unwrap();
            let mut after = streams(editor.to_bytes().unwrap());
            editor.undo().unwrap();
            // New tracks get new random numbers there.
            after.remove("/PrimitiveGuids/Data");
            (hidden, after)
        };
        let components = objects(&page, "Component");
        for &component in components.iter().step_by((components.len() / 4).max(1)) {
            let pad = page
                .objects
                .iter()
                .position(|o| o.owner == Some(component) && o.kind == "Pad");
            let Some(pad) = pad else { continue };
            let by_pad = moved(pad as u32);
            // Components can be set to let their primitives go one by one.
            if by_pad.0.is_empty() {
                continue;
            }
            let components = "/Components6/Data";
            if by_pad.1.get(components) == original.get(components) {
                continue;
            }
            assert!(by_pad == moved(component), "{}", path.display());
            tried += 1;
        }
    }
    println!("{tried} components taken by a pad");
    assert!(tried > 15);
}

#[derive(Default)]
struct Counts {
    tried: usize,
    /// Connections of which nothing old is left, and others.
    replaced: usize,
    untouched: usize,
    /// First pieces that don't touch the old way.
    alone: usize,
    /// Nets with more than two pads or with poured copper, and stubs that are left there.
    branched: usize,
    stubs: usize,
}

fn route_again(path: &std::path::Path) -> Counts {
    let none = Clipboard::default();
    let mut counts = Counts::default();
    {
        let (bytes, mut editor) = common::open(path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let name = path.display();
        let (before, mut here) = (loose(&page), 0);
        let pieces = page.copper();
        let kind = |object: u32| page.objects[object as usize].kind;
        for net in 0..page.nets.len() as u32 {
            let own: Vec<_> = pieces.iter().filter(|p| p.net == Some(net)).collect();
            let is_poured = own.iter().any(|p| kind(p.object).contains("Region"));
            // Pads with tracks between them, the first two of which share a side.
            let pads: Vec<_> = own.iter().filter(|p| kind(p.object) == "Pad").collect();
            let [a, b, ..] = pads[..] else { continue };
            let tracks: Vec<_> = own.iter().filter(|p| kind(p.object) == "Track").collect();
            let shared = a.layers & b.layers & 0x8000_0001;
            let vias = own.iter().filter(|p| kind(p.object) == "Via").count();
            if (!is_poured && own.len() != pads.len() + tracks.len() + vias)
                || tracks.is_empty()
                || shared == 0
            {
                continue;
            }
            if here == 25 {
                break;
            }
            let (from, to) = (a.anchors[0], b.anchors[0]);
            let layer = if shared & 1 != 0 { 1 } else { 32 };
            // By way of a point beside the straight line, in two pieces as a user would.
            let by = gap(from, to) / 3.0 + 20.0;
            let middle = [(from[0] + to[0]) / 2.0 + by, (from[1] + to[1]) / 2.0 - by];
            let request = |from, to, own: Vec<[f64; 2]>| Edit::Route {
                request: Request {
                    from,
                    to,
                    layer,
                    net: Some(page.nets[net as usize].name.clone()),
                    width: 6.0,
                    conflicts: Conflicts::Ignore,
                    slanted_first: false,
                    corners: Default::default(),
                    via: None,
                    replaces: Some(own),
                },
            };
            let old: Vec<_> = tracks.iter().map(|t| t.anchors.clone()).collect();
            let tracks_now = |page: &Page| -> Vec<Vec<[f64; 2]>> {
                let own = page.copper().into_iter().filter(|p| p.net == Some(net));
                let own = own.filter(|p| page.objects[p.object as usize].kind == "Track");
                own.map(|p| p.anchors).collect()
            };
            let first = request(from, middle, Vec::new());
            let Edit::Route { request: way } = &first else {
                unreachable!()
            };
            let points = page.route(way).points;
            let corners = points[1..].to_vec();
            let way = engine::copper::Outline::line(points, 6.0);
            if way.distance(&b.outline, 1.0) <= 0.0 {
                // It happens to run into the other pad, and is complete already.
                assert!(b.outline.distance(&way, 1.0) <= 0.0);
                continue;
            }
            editor.apply(0, &first, &none).unwrap();
            let now = tracks_now(&editor.pages()[0]);
            let leaves = |t: &engine::copper::Copper| {
                let point = |at| engine::copper::Outline::line(vec![at], 0.0);
                let at_start = |at: &[f64; 2]| a.outline.distance(&point(*at), 1.0) <= 0.0;
                !t.anchors.iter().any(at_start)
            };
            // Nor may it run over another pad or a via, which connects it.
            let is_other =
                |p: &&&engine::copper::Copper| p.object != a.object && kind(p.object) != "Track";
            let others = own.iter().filter(is_other);
            let mut touched = tracks.iter().filter(|t| leaves(t)).copied().chain(others);
            if touched.all(|t| t.outline.distance(&way, 1.0) > 0.0) {
                // The first piece leads nowhere yet, so nothing goes.
                assert!(
                    old.iter().all(|t| now.contains(t)),
                    "{name}: {}",
                    page.nets[net as usize].name
                );
                counts.alone += 1;
            } else {
                // It crosses the old way, part of which may be needless already.
                assert!(loose(&editor.pages()[0])[0] <= before[0], "{name}");
            }
            editor
                .apply(0, &request(middle, to, corners), &none)
                .unwrap();
            let after = editor.pages()[0].clone();
            let now = tracks_now(&after);
            counts.tried += 1;
            here += 1;
            if pads.len() > 2 || is_poured {
                counts.branched += 1;
            } else if old.iter().any(|t| now.contains(t)) {
                counts.untouched += 1;
            } else {
                counts.replaced += 1;
            }
            let left = loose(&after);
            assert!(left[0] <= before[0], "{name}: {before:?} {left:?}");
            if pads.len() > 2 || is_poured {
                // A track to another pad may end a little behind it, where the old way went on.
                counts.stubs += left[1].saturating_sub(before[1]);
            } else {
                assert!(left[1] <= before[1], "{name}: {before:?} {left:?}");
            }
            check_lists(&streams(editor.to_bytes().unwrap())).unwrap();
            editor.undo().unwrap();
            editor.undo().unwrap();
        }
        assert!(streams(editor.to_bytes().unwrap()) == original, "{name}");
    }
    counts
}

#[test]
fn a_new_route_replaces_the_old_one() {
    let all: Vec<Counts> = std::thread::scope(|scope| {
        let boards = boards();
        let jobs: Vec<_> = boards
            .into_iter()
            .map(|path| scope.spawn(move || route_again(&path)))
            .collect();
        jobs.into_iter().map(|job| job.join().unwrap()).collect()
    });
    let sum = |part: fn(&Counts) -> usize| all.iter().map(part).sum::<usize>();
    let (replaced, untouched) = (sum(|c| c.replaced), sum(|c| c.untouched));
    let (branched, stubs, alone) = (sum(|c| c.branched), sum(|c| c.stubs), sum(|c| c.alone));
    println!(
        "{replaced} of {} replaced, {untouched} with old tracks left, {alone} not crossing, \
         {branched} branched with {stubs} stubs",
        sum(|c| c.tried)
    );
    assert!(alone > 20 && branched > 20 && stubs * 10 < branched);
    assert!(replaced > 30 && untouched * 5 < replaced);
}
