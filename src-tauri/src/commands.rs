//! What the interface can ask for. Positions are in mils, relative to the page's origin.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use engine::copper::{Copper, Outline};
use engine::wizard::Design;
use engine::wizard::ipc::Goals;
use engine::wizard::package::Package;
use engine::wizard::symbol::SymbolPlan;
use engine::{
    Annotation, BackChange, BomLine, BorderChange, Change, Checks, Clipboard, Colored, Condition,
    Copied, DesignRule, Document, Edit, Editor, Fact, Failed, FootprintLibraries, Group, Kind,
    LayerInfo, ListedComponent, ListedPart, Listing, NetColor, NetLength, Netlist, ObjectClass,
    Outcome, OutputKind, Page, Pair, PairRequest, PairRoute, PartRow, PdfOptions, Personal,
    Picture, PinEntry, PlanePart, PolygonEntry, Preview, Printed, Privacy, Project,
    ProjectSettings, Readiness, Replaced, Replacement, Request, Rgb, Route, RuleKind, RuleSet,
    Section, SheetPort, SheetSymbol, Shown, Sizes, Solid, StackLayer, StepModel, StepOptions,
    TeardropOptions, TuneRequest, Tuned, Variant, Violation, back_changes, check, compile,
    counterpart, print, relative_name, rule_kinds, wanted,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, Runtime, State};

use crate::workspace::Workspace;

pub(crate) type Result<T> = std::result::Result<T, String>;

/// A page of an open file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Place {
    path: PathBuf,
    page: usize,
}

impl Place {
    fn open(&self, workspace: &Workspace) -> Result<Arc<Document>> {
        let document = open(workspace, &self.path)?;
        if self.page < document.pages.len() {
            Ok(document)
        } else {
            Err(format!("{} has no page {}", self.path.display(), self.page))
        }
    }
}

fn open(workspace: &Workspace, path: &Path) -> Result<Arc<Document>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    workspace
        .open(path)
        .map_err(|e| format!("Can't open {name}: {e}"))
}

#[derive(Serialize)]
pub struct ProjectReply {
    path: PathBuf,
    documents: Vec<ProjectFile>,
    parameters: Vec<(String, String)>,
}

#[derive(Serialize)]
pub struct ProjectFile {
    name: String,
    path: PathBuf,
    exists: bool,
    kind: Option<Kind>,
}

#[tauri::command(async)]
pub fn open_project(path: PathBuf) -> Result<ProjectReply> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    let documents = project.documents.into_iter().map(|d| ProjectFile {
        // Windows paths, so the last part is not what `Path` would say it is here.
        name: d.name.rsplit('\\').next().unwrap_or(&d.name).to_owned(),
        path: d.path,
        exists: d.exists,
        kind: d.kind,
    });
    Ok(ProjectReply {
        path,
        documents: documents.collect(),
        parameters: project.parameters,
    })
}

/// The options of a project, and those of a new one.
#[tauri::command(async)]
pub fn project_settings(path: PathBuf) -> Result<(ProjectSettings, ProjectSettings)> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    Ok((project.settings(), Project::of_sheet(&path).settings()))
}

#[tauri::command(async)]
pub fn set_project_settings(path: PathBuf, settings: ProjectSettings) -> Result<()> {
    Project::save_settings(&path, &settings).map_err(|e| format!("Can't change the project: {e}"))
}

/// Compiles a project from its sheets as they are now, saved or not. The project can also be a
/// sheet that is in none.
pub(crate) fn compiled(workspace: &Workspace, path: &Path) -> Result<(Project, Netlist)> {
    let project = match Kind::of(path) {
        Some(Kind::Schematic) => Project::of_sheet(path),
        _ => Project::open(path).map_err(|e| format!("Can't open the project: {e}"))?,
    };
    let netlist = compile(&project, |sheet| workspace.open(sheet).ok());
    Ok((project, netlist))
}

/// The variant of a project by its name. No name stands for the design without variations.
fn variant_of<'a>(project: &'a Project, name: Option<&str>) -> Result<Option<&'a Variant>> {
    let Some(name) = name else { return Ok(None) };
    let found = project.variants.iter().find(|v| v.name == name);
    found
        .map(Some)
        .ok_or_else(|| format!("The project has no variant called {name}"))
}

#[tauri::command(async)]
pub fn project_variants(path: PathBuf) -> Result<Vec<Variant>> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    Ok(project.variants)
}

#[tauri::command(async)]
pub fn set_project_variants(path: PathBuf, variants: Vec<Variant>) -> Result<()> {
    let saved = Project::save_variants(&path, &variants);
    saved.map_err(|e| format!("Can't change the project: {e}"))
}

