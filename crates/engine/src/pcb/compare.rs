//! Compares components moved by us with others of the same footprint that Altium placed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use altium_io::Package;

use super::*;

fn boards() -> Vec<PathBuf> {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    assert!(
        corpus.is_dir(),
        "no sample files: run scripts/fetch-corpus.sh"
    );
    let mut found = Vec::new();
    let mut pending = vec![corpus];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("more") {
                    pending.push(path);
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("PcbDoc"))
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Where the lengths of a record are, which may be off by rounding.
fn lengths(kind: u8) -> Vec<usize> {
    match kind {
        kind::TRACK | kind::FILL => vec![13, 17, 21, 25],
        kind::ARC | kind::PAD | kind::VIA => vec![13, 17],
        _ => Vec::new(),
    }
}

fn int(data: &[u8], at: usize) -> i32 {
    data.get(at..at + 4)
        .map_or(0, |b| i32::from_le_bytes(b.try_into().unwrap()))
}

/// The places where two records differ by more than rounding.
fn differences(a: &Thing, b: &Thing) -> Vec<usize> {
    let kind = a.shape.kind();
    let (x, y) = (a.shape.main(), b.shape.main());
    if x.len() != y.len() {
        return vec![usize::MAX];
    }
    let mut skip: Vec<usize> = (3..9).chain([1, 2]).collect();
    let mut found = Vec::new();
    for at in lengths(kind) {
        skip.extend(at..at + 4);
        if (int(x, at) - int(y, at)).abs() > 40 {
            found.push(at);
        }
    }
    let doubles: &[usize] = match kind {
        kind::ARC => &[25, 33],
        kind::PAD => &[52],
        kind::FILL => &[29],
        _ => &[],
    };
    for &at in doubles {
        skip.extend(at..at + 8);
        let value = |d: &[u8]| f64::from_le_bytes(d[at..at + 8].try_into().unwrap());
        let gap = (value(x) - value(y)).rem_euclid(360.0);
        if gap.min(360.0 - gap) > 0.01 {
            found.push(at);
        }
    }
    // The id of the pad or via template.
    if kind == kind::PAD {
        skip.extend(126..158);
    }
    found.extend((0..x.len()).filter(|i| !skip.contains(i) && x[*i] != y[*i]));
    found
}

#[test]
fn moved_components_look_like_altiums() {
    // How many are equal, of how many, by whether they were flipped and by kind.
    let mut seen: BTreeMap<(bool, u8), (usize, usize)> = BTreeMap::new();
    for path in boards() {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let mut board = Board::new(&package);
        let count = board.list(COMPONENTS).unwrap().items.len();
        let mut first: BTreeMap<String, usize> = BTreeMap::new();
        for at in 0..count {
            let fields = board.fields(COMPONENTS, at).unwrap();
            let pattern = fields.get("PATTERN").unwrap_or_default();
            let Some(&from) = first.get(&pattern) else {
                first.insert(pattern, at);
                continue;
            };
            let model = board.fields(COMPONENTS, from).unwrap();
            let side = |f: &Params| f.get("LAYER").unwrap();
            let angle = |f: &Params| place::number(f, "ROTATION");
            let flip = side(&fields) != side(&model);
            let start = if flip { -angle(&model) } else { angle(&model) };
            let quarters = (angle(&fields) - start).rem_euclid(360.0) / 90.0;
            if (quarters - quarters.round()).abs() > 1e-6 {
                continue;
            }
            let (x, y) = board.origin(from).unwrap();
            let (to_x, to_y) = board.origin(at).unwrap();
            let mut motions = Vec::new();
            if flip {
                motions.push(Motion::FlipX { around: [x, y] });
            }
            motions.push(Motion::Turn {
                quarters: quarters.round() as u8 % 4,
                around: [x, y],
            });
            motions.push(Motion::Move {
                by: [to_x - x, to_y - y],
            });
            let mut ours = Board::new(&package);
            let ids = ours.members_of(from).unwrap();
            ours.transform(&[Id(COMPONENT, from)], &motions, flip)
                .unwrap();
            let theirs = board.members_of(at).unwrap();
            let kinds = |ids: &[Id]| ids.iter().map(|i| i.0).collect::<Vec<_>>();
            if kinds(&ids) != kinds(&theirs) {
                continue; // The footprint was changed in between.
            }
            let others: Vec<_> = theirs.iter().map(|b| board.thing(*b).unwrap()).collect();
            for a in ids.iter().filter(|a| a.0 != kind::TEXT) {
                let a = ours.thing(*a).unwrap();
                let kind = a.shape.kind();
                let alike = others.iter().filter(|b| b.shape.kind() == kind);
                let found = alike
                    .map(|b| differences(&a, b))
                    .min_by_key(Vec::len)
                    .unwrap();
                let entry = seen.entry((flip, kind)).or_default();
                entry.0 += usize::from(found.is_empty());
                entry.1 += 1;
            }
        }
    }
    println!("{seen:?}");
    // Those that differ were edited, or rounded by older versions.
    let least = |flip, kind, part: f64| {
        let (equal, all) = seen[&(flip, kind)];
        assert!(
            all > 0 && equal as f64 >= part * all as f64,
            "{flip} {kind}: {equal} of {all}"
        );
    };
    least(false, kind::PAD, 0.99);
    least(false, kind::TRACK, 0.97);
    least(false, kind::VIA, 1.0);
    least(false, kind::ARC, 1.0);
    least(false, kind::REGION, 0.98);
    least(true, kind::PAD, 0.91);
    least(true, kind::TRACK, 0.94);
}

/// Places footprints from the samples' libraries where Altium placed them, and compares.
#[test]
fn placed_footprints_look_like_altiums() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut libraries = Vec::new();
    let mut pending = vec![corpus];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("more") {
                    pending.push(path);
                }
            } else {
                libraries.push(path);
            }
        }
    }
    let mut libraries = FootprintLibraries::new(libraries);
    let mut seen: BTreeMap<u8, (usize, usize)> = BTreeMap::new();
    // Values that boards remember from their rules, and whether they are up to date. Libraries
    // don't have them, and Altium fills them in.
    let remembered = |kind: u8, at: usize| match kind {
        kind::PAD => (86..=103).contains(&at) || (121..125).contains(&at),
        kind::VIA => (31..=73).contains(&at) || (242..=291).contains(&at),
        _ => false,
    };
    for path in boards() {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        let mut board = Board::new(&package);
        for at in 0..board.list(COMPONENTS).unwrap().items.len() {
            let fields = board.fields(COMPONENTS, at).unwrap();
            let get = |key: &str| fields.get(key).unwrap_or_default();
            let library = get("SOURCEFOOTPRINTLIBRARY");
            let quarters = place::number(&fields, "ROTATION").rem_euclid(360.0) / 90.0;
            let Some(footprint) = libraries.find(&get("PATTERN"), &library) else {
                continue;
            };
            if get("LAYER") != "TOP"
                || (quarters - quarters.round()).abs() > 1e-6
                || footprint.library != library
            {
                continue;
            }
            let (x, y) = board.origin(at).unwrap();
            let mut ours = Board::new(&package);
            let part = Wanted {
                designator: "X1".into(),
                ..Wanted::default()
            };
            let new = ours.add_component_at(&part, &footprint, [x, y]).unwrap();
            let around = [x, y];
            let turn = Motion::Turn {
                quarters: quarters.round() as u8 % 4,
                around,
            };
            ours.transform(&[Id(COMPONENT, new)], &[turn], false)
                .unwrap();
            let theirs = board.members_of(at).unwrap();
            let theirs: Vec<_> = theirs.iter().map(|b| board.thing(*b).unwrap()).collect();
            for id in ours.members_of(new).unwrap() {
                if id.0 == kind::TEXT || id.0 == kind::BODY {
                    continue;
                }
                let own = ours.thing(id).unwrap();
                let alike = theirs.iter().filter(|b| b.shape.kind() == id.0);
                let differ = |b: &Thing| {
                    let found = differences(&own, b).into_iter();
                    found.filter(|f| !remembered(id.0, *f)).count()
                };
                let found = alike.map(differ).min();
                let entry = seen.entry(id.0).or_default();
                entry.1 += 1;
                entry.0 += usize::from(found == Some(0));
            }
        }
    }
    println!("{seen:?}");
    let least = |kind, part: f64| {
        let (equal, all) = seen[&kind];
        assert!(
            all > 100 && equal as f64 >= part * all as f64,
            "{kind}: {equal} of {all}"
        );
    };
    // The others were edited, on the board or in the library.
    least(kind::ARC, 1.0);
    least(kind::TRACK, 0.99);
    least(kind::PAD, 0.9);
    least(kind::VIA, 0.9);
    least(kind::REGION, 0.85);
}
