//! Checks what the Select menu finds against the bytes of the files, and against slow searches.

mod common;

use std::collections::BTreeSet;

use engine::copper::Copper;
use engine::{Group, Page, Reach};

fn all(page: &Page) -> Vec<u32> {
    page.in_area([-1e9, -1e9, 1e9, 1e9], true, |_| true)
}

#[test]
fn everything_is_inside_outside_or_across() {
    let (mut inside, mut outside, mut across, mut arrays) = (0, 0, 0, 0);
    let files = common::libraries("PcbDoc").into_iter();
    for path in files.chain(common::libraries("SchDoc")) {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let [left, bottom, right, top] = page.area;
        let (width, height) = (right - left, top - bottom);
        // The middle ninth, which leaves something on every side.
        let area = [
            left + width / 3.0,
            bottom + height / 3.0,
            right - width / 3.0,
            top - height / 3.0,
        ];
        let apart =
            |b: [f32; 4]| b[2] < area[0] || b[0] > area[2] || b[3] < area[1] || b[1] > area[3];
        let shapes: Vec<_> = page.scene.layers.iter().flat_map(|l| &l.shapes).collect();
        let found = page.group(&Group::Outside { area }, |_| true);
        let within = page.in_area(area, false, |_| true);
        assert!(within.iter().all(|o| !found.contains(o)));
        for object in all(&page) {
            let members = page.members(object);
            let is_text = |o: u32| o != object && page.objects[o as usize].kind == "Text";
            let is_own = |o: u32| members.contains(&o) && !is_text(o);
            let mut own = shapes.iter().filter(|s| is_own(s.object));
            let is_apart = own.all(|s| apart(s.bounds()));
            let zone = page.zones.iter().find(|z| z.object == object);
            let is_apart = is_apart && zone.is_none_or(|z| apart(z.bounds));
            let kind = page.objects[object as usize].kind;
            let is_found = found.contains(&object);
            match zone {
                // What is in an array comes from another file, and counts for it.
                None if kind == "Embedded Board Array" => {
                    assert!(!is_found || is_apart, "{}", path.display());
                    arrays += 1;
                }
                None => assert_eq!(is_found, is_apart, "{}: {kind} {object}", path.display()),
                // Texts of a component are found on their own, and may be nearer than it is.
                Some(zone) => assert!(!is_found || apart(zone.bounds), "{kind} {object}"),
            }
        }
        outside += found.len();
        inside += within.len();
        across += all(&page).len() - found.len() - within.len();
    }
    println!("{inside} inside, {outside} outside, {across} across");
    assert!(inside > 1000 && outside > 1000 && across > 100 && arrays == 6);
}

/// Kinds of records: type, storage and the block that says what they belong to.
const KINDS: [(u32, &str, usize); 7] = [
    (1, "Arcs6", 0),
    (2, "Pads6", 4),
    (3, "Vias6", 0),
    (4, "Tracks6", 0),
    (5, "Texts6", 0),
    (6, "Fills6", 0),
    (11, "Regions6", 0),
];