/// The parts of a project, for choosing what variants do with them.
#[tauri::command(async)]
pub fn project_parts(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<ListedPart>> {
    let (_, netlist) = compiled(&workspace, &path)?;
    Ok(engine::parts_of(&netlist))
}

/// The parts on a sheet or board that a variant leaves out. On a sheet, only those that are left out wherever
/// it is used.
#[tauri::command(async)]
pub fn not_fitted(
    workspace: State<Workspace>,
    path: PathBuf,
    variant: String,
    document: PathBuf,
) -> Result<Vec<u32>> {
    let (project, netlist) = compiled(&workspace, &path)?;
    let variant = variant_of(&project, Some(&variant))?;
    let variant = variant.ok_or("Every design has all of its parts without a variant")?;
    Ok(match Kind::of(&document) {
        Some(Kind::Board) => {
            let board = workspace.open(&document).map_err(text)?;
            board
                .pages
                .first()
                .map(|page| page.left_out(variant))
                .unwrap_or_default()
        }
        _ => engine::left_out(&netlist, variant, &document),
    })
}

#[tauri::command(async)]
pub fn bill_of_materials(
    workspace: State<Workspace>,
    path: PathBuf,
    variant: Option<String>,
) -> Result<Vec<BomLine>> {
    let (project, netlist) = compiled(&workspace, &path)?;
    let variant = variant_of(&project, variant.as_deref())?;
    Ok(engine::bill_of_materials(&netlist, variant))
}

/// Writes the bill of materials where the user chose to.
#[tauri::command(async)]
pub fn export_bill(
    workspace: State<Workspace>,
    path: PathBuf,
    variant: Option<String>,
    to: PathBuf,
) -> Result<()> {
    let (project, netlist) = compiled(&workspace, &path)?;
    let variant = variant_of(&project, variant.as_deref())?;
    let table = BomLine::to_csv(&engine::bill_of_materials(&netlist, variant));
    // Without the mark at the start, Excel would not read it as UTF-8.
    std::fs::write(&to, format!("\u{feff}{table}"))
        .map_err(|e| format!("Can't write the file: {e}"))
}

/// Files that were made for manufacturers.
#[derive(Serialize)]
pub struct Made {
    folder: PathBuf,
    files: Vec<String>,
    warnings: Vec<String>,
}

/// Makes files for manufacturers. As in Altium, they go to a folder beside the project, or beside the
/// board if it is open on its own.
#[tauri::command(async)]
pub fn make_output(
    workspace: State<Workspace>,
    path: PathBuf,
    project: Option<PathBuf>,
    variant: Option<String>,
    kind: OutputKind,
) -> Result<Made> {
    let document = workspace.open(&path).map_err(text)?;
    let page = document.pages.first().ok_or("There is no board")?;
    let whole = project.as_ref().filter(|_| variant.is_some());
    let whole = whole.map(|p| Project::open(p)).transpose();
    let whole = whole.map_err(|e| format!("Can't open the project: {e}"))?;
    let chosen = match &whole {
        Some(project) => variant_of(project, variant.as_deref())?,
        None => None,
    };
    let output = page.output_of(kind, chosen);
    if output.files.is_empty() {
        return Err(output.warnings.join(". ") + "There is nothing to make files of");
    }
    let named = |path: &PathBuf| {
        let stem = path.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    };
    let beside = project.as_ref().unwrap_or(&path);
    let folder = beside.with_file_name(format!("Project Outputs for {}", named(beside)));
    let failed = |e: std::io::Error| format!("Can't write to {}: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let mut files = Vec::new();
    for file in output.files {
        // Only lists of parts depend on the variant, and are called after it as in Altium.
        let has_parts = matches!(kind, OutputKind::Positions | OutputKind::Soldering);
        let of = chosen.filter(|_| has_parts);
        let of = of.map(|v| format!("({})", v.name.replace(['/', '\\', ':'], "_")));
        let name = named(&path) + &of.unwrap_or_default() + &file.ending;
        std::fs::write(folder.join(&name), file.contents).map_err(failed)?;
        files.push(name);
    }
    Ok(Made {
        folder,
        files,
        warnings: output.warnings,
    })
}

/// The name of a file without what is behind the last dot.
fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// Puts sheets and boards into one PDF.
fn pdf_of(
    workspace: &Workspace,
    paths: &[PathBuf],
    project: Option<&PathBuf>,
    variant: Option<&str>,
    options: &PdfOptions,
) -> Result<Vec<u8>> {
    let mut documents = Vec::new();
    for path in paths {
        documents.push((path, workspace.open(path).map_err(text)?));
    }
    // What a variant leaves out has a cross.
    let varied = match (project, variant) {
        (Some(project), Some(_)) => Some(compiled(workspace, project)?),
        _ => None,
    };
    let crossed = |path: &Path| -> Result<Vec<u32>> {
        let Some((project, netlist)) = &varied else {
            return Ok(Vec::new());
        };
        let variant = variant_of(project, variant)?;
        Ok(variant
            .map(|v| engine::left_out(netlist, v, path))
            .unwrap_or_default())
    };
    let pages = documents.iter().map(|(path, document)| {
        Ok(Printed {
            name: stem(path),
            document,
            crossed: crossed(path)?,
        })
    });
    let main = project
        .or(paths.first())
        .ok_or("There is nothing to print")?;
    Ok(print(
        &stem(main),
        &pages.collect::<Result<Vec<_>>>()?,
        options,
    ))
}

/// Smart PDF: writes sheets and boards among the outputs of the project or beside the document.
#[tauri::command(async)]
pub fn export_pdf(
    workspace: State<Workspace>,
    paths: Vec<PathBuf>,
    project: Option<PathBuf>,
    variant: Option<String>,
    options: PdfOptions,
) -> Result<Made> {
    let own = project.as_ref();
    let contents = pdf_of(&workspace, &paths, own, variant.as_deref(), &options)?;
    let main = own.or(paths.first()).ok_or("There is nothing to print")?;
    let folder = main.with_file_name(format!("Project Outputs for {}", stem(main)));
    let name = stem(main) + ".PDF";
    let failed = |e: std::io::Error| format!("Can't write to {}: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    std::fs::write(folder.join(&name), contents).map_err(failed)?;
    Ok(Made {
        folder,
        files: vec![name],
        warnings: Vec::new(),
    })
}

/// Shows sheets and boards in the system's program for PDFs, which has the printers.
#[tauri::command(async)]
pub fn print_documents<R: Runtime>(
    app: AppHandle<R>,
    workspace: State<Workspace>,
    paths: Vec<PathBuf>,
    project: Option<PathBuf>,
    variant: Option<String>,
    options: PdfOptions,
) -> Result<()> {
    let own = project.as_ref();
    let contents = pdf_of(&workspace, &paths, own, variant.as_deref(), &options)?;
    let main = own.or(paths.first()).ok_or("There is nothing to print")?;
    // Only the user can read this folder, unlike the one for temporary files on some systems.
    let folder = app.path().app_cache_dir().map_err(text)?.join("print");
    let file = printout(&folder, &stem(main), &contents)?;
    open_outside(&file).map_err(|e| format!("Can't open the PDF to print: {e}"))
}

/// Writes a PDF to print, and removes the ones from before.
fn printout(folder: &Path, name: &str, contents: &[u8]) -> Result<PathBuf> {
    let failed = |e: std::io::Error| format!("Can't write to {}: {e}", folder.display());
    std::fs::create_dir_all(folder).map_err(failed)?;
    for old in std::fs::read_dir(folder).map_err(failed)?.flatten() {
        // Windows keeps files that are still open.
        let _ = std::fs::remove_file(old.path());
    }
    let mut names = std::iter::once(format!("{name}.pdf"));
    let mut more = (2..100).map(|i| format!("{name} {i}.pdf"));
    let free = names.by_ref().chain(more.by_ref());
    let file = free.map(|n| folder.join(n)).find(|f| !f.exists());
    let file = file.ok_or("Close the printouts that are open in other programs first")?;
    std::fs::write(&file, contents).map_err(failed)?;
    Ok(file)
}

/// Opens a file in the program that the user has for it.
fn open_outside(file: &Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(file)
        .spawn()
        .map(drop)
}

/// Objects of the same kind as one, that have some properties in common with it.
#[tauri::command(async)]
pub fn similar(
    workspace: State<Workspace>,
    place: Place,
    object: u32,
    conditions: Vec<Condition>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].similar(object, &conditions))
}

#[derive(Serialize)]
pub struct Difference {
    change: Change,
    /// Why it can't be made.
    problem: Option<String>,
}

#[derive(Serialize)]
pub struct Comparison {
    differences: Vec<Difference>,
    /// What the schematic could take over instead.
    back: Vec<BackChange>,
}

/// The libraries that a project's footprints can come from: its own, those that are open, and
/// those beside it.
fn footprints(workspace: &Workspace, project: &Project) -> FootprintLibraries {
    let own = project.documents.iter().filter(|d| d.exists);
    let own = own.map(|d| d.path.clone());
    let beside = project
        .path
        .parent()
        .and_then(|f| std::fs::read_dir(f).ok());
    let beside = beside.into_iter().flatten();
    let beside = beside.filter_map(|entry| Some(entry.ok()?.path()));
    FootprintLibraries::new(own.chain(workspace.open_paths()).chain(beside))
}

/// Lists what would have to change on a board to match the project's schematic.
#[tauri::command(async)]
pub fn compare_board(
    workspace: State<Workspace>,
    path: PathBuf,
    board: PathBuf,
) -> Result<Comparison> {
    let (project, netlist) = compiled(&workspace, &path)?;
    let wanted = wanted(&project.options, &netlist);
    let changes = workspace.ask(&board, |editor| {
        let mut changes = editor.compare_with(&wanted)?;
        changes.extend(editor.compare_colors(&wanted, &project.net_colors)?);
        engine::Result::Ok(changes)
    });
    let changes = changes.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)?;
    let back = back_changes(&netlist, &project.options, &changes);
    let mut libraries = footprints(&workspace, &project);
    let differences = changes.into_iter().map(|change| {
        let problem = change.footprint().and_then(|(name, library)| match name {
            "" => Some("The schematic gives no footprint".to_owned()),
            _ if libraries.find(name, library).is_some() => None,
            _ => Some(format!("Footprint not found: {name}")),
        });
        Difference { change, problem }
    });
    Ok(Comparison {
        differences: differences.collect(),
        back,
    })
}

