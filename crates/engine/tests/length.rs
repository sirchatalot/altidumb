//! How long nets are, and making them longer, on real boards.

mod common;

use std::collections::BTreeMap;
use std::sync::Mutex;

use altium_io::Package;
use common::{check_lists, streams};
use engine::copper::{Outline, gap};
use engine::{Clipboard, Edit, Editor, NetLength, Page, TuneRequest, Tuned};

fn length(page: &Page, net: &str) -> NetLength {
    let mut all = page.net_lengths().into_iter();
    all.find(|l| l.net == net).unwrap()
}

/// The numbers in the part of a message that has the measures.
fn numbers(text: &str) -> Vec<f64> {
    let start = text.find("Delay:").or(text.find("Length:")).unwrap();
    let words = text[start..].split(|c: char| !c.is_ascii_digit() && c != '.');
    words.filter_map(|w| w.parse().ok()).collect()
}

#[test]
fn lengths_are_those_that_altium_found() {
    let (mut count, mut checked) = (0, 0);
    for path in common::libraries("PcbDoc") {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let stored = package.records("/TMatchedNetLengthsViolation/Data");
        let stored = stored.map(|r| r.items).unwrap_or_default();
        let theirs: Vec<String> = stored
            .iter()
            .map(|r| r.params().unwrap().get("DESCRIPTION").unwrap().to_string())
            .collect();
        if theirs.is_empty() {
            continue; // It may not have been checked.
        }
        let (_, editor) = common::open(&path);
        let own = editor.pages()[0].check_rules().into_iter();
        let own: Vec<_> = own.filter(|v| v.rule == "MatchedLengths").collect();
        let found: Vec<_> = own.iter().flat_map(|v| numbers(&v.text)).collect();
        let wanted: Vec<_> = theirs.iter().flat_map(|t| numbers(t)).collect();
        assert_eq!(found.len(), wanted.len(), "{}", path.display());
        assert_eq!(wanted.len(), 4 * theirs.len());
        // Altium's arcs are shorter than they should be by 0.008%, as if made of short lines.
        for (found, wanted) in found.iter().zip(&wanted) {
            assert!((found - wanted).abs() < 0.01, "{found} instead of {wanted}");
        }
        count += theirs.len();
        checked += 1;
    }
    assert!(count >= 1 && checked >= 1, "{count} on {checked} boards");
}

/// How often each kind of rule is violated.
fn violations(page: &Page) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for violation in page.check_rules() {
        // Copper that was poured has to make way first, and tracks may lie on old letters. How long
        // nets are is what changes here.
        let is_poured = |o: &u32| page.objects[*o as usize].kind.contains("Region");
        let is_track = violation.rule == "Clearance" || violation.rule == "ShortCircuit";
        let is_expected = violation.rule.starts_with("Silk") || violation.rule == "MatchedLengths";
        if is_expected || is_track && violation.objects.iter().any(is_poured) {
            continue;
        }
        *counts.entry(violation.rule).or_default() += 1;
    }
    counts
}

/// The longest free tracks, one for each net.
fn candidates(page: &Page, count: usize) -> Vec<(String, TuneRequest)> {
    let mut best: BTreeMap<u32, (f64, TuneRequest)> = BTreeMap::new();
    for piece in page.copper() {
        let object = page.objects.get(piece.object as usize);
        let is_track = object.is_some_and(|o| o.kind == "Track");
        let (Some(net), [from, to]) = (piece.net, &piece.anchors[..]) else {
            continue;
        };
        let size = gap(*from, *to);
        if !is_track || size < 100.0 {
            continue;
        }
        let request = TuneRequest {
            object: piece.object,
            from: *from,
            to: *to,
            amplitude: 40.0,
            space: 4.0 * piece.outline.radius + 6.0,
            miter: 0.5,
            single_side: false,
            flipped: false,
            target: None,
        };
        let own = best.entry(net).or_insert((0.0, request.clone()));
        if size > own.0 {
            *own = (size, request);
        }
    }
    let mut all: Vec<_> = best.into_iter().collect();
    all.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
    let named = all.into_iter().take(count);
    named
        .map(|(net, (_, request))| (page.nets[net as usize].name.clone(), request))
        .collect()
}

