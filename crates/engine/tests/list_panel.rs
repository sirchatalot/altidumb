//! The List panel shows every object and shares menus between cells.

mod common;

use engine::{Clipboard, Edit, Value};

#[test]
fn all_rows_and_their_fields() {
    let path = common::libraries("PcbDoc")
        .into_iter()
        .find(|p| p.ends_with("DD2090_4CAM_FFC.PcbDoc"))
        .unwrap();
    let (_, editor) = common::open_as_it_is(&path);
    let page = &editor.pages()[0];
    let table = page.table(None);
    assert!(table.objects.len() > 2000);
    assert_eq!(table.objects.len(), page.objects.len());
    let nets = table
        .columns
        .iter()
        .filter(|(_, f)| f.as_ref().is_some_and(|f| f.key == "Net"));
    let menus: Vec<_> = nets.collect();
    assert_eq!(menus.len(), 1);
    let choices = &menus[0].1.as_ref().unwrap().choices;
    assert_eq!(choices.len(), page.nets.len() + 1);
    assert_eq!(choices[0], (-1, "No Net".to_owned()));
    for (id, name) in &choices[1..] {
        assert_eq!(name, &page.nets[*id as usize].name);
    }

    let mut checked = 0;
    for (i, object) in table.objects.iter().enumerate().step_by(73) {
        assert_eq!(i as u32, object.object);
        let original = page.listed(Some(&[object.object]), 1);
        let listed = &original.objects[0];
        assert_eq!(object.kind, listed.kind);
        assert_eq!(object.cells.len(), listed.rows.len());
        for ((column, value), row) in object.cells.iter().zip(&listed.rows) {
            let (name, field) = &table.columns[*column];
            assert_eq!(name, &row.name);
            assert_eq!(field, &row.field);
            assert_eq!(value, &row.value);
            checked += 1;
        }
    }
    assert!(checked > 100);
    let last = (page.objects.len() - 1) as u32;
    let some = page.table(Some(&[last, u32::MAX, 0]));
    assert_eq!(some.objects.len(), 2);
    assert_eq!(some.objects[0].object, last);
    assert_eq!(some.objects[1].object, 0);
}

#[test]
fn change_two_widths_in_one_step() {
    let path = common::libraries("PcbDoc")
        .into_iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (before, mut editor) = common::open(&path);
    let page = &editor.pages()[0];
    let table = page.table(None);
    let width = table
        .columns
        .iter()
        .position(|(name, field)| {
            name == "Width"
                && field
                    .as_ref()
                    .is_some_and(|f| f.key == "Width" && f.record.is_none())
        })
        .unwrap();
    let wanted = Value::Length(12.345);
    let objects: Vec<_> = table
        .objects
        .iter()
        .filter(|o| o.kind == "Track" && page.objects[o.object as usize].owner.is_none())
        .filter(|o| o.cells.iter().any(|(i, v)| *i == width && *v != wanted))
        .take(2)
        .map(|o| o.object)
        .collect();
    assert_eq!(objects.len(), 2);
    let edit = Edit::Set {
        objects,
        record: None,
        key: "Width".into(),
        value: wanted.clone(),
    };
    let changed = editor.apply(0, &edit, &Clipboard::default()).unwrap();
    let rows = editor.pages()[0].listed(Some(&changed.objects), 2);
    assert_eq!(rows.total, 2);
    for row in rows.objects {
        assert!(
            row.rows
                .iter()
                .any(|r| r.name == "Width" && r.value == wanted)
        );
    }
    editor.undo().unwrap().unwrap();
    let before = common::streams(before);
    let after = common::streams(editor.to_bytes().unwrap());
    assert_eq!(common::changed(&before, &after), Vec::<String>::new());
}
