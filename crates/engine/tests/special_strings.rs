//! Special strings, custom project parameters, formulas, PCB silkscreen, and hierarchical BOM (#25).

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use engine::{
    Change, Clipboard, Document, Edit, Editor, FootprintLibraries, ItemKind, Motion, NewItem,
    OutputKind, Page, Project, Value, Wanted, bill_of_materials, compile, parts_of, special,
    wanted,
};

fn temp_folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("altidumb-special-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text_row(page: &Page, object: u32) -> String {
    for section in page.properties(object) {
        for row in section.rows {
            if row.name == "Text"
                && let Value::Text(text) = row.value
            {
                return text;
            }
        }
    }
    panic!("object {object} has no Text property");
}

fn words(page: &Page) -> Vec<String> {
    page.scene.words.iter().map(|w| w.text.clone()).collect()
}

/// Changing a custom project parameter updates both schematic template text and PCB silkscreen
/// (including 2D scene words and Gerber output) without editing either document, and preserves
/// every original expression on save and reopen.
#[test]
fn custom_project_parameters_update_sheet_and_pcb_silkscreen() {
    let dir = temp_folder("prj-sync");
    let project_path = dir.join("PowerMux.PrjPcb");
    let sheet_path = dir.join("Template.SchDoc");
    let board_path = dir.join("PowerMux.PcbDoc");
    let none = Clipboard::default();

    // Create schematic with custom project parameters, concatenation, formulas, and predefined strings.
    let mut sch = Editor::create(&sheet_path).unwrap();
    let sch_exprs = [
        "=BoardName",
        "=ProjectRev",
        "=HardwareId",
        "=BoardName + ' - ' + ProjectRev",
        "='v' + (RevMajor + 1) + '.' + RevMinor",
        "=UPPER(BoardName) + '_' + HardwareId",
        "=DocumentName",
        "=ProjectName",
        "=SheetNumber + ' of ' + SheetTotal",
    ];
    for (i, expr) in sch_exprs.iter().enumerate() {
        let item = NewItem {
            kind: ItemKind::Text,
            points: vec![[500.0, 2000.0 - i as f64 * 120.0]],
            motions: Vec::new(),
            fields: vec![("Text".into(), Value::Text((*expr).into()))],
        };
        sch.apply(0, &Edit::Place { item }, &none).unwrap();
    }
    sch.save(Some(&sheet_path)).unwrap();
    let sch_bytes_initial = std::fs::read(&sheet_path).unwrap();

    // Create board with Top Overlay (layer 33) silkscreen special strings: user-defined names
    // alongside built-in PCB strings.
    let mut pcb = Editor::create(&board_path).unwrap();
    let pcb_exprs = [
        ".BoardName",
        ".ProjectRev",
        ".HardwareId",
        "=ProjectRev",
        "'.BoardName' '.ProjectRev' ('.HardwareId')",
        ".Pcb_File_Name_No_Path",
        ".Pcb_File_Name_No_Ext",
        ".Layer_Name",
        ".Component_Count",
    ];
    for (i, expr) in pcb_exprs.iter().enumerate() {
        let item = NewItem {
            kind: ItemKind::PcbText,
            points: vec![[500.0, 2500.0 - i as f64 * 150.0]],
            motions: Vec::new(),
            fields: vec![
                ("Text".into(), Value::Text((*expr).into())),
                ("Layer".into(), Value::Choice(33)), // Top Overlay
            ],
        };
        pcb.apply(0, &Edit::Place { item }, &none).unwrap();
    }
    pcb.save(Some(&board_path)).unwrap();
    let pcb_bytes_initial = std::fs::read(&board_path).unwrap();

    // Write project file with central parameters.
    let prj_text = "[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\n\r\n\
                    [Document1]\r\nDocumentPath=Template.SchDoc\r\n\r\n\
                    [Document2]\r\nDocumentPath=PowerMux.PcbDoc\r\n\r\n\
                    [Parameter1]\r\nName=BoardName\r\nValue=PowerMux\r\n\r\n\
                    [Parameter2]\r\nName=ProjectRev\r\nValue=Rev1\r\n\r\n\
                    [Parameter3]\r\nName=HardwareId\r\nValue=HW-42\r\n\r\n\
                    [Parameter4]\r\nName=RevMajor\r\nValue=1\r\n\r\n\
                    [Parameter5]\r\nName=RevMinor\r\nValue=3\r\n";
    std::fs::write(&project_path, prj_text).unwrap();

    // Open both documents via Document::open and Editor::open: both discover the owning .PrjPcb.
    let sch_doc = Document::open(&sheet_path).unwrap();
    let pcb_doc = Document::open(&board_path).unwrap();
    let sch_page = &sch_doc.pages[0];
    let pcb_page = &pcb_doc.pages[0];

    let sch_texts: Vec<(String, String)> = sch_page
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.kind == "Text String")
        .map(|(i, o)| (text_row(sch_page, i as u32), o.name.clone()))
        .collect();
    assert_eq!(sch_texts.len(), sch_exprs.len());
    assert_eq!(
        sch_texts,
        vec![
            ("=BoardName".into(), "PowerMux".into()),
            ("=ProjectRev".into(), "Rev1".into()),
            ("=HardwareId".into(), "HW-42".into()),
            (
                "=BoardName + ' - ' + ProjectRev".into(),
                "PowerMux - Rev1".into()
            ),
            (
                "='v' + (RevMajor + 1) + '.' + RevMinor".into(),
                "v2.3".into()
            ),
            (
                "=UPPER(BoardName) + '_' + HardwareId".into(),
                "POWERMUX_HW-42".into()
            ),
            ("=DocumentName".into(), "Template.SchDoc".into()),
            ("=ProjectName".into(), "PowerMux.PrjPcb".into()),
            ("=SheetNumber + ' of ' + SheetTotal".into(), "1 of 1".into()),
        ]
    );
    let sch_words = words(sch_page);
    for expected in [
        "PowerMux",
        "Rev1",
        "HW-42",
        "PowerMux - Rev1",
        "v2.3",
        "POWERMUX_HW-42",
        "Template.SchDoc",
        "PowerMux.PrjPcb",
        "1 of 1",
    ] {
        assert!(
            sch_words.iter().any(|w| w == expected),
            "schematic scene missing drawn word {expected:?}: {sch_words:?}"
        );
    }

    let pcb_texts: Vec<(String, String)> = pcb_page
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.kind == "Text")
        .map(|(i, o)| (text_row(pcb_page, i as u32), o.name.clone()))
        .collect();
    assert_eq!(pcb_texts.len(), pcb_exprs.len());
    assert_eq!(
        pcb_texts,
        vec![
            (".BoardName".into(), "PowerMux".into()),
            (".ProjectRev".into(), "Rev1".into()),
            (".HardwareId".into(), "HW-42".into()),
            ("=ProjectRev".into(), "Rev1".into()),
            (
                "'.BoardName' '.ProjectRev' ('.HardwareId')".into(),
                "PowerMux Rev1 (HW-42)".into()
            ),
            (".Pcb_File_Name_No_Path".into(), "PowerMux.PcbDoc".into()),
            (".Pcb_File_Name_No_Ext".into(), "PowerMux".into()),
            (".Layer_Name".into(), "Top Overlay".into()),
            (".Component_Count".into(), "0".into()),
        ]
    );
    let pcb_words = words(pcb_page);
    for expected in [
        "PowerMux",
        "Rev1",
        "HW-42",
        "PowerMux Rev1 (HW-42)",
        "PowerMux.PcbDoc",
        "Top Overlay",
    ] {
        assert!(
            pcb_words.iter().any(|w| w == expected),
            "PCB scene missing drawn word {expected:?}: {pcb_words:?}"
        );
    }

    let gerber_before = pcb_page
        .output(OutputKind::Gerbers)
        .files
        .into_iter()
        .find(|f| f.ending == "_Legend_Top.gbr")
        .unwrap()
        .contents;

    // Keep open Editor instances for both documents, update project parameters centrally,
    // and verify live set_context updates both without editing or modifying either document!
    let mut sch_editor = Editor::open(&sheet_path, std::fs::read(&sheet_path).unwrap())
        .unwrap()
        .unwrap();
    let mut pcb_editor = Editor::open(&board_path, std::fs::read(&board_path).unwrap())
        .unwrap()
        .unwrap();

    let project = Project::open(&project_path).unwrap();
    let mut settings = project.settings();
    for (name, value) in &mut settings.parameters {
        if name == "ProjectRev" {
            *value = "Rev2027".into();
        } else if name == "HardwareId" {
            *value = "HW-99".into();
        }
    }
    Project::save_settings(&project_path, &settings).unwrap();
    let updated_project = Project::open(&project_path).unwrap();

    sch_editor
        .set_context(special::Context::from_project(
            &sheet_path,
            &updated_project,
        ))
        .unwrap();
    pcb_editor
        .set_context(special::Context::from_project(
            &board_path,
            &updated_project,
        ))
        .unwrap();
    assert!(!sch_editor.is_modified());
    assert!(!pcb_editor.is_modified());

    assert!(words(&sch_editor.pages()[0]).contains(&"Rev2027".to_owned()));
    assert!(words(&sch_editor.pages()[0]).contains(&"PowerMux - Rev2027".to_owned()));
    assert!(words(&sch_editor.pages()[0]).contains(&"POWERMUX_HW-99".to_owned()));
    assert!(words(&pcb_editor.pages()[0]).contains(&"Rev2027".to_owned()));
    assert!(words(&pcb_editor.pages()[0]).contains(&"PowerMux Rev2027 (HW-99)".to_owned()));

    // Neither document file was touched on disk by the project parameter update.
    assert_eq!(std::fs::read(&sheet_path).unwrap(), sch_bytes_initial);
    assert_eq!(std::fs::read(&board_path).unwrap(), pcb_bytes_initial);

    // Gerber silkscreen output reflects the updated revision string!
    let gerber_after = pcb_editor.pages()[0]
        .output(OutputKind::Gerbers)
        .files
        .into_iter()
        .find(|f| f.ending == "_Legend_Top.gbr")
        .unwrap()
        .contents;
    assert_ne!(gerber_before, gerber_after);

    // Save and reopen both documents: original expressions stay intact, new values still resolve.
    sch_editor.save(None).unwrap();
    pcb_editor.save(None).unwrap();
    let sch_reopened = Document::open(&sheet_path).unwrap();
    let pcb_reopened = Document::open(&board_path).unwrap();
    let sch_reopened_texts: Vec<(String, String)> = sch_reopened.pages[0]
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.kind == "Text String")
        .map(|(i, o)| (text_row(&sch_reopened.pages[0], i as u32), o.name.clone()))
        .collect();
    assert!(sch_reopened_texts.contains(&("=ProjectRev".into(), "Rev2027".into())));
    assert!(sch_reopened_texts.contains(&("=HardwareId".into(), "HW-99".into())));
    let pcb_reopened_texts: Vec<(String, String)> = pcb_reopened.pages[0]
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.kind == "Text")
        .map(|(i, o)| (text_row(&pcb_reopened.pages[0], i as u32), o.name.clone()))
        .collect();
    assert!(pcb_reopened_texts.contains(&(".ProjectRev".into(), "Rev2027".into())));
    assert!(
        pcb_reopened_texts.contains(&(".Pcb_File_Name_No_Path".into(), "PowerMux.PcbDoc".into()))
    );
    assert!(pcb_reopened_texts.contains(&(
        "'.BoardName' '.ProjectRev' ('.HardwareId')".into(),
        "PowerMux Rev2027 (HW-99)".into()
    )));

    std::fs::remove_dir_all(dir).unwrap();
}

