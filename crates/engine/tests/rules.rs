//! Changes the design rules of real boards.

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use altium_io::{Layout, Record, Records};
use common::{Streams, check_lists, streams};
use engine::{Clipboard, DesignRule, Edit, Editor, Value, rule_kinds};

fn boards() -> Vec<PathBuf> {
    let mut paths = common::libraries("PcbDoc");
    // Several versions of one board add nothing but time.
    let again = ["CaseV2", "CaseV3", "45attempt", "Blank4L", "Blank6L"];
    paths.retain(|p| !again.iter().any(|a| p.to_string_lossy().contains(a)));
    paths
}

fn records(streams: &Streams) -> Vec<Record> {
    let bytes = &streams["/Rules6/Data"];
    Records::parse(Layout::Kinds, bytes).unwrap().items
}

struct Tried {
    name: String,
    editor: Editor,
    original: Streams,
    rules: Vec<DesignRule>,
}

impl Tried {
    fn open(path: &std::path::Path) -> Self {
        let (bytes, editor) = common::open(path);
        Self {
            name: path.display().to_string(),
            original: streams(bytes),
            rules: editor.rules().unwrap(),
            editor,
        }
    }

    /// Sets the rules, looks at the result, and takes it back.
    fn attempt(&mut self, rules: Vec<DesignRule>, check: impl Fn(&Editor, &Streams)) {
        let edit = Edit::Rules { rules };
        let done = self.editor.apply(0, &edit, &Clipboard::default());
        done.unwrap_or_else(|e| panic!("{}: {e}", self.name));
        let after = streams(self.editor.to_bytes().unwrap());
        check_lists(&after).unwrap_or_else(|e| panic!("{}: {e}", self.name));
        let count = u32::from_le_bytes(after["/Rules6/Header"][..4].try_into().unwrap());
        assert_eq!(count as usize, records(&after).len(), "{}", self.name);
        // Rules concern only their own list and those that refer to it.
        for (path, bytes) in &after {
            let is_about = path.starts_with("/Rules6/")
                || path.starts_with("/PrimitiveGuids/")
                || path.contains("Viola");
            assert!(
                is_about || self.original.get(path) == Some(bytes),
                "{}: {path}",
                self.name
            );
        }
        check(&self.editor, &after);
        self.editor.undo().unwrap();
        let back = streams(self.editor.to_bytes().unwrap());
        assert!(back == self.original, "{} isn't as it was", self.name);
    }
}

/// Something else than what it is.
fn other(key: &str, kind: &str, value: &Value) -> Value {
    match value {
        // Files have four decimals.
        Value::Length(mils) => Value::Length(((mils + 1.5) * 10_000.0).round() / 10_000.0),
        Value::Flag(on) => Value::Flag(!on),
        Value::Text(text) => {
            let kinds = rule_kinds();
            let kind = kinds.iter().find(|k| k.name == kind).unwrap();
            let field = kind.fields.iter().find(|f| f.key == key).unwrap();
            let choice = field.choices.iter().find(|c| c.0 != text).map(|c| c.0);
            Value::Text(match (field.choices.is_empty(), choice) {
                (true, _) => format!("{text}1"),
                (false, Some(choice)) => choice.to_owned(),
                (false, None) => text.clone(),
            })
        }
        value => value.clone(),
    }
}

#[test]
fn nothing_changes_without_a_change() {
    for path in boards() {
        let mut board = Tried::open(&path);
        let (rules, original) = (board.rules.clone(), board.original.clone());
        board.attempt(rules, |_, after| assert!(*after == original));
    }
}

#[test]
fn a_change_stays_in_its_rule() {
    for (number, path) in boards().iter().enumerate() {
        let mut board = Tried::open(path);
        // Others on each board, so that every kind has its turn.
        for at in (number % 5..board.rules.len()).step_by(5) {
            let mut rules = board.rules.clone();
            let rule = &mut rules[at];
            rule.comment = "Changed".to_owned();
            rule.enabled = !rule.enabled;
            rule.scopes[0] = "InNet('GND') And IsVia".to_owned();
            for (key, value) in &mut rule.fields {
                *value = other(key, &rule.kind, value);
            }
            let (wanted, before) = (rules.clone(), records(&board.original));
            let name = board.name.clone();
            board.attempt(rules, |editor, after| {
                assert_eq!(editor.rules().unwrap(), wanted, "{name}");
                let after = records(after);
                let differ = before.iter().zip(&after).enumerate();
                let differ: Vec<_> = differ.filter(|(_, (a, b))| a != b).map(|d| d.0).collect();
                assert_eq!(differ, [at], "{name}");
            });
        }
    }
}

