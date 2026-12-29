//! Sheet symbols from sheets, and sheets from their symbols.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{objects, open};
use engine::{Clipboard, Edit, Editor, Motion, SheetPort};

fn by_name(ports: &[SheetPort]) -> BTreeMap<String, (i32, Option<String>)> {
    let ports = ports.iter().cloned();
    ports.map(|p| (p.name, (p.io, p.harness))).collect()
}

/// A symbol has an entry for each port of the sheet, and a new sheet for that symbol has the ports again.
#[test]
fn symbols_and_sheets_have_the_same_connections() {
    let tried = AtomicUsize::new(0);
    common::for_each("SchDoc", |path| {
        let (_, sheet) = open(path);
        let ports = sheet.sheet_ports().map_err(|e| e.to_string())?;
        if ports.is_empty() {
            return Ok(());
        }
        let none = Clipboard::default();
        let mut above = Editor::create(Path::new("Above.SchDoc")).unwrap();
        let edit = Edit::PlaceSheetSymbol {
            file: "Below.SchDoc".into(),
            name: "Below".into(),
            ports: ports.clone(),
            motions: vec![Motion::Move {
                by: [2000.0, 6000.0],
            }],
        };
        above.apply(0, &edit, &none).map_err(|e| e.to_string())?;
        let bytes = above.to_bytes().unwrap();
        let above = Editor::open(Path::new("Above.SchDoc"), bytes)
            .unwrap()
            .unwrap();
        let page = above.pages()[0].clone();
        let entries = objects(&page, "Sheet Entry");
        if entries.len() != ports.len() {
            return Err(format!(
                "{} entries for {} ports",
                entries.len(),
                ports.len()
            ));
        }
        // Found from the symbol, and from anything on it.
        for object in [objects(&page, "Sheet Symbol")[0], entries[0]] {
            let symbol = above.sheet_symbol(object).map_err(|e| e.to_string())?;
            if symbol.file != "Below.SchDoc" || by_name(&symbol.entries) != by_name(&ports) {
                return Err(format!("{symbol:?}"));
            }
        }
        let mut below = Editor::create(Path::new("Below.SchDoc")).unwrap();
        let edit = Edit::AddPorts {
            ports: ports.clone(),
        };
        below.apply(0, &edit, &none).map_err(|e| e.to_string())?;
        if by_name(&below.sheet_ports().unwrap()) != by_name(&ports) {
            return Err("other ports".into());
        }
        tried.fetch_add(ports.len(), Ordering::Relaxed);
        Ok(())
    });
    let tried = tried.into_inner();
    assert!(tried > 100, "{tried}");
}
