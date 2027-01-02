//! Opening, changing and saving documents, and what can be placed on them.

use super::*;

/// What was copied from a sheet, for Smart Paste.
#[tauri::command]
pub fn copied(workspace: State<Workspace>) -> Vec<Copied> {
    workspace.clipboard().contents()
}

#[derive(Serialize)]
pub struct DocumentReply {
    path: PathBuf,
    kind: Kind,
    warnings: Vec<String>,
    /// Fonts of a board that are neither in the file nor on this computer.
    missing_fonts: Vec<String>,
    pages: Vec<PageTitle>,
    /// `None` if the document can only be viewed.
    state: Option<EditState>,
}

#[derive(Serialize)]
pub struct PageTitle {
    name: String,
    description: String,
    /// Whether it is a footprint, which matters for integrated libraries.
    board: bool,
}

#[derive(Serialize)]
pub struct EditState {
    modified: bool,
    /// Whether it has never been saved, so that saving has to ask where.
    is_new: bool,
    /// What undo and redo would change.
    undo: Option<&'static str>,
    redo: Option<&'static str>,
    /// Whether symbols show their designator and comment.
    shown: Shown,
}

impl EditState {
    fn of(editor: &Editor) -> Self {
        let (undo, redo) = editor.next_steps();
        Self {
            modified: editor.is_modified(),
            is_new: editor.is_new(),
            undo,
            redo,
            shown: editor.shown(),
        }
    }
}

#[tauri::command(async)]
pub fn open_document(workspace: State<Workspace>, path: PathBuf) -> Result<DocumentReply> {
    let document = open(&workspace, &path)?;
    let state = workspace.ask(&path, EditState::of).map_err(text)?;
    let pages = document.pages.iter().map(|p| PageTitle {
        name: p.name.clone(),
        description: p.description.clone(),
        board: !p.layers.is_empty(),
    });
    let fonts = document.pages.iter().flat_map(|p| p.used_fonts());
    let missing = fonts.filter(|f| f.source == FontSource::Replacement);
    Ok(DocumentReply {
        kind: document.kind,
        missing_fonts: missing.map(|f| f.name).collect(),
        warnings: document.warnings.clone(),
        pages: pages.collect(),
        path,
        state,
    })
}

pub(super) const READ_ONLY: &str = "This kind of file can't be edited yet";

/// A document after a change, and where to look.
#[derive(Serialize)]
pub struct Changed {
    document: DocumentReply,
    page: usize,
    /// What to select, if the change says.
    objects: Vec<u32>,
}

pub(super) fn changed(
    workspace: State<Workspace>,
    path: PathBuf,
    outcome: Outcome,
) -> Result<Changed> {
    let document = open_document(workspace, path)?;
    Ok(Changed {
        document,
        page: outcome.page,
        objects: outcome.objects,
    })
}

#[tauri::command(async)]
pub fn edit(
    workspace: State<Workspace>,
    place: Place,
    edit: Edit,
    repour: Option<bool>,
) -> Result<Changed> {
    let clipboard = workspace.clipboard().repouring(repour == Some(true));
    let outcome = workspace
        .edit(&place.path, |editor| {
            editor.apply(place.page, &edit, &clipboard)
        })
        .map_err(text)?;
    changed(workspace, place.path, outcome.ok_or(READ_ONLY)?)
}

/// Takes back a change, or makes it again. Gives nothing if there is none.
#[tauri::command(async)]
pub fn step(workspace: State<Workspace>, path: PathBuf, back: bool) -> Result<Option<Changed>> {
    let outcome = workspace
        .edit(
            &path,
            |editor| if back { editor.undo() } else { editor.redo() },
        )
        .map_err(text)?;
    match outcome.ok_or(READ_ONLY)? {
        Some(outcome) => changed(workspace, path, outcome).map(Some),
        None => Ok(None),
    }
}

fn previewed(workspace: &Workspace, place: &Place, edit: &Edit) -> Result<Preview> {
    let clipboard = workspace.clipboard();
    let show = |editor: &Editor| editor.preview(place.page, edit, &clipboard);
    let shown = workspace.ask(&place.path, show).map_err(text)?;
    shown.ok_or(READ_ONLY)?.map_err(text)
}

