//! Routes tracks on real boards, and checks each against every piece of copper.

mod common;

use std::time::{Duration, Instant};

use engine::copper::{Copper, Outline, gap};
use engine::{Clipboard, Conflicts, Document, Edit, Editor, Request, ViaSize};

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
        let pieces = page.copper();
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
                via: None,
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
            via: None,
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
        via: Some(ViaSize {
            diameter: 50.0,
            hole: 28.0,
        }),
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
