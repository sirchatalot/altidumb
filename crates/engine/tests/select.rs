//! Checks what the Select menu finds against the bytes of the files, and against slow searches.

mod common;

use std::collections::BTreeSet;

use engine::{Group, Page};

fn all(page: &Page) -> Vec<u32> {
    page.in_area([-1e9, -1e9, 1e9, 1e9], true, |_| true)
}

#[test]
fn everything_is_inside_outside_or_across() {
    let (mut inside, mut outside, mut across) = (0, 0, 0);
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
    assert!(inside > 1000 && outside > 1000 && across > 100);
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
