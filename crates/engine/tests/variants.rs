//! Variants of real projects: which parts they leave out, compared with the lists that Altium made for
//! them, and changing them in the project file.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::{
    Document, Fitting, OutputKind, Project, Variant, Variation, VariedParameter, bill_of_materials,
    compile,
};

fn corpus(name: &str) -> PathBuf {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let path = corpus.join(name);
    assert!(
        path.exists(),
        "{name} is missing: run scripts/fetch-corpus.sh"
    );
    path
}

const CAMERA: &str = "oak/DD2090FFC_DepthAI_4-camera_FFC";

fn camera() -> Project {
    Project::open(&corpus(&format!("{CAMERA}/PCB/DD2090.PrjPcb"))).unwrap()
}

fn variant<'a>(project: &'a Project, name: &str) -> &'a Variant {
    let mut all = project.variants.iter();
    all.find(|v| v.name == name).unwrap()
}

/// The first column of a list, after its titles.
fn designators(list: &str) -> BTreeSet<String> {
    let start = list.find("\"Designator\"").unwrap();
    let rows = list[start..].lines().skip(1);
    let names = rows.filter_map(|r| Some(r.strip_prefix('"')?.split_once('"')?.0.to_owned()));
    names.collect()
}

#[test]
fn parts_are_left_out_where_altium_left_them_out() {
    let project = camera();
    let names: Vec<_> = project.variants.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Production_BMI",
            "Production_BMO085",
            "Production_BMI_RVC3",
            "Production_BNO086_RVC3"
        ]
    );
    // The list for the only variant that still has the name it had then.
    let own = variant(&project, "Production_BMO085");
    let list = format!(
        "{CAMERA}/Docs/Assembly Outputs/Pick Place/Pick Place for DD2090_4CAM_FFC(Production_BMO085).csv"
    );
    let theirs = std::fs::read(corpus(&list)).unwrap();
    let theirs = designators(&String::from_utf8_lossy(&theirs));
    let board = Document::open(&corpus(&format!("{CAMERA}/PCB/DD2090_4CAM_FFC.PcbDoc"))).unwrap();
    let ours = |variant: Option<&Variant>| {
        let output = board.pages[0].output_of(OutputKind::Positions, variant);
        designators(&output.files[0].contents)
    };
    let (all, fitted) = (ours(None), ours(Some(own)));
    let left_out: BTreeSet<_> = all.difference(&fitted).cloned().collect();
    println!("{} of {} parts left out", left_out.len(), all.len());
    assert!(left_out.len() >= 15);
    let missing: Vec<_> = theirs.difference(&fitted).collect();
    let more: Vec<_> = fitted.difference(&theirs).collect();
    assert!(
        missing.is_empty() && more.is_empty(),
        "without {missing:?}, with {more:?}"
    );
}

/// Sheets and the board agree about what is left out.
#[test]
fn sheets_and_boards_leave_out_the_same() {
    let project = camera();
    let netlist = compile(&project, |p| Document::open(p).ok().map(Arc::new));
    let board = project
        .documents
        .iter()
        .find(|d| d.kind == Some(engine::Kind::Board))
        .unwrap();
    let board = Document::open(&board.path).unwrap();
    let page = &board.pages[0];
    for variant in &project.variants {
        let on_sheets: BTreeSet<_> = netlist
            .documents
            .iter()
            .flat_map(|(path, document)| {
                let left_out = engine::left_out(&netlist, variant, path);
                let names = left_out.into_iter();
                names
                    .map(|o| document.pages[0].objects[o as usize].name.clone())
                    .collect::<Vec<_>>()
            })
            .collect();
        let on_board = page.left_out(variant).into_iter();
        let on_board: BTreeSet<_> = on_board
            .map(|o| page.objects[o as usize].name.clone())
            .collect();
        let wanted = variant
            .variations
            .iter()
            .filter(|v| v.fitting == engine::Fitting::NotFitted);
        let wanted: BTreeSet<_> = wanted.map(|v| v.designator.clone()).collect();
        assert!(!wanted.is_empty());
        assert_eq!(on_sheets, wanted, "{}", variant.name);
        assert_eq!(on_board, wanted, "{}", variant.name);
    }
}

#[test]
fn every_part_is_listed_once() {
    let project = camera();
    let netlist = compile(&project, |p| Document::open(p).ok().map(Arc::new));
    let parts = engine::parts_of(&netlist);
    let names: BTreeSet<_> = parts.iter().map(|p| &p.designator).collect();
    assert_eq!((names.len(), parts.len()), (177, 177));
    // Each part that a variant names is among them, by its id.
    for variant in &project.variants {
        for varied in &variant.variations {
            let is_it = |p: &&engine::ListedPart| p.id == varied.id;
            assert_eq!(
                parts.iter().find(is_it).map(|p| &p.designator),
                Some(&varied.designator)
            );
        }
    }
}

fn listed(project: &Project, variant: Option<&Variant>) -> Vec<engine::BomLine> {
    let netlist = compile(project, |p| Document::open(p).ok().map(Arc::new));
    bill_of_materials(&netlist, variant)
}

