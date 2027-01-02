//! Opens every sample file and checks that the result makes sense.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use engine::{Document, Kind, Project};

fn samples(wanted: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    assert!(
        corpus.is_dir(),
        "no sample files: run scripts/fetch-corpus.sh"
    );
    let mut found = Vec::new();
    let mut pending = vec![corpus];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if wanted(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn check(path: &Path) -> Result<(), String> {
    let document = Document::open(path).map_err(|e| e.to_string())?;
    if document.pages.is_empty() && document.kind != Kind::IntegratedLibrary {
        return Err("nothing to show".into());
    }
    for page in &document.pages {
        let problem = |what: String| Err(format!("{}: {what}", page.name));
        let [left, bottom, right, top] = page.area;
        if !(left < right && bottom < top) {
            return problem(format!("bad area {:?}", page.area));
        }
        if !page.layers.is_empty() {
            let drawn: Vec<_> = page.scene.layers.iter().map(|l| l.id).collect();
            let listed: Vec<_> = page.layers.iter().map(|l| l.id).collect();
            if drawn != listed {
                return problem("layers don't match the scene".into());
            }
        }
        let shapes = page.scene.layers.iter().flat_map(|l| &l.shapes);
        for shape in shapes {
            if shape.bounds().iter().any(|v| !v.is_finite()) {
                return problem("a shape has no place".into());
            }
            if shape.object != scene::NO_OBJECT && page.object(shape.object).is_none() {
                return problem(format!("object {} doesn't exist", shape.object));
            }
        }
        for (i, object) in page.objects.iter().enumerate() {
            let i = i as u32;
            if object
                .owner
                .is_some_and(|o| page.object(o).is_none() || o == i)
            {
                return problem(format!("{object:?} has a bad owner"));
            }
            if object
                .net
                .is_some_and(|n| !page.nets[n as usize].objects.contains(&i))
            {
                return problem(format!("{object:?} is missing from its net"));
            }
        }
        // Properties are slow to ask for in bulk, so look at some of each page.
        for i in (0..page.objects.len()).step_by(page.objects.len() / 50 + 1) {
            if page.properties(i as u32).iter().all(|s| s.rows.is_empty()) {
                return problem(format!("{:?} has no properties", page.objects[i]));
            }
        }
    }
    Ok(())
}

#[test]
fn every_sample_opens() {
    let files = samples(|p| Kind::of(p).is_some());
    let kinds: std::collections::HashSet<_> =
        files.iter().map(|p| format!("{:?}", Kind::of(p))).collect();
    assert_eq!(
        kinds.len(),
        6,
        "some kinds of file have no sample: {kinds:?}"
    );
    let next = AtomicUsize::new(0);
    let failures: Vec<String> = std::thread::scope(|scope| {
        let work = || {
            let mut failures = Vec::new();
            while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                if let Err(e) = check(path) {
                    failures.push(format!("{}: {e}", path.display()));
                }
            }
            failures
        };
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    println!("opened {} files", files.len() - failures.len());
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_project_lists_its_files() {
    let is_project = |p: &Path| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"))
    };
    for path in samples(is_project) {
        let project = Project::open(&path).unwrap();
        let found = project
            .documents
            .iter()
            .filter(|d| d.exists && d.kind.is_some())
            .count();
        println!(
            "{}: {found} of {} documents",
            path.display(),
            project.documents.len()
        );
        assert!(
            found > 0 || path.ends_with("Blank.PrjPcb"),
            "{}",
            path.display()
        );
    }
}

/// Copper has to know its net for highlighting to work.
#[test]
fn copper_pours_have_nets() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    for board in ["odrive/v3/PCB.PcbDoc", "usb2can/circuit/USB2CAN.PcbDoc"] {
        let document = Document::open(&corpus.join(board)).unwrap();
        let page = &document.pages[0];
        // Pours are the biggest copper areas, so count by triangle.
        let copper = page.scene.layers.iter().filter(|l| l.id == 1 || l.id == 32);
        let regions = copper.flat_map(|l| &l.shapes).filter(|s| {
            s.as_triangle().is_some() && page.object(s.object).is_some_and(|o| o.kind == "Region")
        });
        let (mut with, mut without) = (0, 0);
        for shape in regions {
            match page.net_name(shape.object) {
                Some(_) => with += 1,
                None => without += 1,
            }
        }
        println!("{board}: {with} with a net, {without} without");
        assert!(with > 20 * without, "{board}");
    }
}

#[test]
fn an_area_selects_whole_components_or_touched_ones() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let document = Document::open(&corpus.join("usb2can/circuit/USB2CAN.PcbDoc")).unwrap();
    let page = &document.pages[0];
    let chip = page.find("Component", "IC1").unwrap();
    let [left, bottom, right, top] = page.zones.iter().find(|z| z.object == chip).unwrap().bounds;
    let select = |area, touching| page.in_area(area, touching, |_| true);
    let whole = [left - 1.0, bottom - 1.0, right + 1.0, top + 1.0];
    let half = [left - 1.0, bottom - 1.0, (left + right) / 2.0, top + 1.0];
    assert!(select(whole, false).contains(&chip));
    assert!(
        !select(half, false).contains(&chip),
        "only half of it is inside"
    );
    assert!(select(half, true).contains(&chip));
    // Pads don't show up next to their component.
    assert!(
        select(whole, true)
            .iter()
            .all(|&o| page.object(o).unwrap().kind != "Pad")
    );
}