/// Draws what a change would add or alter. Before the drawing, which is packed like a page's, come
/// the number of objects it replaces, and those.
#[tauri::command(async)]
pub fn preview(workspace: State<Workspace>, place: Place, edit: Edit) -> Result<Response> {
    let preview = previewed(&workspace, &place, &edit)?;
    let count = preview.hidden.len() as u32;
    let mut bytes = Vec::new();
    for number in std::iter::once(&count).chain(&preview.hidden) {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend(preview.scene.encode());
    Ok(Response::new(bytes))
}

/// The properties of what a change would add.
#[tauri::command(async)]
pub fn preview_properties(
    workspace: State<Workspace>,
    place: Place,
    edit: Edit,
) -> Result<Vec<Section>> {
    Ok(previewed(&workspace, &place, &edit)?.sections)
}

/// The properties that a new object has with some fields. It needs no document, because Preferences don't belong to one.
#[tauri::command(async)]
pub fn default_properties(
    editor: String,
    kind: ItemKind,
    fields: Vec<(String, Value)>,
) -> Result<Vec<Section>> {
    defaults_of(&editor, kind, &fields)
}

const SYMBOLS: &str = "Defaults.SchLib";

fn defaults_of(editor: &str, kind: ItemKind, fields: &[(String, Value)]) -> Result<Vec<Section>> {
    let name = match (editor, kind) {
        ("pcb", _) => "Defaults.PcbDoc",
        // Symbols have pins, and more properties for shapes than sheets, which take them all the same.
        (_, ItemKind::Pin | ItemKind::Arc | ItemKind::Bezier | ItemKind::Ellipse) => SYMBOLS,
        (_, ItemKind::Line | ItemKind::Polygon | ItemKind::TextFrame) => SYMBOLS,
        (_, ItemKind::Rectangle | ItemKind::RoundRectangle) => SYMBOLS,
        _ => "Defaults.SchDoc",
    };
    // As many points as any kind needs to look like something.
    let points = vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
    let single = vec![[0.0, 0.0]];
    let empty = Editor::create(Path::new(name)).map_err(text)?;
    let show = |points: Vec<[f64; 2]>| {
        let item = NewItem {
            kind,
            points,
            motions: Vec::new(),
            fields: fields.to_vec(),
        };
        let edit = Edit::Place { item };
        empty.preview(0, &edit, &Clipboard::default())
    };
    let shown = show(points).or_else(|_| show(single)).map_err(text)?;
    Ok(shown.sections)
}

/// Chooses what is shown of a library's symbols.
#[tauri::command(async)]
pub fn show(workspace: State<Workspace>, place: Place, shown: Shown) -> Result<Changed> {
    let done = workspace.edit(&place.path, |editor| editor.show(shown));
    done.map_err(text)?.ok_or(READ_ONLY)?;
    let outcome = Outcome {
        page: place.page,
        objects: Vec::new(),
    };
    changed(workspace, place.path, outcome)
}

/// Copies objects, or the whole component if none are given.
#[tauri::command(async)]
pub fn copy(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
    without: Vec<String>,
) -> Result<()> {
    let document = place.open(&workspace)?;
    let objects = document.pages[place.page].without_kinds(objects, &without);
    let copy = |editor: &Editor| match &objects[..] {
        [] => editor.copy_component(place.page),
        objects => editor.copy(place.page, objects),
    };
    let copied = workspace.ask(&place.path, copy).map_err(text)?;
    workspace.set_clipboard(copied.ok_or(READ_ONLY)?.map_err(text)?);
    Ok(())
}

/// The place nearest to a point that a wire or track can connect to, relative to the scene's origin.
#[tauri::command]
pub fn connection(
    workspace: State<Workspace>,
    place: Place,
    at: [f64; 2],
    reach: f64,
    layer: Option<i32>,
    kinds: Option<Vec<String>>,
) -> Result<Option<[f64; 2]>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let [x, y] = page.scene.origin;
    let found = page.connection_near([at[0] + x, at[1] + y], reach, layer, kinds.as_deref());
    Ok(found.map(|p| [p[0] - x, p[1] - y]))
}

