//! Internal planes. No sample has any, so they are put into real boards, and what is plotted is
//! compared with what the rules say about each point.

mod common;
#[allow(dead_code)]
#[path = "common/gerber.rs"]
mod gerber;

use std::collections::BTreeSet;

use common::{check_lists, streams};
use engine::copper::{Copper, gap, nearest};
use engine::{
    Clipboard, Edit, Editor, ItemKind, LayerKind, NewItem, OutputKind, Page, StackLayer, Value,
};

type At = [f64; 2];
const PLANE: i32 = 39;

fn apply(editor: &mut Editor, edit: &Edit) -> Vec<u32> {
    editor
        .apply(0, edit, &Clipboard::default())
        .unwrap()
        .objects
}

fn open(name: &str) -> Editor {
    let paths = common::libraries("PcbDoc");
    let path = paths.into_iter().find(|p| p.ends_with(name)).unwrap();
    common::open(&path).1
}

/// Puts a plane on a net below the top layer.
fn add_plane(editor: &mut Editor, net: &str, pullback: f64) {
    let mut layers = editor.stack().unwrap();
    let top = layers
        .iter()
        .position(|l| l.kind == LayerKind::Signal)
        .unwrap();
    let new = |kind, name: &str, thickness| StackLayer {
        id: None,
        kind,
        name: name.to_owned(),
        thickness: Some(thickness),
        material: None,
        constant: (kind == LayerKind::Core).then_some(4.2),
        loss: None,
        net: (kind == LayerKind::Plane).then(|| net.to_owned()),
        pullback: (kind == LayerKind::Plane).then_some(pullback),
    };
    layers.insert(top + 1, new(LayerKind::Plane, "Power", 1.4));
    layers.insert(top + 1, new(LayerKind::Core, "Core", 8.0));
    apply(editor, &Edit::LayerStack { layers });
}

/// A board's edge, with arcs as short lines.
fn outline(editor: &mut Editor) -> Vec<At> {
    let package = altium_io::Package::open(editor.to_bytes().unwrap()).unwrap();
    let fields = package.records("/Board6/Data").unwrap().items[0]
        .params()
        .unwrap();
    let number = |key: &str, n: usize| -> Option<f64> {
        let text = fields.get(&format!("{key}{n}"))?;
        text.trim().trim_end_matches("mil").parse().ok()
    };
    let mut ring = Vec::new();
    for n in 0.. {
        let (Some(x), Some(y)) = (number("VX", n), number("VY", n)) else {
            return ring;
        };
        ring.push([x, y]);
        if number("KIND", n) == Some(0.0) {
            continue;
        }
        let get = |key: &str| number(key, n).unwrap();
        let (center, radius, start) = ([get("CX"), get("CY")], get("R"), get("SA"));
        let sweep = (get("EA") - start).rem_euclid(360.0);
        let point = |i: usize| {
            let (sin, cos) = (start + sweep * i as f64 / 32.0).to_radians().sin_cos();
            [center[0] + radius * cos, center[1] + radius * sin]
        };
        let mut arc: Vec<At> = (0..=32).map(point).collect();
        if gap(arc[32], [x, y]) < gap(arc[0], [x, y]) {
            arc.reverse();
        }
        ring.extend(arc);
    }
    ring
}

/// Boards with planes, and the folders of what Altium plotted for them.
const OAK: [(&str, usize); 3] = [
    ("BG0250TG_DepthAI_Mono_Camera/PCB/BG0250TG.PcbDoc", 1),
    (
        "DD2090FFC_DepthAI_4-camera_FFC/PCB/DD2090_4CAM_FFC.PcbDoc",
        2,
    ),
    ("OAK-T/EL6905_OAK-T_Power-board/PCB/EL6905.PcbDoc", 1),
];