#[test]
fn free_and_locked_objects_are_those_the_file_says() {
    let (mut free, mut locked) = (0, 0);
    for path in common::libraries("PcbDoc") {
        let name = path.display();
        let (bytes, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let package = altium_io::Package::open(bytes).unwrap();
        let records = |storage: &str| {
            let records = package.records(&format!("/{storage}/Data"));
            records.map(|r| r.items).unwrap_or_default()
        };
        let is_locked = |storage: &str| -> Vec<bool> {
            let fields = records(storage).into_iter().map(|r| r.params());
            let fields = fields.map(|p| p.and_then(|p| p.get("LOCKED")));
            fields.map(|v| v.as_deref() == Some("TRUE")).collect()
        };
        let polygons = is_locked("Polygons6");
        // By their records, as the page numbers them: the type, then the position.
        let mut expected = [BTreeSet::new(), BTreeSet::new()];
        for (kind, storage, block) in KINDS {
            for (at, record) in records(storage).iter().enumerate() {
                let data = &record.blocks[block].data;
                let word = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
                let (polygon, component) = (word(5), word(7));
                let number = kind << 24 | at as u32;
                if polygon == u16::MAX && component == u16::MAX {
                    expected[0].insert(number);
                }
                let is_locked = match polygons.get(usize::from(polygon)) {
                    Some(polygon) => *polygon,
                    None => word(1) & 4 == 0,
                };
                if is_locked {
                    expected[1].insert(number);
                }
            }
        }
        for (at, _) in is_locked("Components6").iter().enumerate().filter(|c| *c.1) {
            expected[1].insert(100 << 24 | at as u32);
        }
        let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
        let drawn: BTreeSet<_> = shapes.map(|s| s.object).collect();
        for (group, expected) in [Group::Free, Group::Locked].iter().zip(expected) {
            let found = page.group(group, |_| true).into_iter();
            // 3D bodies aren't in the list above, and nor are polygons without copper. Boards
            // inside this one have no records here.
            let found = found.filter_map(|o| page.objects[o as usize].record);
            let found: BTreeSet<_> = found.filter(|r| ![12, 101].contains(&(r >> 24))).collect();
            // What isn't drawn, such as a hidden text, can't be selected.
            let is_drawn = |object: u32| page.members(object).iter().any(|o| drawn.contains(o));
            let objects = page.objects.iter().enumerate();
            let objects = objects.filter(|(_, o)| o.record.is_some_and(|r| expected.contains(&r)));
            let objects = objects.filter(|(i, _)| is_drawn(*i as u32));
            let expected: BTreeSet<_> = objects.filter_map(|(_, o)| o.record).collect();
            assert_eq!(found, expected, "{group:?} in {name}");
            match group {
                Group::Free => free += found.len(),
                _ => locked += found.len(),
            }
        }
        // Nothing on layers that are hidden.
        let hidden = page.group(&Group::Free, |_| false);
        assert_eq!(hidden, [0; 0], "{name}");
    }
    println!("{free} free, {locked} locked");
    assert!(free > 10_000 && locked > 150);
}

fn connected(page: &Page, object: u32, reach: Reach) -> BTreeSet<u32> {
    let objects = vec![object];
    let found = page.group(&Group::Connected { objects, reach }, |_| true);
    found.into_iter().collect()
}

/// A net without missing connections is all in one piece, so any of its pads leads to all of it.
#[test]
fn connected_copper_is_the_whole_net_once_it_is_routed() {
    let (mut whole, mut objects) = (0, 0);
    for path in common::libraries("PcbDoc") {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        // Planes and nets with nothing missing. What a plane connects isn't followed.
        let planes: BTreeSet<_> = page.planes().into_iter().filter_map(|p| p.net).collect();
        let copper = page.copper();
        let open: BTreeSet<_> = {
            let groups = engine::copper::groups(copper, &engine::copper::Index::new(copper));
            let missing = engine::copper::missing(copper, &groups);
            missing.iter().map(|m| m.net).collect()
        };
        for (net, about) in page.nets.iter().enumerate().take(120) {
            let net = net as u32;
            if open.contains(&net) || planes.contains(&about.name) {
                continue;
            }
            // Poured copper that touches nothing needs no connection, and isn't followed either.
            let of_net = copper.iter().filter(|c| c.net == Some(net));
            let own: BTreeSet<_> = of_net
                .filter(|c| !c.anchors.is_empty())
                .map(|c| c.object)
                .collect();
            let is_pad = |o: &&u32| page.objects[**o as usize].kind == "Pad";
            let Some(&pad) = own.iter().find(is_pad) else {
                continue;
            };
            let found = connected(&page, pad, Reach::Copper);
            assert!(own.is_subset(&found), "{}: {}", path.display(), about.name);
            let is_of_net = |o: &u32| page.objects[*o as usize].net == Some(net);
            assert!(found.iter().all(is_of_net));
            whole += 1;
            objects += own.len();
        }
    }
    println!("{whole} nets with {objects} objects");
    assert!(whole > 500 && objects > 5000);
}

/// Physical connections end at pads, and those of a component are those of its pads.
#[test]
fn physical_connections_go_from_pad_to_pad() {
    let (mut tracks, mut parts, mut shorter, mut pads) = (0, 0, 0, 0);
    for path in common::libraries("PcbDoc") {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let mut copper = page.copper().to_vec();
        copper.retain(|c| page.polygon_of(c.object).is_none());
        let kind = |o: u32| page.objects[o as usize].kind;
        // The slow way: everything against everything, over and over.
        let slowly = |start: &[u32], ends: &[&str]| {
            let nets: BTreeSet<_> = {
                let own = copper.iter().filter(|c| start.contains(&c.object));
                own.map(|c| c.net).collect()
            };
            let near: Vec<_> = copper.iter().filter(|c| nets.contains(&c.net)).collect();
            let is_start = |c: &&&Copper| start.contains(&c.object);
            let mut found: BTreeSet<u32> = near.iter().filter(is_start).map(|c| c.object).collect();
            loop {
                let is_in = |c: &&&Copper| found.contains(&c.object);
                let from: Vec<_> = near.iter().filter(is_in).collect();
                let new: Vec<_> = near
                    .iter()
                    .filter(|c| !found.contains(&c.object) && !ends.contains(&kind(c.object)))
                    .filter(|c| from.iter().any(|f| f.net == c.net && f.touches(c)))
                    .map(|c| c.object)
                    .collect();
                if new.is_empty() {
                    break;
                }
                found.extend(new);
            }
            found.retain(|o| !ends.contains(&kind(*o)));
            found
        };
        let all = common::objects(&page, "Track").into_iter();
        let drawn = all.filter(|t| copper.iter().any(|c| c.object == *t));
        let drawn: Vec<_> = drawn.collect();
        for &track in drawn.iter().step_by((drawn.len() / 4).max(1)) {
            let found = connected(&page, track, Reach::Physical);
            assert_eq!(found, slowly(&[track], &["Pad"]), "{}", path.display());
            let on_layer = connected(&page, track, Reach::PhysicalOnLayer);
            assert_eq!(on_layer, slowly(&[track], &["Pad", "Via"]));
            // The pads at its ends, and nothing beyond them.
            let with_pads = connected(&page, track, Reach::PhysicalWithPads);
            let is_end = |c: &&Copper| kind(c.object) == "Pad";
            let of_track = |c: &&Copper| found.contains(&c.object);
            let own: Vec<_> = copper.iter().filter(of_track).collect();
            let touched = copper.iter().filter(is_end);
            let touched = touched.filter(|c| own.iter().any(|f| f.net == c.net && f.touches(c)));
            let expected: BTreeSet<_> = touched.map(|c| c.object).chain(found.clone()).collect();
            pads += expected.len() - found.len();
            assert_eq!(with_pads, expected, "{}", path.display());
            shorter += usize::from(on_layer.len() < found.len());
            tracks += 1;
        }
        let components = common::objects(&page, "Component");
        for &component in components.iter().step_by((components.len() / 3).max(1)) {
            let mut members = page.members(component);
            members.retain(|m| kind(*m) == "Pad");
            let found = connected(&page, component, Reach::Component);
            assert_eq!(found, slowly(&members, &["Pad"]));
            // A pad stands for its component here.
            if let Some(&pad) = members.first() {
                assert_eq!(connected(&page, pad, Reach::Component), found);
                let nets = connected(&page, pad, Reach::ComponentNets);
                let has_net = |o: &&u32| page.objects[**o as usize].net.is_some();
                assert!(found.iter().filter(has_net).all(|o| nets.contains(o)));
            }
            parts += 1;
        }
    }
    println!("{tracks} tracks, {parts} components, {shorter} shorter on one layer");
    assert!(
        tracks > 50 && parts > 40 && shorter > 5 && pads > 50,
        "{pads}"
    );
}

#[test]
fn what_is_on_the_board_and_among_the_selected() {
    let (mut on, mut off) = (0, 0);
    for path in common::libraries("PcbDoc") {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let found = page.group(&Group::Board, |_| true);
        let everything = all(&page);
        assert!(found.iter().all(|o| everything.contains(o)));
        // Everything that is connected to something is on the board.
        let pads = common::objects(&page, "Component").into_iter();
        let here = pads.filter(|p| found.contains(p)).count();
        on += here;
        off += everything.len() - found.len();

        let [left, bottom, right, top] = page.area;
        let half = [left, bottom, (left + right) / 2.0, top];
        let half_of = |objects: &[u32]| page.among(objects, half, true, |_| true);
        assert_eq!(half_of(&everything), page.in_area(half, true, |_| true));
        // Pads count for themselves, although the area finds their components.
        let pads = common::objects(&page, "Pad");
        let bounds = common::bounds(&page);
        let touches =
            |b: [f32; 4]| b[0] <= half[2] && b[2] >= half[0] && b[1] <= half[3] && b[3] >= half[1];
        let is_left = |o: &&u32| bounds[**o as usize].is_some_and(touches);
        let expected: Vec<_> = pads.iter().filter(is_left).copied().collect();
        assert_eq!(half_of(&pads), expected, "{}", path.display());
    }
    println!("{on} components on boards, {off} objects beside them");
    assert!(on > 1000 && off > 20);
}

/// A lasso like a rectangle finds what the rectangle does, and a line what it touches.
#[test]
fn lassos_and_lines_find_the_same_as_areas() {
    let (mut inside, mut touched, mut fewer) = (0, 0, 0);
    let mut paths = common::libraries("PcbDoc");
    paths.extend(common::libraries("SchDoc").into_iter().step_by(4));
    for path in paths {
        let document = engine::Document::open(&path).unwrap();
        let page = &document.pages[0];
        let name = path.display();
        let [left, bottom, right, top] = page.area;
        let at = |x: f32, y: f32| [left + (right - left) * x, bottom + (top - bottom) * y];
        let ([l, b], [r, t]) = (at(0.21, 0.17), at(0.77, 0.83));
        let area = [l, b, r, t];
        let lasso = [[l, b], [r, b], [r, t], [l, t]];
        let own = page.by_line(&lasso, None, |_| true);
        let by_area = page.in_area(area, false, |_| true);
        // An area looks at the whole component, with what is on its other layers, and the lasso at each
        // shape. Texts that lie over the edge with their box alone may differ.
        let bounds = common::bounds(page);
        let is_over = |o: &u32| {
            let b4 = bounds[*o as usize];
            b4.is_some_and(|v| v[0] < l + 1.0 || v[1] < b + 1.0 || v[2] > r - 1.0 || v[3] > t - 1.0)
        };
        let lost = by_area
            .iter()
            .filter(|o| !own.contains(o) && !is_over(o))
            .count();
        assert_eq!(lost, 0, "{name}");
        inside += own.len();
        // A line is touched by no more than the thin area around it, and by what its middle is on.
        let (from, to) = (at(0.0, 0.5), at(1.0, 0.5));
        let line = page.by_line(&[from, to], None, |_| true);
        let thin = [left, from[1], right, from[1]];
        let near = page.in_area(thin, true, |_| true);
        assert!(line.iter().all(|o| near.contains(o)), "{name}");
        touched += line.len();
        fewer += near.len() - line.len();
        // Taking away from a selection can name parts of components as well.
        let pads = common::objects(page, "Pad");
        let some = page.by_line(&lasso, Some(&pads), |_| true);
        assert!(some.iter().all(|o| pads.contains(o)));
    }
    println!("{inside} inside, {touched} touched, {fewer} only with their box");
    assert!(inside > 5000 && touched > 300);
}

#[test]
fn all_of_a_large_selection_counts() {
    let path = common::libraries("PcbDoc")
        .into_iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"));
    let document = engine::Document::open(&path.unwrap()).unwrap();
    let page = &document.pages[0];
    let mut tracks = common::objects(page, "Track");
    assert!(tracks.len() > 300);
    assert_eq!(page.kinds_of(&tracks), [("Track", tracks.len())].into());
    let same = page.properties_of(&tracks);
    assert!(!same.is_empty());
    // One of another kind at the very end, and they have nothing in common to change.
    tracks.push(common::objects(page, "Via")[0]);
    let kinds = page.kinds_of(&tracks);
    assert_eq!(kinds, [("Track", tracks.len() - 1), ("Via", 1)].into());
    assert!(page.properties_of(&tracks).is_empty());
}

/// One pass through the drawing finds the same boxes as looking for each object.
#[test]
fn boxes_go_around_objects_and_their_parts() {
    let mut compared = 0;
    let mut tighter = 0;
    for name in ["USB2CAN.PcbDoc", "USB2CAN.SchDoc"] {
        let paths = common::libraries(&name[name.len() - 6..]);
        let path = paths.iter().find(|p| p.ends_with(name)).unwrap();
        let (_, editor) = common::open(path);
        let page = editor.pages()[0].clone();
        // With parts next to what they belong to, and one twice.
        let mut asked: Vec<u32> = (0..page.objects.len() as u32).collect();
        asked.push(0);
        let boxes = page.boxes_of(&asked);
        let selected = page.selection_boxes(&asked);
        for ((&o, full), frame) in asked.iter().zip(&boxes).zip(selected) {
            if *full != frame {
                assert_eq!(page.object(o).unwrap().kind, "Pin");
                let lines = page
                    .scene
                    .layers
                    .iter()
                    .flat_map(|layer| &layer.shapes)
                    .filter(|s| s.object == o && s.as_line().is_some());
                let frame = frame.unwrap();
                assert!(lines.clone().count() > 0);
                for line in lines {
                    assert_eq!(scene::join(frame, line.bounds()), frame);
                }
                tighter += 1;
            }
        }
        for (object, found) in asked.iter().zip(&boxes) {
            let is_text = |o: &engine::Object| {
                ["Parameter", "Designator", "Comment", "Text"].contains(&o.kind)
            };
            let own = page.scene.bounds_of(|o| {
                let part = &page.objects[o as usize];
                o == *object || part.owner == Some(*object) && !is_text(part)
            });
            assert_eq!(*found, own, "{name}: {object}");
            compared += usize::from(own.is_some());
        }
        assert_eq!(page.members_of(&asked[..1]), page.members(0));
    }
    assert!(tighter > 0);
    assert!(compared > 500, "{compared}");
}

/// Spatial hit index matches linear scene hit-testing on Titan and speeds up hit queries.
#[test]
fn hit_index_matches_linear_scan_on_titan() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/more/titan/003-00004.PcbDoc");
    if !path.is_file() {
        return;
    }
    let (_, editor) = common::open(&path);
    let page = editor.pages()[0].clone();
    let [left, bottom, right, top] = page.area;
    let index = scene::HitIndex::build(&page.scene);
    let mut points = Vec::new();
    for i in 0..80 {
        let fx = ((i * 37) % 100) as f32 / 100.0;
        let fy = ((i * 53) % 100) as f32 / 100.0;
        points.push([left + (right - left) * fx, bottom + (top - bottom) * fy]);
    }
    let mut checked = 0;
    let t_linear = std::time::Instant::now();
    let mut expected = Vec::with_capacity(points.len());
    for &at in &points {
        expected.push(page.scene.hit(at, 12.0, |_| true));
    }
    let linear_ms = t_linear.elapsed().as_secs_f64() * 1000.0;

    let t_indexed = std::time::Instant::now();
    for (&at, want) in points.iter().zip(&expected) {
        let got = index.hit(&page.scene, at, 12.0, |_| true);
        assert_eq!(&got, want, "mismatch at {at:?}");
        checked += 1;
    }
    let indexed_ms = t_indexed.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(checked, points.len());
    println!(
        "Titan hit-test (80 queries): linear={linear_ms:.2}ms indexed={indexed_ms:.2}ms ({:.1}x)",
        linear_ms / indexed_ms.max(0.001)
    );
    assert!(
        indexed_ms < linear_ms,
        "indexed ({indexed_ms:.2}ms) should beat linear ({linear_ms:.2}ms)"
    );
}

