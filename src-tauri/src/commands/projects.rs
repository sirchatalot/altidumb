//! Projects: their files, settings and variants, their nets, and what differs between sheets and board.

use super::*;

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
pub fn open_project(workspace: State<Workspace>, path: PathBuf) -> Result<ProjectReply> {
    open_in(&workspace, path)
}

fn open_in(workspace: &Workspace, path: PathBuf) -> Result<ProjectReply> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    workspace
        .set_project(Some(&project))
        .map_err(|e| format!("Can't update open documents: {e}"))?;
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

#[tauri::command]
pub fn close_project(workspace: State<Workspace>) -> Result<()> {
    workspace.set_project(None).map_err(text)
}

/// The options of a project, and those of a new one.
#[tauri::command(async)]
pub fn project_settings(path: PathBuf) -> Result<(ProjectSettings, ProjectSettings)> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    Ok((project.settings(), Project::of_sheet(&path).settings()))
}

#[tauri::command(async)]
pub fn set_project_settings(
    workspace: State<Workspace>,
    path: PathBuf,
    settings: ProjectSettings,
) -> Result<()> {
    Project::save_settings(&path, &settings)
        .map_err(|e| format!("Can't change the project: {e}"))?;
    if let Ok(project) = Project::open(&path) {
        workspace
            .refresh_project(&project)
            .map_err(|e| format!("Can't update open documents: {e}"))?;
    }
    Ok(())
}

/// The variant of a project by its name. No name stands for the design without variations.
pub(super) fn variant_of<'a>(
    project: &'a Project,
    name: Option<&str>,
) -> Result<Option<&'a Variant>> {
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
    if let Some(obstacle) = engine::obstacle(&netlist) {
        return Err(obstacle);
    }
    let wanted = wanted(&project.options, &netlist);
    let changes = workspace.ask(&board, |editor| {
        let mut changes = editor.compare_with(&wanted)?;
        changes.extend(editor.compare_colors(&wanted, &project.net_colors)?);
        engine::Result::Ok(changes)
    });
    let changes = changes.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)?;
    let back = back_changes(&netlist, &project.options, &changes);
    let (problems, _) = problems(&workspace, &project, &board, &changes)?;
    let differences = changes.into_iter().zip(problems);
    Ok(Comparison {
        differences: differences
            .map(|(change, problem)| Difference { change, problem })
            .collect(),
        back,
    })
}

type Footprints = Vec<Option<engine::LibraryFootprint>>;

/// Why each of some changes can't be made, if so, and the footprints for those that need one.
fn problems(
    workspace: &Workspace,
    project: &Project,
    board: &Path,
    changes: &[Change],
) -> Result<(Vec<Option<String>>, Footprints)> {
    let mut libraries = footprints(workspace, project);
    let needed = changes.iter().filter_map(Change::footprint);
    let found = needed.map(|(name, library)| {
        let named = (!name.is_empty()).then_some(name)?;
        libraries.find(named, library)
    });
    let found: Vec<_> = found.collect();
    let problems = workspace.ask(board, |editor| editor.problems_of(changes, &found));
    let problems = problems.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)?;
    Ok((problems, found))
}

/// Says why each of the changes that were chosen can't be made, if so. Some need others that may not be chosen.
#[tauri::command(async)]
pub fn check_changes(
    workspace: State<Workspace>,
    path: PathBuf,
    board: PathBuf,
    changes: Vec<Change>,
) -> Result<Vec<Option<String>>> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    Ok(problems(&workspace, &project, &board, &changes)?.0)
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
    let (problems, found) = problems(&workspace, &project, &board, &changes)?;
    // Nothing may be left out without a word.
    if let Some(problem) = problems.into_iter().flatten().next() {
        return Err(problem);
    }
    let clipboard = Clipboard::with_footprints(found);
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

/// Lists what a project's rules don't allow.
#[tauri::command(async)]
pub fn validate(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<Violation>> {
    let (project, netlist) = compiled(&workspace, &path)?;
    Ok(check(&project.options, &netlist))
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
    let (project, netlist) = complete(&workspace, &path)?;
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

/// Writes a project that has no files yet.
#[tauri::command(async)]
pub fn create_project(mut path: PathBuf) -> Result<PathBuf> {
    // Some save dialogs return exactly what was typed, even with an extension filter.
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"))
    {
        path.as_mut_os_string().push(".PrjPcb");
        // The dialog cannot have asked about replacing this different path.
        if path.try_exists().map_err(text)? {
            return Err(format!(
                "{} is there already. Choose another name",
                path.display()
            ));
        }
    }
    Project::create(&path).map_err(text)?;
    Ok(path)
}

/// Makes a project from one of KiCad. Returns where it is, and what is different now.
#[tauri::command(async)]
pub fn import_kicad(from: PathBuf, mut to: PathBuf) -> Result<(PathBuf, Vec<String>)> {
    let has_extension = to
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"));
    if !has_extension {
        to.as_mut_os_string().push(".PrjPcb");
    }
    let notes = engine::kicad::import(&from, &to).map_err(text)?;
    Ok((to, notes))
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

#[tauri::command(async)]
pub fn add_to_project(project: PathBuf, files: Vec<PathBuf>) -> Result<()> {
    Project::add_files(&project, &files).map_err(text)
}

/// Takes a file out of a project, and leaves it on the disk.
#[tauri::command(async)]
pub fn remove_from_project(project: PathBuf, file: PathBuf) -> Result<()> {
    Project::remove_file(&project, &file).map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_project_opens_with_or_without_the_extension() {
        let dir = std::env::temp_dir().join(format!("altidumb-project-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("lol1.PrjPcb");
        assert_eq!(create_project(dir.join("lol1")).unwrap(), project);
        assert!(project.is_file());
        assert!(!dir.join("lol1").exists());
        let workspace = Workspace::default();
        open_in(&workspace, project.clone()).unwrap();

        // The dialog didn't ask about overwriting the file with the extension.
        std::fs::write(&project, "keep this").unwrap();
        assert!(create_project(dir.join("lol1")).is_err());
        assert_eq!(std::fs::read_to_string(project).unwrap(), "keep this");
        let dotted = dir.join("rev.2.prjpcb");
        assert_eq!(create_project(dotted.clone()).unwrap(), dotted);
        open_in(&workspace, dotted).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