/// Other objects that change shape when some are dragged with their wires.
#[tauri::command(async)]
pub fn followers(workspace: State<Workspace>, place: Place, objects: Vec<u32>) -> Result<Vec<u32>> {
    let find = |editor: &Editor| editor.followers(&objects);
    let found = workspace.ask(&place.path, find).map_err(text)?;
    Ok(found.unwrap_or_default())
}

/// Chooses a symbol from a library, for placing it on a sheet.
#[tauri::command(async)]
pub fn choose_part(workspace: State<Workspace>, place: Place) -> Result<()> {
    if Kind::of(&place.path) == Some(Kind::IntegratedLibrary) {
        workspace.set_part(Editor::integrated_part(&place.path, place.page).map_err(text)?);
        return Ok(());
    }
    let take = |editor: &Editor| editor.library_part(place.page);
    let chosen = workspace.ask(&place.path, take).map_err(text)?;
    let chosen = chosen.ok_or("This library has no parts for a sheet")?;
    workspace.set_part(chosen.map_err(text)?);
    Ok(())
}

/// What can be placed, and which libraries couldn't be read.
#[derive(Serialize)]
pub struct Available {
    components: Vec<ListedComponent>,
    unread: Vec<PathBuf>,
}

/// Lists the symbols or footprints of some libraries, and of those in a folder.
#[tauri::command(async)]
pub fn available_components(
    workspace: State<Workspace>,
    mut paths: Vec<PathBuf>,
    folder: Option<PathBuf>,
    footprints: bool,
) -> Result<Available> {
    if let Some(folder) = folder {
        let more = engine::libraries_in(&folder, footprints)
            .map_err(|e| format!("Can't look into {}: {e}", folder.display()))?;
        let new: Vec<_> = more.into_iter().filter(|p| !paths.contains(p)).collect();
        paths.extend(new);
    }
    // Symbols are placed as they are now. Footprints come from the disk: see `choose_footprint`.
    let open = workspace.open_paths();
    let is_open =
        |p: &PathBuf| !footprints && Kind::of(p) == Some(Kind::SymbolLibrary) && open.contains(p);
    let (open, closed): (Vec<_>, Vec<_>) = paths.into_iter().partition(is_open);
    let mut components = Vec::new();
    for path in open {
        let own = workspace.ask(&path, Editor::components).map_err(text)?;
        components.extend(own.unwrap_or_default());
    }
    let (more, unread) = engine::list_components(&closed, footprints);
    components.extend(more);
    Ok(Available { components, unread })
}

/// Chooses a footprint from a library, for placing it on a board.
#[tauri::command(async)]
pub fn choose_footprint(workspace: State<Workspace>, library: PathBuf, name: String) -> Result<()> {
    let found = FootprintLibraries::new([library]).find(&name, "");
    let found = found.ok_or_else(|| format!("Footprint not found: {name}"))?;
    workspace.set_part(Clipboard::default().with_footprint(found));
    Ok(())
}

/// Chooses a STEP file, for placing it as a 3D body. Returns its name.
#[tauri::command(async)]
pub fn choose_model(workspace: State<Workspace>, path: PathBuf) -> Result<String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let contents = std::fs::read(&path).map_err(|e| format!("Can't read {name}: {e}"))?;
    let model = StepModel::read(&name, &contents);
    let model = model.ok_or_else(|| format!("There is no 3D model in {name} that can be shown"))?;
    let name = model.name.clone();
    workspace.set_part(Clipboard::default().with_model(model));
    Ok(name)
}

