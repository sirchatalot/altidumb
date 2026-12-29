//! Colors of nets: in boards, in projects, and from one to the other.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::{Change, Clipboard, Document, Edit, Netlist, Project, compile, wanted};

fn corpus(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus")
        .join(path)
}

const PROJECT: &str = "oak/DD2090FFC_DepthAI_4-camera_FFC/PCB/DD2090.PrjPcb";
const BOARD: &str = "oak/DD2090FFC_DepthAI_4-camera_FFC/PCB/DD2090_4CAM_FFC.PcbDoc";
const GREEN: [u8; 3] = [0x38, 0x76, 0x1d];

fn compiled(project: &Project) -> Netlist {
    compile(project, |sheet| Document::open(sheet).ok().map(Arc::new))
}

/// Altium wrote the same colors into this project and its board.
#[test]
fn boards_and_projects_have_the_same_colors() {
    let project = Project::open(&corpus(PROJECT)).unwrap();
    let colors: BTreeMap<_, _> = project.net_colors.iter().cloned().collect();
    assert_eq!(colors.len(), 7);
    assert_eq!(colors["GND"], GREEN);
    let board = Document::open(&corpus(BOARD)).unwrap();
    let page = &board.pages[0];
    let shown: Vec<_> = page.nets.iter().filter(|n| n.color.shown).collect();
    assert_eq!(shown.len(), 6);
    for net in &shown {
        assert_eq!(net.color.color, Some(colors[&net.name]), "{}", net.name);
    }
    let colored = page.colored_nets();
    let ground = colored.iter().find(|c| c.color == GREEN).unwrap();
    let own = page.nets.iter().find(|n| n.name == "GND").unwrap();
    assert_eq!(ground.objects, own.objects);
}

/// Altium's own PDF of this project has 30 bands on its first sheet, and there is one for
/// each here. Clicking such a wire finds the net again.
#[test]
fn sheets_show_the_colors_of_the_project() {
    let project = Project::open(&corpus(PROJECT)).unwrap();
    let netlist = compiled(&project);
    let (mut lines, mut found) = (0, 0);
    for (path, document) in &netlist.documents {
        let page = &document.pages[0];
        let colored = project.colored_nets(&netlist, path);
        let own: usize = colored.iter().map(|c| c.lines.len()).sum();
        if path.ends_with("DD2090_4CAM_FFC_TopLevel.SchDoc") {
            assert_eq!(own, 30);
        }
        lines += own;
        for (object, wire) in page.objects.iter().enumerate() {
            if wire.kind != "Wire" {
                continue;
            }
            let names = netlist.nets_at(path, object as u32);
            let color = project
                .net_colors
                .iter()
                .find(|(name, _)| names.contains(name));
            let Some((_, color)) = color else { continue };
            assert!(colored.iter().any(|c| c.color == *color), "{names:?}");
            found += 1;
        }
    }
    println!("{lines} lines for {found} wires");
    assert!(found > 50 && lines >= found);
}

/// Bus entries at the ends of wires have the color of those. Altium's own PDF of this sheet, from an older
/// version, leaves out four of these entries, and we don't know why.
#[test]
fn bus_entries_have_colors() {
    let project = Project::open(&corpus("lorabug/LoRaBugBoard.PrjPcb")).unwrap();
    let netlist = compiled(&project);
    let is_it = |(path, _): &&(PathBuf, Arc<Document>)| path.ends_with("CC2650MCURadio.SchDoc");
    let (path, _) = netlist.documents.iter().find(is_it).unwrap();
    let colored = project.colored_nets(&netlist, path);
    let lines: Vec<_> = colored.iter().flat_map(|c| &c.lines).collect();
    let slanted = lines.iter().filter(|[a, b, c, d]| a != c && b != d).count();
    assert_eq!((lines.len(), slanted), (34, 17));
}

/// Changing colors in a project changes only their lines, and there is a way back.
#[test]
fn projects_keep_everything_else() {
    let folder = std::env::temp_dir().join(format!("altidumb-colors-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Own.PrjPcb");
    let original = std::fs::read(corpus(PROJECT)).unwrap();
    std::fs::write(&path, &original).unwrap();
    let save = |changes: &[(&str, Option<[u8; 3]>)]| {
        let changes: Vec<_> = changes.iter().map(|(n, c)| (n.to_string(), *c)).collect();
        Project::save_net_colors(&path, &changes).unwrap();
        std::fs::read(&path).unwrap()
    };
    let old = Project::open(&path).unwrap().net_colors;
    let changed = save(&[("GND", Some([1, 2, 3])), ("NEW", Some([255, 0, 16]))]);
    let text = String::from_utf8_lossy(&changed);
    assert!(text.contains("Net5=NetName=GND|NetColor=$00030201"));
    assert!(text.contains("Net8=NetName=NEW|NetColor=$001000FF"));
    assert_eq!(Project::open(&path).unwrap().net_colors.len(), 8);
    let back = save(&[("GND", Some(old[4].1)), ("new", None)]);
    assert_eq!(back, original);

    // One without any gets them at its end, and loses them again.
    let plain = b"[Design]\r\nVersion=1.0\r\n";
    std::fs::write(&path, plain).unwrap();
    let changed = save(&[("A", Some([255, 217, 0]))]);
    let wanted =
        b"[Design]\r\nVersion=1.0\r\n\r\n[NetInfos]\r\nNet1=NetName=A|NetColor=$0000D9FF\r\n";
    assert_eq!(changed, wanted);
    save(&[("A", None)]);
    assert_eq!(Project::open(&path).unwrap().net_colors, []);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Boards take over what differs, and only the nets that it is about change.
#[test]
fn boards_take_over_colors() {
    let project = Project::open(&corpus(PROJECT)).unwrap();
    let wanted = wanted(&project.options, &compiled(&project));
    let (bytes, mut editor) = common::open_as_it_is(&corpus(BOARD));
    let same = editor.compare_colors(&wanted, &project.net_colors).unwrap();
    assert_eq!(same, [], "Altium has brought them in line");
    let none = Clipboard::default();

    // One gets the usual color again.
    let edit = Edit::NetColors {
        nets: vec!["GND".into()],
        color: None,
        recolor: true,
        shown: Some(false),
    };
    editor.apply(0, &edit, &none).unwrap();
    let ground = |page: &engine::Page| {
        let own = page.nets.iter().find(|n| n.name == "GND").unwrap().color;
        (own.color, own.shown)
    };
    assert_eq!(ground(&editor.pages()[0]), (None, false));
    let original = common::streams(bytes);
    let now = common::streams(editor.to_bytes().unwrap());
    let changed = common::changed(&original, &now);
    assert_eq!(changed.len(), 1, "{changed:?}");

    let changes = editor.compare_colors(&wanted, &project.net_colors).unwrap();
    let to = GREEN;
    let net = "GND".to_owned();
    assert_eq!(changes, [Change::NetColor { net, to }]);
    editor
        .apply(0, &Edit::Synchronize { changes }, &none)
        .unwrap();
    assert_eq!(ground(&editor.pages()[0]), (Some(GREEN), true));
    // To the last byte what Altium wrote.
    let now = common::streams(editor.to_bytes().unwrap());
    assert_eq!(common::changed(&original, &now).len(), 0);
}
