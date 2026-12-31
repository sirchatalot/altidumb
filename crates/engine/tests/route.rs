//! Routes tracks on real boards, and checks each against every piece of copper.

mod common;

use std::time::{Duration, Instant};

use engine::copper::{Copper, Outline, gap};
use engine::{
    Clipboard, Conflicts, Corners, Document, Dragged, Edit, Editor, ItemKind, NewItem, Page,
    Pushed, Request, Value, ViaSize,
};

/// The clearance that every rule of these boards asks for at least.
fn least_clearance(path: &std::path::Path) -> f64 {
    let package = altium_io::Package::open(std::fs::read(path).unwrap()).unwrap();
    let rules = package.records("/Rules6/Data").unwrap().items;
    let gaps = rules.iter().filter_map(|r| {
        let fields = r.params()?;
        (fields.get("RULEKIND")? == "Clearance").then_some(())?;
        let gap = fields
            .get("GAP")?
            .trim_end_matches("mil")
            .parse::<f64>()
            .ok()?;
        // Pairs of kinds can have their own, such as `ClearanceObj_Arc-ClearanceObj_SMDPad:59055`.
        let pairs = fields.get("OBJECTCLEARANCES").unwrap_or_default();
        let own = pairs
            .split(';')
            .filter_map(|p| p.split(':').nth(1)?.trim().parse::<f64>().ok());
        Some(own.map(|v| v / 10_000.0).fold(gap, f64::min))
    });
    gaps.fold(f64::MAX, f64::min)
}

/// All copper except that of polygons, which is poured again after routing.
fn unpoured(page: &Page) -> Vec<Copper> {
    let is_poured = |c: &Copper| {
        let is_region = page.objects[c.object as usize].kind.contains("Region");
        is_region && page.properties(c.object)[0].title == "Polygon Pour"
    };
    page.copper()
        .iter()
        .filter(|&c| !is_poured(c))
        .cloned()
        .collect()
}

/// Looks at all copper, one piece after another. Gives the smallest distance to another net.
fn nearest(pieces: &[Copper], points: &[[f64; 2]], width: f64, layer: i32, net: u32) -> f64 {
    let bit = 1u32 << (layer - 1);
    let mut least = f64::MAX;
    for side in points.windows(2) {
        let own = Copper::new(
            0,
            Some(net),
            bit,
            Outline::line(side.to_vec(), width),
            Vec::new(),
        );
        for piece in pieces.iter().filter(|p| p.net != Some(net)) {
            if let Some(distance) = own.distance(piece, 50.0) {
                least = least.min(distance);
            }
        }
    }
    least
}

fn length(points: &[[f64; 2]]) -> f64 {
    points.windows(2).map(|p| gap(p[0], p[1])).sum()
}

#[test]
fn routes_keep_their_distance() {
    let (mut total, mut reached, mut around, mut slowest) = (0, 0, 0, Duration::ZERO);
    let mut time = Duration::ZERO;
    for path in common::libraries("PcbDoc") {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.contains("Panel") || name.contains("Blank") {
            continue;
        }
        let document = Document::open(&path).unwrap();
        let page = &document.pages[0];
        let pieces = unpoured(page);
        let clearance = least_clearance(&path);
        let is_pad = |p: &&Copper| page.objects[p.object as usize].kind == "Pad" && p.net.is_some();
        let pads: Vec<_> = pieces.iter().filter(is_pad).collect();
        let step = (pads.len() / 40).max(1);
        for (i, from) in pads.iter().enumerate().step_by(step) {
            // Another pad of the net, or any place nearby.
            let net = from.net.unwrap();
            let layer = if from.layers & 1 != 0 { 1 } else { 32 };
            let same = pads[i + 1..]
                .iter()
                .find(|p| p.net == Some(net) && p.layers & from.layers != 0);
            let near = [from.anchors[0][0] + 230.0, from.anchors[0][1] - 90.0];
            let to = same.map_or(near, |p| p.anchors[0]);
            let net_name = page.nets[net as usize].name.clone();
            let sizes = page.sizes_for(&net_name, layer).unwrap();
            let request = Request {
                from: from.anchors[0],
                to,
                layer,
                net: Some(net_name),
                width: 6.0f64.min(sizes.width),
                conflicts: Conflicts::WalkAround,
                slanted_first: i % 2 == 0,
                corners: Default::default(),
                via: None,
                replaces: None,
                boundaries: false,
            };
            let start = Instant::now();
            let route = page.route(&request);
            let took = start.elapsed();
            time += took;
            slowest = slowest.max(took);
            total += 1;
            reached += usize::from(route.reached);
            around += usize::from(route.reached && route.points.len() > 3);
            assert_eq!(route.points[0], request.from);
            if route.reached {
                assert!(gap(*route.points.last().unwrap(), to) < 1e-6, "{name}");
            }
            for side in route.points.windows(2) {
                let (dx, dy) = (
                    (side[1][0] - side[0][0]).abs(),
                    (side[1][1] - side[0][1]).abs(),
                );
                let is_straight = dx < 1e-6 || dy < 1e-6 || (dx - dy).abs() < 1e-6;
                assert!(is_straight, "{name}: {side:?}");
            }
            // Pads that are too close to begin with can't be left any better.
            let start = nearest(
                &pieces,
                &[request.from, request.from],
                request.width,
                layer,
                net,
            );
            let least = nearest(&pieces, &route.points, request.width, layer, net);
            assert!(
                least >= start.min(clearance) - 0.01,
                "{name}: {least} at {route:?} for {request:?}"
            );
        }
    }
    println!(
        "{reached} of {total} reached, {around} around something, {:?} on average, {slowest:?} at most",
        time / total
    );
    assert!(total > 300 && around > 50);
}

