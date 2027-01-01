//! Libraries made from sheets and boards, and copying between libraries.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use altium_io::Package;
use common::{check_all, libraries, objects, open};
use engine::{Clipboard, Edit, Editor, Motion, Page, PinEntry, Stance, StepModel, Value};

/// Where the pads of a component are, and how large, by their numbers. In mils from its origin.
fn pads(page: &Page, objects: &[u32]) -> Vec<(String, [f32; 4])> {
    let mut all: Vec<_> = objects
        .iter()
        .filter_map(|&o| {
            // On a board it is that of the part with the pad's: `R1-2`.
            let object = page.object(o)?;
            let owner = object.owner.and_then(|owner| page.object(owner));
            let part = owner
                .map(|owner| format!("{}-", owner.name))
                .unwrap_or_default();
            let name = object
                .name
                .strip_prefix(&part)
                .unwrap_or(&object.name)
                .to_owned();
            Some((name, page.scene.bounds_of(|other| other == o)?))
        })
        .collect();
    all.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1[0].total_cmp(&b.1[0]))
            .then(a.1[1].total_cmp(&b.1[1]))
    });
    all
}

#[test]
fn a_board_gives_its_footprints() {
    let compared = AtomicUsize::new(0);
    let boards = libraries("PcbDoc");
    let small: Vec<_> = boards
        .into_iter()
        .filter(|b| b.metadata().is_ok_and(|m| m.len() < 6_000_000))
        .collect();
    assert!(small.len() > 5);
    check_all(&small, |path| {
        let (_, board) = open(path);
        let Ok(parts) = board.library_parts() else {
            return Err("can't be made".into());
        };
        if parts.is_empty() {
            return Ok(());
        }
        let made =
            Editor::library_of(Path::new("Made.PcbLib"), &parts).map_err(|e| e.to_string())?;
        if made.pages().len() != parts.len() {
            return Err(format!("{} of {}", made.pages().len(), parts.len()));
        }
        // It can be read again, and changed.
        let bytes = made.to_bytes().map_err(|e| e.to_string())?;
        let mut again = Editor::open(Path::new("Made.PcbLib"), bytes)
            .unwrap()
            .unwrap();
        // The footprints are what is on the board, once they are turned and moved to where that is.
        let page = board.pages()[0].clone();
        let mut left: BTreeMap<String, usize> = BTreeMap::new();
        for (i, name) in again
            .document()
            .pages
            .iter()
            .map(|p| p.name.to_uppercase())
            .enumerate()
        {
            left.insert(name, i);
        }
        for (component, object) in page.objects.iter().enumerate() {
            if object.kind != "Component" {
                continue;
            }
            let sections = page.properties(component as u32);
            let rows: Vec<_> = sections
                .iter()
                .flat_map(|s| s.rows.iter().map(|r| (s.title.to_string(), r)))
                .collect();
            let get = |section: &str, name: &str| {
                let found = rows.iter().find(|(s, r)| s == section && r.name == name);
                found.map(|(_, r)| r.value.clone())
            };
            let Some(Value::Text(footprint)) = get("Footprint", "Name") else {
                continue;
            };
            // Only the first of each was used.
            let Some(at) = left.remove(&footprint.to_uppercase()) else {
                continue;
            };
            let (Some(Value::Point([x, y])), Some(Value::Angle(degrees))) =
                (get("Location", "(X/Y)"), get("Location", "Rotation"))
            else {
                continue;
            };
            let layer = get("Location", "Layer");
            let is_bottom = !matches!(&layer, Some(Value::Text(l)) if l.starts_with("Top"));
            let own: Vec<_> = objects(&page, "Pad")
                .into_iter()
                .filter(|&o| {
                    page.object(o)
                        .is_some_and(|p| p.owner == Some(component as u32))
                })
                .collect();
            let wanted = pads(&page, &own);
            let library = again.pages()[at].clone();
            let mut motions = Vec::new();
            if is_bottom {
                motions.push(Motion::FlipX { around: [0.0; 2] });
            }
            motions.push(Motion::Rotate {
                degrees,
                around: [0.0; 2],
            });
            motions.push(Motion::Move { by: [x, y] });
            let all: Vec<u32> = objects(&library, "Pad");
            if !all.is_empty() {
                let edit = Edit::Transform {
                    objects: all,
                    motions,
                    keep: false,
                    side: false,
                };
                again
                    .apply(at, &edit, &Clipboard::default())
                    .map_err(|e| e.to_string())?;
            }
            let library = again.pages()[at].clone();
            let found = pads(&library, &objects(&library, "Pad"));
            if found.len() != wanted.len() {
                return Err(format!(
                    "{footprint}: {} pads instead of {}",
                    found.len(),
                    wanted.len()
                ));
            }
            for (own, other) in found.iter().zip(&wanted) {
                // Openings in the solder mask are part of it, and as large as the rules of the board say.
                let near = |low: usize| {
                    let [a, b] =
                        [own.1, other.1].map(|b| (b[low] + b[low + 2], b[low + 2] - b[low]));
                    (a.0 - b.0).abs() < 1.2 && (a.1 - b.1).abs() < 12.0
                };
                let is_near = near(0) && near(1);
                if own.0 != other.0 || !is_near {
                    return Err(format!(
                        "{footprint}, bottom {is_bottom}, {degrees} degrees: {own:?} instead of {other:?}"
                    ));
                }
                compared.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    });
    let compared = compared.into_inner();
    assert!(compared > 1000, "{compared}");
}

/// The pins of a symbol without what differs from one file to the next.
fn plain(pins: &[PinEntry]) -> Vec<PinEntry> {
    let mut all: Vec<_> = pins
        .iter()
        .map(|p| PinEntry {
            record: None,
            name: p.name.trim_end().to_owned(),
            ..p.clone()
        })
        .collect();
    all.sort_by(|a, b| (&a.designator, &a.name, a.part).cmp(&(&b.designator, &b.name, b.part)));
    all
}

#[test]
fn sheets_give_back_the_symbols_that_were_placed() {
    let compared = AtomicUsize::new(0);
    common::for_each("SchLib", |path| {
        let (_, library) = open(path);
        for page in (0..library.pages().len()).step_by(7).take(6) {
            let Ok(chosen) = library.library_part(page) else {
                continue;
            };
            let mut sheet = Editor::create(Path::new("a.SchDoc")).unwrap();
            // Turned, mirrored and somewhere else.
            let around = [0.0; 2];
            let motions = vec![
                Motion::Turn {
                    quarters: 1,
                    around,
                },
                Motion::FlipX { around },
                Motion::Turn {
                    quarters: 2,
                    around,
                },
                Motion::Move {
                    by: [2300.0, 1700.0],
                },
            ];
            let edit = Edit::PlacePart {
                part: 1,
                motions,
                fields: Vec::new(),
            };
            sheet.apply(0, &edit, &chosen).map_err(|e| e.to_string())?;
            let parts = sheet.library_parts().map_err(|e| e.to_string())?;
            let made =
                Editor::library_of(Path::new("Made.SchLib"), &parts).map_err(|e| e.to_string())?;
            let (own, other) = (library.pins(page).unwrap(), made.pins(0).unwrap());
            if plain(&own) != plain(&other) {
                return Err(format!("page {page}: other pins"));
            }
            // The page that shows the same part looks the same.
            let part = (0..made.pages().len()).find(|&p| {
                let ends = |page: &Page| page.scene.bounds().map(|b| b.map(|v| v.round() as i32));
                ends(&made.pages()[p]) == ends(&library.pages()[page])
            });
            let is_drawn_elsewhere = library.parts(page) > 1;
            if part.is_none() && !is_drawn_elsewhere && !own.is_empty() {
                // Texts are as large as each library says, so only where the pins are is compared.
                let places = |editor: &Editor, page: usize| {
                    let shown = editor.pages()[page].clone();
                    let place = |object: u32| {
                        let rows = shown.properties(object).into_iter().flat_map(|s| s.rows);
                        let own = ["Designator", "Location", "Rotation", "Pin Length"];
                        let rows = rows.filter(|r| own.contains(&r.name.as_ref()));
                        rows.map(|r| format!("{:?}", r.value)).collect::<Vec<_>>()
                    };
                    let mut all: Vec<_> = objects(&shown, "Pin").into_iter().map(place).collect();
                    all.sort_unstable();
                    all
                };
                let own = places(&library, page);
                assert!(own.iter().all(|place| place.len() == 4), "{own:?}");
                if own != places(&made, 0) {
                    return Err(format!("page {page}: pins are elsewhere"));
                }
            }
            compared.fetch_add(own.len(), Ordering::Relaxed);
        }
        Ok(())
    });
    let compared = compared.into_inner();
    assert!(compared > 1000, "{compared}");
}

#[test]
fn every_sheet_can_become_a_library() {
    let made = AtomicUsize::new(0);
    common::for_each("SchDoc", |path| {
        let (_, sheet) = open(path);
        let parts = sheet.library_parts().map_err(|e| e.to_string())?;
        if parts.is_empty() {
            return Ok(());
        }
        let library =
            Editor::library_of(Path::new("Made.SchLib"), &parts).map_err(|e| e.to_string())?;
        let bytes = library.to_bytes().map_err(|e| e.to_string())?;
        let again = Editor::open(Path::new("Made.SchLib"), bytes).map_err(|e| e.to_string())?;
        let again = again.ok_or("not a library")?;
        let names: std::collections::BTreeSet<_> = again
            .document()
            .pages
            .iter()
            .map(|p| p.name.clone())
            .collect();
        if names.len() < parts.len() {
            return Err(format!("{} of {}", names.len(), parts.len()));
        }
        made.fetch_add(parts.len(), Ordering::Relaxed);
        Ok(())
    });
    let made = made.into_inner();
    assert!(made > 300, "{made}");
}

#[test]
fn copied_footprints_keep_their_models() {
    let mut from = Editor::create(Path::new("a.PcbLib")).unwrap();
    let text = common::step_box();
    let model = StepModel::read("box.step", text.as_bytes()).unwrap();
    let place = Edit::PlaceModel {
        stance: Stance::default(),
        motions: Vec::new(),
    };
    from.apply(0, &place, &Clipboard::default().with_model(model))
        .unwrap();
    let mut to = Editor::create(Path::new("b.PcbLib")).unwrap();
    let copied = from.copy_component(0).unwrap();
    let done = to.apply(0, &Edit::PasteComponent, &copied).unwrap();
    let page = to.pages()[done.page].clone();
    let ids: Vec<_> = page
        .solid()
        .bodies
        .iter()
        .filter_map(|b| Some(b.model.as_ref()?.id.clone()))
        .collect();
    assert_eq!(page.models(&ids).len(), 1);
}

#[test]
fn copied_symbols_keep_their_fonts() {
    // A library whose symbols use more than one font.
    let mut tried = 0;
    for path in libraries("SchLib") {
        let (bytes, from) = open(&path);
        let settings = |bytes: Vec<u8>| {
            let package = Package::open(bytes).unwrap();
            let stream = package.contents().streams["/FileHeader"].clone();
            altium_io::Params::parse(&stream[4..])
        };
        let fonts = settings(bytes.clone());
        let texts = |bytes: Vec<u8>, page: &str| -> Vec<(String, String)> {
            let all = settings(bytes.clone());
            let streams = common::streams(bytes);
            let Some(data) = streams.get(&format!("/{page}/Data")) else {
                return Vec::new();
            };
            let records = altium_io::Records::parse(altium_io::Layout::Blocks, data).unwrap();
            let params = records.items.iter().filter_map(altium_io::Record::params);
            params
                .filter_map(|p| {
                    let id = p.get("FontID")?;
                    let font = |key: &str| all.get(&format!("{key}{id}")).unwrap_or_default();
                    Some((
                        p.get("Text")?,
                        format!("{} {}", font("FontName"), font("Size")),
                    ))
                })
                .collect()
        };
        if fonts
            .get("FontIdCount")
            .and_then(|c| c.parse::<u32>().ok())
            .unwrap_or(1)
            < 3
        {
            continue;
        }
        let name = from.document().pages[0].name.clone();
        let wanted = texts(bytes, &name);
        if wanted.is_empty() {
            continue;
        }
        let mut to = Editor::create(Path::new("b.SchLib")).unwrap();
        let copied = from.copy_component(0).unwrap();
        to.apply(0, &Edit::PasteComponent, &copied).unwrap();
        assert_eq!(
            texts(to.to_bytes().unwrap(), &name),
            wanted,
            "{}",
            path.display()
        );
        tried += 1;
    }
    assert!(tried > 3, "{tried}");
}
