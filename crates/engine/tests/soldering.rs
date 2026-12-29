//! Checks the page for soldering by hand against the list of positions, which is made for machines.

mod common;

use std::collections::BTreeMap;

use engine::{Clipboard, Document, Edit, Editor, Fitting, OutputKind, Variant, Variation, inspect};

/// What is between two marks, each time.
fn between<'a>(text: &'a str, from: &'a str, to: &'a str) -> impl Iterator<Item = &'a str> {
    let pieces = text.split(from).skip(1);
    pieces.map(move |p| p.split(to).next().unwrap())
}

/// Rows of the page: how many parts it says there are, and everything that it names.
fn rows(page: &str) -> Vec<(usize, String)> {
    let rows = between(page, "<tr data-g=", "</tr>");
    let row = |r: &str| {
        let count = between(r, "data-n=\"", "\"").next().unwrap();
        let names = between(r, "</b> ", "<small>").next().unwrap();
        (count.parse().unwrap(), names.to_owned())
    };
    rows.map(row).collect()
}

fn page_of(document: &Document, variant: Option<&Variant>) -> Option<String> {
    let output = document.pages[0].output_of(OutputKind::Soldering, variant);
    let file = output.files.into_iter().next()?;
    assert_eq!(file.ending, "_Soldering.html");
    Some(file.contents)
}

#[test]
fn every_part_is_there_once() {
    let (mut boards, mut parts) = (0, 0);
    for path in common::libraries("PcbDoc") {
        let document = Document::open(&path).unwrap();
        let Some(page) = page_of(&document, None) else {
            continue;
        };
        let name = path.display();
        boards += 1;
        let rows = rows(&page);
        let mut named: Vec<_> = rows.iter().flat_map(|(_, n)| n.split(", ")).collect();
        assert_eq!(
            rows.iter().map(|(n, _)| n).sum::<usize>(),
            named.len(),
            "{name}"
        );
        parts += named.len();
        named.sort_unstable();

        // Every part of the machine's list has a place on the board, unless it has no pads or isn't one to buy.
        let table = document.pages[0].output(OutputKind::Positions);
        let mut wanted: BTreeMap<&str, usize> = BTreeMap::new();
        for line in table.files[0].contents.lines().skip(1) {
            let designator = line.trim_start_matches('"').split('"').next().unwrap();
            *wanted.entry(designator).or_default() += 1;
        }
        let labels: Vec<_> = between(&page, "<text ", "</text>")
            .map(|t| t.split_once('>').unwrap().1)
            .collect();
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, named, "{name}: list and drawing");
        for designator in &named {
            let is_plain = !designator.contains('&');
            assert!(
                !is_plain || wanted.contains_key(designator),
                "{name}: {designator}"
            );
        }

        // Nothing is asked from a network, and nothing personal is said.
        assert!(!page.contains("http"), "{name}");
        let found = inspect(page.as_bytes()).findings;
        assert!(found.is_empty(), "{name}: {found:?}");
    }
    println!("{parts} parts on {boards} boards");
    assert!(boards > 20 && parts > 3000);
}

/// Parts are drawn where they are: the frame of each has its middle where the machine puts it.
#[test]
fn parts_are_in_their_places() {
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let document = Document::open(path).unwrap();
    let page = page_of(&document, None).unwrap();
    let datum = document.pages[0].datum;
    let table = document.pages[0].output(OutputKind::Positions);
    let mut count = 0;
    for line in table.files[0].contents.lines().skip(1) {
        let fields: Vec<_> = line.trim_matches('"').split("\",\"").collect();
        let label = format!(">{}</text>", fields[0]);
        let Some((before, _)) = page.split_once(&label) else {
            continue;
        };
        let group = before.rsplit("<rect ").next().unwrap();
        let value =
            |key: &str| -> f64 { between(group, key, "\"").next().unwrap().parse().unwrap() };
        let (x, y) = (value("x=\""), value(" y=\""));
        let (wide, high) = (value("width=\""), value("height=\""));
        let at = [4, 5].map(|i| fields[i].parse::<f64>().unwrap() / 0.0254);
        let place = [at[0] + datum[0], -(at[1] + datum[1])];
        let is_inside = place[0] > x && place[0] < x + wide && place[1] > y && place[1] < y + high;
        assert!(
            is_inside,
            "{}: {place:?} isn't in {x} {y} {wide} {high}",
            fields[0]
        );
        count += 1;
    }
    assert!(count > 40, "{count}");
}

#[test]
fn variants_and_strange_names() {
    let paths = common::libraries("PcbDoc");
    let path = paths
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let mut editor = Editor::open(path, std::fs::read(path).unwrap())
        .unwrap()
        .unwrap();
    let all = |page: &str| rows(page).iter().map(|(n, _)| n).sum::<usize>();
    let before = page_of(&editor.document(), None).unwrap();

    let variant = Variant {
        variations: vec![Variation {
            designator: "R1".to_owned(),
            id: String::new(),
            fitting: Fitting::NotFitted,
            rest: String::new(),
        }],
        ..Variant::default()
    };
    let without = page_of(&editor.document(), Some(&variant)).unwrap();
    assert_eq!(all(&without) + 1, all(&before));
    assert!(before.contains(">R1</text>") && !without.contains(">R1</text>"));

    // A file can't put its own commands into the page.
    let document = editor.document();
    let objects = &document.pages[0].objects;
    let part = objects
        .iter()
        .position(|o| o.kind == "Designator" && o.name == "R1")
        .unwrap();
    let field = document.pages[0]
        .properties(part as u32)
        .into_iter()
        .flat_map(|s| s.rows)
        .find(|r| r.name == "Text")
        .and_then(|r| r.field)
        .unwrap();
    let edit = Edit::Set {
        objects: vec![part as u32],
        record: field.record,
        key: field.key,
        value: engine::Value::Text("<script>{{rows}}\"'&".to_owned()),
    };
    editor.apply(0, &edit, &Clipboard::default()).unwrap();
    let page = page_of(&editor.document(), None).unwrap();
    assert_eq!(all(&page), all(&before));
    assert_eq!(page.matches("<script>").count(), 1);
    assert_eq!(
        page.matches("&lt;script&gt;{{rows}}&quot;&#39;&amp;")
            .count(),
        2
    );
}