#[test]
fn corners_have_the_chosen_style() {
    let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let mut request = Request {
        from: [500.0, 500.0],
        to: [1500.0, 800.0],
        layer: 1,
        net: None,
        width: 10.0,
        conflicts: Conflicts::WalkAround,
        slanted_first: false,
        corners: Corners::Square,
        via: None,
        replaces: None,
        boundaries: false,
    };
    let page = board.pages()[0].clone();
    let points = |request: &Request| page.route(request).points;
    let (from, to) = (request.from, request.to);
    assert_eq!(points(&request), [from, [1500.0, 500.0], to]);
    request.slanted_first = true;
    assert_eq!(points(&request), [from, [500.0, 800.0], to]);
    request.corners = Corners::Any;
    assert_eq!(points(&request), [from, to]);
    request.corners = Corners::Slanted;
    assert_eq!(points(&request), [from, [800.0, 800.0], to]);

    // A wall across the straight way and one of the square ones.
    let wall = Request {
        from: [1000.0, 400.0],
        to: [1000.0, 700.0],
        conflicts: Conflicts::Ignore,
        ..request.clone()
    };
    let edit = Edit::Route { request: wall };
    board.apply(0, &edit, &Clipboard::default()).unwrap();
    let page = board.pages()[0].clone();
    request.corners = Corners::Square;
    request.slanted_first = false;
    let other = page.route(&request);
    assert_eq!(other.points, [from, [500.0, 800.0], to], "the other way");
    request.corners = Corners::Any;
    let around = page.route(&request);
    assert!(around.reached, "{around:?}");
    let pieces = page.copper();
    let crossing = |side: &[[f64; 2]]| {
        let own = Copper::new(0, None, 1, Outline::line(side.to_vec(), 10.0), Vec::new());
        pieces.iter().any(|p| own.distance(p, 9.9).is_some())
    };
    assert!(!around.points.windows(2).any(crossing), "{around:?}");
    request.conflicts = Conflicts::Stop;
    let stopped = page.route(&request);
    assert!(!stopped.reached && stopped.points.len() == 2, "{stopped:?}");
}