/// Altium plots planes in the negative: what is dark has no copper.
#[test]
fn planes_are_plotted_as_altium_does() {
    const STEP: f64 = 1.0;
    let mut compared = 0;
    for (name, planes) in OAK {
        let mut editor = open(name);
        let page = editor.pages()[0].clone();
        let output = page.output(OutputKind::Gerbers);
        let edge = outline(&mut editor);
        let [ox, oy] = page.datum;
        let edge: Vec<At> = edge.iter().map(|p| [p[0] - ox, p[1] - oy]).collect();
        let low = [0, 1].map(|i| edge.iter().map(|p| p[i]).fold(f64::MAX, f64::min));
        let high = [0, 1].map(|i| edge.iter().map(|p| p[i]).fold(f64::MIN, f64::max));
        let area = [low[0], low[1], high[0], high[1]];
        let path = common::libraries("PcbDoc")
            .into_iter()
            .find(|p| p.ends_with(name))
            .unwrap();
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let folder = path.parent().unwrap().parent().unwrap();
        let folder = folder.join("Docs/Fabrication Outputs/Gerber");
        for plane in 1..=planes {
            let file = folder.join(format!("{stem}.GP{plane}"));
            let theirs = String::from_utf8_lossy(&std::fs::read(file).unwrap()).into_owned();
            let mut theirs = gerber::read(&theirs).draw(area, STEP);
            let ending = format!("_Copper_Plane_{plane}.gbr");
            let ours = output.files.iter().find(|f| f.ending == ending).unwrap();
            let mut ours = gerber::read(&ours.contents).draw(area, STEP);
            for y in 0..theirs.height {
                for x in 0..theirs.width {
                    let at = [x, y].map(|v| (v as f64 + 0.5) * STEP);
                    let at = [area[0] + at[0], area[1] + at[1]];
                    let i = y * theirs.width + x;
                    let is_on_board = engine::copper::inside(&edge, at);
                    theirs.points[i] = is_on_board && !theirs.points[i];
                    ours.points[i] &= is_on_board;
                }
            }
            let [more, less] = ours.differs(&theirs, 1);
            let share = |v: &Vec<(usize, usize)>| 100.0 * v.len() as f64 / theirs.count() as f64;
            println!(
                "{stem} {plane}: {:.4}% more, {:.4}% less",
                share(&more),
                share(&less)
            );
            if let Ok(folder) = std::env::var("PICTURES") {
                let file = std::path::PathBuf::from(folder).join(format!("{stem}-{plane}.ppm"));
                ours.save_with(&theirs, &file);
            }
            assert!(
                share(&more) < 0.001 && share(&less) < 0.001,
                "{stem} {plane}"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 4);
}

/// Altium has a record for each part of a plane, and tracks and arcs along the edge. An edit that
/// brings a plane back to what it was has to leave all of them as they were.
#[test]
fn records_of_planes_are_like_altiums() {
    for (name, planes) in OAK {
        let mut editor = open(name);
        let page = editor.pages()[0].clone();
        let parts = page.planes();
        assert_eq!(
            parts.iter().map(|p| p.layer).collect::<BTreeSet<_>>().len(),
            planes
        );
        // Every part has one, and its net is that of the part.
        assert!(parts.iter().all(|p| p.polygon.is_some()), "{name}");
        let records = |editor: &mut Editor| {
            let package = altium_io::Package::open(editor.to_bytes().unwrap()).unwrap();
            let read = |storage: &str| package.records(&format!("/{storage}/Data")).unwrap().items;
            let on_plane = |storage: &str| {
                let own = read(storage)
                    .into_iter()
                    .filter(|r| (39..=54).contains(&r.blocks[0].data[0]));
                own.map(|r| r.blocks[0].data.clone()).collect::<Vec<_>>()
            };
            let polygons = read("Polygons6").into_iter().map(|r| r.params().unwrap());
            let split = polygons.filter(|p| p.get("POLYGONTYPE").as_deref() == Some("Split Plane"));
            let board = read("Board6")[0].params().unwrap();
            let net = board.get("PLANE1NETNAME").unwrap();
            (
                on_plane("Tracks6"),
                on_plane("Arcs6"),
                split.collect::<Vec<_>>(),
                net,
            )
        };
        let before = records(&mut editor);
        assert_eq!(before.2.len(), parts.len());
        assert_eq!(
            before.3 == "(Multiple Nets)",
            parts.iter().any(|p| p.is_split)
        );

        // A change of the pullback changes the edge, and changing it back gives the same edge.
        let stack = editor.stack().unwrap();
        let mut wider = stack.clone();
        let planes = wider.iter_mut().filter(|l| l.kind == LayerKind::Plane);
        planes.for_each(|l| l.pullback = Some(l.pullback.unwrap() + 10.0));
        apply(&mut editor, &Edit::LayerStack { layers: wider });
        let changed = records(&mut editor);
        let width = |record: &[u8]| i32::from_le_bytes(record[29..33].try_into().unwrap());
        let edges = |tracks: &[Vec<u8>]| -> Vec<Vec<u8>> {
            let own = tracks.iter().filter(|t| t[5..7] == [0xFE, 0xFF]);
            own.cloned().collect()
        };
        let (old, new) = (edges(&before.0), edges(&changed.0));
        assert!(!old.is_empty() && !new.is_empty(), "{name}");
        let first = width(&old[0]);
        assert!(new.iter().all(|t| width(t) == first + 200_000), "{name}");
        assert_eq!(changed.2.len(), before.2.len());
        check_lists(&streams(editor.to_bytes().unwrap())).unwrap();

        apply(&mut editor, &Edit::LayerStack { layers: stack });
        let back = records(&mut editor);
        // But for sides of no length, which Altium has too.
        let sizes = |tracks: &[Vec<u8>]| {
            let number =
                |t: &[u8], at: usize| i32::from_le_bytes(t[at..at + 4].try_into().unwrap());
            let key = |t: &Vec<u8>| {
                let ends = [
                    [number(t, 13), number(t, 17)],
                    [number(t, 21), number(t, 25)],
                ];
                let round = |p: [i32; 2]| p.map(|v| (f64::from(v) / 100.0).round() as i32);
                let mut ends = ends.map(round);
                ends.sort_unstable();
                (ends, width(t))
            };
            let mut all: Vec<_> = tracks.iter().map(key).collect();
            all.retain(|(ends, _)| {
                (ends[0][0] - ends[1][0])
                    .abs()
                    .max((ends[0][1] - ends[1][1]).abs())
                    > 10
            });
            all.sort_unstable();
            all
        };
        assert_eq!(sizes(&back.0), sizes(&before.0), "{name}");
        assert_eq!(back.1.len(), before.1.len());
        let shapes = |page: &Page| -> Vec<_> {
            let parts = page.planes().into_iter();
            parts.map(|p| (p.layer, p.net, p.objects.len())).collect()
        };
        assert_eq!(shapes(&editor.pages()[0]), shapes(&page), "{name}");
        assert_eq!(back.3, before.3);
        editor.undo().unwrap();
        editor.undo().unwrap();
        assert_eq!(records(&mut editor), before);
    }
}

/// The corners of a board's edge, if it has only straight sides.
fn edge(editor: &mut Editor) -> Option<Vec<At>> {
    let package = altium_io::Package::open(editor.to_bytes().unwrap()).unwrap();
    let fields = package.records("/Board6/Data").unwrap().items[0]
        .params()
        .unwrap();
    let number = |key: String| -> Option<f64> {
        let text = fields.get(&key)?;
        text.trim().trim_end_matches("mil").parse().ok()
    };
    let corner = |n: usize| Some([number(format!("VX{n}"))?, number(format!("VY{n}"))?]);
    let corners: Vec<At> = (0..).map_while(corner).collect();
    let is_straight = (0..corners.len()).all(|n| number(format!("KIND{n}")) == Some(0.0));
    is_straight.then_some(corners)
}

struct Hole {
    at: At,
    radius: f64,
    net: Option<String>,
}

/// Round holes, and the middles of others.
fn holes(page: &Page) -> (Vec<Hole>, Vec<At>) {
    let (mut round, mut others) = (Vec::new(), Vec::new());
    let mut seen = BTreeSet::new();
    for piece in page.copper() {
        let kind = page.objects[piece.object as usize].kind;
        if !matches!(kind, "Pad" | "Via") || !seen.insert(piece.object) {
            continue;
        }
        let sections = page.properties(piece.object);
        let rows: Vec<_> = sections.iter().flat_map(|s| &s.rows).collect();
        let row = |key: &str| {
            let mut rows = rows.iter();
            let own = rows.find(|r| r.field.as_ref().is_some_and(|f| f.key == key));
            own.map(|r| &r.value)
        };
        let Some(Value::Length(size)) = row("HoleSize") else {
            continue;
        };
        if *size <= 0.0 {
            continue;
        }
        let is_round = kind == "Via" || matches!(row("HoleShape"), Some(Value::Choice(0)));
        if !is_round {
            others.push(piece.anchors[0]);
            continue;
        }
        round.push(Hole {
            at: piece.anchors[0],
            radius: size / 2.0,
            net: page
                .net_name(piece.object)
                .filter(|_| row("Plated") != Some(&Value::Flag(false)))
                .map(str::to_owned),
        });
    }
    (round, others)
}

/// A length that the only rule of a kind has.
fn rule(editor: &Editor, kind: &str, key: &str) -> f64 {
    let rules = editor.rules().unwrap();
    let own: Vec<_> = rules
        .iter()
        .filter(|r| r.kind == kind && r.enabled)
        .collect();
    assert_eq!(own.len(), 1, "{kind}");
    let value = own[0].fields.iter().find(|(k, _)| k == key);
    match value.map(|(_, v)| v) {
        Some(Value::Length(value)) => *value,
        Some(Value::Choice(value)) => f64::from(*value),
        Some(Value::Text(value)) => value.parse().unwrap(),
        other => panic!("{kind} {key} is {other:?}"),
    }
}

/// Whether there should be copper at a point, or `None` if it is too near to an edge to say.
/// Written without looking at how planes are made.
struct Expected {
    edge: Vec<At>,
    holes: Vec<Hole>,
    net: String,
    pullback: f64,
    clearance: f64,
    expansion: f64,
    air: f64,
    width: f64,
}

impl Expected {
    fn at(&self, p: At) -> Option<bool> {
        const NEAR: f64 = 1.5;
        let mut copper = Some(engine::copper::inside(&self.edge, p));
        let mut limit = |value: f64| {
            // Below 0 is where no copper is.
            if value.abs() < NEAR {
                copper = copper.filter(|c| !c);
            } else if value < 0.0 {
                copper = Some(false);
            }
        };
        let sides = self.edge.iter().zip(self.edge.iter().cycle().skip(1));
        let away = sides
            .map(|(a, b)| gap(nearest((*a, *b), p), p))
            .fold(f64::MAX, f64::min);
        limit(away - self.pullback);
        for hole in &self.holes {
            let away = gap(hole.at, p);
            if away > hole.radius + 100.0 {
                continue;
            }
            if hole.net.as_deref() != Some(&*self.net) {
                limit(away - hole.radius - self.clearance);
                continue;
            }
            let inner = hole.radius + self.expansion;
            let in_ring = (away - inner).min(inner + self.air - away);
            // Four spokes, all slanted.
            let [dx, dy] = [p[0] - hole.at[0], p[1] - hole.at[1]];
            let [x, y] = [dx + dy, dx - dy].map(|v| v / 2f64.sqrt());
            let beside = x.abs().min(y.abs()) - self.width / 2.0;
            limit(-in_ring.min(beside));
        }
        copper
    }
}

#[test]
fn planes_are_what_the_rules_say() {
    let (mut points, mut free, mut boards) = (0, 0, 0);
    for (name, net) in [
        ("odrive/v3/PCB.PcbDoc", "GND"),
        ("odrive/v2/Inverter.PcbDoc", "GND"),
        ("lorabug/PCBFireflyCaseV4.PcbDoc", "GND"),
        ("TestData/USB Power Adapter.PcbDoc", "GND"),
    ] {
        let mut editor = open(name);
        let Some(edge) = edge(&mut editor) else {
            println!("{name}: the edge has arcs");
            continue;
        };
        let start = std::time::Instant::now();
        add_plane(&mut editor, net, 30.0);
        println!("{name}: {:?}", start.elapsed());
        let page = editor.pages()[0].clone();
        assert_eq!(page.planes().len(), 1, "{name}");
        let (holes, others) = holes(&page);
        let own = holes
            .iter()
            .filter(|h| h.net.as_deref() == Some(net))
            .count();
        assert!(
            own > 3 && holes.len() > own,
            "{name}: {own} of {}",
            holes.len()
        );
        let expected = Expected {
            edge,
            holes,
            net: net.to_owned(),
            pullback: 30.0,
            clearance: rule(&editor, "PlaneClearance", "CLEARANCE"),
            expansion: rule(&editor, "PlaneConnect", "RELIEFEXPANSION"),
            air: rule(&editor, "PlaneConnect", "RELIEFAIRGAP"),
            width: rule(&editor, "PlaneConnect", "RELIEFCONDUCTORWIDTH"),
        };
        let output = page.output(OutputKind::Gerbers);
        assert!(output.warnings.is_empty(), "{:?}", output.warnings);
        let plane = output
            .files
            .iter()
            .find(|f| f.ending == "_Copper_Plane_1.gbr")
            .unwrap();
        let drawn = gerber::read(&plane.contents);
        let has = |text: &str| drawn.attributes.iter().any(|a| a.contains(text));
        assert!(has("FileFunction,Copper,L2,Inr"), "{:?}", drawn.attributes);
        assert!(has("FilePolarity,Positive"));
        // Files are measured from the board's origin.
        let [ox, oy] = page.datum;
        let [left, bottom, right, top] = drawn.bounds();
        let area = [left - 60.0, bottom - 60.0, right + 60.0, top + 60.0];
        const STEP: f64 = 4.0;
        let bitmap = drawn.draw(area, STEP);
        let mut wrong = Vec::new();
        for y in 0..bitmap.height {
            for x in 0..bitmap.width {
                let p = [
                    area[0] + (x as f64 + 0.5) * STEP + ox,
                    area[1] + (y as f64 + 0.5) * STEP + oy,
                ];
                if others.iter().any(|o| gap(*o, p) < 200.0) {
                    continue;
                }
                let Some(wanted) = expected.at(p) else {
                    continue;
                };
                points += 1;
                free += usize::from(!wanted);
                if wanted != bitmap.points[y * bitmap.width + x] {
                    wrong.push((p, wanted));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{name}: {} wrong, such as {:?}",
            wrong.len(),
            &wrong[..3.min(wrong.len())]
        );
        check_lists(&streams(editor.to_bytes().unwrap())).unwrap();
        boards += 1;
    }
    println!("{points} points, {free} of them free");
    assert!(boards >= 3 && points > 1_000_000 && free > 50_000);
}

/// How many connections of a net are missing.
fn missing(page: &Page, net: &str) -> usize {
    let found = page.check_rules().into_iter();
    found
        .filter(|v| v.rule == "UnRoutedNet" && v.text.contains(&format!("Net {net} ")))
        .count()
}

#[test]
fn planes_connect_what_goes_through_them() {
    let mut editor = open("USB2CAN.PcbDoc");
    // Without its pours, this board has nothing that connects the ground.
    let mut polygons = editor.pages()[0].polygons();
    polygons.iter_mut().for_each(|p| p.shelved = true);
    apply(&mut editor, &Edit::Polygons { polygons });
    let page = editor.pages()[0].clone();
    let before = missing(&page, "GND");
    assert!(before > 20, "{before}");
    add_plane(&mut editor, "GND", 20.0);
    let with = editor.pages()[0].clone();
    let part = &with.planes()[0];
    assert_eq!((part.net.as_deref(), part.is_split), (Some("GND"), false));
    let after = missing(&with, "GND");
    // Everything that is joined was in a group of its own, or in one with others.
    assert!(
        after < before && before - after <= part.objects.len(),
        "{after} of {before}"
    );
    let bytes = streams(editor.to_bytes().unwrap());

    // On another net it connects nothing of this one.
    let at = part.outline[0];
    let net = |net: &str, at| Edit::PlaneNet {
        layer: PLANE,
        at,
        net: Some(net.to_owned()),
    };
    apply(&mut editor, &net("+3.3", at));
    let other = editor.pages()[0].clone();
    assert_eq!(other.planes()[0].net.as_deref(), Some("+3.3"));
    assert_eq!(missing(&other, "GND"), before);
    editor.undo().unwrap();
    assert!(streams(editor.to_bytes().unwrap()) == bytes);
}

fn line(from: At, to: At, width: f64) -> Edit {
    Edit::Place {
        item: NewItem {
            kind: ItemKind::Track,
            points: vec![from, to],
            motions: Vec::new(),
            fields: vec![
                ("Layer".to_owned(), Value::Choice(PLANE)),
                ("Width".to_owned(), Value::Length(width)),
            ],
        },
    }
}

#[test]
fn lines_split_a_plane() {
    let mut editor = open("USB2CAN.PcbDoc");
    add_plane(&mut editor, "GND", 20.0);
    let whole = editor.pages()[0].clone();
    let ring = whole.planes()[0].outline.clone();
    let copper = whole.copper().len();
    let joined: BTreeSet<u32> = whole.planes()[0].objects.iter().copied().collect();
    let low = [0, 1].map(|i| ring.iter().map(|p| p[i]).fold(f64::MAX, f64::min));
    let high = [0, 1].map(|i| ring.iter().map(|p| p[i]).fold(f64::MIN, f64::max));
    let middle = [0, 1].map(|i| (low[i] + high[i]) / 2.0);
    // A line that doesn't reach the other side is only a gap.
    apply(&mut editor, &line([middle[0], low[1] - 5.0], middle, 15.0));
    assert_eq!(editor.pages()[0].planes().len(), 1);
    let placed = apply(&mut editor, &line(middle, [middle[0], high[1] + 5.0], 15.0));
    let split = editor.pages()[0].clone();
    let parts = split.planes();
    assert_eq!(parts.len(), 2);
    assert!(
        parts
            .iter()
            .all(|p| p.is_split && p.net.as_deref() == Some("GND"))
    );
    // Lines on a plane aren't copper, and break no rule.
    assert_eq!(split.copper().len(), copper);
    assert_eq!(split.check_rules().len(), whole.check_rules().len());
    // Together they join what the whole did, except for what the line runs over.
    let (a, b) = (&parts[0].objects, &parts[1].objects);
    assert!(!a.is_empty() && !b.is_empty() && a.iter().all(|o| !b.contains(o)));
    let ends = |page: &Page, object: u32| {
        let pieces = page.copper();
        let own = pieces.iter().find(|c: &&Copper| c.object == object);
        own.unwrap().anchors[0]
    };
    let places = |page: &Page, objects: &[u32]| -> Vec<At> {
        objects.iter().map(|o| ends(page, *o)).collect()
    };
    let old: Vec<_> = joined.iter().copied().collect();
    let lost = places(&whole, &old).into_iter().filter(|p| {
        let now = [places(&split, a), places(&split, b)].concat();
        !now.iter().any(|q| gap(*p, *q) < 0.01)
    });
    for p in lost {
        assert!((p[0] - middle[0]).abs() < 8.0, "{p:?} was lost");
    }
    assert!(
        places(&split, a)
            .iter()
            .all(|p| (p[0] < middle[0]) == (places(&split, a)[0][0] < middle[0]))
    );

    // One part gets another net, which it keeps in the file.
    let left = [low[0] + 40.0, middle[1]];
    let edit = Edit::PlaneNet {
        layer: PLANE,
        at: left,
        net: Some("+3.3".to_owned()),
    };
    apply(&mut editor, &edit);
    let check = |page: &Page| {
        let of = |at| page.plane_at(PLANE, at).unwrap();
        let (own, other) = (of(left), of([high[0] - 40.0, middle[1]]));
        assert_eq!(
            (own.net.as_deref(), other.net.as_deref()),
            (Some("+3.3"), Some("GND"))
        );
        assert!(own.polygon.is_some() && other.polygon.is_some());
        let nets: BTreeSet<_> = own
            .objects
            .iter()
            .map(|o| page.net_name(*o).unwrap())
            .collect();
        assert_eq!(nets.into_iter().collect::<Vec<_>>(), ["+3.3"]);
    };
    check(&editor.pages()[0]);
    // It is no polygon that could be poured.
    let polygons = editor.pages()[0].polygons().len();
    assert_eq!(polygons, whole.polygons().len());
    apply(&mut editor, &Edit::Repour { objects: None });
    check(&editor.pages()[0]);
    let bytes = editor.to_bytes().unwrap();
    check_lists(&streams(bytes.clone())).unwrap();
    let again = Editor::open("Again.PcbDoc".as_ref(), bytes)
        .unwrap()
        .unwrap();
    check(&again.pages()[0]);
    for _ in 0..3 {
        editor.undo().unwrap();
    }
    assert_eq!(editor.pages()[0].planes().len(), 1);
    drop(placed);
}

/// Altium also has lines around the cutouts in a plane. They stay when something else about a plane changes.
#[test]
fn lines_around_cutouts_stay() {
    let path = common::libraries("PcbDoc")
        .into_iter()
        .find(|p| p.ends_with("1fach_Nutzen.PcbDoc"))
        .expect("the board is in the samples");
    let (_, mut board) = common::open(&path);
    let tracks = |board: &engine::Editor| common::objects(&board.pages()[0], "Track").len();
    let before = tracks(&board);
    assert!(before > 1000);
    let layer = board.pages()[0].planes().first().expect("a plane").layer;
    let item = engine::NewItem {
        kind: engine::ItemKind::Track,
        points: vec![[0.0, 0.0], [100.0, 0.0]],
        motions: Vec::new(),
        fields: vec![("Layer".into(), engine::Value::Choice(layer))],
    };
    let none = engine::Clipboard::default();
    board
        .apply(0, &engine::Edit::Place { item }, &none)
        .unwrap();
    assert_eq!(tracks(&board), before + 1);
}
