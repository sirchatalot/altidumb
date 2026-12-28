//! Changes the layer stack of real boards, and compares with boards that Altium made.

mod common;

use std::collections::BTreeMap;
use std::io::Read;

use altium_io::Package;
use base64::Engine;
use common::streams;
use engine::{Clipboard, Edit, Editor, LayerKind, StackLayer};

const BOARD: &str = "/Board6/Data";

fn sample(name: &str) -> std::path::PathBuf {
    let paths = common::libraries("PcbDoc");
    paths.into_iter().find(|p| p.ends_with(name)).unwrap()
}

/// All fields of a board, by name.
fn fields(bytes: Vec<u8>) -> BTreeMap<String, String> {
    let package = Package::open(bytes).unwrap();
    let record = &package.records(BOARD).unwrap().items[0];
    let params = record.params().unwrap();
    // Each board has an id of its own for its part of the stack, which is in names of fields.
    let part = params.get("LAYERSUBSTACK_V8_0ID").unwrap();
    let get = |key: String| (key.replace(&part, "PART"), params.get(&key).unwrap());
    params.keys().map(get).collect()
}

fn set(editor: &mut Editor, layers: Vec<StackLayer>) -> engine::Result<()> {
    let edit = Edit::LayerStack { layers };
    editor.apply(0, &edit, &Clipboard::default()).map(|_| ())
}

#[test]
fn the_same_stack_changes_nothing() {
    let mut count = 0;
    for path in common::libraries("PcbDoc") {
        let (bytes, mut editor) = common::open(&path);
        let stack = editor.stack().unwrap();
        let copper = stack.iter().filter(|l| l.kind == LayerKind::Signal).count();
        assert!(copper >= 2, "{}", path.display());
        set(&mut editor, stack).unwrap();
        let (before, after) = (streams(bytes.clone()), streams(editor.to_bytes().unwrap()));
        let found = differences(&fields(editor.to_bytes().unwrap()), &fields(bytes));
        assert!(before == after, "{}: {found:#?}", path.display());
        count += 1;
    }
    assert!(count > 15);
}

/// Fields that can't be the same, or that Altium changed for other reasons.
fn is_other(key: &str) -> bool {
    let is_guid = key.ends_with("ID") && !key.ends_with("LAYERID");
    let others = [
        "TIME",
        "DATE",
        "COPPERINVALIDATE",
        "V9_STACKCUSTOMDATA",
        // The board with six layers was set to other units and grids.
        "DISPLAYUNIT",
        "GR0_DISPLAYUNIT",
        "ELECTRICALGRIDENABLED",
        "LAYERPAIR0SUBSTACK_0",
    ];
    is_guid || others.contains(&key) || key.ends_with("COPPERORIENTATION")
}

fn differences(own: &BTreeMap<String, String>, theirs: &BTreeMap<String, String>) -> Vec<String> {
    let keys = own
        .keys()
        .chain(theirs.keys().filter(|k| !own.contains_key(*k)));
    let keys = keys.filter(|k| !is_other(k) && own.get(*k) != theirs.get(*k));
    keys.map(|k| format!("{k}: {:?}, not {:?}", own.get(k), theirs.get(k)))
        .collect()
}

/// The stack of one board, for another that has only some of its layers.
fn adapted(theirs: &[StackLayer], own: &[StackLayer]) -> Vec<StackLayer> {
    let has = |id| own.iter().any(|l| l.id == id);
    let new = theirs.iter().cloned().map(|l| StackLayer {
        id: l.id.filter(|_| has(l.id)),
        ..l
    });
    new.collect()
}