/// The contents of a file with a picture, which the window can read in any format.
#[tauri::command(async)]
pub fn read_picture(path: PathBuf) -> Result<Response> {
    const KINDS: [&str; 7] = ["png", "jpg", "jpeg", "bmp", "gif", "webp", "svg"];
    let ending = path.extension().and_then(|e| e.to_str());
    let is_picture = ending.is_some_and(|e| KINDS.iter().any(|k| k.eq_ignore_ascii_case(e)));
    if !is_picture {
        return Err("This is not a kind of picture that can be placed".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("Can't read the picture: {e}"))?;
    Ok(Response::new(bytes))
}

/// Chooses a picture for placing it on a sheet: a bitmap in base64, and the name of its file.
#[tauri::command(async)]
pub fn choose_picture(workspace: State<Workspace>, name: String, bitmap: String) -> Result<()> {
    let bitmap = base64::engine::general_purpose::STANDARD.decode(bitmap);
    let picture = Picture::new(&name, bitmap.map_err(text)?);
    let picture = picture.ok_or("This picture can't be read")?;
    workspace.set_part(Clipboard::default().with_picture(picture));
    Ok(())
}

/// Starts a document, and returns the name it has until it is saved.
#[tauri::command(async)]
pub fn new_document(workspace: State<Workspace>, kind: Kind) -> Result<PathBuf> {
    let (name, extension) = match kind {
        Kind::Schematic => ("Sheet", "SchDoc"),
        Kind::Board => ("PCB", "PcbDoc"),
        Kind::SymbolLibrary => ("Schlib", "SchLib"),
        Kind::FootprintLibrary => ("PcbLib", "PcbLib"),
        _ => return Err(READ_ONLY.to_owned()),
    };
    workspace.create(name, extension).map_err(text)
}

/// What drawings of a board have to know about it, as it is now, saved or not.
fn drawing_facts(
    workspace: &Workspace,
    board: &Path,
    project: Option<&PathBuf>,
    variant: Option<&str>,
    sides: &[String],
) -> Result<engine::DrawingFacts> {
    let design = project.map(|p| compiled(workspace, p)).transpose()?;
    let chosen = design
        .as_ref()
        .map(|(project, _)| variant_of(project, variant));
    let chosen = chosen.transpose()?.flatten();
    let netlist = design.as_ref().map(|(_, netlist)| netlist);
    let facts = workspace.ask(board, |editor| editor.drawing_facts(netlist, chosen, sides));
    facts
        .map_err(text)?
        .flatten()
        .ok_or_else(|| "This isn't a board".to_owned())
}

/// Starts a drawing of a board, or an empty one. Returns the name it has until it is saved.
#[tauri::command(async)]
pub fn new_drawing(
    workspace: State<Workspace>,
    start: DrawingStart,
    board: Option<PathBuf>,
    project: Option<PathBuf>,
    variant: Option<String>,
) -> Result<PathBuf> {
    let Some(board) = board else {
        return workspace.create("Drawing", "PCBDwf").map_err(text);
    };
    let facts = drawing_facts(
        &workspace,
        &board,
        project.as_ref(),
        variant.as_deref(),
        &[],
    )?;
    let names = (1..).map(|n: u32| format!("Drawing{n}.PCBDwf"));
    let made = workspace.start(names, |path| Editor::create_drawing(path, start, facts));
    made.map_err(text)
}

/// Brings a drawing up to date with its board.
#[tauri::command(async)]
pub fn import_board(
    workspace: State<Workspace>,
    place: Place,
    board: PathBuf,
    project: Option<PathBuf>,
    variant: Option<String>,
) -> Result<Changed> {
    let sides = workspace.ask(&place.path, Editor::sides_drawn);
    let sides = sides.map_err(text)?.unwrap_or_default();
    let facts = drawing_facts(
        &workspace,
        &board,
        project.as_ref(),
        variant.as_deref(),
        &sides,
    )?;
    let clipboard = Clipboard::default().with_facts(facts);
    let outcome = workspace.edit(&place.path, |editor| {
        editor.apply(place.page, &Edit::ImportBoard, &clipboard)
    });
    let outcome = outcome.map_err(text)?.ok_or(READ_ONLY)?;
    changed(workspace, place.path, outcome)
}

/// The ports of a sheet, each name once.
#[tauri::command(async)]
pub fn sheet_ports(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<SheetPort>> {
    let ports = workspace.ask(&path, Editor::sheet_ports).map_err(text)?;
    ports.ok_or(READ_ONLY)?.map_err(text)
}

/// The sheet symbol that an object is, or belongs to.
#[tauri::command(async)]
pub fn sheet_symbol(workspace: State<Workspace>, place: Place, object: u32) -> Result<SheetSymbol> {
    let symbol = workspace.ask(&place.path, |sheet| sheet.sheet_symbol(object));
    symbol.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)
}

/// Writes a sheet with these ports. A file that is there already isn't replaced.
#[tauri::command(async)]
pub fn create_sheet(path: PathBuf, ports: Vec<SheetPort>) -> Result<()> {
    create(&path, |sheet| {
        let edit = Edit::AddPorts { ports };
        sheet.apply(0, &edit, &Clipboard::default()).map(drop)
    })
}

fn create(path: &Path, work: impl FnOnce(&mut Editor) -> engine::Result<()>) -> Result<()> {
    if path.exists() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!(
            "{name} is there already. Add it as an existing file instead"
        ));
    }
    let mut editor = Editor::create(path).map_err(text)?;
    work(&mut editor).map_err(text)?;
    editor.save(Some(path)).map_err(text)
}