/// Makes some of those changes, as one step.
#[tauri::command(async)]
pub fn update_board(
    workspace: State<Workspace>,
    path: PathBuf,
    board: PathBuf,
    changes: Vec<Change>,
) -> Result<Changed> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    let mut libraries = footprints(&workspace, &project);
    let needed = changes.iter().filter_map(Change::footprint);
    let found = needed.map(|(name, library)| libraries.find(name, library));
    let clipboard = Clipboard::with_footprints(found.collect());
    let edit = Edit::Synchronize { changes };
    let outcome = workspace.edit(&board, |editor| editor.apply(0, &edit, &clipboard));
    let outcome = outcome.map_err(text)?.ok_or(READ_ONLY)?;
    changed(workspace, board, outcome)
}

/// The nets of a page that are drawn in their own colors. Those of a sheet are in its project, and some may
/// have been chosen since that was written.
#[tauri::command(async)]
pub fn colored_nets(
    workspace: State<Workspace>,
    place: Place,
    project: Option<PathBuf>,
    pending: Vec<(String, Option<Rgb>)>,
) -> Result<Vec<Colored>> {
    let document = place.open(&workspace)?;
    if document.kind == Kind::Board {
        return Ok(document.pages[place.page].colored_nets());
    }
    let Some(project) = project.filter(|_| document.kind == Kind::Schematic) else {
        return Ok(Vec::new());
    };
    // Most projects have none, and then there is no need to look at the others' sheets.
    let own = Project::open(&project).map_err(|e| format!("Can't open the project: {e}"))?;
    if own.net_colors.is_empty() && pending.is_empty() {
        return Ok(Vec::new());
    }
    let (mut project, netlist) = compiled(&workspace, &project)?;
    project.color_nets(&pending);
    Ok(project.colored_nets(&netlist, &place.path))
}

/// The names that the net of an object on a sheet has in the project. There can be several, if the sheet is
/// used more than once, or if it is a bus.
#[tauri::command(async)]
pub fn project_nets(
    workspace: State<Workspace>,
    project: PathBuf,
    path: PathBuf,
    object: u32,
) -> Result<Vec<String>> {
    let (_, netlist) = compiled(&workspace, &project)?;
    Ok(netlist.nets_at(&path, object))
}

/// Gives nets of a project's sheets colors, or takes them away.
#[tauri::command(async)]
pub fn set_net_colors(path: PathBuf, colors: Vec<(String, Option<Rgb>)>) -> Result<()> {
    let saved = Project::save_net_colors(&path, &colors);
    saved.map_err(|e| format!("Can't change the project: {e}"))
}

/// Takes the colors away from all nets on a project's sheets.
#[tauri::command(async)]
pub fn clear_net_colors(path: PathBuf) -> Result<()> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    let all = project.net_colors.into_iter().map(|(name, _)| (name, None));
    set_net_colors(path, all.collect())
}

/// What files say about people and their computers, as they are on the disk. That is what somebody gets who
/// is sent them.
#[tauri::command(async)]
pub fn personal_information(paths: Vec<PathBuf>) -> Vec<(PathBuf, Option<Privacy>)> {
    let own = |path: PathBuf| {
        let found = std::fs::read(&path)
            .ok()
            .map(|bytes| engine::inspect(&bytes));
        (path, found)
    };
    paths.into_iter().map(own).collect()
}

/// Writes copies of files into a folder, without what was chosen, and says what they still tell. The files themselves
/// stay as they are.
#[tauri::command(async)]
pub fn clean_copies(
    paths: Vec<PathBuf>,
    folder: PathBuf,
    kinds: BTreeSet<Personal>,
) -> Result<Vec<(PathBuf, Option<Privacy>)>> {
    // Files of a project keep their places next to each other, because it looks for them there.
    let mut base = paths
        .first()
        .and_then(|p| p.parent())
        .ok_or("There is no file")?;
    while !paths.iter().all(|p| p.starts_with(base)) {
        base = base.parent().ok_or("These files are on different drives")?;
    }
    let mut copies = Vec::new();
    for path in &paths {
        let to = folder.join(path.strip_prefix(base).unwrap_or(path));
        // Checked for all before the first is written, so that there is never half a project.
        if to.exists() {
            return Err(format!(
                "{} is there already. Choose an empty folder",
                to.display()
            ));
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let bytes = std::fs::read(path).map_err(|e| format!("Can't read {name}: {e}"))?;
        let cleaned = engine::clean(&bytes, &kinds);
        copies.push((
            to,
            cleaned.ok_or_else(|| format!("{name} can't be cleaned"))?,
        ));
    }
    let mut written = Vec::new();
    for (to, bytes) in copies {
        let failed = |e: std::io::Error| format!("Can't write {}: {e}", to.display());
        std::fs::create_dir_all(to.parent().unwrap_or(&folder)).map_err(failed)?;
        std::fs::write(&to, &bytes).map_err(failed)?;
        written.push((to, Some(engine::inspect(&bytes))));
    }
    Ok(written)
}

/// Lists what a project's rules don't allow.
#[tauri::command(async)]
pub fn validate(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<Violation>> {
    let (project, netlist) = compiled(&workspace, &path)?;
    Ok(check(&project.options, &netlist))
}

/// Checks a board against its design rules.
#[tauri::command(async)]
pub fn check_rules(
    workspace: State<Workspace>,
    path: PathBuf,
    which: RuleSet,
) -> Result<Vec<Violation>> {
    let document = workspace.open(&path).map_err(text)?;
    let mut found = document.pages.first().map(|p| p.check_rule_set(which));
    for violation in found.iter_mut().flatten() {
        violation.path = Some(path.clone());
    }
    Ok(found.unwrap_or_default())
}

/// Which kinds of design rule are checked, if the board says so.
#[tauri::command(async)]
pub fn rule_sets(workspace: State<Workspace>, path: PathBuf) -> Result<Option<Checks>> {
    let document = workspace.open(&path).map_err(text)?;
    Ok(document.pages.first().and_then(|p| p.checks()))
}

/// The design rules of a board, and the kinds of rule there are.
#[tauri::command(async)]
pub fn rules(
    workspace: State<Workspace>,
    path: PathBuf,
) -> Result<(Vec<DesignRule>, Vec<RuleKind>)> {
    let rules = workspace.ask(&path, Editor::rules).map_err(text)?;
    Ok((rules.ok_or(READ_ONLY)?.map_err(text)?, rule_kinds()))
}

/// How many objects a rule's scope applies to. The error is the part that isn't understood.
#[tauri::command(async)]
pub fn matching(workspace: State<Workspace>, place: Place, scope: String) -> Result<usize> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].matching(&scope)?.len())
}