#[test]
fn layers_are_added_and_removed_as_altium_does() {
    let blanks = ["Blank2L.PcbDoc", "Blank4L.PcbDoc", "Blank6L.PcbDoc"].map(sample);
    let mut count = 0;
    for (from, to) in [(0, 1), (0, 2), (1, 2), (2, 1), (1, 0), (2, 0)] {
        let (bytes, mut editor) = common::open(&blanks[from]);
        let (target, other) = common::open(&blanks[to]);
        let theirs = other.stack().unwrap();
        let wanted = adapted(&theirs, &editor.stack().unwrap());
        set(&mut editor, wanted).unwrap();
        // The same names and sizes, and the same numbers as far as they were free.
        let mut own = editor.stack().unwrap();
        assert_eq!(own.len(), theirs.len());
        for (own, theirs) in own.iter_mut().zip(&theirs) {
            if own.kind != LayerKind::Signal {
                own.id = theirs.id;
            }
            if theirs.loss.is_none() {
                own.loss = None; // Something is known about it that they don't have.
            }
            assert_eq!(own, theirs, "{from} to {to}");
        }
        let after = editor.to_bytes().unwrap();
        let lines = |bytes: &[u8]| bytes.iter().filter(|b| **b == b'\r').count();
        let board = |bytes: &[u8]| streams(bytes.to_vec())[BOARD].clone();
        assert_eq!(lines(&board(&after)), lines(&board(&bytes)));
        let mut found = differences(&fields(after), &fields(target));
        if from > to {
            // What layers were called before they were removed isn't forgotten.
            let left = own.iter().filter(|l| l.kind == LayerKind::Signal).count();
            let is_unused = |text: &String| {
                let number = |start: &str, first: usize| {
                    let rest = text.strip_prefix(start)?;
                    let digits = rest.split(|c: char| !c.is_ascii_digit()).next()?;
                    digits
                        .parse::<usize>()
                        .ok()
                        .map(|n| (first..first + 30).contains(&n) && n >= first + left - 2)
                };
                let dielectric = text
                    .strip_prefix("V9_CACHE_LAYER1")
                    .is_some_and(|t| t.starts_with('0'));
                dielectric
                    || number("V9_CACHE_LAYER", 21).or_else(|| number("LAYER", 2)) == Some(true)
            };
            assert!(found.len() > 5);
            found.retain(|f| !is_unused(f));
        }
        assert!(found.is_empty(), "{from} to {to}: {found:#?}");
        count += 1;
        editor.undo().unwrap();
        assert!(streams(editor.to_bytes().unwrap()) == streams(bytes));
    }
    assert_eq!(count, 6);
}

/// The XML of newer files, which is packed.
fn details(editor: &Editor) -> String {
    let all = fields(editor.to_bytes().unwrap());
    let packed = base64::engine::general_purpose::STANDARD.decode(&all["V9_STACKCUSTOMDATA"]);
    let mut text = String::new();
    let packed = packed.unwrap();
    let mut reader = flate2::read::ZlibDecoder::new(&packed[..]);
    reader.read_to_string(&mut text).unwrap();
    text
}