#[test]
fn a_route_goes_around_a_wall() {
    let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
    let place = |board: &mut Editor, points: [[f64; 2]; 2]| {
        let request = Request {
            from: points[0],
            to: points[1],
            layer: 1,
            net: None,
            width: 10.0,
            conflicts: Conflicts::Ignore,
            slanted_first: false,
            corners: Default::default(),
            via: None,
            replaces: None,
            boundaries: false,
        };
        board
            .apply(0, &Edit::Route { request }, &Clipboard::default())
            .unwrap();
    };
    place(&mut board, [[1000.0, 0.0], [1000.0, 1000.0]]);
    let mut request = Request {
        from: [500.0, 500.0],
        to: [1500.0, 500.0],
        layer: 1,
        net: None,
        width: 10.0,
        conflicts: Conflicts::Stop,
        slanted_first: false,
        corners: Default::default(),
        via: Some(ViaSize {
            diameter: 50.0,
            hole: 28.0,
        }),
        replaces: None,
        boundaries: false,
    };
    let page = board.pages()[0].clone();
    // The wall's edge is at 995, and the rules of a new board ask for 10 mil.
    let stopped = page.route(&request);
    assert!(
        !stopped.reached && (stopped.points[1][0] - 980.0).abs() < 0.1,
        "{stopped:?}"
    );
    assert!(!stopped.via, "a via doesn't fit there");
    request.conflicts = Conflicts::WalkAround;
    let around = page.route(&request);
    assert!(around.reached && around.via, "{around:?}");
    // Up or down past the end of the wall, and hardly further than that takes.
    assert!(
        length(&around.points) < 1600.0,
        "{} for {around:?}",
        length(&around.points)
    );
    let count = page.objects.len();
    let tracks = around.points.len() - 1;
    board
        .apply(0, &Edit::Route { request }, &Clipboard::default())
        .unwrap();
    assert_eq!(board.pages()[0].objects.len(), count + tracks + 1);
}

/// Checks lines that replaced tracks against everything else, one piece after another.
fn check_pushed(
    pieces: &[Copper],
    moved: &[Pushed],
    new: Option<(&[[f64; 2]], f64, u32, i32)>,
    clearance: f64,
) -> Result<(), String> {
    let gone: Vec<u32> = moved.iter().flat_map(|p| p.objects.clone()).collect();
    let find = |object: u32| pieces.iter().find(|p| p.object == object).unwrap();
    let mut left: Vec<Copper> = pieces
        .iter()
        .filter(|p| !gone.contains(&p.object))
        .cloned()
        .collect();
    let mut lines = Vec::new();
    for line in moved {
        let old = find(line.objects[0]);
        let width = 2.0 * old.outline.radius;
        lines.push((
            line.points.clone(),
            width,
            old.net.unwrap(),
            old.layers.trailing_zeros() as i32 + 1,
        ));
        // Both ends stay where they were.
        let ends = |object: &u32| find(*object).anchors.clone();
        let old: Vec<_> = line.objects.iter().flat_map(ends).collect();
        for end in [line.points[0], *line.points.last().unwrap()] {
            if !old.iter().any(|p| gap(*p, end) < 0.011) {
                return Err(format!("{end:?} was no end of {line:?}"));
            }
        }
    }
    if let Some((points, width, net, layer)) = new {
        lines.push((points.to_vec(), width, net, layer));
    }
    for (points, width, net, layer) in &lines {
        let own = Outline::line(points.clone(), *width);
        left.push(Copper::new(
            u32::MAX,
            Some(*net),
            1 << (layer - 1),
            own,
            Vec::new(),
        ));
    }
    for (i, (points, width, net, layer)) in lines.iter().enumerate() {
        // Where tracks were too close before, they may still be.
        let before = moved.get(i).map_or(f64::MAX, |line| {
            let old = line
                .objects
                .iter()
                .map(|o| nearest(pieces, &find(*o).anchors, *width, *layer, *net));
            old.fold(f64::MAX, f64::min)
        });
        let start = nearest(pieces, &[points[0], points[0]], *width, *layer, *net);
        let least = nearest(&left, points, *width, *layer, *net);
        if least < clearance.min(before).min(start) - 0.01 {
            return Err(format!("{least} instead of {clearance} at {points:?}"));
        }
    }
    Ok(())
}

fn boards() -> Vec<std::path::PathBuf> {
    let mut paths = common::libraries("PcbDoc");
    let skipped = ["Panel", "Blank", "CaseV2", "CaseV3", "45attempt"];
    paths.retain(|p| !skipped.iter().any(|s| p.to_string_lossy().contains(s)));
    paths
}