/// The layer stack of a board, from the top.
#[tauri::command(async)]
pub fn stack(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<StackLayer>> {
    let stack = workspace.ask(&path, Editor::stack).map_err(text)?;
    stack.ok_or(READ_ONLY)?.map_err(text)
}

/// What a Component Rule Check finds, with the page of each component.
#[tauri::command(async)]
pub fn component_problems(
    workspace: State<Workspace>,
    path: PathBuf,
) -> Result<Vec<(usize, String)>> {
    let found = workspace.ask(&path, Editor::problems).map_err(text)?;
    found.ok_or(READ_ONLY.to_owned())
}

/// What there is on a board.
#[tauri::command(async)]
pub fn board_information(workspace: State<Workspace>, place: Place) -> Result<Vec<Fact>> {
    Ok(place.open(&workspace)?.pages[place.page].facts())
}

/// What to look at before a board is ordered.
#[tauri::command(async)]
pub fn before_order(workspace: State<Workspace>, place: Place) -> Result<Readiness> {
    Ok(place.open(&workspace)?.pages[place.page].readiness())
}

/// Writes a board as a STEP file. Returns what isn't in it as it should be.
#[tauri::command(async)]
pub fn export_step(
    workspace: State<Workspace>,
    place: Place,
    to: PathBuf,
    how: StepOptions,
) -> Result<Vec<String>> {
    let document = place.open(&workspace)?;
    let stack = workspace.ask(&place.path, Editor::stack).map_err(text)?;
    let stack = stack.and_then(engine::Result::ok).unwrap_or_default();
    let (file, warnings) = engine::export_step(&document.pages[place.page], &stack, &how);
    std::fs::write(&to, file).map_err(|e| format!("Can't write {}: {e}", to.display()))?;
    Ok(warnings)
}

/// How long the tracks and arcs among some objects are together, in mils, and how many there are.
#[tauri::command(async)]
pub fn length_of(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
) -> Result<(f64, usize)> {
    Ok(place.open(&workspace)?.pages[place.page].length_of(&objects))
}

/// The nearest points of the copper of two objects.
#[tauri::command(async)]
pub fn nearest(
    workspace: State<Workspace>,
    place: Place,
    one: u32,
    other: u32,
) -> Result<([f64; 2], [f64; 2])> {
    let document = place.open(&workspace)?;
    let found = document.pages[place.page].nearest(one, other);
    found.ok_or_else(|| "Only distances between copper can be measured".to_owned())
}

/// The pins of a symbol in a library, and how many parts it has.
#[tauri::command(async)]
pub fn pins(workspace: State<Workspace>, place: Place) -> Result<(Vec<PinEntry>, usize)> {
    let pins = workspace.ask(&place.path, |editor| {
        let pins = editor.pins(place.page)?;
        engine::Result::Ok((pins, editor.parts(place.page)))
    });
    pins.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)
}

/// The corners of a board's border, and then the middle of each side.
#[tauri::command(async)]
pub fn border(workspace: State<Workspace>, place: Place) -> Result<Vec<[f64; 2]>> {
    let border = workspace.ask(&place.path, Editor::border).map_err(text)?;
    border.ok_or(READ_ONLY)?.map_err(text)
}

/// Points around the border as it would be after a change.
#[tauri::command(async)]
pub fn border_after(
    workspace: State<Workspace>,
    place: Place,
    change: BorderChange,
) -> Result<Vec<[f64; 2]>> {
    let after = workspace.ask(&place.path, |editor| editor.border_after(&change));
    after.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)
}

/// What was copied from a sheet, for Smart Paste.
#[tauri::command]
pub fn copied(workspace: State<Workspace>) -> Vec<Copied> {
    workspace.clipboard().contents()
}

/// The classes of objects of a board.
#[tauri::command(async)]
pub fn classes(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<ObjectClass>> {
    let classes = workspace.ask(&path, Editor::classes).map_err(text)?;
    classes.ok_or(READ_ONLY)?.map_err(text)
}

/// The sizes of teardrops that a board has in its file.
#[tauri::command(async)]
pub fn teardrop_options(workspace: State<Workspace>, path: PathBuf) -> Result<TeardropOptions> {
    let options = workspace.ask(&path, Editor::teardrop_options);
    options.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)
}

/// How many teardrops there would be, and where there can't be any.
#[tauri::command(async)]
pub fn plan_teardrops(
    workspace: State<Workspace>,
    place: Place,
    options: TeardropOptions,
) -> Result<(usize, Vec<Failed>)> {
    let document = place.open(&workspace)?;
    let found = document.pages[place.page].teardrops(&options);
    Ok((found.added.len(), found.failed))
}

/// Which of some objects are locked.
#[tauri::command(async)]
pub fn locked(workspace: State<Workspace>, place: Place, objects: Vec<u32>) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].locked(&objects))
}

/// Finds a way for a track.
#[tauri::command(async)]
pub fn route(workspace: State<Workspace>, place: Place, request: Request) -> Result<Route> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].route(&request))
}

/// The differential pairs of a board.
#[tauri::command(async)]
pub fn pairs(workspace: State<Workspace>, place: Place) -> Result<Vec<Pair>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].pairs().to_vec())
}

/// Finds ways for both nets of a pair.
#[tauri::command(async)]
pub fn route_pair(
    workspace: State<Workspace>,
    place: Place,
    request: PairRequest,
) -> Result<PairRoute> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].route_pair(&request))
}