/// Writes an empty document. A file that is there already isn't replaced.
#[tauri::command(async)]
pub fn create_file(path: PathBuf) -> Result<()> {
    create(&path, |_| Ok(()))
}

/// Makes a library from the parts of sheets or of a board. Returns the name it has until it is saved.
#[tauri::command(async)]
pub fn make_library(
    workspace: State<Workspace>,
    documents: Vec<PathBuf>,
    name: String,
) -> Result<PathBuf> {
    let mut parts = Vec::new();
    for path in &documents {
        let own = workspace.ask(path, Editor::library_parts).map_err(text)?;
        parts.extend(own.ok_or(READ_ONLY)?.map_err(text)?);
    }
    let is_board = documents.first().and_then(|p| Kind::of(p)) == Some(Kind::Board);
    let extension = if is_board { "PcbLib" } else { "SchLib" };
    let first = std::iter::once(format!("{name}.{extension}"));
    let names = first.chain((1..).map(|n: u32| format!("{name}{n}.{extension}")));
    let made = workspace.start(names, |path| Editor::library_of(path, &parts));
    made.map_err(|error| match parts.is_empty() {
        true => "There are no components to make a library from".to_owned(),
        false => text(error),
    })
}

/// Saves a document, under another name if one is given.
#[tauri::command(async)]
pub fn save(
    workspace: State<Workspace>,
    path: PathBuf,
    to: Option<PathBuf>,
) -> Result<DocumentReply> {
    let saved = workspace.edit(&path, |editor| editor.save(to.as_deref()));
    saved
        .map_err(|e| format!("Can't save: {e}"))?
        .ok_or(READ_ONLY)?;
    let path = to.unwrap_or(path);
    workspace.note_saved(&path);
    workspace.refresh(&path).map_err(text)?;
    open_document(workspace, path)
}

/// The open files, and the project, that other programs changed since they were read.
#[tauri::command(async)]
pub fn changed_outside(workspace: State<Workspace>) -> Vec<crate::workspace::Outside> {
    workspace.changed_outside()
}

/// Reads a file again, without the changes that aren't saved.
#[tauri::command(async)]
pub fn reload_document(workspace: State<Workspace>, path: PathBuf) -> Result<DocumentReply> {
    workspace.reload(&path).map_err(text)?;
    workspace.refresh(&path).map_err(text)?;
    open_document(workspace, path)
}

/// Notes which variant of the open project is chosen.
#[tauri::command]
pub fn set_variant(workspace: State<Workspace>, name: Option<String>) {
    workspace.set_variant(name);
}

/// Brings what a document shows of others up to date. Says whether the window has to draw it again.
#[tauri::command(async)]
pub fn refresh_document(workspace: State<Workspace>, path: PathBuf) -> Result<bool> {
    workspace.refresh(&path).map_err(text)
}

#[tauri::command]
pub fn close_document(workspace: State<Workspace>, path: PathBuf) {
    workspace.close(&path);
}

/// A component that a wizard would make, with a picture of it as a data URL.
#[derive(Serialize)]
pub struct Designed {
    design: Design,
    picture: String,
    /// What solder needs by the standard, for footprints.
    goals: Option<Goals>,
}