#[test]
fn every_kind_can_be_added_and_removed() {
    let mut added = BTreeSet::new();
    for (number, path) in boards().iter().enumerate() {
        let mut board = Tried::open(path);
        for kind in rule_kinds().into_iter().skip(number % 4).step_by(4) {
            let mut rules = board.rules.clone();
            // In the place of the first rule, so that all others move.
            let gone = rules.remove(0);
            rules.push(DesignRule {
                position: None,
                kind: kind.name.to_owned(),
                name: "A new rule".to_owned(),
                comment: String::new(),
                unique_id: String::new(),
                enabled: true,
                priority: 1,
                scopes: ["All".to_owned(), "All".to_owned()],
                fields: kind
                    .fields
                    .iter()
                    .map(|f| (f.key.to_owned(), f.value.clone()))
                    .collect(),
            });
            let (before, name) = (records(&board.original), board.name.clone());
            board.attempt(rules, |editor, after| {
                let after = records(after);
                assert_eq!(before[1..], after[..after.len() - 1], "{name}");
                let (new, rules) = (after.last().unwrap(), editor.rules().unwrap());
                assert!(rules.iter().all(|r| *r != gone));
                assert_eq!(rules.last().unwrap().kind, kind.name);
                // It has the number and the fields of others of its kind.
                let fields = |r: &Record| r.params().unwrap();
                let same = |r: &&Record| fields(r).get("RULEKIND").as_deref() == Some(kind.name);
                if let Some(like) = before.iter().find(same) {
                    assert_eq!(new.head, like.head, "{name}: {}", kind.name);
                    let keys = |r: &Record| fields(r).keys().collect::<Vec<_>>();
                    assert_eq!(keys(new), keys(like), "{name}: {}", kind.name);
                }
                let id = fields(new).get("UNIQUEID").unwrap();
                assert!(
                    before
                        .iter()
                        .all(|r| fields(r).get("UNIQUEID").as_ref() != Some(&id))
                );
            });
            added.insert(kind.name);
        }
    }
    assert!(added.len() > 30);
}

#[test]
fn routing_gets_via_limits_from_the_board() {
    let path = boards()
        .into_iter()
        .find(|p| p.ends_with("odrive/v3/PCB.PcbDoc"))
        .unwrap();
    let mut board = Tried::open(&path);
    let mut rules = board.rules.clone();
    let via = rules.iter_mut().find(|r| r.kind == "RoutingVias").unwrap();
    for (key, value) in &mut via.fields {
        *value = Value::Length(match key.as_str() {
            "MINWIDTH" => 18.0,
            "WIDTH" => 22.0,
            "MAXWIDTH" => 30.0,
            "MINHOLEWIDTH" => 8.0,
            "HOLEWIDTH" => 10.0,
            "MAXHOLEWIDTH" => 12.0,
            _ => continue,
        });
    }
    board.attempt(rules, |editor, _| {
        let sizes = editor.pages()[0].sizes_for("GND", 1).unwrap();
        assert_eq!(sizes.diameter_limits, [Some(18.0), Some(30.0)]);
        assert_eq!(sizes.hole_limits, [Some(8.0), Some(12.0)]);
    });
}

#[test]
fn the_check_uses_changed_rules() {
    let path = boards()
        .into_iter()
        .find(|p| p.ends_with("odrive/v3/PCB.PcbDoc"))
        .unwrap();
    let mut board = Tried::open(&path);
    let found = |editor: &Editor| {
        let found = editor.pages()[0].check_rules();
        found
            .iter()
            .filter(|v| v.text.starts_with("Clearance Constraint"))
            .count()
    };
    assert_eq!(found(&board.editor), 0);
    let mut rules = board.rules.clone();
    let rule = rules.iter_mut().find(|r| r.kind == "Clearance").unwrap();
    for (key, value) in &mut rule.fields {
        if key == "GAP" {
            *value = Value::Length(12.0);
        }
    }
    board.attempt(rules, |editor, _| assert!(found(editor) > 100));
    // Two rules can't have one name.
    let mut rules = board.rules.clone();
    rules[1].name = rules[0].name.clone();
    let clash = board
        .editor
        .apply(0, &Edit::Rules { rules }, &Clipboard::default());
    assert!(clash.is_err());
    assert!(streams(board.editor.to_bytes().unwrap()) == board.original);
}

