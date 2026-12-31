//! Files for others: bills of materials, what manufacturers need, PDFs, prints, and copies without personal information.

use super::*;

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
    let (output, chosen) = made_of(
        &workspace,
        &path,
        project.as_deref(),
        variant.as_deref(),
        kind,
    )?;
    let beside = project.as_ref().unwrap_or(&path);
    let folder = beside.with_file_name(format!("Project Outputs for {}", stem(beside)));
    let of = chosen
        .as_ref()
        .filter(|_| matches!(kind, OutputKind::Positions | OutputKind::Soldering));
    let of = of.map(|v| format!("({})", v.replace(['/', '\\', ':'], "_")));
    write_output(
        folder,
        &(stem(&path) + &of.unwrap_or_default()),
        kind,
        output,
    )
}

/// What goes into the files of a board, and the name of the variant they are for.
fn made_of(
    workspace: &Workspace,
    path: &Path,
    project: Option<&Path>,
    variant: Option<&str>,
    kind: OutputKind,
) -> Result<(engine::Output, Option<String>)> {
    let whole = project.filter(|_| variant.is_some());
    let whole = whole.map(Project::open).transpose();
    let whole = whole.map_err(|e| format!("Can't open the project: {e}"))?;
    let chosen = match &whole {
        Some(project) => variant_of(project, variant)?,
        None => None,
    };
    let name = chosen.map(|v| v.name.clone());
    let document = workspace.open_as(path, name.as_deref()).map_err(text)?;
    let page = document.pages.first().ok_or("There is no board")?;
    Ok((page.output_of(kind, chosen), name))
}

