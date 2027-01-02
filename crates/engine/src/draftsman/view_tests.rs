//! Checks what views of the board look like. The numbers come from two PDF files that Altium made of the sample drawings.

use std::path::Path;

use altium_io::xml::Element;
use scene::{Color, Scene};

use super::canvas::MIL;
use super::draw::{self, Shared};
use super::tests::{DRAWINGS, now, open};
use super::values::{set, set_color};
use super::{Contour, Facts, PAGES, PartKind, around, element, needed, placing, shared};
use crate::edit::FieldValue;
use crate::special::Scope;
use crate::{Clipboard, Edit, Editor};

const COPPER: Color = [200, 30, 40, 128];
const SMALL: Color = [10, 20, 230, 255];
const LARGE: Color = [20, 230, 30, 255];
const MASK: Color = [120, 0, 130, 60];
const INK: Color = [90, 80, 10, 255];

/// Draws nothing but the first view of the sample, which is from the top, after a change.
fn look(facts: Option<Facts>, change: impl Fn(&mut Element<'static>, &mut Shared)) -> Scene {
    let editor = open(DRAWINGS[0]);
    let mut shared = shared(editor.package(), facts);
    let mut pages = needed(editor.package(), PAGES).unwrap();
    let page = pages.children_mut().next().unwrap();
    let items = page.at_mut("Items").unwrap();
    let mut first = true;
    items.remove(|i| draw::kind_of(i) != "BoardAssemblyViewData" || !std::mem::take(&mut first));
    change(items.children_mut().next().unwrap(), &mut shared);
    draw::page(&shared, page, Scope::default())
}

/// The triangles and boxes of a color.
fn of(scene: &Scene, paint: Color) -> Vec<&scene::Shape> {
    let all = scene.layers.iter().flat_map(|l| &l.shapes);
    all.filter(|s| s.color == paint).collect()
}

/// How large the triangles of a color are together, in squares of 1/96 inch on the board.
fn area(scene: &Scene, paint: Color) -> f64 {
    let size = |shape: &&scene::Shape| {
        let [a, b, c] = shape.as_triangle()?.map(|p| p.map(f64::from));
        Some(((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0)
    };
    // The view is twice as large as the board.
    of(scene, paint).iter().filter_map(size).sum::<f64>() / (2.0 * MIL).powi(2)
}

fn board_size(facts: &Facts) -> f64 {
    let ring = &facts.outline;
    crate::board::pour::area_of(ring).abs()
}

fn more(item: &mut Element<'static>, name: &str, value: &str) {
    assert!(set(
        item,
        &format!("ViewComponentDisplaySettingsData/{name}"),
        value
    ));
}

fn more_color(item: &mut Element<'static>, name: &str, paint: Color) {
    let path = format!("ViewComponentDisplaySettingsData/{name}");
    assert!(set_color(item, &path, paint));
}

#[test]
fn paste_and_silkscreen_are_drawn_as_altium_did() {
    let scene = look(None, |_, _| {});
    // The paste of 64 pads is grey.
    assert_eq!(of(&scene, [128, 128, 128, 255]).len(), 64 * 2);
    // Every thing on the silkscreen, in a color that nothing else has.
    let count = |mode: &str| {
        let scene = look(None, |item, _| {
            assert!(set_color(item, "SilkScreenColor", INK));
            assert!(set(item, "SilkScreenDisplayMode", mode));
        });
        of(&scene, INK).len()
    };
    let (all, free) = (count("WithComponents"), count("WithoutComponents"));
    assert!(free > 100 && all > free + 100, "{all} {free}");
    assert_eq!(count("None"), 0);
}

#[test]
fn silkscreen_of_parts_is_told_apart_on_our_own_boards() {
    let editor = open(DRAWINGS[0]);
    let known = Facts::read(|name| element(editor.package(), name));
    let ours = now();
    for id in [33, 34] {
        let count = |facts: &Facts, kind: &str, in_part: bool| {
            let art = facts.art.iter().find(|a| a.id == id).unwrap();
            let things = art.things.iter().filter(|t| !t.copper.is_empty());
            things
                .filter(|t| t.kind == kind && t.in_component == in_part)
                .count()
        };
        for kind in ["Arc", "Track"] {
            for in_part in [true, false] {
                let counts = [&known, &ours].map(|f| count(f, kind, in_part));
                assert_eq!(counts[0], counts[1], "{id} {kind} {in_part}");
            }
        }
        let free = count(&ours, "Text", false);
        assert!(free > 0, "{id}");
    }
    let art = ours.art.iter().find(|a| a.id == 33).unwrap();
    assert!(
        art.things
            .iter()
            .any(|t| t.kind == "Text" && t.in_component)
    );
}

#[test]
fn copper_brings_its_pads_and_is_see_through() {
    let facts = now();
    let board = board_size(&facts);
    let scene = look(Some(facts.clone()), |item, _| {
        more(item, "ShowTopology", "true");
        more_color(item, "TopologyColor", COPPER);
        more_color(item, "SmdPadsColor", SMALL);
        more_color(item, "ThroughHolePadsColor", LARGE);
    });
    // Two things that overlap are one area, or the color would be stronger there.
    let layer = facts.art.iter().find(|a| a.id == 1).unwrap();
    let shapes: Vec<_> = layer.things.iter().flat_map(|t| &t.copper).collect();
    assert!(shapes.len() > 50, "{}", shapes.len());
    let rings: Vec<_> = shapes
        .into_iter()
        .flat_map(super::assembly::solid)
        .collect();
    let size = crate::board::pour::area_of;
    let once: f64 = crate::board::pour::merged(&rings)
        .iter()
        .flatten()
        .map(|r| size(r))
        .sum();
    let more_than_once: f64 = rings.iter().map(|r| size(r)).sum();
    assert!(
        more_than_once > 1.01 * once && once < board,
        "{more_than_once} {once}"
    );
    let found = of(&scene, COPPER);
    assert!(found.iter().all(|s| s.as_triangle().is_some()));
    let copper = area(&scene, COPPER);
    assert!((copper - once).abs() < 0.001 * once, "{copper} {once}");
    assert!(of(&scene, SMALL).len() > 60);
    assert!(of(&scene, LARGE).len() > 20);
    // Pads alone, and only those that were asked for.
    let scene = look(Some(facts), |item, _| {
        more(item, "ShowSmdPads", "true");
        more_color(item, "SmdPadsColor", SMALL);
        more_color(item, "ThroughHolePadsColor", LARGE);
        more_color(item, "TopologyColor", COPPER);
    });
    assert!(of(&scene, SMALL).len() > 60);
    assert!(of(&scene, LARGE).is_empty() && of(&scene, COPPER).is_empty());
}

#[test]
fn mask_covers_the_board_except_its_openings() {
    let facts = now();
    let board = board_size(&facts);
    let scene = look(Some(facts.clone()), |item, _| {
        more(item, "ShowMaska", "true");
        more_color(item, "MaskaColor", MASK);
    });
    let covered = area(&scene, MASK);
    assert!(
        covered > 0.5 * board && covered < 0.97 * board,
        "{covered} {board}"
    );
    // A pad of the large chip is open.
    let triangles: Vec<_> = of(&scene, MASK)
        .iter()
        .filter_map(|s| s.as_triangle())
        .collect();
    let editor = open(DRAWINGS[0]);
    let pages = needed(editor.package(), PAGES).unwrap();
    let page = pages.children().next().unwrap();
    let shared = shared(editor.package(), Some(facts.clone()));
    let drawer = draw::Drawer::new(&shared, page, Scope::default());
    let item = drawer
        .items
        .iter()
        .find(|i| draw::kind_of(i) == "BoardAssemblyViewData");
    let view = drawer.view_place(item.unwrap()).unwrap();
    let is_covered = |at: [f64; 2]| {
        let [x, y] = view.place.apply(at).map(|v| v * MIL);
        triangles.iter().any(|t| {
            let side = |a: [f32; 2], b: [f32; 2]| {
                let [ax, ay, bx, by] = [a[0], a[1], b[0], b[1]].map(f64::from);
                (bx - ax) * (y - ay) - (by - ay) * (x - ax)
            };
            let sides = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
            sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
        })
    };
    let mut tried = 0;
    for kind in &facts.kinds {
        for part in kind.parts.iter().filter(|p| !p.is_bottom) {
            for pad in &kind.pads {
                let at = super::placing(part).apply(pad.at);
                assert!(!is_covered(at), "{} {}", part.designator, pad.name);
                tried += 1;
            }
        }
    }
    assert!(tried > 60, "{tried}");
    let [l, b, _, _] = facts.area;
    assert!(is_covered([l + 1.0, b + 1.0]));
}

#[test]
fn chosen_layers_are_over_the_silkscreen_and_the_first_is_in_front() {
    let scene = look(Some(now()), |item, _| {
        assert!(set_color(item, "SilkScreenColor", INK));
        let layers = item.at_mut("ShowedLayers").unwrap();
        layers.remove(|_| true);
        // Any two layers with something on them do.
        for (id, paint) in [(33, SMALL), (57, LARGE)] {
            layers.push(super::new::shown_layer(id, paint));
        }
    });
    let all: Vec<_> = scene.layers.iter().flat_map(|l| &l.shapes).collect();
    let places = |paint: Color| {
        let found: Vec<_> = (0..all.len()).filter(|i| all[*i].color == paint).collect();
        [
            *found.first().expect("something in this color"),
            *found.last().unwrap(),
        ]
    };
    let [ink, back, front] = [INK, LARGE, SMALL].map(places);
    assert!(
        ink[1] < back[0] && back[1] < front[0],
        "{ink:?} {back:?} {front:?}"
    );
}

#[test]
fn parts_that_are_not_fitted_look_as_the_document_says() {
    const PATTERN: Color = [240, 0, 0, 255];
    const CROSS: Color = [255, 0, 0, 255];
    let look = |mode: &'static str| {
        look(None, move |_, shared| {
            assert!(set(
                &mut shared.options,
                "NonFittedComponentDisplayMode",
                mode
            ));
        })
    };
    let count = |mode| [PATTERN, CROSS].map(|c| of(&look(mode), c).len());
    assert!(count("MeshBox")[0] > 100);
    // Six parts aren't fitted.
    assert_eq!(count("Cross"), [0, 12]);
    assert_eq!(count("Hide"), [0, 0]);
}

#[test]
fn a_part_can_have_its_own_color() {
    let scene = look(None, |item, _| {
        let all = item.at_mut("ElementItems").unwrap().children_mut();
        let part = all
            .into_iter()
            .find(|e| e.at("Designator").is_some_and(|d| d.text() == "U2"));
        assert!(set_color(part.unwrap(), "Color", SMALL));
    });
    let found = of(&scene, SMALL).len();
    assert!((4..200).contains(&found), "{found}");
}

#[test]
fn views_that_cannot_be_drawn_say_so() {
    let scene = look(None, |item, _| {
        let words = item
            .to_string()
            .replace("BoardAssemblyViewData", "BoardSectionViewData");
        *item = Element::parse(&words).unwrap().into_owned();
    });
    let words: Vec<_> = scene.words.iter().map(|w| w.text.as_str()).collect();
    assert!(words.contains(&"Board Section View"), "{words:?}");
    assert!(words.contains(&"not supported yet"), "{words:?}");
    assert!(
        words
            .iter()
            .any(|w| w.contains("View") && w.contains("Top"))
    );
}

/// The settings of a view with parts are in a list of their own.
fn setting(editor: &Editor, object: u32, name: &str) -> String {
    let pages = needed(editor.package(), PAGES).unwrap();
    let items = pages.children().next().unwrap().at("Items").unwrap();
    let item = items.children().nth(object as usize).unwrap();
    super::values::text(item, name)
}

#[test]
fn what_a_view_shows_can_be_chosen() {
    let start = crate::DrawingStart::Assembly;
    let mut editor =
        Editor::create_drawing(std::path::Path::new("New.PCBDwf"), start, now()).unwrap();
    let pages = editor.pages();
    let object = pages[0]
        .objects
        .iter()
        .position(|o| o.kind == "Board Assembly View");
    let object = object.unwrap() as u32;
    // A new view has every setting that Altium's own has.
    let names = |item: &Element| -> Vec<String> {
        let more = item.at("ViewComponentDisplaySettingsData").unwrap();
        more.children().map(|c| c.local().to_owned()).collect()
    };
    let item = |editor: &Editor, wanted: Option<u32>| {
        let pages = needed(editor.package(), PAGES).unwrap();
        let items = pages.children().next().unwrap().at("Items").unwrap();
        let mut all = items.children().enumerate();
        let found = all.find(|(i, e)| {
            wanted.map_or(draw::kind_of(e) == "BoardAssemblyViewData", |w| {
                *i == w as usize
            })
        });
        found.unwrap().1.clone()
    };
    assert_eq!(
        names(&item(&editor, Some(object))),
        names(&item(&open(DRAWINGS[0]), None))
    );

    let apply = |editor: &mut Editor, key: &str, value: FieldValue| {
        let keys: Vec<String> = editor.pages()[0]
            .properties(object)
            .iter()
            .flat_map(|s| &s.rows)
            .filter_map(|r| r.field.as_ref().map(|f| f.key.clone()))
            .collect();
        assert!(keys.iter().any(|k| k == key), "{key} isn't in {keys:?}");
        let edit = Edit::Set {
            objects: vec![object],
            record: None,
            key: key.to_owned(),
            value,
        };
        editor.apply(0, &edit, &Clipboard::default()).unwrap();
    };
    let settings = "ViewComponentDisplaySettingsData";
    apply(&mut editor, "more:ShowTopology", FieldValue::Flag(true));
    for name in ["ShowTopology", "ShowSmdPads", "ShowThroughHolePads"] {
        assert_eq!(
            setting(&editor, object, &format!("{settings}/{name}")),
            "true"
        );
    }
    let key = format!("color:{settings}/TopologyColor");
    apply(&mut editor, &key, FieldValue::Color([200, 30, 40]));
    let scene = &editor.pages()[0].scene;
    assert!(!of(scene, [200, 30, 40, 255]).is_empty());
    // A mechanical layer, and then its color.
    apply(&mut editor, "shown:57", FieldValue::Flag(true));
    apply(&mut editor, "shade:57", FieldValue::Color([1, 200, 3]));
    assert!(!of(&editor.pages()[0].scene, [1, 200, 3, 255]).is_empty());
    for _ in 0..4 {
        editor.undo().unwrap();
    }
    assert!(editor.next_steps().0.is_none());
}

#[test]
fn a_new_color_stays_as_see_through_as_the_old() {
    let path = "ViewComponentDisplaySettingsData/PastaColor";
    let mut editor = open(DRAWINGS[0]);
    let page = editor.pages()[0].clone();
    let view = page
        .objects
        .iter()
        .position(|o| o.kind == "Board Assembly View");
    let object = view.unwrap() as u32;
    let pages = needed(editor.package(), PAGES).unwrap().to_string();
    let old = pages.find("PastaColor").unwrap();
    let alpha = old + pages[old..].find("A>255<").unwrap() + 2;
    let changed = format!("{}128{}", &pages[..alpha], &pages[alpha + 3..]);
    let mut package = editor.package().clone();
    package.put("/Pages", Some(changed.into_bytes()));
    let data = package.save().unwrap();
    editor = Editor::open(std::path::Path::new("a.PCBDwf"), data)
        .unwrap()
        .unwrap();
    let edit = Edit::Set {
        objects: vec![object],
        record: None,
        key: format!("color:{path}"),
        value: FieldValue::Color([9, 8, 7]),
    };
    editor.apply(0, &edit, &Clipboard::default()).unwrap();
    assert_eq!(setting(&editor, object, &format!("{path}/A")), "128");
    assert_eq!(setting(&editor, object, &format!("{path}/R")), "9");
}

/// Both ends of long level lines, in units of the paper, from the lower left corner of the sheet.
fn level_lines(name: &str) -> Vec<[f64; 3]> {
    let editor = open(name);
    let page = editor.pages()[0].clone();
    let all = page.scene.layers.iter().flat_map(|l| &l.shapes);
    let lines = all.filter_map(|s| s.as_line());
    let lines = lines.map(|(a, b, _)| [a, b].map(|p| p.map(|v| f64::from(v) / MIL)));
    lines
        .filter(|[a, b]| (a[1] - b[1]).abs() < 0.01 && (a[0] - b[0]).abs() > 30.0)
        .map(|[a, b]| [a[1], a[0].min(b[0]), a[0].max(b[0])])
        .collect()
}

fn has_line(lines: &[[f64; 3]], wanted: [f64; 3]) -> bool {
    let near = |l: &&[f64; 3]| (0..3).all(|i| (l[i] - wanted[i]).abs() < 0.15);
    lines.iter().any(|l| near(&l))
}

#[test]
fn tables_and_side_views_are_where_altium_put_them() {
    const HIGH: f64 = 816.0;
    let lines = level_lines(DRAWINGS[0]);
    // Heights in Altium's PDF file, from the top of the sheet: every line of the bill of materials.
    for y in [
        413.04, 425.80, 438.56, 451.32, 476.09, 500.85, 525.61, 550.37, 563.13, 575.89, 588.65,
        601.41, 614.17, 626.93, 639.69,
    ] {
        assert!(
            has_line(&lines, [HIGH - y, 57.58, 997.55]),
            "{y}: {lines:?}"
        );
    }
    // Both edges of the board from the right, which lies flat on the sheet, and from the front.
    for (y, from, to) in [
        (334.69, 691.39, 854.59),
        (346.94, 691.39, 854.59),
        (334.84, 57.61, 508.81),
        (347.09, 57.61, 508.81),
    ] {
        assert!(has_line(&lines, [HIGH - y, from, to]), "{y} {from}");
    }
}

#[test]
fn dimensions_are_where_altium_put_them() {
    // The ends of the two parts of each line next to its text, in Altium's PDF files, from the top of the sheet. How wide
    // a text is depends on its font, which isn't on every computer. An upright line with level text doesn't.
    let level = [
        (DRAWINGS[0], 372.87, [236.57, 320.48]),
        (DRAWINGS[1], 461.35, [323.0, 406.9]),
    ];
    for (name, y, gap) in level {
        let lines = level_lines(name);
        let on: Vec<_> = lines
            .iter()
            .filter(|l| (l[0] - (816.0 - y)).abs() < 0.15)
            .collect();
        let near = |a: f64, b: f64| (a - b).abs() < 6.0;
        assert!(on.iter().any(|l| near(l[2], gap[0])), "{name} {on:?}");
        assert!(on.iter().any(|l| near(l[1], gap[1])), "{name} {on:?}");
    }
    let page = open(DRAWINGS[0]).pages()[0].clone();
    let lines = page.scene.layers.iter().flat_map(|l| &l.shapes);
    let lines = lines
        .filter_map(|s| s.as_line())
        .map(|(a, b, _)| [a, b].map(|p| p.map(|v| f64::from(v) / MIL)));
    let upright: Vec<_> = lines
        .filter(|[a, b]| (a[0] - 873.72).abs() < 0.15 && (a[0] - b[0]).abs() < 0.01)
        .flatten()
        .map(|p| 816.0 - p[1])
        .collect();
    for y in [295.7, 334.8] {
        assert!(
            upright.iter().any(|v| (v - y).abs() < 0.2),
            "{y} {upright:?}"
        );
    }
    let words: Vec<_> = page.scene.words.iter().map(|w| w.text.as_str()).collect();
    for wanted in ["[2.350in±0.008]", "59.69mm±0.20", "11.43mm±0.20"] {
        assert!(words.contains(&wanted), "{wanted}");
    }
}

#[test]
fn notes_and_the_legend_are_where_altium_put_them() {
    let page = open(DRAWINGS[1]).pages()[0].clone();
    // The left end of the line that a text stands on, in Altium's PDF file, from the top of the sheet.
    for (wanted, x, y) in [
        ("1.", 724.31, 80.55),
        ("LATEST REVISION.", 743.68, 92.55),
        ("10.", 721.5, 436.66),
        ("12.", 721.5, 496.79),
        ("SECONDARY SIDE.", 743.68, 417.1),
        ("Material", 239.25, 78.68),
        ("PbSn", 239.25, 126.69),
        ("Total thickness: 1.660mm", 235.25, 237.47),
    ] {
        let words = page.scene.words.iter().filter(|w| w.text == wanted);
        let places: Vec<_> = words
            .map(|w| [f64::from(w.at[0]) / MIL, 816.0 - f64::from(w.at[1]) / MIL])
            .collect();
        let near = |p: &[f64; 2]| (p[0] - x).abs() < 0.5 && (p[1] - y).abs() < 1.5;
        assert!(places.iter().any(near), "{wanted}: {places:?}");
    }
    // There is a second one that doesn't fit into its box.
    let dates = page.scene.words.iter().filter(|w| w.text == "Date:");
    assert_eq!(dates.count(), 1);
    // The line below the legend.
    let lines = level_lines(DRAWINGS[1]);
    let under = |l: &&[f64; 3]| (l[0] - (816.0 - 225.59)).abs() < 0.5 && (l[1] - 235.3).abs() < 0.5;
    assert!(lines.iter().any(|l| under(&l)));
}

/// A board whose parts have 3D models.
fn with_models(sides: &[&str]) -> Facts {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let path = corpus.join("lorabug/PCBFireflyCaseV4.PcbDoc");
    let board = Editor::open(&path, std::fs::read(&path).unwrap());
    let sides: Vec<String> = sides.iter().map(|s| (*s).to_owned()).collect();
    let facts = board.unwrap().unwrap().drawing_facts(None, None, &sides);
    facts.unwrap()
}

#[test]
fn parts_look_like_their_models() {
    let facts = with_models(&[]);
    assert!(facts.projections.is_empty());
    let kind_of = |name: &str| {
        let has = |k: &&PartKind| k.parts.iter().any(|p| p.designator == name);
        facts.kinds.iter().find(has).unwrap()
    };
    // A header of 2 by 10 pins: one outline with all of them, and lines for its contacts.
    let header = kind_of("P3");
    assert_eq!(header.bodies.len(), 1);
    assert!(
        header.bodies[0].points.len() >= 84,
        "{}",
        header.bodies[0].points.len()
    );
    assert!(header.details.len() > 100);
    // From the side, it stands on the board, and is as wide as it is from above.
    let part = header.parts.iter().find(|p| p.designator == "P3").unwrap();
    let size = |contours: &[Contour]| {
        let all = contours.iter().flat_map(|c| c.points.iter().copied());
        around(all).unwrap()
    };
    let (flat, place) = (size(&header.bodies), placing(part));
    let flat = place.bounds(flat);
    for (side, axis) in [(0, 0), (1, 1), (2, 0), (3, 1)] {
        let [l, b, r, t] = size(&part.sides[side].contours);
        let wide = flat[axis + 2] - flat[axis];
        assert!((r - l - wide).abs() < 0.1, "{side}: {} and {wide}", r - l);
        assert!((l + part.at[axis] - flat[axis]).abs() < 0.1, "{side}");
        assert!(b > -1.0 && t > 5.0, "{side}: {b} to {t}");
        assert!(!part.sides[side].details.is_empty());
    }
}

#[test]
fn isometric_views_are_calculated_from_the_board() {
    let facts = with_models(&["ISOTop", "ISOBack", "Nowhere"]);
    let sides: Vec<_> = facts.projections.iter().map(|p| p.side.as_str()).collect();
    assert_eq!(sides, ["ISOTop", "ISOBack"]);
    let mut drawing = Editor::create_drawing(
        Path::new("New.PCBDwf"),
        crate::DrawingStart::Assembly,
        with_models(&[]),
    )
    .unwrap();
    let nothing = Clipboard::default();
    let item = crate::NewItem {
        kind: crate::ItemKind::IsometricView,
        points: vec![[500.0, 500.0]],
        motions: Vec::new(),
        fields: Vec::new(),
    };
    drawing.apply(0, &Edit::Place { item }, &nothing).unwrap();
    let object = drawing.pages()[0].objects.len() as u32 - 1;
    let set = Edit::Set {
        objects: vec![object],
        record: None,
        key: "isometric:ViewSide".to_owned(),
        value: FieldValue::Choice(3),
    };
    drawing.apply(0, &set, &nothing).unwrap();
    assert_eq!(drawing.sides_drawn(), ["ISOBack"]);
    let count = |editor: &Editor| {
        let pages = editor.pages();
        let shapes = pages[0].scene.layers.iter().flat_map(|l| &l.shapes);
        shapes.filter(|s| s.object == object).count()
    };
    let is_empty = |editor: &Editor| {
        let pages = editor.pages();
        let mut words = pages[0].scene.words.iter();
        words.any(|w| w.text.contains("Import Changes"))
    };
    assert!(is_empty(&drawing));
    let lines = facts.projections[1].lines.len();
    let clipboard = Clipboard::default().with_facts(facts.clone());
    // Twice, because the second time replaces what is there.
    for _ in 0..2 {
        drawing.apply(0, &Edit::ImportBoard, &clipboard).unwrap();
        assert!(!is_empty(&drawing));
        assert!(count(&drawing) >= lines, "{} {lines}", count(&drawing));
        let read = Facts::read(|name| element(drawing.package(), name));
        assert_eq!(read.projections.len(), 2);
        for (read, made) in read.projections.iter().zip(&facts.projections) {
            assert_eq!(
                (&read.side, read.lines.len()),
                (&made.side, made.lines.len())
            );
        }
    }
}