#[test]
fn scopes_find_their_objects() {
    let path = boards()
        .into_iter()
        .find(|p| p.ends_with("odrive/v3/PCB.PcbDoc"))
        .unwrap();
    let board = Tried::open(&path);
    let page = &board.editor.pages()[0];
    let count = |scope: &str| page.matching(scope).map(|o| o.len());
    let of_kind = |kind: &str| page.objects.iter().filter(|o| o.kind == kind).count();
    assert_eq!(count("IsVia"), Ok(of_kind("Via")));
    assert_eq!(
        count("IsPad Or IsTrack"),
        Ok(of_kind("Pad") + of_kind("Track"))
    );
    assert!(count("InNet('GND') And OnLayer('Top Layer')").unwrap() > 10);
    assert_eq!(count("InNet('no such net')"), Ok(0));
    assert_eq!(
        count("IsVia And Sparkles('x')"),
        Err("Sparkles('x')".to_owned())
    );
}

#[test]
fn values_have_to_make_sense() {
    let path = boards()
        .into_iter()
        .find(|p| p.ends_with("odrive/v3/PCB.PcbDoc"))
        .unwrap();
    let mut board = Tried::open(&path);
    let mut set = |kind: &str, key: &str, mils: f64| {
        let mut rules = board.rules.clone();
        let rule = rules.iter_mut().find(|r| r.kind == kind).unwrap();
        let field = rule.fields.iter_mut().find(|(k, _)| k == key).unwrap();
        field.1 = Value::Length(mils);
        let done = board
            .editor
            .apply(0, &Edit::Rules { rules }, &Clipboard::default());
        if done.is_ok() {
            board.editor.undo().unwrap();
        }
        done.is_ok()
    };
    assert!(!set("Clearance", "GAP", -5.0));
    assert!(!set("Width", "MINLIMIT", 5000.0));
    assert!(set("Width", "MINLIMIT", 5.0));
    // Parts may overlap where the rules say so.
    assert!(set("ComponentClearance", "GAP", -100.0));
    assert!(streams(board.editor.to_bytes().unwrap()) == board.original);
}

#[test]
fn kinds_to_check_can_be_chosen() {
    let path = boards()
        .into_iter()
        .find(|p| p.ends_with("odrive/v3/PCB.PcbDoc"))
        .unwrap();
    let mut board = Tried::open(&path);
    let page = board.editor.pages()[0].clone();
    let checks = page.checks().unwrap();
    // As Altium has them for new boards.
    let has = |list: &[String], kind: &str| list.iter().any(|k| k == kind);
    assert!(has(&checks.online, "Clearance") && has(&checks.batch, "Clearance"));
    assert!(!has(&checks.online, "UnRoutedNet") && has(&checks.batch, "UnRoutedNet"));
    let holes = |page: &engine::Page, which| {
        let found = page.check_rule_set(which);
        found
            .iter()
            .filter(|v| v.rule == "HoleToHoleClearance")
            .count()
    };
    assert!(holes(&page, engine::RuleSet::Batch) > 200);

    let mut wanted = checks.clone();
    wanted.batch.retain(|k| k != "HoleToHoleClearance");
    let edit = Edit::Checks {
        checks: wanted.clone(),
    };
    board.editor.apply(0, &edit, &Clipboard::default()).unwrap();
    let page = board.editor.pages()[0].clone();
    assert_eq!(page.checks().unwrap(), wanted);
    assert_eq!(holes(&page, engine::RuleSet::Batch), 0);
    let changed = streams(board.editor.to_bytes().unwrap());
    let names = common::changed(&board.original, &changed);
    assert_eq!(names, ["/Design Rule Checker Options6/Data"]);
    // Kinds we don't know stay.
    let list = |streams: &common::Streams| {
        let bytes = &streams["/Design Rule Checker Options6/Data"];
        let text = String::from_utf8_lossy(bytes).into_owned();
        let text = text.split("|RULESETTOCHECK=").nth(1).unwrap().to_owned();
        text.split(['|', '\0']).next().unwrap().to_owned()
    };
    let (before, after) = (list(&board.original), list(&changed));
    assert_eq!(after, before.replace(",52,", ","));
    board.editor.undo().unwrap();
    assert!(streams(board.editor.to_bytes().unwrap()) == board.original);
}