/// Unrouted ratsnest lines belong to hoverable `Connection` objects linked to their net, so live
/// highlight works on them, while box/area selection ignores them (#36).
#[test]
fn ratsnest_lines_report_their_net_on_hit_and_are_excluded_from_area_selection() {
    const CONNECTIONS: i32 = 85;
    let mut checked = 0;
    for path in common::libraries("PcbDoc") {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let Some((layer_idx, layer)) = page
            .scene
            .layers
            .iter()
            .enumerate()
            .find(|(_, l)| l.id == CONNECTIONS && !l.shapes.is_empty())
        else {
            continue;
        };
        let selected = all(&page);
        for shape in layer.shapes.iter().take(5) {
            let object = shape.object;
            assert_ne!(object, scene::NO_OBJECT, "{}", path.display());
            let info = page.object(object).expect("ratsnest object exists");
            assert_eq!(info.kind, "Connection");
            let net = info.net.expect("ratsnest object belongs to a net") as usize;
            assert!(
                page.nets[net].objects.contains(&object),
                "net {} should include its ratsnest connection object",
                page.nets[net].name
            );
            assert!(
                !selected.contains(&object),
                "ratsnest connection object must not be area-selectable"
            );
            let (from, to, _) = shape.as_line().expect("ratsnest shape is a line");
            let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
            let hits = page.hit(mid, 5.0, |i| (i == layer_idx).then_some(0));
            assert!(hits.contains(&object), "midpoint hit on {}", path.display());
            checked += 1;
        }
    }
    assert!(
        checked > 0,
        "expected at least one sample with unrouted ratsnest lines"
    );
}