fn write_output(
    folder: PathBuf,
    board: &str,
    kind: OutputKind,
    mut output: engine::Output,
) -> Result<Made> {
    let drills = matches!(kind, OutputKind::Drills);
    if output.files.is_empty() && !(drills && folder.is_dir()) {
        output
            .warnings
            .push("There is nothing to make files of".into());
        return Err(output.warnings.join(". "));
    }
    let failed = |e: std::io::Error| format!("Can't write to {}: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let mut files = Vec::new();
    for file in output.files {
        let name = board.to_owned() + &file.ending;
        std::fs::write(folder.join(&name), file.contents).map_err(failed)?;
        files.push(name);
    }
    // Only retire previous drills after all the new ones have been written.
    if drills {
        let old = retire_drills(&folder, board, &files).map_err(failed)?;
        if files.is_empty() && old.is_empty() {
            return Err("There is nothing to make files of".into());
        }
        output.warnings.extend(old);
    }
    Ok(Made {
        folder,
        files,
        warnings: output.warnings,
    })
}

/// Only the names that the NC Drill writer produces, including blind and buried holes.
fn drill_name(name: &str, board: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(board)
        .and_then(|s| s.strip_suffix(".drl"))
    else {
        return false;
    };
    let Some(span) = rest
        .strip_prefix("_PTH_Drill")
        .or_else(|| rest.strip_prefix("_NPTH_Drill"))
    else {
        return false;
    };
    if span.is_empty() {
        return true;
    }
    let Some((from, to)) = span.strip_prefix('_').and_then(|s| s.split_once('_')) else {
        return false;
    };
    [from, to]
        .iter()
        .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

/// Make a fresh sibling so an old tool path can't be sent out with the board or overwrite a backup.
fn previous_drills(folder: &Path) -> std::io::Result<PathBuf> {
    for number in 1.. {
        let path = folder.with_file_name(format!("Previous drills {number}"));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn retire_drills(folder: &Path, board: &str, current: &[String]) -> std::io::Result<Vec<String>> {
    use std::io::Read;
    let mut saved = None;
    let mut warnings = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if current.contains(&name) || !drill_name(&name, board) {
            continue;
        }
        let mut header = [0; 64];
        let ours = entry.file_type()?.is_file() && {
            let n = std::fs::File::open(entry.path())?.read(&mut header)?;
            header[..n].starts_with(b"M48\n; GenerationSoftware,Altidumb,")
        };
        if !ours {
            warnings.push(format!(
                "Check {name} before ordering. It is not part of this export"
            ));
            continue;
        }
        let dir = match &saved {
            Some(path) => path,
            None => saved.insert(previous_drills(folder)?),
        };
        let to = dir.join(name);
        std::fs::rename(entry.path(), &to)?;
        warnings.push(format!("Moved obsolete drill file to {}", to.display()));
    }
    Ok(warnings)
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
        let own = variant.filter(|_| project.is_some());
        workspace.refresh(path).map_err(text)?;
        documents.push((path, workspace.open_as(path, own).map_err(text)?));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_drill_exports_leave_only_current_files_for_this_board() {
        let dir = std::env::temp_dir().join(format!("altidumb-drills-{}", std::process::id()));
        let folder = dir.join("Project Outputs for Test");
        let export = |endings: &[&str]| {
            let files = endings
                .iter()
                .map(|ending| engine::OutputFile {
                    ending: ending.to_string(),
                    contents: "M48\n; GenerationSoftware,Altidumb,0.6.0\n".into(),
                })
                .collect();
            write_output(
                folder.clone(),
                "A",
                OutputKind::Drills,
                engine::Output {
                    files,
                    warnings: vec![],
                },
            )
            .unwrap()
        };
        let plated = "_PTH_Drill.drl";
        let bare = "_NPTH_Drill.drl";
        let blind = "_PTH_Drill_1_2.drl";
        export(&[plated, bare, blind]);
        for other in [
            "AB_NPTH_Drill.drl",
            "A_PTH_Drill_notes.drl",
            "A_NPTH_Drill_1_3.drl",
        ] {
            std::fs::write(folder.join(other), "keep").unwrap();
        }
        let made = export(&[plated]);
        assert!(!folder.join("A_NPTH_Drill.drl").exists());
        assert!(!folder.join("A_PTH_Drill_1_2.drl").exists());
        assert_eq!(made.files, ["A_PTH_Drill.drl"]);
        assert!(
            made.warnings
                .iter()
                .any(|w| w.contains("A_NPTH_Drill_1_3.drl"))
        );
        assert!(folder.join("A_PTH_Drill.drl").is_file());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
        let saved = dir.join("Previous drills 1").join("A_NPTH_Drill.drl");
        let before = std::fs::read(&saved).unwrap();
        export(&[bare]);
        export(&[]);
        assert_eq!(std::fs::read(saved).unwrap(), before);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Gerbers and drill files name the version of the engine.
    #[test]
    fn files_for_manufacturers_say_the_version_of_the_program() {
        assert_eq!(engine::VERSION, env!("CARGO_PKG_VERSION"));
    }

    /// Texts with the name of the variant say the same as if it had been typed.
    #[test]
    fn outputs_of_a_variant_have_its_name() {
        use engine::{Edit, ItemKind, NewItem, PdfColors, Value};
        let dir = std::env::temp_dir().join(format!("altidumb-varied-{}", std::process::id()));
        // One project for texts that ask for the name, and one for the name itself.
        let outputs = |own: &str, sheet_text: &str, board_text: &str, variant: Option<&str>| {
            let folder = dir.join(own);
            std::fs::create_dir_all(&folder).unwrap();
            let place = |name: &str, kind, text: &str| {
                let path = folder.join(name);
                let mut fields = vec![("Text".into(), Value::Text(text.into()))];
                if kind == ItemKind::PcbText {
                    fields.push(("Layer".into(), Value::Choice(33)));
                }
                let item = NewItem {
                    kind,
                    points: vec![[500.0, 2000.0]],
                    motions: Vec::new(),
                    fields,
                };
                let mut editor = engine::Editor::create(&path).unwrap();
                let edit = Edit::Place { item };
                editor
                    .apply(0, &edit, &engine::Clipboard::default())
                    .unwrap();
                editor.save(Some(&path)).unwrap();
                path
            };
            let sheet = place("A.SchDoc", ItemKind::Text, sheet_text);
            let board = place("A.PcbDoc", ItemKind::PcbText, board_text);
            let project = folder.join("A.PrjPcb");
            let text = "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\n\r\n\
                        [Document2]\r\nDocumentPath=A.PcbDoc\r\n\r\n\
                        [ProjectVariant1]\r\nDescription=Export\r\nVariationCount=0\r\n";
            std::fs::write(&project, text).unwrap();
            let workspace = Workspace::default();
            let kind = OutputKind::Gerbers;
            let (gerbers, name) =
                made_of(&workspace, &board, Some(&project), variant, kind).unwrap();
            assert_eq!(name.as_deref(), variant);
            let gerbers: Vec<_> = gerbers.files.into_iter().map(|f| f.contents).collect();
            assert!(!gerbers.is_empty());
            let options = PdfOptions {
                sheet_colors: PdfColors::Color,
                board_colors: PdfColors::Color,
                composite: true,
                each_layer: false,
                bookmarks: true,
                paper: None,
            };
            let paths = [sheet, board];
            let pdf = pdf_of(&workspace, &paths, Some(&project), variant, &options).unwrap();
            (gerbers, pdf)
        };
        let varied = outputs("asked", "=VariantName", ".VariantName", Some("Export"));
        assert!(varied == outputs("typed", "Export", "Export", Some("Export")));
        let none = outputs("asked", "=VariantName", ".VariantName", None);
        assert!(none == outputs("typed", "No Variations", "No Variations", None));
        assert!(varied.0 != none.0 && varied.1 != none.1);
        std::fs::remove_dir_all(dir).unwrap();
    }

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
}