/// Draws what a wizard makes, in a library of its own that is never saved.
fn designed(kind: &str, design: Design, goals: Option<Goals>) -> Result<Designed> {
    let mut editor = Editor::create(Path::new(kind)).map_err(text)?;
    let edit = Edit::AddDesigned {
        // The name may still be missing.
        name: "Preview".into(),
        edits: design.edits.clone(),
    };
    let done = editor
        .apply(0, &edit, &Clipboard::default())
        .map_err(text)?;
    let page = &editor.pages()[done.page];
    let is_board = !page.layers.is_empty();
    let background = if is_board { [30; 3] } else { [255, 252, 248] };
    let area = page.scene.bounds().unwrap_or(page.area);
    let room = 0.06 * (area[2] - area[0]).max(area[3] - area[1]);
    let area = [
        area[0] - room,
        area[1] - room,
        area[2] + room,
        area[3] + room,
    ];
    let width = (900.0 * ((area[2] - area[0]) / (area[3] - area[1])).min(1.0)) as u32;
    let layers = 0..=page.scene.layers.len();
    let png = scene::render_png(&page.scene, area, width.max(60), background, layers);
    let png = base64::engine::general_purpose::STANDARD.encode(png.unwrap_or_default());
    Ok(Designed {
        design,
        picture: format!("data:image/png;base64,{png}"),
        goals,
    })
}

#[tauri::command(async)]
pub fn design_footprint(package: Package) -> Result<Designed> {
    designed(
        "Wizard.PcbLib",
        package.design()?,
        Some(package.usual_goals()),
    )
}

#[tauri::command(async)]
pub fn design_symbol(plan: SymbolPlan) -> Result<Designed> {
    designed("Wizard.SchLib", plan.design()?, None)
}

/// Applies schematic display preferences (such as Display Cross-Overs) to open and future sheets.
#[tauri::command(async)]
pub fn set_schematic_display(workspace: State<Workspace>, display: SheetDisplay) -> Result<()> {
    workspace.set_display(display).map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kinds that Preferences list, from the file that has them.
    fn listed(name: &str) -> Vec<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/defaults.ts");
        let source = std::fs::read_to_string(path).unwrap();
        let list = source
            .split_once(&format!("export const {name}"))
            .unwrap()
            .1;
        let list = list.split_once("= [").unwrap().1.split_once(']').unwrap().0;
        let names = list.split(',').map(|n| n.trim().trim_matches('"'));
        names.filter(|n| !n.is_empty()).map(str::to_owned).collect()
    }

    #[test]
    fn every_kind_in_preferences_has_defaults_to_change() {
        let mut seen = 0;
        for (editor, name) in [("sch", "SHEET_KINDS"), ("pcb", "BOARD_KINDS")] {
            for name in listed(name) {
                let kind = serde_json::from_value(name.clone().into()).unwrap();
                let sections = defaults_of(editor, kind, &[]);
                let sections = sections.unwrap_or_else(|e| panic!("{editor} {name}: {e}"));
                let rows = sections.iter().flat_map(|s| &s.rows);
                let count = rows.filter(|r| r.field.is_some()).count();
                assert!(count > 0, "{editor} {name}");
                seen += 1;
            }
        }
        assert_eq!(seen, 27);
    }

    #[test]
    fn shapes_on_sheets_take_the_defaults_of_symbols() {
        let sheet = Editor::create(Path::new("A.SchDoc")).unwrap();
        for name in ["arc", "ellipse", "line", "polygon", "rectangle"] {
            let drawn = |fields| {
                let item = NewItem {
                    kind: serde_json::from_value(name.into()).unwrap(),
                    points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]],
                    motions: Vec::new(),
                    fields,
                };
                let shown = sheet.preview(0, &Edit::Place { item }, &Clipboard::default());
                shown.unwrap().scene.encode()
            };
            let color = ("Color".to_owned(), Value::Color([1, 2, 3]));
            assert!(drawn(vec![color]) != drawn(Vec::new()), "{name}");
        }
    }

    #[test]
    fn defaults_show_what_was_chosen() {
        let wide = Value::Length(33.0);
        let fields = [("Width".to_owned(), wide.clone())];
        let sections = defaults_of("pcb", ItemKind::Track, &fields).unwrap();
        let rows = sections.iter().flat_map(|s| &s.rows);
        let width = rows.filter(|r| r.field.as_ref().is_some_and(|f| f.key == "Width"));
        assert_eq!(width.map(|r| &r.value).collect::<Vec<_>>(), [&wide]);
    }
}