/// Clicking a schematic component's pin selects the Pin first (before its owning Part) so its
/// designator, electrical type, and other properties can be inspected (#38).
#[test]
fn clicking_schematic_pin_selects_pin_before_part_and_shows_properties() {
    let mut checked = 0;
    for path in common::libraries("SchDoc").into_iter().take(5) {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        // Click directly on a drawn pin line (not empty space inside its label bounding box).
        let pin_hit = page
            .scene
            .layers
            .iter()
            .flat_map(|l| &l.shapes)
            .find_map(|s| {
                let info = page.object(s.object)?;
                if info.kind != "Pin" {
                    return None;
                }
                let owner = info.owner?;
                let (from, to, _) = s.as_line()?;
                let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
                Some((s.object, owner, mid))
            });
        let Some((object, owner, mid)) = pin_hit else {
            continue;
        };
        let hits = page.hit(mid, 5.0, |_| Some(0));
        assert_eq!(
            hits.first().copied(),
            Some(object),
            "expected Pin {object} first at {mid:?} in {}, got {hits:?}",
            path.display()
        );
        assert!(
            hits.contains(&owner),
            "owning Part {owner} should remain in hit stack for Shift+Tab cycling"
        );
        let props = page.properties(object);
        let row_names: Vec<_> = props
            .iter()
            .flat_map(|s| &s.rows)
            .map(|r| r.name.as_str())
            .collect();
        assert!(row_names.contains(&"Electrical Type"));
        assert!(row_names.contains(&"Pin Length"));
        assert!(row_names.contains(&"Show Designator"));
        assert!(row_names.contains(&"Show Name"));
        checked += 1;
    }
    assert!(checked > 0, "expected at least one schematic with pins");
}