#[test]
fn pushed_tracks_keep_their_distance() {
    for conflicts in [Conflicts::Push, Conflicts::HugAndPush] {
        let (mut total, mut reached, mut pushed, mut moved) = (0, 0, 0, 0);
        let (mut time, mut slowest) = (Duration::ZERO, Duration::ZERO);
        for path in boards() {
            let document = Document::open(&path).unwrap();
            let page = &document.pages[0];
            let pieces = unpoured(page);
            let clearance = least_clearance(&path);
            let is_pad =
                |p: &&Copper| page.objects[p.object as usize].kind == "Pad" && p.net.is_some();
            let pads: Vec<_> = pieces.iter().filter(is_pad).collect();
            for (i, from) in pads.iter().enumerate().step_by((pads.len() / 60).max(1)) {
                let net = from.net.unwrap();
                let layer = if from.layers & 1 != 0 { 1 } else { 32 };
                let by = [
                    [180.0, 60.0],
                    [-140.0, 90.0],
                    [40.0, -200.0],
                    [-90.0, -120.0],
                ][i % 4];
                let request = Request {
                    from: from.anchors[0],
                    to: [from.anchors[0][0] + by[0], from.anchors[0][1] + by[1]],
                    layer,
                    net: Some(page.nets[net as usize].name.clone()),
                    width: 6.0,
                    conflicts,
                    slanted_first: i % 2 == 0,
                    corners: Default::default(),
                    via: None,
                    replaces: None,
                    boundaries: false,
                };
                let start = Instant::now();
                let route = page.route(&request);
                let took = start.elapsed();
                time += took;
                slowest = slowest.max(took);
                total += 1;
                reached += usize::from(route.reached);
                pushed += usize::from(!route.pushed.is_empty());
                moved += route.pushed.len();
                let own = (&route.points[..], request.width, net, layer);
                if let Err(error) = check_pushed(&pieces, &route.pushed, Some(own), clearance) {
                    panic!("{}: {error} for {request:?}", path.display());
                }
            }
        }
        println!(
            "{conflicts:?}: {reached} of {total} reached, {pushed} pushed {moved} lines, {:?} on average, {slowest:?} at most",
            time / total
        );
        assert!(pushed > 20);
    }
}

#[test]
fn dragged_tracks_stay_connected() {
    let (mut total, mut done, mut others) = (0, 0, 0);
    let (mut time, mut slowest) = (Duration::ZERO, Duration::ZERO);
    for path in boards() {
        let document = Document::open(&path).unwrap();
        let page = &document.pages[0];
        let pieces = unpoured(page);
        let clearance = least_clearance(&path);
        let is_track = |p: &&Copper| {
            let object = &page.objects[p.object as usize];
            object.kind == "Track" && object.owner.is_none() && p.net.is_some()
        };
        let tracks: Vec<_> = pieces.iter().filter(is_track).collect();
        for (i, track) in tracks
            .iter()
            .enumerate()
            .step_by((tracks.len() / 60).max(1))
        {
            let from = track.anchors[0];
            let by = [[13.0, 9.0], [-25.0, 4.0], [3.0, -40.0], [-8.0, 8.0]][i % 4];
            let dragged = Dragged {
                object: track.object,
                from,
                to: [from[0] + by[0], from[1] + by[1]],
                conflicts: Conflicts::Push,
            };
            let start = Instant::now();
            let lines = page.drag(&dragged);
            let took = start.elapsed();
            time += took;
            slowest = slowest.max(took);
            total += 1;
            let Some(lines) = lines.filter(|l| !l.is_empty()) else {
                continue;
            };
            done += 1;
            others += lines.len() - 1;
            assert!(lines[0].objects.contains(&track.object));
            if let Err(error) = check_pushed(&pieces, &lines, None, clearance) {
                panic!("{}: {error} for {dragged:?}", path.display());
            }
        }
    }
    println!(
        "{done} of {total} dragged, {others} others pushed, {:?} on average, {slowest:?} at most",
        time / total
    );
    assert!(done > total / 3 && others > 20);
}

/// Clearance violations between anything but poured copper, and missing connections.
fn problems(page: &Page) -> [usize; 2] {
    let found = page.check_rules();
    let is_poured = |o: &u32| page.objects[*o as usize].kind.contains("Region");
    // Tracks can be too close by a hair already, which rounding brings to light when they are cut.
    let is_real = |text: &str| {
        let numbers = text
            .split(['(', ')'])
            .nth(1)
            .and_then(|t| t.split_once(" < "));
        let mil = |t: &str| t.trim_end_matches("mil").parse::<f64>().unwrap();
        numbers.is_none_or(|(is, wanted)| mil(wanted) - mil(is) > 0.005)
    };
    let is_clearance = |v: &engine::Violation| match v.rule.as_str() {
        "ShortCircuit" => true,
        "Clearance" | "HoleToHoleClearance" => is_real(&v.text),
        _ => false,
    };
    let clearances = found
        .iter()
        .filter(|v| is_clearance(v) && !v.objects.iter().any(is_poured));
    let missing = found.iter().filter(|v| v.text.contains("Un-Routed"));
    [clearances.count(), missing.count()]
}

