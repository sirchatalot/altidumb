//! What the engine says in English has to be in the list that the interface translates from.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use engine::{Document, Editor, Page, Project, check, compile, rule_kinds};

/// The texts of `ui/src/languages/engine.txt`, cut where something is filled in.
struct Known(Vec<Vec<String>>);

impl Known {
    fn read() -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/languages/engine.txt");
        let list = std::fs::read_to_string(path).unwrap();
        let texts = list
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'));
        let cut = |text: &str| {
            let parts = text.split('{').enumerate();
            let rest = |(i, part): (usize, &str)| match i {
                0 => part.to_owned(),
                _ => part
                    .split_once('}')
                    .expect("braces come in pairs")
                    .1
                    .to_owned(),
            };
            parts.map(rest).collect()
        };
        Self(texts.map(cut).collect())
    }

    fn has(&self, text: &str) -> bool {
        self.0.iter().any(|parts| fits(parts, text))
    }
}

fn fits(parts: &[String], text: &str) -> bool {
    let (first, others) = parts.split_first().unwrap();
    let Some((last, middle)) = others.split_last() else {
        return text == first;
    };
    let Some(mut rest) = text.strip_prefix(first.as_str()) else {
        return false;
    };
    for part in middle {
        let Some(at) = rest.find(part.as_str()) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last.as_str())
}

/// Sections whose rows are called what the file calls them: see `rowName` in `ui/src/language.ts`.
const FROM_FILES: [&str; 5] = [
    "Parameters",
    "Footprints",
    "Pins",
    "Sheet Entries",
    "Columns",
];

/// Labels and choices of all properties of some objects of each kind.
fn labels(page: &Page, found: &mut BTreeSet<String>) {
    let mut seen = std::collections::HashMap::new();
    let some = page.objects.iter().enumerate().filter(|(_, object)| {
        let number: &mut usize = seen.entry(object.kind).or_default();
        *number += 1;
        *number <= 12
    });
    let mut sections = page.own_properties();
    for (i, object) in some {
        found.insert(object.kind.to_owned());
        sections.extend(page.properties(i as u32));
    }
    for section in sections {
        for row in &section.rows {
            let choices = row.field.iter().flat_map(|f| &f.choices);
            // Notes are in the words of whoever wrote them. Layers and nets have names of their own, and so have the parts of a symbol, such as 1 of 2.
            if !matches!(&*row.name, "Layer" | "Net" | "Note Item") {
                found.extend(choices.map(|(_, name)| name.clone()));
            }
            if !FROM_FILES.contains(&&*section.title) {
                found.insert(row.name.clone());
            }
        }
        found.insert(section.title);
    }
}

fn missing(found: BTreeSet<String>, least: usize) {
    assert!(found.len() >= least, "only {} texts", found.len());
    let known = Known::read();
    let is_word = |text: &String| text.contains(|c: char| c.is_ascii_lowercase());
    let missing: Vec<_> = found
        .iter()
        .filter(|t| is_word(t) && !known.has(t))
        .collect();
    assert!(missing.is_empty(), "not in engine.txt: {missing:#?}");
}

/// Collects texts from sample files, several at once.
fn collect(
    files: &[PathBuf],
    from: impl Fn(&Path, &mut BTreeSet<String>) + Sync,
) -> BTreeSet<String> {
    let all = Mutex::new(BTreeSet::new());
    common::check_all(files, |path| {
        let mut own = BTreeSet::new();
        from(path, &mut own);
        all.lock().unwrap().extend(own);
        Ok(())
    });
    all.into_inner().unwrap()
}

#[test]
fn labels_of_properties() {
    let mut files = Vec::new();
    for (extension, most) in [
        ("SchDoc", 60),
        ("PcbDoc", 14),
        ("SchLib", 30),
        ("PcbLib", 20),
    ] {
        files.extend(common::libraries(extension).into_iter().take(most));
    }
    files.extend(common::files_in("more/draftsman", "PCBDwf"));
    let found = collect(&files, |path, found| {
        let document = Document::open(path).unwrap();
        document
            .pages
            .iter()
            .take(20)
            .for_each(|page| labels(page, found));
    });
    missing(found, 250);
}

#[test]
fn rules_and_reports() {
    let mut found = BTreeSet::new();
    for kind in rule_kinds() {
        found.extend([kind.label.to_owned(), kind.group.to_owned()]);
        for field in kind.fields {
            found.insert(field.label.to_owned());
            found.extend(field.choices.iter().map(|(_, name)| (*name).to_owned()));
        }
    }
    let boards: Vec<_> = common::libraries("PcbDoc").into_iter().take(14).collect();
    found.extend(collect(&boards, |path, found| {
        let document = Document::open(path).unwrap();
        let page = &document.pages[0];
        found.extend(page.check_rules().into_iter().map(|v| v.text));
        found.extend(
            page.facts()
                .into_iter()
                .flat_map(|(section, name, _)| [section.to_owned(), name.to_owned()]),
        );
        let ready = page.readiness();
        found.extend(
            ready
                .advice
                .into_iter()
                .flat_map(|a| [a.what.to_owned(), a.text]),
        );
        found.extend(ready.order.into_iter().map(|(name, _)| name.to_owned()));
    }));
    missing(found, 300);
}

#[test]
fn what_checks_find() {
    let projects = common::libraries("PrjPcb");
    let mut found = collect(&projects, |path, found| {
        let project = Project::open(path).unwrap();
        for level in project.settings().levels {
            found.extend([level.name.to_owned(), level.group.to_owned()]);
        }
        let netlist = compile(&project, |path| Document::open(path).ok().map(Arc::new));
        found.extend(
            check(&project.options, &netlist)
                .into_iter()
                .map(|v| v.text),
        );
    });
    let libraries: Vec<_> = ["SchLib", "PcbLib"]
        .iter()
        .flat_map(|e| common::libraries(e))
        .collect();
    found.extend(collect(&libraries, |path, found| {
        let (_, editor) = common::open(path);
        found.extend(editor.problems().into_iter().map(|(_, text)| text));
    }));
    missing(found, 100);
}

/// What a comparison says. Two boards that have nothing in common differ in nearly everything.
#[test]
fn differences() {
    let boards = common::libraries("PcbDoc");
    let mut found = BTreeSet::new();
    for pair in boards[..8].chunks(2) {
        let open = |path: &Path| {
            Editor::open(path, std::fs::read(path).unwrap())
                .unwrap()
                .unwrap()
        };
        let compared = engine::compare(&open(&pair[0]), &open(&pair[1])).unwrap();
        for difference in compared.differences {
            found.insert(difference.heading.to_owned());
            found.insert(difference.kind.to_owned());
            for detail in difference.details {
                found.insert(detail.name);
                found.extend(detail.part.map(|(kind, _)| kind));
            }
        }
    }
    missing(found, 40);
}

/// What `thiserror` writes for errors, which stands in the source.
#[test]
fn errors() {
    let mut found = BTreeSet::new();
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap_or_default();
            for (_, text) in source
                .match_indices("#[error(\"")
                .map(|(at, m)| source[at..].split_at(m.len()))
            {
                found.insert(text[..text.find("\")]").unwrap()].replace("{0:?}", "{0}"));
            }
        }
    }
    missing(found, 30);
}