/// The names of layers in the XML, in order.
fn named(text: &str) -> Vec<String> {
    let layers = text.split("<Layer ").skip(1);
    let names = layers.map(|l| {
        l.split(" Name=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
    });
    names.map(ToOwned::to_owned).collect()
}

fn new_layer(kind: LayerKind, name: &str, thickness: f64) -> StackLayer {
    let is_copper = kind.is_copper();
    StackLayer {
        id: None,
        kind,
        name: name.to_owned(),
        thickness: Some(thickness),
        material: (!is_copper).then(|| "PP-006".to_owned()),
        constant: (!is_copper).then_some(4.1),
        loss: None,
        net: None,
        pullback: (kind == LayerKind::Plane).then_some(20.0),
    }
}

#[test]
fn details_of_newer_files_follow() {
    let (_, mut editor) = common::open(&sample("Blank4L.PcbDoc"));
    let before = details(&editor);
    let mut stack = editor.stack().unwrap();
    let at = stack.iter().position(|l| l.name == "Layer 1").unwrap();
    stack[at].name = "Power & \"more\"".to_owned();
    stack[at].thickness = Some(0.7);
    stack.insert(at + 1, new_layer(LayerKind::Prepreg, "Extra", 5.0));
    stack.insert(at + 2, new_layer(LayerKind::Signal, "Signal", 1.2));
    set(&mut editor, stack.clone()).unwrap();
    let after = details(&editor);
    let wanted = stack.iter().filter(|l| l.kind != LayerKind::Paste);
    let wanted: Vec<_> = wanted
        .map(|l| l.name.replace('&', "&amp;").replace('"', "&quot;"))
        .collect();
    assert_eq!(named(&after), wanted);
    assert!(before.contains("Thru 1:4") && after.contains("Thru 1:5"));
    let own = after
        .split("<Layer ")
        .find(|l| l.contains("Power &amp;"))
        .unwrap();
    assert!(
        own.contains(">0.7mil</Property>") && own.contains("Copper Foil"),
        "{own}"
    );
    let weight = |text: &str| text.contains("Name=\"Weight\"");
    assert!(weight(own) && own.contains(">0.5oz<"), "{own}");
    // All that isn't about layers is the same.
    let rest = |t: &str| t.split("<Layers>").next().unwrap().to_owned();
    assert_eq!(rest(&before), rest(&after));
    let end = |t: &str| t.split("</Layers>").nth(1).unwrap().replace("1:5", "1:4");
    assert_eq!(end(&before), end(&after));

    // Both lists say the same as the XML, with the same ids.
    let all = fields(editor.to_bytes().unwrap());
    for n in 0..stack.len() {
        let ids =
            ["LAYER_V8_#ID", "V9_STACK_LAYER#_ID"].map(|k| &all[&k.replace('#', &n.to_string())]);
        assert_eq!(ids[0], ids[1]);
        let id = ids[0].trim_matches(['{', '}']).to_lowercase();
        assert_eq!(
            after.contains(&id),
            stack[n].kind != LayerKind::Paste,
            "{id}"
        );
    }
}

#[test]
fn what_cant_be_done_is_refused() {
    let refused = |name: &str, change: &dyn Fn(&mut Vec<StackLayer>), why: &str| {
        let (bytes, mut editor) = common::open(&sample(name));
        let mut stack = editor.stack().unwrap();
        change(&mut stack);
        let problem = set(&mut editor, stack).unwrap_err().to_string();
        assert!(problem.contains(why), "{problem}");
        assert!(streams(editor.to_bytes().unwrap()) == streams(bytes));
    };
    let without = |name: &'static str| {
        move |stack: &mut Vec<StackLayer>| {
            // With the dielectric below it.
            let at = stack.iter().position(|l| l.name == name).unwrap();
            stack.drain(at..at + 2);
        }
    };
    refused("Blank4L.PcbDoc", &without("Top Layer"), "top and bottom");
    refused(
        "Blank4L.PcbDoc",
        &|s| s.retain(|l| l.name != "Dielectric 1"),
        "between them",
    );
    refused(
        "Blank4L.PcbDoc",
        &|s| s.retain(|l| l.name != "Top Overlay"),
        "masks",
    );
    refused(
        "Blank4L.PcbDoc",
        &|s| s[4].thickness = Some(-1.0),
        "negative",
    );
    refused("Blank4L.PcbDoc", &|s| s[4].name.clear(), "name");
    refused(
        "MAX5719 Breakout.PcbDoc",
        &without("2 GND"),
        "on the layer 2 GND",
    );
    let plane = new_layer(LayerKind::Plane, "Plane", 1.4);
    let add = |stack: &mut Vec<StackLayer>| {
        stack.insert(5, new_layer(LayerKind::Core, "Core", 5.0));
        stack.insert(5, plane.clone());
    };
    // Newer files say it in XML as well. The kind of a plane is what others found out about it.
    let (_, mut editor) = common::open(&sample("Blank4L.PcbDoc"));
    let mut stack = editor.stack().unwrap();
    add(&mut stack);
    set(&mut editor, stack.clone()).unwrap();
    let text = details(&editor);
    let at = text
        .find("TypeId=\"f59fab94-c5ed-467d-94cd-f60a323c5d5b\"")
        .unwrap();
    let layer = &text[at..at + text[at..].find("</Layer>").unwrap()];
    assert!(
        layer.contains("Name=\"Plane\"") && layer.contains(">20mil</Property>"),
        "{layer}"
    );
    // How far it ends from the edge is in both places, and can be changed.
    let mut stack = editor.stack().unwrap();
    let own = stack
        .iter_mut()
        .find(|l| l.kind == LayerKind::Plane)
        .unwrap();
    assert_eq!(own.pullback, Some(20.0));
    own.pullback = Some(35.0);
    set(&mut editor, stack.clone()).unwrap();
    assert!(details(&editor).contains(">35mil</Property>"));
    assert_eq!(editor.stack().unwrap(), stack);
    // After the dielectric below the top layer.
    let (_, mut editor) = common::open(&sample("Blank2L.PcbDoc"));
    let mut stack = editor.stack().unwrap();
    add(&mut stack);
    set(&mut editor, stack).unwrap();
    let all = fields(editor.to_bytes().unwrap());
    assert_eq!(all["LAYER1NEXT"], "39");
    assert_eq!(all["LAYER39NEXT"], "32");
    assert_eq!(all["LAYER39NAME"], "Plane");
    assert_eq!(all["LAYERSET3LAYERS"], "InternalPlane1");
    let stack = editor.stack().unwrap();
    assert!(
        stack
            .iter()
            .any(|l| l.kind == LayerKind::Plane && l.id == Some(0x0101_0001))
    );
    let layers = &editor.pages()[0].layers;
    assert!(layers.iter().any(|l| l.id == 39 && l.name == "Plane"));
}