#[test]
fn pushing_breaks_no_rules() {
    let none = Clipboard::default();
    let check = |path: &std::path::PathBuf| {
        let (bytes, mut editor) = common::open(path);
        let original = common::streams(bytes);
        let page = editor.pages()[0].clone();
        let before = problems(&page);
        let pieces = unpoured(&page);
        let mut edits = Vec::new();
        let is_pad = |p: &&Copper| page.objects[p.object as usize].kind == "Pad" && p.net.is_some();
        let pads: Vec<_> = pieces.iter().filter(is_pad).collect();
        for (i, from) in pads.iter().enumerate().step_by((pads.len() / 150).max(1)) {
            let layer = if from.layers & 1 != 0 { 1 } else { 32 };
            let by = [
                [180.0, 60.0],
                [-140.0, 90.0],
                [40.0, -200.0],
                [-90.0, -120.0],
            ][i % 4];
            let request = Request {
                from: from.anchors[0],
                to: [from.anchors[0][0] + by[0], from.anchors[0][1] + by[1]],
                layer,
                net: page
                    .nets
                    .get(from.net.unwrap() as usize)
                    .map(|n| n.name.clone()),
                width: 8.0,
                conflicts: Conflicts::HugAndPush,
                slanted_first: false,
                corners: Default::default(),
                via: (i % 3 == 0).then_some(ViaSize {
                    diameter: 24.0,
                    hole: 12.0,
                }),
                replaces: None,
                boundaries: false,
            };
            if !page.route(&request).pushed.is_empty() {
                edits.push(Edit::Route { request });
            }
        }
        edits.truncate(8);
        let tracks: Vec<_> = pieces
            .iter()
            .filter(|p| page.objects[p.object as usize].kind == "Track")
            .collect();
        let mut drags = Vec::new();
        for (i, track) in tracks
            .iter()
            .enumerate()
            .step_by((tracks.len() / 100).max(1))
        {
            let from = track.anchors[0];
            let by = [[13.0, 9.0], [-25.0, 4.0], [3.0, -40.0], [-8.0, 8.0]][i % 4];
            let to = [from[0] + by[0], from[1] + by[1]];
            let dragged = Dragged {
                object: track.object,
                from,
                to,
                conflicts: Conflicts::Push,
            };
            if page.drag(&dragged).is_some_and(|lines| lines.len() > 1) {
                drags.push(Edit::Drag { dragged });
            }
        }
        drags.truncate(8);
        edits.extend(drags);
        for edit in &edits {
            let preview = editor.preview(0, edit, &none).unwrap();
            assert!(!preview.hidden.is_empty());
            editor.apply(0, edit, &none).unwrap();
            let after = problems(&editor.pages()[0]);
            assert!(
                after[0] <= before[0],
                "{}: {before:?}, then {after:?} for {edit:?}",
                path.display()
            );
            // A route to nowhere connects nothing, but nothing may come apart.
            assert!(
                after[1] <= before[1],
                "{}: {before:?}, then {after:?} for {edit:?}",
                path.display()
            );
            editor.undo().unwrap();
        }
        assert_eq!(common::streams(editor.to_bytes().unwrap()), original);
        edits.len()
    };
    let paths = boards();
    // Three at a time, because each board takes some memory.
    let counts = std::thread::scope(|scope| {
        let parts = [0, 1, 2].map(|part| {
            let (paths, check) = (&paths, &check);
            scope.spawn(move || paths.iter().skip(part).step_by(3).map(check).sum::<usize>())
        });
        parts.map(|p| p.join().unwrap())
    });
    let count: usize = counts.iter().sum();
    println!("{count} edits that push");
    assert!(count > 40);
}

