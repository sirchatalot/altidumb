//! The Parameter Manager and the Footprint Manager.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};

use common::{changed, open, streams};
use engine::{Clipboard, Edit, PartRow, PartValue};

fn value(row: &PartRow, name: &str, value: Option<&str>) -> PartValue {
    PartValue {
        record: row.record,
        name: name.into(),
        value: value.map(str::to_owned),
    }
}

/// Rows without the numbers of their records, which change when something is added.
fn plain(rows: &[PartRow]) -> Vec<PartRow> {
    let rows = rows.iter().cloned();
    rows.map(|r| PartRow { record: 0, ..r }).collect()
}

#[test]
fn parameters_change_only_where_they_should() {
    let tried = AtomicUsize::new(0);
    common::for_each("SchDoc", |path| {
        let (bytes, mut sheet) = open(path);
        let none = Clipboard::default();
        let before = sheet.part_rows().map_err(|e| e.to_string())?;
        if before.len() < 2 {
            return Ok(());
        }
        // A new parameter for every part, and other footprints for all.
        let mut values: Vec<_> = before
            .iter()
            .map(|r| value(r, "Bin Number", Some("A7")))
            .collect();
        values.extend(before.iter().map(|r| value(r, "Footprint", Some("NEW-1"))));
        let mut wanted = plain(&before);
        for row in &mut wanted {
            row.footprint = Some("NEW-1".into());
            row.parameters.push(("Bin Number".into(), "A7".into()));
        }
        // And one that is there gets another value.
        if let Some((at, (name, _))) = before
            .iter()
            .enumerate()
            .find_map(|(i, r)| Some((i, r.parameters.first()?)))
        {
            values.push(value(&before[at], name, Some("Ünicode 7")));
            wanted[at].parameters[0].1 = "Ünicode 7".into();
        }
        sheet
            .apply(0, &Edit::PartValues { values }, &none)
            .map_err(|e| e.to_string())?;
        let after = sheet.part_rows().unwrap();
        // It goes after the others.
        if plain(&after) != wanted {
            let wrong = plain(&after).into_iter().zip(wanted).find(|(a, b)| a != b);
            return Err(format!("{wrong:?}"));
        }
        // Taken away again.
        let values = after.iter().map(|r| value(r, "bin number", None)).collect();
        sheet
            .apply(0, &Edit::PartValues { values }, &none)
            .map_err(|e| e.to_string())?;
        let gone = sheet.part_rows().unwrap();
        if gone
            .iter()
            .any(|r| r.parameters.iter().any(|(n, _)| n == "Bin Number"))
        {
            return Err("still there".into());
        }
        // The file can be read again, with the same nets and parts.
        let saved = sheet.to_bytes().map_err(|e| e.to_string())?;
        let again = engine::Editor::open(path, saved).unwrap().unwrap();
        if again.part_rows().unwrap() != gone
            || again.pages()[0].nets.len() != sheet.pages()[0].nets.len()
        {
            return Err("another sheet after saving".into());
        }
        sheet.undo().unwrap();
        sheet.undo().unwrap();
        let different = changed(&streams(bytes), &streams(sheet.to_bytes().unwrap()));
        if !different.is_empty() {
            return Err(format!("{different:?}"));
        }
        tried.fetch_add(before.len(), Ordering::Relaxed);
        Ok(())
    });
    let tried = tried.into_inner();
    assert!(tried > 900, "{tried}");
}