/// Bends that make a connection longer, or nothing if the object can't have any.
#[tauri::command(async)]
pub fn tune(
    workspace: State<Workspace>,
    place: Place,
    request: TuneRequest,
) -> Result<Option<Tuned>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].tune(&request))
}

/// The polygons of a board, or only those that some objects are or belong to.
#[tauri::command(async)]
pub fn polygons(
    workspace: State<Workspace>,
    place: Place,
    objects: Option<Vec<u32>>,
) -> Result<Vec<PolygonEntry>> {
    let document = place.open(&workspace)?;
    let page = &document.pages[place.page];
    let mut polygons = page.polygons();
    if let Some(objects) = objects {
        let wanted: Vec<_> = objects.iter().filter_map(|o| page.polygon_of(*o)).collect();
        polygons.retain(|p| wanted.contains(&p.index));
    }
    Ok(polygons)
}

/// The parts of the internal planes of a board.
#[tauri::command(async)]
pub fn planes(workspace: State<Workspace>, place: Place) -> Result<Vec<PlanePart>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].planes())
}

/// The part of an internal plane at a point, if the layer is one.
#[tauri::command(async)]
pub fn plane_at(
    workspace: State<Workspace>,
    place: Place,
    layer: i32,
    at: [f64; 2],
) -> Result<Option<PlanePart>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].plane_at(layer, at))
}

/// How long the tracks of each net are.
#[tauri::command(async)]
pub fn net_lengths(workspace: State<Workspace>, place: Place) -> Result<Vec<NetLength>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].net_lengths())
}

/// What a new track would start from.
#[derive(Serialize)]
pub struct RouteStart {
    net: Option<String>,
    /// The copper layers of what is there, or none if nothing is.
    layers: Vec<i32>,
    /// The width of the track there, which the new one goes on with. None at pads and vias.
    width: Option<f64>,
}

#[tauri::command(async)]
pub fn route_start(workspace: State<Workspace>, place: Place, at: [f64; 2]) -> Result<RouteStart> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let pieces = page.copper();
    let point = Outline::line(vec![at], 0.0);
    let here = pieces
        .iter()
        .filter(|p| p.outline.distance(&point, 1.0) <= 0.0);
    let here: Vec<_> = here.collect();
    // Pads and tracks count before poured copper, which has no anchors.
    let found = here.iter().find(|p| !p.anchors.is_empty()).or(here.first());
    // A track that ends on a via can go on wherever the via goes.
    let same = here
        .iter()
        .filter(|p| !p.anchors.is_empty() && Some(p.net) == found.map(|f| f.net));
    let is_track = |p: &&&Copper| matches!(page.objects[p.object as usize].kind, "Track" | "Arc");
    let tracks = same.clone().filter(is_track);
    let width = match same.clone().all(|p| is_track(&p)) {
        true => tracks.map(|p| 2.0 * p.outline.radius).reduce(f64::max),
        false => None,
    };
    let layers = same.fold(found.map_or(0, |p| p.layers), |all, p| all | p.layers);
    let on = (0..32).filter(|bit| layers >> bit & 1 == 1);
    Ok(RouteStart {
        net: found.and_then(|p| Some(page.nets.get(p.net? as usize)?.name.clone())),
        layers: on.map(|bit| bit + 1).collect(),
        width,
    })
}

/// What the rules prefer for new tracks and vias.
#[tauri::command(async)]
pub fn route_sizes(
    workspace: State<Workspace>,
    place: Place,
    net: Option<String>,
    layer: i32,
) -> Result<Option<Sizes>> {
    let document = place.open(&workspace)?;
    let net = net.unwrap_or_default();
    Ok(document.pages[place.page].sizes_for(&net, layer))
}

#[derive(Serialize)]
pub struct Annotated {
    path: PathBuf,
    /// Records of designators with their new texts.
    designators: Vec<(u32, String)>,
}

/// Works out new designators for a project, and leaves changing the sheets to the interface.
#[tauri::command(async)]
pub fn annotate(
    workspace: State<Workspace>,
    path: PathBuf,
    how: Annotation,
) -> Result<Vec<Annotated>> {
    let (project, netlist) = compiled(&workspace, &path)?;
    let sheets = engine::annotate(&project.options, &netlist, how).into_iter();
    let sheets = sheets.map(|(path, designators)| Annotated { path, designators });
    Ok(sheets.collect())
}

#[derive(Serialize)]
pub struct Sheet {
    path: PathBuf,
    /// File names of the sheets its sheet symbols stand for.
    children: Vec<String>,
}

/// Reads schematic sheets and says which sheets they contain. Files that can't be read have none.
#[tauri::command(async)]
pub fn hierarchy(workspace: State<Workspace>, paths: Vec<PathBuf>) -> Vec<Sheet> {
    let children = |path: &Path| {
        let Ok(document) = workspace.open(path) else {
            return Vec::new();
        };
        let objects = document.pages.iter().flat_map(|p| &p.objects);
        let files = objects.filter(|o| o.kind == "Sheet Symbol File Name");
        files
            .map(|o| o.name.rsplit('\\').next().unwrap_or(&o.name).to_owned())
            .collect()
    };
    paths
        .into_iter()
        .map(|path| Sheet {
            children: children(&path),
            path,
        })
        .collect()
}

#[derive(Serialize)]
pub struct DocumentReply {
    path: PathBuf,
    kind: Kind,
    warnings: Vec<String>,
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
    Ok(DocumentReply {
        kind: document.kind,
        warnings: document.warnings.clone(),
        pages: pages.collect(),
        path,
        state,
    })
}