/// Keepouts of every kind hold up routes and pours, and records of them are like Altium's.
#[test]
fn nothing_goes_through_a_keepout() {
    let none = Clipboard::default();
    let wall = [
        (ItemKind::Track, vec![[1000.0, 0.0], [1000.0, 1000.0]]),
        (ItemKind::Fill, vec![[995.0, 0.0], [1005.0, 1000.0]]),
        (
            ItemKind::Region,
            vec![
                [995.0, 0.0],
                [1005.0, 0.0],
                [1005.0, 1000.0],
                [995.0, 1000.0],
            ],
        ),
    ];
    let request = Request {
        from: [500.0, 500.0],
        to: [1500.0, 500.0],
        layer: 1,
        net: None,
        width: 10.0,
        conflicts: Conflicts::Stop,
        slanted_first: false,
        corners: Default::default(),
        via: None,
        replaces: None,
        boundaries: false,
    };
    for (kind, points) in wall {
        for (layer, is_there) in [(1, true), (56, true), (32, false)] {
            let mut board = Editor::create("New.PcbDoc".as_ref()).unwrap();
            let fields = vec![
                ("Layer".to_owned(), Value::Choice(layer)),
                ("Keepout".to_owned(), Value::Flag(true)),
            ];
            let item = NewItem {
                kind,
                points: points.clone(),
                fields,
                motions: Vec::new(),
            };
            board.apply(0, &Edit::Place { item }, &none).unwrap();
            let page = board.pages()[0].clone();
            assert!(page.copper().is_empty(), "a keepout isn't copper");
            // On a signal layer, it has a rim, and is no larger than without.
            let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
            let shapes: Vec<_> = shapes.filter(|s| s.object == 0).collect();
            assert_eq!(shapes.len() > 3, layer != 56, "{kind:?} on layer {layer}");
            let bounds = shapes
                .iter()
                .map(|s| s.bounds())
                .reduce(scene::join)
                .unwrap();
            assert!((bounds[2] - bounds[0] - 10.0).abs() < 1.1, "{bounds:?}");
            let reached = page.route(&request).reached;
            assert_eq!(reached, !is_there, "{kind:?} on layer {layer}");
        }
    }
    // What newer files say about it, after the layer: everything is kept out.
    let path = common::libraries("PcbDoc");
    let path = path.iter().find(|p| p.ends_with("USB2CAN.PcbDoc")).unwrap();
    let (_, mut board) = common::open(path);
    let fields = vec![
        ("Layer".to_owned(), Value::Choice(56)),
        ("Keepout".to_owned(), Value::Flag(true)),
    ];
    let item = NewItem {
        kind: ItemKind::Track,
        points: vec![[0.0, 0.0], [100.0, 0.0]],
        fields,
        motions: Vec::new(),
    };
    board.apply(0, &Edit::Place { item }, &none).unwrap();
    let package = altium_io::Package::open(board.to_bytes().unwrap()).unwrap();
    let tracks = package.records("/Tracks6/Data").unwrap().items;
    let own = &tracks.last().unwrap().blocks[0].data;
    let like = |r: &&altium_io::Record| r.blocks[0].data[0] == 56;
    let theirs = &tracks.iter().find(like).unwrap().blocks[0].data;
    // The flags, and everything after the ends and the width.
    assert_eq!((&own[..3], &own[33..]), (&theirs[..3], &theirs[33..]));
}

/// Interactive routing preview adds clearance boundary envelopes when `boundaries` is enabled.
#[test]
fn route_preview_draws_clearance_boundaries_when_requested() {
    let path = common::libraries("PcbDoc")
        .into_iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (_, board) = common::open(&path);
    let page = board.pages()[0].clone();
    let clearance = page.route_clearance("", 1);
    assert!(clearance > 0.0, "expected a clearance rule on USB2CAN");
    let none = Clipboard::default();
    let mut request = Request {
        from: [0.0, 0.0],
        to: [200.0, 0.0],
        layer: 1,
        net: None,
        width: 10.0,
        conflicts: Conflicts::Ignore,
        slanted_first: false,
        corners: Default::default(),
        via: None,
        replaces: None,
        boundaries: false,
    };
    let plain = board
        .preview(
            0,
            &Edit::Route {
                request: request.clone(),
            },
            &none,
        )
        .unwrap();
    request.boundaries = true;
    let bounded = board.preview(0, &Edit::Route { request }, &none).unwrap();

    let count = |scene: &scene::Scene| scene.layers.iter().map(|l| l.shapes.len()).sum::<usize>();
    assert!(count(&bounded.scene) > count(&plain.scene));
    let halos: Vec<_> = bounded.scene.layers[0]
        .shapes
        .iter()
        .filter(|s| s.object == scene::NO_OBJECT)
        .filter_map(scene::Shape::as_line)
        .collect();
    assert!(!halos.is_empty(), "expected clearance boundary line shapes");
    let expected = 10.0 + 2.0 * clearance as f32;
    assert!(
        halos
            .iter()
            .all(|(_, _, width)| (width - expected).abs() < 0.05),
        "expected boundary width {expected}, got {halos:?}"
    );
}
