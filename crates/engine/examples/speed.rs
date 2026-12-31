//! Measures how long edits of a board take: `cargo run --release -p engine --example speed -- a.PcbDoc [times]`.
//! The file isn't changed. Each number is the middle one of several tries, in milliseconds.

use std::hint::black_box;
use std::time::Instant;

use engine::{Clipboard, Conflicts, Edit, Editor, ItemKind, NewItem, Request, Value};

fn middle(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut words = std::env::args().skip(1);
    let path = words.next().ok_or("Which board?")?;
    let times: usize = words.next().map_or(Ok(7), |n| n.parse())?;
    let bytes = std::fs::read(&path)?;
    let measure = |name: &str, work: &mut dyn FnMut()| {
        let one = |_| {
            let start = Instant::now();
            work();
            start.elapsed().as_secs_f64() * 1000.0
        };
        println!("{name:<32}{:>8.1}", middle((0..times).map(one).collect()));
    };
    let open = || Editor::open(path.as_ref(), bytes.clone());
    let start = Instant::now();
    let mut editor = open()?.ok_or("This isn't a board")?;
    let first = start.elapsed().as_secs_f64() * 1000.0;
    println!("{:<32}{first:>8.1}", "Open, with fonts");
    measure("Open again", &mut || {
        black_box(open().ok());
    });
    measure("Read the records", &mut || {
        black_box(altium::pcb::Document::from_bytes(bytes.clone()).ok());
    });

    let page = editor.pages()[0].clone();
    println!("{:<32}{:>8}", "Objects", page.objects.len());
    let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
    let bounds = shapes.map(|s| s.bounds()).reduce(scene::join);
    let [left, bottom, right, top] = bounds.unwrap_or_default().map(f64::from);
    let at = [(left + right) / 2.0, (bottom + top) / 2.0];
    for repour in [false, true] {
        let clipboard = Clipboard::default().repouring(repour);
        let (mut placed, mut deleted, mut routed) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..times {
            let item = NewItem {
                kind: ItemKind::Track,
                points: vec![at, [at[0] + 50.0, at[1]]],
                fields: vec![("Layer".to_owned(), Value::Choice(1))],
                motions: Vec::new(),
            };
            let start = Instant::now();
            let objects = editor.apply(0, &Edit::Place { item }, &clipboard)?.objects;
            placed.push(start.elapsed().as_secs_f64() * 1000.0);
            let page = editor.pages()[0].clone();
            let start = Instant::now();
            black_box(page.route(&Request {
                from: at,
                to: [at[0] + 20.0, at[1] + 20.0],
                layer: 1,
                net: None,
                width: 5.0,
                conflicts: Conflicts::Stop,
                slanted_first: false,
                corners: Default::default(),
                via: None,
                replaces: None,
                boundaries: false,
            }));
            routed.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = Instant::now();
            editor.apply(0, &Edit::Delete { objects }, &clipboard)?;
            deleted.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let what = if repour { ", and pour again" } else { "" };
        println!(
            "{:<32}{:>8.1}",
            format!("Place a track{what}"),
            middle(placed)
        );
        println!("{:<32}{:>8.1}", "First route after that", middle(routed));
        println!("{:<32}{:>8.1}", format!("Delete it{what}"), middle(deleted));
    }
    let page = editor.pages()[0].clone();
    measure("Check the rules", &mut || {
        black_box(page.check_rules());
    });
    measure("Pack the drawing", &mut || {
        black_box(page.scene.encode());
    });
    Ok(())
}