/// PCB `connection_near` respects the `kinds` filter for Objects for Snapping (#35).
#[test]
fn pcb_connection_near_filters_by_snap_target_kinds() {
    let mut checked = 0;
    for path in common::libraries("PcbDoc").into_iter().take(3) {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let only_pads = vec!["pads".to_owned()];
        let none: Vec<String> = Vec::new();
        let pad_at = page
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.kind == "Pad")
            .find_map(|(index, _)| {
                let bounds = page.scene.bounds_of(|o| o == index as u32)?;
                let at = [
                    f64::from(bounds[0] + bounds[2]) / 2.0 + page.scene.origin[0],
                    f64::from(bounds[1] + bounds[3]) / 2.0 + page.scene.origin[1],
                ];
                page.connection_near(at, 1.0, None, Some(&only_pads))
            });
        let Some(at) = pad_at else { continue };
        assert!(
            page.connection_near(at, 1.0, None, Some(&only_pads))
                .is_some(),
            "pad center should snap when pads are enabled in {}",
            path.display()
        );
        assert!(
            page.connection_near(at, 1.0, None, Some(&none)).is_none(),
            "pad center must not snap when no snap targets are enabled"
        );
        checked += 1;
    }
    assert!(checked > 0, "expected at least one board with pads");
}

/// Engine-side category filtering handles >200 objects without truncation (#40) and classifies
/// poured polygon pieces under `"polygons"` (#42).
#[test]
fn selection_category_filters_more_than_200_objects_and_includes_poured_polygons() {
    let mut big_board_checked = false;
    let mut poured_polygon_checked = false;
    for path in common::libraries("PcbDoc") {
        let (_, editor) = common::open(&path);
        let page = editor.pages()[0].clone();
        let everything = all(&page);
        let tracks_only = vec!["tracks".to_owned()];
        let filtered_tracks = page.filter_by_categories(everything.clone(), Some(&tracks_only));
        if filtered_tracks.len() > 200 {
            big_board_checked = true;
            assert!(
                filtered_tracks
                    .iter()
                    .all(|&o| page.selection_category(o) == "tracks")
            );
        }
        let poured: Vec<_> = (0..page.objects.len() as u32)
            .filter(|&o| page.polygon_of(o).is_some())
            .collect();
        if !poured.is_empty() {
            poured_polygon_checked = true;
            let polygons_only = vec!["polygons".to_owned()];
            let matched = page.filter_by_categories(poured.clone(), Some(&polygons_only));
            assert_eq!(matched.len(), poured.len(), "{}", path.display());
        }
        if big_board_checked && poured_polygon_checked {
            break;
        }
    }
    assert!(big_board_checked, "expected a board with >200 tracks");
    assert!(
        poured_polygon_checked,
        "expected a board with poured polygons"
    );
}