fn text(error: impl std::fmt::Display) -> String {
    let error = error.to_string();
    let mut letters = error.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

const READ_ONLY: &str = "This kind of file can't be edited yet";

/// A document after a change, and where to look.
#[derive(Serialize)]
pub struct Changed {
    document: DocumentReply,
    page: usize,
    /// What to select, if the change says.
    objects: Vec<u32>,
}

fn changed(workspace: State<Workspace>, path: PathBuf, outcome: Outcome) -> Result<Changed> {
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

#[derive(Serialize)]
pub struct BoardFile {
    document: String,
    size: [f64; 2],
}

/// Looks at a board that is to go into a panel.
#[tauri::command(async)]
pub fn board_file(workspace: State<Workspace>, panel: PathBuf, path: PathBuf) -> Result<BoardFile> {
    if panel == path {
        return Err("A panel can't have itself in it".to_owned());
    }
    let folder = panel.parent().unwrap_or(Path::new(""));
    let document = relative_name(folder, &path).ok_or("The board is on another drive")?;
    let file = workspace.open(&path).map_err(text)?;
    let bounds = file.pages.first().and_then(|p| p.board_bounds());
    let [left, bottom, right, top] = bounds.ok_or("The file is no board with a shape")?;
    let size = [right - left, top - bottom];
    Ok(BoardFile { document, size })
}

/// Lists objects with their properties: all of a page, or some.
#[tauri::command(async)]
pub fn list_objects(
    workspace: State<Workspace>,
    place: Place,
    objects: Option<Vec<u32>>,
) -> Result<Listing> {
    // As many as a window can show without a delay.
    const MANY: usize = 2000;
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].listed(objects.as_deref(), MANY))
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
pub fn copy(workspace: State<Workspace>, place: Place, objects: Vec<u32>) -> Result<()> {
    let copy = |editor: &Editor| match &objects[..] {
        [] => editor.copy_component(place.page),
        objects => editor.copy(place.page, objects),
    };
    let copied = workspace.ask(&place.path, copy).map_err(text)?;
    workspace.set_clipboard(copied.ok_or(READ_ONLY)?.map_err(text)?);
    Ok(())
}

/// The place nearest to a point that a wire can connect to, relative to the scene's origin.
#[tauri::command]
pub fn connection(
    workspace: State<Workspace>,
    place: Place,
    at: [f64; 2],
    reach: f64,
) -> Result<Option<[f64; 2]>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let [x, y] = page.scene.origin;
    let found = page.connection_near([at[0] + x, at[1] + y], reach);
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

/// Writes a project that has no files yet.
#[tauri::command(async)]
pub fn create_project(path: PathBuf) -> Result<()> {
    Project::create(&path).map_err(text)
}

/// The parts of sheets with their parameters and footprints.
#[tauri::command(async)]
pub fn part_rows(
    workspace: State<Workspace>,
    paths: Vec<PathBuf>,
) -> Result<Vec<(PathBuf, Vec<PartRow>)>> {
    let rows = paths.into_iter().map(|path| {
        let rows = workspace.ask(&path, Editor::part_rows).map_err(text)?;
        Ok((path, rows.ok_or(READ_ONLY)?.map_err(text)?))
    });
    rows.collect()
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

#[tauri::command(async)]
pub fn add_to_project(project: PathBuf, files: Vec<PathBuf>) -> Result<()> {
    Project::add_files(&project, &files).map_err(text)
}

/// Takes a file out of a project, and leaves it on the disk.
#[tauri::command(async)]
pub fn remove_from_project(project: PathBuf, file: PathBuf) -> Result<()> {
    Project::remove_file(&project, &file).map_err(text)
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
    open_document(workspace, to.unwrap_or(path))
}

#[tauri::command]
pub fn close_document(workspace: State<Workspace>, path: PathBuf) {
    workspace.close(&path);
}

#[derive(Serialize)]
pub struct PageReply {
    origin: [f64; 2],
    datum: [f64; 2],
    area: [f32; 4],
    metric: bool,
    layers: Vec<LayerInfo>,
    components: Vec<Entry>,
    nets: Vec<NetEntry>,
    /// Designators of the pins or pads, in a library.
    pins: Vec<String>,
    /// The pads of a footprint.
    pads: Vec<Entry>,
    /// How many objects there are.
    objects: usize,
    /// The component's name, in a library.
    component: String,
    /// What the Properties panel shows when nothing is selected.
    sections: Vec<Section>,
}

#[derive(Serialize)]
pub struct Entry {
    object: u32,
    name: String,
}

#[derive(Serialize)]
pub struct NetEntry {
    name: String,
    /// Pins or pads on the net.
    nodes: usize,
    /// Its color on boards, if it isn't the usual one, and whether its copper has it.
    #[serde(flatten)]
    color: NetColor,
}

#[tauri::command(async)]
pub fn page_info(workspace: State<Workspace>, place: Place) -> Result<PageReply> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let objects = page.objects.iter().enumerate();
    let components = objects.filter(|(_, o)| matches!(o.kind, "Part" | "Component"));
    let nodes = |net: &engine::Net| {
        let objects = net.objects.iter().filter_map(|&o| page.object(o));
        objects.filter(|o| matches!(o.kind, "Pin" | "Pad")).count()
    };
    let named = |kind: &str| -> Vec<Entry> {
        let objects = page.objects.iter().enumerate();
        let found = objects.filter(|(_, o)| o.kind == kind);
        found
            .map(|(i, o)| Entry {
                object: i as u32,
                name: o.name.clone(),
            })
            .collect()
    };
    Ok(PageReply {
        origin: page.scene.origin,
        datum: page.datum,
        area: page.area,
        metric: page.metric,
        pins: match document.kind {
            Kind::SymbolLibrary => named("Pin").into_iter().map(|e| e.name).collect(),
            Kind::FootprintLibrary => named("Pad").into_iter().map(|e| e.name).collect(),
            _ => Vec::new(),
        },
        pads: match document.kind {
            Kind::FootprintLibrary => named("Pad"),
            _ => Vec::new(),
        },
        objects: page.objects.len(),
        component: page.component.clone(),
        sections: page.own_properties(),
        layers: page.layers.clone(),
        components: components
            .map(|(i, o)| Entry {
                object: i as u32,
                name: o.name.clone(),
            })
            .collect(),
        nets: page
            .nets
            .iter()
            .map(|n| NetEntry {
                name: n.name.clone(),
                nodes: nodes(n),
                color: n.color,
            })
            .collect(),
    })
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

/// A board in space, with its thickness in mils.
#[tauri::command(async)]
pub fn board_solid(workspace: State<Workspace>, place: Place) -> Result<(Solid, f64)> {
    let document = place.open(&workspace)?;
    let stack = workspace.ask(&place.path, Editor::stack).map_err(text)?;
    let layers = stack.and_then(engine::Result::ok).unwrap_or_default();
    Ok(document.pages[place.page].solid().stacked(&layers))
}

/// Models of parts, by their ids. For each: the length of its id and the id, how many colors it has, and for
/// each of those the color, or -1 if it has none, how many corners there are, and six numbers for each: where
/// it is and which way the surface looks. Everything takes four bytes, and the id is filled up to that.
#[tauri::command(async)]
pub fn board_models(
    workspace: State<Workspace>,
    place: Place,
    ids: Vec<String>,
) -> Result<Response> {
    let document = place.open(&workspace)?;
    let mut bytes: Vec<u8> = Vec::new();
    for (id, model) in document.pages[place.page].models(&ids) {
        bytes.extend((id.len() as u32).to_le_bytes());
        bytes.extend(id.bytes());
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend((model.patches.len() as u32).to_le_bytes());
        for patch in &model.patches {
            // Nothing is quite invisible, so that 0 can stand for no color.
            let color = patch
                .color
                .map_or(0, |[r, g, b, a]| u32::from_be_bytes([a, r, g, b]));
            bytes.extend(color.to_le_bytes());
            bytes.extend((patch.points.len() as u32).to_le_bytes());
            let corners = patch.points.iter().zip(&patch.normals);
            for (at, normal) in corners {
                bytes.extend(at.iter().chain(normal).flat_map(|v| v.to_le_bytes()));
            }
        }
    }
    Ok(Response::new(bytes))
}

/// The drawing, packed by [`scene::Scene::encode`].
#[tauri::command(async)]
pub fn page_scene(workspace: State<Workspace>, place: Place) -> Result<Response> {
    let document = place.open(&workspace)?;
    Ok(Response::new(document.pages[place.page].scene.encode()))
}

/// Whether a layer of the scene counts, given the ids of the layers on show. Schematics have no
/// layers to hide.
fn visible<'a>(page: &'a Page, shown: &'a [i32]) -> impl Fn(usize) -> bool + 'a {
    move |i| page.layers.get(i).is_none_or(|l| shown.contains(&l.id))
}

#[tauri::command]
pub fn hit(
    workspace: State<Workspace>,
    place: Place,
    at: [f32; 2],
    reach: f32,
    shown: Vec<i32>,
) -> Result<Vec<Summary>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    // Layers come in the order they are drawn in, and pages without any are in the right order.
    let order = |i: usize| match page.layers.get(i) {
        Some(layer) => shown.iter().position(|id| *id == layer.id),
        None => Some(i),
    };
    let found = page.hit(at, reach, order);
    Ok(found.into_iter().filter_map(|o| summary(page, o)).collect())
}

#[tauri::command]
pub fn select_area(
    workspace: State<Workspace>,
    place: Place,
    area: [f32; 4],
    touching: bool,
    shown: Vec<i32>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    Ok(page.in_area(area, touching, visible(page, &shown)))
}

/// Objects that a line of two points touches, or that a line of more goes around, maybe only among some.
#[tauri::command(async)]
pub fn select_by_line(
    workspace: State<Workspace>,
    place: Place,
    line: Vec<[f32; 2]>,
    among: Option<Vec<u32>>,
    shown: Vec<i32>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    Ok(page.by_line(&line, among.as_deref(), visible(page, &shown)))
}

/// Which of some objects are in an area.
#[tauri::command]
pub fn select_among(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
    area: [f32; 4],
    touching: bool,
    shown: Vec<i32>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    Ok(page.among(&objects, area, touching, visible(page, &shown)))
}

/// Objects of some kinds, with their names.
#[tauri::command(async)]
pub fn named(
    workspace: State<Workspace>,
    place: Place,
    kinds: Vec<String>,
) -> Result<Vec<(u32, String)>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].named(&kinds))
}