#[test]
fn bills_follow_the_variant() {
    let project = camera();
    let own = variant(&project, "Production_BMO085");
    let names = |variant: Option<&Variant>| -> BTreeSet<String> {
        let lines = listed(&project, variant).into_iter();
        lines.flat_map(|l| l.designators).collect()
    };
    let (all, fitted) = (names(None), names(Some(own)));
    let gone: BTreeSet<_> = all.difference(&fitted).cloned().collect();
    let wanted = own
        .variations
        .iter()
        .filter(|v| v.fitting == Fitting::NotFitted);
    let wanted: BTreeSet<_> = wanted.map(|v| v.designator.clone()).collect();
    assert!(gone.is_subset(&wanted), "{gone:?}");
    assert!(gone.len() + 2 >= wanted.len(), "{gone:?} of {wanted:?}");

    // Alternate parts, with other values, for another voltage.
    let project = Project::open(&corpus("odrive/v3/two_ax_PCB.PrjPcb")).unwrap();
    let other = variant(&project, "48V");
    assert_eq!((other.variations.len(), other.parameters.len()), (45, 1762));
    assert!(
        other
            .variations
            .iter()
            .all(|v| v.fitting == Fitting::Alternate)
    );
    let line = |variant| {
        let lines = listed(&project, variant);
        let has = |l: &&engine::BomLine| l.designators.iter().any(|d| d == "C11");
        lines.iter().find(has).unwrap().clone()
    };
    let (usual, high) = (line(None), line(Some(other)));
    assert_eq!(high.comment, "120uF");
    assert_eq!(high.description, "CAP ALUM POLY HYB 120UF 50V SMD");
    assert_eq!(high.footprint, "CAP_ELEC_SIZE_G");
    assert_ne!(usual.description, high.description);
}

fn copy(name: &str, from: &Path) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("altidumb-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Copy.PrjPcb");
    std::fs::copy(from, &path).unwrap();
    path
}

fn lines(path: &Path) -> Vec<Vec<u8>> {
    let bytes = std::fs::read(path).unwrap();
    bytes
        .split_inclusive(|b| *b == b'\n')
        .map(<[u8]>::to_vec)
        .collect()
}

#[test]
fn variants_can_be_changed() {
    for (name, original) in [
        ("camera", corpus(&format!("{CAMERA}/PCB/DD2090.PrjPcb"))),
        ("odrive", corpus("odrive/v3/two_ax_PCB.PrjPcb")),
        ("lorabug", corpus("lorabug/LoRaBugBoard.PrjPcb")),
    ] {
        let path = copy(name, &original);
        let before = lines(&path);
        let project = Project::open(&path).unwrap();
        let mut variants = project.variants.clone();
        Project::save_variants(&path, &variants).unwrap();
        assert!(lines(&path) == before, "{name}: nothing changed");

        // One more, with a part left out and another value.
        let new = Variant {
            number: None,
            name: "Low Cost".to_owned(),
            variations: vec![Variation {
                designator: "R1".to_owned(),
                id: "\\ABCDEFGH".to_owned(),
                fitting: Fitting::NotFitted,
                rest: String::new(),
            }],
            parameters: vec![VariedParameter {
                designator: "C1".to_owned(),
                name: "Value".to_owned(),
                value: "1=2|3".to_owned(),
            }],
        };
        variants.push(new.clone());
        Project::save_variants(&path, &variants).unwrap();
        let now = Project::open(&path).unwrap();
        assert_eq!(now.variants.len(), variants.len(), "{name}");
        let last = now.variants.last().unwrap();
        assert_eq!(last.number, Some(variants.len()));
        assert_eq!((&last.name, &last.parameters), (&new.name, &new.parameters));
        assert_eq!(last.fitting("R1", ""), Fitting::NotFitted);
        assert_eq!(
            last.fitting("R9", "\\abcdefgh"),
            Fitting::NotFitted,
            "by its id"
        );
        // Everything else is there as before, in the same order.
        let after = lines(&path);
        let mut rest = after.iter();
        let kept = before.iter().all(|line| rest.any(|l| l == line));
        assert!(kept, "{name}: something else changed");
        assert_eq!(now.documents.len(), project.documents.len());
        assert_eq!(now.settings(), project.settings());

        // Without it, all is as it was.
        Project::save_variants(&path, &project.variants).unwrap();
        assert!(
            lines(&path) == before,
            "{name}: taking it away left something"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn a_change_touches_only_its_variant() {
    let original = corpus(&format!("{CAMERA}/PCB/DD2090.PrjPcb"));
    let path = copy("one", &original);
    let before = lines(&path);
    let mut variants = Project::open(&path).unwrap().variants;
    let first = variants[1].variations[0].designator.clone();
    variants[1].variations[0].fitting = Fitting::Fitted;
    Project::save_variants(&path, &variants).unwrap();
    let after = lines(&path);
    assert_eq!(before.len(), after.len());
    let different: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
    assert_eq!(different.len(), 1, "{different:?}");
    let now = Project::open(&path).unwrap().variants;
    assert_eq!(now[1].fitting(&first, ""), Fitting::Fitted);
    assert_eq!(now[0].fitting(&first, ""), Fitting::NotFitted);

    // Those after one that goes move up, or they would be lost.
    variants.remove(1);
    Project::save_variants(&path, &variants).unwrap();
    let now = Project::open(&path).unwrap().variants;
    let names: Vec<_> = now
        .iter()
        .map(|v| (v.number.unwrap(), v.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            (1, "Production_BMI"),
            (2, "Production_BMI_RVC3"),
            (3, "Production_BNO086_RVC3")
        ]
    );
    assert!(
        Project::save_variants(&path, &[Variant::default()]).is_err(),
        "without a name"
    );
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
