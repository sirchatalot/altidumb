//! What Git knows about the files of a project.

use super::*;
use crate::git::{self, change};
use crate::workspace::Compared;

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
    let path = PathBuf::from(format!("[Revision {}] {}", short(&id), last(&name)));
    workspace.show_as(&path, bytes).map_err(text)?;
    Ok(path)
}

fn short(id: &str) -> String {
    id.chars().take(7).collect()
}

fn last(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// A file at a revision, by what it was called then, from the top of the repository.
#[derive(Deserialize)]
pub struct Earlier {
    id: String,
    name: String,
}

/// Shows what changed in a file from one revision to another one, or to how it is now. `path` is where it is now, or was.
#[tauri::command(async)]
pub fn compare_revisions(
    workspace: State<Workspace>,
    path: PathBuf,
    before: Earlier,
    after: Option<Earlier>,
) -> Result<Compared> {
    let read = |file: &Earlier| git::contents(&path, &file.id, &file.name);
    let old = read(&before)?;
    let new = after.as_ref().map(read).transpose()?;
    let both = match &after {
        Some(after) => format!("{} - {}", short(&before.id), short(&after.id)),
        None => short(&before.id),
    };
    let name = after.as_ref().map_or(&before.name, |a| &a.name);
    let name = PathBuf::from(format!("[Compare {both}] {}", last(name)));
    let found = workspace.compare(&name, &path, old, new);
    found.map_err(text)
}

/// What the repository could start, if something is changed in it. The other commands only work if all of it is in their
/// `allowed`, which the user has to have seen.
#[tauri::command(async)]
pub fn repository_programs(near: PathBuf) -> Result<change::Programs> {
    change::programs(&near)
}

/// What can be committed, and which branches there are.
#[tauri::command(async)]
pub fn repository(near: PathBuf) -> Result<change::Repository> {
    change::repository(&near)
}

#[tauri::command(async)]
pub fn commit_files(
    near: PathBuf,
    names: BTreeSet<String>,
    message: String,
    author: Option<(String, String)>,
    allowed: Vec<String>,
) -> Result<()> {
    change::commit(&near, &names, &message, author.as_ref(), &allowed)
}

#[tauri::command(async)]
pub fn tag_revision(
    near: PathBuf,
    id: String,
    name: String,
    message: String,
    allowed: Vec<String>,
) -> Result<()> {
    change::tag(&near, &id, &name, &message, &allowed)
}

#[tauri::command(async)]
pub fn switch_branch(
    near: PathBuf,
    name: String,
    is_new: bool,
    allowed: Vec<String>,
) -> Result<()> {
    change::switch(&near, &name, is_new, &allowed)
}

#[tauri::command(async)]
pub fn fetch_revisions(near: PathBuf, allowed: Vec<String>) -> Result<()> {
    change::fetch(&near, &allowed)
}

#[tauri::command(async)]
pub fn pull_revisions(
    near: PathBuf,
    choices: BTreeMap<String, change::Side>,
    allowed: Vec<String>,
) -> Result<change::Pulled> {
    change::pull(&near, &choices, &allowed)
}

#[tauri::command(async)]
pub fn push_revisions(near: PathBuf, allowed: Vec<String>) -> Result<()> {
    change::push(&near, &allowed)
}

/// Puts a file back to what it was at a revision.
#[tauri::command(async)]
pub fn restore_revision(path: PathBuf, before: Earlier, allowed: Vec<String>) -> Result<()> {
    change::restore(&path, &before.id, &before.name, &allowed)
}
