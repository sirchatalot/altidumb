//! Boards for tests of the rule check: one rule at a time, and objects that are placed where the test says.

use engine::{Clipboard, DesignRule, Edit, Editor, ItemKind, NewItem, Page, Value, Violation};

pub fn rule(editor: &mut Editor, kind: &str, fields: &[(&str, f64)]) {
    rule_for(editor, kind, "All", fields);
}

/// The only rule of its kind, for what the first scope says and anything else.
pub fn rule_for(editor: &mut Editor, kind: &str, scope: &str, fields: &[(&str, f64)]) {
    let mut rules = editor.rules().unwrap();
    rules.retain(|r| r.kind != kind);
    rules.push(DesignRule {
        position: None,
        kind: kind.into(),
        name: kind.into(),
        comment: String::new(),
        unique_id: String::new(),
        enabled: true,
        priority: 1,
        scopes: [scope.into(), "All".into()],
        fields: fields
            .iter()
            .map(|&(k, v)| (k.into(), Value::Length(v)))
            .collect(),
    });
    editor
        .apply(0, &Edit::Rules { rules }, &Clipboard::default())
        .unwrap();
}

pub fn place(editor: &mut Editor, kind: ItemKind, points: &[[f64; 2]], fields: &[(&str, Value)]) {
    let item = NewItem {
        kind,
        points: points.to_vec(),
        motions: vec![],
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).into(), v.clone()))
            .collect(),
    };
    editor
        .apply(0, &Edit::Place { item }, &Clipboard::default())
        .unwrap();
}

pub fn violations(editor: &Editor, kind: &str) -> Vec<Violation> {
    editor.pages()[0]
        .check_rules()
        .into_iter()
        .filter(|v| v.rule == kind)
        .collect()
}

pub fn empty() -> Editor {
    Editor::create("Rules.PcbDoc".as_ref()).unwrap()
}

pub fn with_nets() -> Editor {
    let files = super::libraries("PcbDoc");
    let path = files
        .iter()
        .find(|p| p.ends_with("USB2CAN.PcbDoc"))
        .unwrap();
    let (_, mut editor) = super::open(path);
    let objects = editor.pages()[0].in_area([-1e9, -1e9, 1e9, 1e9], true, |_| true);
    editor
        .apply(0, &Edit::Delete { objects }, &Clipboard::default())
        .unwrap();
    assert!(editor.pages()[0].copper().is_empty());
    editor
}

/// Whether a violation is about letters of a font. Their shapes come from the fonts of the computer, so Windows, macOS and
/// Linux can find other violations. Stroke letters are our own, and the same everywhere.
pub fn is_about_a_font(page: &Page, violation: &Violation) -> bool {
    let has_font = |object: &u32| {
        let sections = page.properties(*object);
        let mut rows = sections.iter().flat_map(|section| &section.rows);
        rows.any(|row| matches!(&row.value, Value::Text(t) if row.name == "Font" && t.starts_with("TrueType")))
    };
    violation.objects.iter().any(has_font)
}
