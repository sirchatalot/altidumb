//! What Git knows about the files of a project.

use super::*;
use crate::git;

/// The states of files that are in the repository of the first one. `None` if that is in none.
#[tauri::command(async)]
pub fn version_status(paths: Vec<PathBuf>) -> Result<Option<git::Status>> {
    git::status(&paths)
}

/// The revisions of a file, or of everything in its folder.
#[tauri::command(async)]
pub fn revisions(path: PathBuf, whole_folder: bool) -> Result<Vec<git::Revision>> {
    git::revisions(&path, whole_folder)
}

/// Opens a file as it was at a revision, and returns the name of that document. It can't be changed. `near` is any file
/// of the repository, and `name` what the file was called then, from the top of the repository.
#[tauri::command(async)]
pub fn open_revision(
    workspace: State<Workspace>,
    near: PathBuf,
    id: String,
    name: String,
) -> Result<PathBuf> {
    let bytes = git::contents(&near, &id, &name)?;
    let short: String = id.chars().take(7).collect();
    let file = name.rsplit('/').next().unwrap_or(&name);
    let path = PathBuf::from(format!("[Revision {short}] {file}"));
    workspace.show_as(&path, bytes).map_err(text)?;
    Ok(path)
}