/// Finds what one of the commands of the Select menu selects.
#[tauri::command(async)]
pub fn select_group(
    workspace: State<Workspace>,
    place: Place,
    group: Group,
    shown: Vec<i32>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    Ok(page.group(&group, visible(page, &shown)))
}

#[derive(Serialize)]
pub struct Summary {
    object: u32,
    kind: &'static str,
    name: String,
    net: Option<String>,
    owner: Option<String>,
}

fn summary(page: &Page, object: u32) -> Option<Summary> {
    let found = page.object(object)?;
    let owner = found
        .owner
        .and_then(|o| page.object(o))
        .map(|o| o.name.clone());
    let net = page.net_name(object).map(str::to_owned);
    Some(Summary {
        object,
        kind: found.kind,
        name: found.name.clone(),
        net,
        owner,
    })
}

#[derive(Serialize)]
pub struct Description {
    /// The first few objects.
    objects: Vec<Summary>,
    /// How many there are of each kind, in all.
    kinds: BTreeMap<&'static str, usize>,
    /// Of the object, or what several of one kind have in common.
    sections: Vec<Section>,
    /// The objects with everything they are made of, which is what to highlight.
    members: Vec<u32>,
    bounds: Option<[f32; 4]>,
    /// The bounds of each object, for drawing boxes around them. Only for the first few.
    boxes: Vec<[f32; 4]>,
    /// The points a single object can be reshaped by, relative to the scene's origin.
    handles: Vec<[f64; 2]>,
    /// How many of the handles, at the end, are the middles of sides, as polygons have them.
    sides: usize,
}

#[tauri::command(async)]
pub fn describe(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
) -> Result<Description> {
    const MANY: usize = 200;
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let mut members: Vec<_> = objects.clone();
    if objects.len() <= MANY {
        members = objects.iter().flat_map(|&o| page.members(o)).collect();
    }
    members.sort_unstable();
    members.dedup();
    let boxes = objects.iter().take(MANY).filter_map(|&o| page.box_of(o));
    // Several pieces of copper can be one polygon.
    let polygon = objects.first().and_then(|o| page.polygon_of(*o));
    let is_one = |o: &u32| page.polygon_of(*o) == polygon;
    let single = match objects[..] {
        [object] => Some(object),
        [object, ..] if polygon.is_some() && objects.iter().all(is_one) => Some(object),
        _ => None,
    };
    let handles: Vec<[f64; 2]> = match single {
        Some(object) => {
            let [x, y] = page.scene.origin;
            let find = |editor: &Editor| editor.handles(place.page, object);
            let handles = workspace.ask(&place.path, find).map_err(text)?;
            let handles = handles.unwrap_or_default().into_iter();
            handles.map(|h| [h[0] - x, h[1] - y]).collect()
        }
        None => Vec::new(),
    };
    let sides = if polygon.is_some() {
        handles.len() / 2
    } else {
        0
    };
    Ok(Description {
        // They can be changed for all at once, so all of them have to agree.
        sections: page.properties_of(&objects),
        kinds: page.kinds_of(&objects),
        bounds: page.scene.bounds_of(|o| members.binary_search(&o).is_ok()),
        boxes: boxes.collect(),
        handles,
        sides,
        objects: objects
            .iter()
            .take(MANY)
            .filter_map(|&o| summary(page, o))
            .collect(),
        members,
    })
}

#[tauri::command(async)]
pub fn net_objects(workspace: State<Workspace>, place: Place, net: String) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let nets = &*document.pages[place.page].nets;
    let found = nets.iter().find(|n| n.name.eq_ignore_ascii_case(&net));
    Ok(found.map(|n| n.objects.clone()).unwrap_or_default())
}

#[derive(Serialize)]
pub struct Found {
    place: Place,
    object: u32,
    kind: &'static str,
    name: String,
}

