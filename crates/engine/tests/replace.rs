//! Edit, Replace Text.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};

use common::{changed, open, streams};
use engine::{Clipboard, Edit, Identifiers, Replacement};

/// Renames what is on a sheet and back again, which gives the same bytes.
#[test]
fn texts_can_be_replaced_and_put_back() {
    let tried = AtomicUsize::new(0);
    common::for_each("SchDoc", |path| {
        let (bytes, mut sheet) = open(path);
        let none = Clipboard::default();
        let there = Replacement {
            find: "E".into(),
            replace: "Q_Q".into(),
            identifiers: Identifiers::Nets,
            case_sensitive: true,
            ..Replacement::default()
        };
        let found = sheet.replaceable(&there).map_err(|e| e.to_string())?;
        if found.is_empty() {
            return Ok(());
        }
        if found
            .iter()
            .any(|t| t.before.contains("Q_Q") || t.before.replace('E', "Q_Q") != t.after)
        {
            return Err("other texts than expected".into());
        }
        // Only what was chosen.
        let one = Edit::ReplaceText {
            how: there.clone(),
            records: [found[0].record].into(),
        };
        sheet.apply(0, &one, &none).map_err(|e| e.to_string())?;
        if sheet.replaceable(&there).unwrap().len() != found.len() - 1 {
            return Err("one text was chosen".into());
        }
        sheet.undo().unwrap();
        let all = Edit::ReplaceText {
            how: there.clone(),
            records: found.iter().map(|t| t.record).collect(),
        };
        sheet.apply(0, &all, &none).map_err(|e| e.to_string())?;
        if !sheet.replaceable(&there).unwrap().is_empty() {
            return Err("something is left".into());
        }
        let back = Replacement {
            find: "Q_Q".into(),
            replace: "E".into(),
            ..there
        };
        let records = found.iter().map(|t| t.record).collect();
        sheet
            .apply(0, &Edit::ReplaceText { how: back, records }, &none)
            .map_err(|e| e.to_string())?;
        let different = changed(&streams(bytes), &streams(sheet.to_bytes().unwrap()));
        if !different.is_empty() {
            return Err(format!("{different:?}"));
        }
        tried.fetch_add(found.len(), Ordering::Relaxed);
        Ok(())
    });
    let tried = tried.into_inner();
    assert!(tried > 200, "{tried}");
}