/// What else of the net bends come too near to, so that the signal would take a shorter way. No rule
/// is about that.
fn touching(page: &Page, tuned: &Tuned) -> Option<String> {
    let copper = page.copper();
    let net = page.nets.iter().position(|n| n.name == tuned.net).unwrap() as u32;
    for line in &tuned.lines {
        let own = copper.iter().find(|p| p.object == line.objects[0]).unwrap();
        let bends = &line.points[1..line.points.len() - 1];
        let bends = Outline::line(bends.to_vec(), 2.0 * own.outline.radius);
        for other in &copper {
            let Some(object) = page.objects.get(other.object as usize) else {
                continue;
            };
            let is_other = other.net == Some(net) && !line.objects.contains(&other.object);
            // Copper that was poured makes way.
            let counts = is_other && other.layers & own.layers != 0 && object.kind != "Region";
            if counts && bends.distance(&other.outline, 1.0) < 0.9 {
                return Some(format!("{} at {:?}", object.kind, other.bounds));
            }
        }
    }
    None
}

fn tune(editor: &mut Editor, request: &TuneRequest) {
    let request = request.clone();
    let none = Clipboard::default();
    editor.apply(0, &Edit::Tune { request }, &none).unwrap();
}

#[test]
fn tracks_get_as_long_as_asked_and_break_no_rule() {
    // Tried, got bends, reached what was asked.
    let totals = Mutex::new((0, 0, 0));
    common::check_all(&common::libraries("PcbDoc"), |path| {
        let (bytes, mut editor) = common::open(path);
        let original = streams(bytes);
        let page = editor.pages()[0].clone();
        let mut before = None;
        let (mut tried, mut bent, mut exact) = (0, 0, 0);
        for (net, mut request) in candidates(&page, 8) {
            tried += 1;
            let own = length(&page, &net).length;
            request.target = Some(own + 25.0);
            let Some(tuned) = page.tune(&request).filter(|t| !t.lines.is_empty()) else {
                continue;
            };
            bent += 1;
            if (tuned.before - own).abs() > 1e-6 {
                return Err(format!("{net} was {own}, not {}", tuned.before));
            }
            if tuned.length > own + 25.0 + 1e-6 {
                return Err(format!("{net} got too long: {}", tuned.length));
            }
            if let Some(near) = touching(&page, &tuned) {
                return Err(format!("{net}: bends touch {near} of the same net"));
            }
            exact += usize::from((tuned.length - own - 25.0).abs() < 0.01);
            tune(&mut editor, &request);
            let after = &editor.pages()[0];
            // Measured again from what was stored.
            let stored = length(after, &net).length;
            if (stored - tuned.length).abs() > 0.02 {
                return Err(format!("{net} is {stored} instead of {}", tuned.length));
            }
            let before = before.get_or_insert_with(|| violations(&page));
            for (rule, count) in violations(after) {
                let old = before.get(&rule).copied().unwrap_or(0);
                if count > old {
                    return Err(format!("{net}: {count} times {rule} instead of {old}"));
                }
            }
            let changed = editor.to_bytes().unwrap();
            check_lists(&streams(changed))?;
            editor.undo().unwrap();
            if streams(editor.to_bytes().unwrap()) != original {
                return Err(format!("{net}: undo left something"));
            }
        }
        let mut totals = totals.lock().unwrap();
        *totals = (totals.0 + tried, totals.1 + bent, totals.2 + exact);
        Ok(())
    });
    let (tried, bent, exact) = *totals.lock().unwrap();
    println!("{tried} tried, {bent} got bends, {exact} as long as asked");
    assert!(
        tried > 60 && bent * 2 > tried && exact * 2 > bent,
        "{tried} {bent} {exact}"
    );
}