/// Looks for text in the names of objects. `*` and `?` stand for any letters, as in Altium.
#[tauri::command(async)]
pub fn find_text(
    workspace: State<Workspace>,
    text: String,
    paths: Vec<PathBuf>,
) -> Result<Vec<Found>> {
    const LIMIT: usize = 1000;
    let pattern: Vec<_> = text.to_lowercase().chars().collect();
    let mut found = Vec::new();
    for path in paths {
        let document = open(&workspace, &path)?;
        for (index, page) in document.pages.iter().enumerate() {
            for (object, o) in page.objects.iter().enumerate() {
                // These only repeat the name of a net or component.
                let repeats =
                    matches!(o.kind, "Wire" | "Track" | "Arc" | "Via" | "Fill" | "Region");
                if repeats || !matches(&pattern, &o.name.to_lowercase()) {
                    continue;
                }
                let place = Place {
                    path: path.clone(),
                    page: index,
                };
                found.push(Found {
                    place,
                    object: object as u32,
                    kind: o.kind,
                    name: o.name.clone(),
                });
                if found.len() == LIMIT {
                    return Ok(found);
                }
            }
        }
    }
    Ok(found)
}

/// The texts of sheets that Replace Text would change, with the sheet of each.
#[tauri::command(async)]
pub fn replaceable(
    workspace: State<Workspace>,
    how: Replacement,
    paths: Vec<PathBuf>,
) -> Result<Vec<(PathBuf, Replaced)>> {
    let mut found = Vec::new();
    for path in paths {
        if Kind::of(&path) != Some(Kind::Schematic) {
            continue;
        }
        let own = workspace.ask(&path, |sheet| sheet.replaceable(&how));
        let own = own.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)?;
        found.extend(own.into_iter().map(|one| (path.clone(), one)));
    }
    Ok(found)
}

/// Whether `text` contains `pattern`, or all of it matches a pattern with wildcards.
fn matches(pattern: &[char], text: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    if !pattern.iter().any(|c| matches!(c, '*' | '?')) {
        return text.contains(&pattern.iter().collect::<String>());
    }
    // The usual way: on a mismatch, let the last star take one more letter.
    let text: Vec<_> = text.chars().collect();
    let (mut p, mut t, mut star) = (0, 0, None);
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            p = at + 1;
            t = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[derive(Serialize)]
pub struct Probe {
    place: Place,
    objects: Vec<u32>,
}

/// Finds an object on the other side of the design: from a sheet on a board, and back.
#[tauri::command(async)]
pub fn cross_probe(
    workspace: State<Workspace>,
    place: Place,
    object: u32,
    paths: Vec<PathBuf>,
) -> Result<Option<Probe>> {
    let document = place.open(&workspace)?;
    let from = &*document.pages[place.page];
    let other = match document.kind {
        Kind::Schematic => Kind::Board,
        Kind::Board => Kind::Schematic,
        _ => return Ok(None),
    };
    for path in paths.into_iter().filter(|p| Kind::of(p) == Some(other)) {
        let target = open(&workspace, &path)?;
        for (index, page) in target.pages.iter().enumerate() {
            let objects = counterpart(from, object, page);
            if !objects.is_empty() {
                return Ok(Some(Probe {
                    place: Place { path, page: index },
                    objects,
                }));
            }
        }
    }
    Ok(None)
}

/// What stands for some objects on another page.
#[tauri::command(async)]
pub fn counterparts(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
    to: Place,
) -> Result<Vec<u32>> {
    let (from, other) = (place.open(&workspace)?, to.open(&workspace)?);
    let (from, other) = (&*from.pages[place.page], &*other.pages[to.page]);
    let found = objects.iter().flat_map(|o| counterpart(from, *o, other));
    let found: std::collections::BTreeSet<u32> = found.collect();
    Ok(found.into_iter().collect())
}

#[derive(Serialize)]
pub struct Startup {
    /// Files given on the command line.
    paths: Vec<PathBuf>,
    /// Measure drawing speed and quit, instead of waiting for the user.
    benchmark: bool,
}

#[tauri::command]
pub fn startup() -> Startup {
    let paths = std::env::args_os().skip(1).map(PathBuf::from);
    Startup {
        paths: paths
            .filter(|p| p.is_file())
            .filter_map(|p| p.canonicalize().ok())
            .collect(),
        benchmark: std::env::var_os("ALTIDUMB_BENCH").is_some(),
    }
}

#[tauri::command]
pub fn finish_benchmark<R: Runtime>(app: AppHandle<R>, report: serde_json::Value) {
    if startup().benchmark {
        println!("{report:#}");
        app.exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the last printout stays.
    #[test]
    fn printouts_dont_pile_up() {
        let folder = std::env::temp_dir().join(format!("altidumb-print-{}", std::process::id()));
        let first = printout(&folder, "Board", b"one").unwrap();
        let second = printout(&folder, "Sheet", b"two").unwrap();
        assert!(!first.exists() && second == folder.join("Sheet.pdf"));
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// A project keeps its folders, the originals stay as they are, and nothing is written over.
    #[test]
    fn copies_are_beside_and_not_instead() {
        let home = std::env::temp_dir().join(format!("altidumb-copies-{}", std::process::id()));
        let (from, to) = (home.join("from"), home.join("to"));
        std::fs::create_dir_all(from.join("sheets")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let project = "[Design]\r\nAuthor=Ada Example\r\n";
        std::fs::write(from.join("a.PrjPcb"), project).unwrap();
        std::fs::write(from.join("sheets/b.Harness"), "C:\\Users\\ada\\c.txt").unwrap();
        let paths = vec![from.join("a.PrjPcb"), from.join("sheets/b.Harness")];
        let kinds = BTreeSet::from([Personal::Name, Personal::Folder]);
        let made = clean_copies(paths.clone(), to.clone(), kinds.clone()).unwrap();
        let expected = [to.join("a.PrjPcb"), to.join("sheets/b.Harness")];
        assert_eq!(
            made.iter().map(|(path, _)| path).collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>()
        );
        assert!(
            made.iter()
                .all(|(_, left)| left.as_ref().unwrap().findings.is_empty())
        );
        let read = |path: &Path| std::fs::read_to_string(path).unwrap();
        assert_eq!(read(&expected[0]), "[Design]\r\nAuthor=\r\n");
        assert_eq!(read(&expected[1]), "C:\\xxxxx\\xxx\\c.txt");
        assert_eq!(read(&paths[0]), project);
        // A second time, or into the folder that they are in, there are files already.
        assert!(clean_copies(paths.clone(), to.clone(), kinds.clone()).is_err());
        assert!(clean_copies(paths.clone(), from.clone(), kinds.clone()).is_err());
        // If only one is there, none is written.
        std::fs::remove_file(&expected[0]).unwrap();
        assert!(clean_copies(paths, to, kinds).is_err());
        assert!(!expected[0].exists());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn wildcards() {
        let matches = |pattern: &str, text| matches(&pattern.chars().collect::<Vec<_>>(), text);
        assert!(matches("can", "netcan0"));
        assert!(matches("can*tx", "can0_tx"));
        assert!(matches("r?", "r1"));
        assert!(matches("*", "x"));
        assert!(!matches("r?", "r12"));
        assert!(!matches("can*tx", "can0_rx"));
        assert!(!matches("", "x"));
    }
}