/// The picture of what is dragged on a sheet is kept for the next drag. It shows the project that is open now, not the
/// one that was open when it was made.
#[test]
fn dragged_texts_show_the_parameters_of_the_open_project() {
    let dir = temp_folder("drag");
    let path = dir.join("Main.SchDoc");
    let none = Clipboard::default();
    let mut sheet = Editor::create(&path).unwrap();
    let item = NewItem {
        kind: ItemKind::Text,
        points: vec![[500.0, 500.0]],
        motions: Vec::new(),
        fields: vec![("Text".into(), Value::Text("=Rev".into()))],
    };
    let placed = sheet.apply(0, &Edit::Place { item }, &none).unwrap();
    let text = placed.objects[0];
    let drag = Edit::Transform {
        objects: vec![text],
        motions: vec![Motion::Move { by: [0.0, 0.0] }],
        keep: true,
        side: false,
    };
    let drawn = |scene: &scene::Scene| -> Vec<scene::Shape> {
        let shapes = scene.layers.iter().flat_map(|l| &l.shapes);
        shapes.filter(|s| s.object == text).copied().collect()
    };
    let pictures = ["OLD", "NEW"].map(|rev| {
        let project = dir.join(format!("{rev}.PrjPcb"));
        let lines = format!(
            "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=Main.SchDoc\r\n\r\n\
             [Parameter1]\r\nName=Rev\r\nValue={rev}\r\n"
        );
        std::fs::write(&project, lines).unwrap();
        let project = Project::open(&project).unwrap();
        let context = special::Context::from_project(&path, &project);
        sheet.set_context(context).unwrap();
        assert!(words(&sheet.pages()[0]).contains(&rev.to_owned()));
        let dragged = drawn(&sheet.preview(0, &drag, &none).unwrap().scene);
        assert!(dragged == drawn(&sheet.pages()[0].scene), "{rev}");
        dragged
    });
    assert!(!pictures[0].is_empty() && pictures[0] != pictures[1]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Four sheet symbol instances of one child sheet each pass their own `C_BST` parameter, giving
/// four different `C_BST` values in the compiled BOM, parts list, and board synchronization.
#[test]
fn four_sheet_instances_give_four_c_bst_values_in_bom() {
    let dir = temp_folder("c-bst");
    let project_path = dir.join("QuadBuck.PrjPcb");
    let top_path = dir.join("Top.SchDoc");
    let child_path = dir.join("Buck.SchDoc");
    let none = Clipboard::default();

    // Build a minimal symbol library containing one capacitor part, place it on Buck.SchDoc,
    // and wire its Value/Comment/Description/C_BST parameters to `=C_BST`.
    let lib_path = dir.join("Parts.SchLib");
    let mut lib = Editor::create(&lib_path).unwrap();
    lib.apply(0, &Edit::Rename { name: "CAP".into() }, &none)
        .unwrap();
    let cap_part = lib.library_part(0).unwrap();

    let mut child = Editor::create(&child_path).unwrap();
    let placed = child
        .apply(
            0,
            &Edit::PlacePart {
                part: 1,
                motions: vec![engine::Motion::Move {
                    by: [1000.0, 1000.0],
                }],
                fields: Vec::new(),
            },
            &cap_part,
        )
        .unwrap();
    let comp = placed.objects[0];
    // Find Designator, Comment, and Component Description on the placed part.
    let set_text =
        |editor: &mut Editor, object: u32, record: Option<u32>, key: &str, text: &str| {
            editor
                .apply(
                    0,
                    &Edit::Set {
                        objects: vec![object],
                        record,
                        key: key.into(),
                        value: Value::Text(text.into()),
                    },
                    &none,
                )
                .unwrap();
        };
    let (des_rec, comment_rec) = {
        let page = &child.pages()[0];
        let sections = page.properties(comp);
        let find_rec = |name: &str| {
            sections
                .iter()
                .flat_map(|s| &s.rows)
                .find(|r| r.name == name)
                .and_then(|r| r.field.as_ref()?.record)
        };
        (find_rec("Designator"), find_rec("Comment"))
    };
    set_text(&mut child, comp, des_rec, "Text", "C1");
    set_text(&mut child, comp, comment_rec, "Text", "=Value");
    set_text(
        &mut child,
        comp,
        None,
        "ComponentDescription",
        "='Bootstrap ' + C_BST",
    );
    // Add `Value = =C_BST` and self-inheriting `C_BST = =C_BST`.
    for (name, value) in [("Value", "=C_BST"), ("C_BST", "=C_BST")] {
        let part_obj = child.pages()[0].find("Part", "C1").unwrap();
        child
            .apply(
                0,
                &Edit::AddParameter {
                    object: Some(part_obj),
                    name: name.into(),
                    value: value.into(),
                },
                &none,
            )
            .unwrap();
    }
    child.save(Some(&child_path)).unwrap();

    // Create Top.SchDoc with four separate sheet symbols referencing Buck.SchDoc,
    // each defining its own `C_BST` value.
    let mut top = Editor::create(&top_path).unwrap();
    let expected = [
        ("CH1", "100nF"),
        ("CH2", "220nF"),
        ("CH3", "470nF"),
        ("CH4", "1uF"),
    ];
    for (idx, (room, cap_val)) in expected.iter().enumerate() {
        let placed = top
            .apply(
                0,
                &Edit::PlaceSheetSymbol {
                    file: "Buck.SchDoc".into(),
                    name: (*room).into(),
                    ports: Vec::new(),
                    motions: vec![engine::Motion::Move {
                        by: [500.0 + idx as f64 * 1500.0, 2000.0],
                    }],
                },
                &none,
            )
            .unwrap();
        let sym = placed.objects[0];
        top.apply(
            0,
            &Edit::AddParameter {
                object: Some(sym),
                name: "C_BST".into(),
                value: (*cap_val).into(),
            },
            &none,
        )
        .unwrap();
    }
    top.save(Some(&top_path)).unwrap();

    let prj_text = "[Design]\r\nVersion=1.0\r\nHierarchyMode=2\r\n\r\n\
                    [Document1]\r\nDocumentPath=Top.SchDoc\r\n\r\n\
                    [Document2]\r\nDocumentPath=Buck.SchDoc\r\n";
    std::fs::write(&project_path, prj_text).unwrap();

    let project = Project::open(&project_path).unwrap();
    let netlist = compile(&project, |p| Document::open(p).ok().map(Arc::new));
    assert_eq!(netlist.parts.len(), 4);

    let bom = bill_of_materials(&netlist, None);
    assert_eq!(bom.len(), 4, "expected 4 distinct BOM rows: {bom:#?}");
    let mut values: Vec<_> = bom
        .iter()
        .map(|l| {
            (
                l.comment.as_str(),
                l.value.as_str(),
                l.description.as_str(),
                l.quantity,
            )
        })
        .collect();
    values.sort();
    assert_eq!(
        values,
        vec![
            ("100nF", "100nF", "Bootstrap 100nF", 1),
            ("1uF", "1uF", "Bootstrap 1uF", 1),
            ("220nF", "220nF", "Bootstrap 220nF", 1),
            ("470nF", "470nF", "Bootstrap 470nF", 1),
        ]
    );

    // Every listed part carries its own resolved C_BST value.
    let listed = parts_of(&netlist);
    assert_eq!(listed.len(), 4);
    let mut c_bst_values: Vec<_> = listed
        .iter()
        .map(|p| {
            p.parameters
                .iter()
                .find(|(k, _)| k == "C_BST")
                .unwrap()
                .1
                .as_str()
        })
        .collect();
    c_bst_values.sort();
    assert_eq!(c_bst_values, vec!["100nF", "1uF", "220nF", "470nF"]);

    // Also test a single `Repeat(CH,1,4)` sheet symbol using a formula with `ChannelIndex`.
    let repeat_top_path = dir.join("TopRepeat.SchDoc");
    let mut repeat_top = Editor::create(&repeat_top_path).unwrap();
    let placed = repeat_top
        .apply(
            0,
            &Edit::PlaceSheetSymbol {
                file: "Buck.SchDoc".into(),
                name: "Repeat(CH,1,4)".into(),
                ports: Vec::new(),
                motions: vec![engine::Motion::Move {
                    by: [1000.0, 2000.0],
                }],
            },
            &none,
        )
        .unwrap();
    repeat_top
        .apply(
            0,
            &Edit::AddParameter {
                object: Some(placed.objects[0]),
                name: "C_BST".into(),
                value: "=IF(ChannelIndex = 1, '100nF', IF(ChannelIndex = 2, '220nF', IF(ChannelIndex = 3, '470nF', '1uF')))".into(),
            },
            &none,
        )
        .unwrap();
    repeat_top.save(Some(&repeat_top_path)).unwrap();

    let repeat_prj_path = dir.join("RepeatBuck.PrjPcb");
    let repeat_prj = "[Design]\r\nVersion=1.0\r\nHierarchyMode=2\r\n\r\n\
                      [Document1]\r\nDocumentPath=TopRepeat.SchDoc\r\n\r\n\
                      [Document2]\r\nDocumentPath=Buck.SchDoc\r\n";
    std::fs::write(&repeat_prj_path, repeat_prj).unwrap();
    let repeat_project = Project::open(&repeat_prj_path).unwrap();
    let repeat_netlist = compile(&repeat_project, |p| Document::open(p).ok().map(Arc::new));
    let repeat_bom = bill_of_materials(&repeat_netlist, None);
    assert_eq!(repeat_bom.len(), 4, "Repeat() BOM: {repeat_bom:#?}");
    let mut repeat_vals: Vec<_> = repeat_bom.iter().map(|l| l.value.as_str()).collect();
    repeat_vals.sort();
    assert_eq!(repeat_vals, vec!["100nF", "1uF", "220nF", "470nF"]);

    // Board synchronization (`wanted`) gets all four resolved comments for the 4 channels too.
    let synced = wanted(&repeat_project.options, &repeat_netlist);
    let mut synced_comments: Vec<_> = synced.iter().map(|w| w.comment.as_str()).collect();
    synced_comments.sort();
    assert_eq!(synced_comments, vec!["100nF", "1uF", "220nF", "470nF"]);

    std::fs::remove_dir_all(dir).unwrap();
}

/// The texts of an object that can be changed: how they are called, what is shown, and the edit for another one.
fn text_fields(page: &Page, object: u32) -> Vec<(String, String, impl Fn(&str) -> Edit + use<>)> {
    let rows = page.properties(object).into_iter().flat_map(|s| s.rows);
    let texts = rows.filter_map(|row| match (row.value, row.field) {
        (Value::Text(text), Some(field)) => Some((row.name, text, field)),
        _ => None,
    });
    let with_edit = texts.map(move |(name, text, field)| {
        let edit = move |text: &str| Edit::Set {
            objects: vec![object],
            record: field.record,
            key: field.key.clone(),
            value: Value::Text(text.to_owned()),
        };
        (name, text, edit)
    });
    with_edit.collect()
}

/// A field shows what it changes. If it showed what an expression stands for, leaving the field would put that in
/// the file in place of the expression.
#[test]
fn parameters_of_parts_keep_their_expressions() {
    let none = Clipboard::default();
    let mut lib = Editor::create(&PathBuf::from("Parts.SchLib")).unwrap();
    lib.apply(0, &Edit::Rename { name: "CAP".into() }, &none)
        .unwrap();
    let part = lib.library_part(0).unwrap();
    let mut sheet = Editor::create(&PathBuf::from("Sheet.SchDoc")).unwrap();
    let place = Edit::PlacePart {
        part: 1,
        motions: Vec::new(),
        fields: Vec::new(),
    };
    let object = sheet.apply(0, &place, &part).unwrap().objects[0];
    let parameters = [
        ("Value", "=C_BST"),
        ("C_BST", "220nF"),
        ("Rating", "=C_BST + ' ' + Voltage"),
        ("Voltage", "50V"),
    ];
    for (name, value) in parameters {
        let edit = Edit::AddParameter {
            object: Some(object),
            name: name.into(),
            value: value.into(),
        };
        sheet.apply(0, &edit, &none).unwrap();
    }
    let shown = |sheet: &Editor| -> Vec<(String, String)> {
        let fields = text_fields(&sheet.pages()[0], object).into_iter();
        let fields = fields.map(|(name, text, _)| (name, text));
        fields
            .filter(|(name, _)| parameters.iter().any(|(n, _)| n == name))
            .collect()
    };
    let expected = parameters.map(|(name, value)| (name.to_owned(), value.to_owned()));
    assert_eq!(shown(&sheet), expected);

    // Another value changes only its own parameter, and the others go by it.
    let (_, _, edit) = text_fields(&sheet.pages()[0], object)
        .into_iter()
        .find(|(name, ..)| name == "C_BST")
        .unwrap();
    sheet.apply(0, &edit("470nF"), &none).unwrap();
    let mut changed = expected;
    changed[1].1 = "470nF".to_owned();
    assert_eq!(shown(&sheet), changed);
}

/// Texts in footprints that say `.Designator` and `.Comment` show what their part is called and says on the board, also
/// if Update PCB has just added it, and if it was renamed there.
#[test]
fn overlay_texts_say_what_their_part_is_called() {
    let dir = temp_folder("overlay");
    let none = Clipboard::default();
    let path = dir.join("Parts.PcbLib");
    let mut library = Editor::create(&path).unwrap();
    let rename = Edit::Rename { name: "CAP".into() };
    library.apply(0, &rename, &none).unwrap();
    for (i, text) in [".Designator", ".Comment", "'.Designator' = '.Comment'"]
        .into_iter()
        .enumerate()
    {
        let item = NewItem {
            kind: ItemKind::PcbText,
            points: vec![[0.0, 100.0 * i as f64]],
            motions: Vec::new(),
            fields: vec![
                ("Text".into(), Value::Text(text.into())),
                ("Layer".into(), Value::Choice(33)), // Top Overlay
            ],
        };
        library.apply(0, &Edit::Place { item }, &none).unwrap();
    }
    library.save(Some(&path)).unwrap();

    let mut board = Editor::create(&dir.join("New.PcbDoc")).unwrap();
    let mut footprints = FootprintLibraries::new([path]);
    let parts = [("C1", "220nF"), ("C2", ""), ("C3", "1uF")];
    let changes = parts.map(|(designator, comment)| Change::AddComponent {
        wanted: Box::new(Wanted {
            designator: designator.into(),
            id: format!("\\{designator}"),
            comment: comment.into(),
            footprint: "CAP".into(),
            ..Wanted::default()
        }),
    });
    let found = parts.map(|_| Some(footprints.find("CAP", "").unwrap()));
    let clipboard = Clipboard::with_footprints(found.into());
    let changes = changes.into();
    board
        .apply(0, &Edit::Synchronize { changes }, &clipboard)
        .unwrap();
    // The texts of a part, by the text in its footprint.
    let shown = |board: &Editor, part: &str| -> Vec<String> {
        let page = &board.pages()[0];
        let part = page.find("Component", part).unwrap();
        let own = page.objects.iter().enumerate();
        let own = own.filter(|(_, o)| o.kind == "Text" && o.owner == Some(part));
        let mut texts: Vec<_> = own
            .map(|(i, o)| (text_row(page, i as u32), o.name.clone()))
            .collect();
        texts.sort();
        assert!(
            texts
                .iter()
                .all(|(_, text)| words(page).contains(text) || text.is_empty())
        );
        texts.into_iter().map(|(_, text)| text).collect()
    };
    assert_eq!(shown(&board, "C1"), ["C1 = 220nF", "220nF", "C1"]);
    assert_eq!(shown(&board, "C2"), ["C2 = ", "", "C2"]);
    assert_eq!(shown(&board, "C3"), ["C3 = 1uF", "1uF", "C3"]);

    // Other names and comments show at once, also in the files for the manufacturer.
    let legend = |board: &Editor| {
        let files = board.pages()[0].output(OutputKind::Gerbers).files;
        let own = files.into_iter().find(|f| f.ending == "_Legend_Top.gbr");
        own.unwrap().contents
    };
    let original = common::streams(board.to_bytes().unwrap());
    let mut before = legend(&board);
    for (kind, from, to) in [("Designator", "C1", "C101"), ("Comment", "220nF", "330nF")] {
        let page = board.pages()[0].clone();
        let object = page.find(kind, from).unwrap();
        let (.., edit) = text_fields(&page, object)
            .into_iter()
            .find(|(name, ..)| name == "Text")
            .unwrap();
        board.apply(0, &edit(to), &none).unwrap();
        let after = legend(&board);
        assert!(before != after, "{kind}");
        before = after;
    }
    assert_eq!(shown(&board, "C101"), ["C101 = 330nF", "330nF", "C101"]);
    board.undo().unwrap();
    board.undo().unwrap();
    assert!(common::streams(board.to_bytes().unwrap()) == original);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The same in the samples: many have designators in the middle of their parts, for assembly drawings.
#[test]
fn designators_in_footprints_are_those_of_the_board() {
    let counts = [const { std::sync::atomic::AtomicUsize::new(0) }; 2];
    let count = |i: usize| counts[i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    common::for_each("PcbDoc", |path| {
        let (bytes, mut board) = common::open(path);
        let page = board.pages()[0].clone();
        // The text in the footprint, and the component.
        let texts = common::objects(&page, "Text").into_iter();
        let is_name = |&t: &u32| text_row(&page, t).trim().trim_matches('\'') == ".Designator";
        let texts = texts.filter(is_name);
        let texts = texts.filter_map(|t| Some((t, page.objects[t as usize].owner?)));
        let texts: Vec<_> = texts.collect();
        for (text, owner) in &texts {
            let (text, owner) = (
                &page.objects[*text as usize],
                &page.objects[*owner as usize],
            );
            if text.name != owner.name {
                return Err(format!("{} is called {}", owner.name, text.name));
            }
            count(0);
        }
        // One of them gets another name.
        let Some((text, owner)) = texts.first() else {
            return Ok(());
        };
        let names = common::objects(&page, "Designator").into_iter();
        let mut names = names.filter(|&n| page.objects[n as usize].owner == Some(*owner));
        let Some(name) = names.next() else {
            return Ok(());
        };
        let fields = text_fields(&page, name).into_iter();
        let Some((.., edit)) = fields.into_iter().find(|(name, ..)| name == "Text") else {
            return Ok(());
        };
        let rename = board.apply(0, &edit("NEW1"), &Clipboard::default());
        rename.map_err(|e| e.to_string())?;
        let now = &board.pages()[0].objects[*text as usize].name;
        if now != "NEW1" {
            return Err(format!("after a new name it is still {now}"));
        }
        count(1);
        board.undo().unwrap();
        match common::streams(board.to_bytes().unwrap()) == common::streams(bytes) {
            true => Ok(()),
            false => Err("undo left something".into()),
        }
    });
    let [texts, renamed] = counts.map(|c| c.into_inner());
    println!("{texts} texts, {renamed} boards with a new name");
    assert!(texts > 300 && renamed > 5, "{texts} {renamed}");
}

/// A drawing of a sheet shows what its sheet symbol says, as the bill of materials does. If the sheet is used several
/// times, it shows only what all uses have in common.
#[test]
fn sheets_show_the_values_of_their_sheet_symbols() {
    let dir = temp_folder("above");
    let none = Clipboard::default();
    // Parameters of the sheet itself, which the program can't add yet.
    let give = |file: &str, values: &[(&str, &str)]| {
        let path = dir.join(file);
        let mut package = altium_io::Package::open(std::fs::read(&path).unwrap()).unwrap();
        let mut stream = package.contents().streams["/FileHeader"].clone();
        for (name, value) in values {
            let record = format!("|RECORD=41|OwnerPartId=-1|IsHidden=T|Text={value}|Name={name}\0");
            stream.extend((record.len() as u32).to_le_bytes());
            stream.extend(record.as_bytes());
        }
        package.put("/FileHeader", Some(stream));
        std::fs::write(&path, package.save().unwrap()).unwrap();
    };
    // The sheet at the bottom shows all of them. Its own parameters lose against those of its symbol.
    let names = ["Rail", "Gain", "Customer", "Own", "RoomName", "SheetNumber"];
    let mut below = Editor::create(&dir.join("Below.SchDoc")).unwrap();
    let text = names.map(|name| format!("{name} + ';'")).join(" + ");
    let item = NewItem {
        kind: ItemKind::Text,
        points: vec![[500.0, 500.0]],
        motions: Vec::new(),
        fields: vec![("Text".into(), Value::Text(format!("={text}")))],
    };
    below.apply(0, &Edit::Place { item }, &none).unwrap();
    below.save(Some(&dir.join("Below.SchDoc"))).unwrap();
    give(
        "Below.SchDoc",
        &[("Gain", "1"), ("Own", "mine"), ("SheetNumber", "*")],
    );

    // Each sheet symbol has a file, a name, and parameters.
    type Symbol<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);
    let sheet = |file: &str, own: &[(&str, &str)], symbols: &[Symbol]| {
        let mut sheet = Editor::create(&dir.join(file)).unwrap();
        for (i, (file, name, values)) in symbols.iter().enumerate() {
            let edit = Edit::PlaceSheetSymbol {
                file: (*file).into(),
                name: (*name).into(),
                ports: Vec::new(),
                motions: vec![Motion::Move {
                    by: [1000.0 + 1500.0 * i as f64, 3000.0],
                }],
            };
            sheet.apply(0, &edit, &none).unwrap();
            for (name, value) in *values {
                // The newest symbol. Object numbers change with each edit.
                let page = &sheet.pages()[0];
                let is_symbol = |o: &&engine::Object| o.kind == "Sheet Symbol";
                let last = page.objects.iter().filter(is_symbol).count() - 1;
                let all = page.objects.iter().zip(0..);
                let mut all = all.filter(|(o, _)| is_symbol(o));
                let (_, symbol) = all.nth(last).unwrap();
                let edit = Edit::AddParameter {
                    object: Some(symbol),
                    name: (*name).into(),
                    value: (*value).into(),
                };
                sheet.apply(0, &edit, &none).unwrap();
            }
        }
        sheet.save(Some(&dir.join(file))).unwrap();
        give(file, own);
    };
    let project = |name: &str, sheets: &[&str]| {
        let mut text = "[Design]\r\nVersion=1.0\r\nHierarchyMode=2\r\n\r\n".to_owned();
        for (i, sheet) in sheets.iter().enumerate() {
            text += &format!("[Document{}]\r\nDocumentPath={sheet}\r\n\r\n", i + 1);
        }
        text += "[Parameter1]\r\nName=Customer\r\nValue=Nobody\r\n";
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        Project::open(&path).unwrap()
    };
    let shown = |project: &Project| {
        let path = dir.join("Below.SchDoc");
        let mut editor = Editor::open(&path, std::fs::read(&path).unwrap())
            .unwrap()
            .unwrap();
        let context = special::Context::from_project(&path, project);
        editor.set_context(context).unwrap();
        let words = words(&editor.pages()[0]);
        let found = words.iter().find(|w| w.contains(';'));
        found.unwrap_or_else(|| panic!("{words:?}")).clone()
    };
    // What the compiled project has for the same text.
    let compiled = |project: &Project| {
        let netlist = compile(project, |p| Document::open(p).ok().map(Arc::new));
        let below =
            |s: &engine::SheetInstance| netlist.documents[s.document].0.ends_with("Below.SchDoc");
        let uses = (0..netlist.sheets.len()).filter(|i| below(&netlist.sheets[*i]));
        let texts = uses.map(|i| {
            let scope = netlist.scope_for(i, None);
            scope.resolve_schematic(&format!("={text}"), None)
        });
        texts.collect::<Vec<_>>()
    };

    // Through a sheet in between. Formulas can use what comes from further up.
    let gain: Symbol = (
        "Below.SchDoc",
        "Amp",
        &[("Gain", "=Factor + 1"), ("Rail", "=Rail")],
    );
    sheet(
        "Middle.SchDoc",
        &[("Customer", "Somebody"), ("SheetNumber", "7")],
        &[gain],
    );
    let middle: Symbol = ("Middle.SchDoc", "Mid", &[("Factor", "4"), ("Rail", "3V3")]);
    sheet("Top.SchDoc", &[], &[middle]);
    let one = project(
        "One.PrjPcb",
        &["Top.SchDoc", "Middle.SchDoc", "Below.SchDoc"],
    );
    assert_eq!(shown(&one), "3V3;5;Somebody;mine;Amp;3;");
    assert_eq!(compiled(&one), [shown(&one)]);

    // Used twice, with something that differs and something that doesn't.
    let left: Symbol = ("Below.SchDoc", "Left", &[("Rail", "5V"), ("Gain", "2")]);
    let right: Symbol = ("below.schdoc", "Right", &[("Rail", "5V"), ("Gain", "3")]);
    sheet("Twice.SchDoc", &[], &[left, right]);
    let twice = project("Twice.PrjPcb", &["Twice.SchDoc", "Below.SchDoc"]);
    assert_eq!(shown(&twice), "5V;1;Nobody;mine;;2;");
    assert_eq!(compiled(&twice).len(), 2);

    // Channels differ in what depends on their number.
    let repeated: &[(&str, &str)] = &[("Rail", "12V"), ("Gain", "=ChannelIndex")];
    sheet(
        "Repeat.SchDoc",
        &[],
        &[("Below.SchDoc", "Repeat(CH,1,3)", repeated)],
    );
    let repeat = project("Repeat.PrjPcb", &["Repeat.SchDoc", "Below.SchDoc"]);
    assert_eq!(shown(&repeat), "12V;1;Nobody;mine;;2;");
    assert_eq!(compiled(&repeat).len(), 3);

    // A sheet that contains itself has no top, and each of these stands for the next one often.
    sheet(
        "Own.SchDoc",
        &[],
        &[("Own.SchDoc", "Own", &[("Rail", "1V")]), left],
    );
    let own = project("Own.PrjPcb", &["Own.SchDoc", "Below.SchDoc"]);
    assert_eq!(shown(&own), ";1;Nobody;mine;;2;");
    let mut files = Vec::new();
    for i in 0..12 {
        let next = if i == 11 {
            "Below.SchDoc".into()
        } else {
            format!("Deep{}.SchDoc", i + 1)
        };
        let name = format!("Deep{i}.SchDoc");
        sheet(
            &name,
            &[],
            &[(&[next.as_str(); 8].join(";"), "Deep", &[("Rail", "1V")])],
        );
        files.push(name);
    }
    files.push("Below.SchDoc".into());
    let deep = project(
        "Deep.PrjPcb",
        &files.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    assert_eq!(shown(&deep), ";1;Nobody;mine;;13;");
    std::fs::remove_dir_all(dir).unwrap();
}
