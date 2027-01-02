//! What changes a repository: commits, tags, branches, and what goes to the server and comes from it.
//!
//! Programs of the repository can run here, because hooks and filters are part of how a team works. So the user is asked
//! first: [`programs`] lists what a repository could start, and nothing here begins while something on that list isn't
//! allowed. A usual clone has nothing to ask about.
//!
//! What can't be taken back easily is never done. Nothing is forced, commits aren't replaced, and files with changes that
//! aren't committed stop a pull. Files of designs can't be merged line by line, so if one was changed on both sides the
//! user says which one to keep. The other one stays in the history.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use super::{Git, Result, Seen, State, check_id, inside, is_own, start};

/// What there is to choose from.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub branch: String,
    /// The last revision is on no branch.
    pub is_detached: bool,
    pub branches: Vec<Branch>,
    pub has_server: bool,
    /// Who commits. Without it Git can't.
    pub author: Option<String>,
    /// All that could be committed, also what no project lists.
    pub files: Vec<Changed>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    /// With the server's name and a slash, if it is only there.
    pub name: String,
    pub is_on_server: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Changed {
    pub path: PathBuf,
    /// From the top of the repository, with slashes.
    pub name: String,
    pub state: State,
}

/// Whose state of a file to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Own,
    Server,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Pulled {
    /// There was nothing new.
    Nothing,
    Done,
    /// These were changed on both sides, so somebody has to choose. Nothing was done yet.
    Choose {
        files: Vec<String>,
        /// The revisions to compare.
        own: String,
        server: String,
    },
}

type Names = BTreeSet<String>;

/// A repository that may be changed.
struct Repo {
    /// For questions, which start nothing.
    git: Git,
    root: PathBuf,
}

/// The repository that a file is in, if all it could start is allowed.
fn open(near: &Path, allowed: &[String]) -> Result<Repo> {
    let repo = look(near)?;
    match repo.programs()?.iter().find(|p| !allowed.contains(p)) {
        Some(program) => Err(format!(
            "This repository would start a program that you haven't allowed: {program}"
        )),
        None => Ok(repo),
    }
}

fn look(near: &Path) -> Result<Repo> {
    let folder = near.parent().unwrap_or(near);
    // The folder can be gone on the branch that is checked out.
    let folder = folder.ancestors().find(|f| f.is_dir()).unwrap_or(folder);
    let git = Git::open(folder)?.ok_or("this file is in no Git repository")?;
    let root = git.root()?;
    let git = Git::open(&root)?.ok_or("this file is in no Git repository")?;
    Ok(Repo { git, root })
}

/// Settings that can't start anything. Whatever isn't here is shown to the user.
fn is_harmless(key: &str, value: &str) -> bool {
    let key = key.to_ascii_lowercase();
    let (section, rest) = key.split_once('.').unwrap_or((&key, ""));
    let name = rest.rsplit('.').next().unwrap_or(rest);
    match section {
        "core" => matches!(
            name,
            "repositoryformatversion"
                | "filemode"
                | "bare"
                | "logallrefupdates"
                | "ignorecase"
                | "precomposeunicode"
                | "symlinks"
                | "autocrlf"
                | "eol"
                | "safecrlf"
                | "longpaths"
                | "quotepath"
                | "abbrev"
                | "compression"
                | "untrackedcache"
                | "bigfilethreshold"
                | "commitgraph"
                | "protecthfs"
                | "protectntfs"
        ),
        // `ext::` and the like are programs.
        "remote" => {
            matches!(
                name,
                "fetch"
                    | "push"
                    | "tagopt"
                    | "prune"
                    | "promisor"
                    | "partialclonefilter"
                    | "gh-resolved"
            ) || matches!(name, "url" | "pushurl") && !value.contains("::")
        }
        "branch" => match name {
            "remote" | "pushremote" => !value.contains("::"),
            _ => name != "mergeoptions",
        },
        "lfs" => matches!(
            name,
            "repositoryformatversion" | "access" | "locksverify" | "url" | "pushurl"
        ),
        "filter" => {
            name == "required"
                || matches!(
                    value,
                    "git-lfs clean -- %f" | "git-lfs smudge -- %f" | "git-lfs filter-process"
                )
        }
        "submodule" => name == "active" || name == "url" && !value.contains("::"),
        "http" => matches!(name, "postbuffer" | "version"),
        "merge" => matches!(name, "conflictstyle" | "ff" | "renames" | "renamelimit"),
        "diff" => matches!(name, "renames" | "renamelimit" | "algorithm"),
        "commit" | "tag" => name == "gpgsign",
        "user" | "author" | "committer" | "extensions" | "pull" | "push" | "fetch" | "gc"
        | "pack" | "index" | "feature" | "color" | "init" | "status" | "advice" | "alias"
        | "gui" | "maintenance" | "rerere" => !name.contains("hook") && !name.contains("command"),
        _ => false,
    }
}

impl Repo {
    fn programs(&self) -> Result<Vec<String>> {
        let list = self.git.text(&["config", "--list", "--show-scope", "-z"])?;
        let mut parts = list.split('\0');
        let mut found = Vec::new();
        while let (Some(scope), Some(setting)) = (parts.next(), parts.next()) {
            let (key, value) = setting.split_once('\n').unwrap_or((setting, ""));
            if is_own(scope) && !is_harmless(key, value) {
                found.push(format!("{key} = {value}"));
            }
        }
        let own = self.git.text(&["rev-parse", "--git-common-dir"])?;
        let hooks = self
            .root
            .join(own.trim_end_matches(['\n', '\r']))
            .join("hooks");
        let files = std::fs::read_dir(hooks).into_iter().flatten().flatten();
        for file in files {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.ends_with(".sample") || !file.path().is_file() {
                continue;
            }
            // Another text is another program, so it is asked about again.
            let path = file.path();
            let path = path.to_string_lossy();
            let id = self
                .git
                .text(&["hash-object", "--no-filters", "--", &path])?;
            found.push(format!("hooks/{name} ({})", id.trim()));
        }
        found.sort();
        Ok(found)
    }

    fn run(&self, arguments: &[&str]) -> Result<String> {
        self.give(arguments, "")
    }

    /// Runs Git as somebody would in a terminal. `input` is for lists of files, which can be too long for arguments.
    fn give(&self, arguments: &[&str], input: &str) -> Result<String> {
        let mut command = start(&self.root)?;
        // Git would make up an address from the name of the computer, and everybody could read it.
        command.args(["-c", "user.useConfigOnly=true"]);
        // Nobody could write in an editor.
        command.env("GIT_EDITOR", "true");
        command.env("GIT_MERGE_AUTOEDIT", "no");
        command.args(arguments);
        command.stdin(Stdio::piped());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("Git: {e}"))?;
        let mut pipe = child.stdin.take();
        let output = std::thread::scope(|scope| {
            scope.spawn(move || {
                if let Some(pipe) = &mut pipe {
                    // It may end before it has read everything, and says why.
                    let _ = pipe.write_all(input.as_bytes());
                }
            });
            child.wait_with_output()
        });
        let output = output.map_err(|e| format!("Git: {e}"))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(explained(&String::from_utf8_lossy(&output.stderr)))
    }

    fn seen(&self) -> Result<Seen> {
        let list = self.git.text(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ])?;
        Ok(Seen::read(&list))
    }

    fn names(&self, arguments: &[&str]) -> Result<Names> {
        let mut all = vec!["diff", "--name-only", "--no-renames", "--no-ext-diff", "-z"];
        all.extend(arguments);
        let list = self.git.text(&all)?;
        let names = list.split('\0').filter(|n| !n.is_empty());
        Ok(names.map(str::to_owned).collect())
    }

    fn has(&self, revision: &str) -> bool {
        let arguments = ["rev-parse", "--verify", "-q", revision];
        self.git.ask(&arguments).is_ok()
    }

    fn check_no_merge(&self) -> Result<()> {
        if self.has("MERGE_HEAD") {
            return Err(
                "A merge was begun in another program. Finish it there, or take it back".into(),
            );
        }
        Ok(())
    }
}

/// What to do about it, if Git's own text doesn't help somebody who has no terminal.
fn explained(problem: &str) -> String {
    let has = |part: &str| problem.contains(part);
    if has("[rejected]") || has("non-fast-forward") || has("fetch first") {
        return "The server has newer revisions. Pull first".to_owned();
    }
    if has("tell me who you are")
        || has("empty ident name")
        || has("no name was given")
        || has("no email was given")
    {
        return "Git doesn't know your name and address".to_owned();
    }
    let lines = problem.lines().map(str::trim_end);
    let lines = lines.filter(|l| !l.is_empty() && !l.starts_with("hint:"));
    let lines: Vec<_> = lines
        .map(|l| {
            l.trim_start_matches("fatal: ")
                .trim_start_matches("error: ")
        })
        .take(8)
        .collect();
    format!("Git: {}", lines.join("\n"))
}

/// With a zero after each, as Git reads lists.
fn listed<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    names.into_iter().flat_map(|n| [n, "\0"]).collect()
}

const FROM_INPUT: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

/// What the repository could start when something is changed in it, as a user can read it.
#[derive(Debug, PartialEq, Serialize)]
pub struct Programs {
    /// The top folder, because what is allowed for one repository isn't for others.
    pub root: PathBuf,
    pub list: Vec<String>,
}

pub fn programs(near: &Path) -> Result<Programs> {
    let repo = look(near)?;
    Ok(Programs {
        list: repo.programs()?,
        root: repo.root,
    })
}

/// What can be committed, and which branches there are.
pub fn repository(near: &Path) -> Result<Repository> {
    let repo = look(near)?;
    let seen = repo.seen()?;
    let list = repo.git.text(&[
        "for-each-ref",
        "--format=%(refname)",
        "refs/heads",
        "refs/remotes",
    ])?;
    let own = list.lines().filter_map(|l| l.strip_prefix("refs/heads/"));
    let own: BTreeSet<&str> = own.collect();
    let branches = list.lines().filter_map(|line| {
        if let Some(name) = line.strip_prefix("refs/heads/") {
            return Some((name, false));
        }
        let name = line.strip_prefix("refs/remotes/")?;
        let (_, short) = name.split_once('/')?;
        // Those that are here too are listed once.
        (short != "HEAD" && !own.contains(short)).then_some((name, true))
    });
    let branches = branches.map(|(name, is_on_server)| Branch {
        name: name.to_owned(),
        is_on_server,
    });
    let setting = |key: &str| {
        let value = repo.git.text(&["config", key]).unwrap_or_default();
        let value = value.trim().to_owned();
        (!value.is_empty()).then_some(value)
    };
    let author = setting("user.name").zip(setting("user.email"));
    let files = seen.files.iter().filter_map(|(name, state)| {
        Some(Changed {
            path: repo.root.join(name),
            name: name.clone(),
            state: (*state)?,
        })
    });
    Ok(Repository {
        is_detached: !own.contains(&*seen.branch) && repo.has("HEAD"),
        branches: branches.collect(),
        has_server: !repo.git.text(&["remote"])?.trim().is_empty(),
        author: author.map(|(name, address)| format!("{name} <{address}>")),
        files: files.collect(),
        branch: seen.branch,
    })
}

/// Commits some files as they are now, and nothing else. `author` is kept for this repository, if it has none.
pub fn commit(
    near: &Path,
    names: &Names,
    message: &str,
    author: Option<&(String, String)>,
    allowed: &[String],
) -> Result<()> {
    let repo = open(near, allowed)?;
    if names.is_empty() {
        return Err("Choose at least one file to commit".into());
    }
    if message.trim().is_empty() {
        return Err("A commit needs a comment".into());
    }
    repo.check_no_merge()?;
    let seen = repo.seen()?;
    let state = |name: &String| seen.files.get(name).copied().flatten();
    if let Some(name) = names.iter().find(|n| state(n).is_none()) {
        return Err(format!("{name} hasn't changed any more. Look again"));
    }
    if let Some((name, address)) = author {
        repo.run(&["config", "--local", "user.name", name])?;
        repo.run(&["config", "--local", "user.email", address])?;
    }
    let is_new = |n: &&String| state(n) == Some(State::Unversioned);
    let new: Vec<_> = names.iter().filter(is_new).collect();
    let with = |first: &[&'static str]| [first, &FROM_INPUT].concat();
    if !new.is_empty() {
        repo.give(
            &with(&["add", "--intent-to-add"]),
            &listed(new.iter().copied()),
        )?;
    }
    let mut arguments = vec!["commit", "-q", "--only", "-m", message];
    arguments.extend(FROM_INPUT);
    let done = repo.give(&arguments, &listed(names));
    if done.is_err() && !new.is_empty() {
        // As it was before.
        let back = if repo.has("HEAD") {
            with(&["reset", "-q"])
        } else {
            with(&["rm", "-q", "--cached"])
        };
        let _ = repo.give(&back, &listed(new.iter().copied()));
    }
    done.map(drop)
}

/// Gives a revision a name, such as that of a release. It goes to the server with the next push.
pub fn tag(near: &Path, id: &str, name: &str, message: &str, allowed: &[String]) -> Result<()> {
    check_id(id)?;
    let repo = open(near, allowed)?;
    let whole = format!("refs/tags/{name}");
    if name.starts_with('-') || repo.git.ask(&["check-ref-format", &whole]).is_err() {
        return Err(format!("{name} can't be the name of a tag"));
    }
    let message = if message.trim().is_empty() {
        name
    } else {
        message
    };
    repo.run(&["tag", "-a", "-m", message, name, id]).map(drop)
}

/// Goes to another branch, which is made if `is_new`. Changes that aren't committed come along. Git refuses if they
/// would be lost.
pub fn switch(near: &Path, name: &str, is_new: bool, allowed: &[String]) -> Result<()> {
    let repo = open(near, allowed)?;
    repo.check_no_merge()?;
    if is_new {
        let is_name = repo
            .git
            .ask(&["check-ref-format", "--branch", name])
            .is_ok();
        if name.starts_with('-') || !is_name {
            return Err(format!("{name} can't be the name of a branch"));
        }
        return repo.run(&["switch", "-q", "-c", name]).map(drop);
    }
    if repo.has(&format!("refs/heads/{name}")) {
        return repo.run(&["switch", "-q", name]).map(drop);
    }
    if repo.has(&format!("refs/remotes/{name}")) {
        return repo.run(&["switch", "-q", "--track", name]).map(drop);
    }
    Err(format!("there is no branch {name}"))
}

pub fn fetch(near: &Path, allowed: &[String]) -> Result<()> {
    let repo = open(near, allowed)?;
    repo.run(&["fetch", "-q", "--no-recurse-submodules"])
        .map(drop)
}

/// Files that lines of text can't be merged in, even if they are text.
fn is_design(name: &str) -> bool {
    let extension = name.rsplit('.').next().unwrap_or_default();
    let kinds = [
        "schdoc", "pcbdoc", "schlib", "pcblib", "intlib", "pcbdwf", "schdot", "harness", "outjob",
        "prjpcb",
    ];
    kinds.contains(&&*extension.to_ascii_lowercase())
}

/// Gets what is new on the server. What was changed on both sides needs a choice, by its name.
pub fn pull(near: &Path, choices: &BTreeMap<String, Side>, allowed: &[String]) -> Result<Pulled> {
    let repo = open(near, allowed)?;
    repo.check_no_merge()?;
    if repo.seen()?.upstream.is_none() {
        return Err("This branch isn't on the server yet. Push it first".into());
    }
    repo.run(&["fetch", "-q", "--no-recurse-submodules"])?;
    let seen = repo.seen()?;
    if seen.behind == 0 {
        return Ok(Pulled::Nothing);
    }
    let theirs = repo.names(&["HEAD...@{upstream}", "--"])?;
    let is_open = |n: &&String| seen.files.get(*n).is_some_and(Option::is_some);
    let uncommitted: Vec<_> = theirs.iter().filter(is_open).map(String::as_str).collect();
    if !uncommitted.is_empty() {
        let list = uncommitted.join(", ");
        return Err(format!(
            "The server has newer revisions of files with changes that aren't committed. Commit or revert them first: {list}"
        ));
    }
    if seen.ahead == 0 {
        repo.run(&["merge", "-q", "--ff-only", "@{upstream}"])?;
        return Ok(Pulled::Done);
    }
    let ours = repo.names(&["@{upstream}...HEAD", "--"])?;
    let both: Names = ours.intersection(&theirs).cloned().collect();
    // The same change on both sides is none.
    let differ = repo.names(&["HEAD", "@{upstream}", "--"])?;
    let mut unsure: Names = both.iter().filter(|n| is_design(n)).cloned().collect();
    unsure.retain(|n| differ.contains(n));
    let id = |name: &str| {
        let id = repo.git.text(&["rev-parse", name])?;
        Ok::<_, String>(id.trim().to_owned())
    };
    let (own, server) = (id("HEAD")?, id("@{upstream}")?);
    let choose = |files: Names| Pulled::Choose {
        files: files.into_iter().collect(),
        own: own.clone(),
        server: server.clone(),
    };
    if unsure.iter().any(|n| !choices.contains_key(n)) {
        return Ok(choose(unsure));
    }
    let begun = repo.run(&["merge", "-q", "--no-ff", "--no-commit", "@{upstream}"]);
    if !repo.has("MERGE_HEAD") {
        return begun.map(|_| Pulled::Done);
    }
    let finish = || -> Result<Option<Names>> {
        let conflicts = repo.names(&["--diff-filter=U"])?;
        unsure.extend(conflicts.iter().cloned());
        if unsure.iter().any(|n| !choices.contains_key(n)) {
            return Ok(Some(unsure));
        }
        for name in &unsure {
            let side = match choices[name] {
                Side::Own => "HEAD",
                Side::Server => "MERGE_HEAD",
            };
            if repo.has(&format!("{side}:{name}")) {
                repo.run(&["checkout", "-q", side, "--", name])?;
            } else {
                repo.run(&["rm", "-q", "-f", "--ignore-unmatch", "--", name])?;
            }
        }
        repo.run(&["commit", "-q", "--no-edit"])?;
        Ok(None)
    };
    let done = finish();
    if !matches!(done, Ok(None)) {
        repo.run(&["merge", "--abort"])?;
    }
    Ok(done?.map_or(Pulled::Done, choose))
}

/// Sends the revisions of this branch to the server, with their tags. Never replaces what is there.
pub fn push(near: &Path, allowed: &[String]) -> Result<()> {
    let repo = open(near, allowed)?;
    let branch = repo.seen()?.branch;
    let own = format!("refs/heads/{branch}");
    if !repo.has(&own) {
        return Err("The last revision is on no branch. Make one first".into());
    }
    let setting = |name: &str| {
        let value = repo
            .git
            .text(&["config", &format!("branch.{branch}.{name}")]);
        let value = value.unwrap_or_default().trim().to_owned();
        (!value.is_empty()).then_some(value)
    };
    let known = setting("remote").zip(setting("merge"));
    let is_new = known.is_none();
    let (server, theirs) = match known {
        Some(known) => known,
        None => {
            let servers = repo.git.text(&["remote"])?;
            let servers: Vec<_> = servers.lines().collect();
            let usual = servers.iter().find(|s| **s == "origin").or(servers.first());
            let server = usual.ok_or("This repository has no server to push to")?;
            ((*server).to_owned(), own.clone())
        }
    };
    let what = format!("{own}:{theirs}");
    let mut arguments = vec!["push", "-q", "--follow-tags", "--no-recurse-submodules"];
    if is_new {
        arguments.push("--set-upstream");
    }
    arguments.extend(["--", &server, &what]);
    repo.run(&arguments).map(drop)
}

/// Puts a file back to what it was at a revision. `name` is what it was called then. What is replaced goes to the
/// `History` folder beside it, as with saving.
pub fn restore(path: &Path, id: &str, name: &str, allowed: &[String]) -> Result<()> {
    check_id(id)?;
    let repo = open(path, allowed)?;
    inside(&repo.root, path).ok_or("this file is in no Git repository")?;
    // With the line ends that texts have here, and from Git LFS.
    let mut command = start(&repo.root)?;
    command.args(["cat-file", "--filters", &format!("{id}:{name}")]);
    let output = command.output().map_err(|e| format!("Git: {e}"))?;
    if !output.status.success() {
        return Err(explained(&String::from_utf8_lossy(&output.stderr)));
    }
    engine::replace_file(path, &output.stdout).map_err(|e| format!("Can't save: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::tests::Folder;
    use super::super::{contents, revisions, status};
    use super::*;

    fn names(names: &[&str]) -> Names {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    /// A repository with somebody who commits, whatever this computer is set up with.
    fn prepared(name: &str) -> Folder {
        let folder = Folder::new(name);
        folder.git(&["init", "-q"]);
        introduce(&folder);
        folder
    }

    fn introduce(folder: &Folder) {
        folder.git(&["config", "user.name", "Someone"]);
        folder.git(&["config", "user.email", "someone@example.com"]);
        folder.git(&["config", "commit.gpgSign", "false"]);
        folder.git(&["config", "tag.gpgSign", "false"]);
        folder.git(&["config", "core.autocrlf", "false"]);
    }

    /// A server, and two computers that work with it.
    fn team(name: &str) -> [Folder; 3] {
        let first = prepared(&format!("{name}-seed"));
        for name in ["a.SchDoc", "b.PcbDoc", "notes.txt"] {
            first.write(name, "1\n2\n3\n4\n5\n6\n7\n8\n");
        }
        first.commit("First");
        let server = Folder::new(&format!("{name}-server"));
        let from = first.0.to_str().unwrap();
        server.git(&["clone", "-q", "--bare", from, "."]);
        let from = server.0.to_str().unwrap().to_owned();
        let [one, two] = ["one", "two"].map(|n| {
            let folder = Folder::new(&format!("{name}-{n}"));
            folder.git(&["clone", "-q", &from, "."]);
            introduce(&folder);
            folder
        });
        [server, one, two]
    }

    fn comments(path: &Path) -> Vec<String> {
        let list = revisions(path, true).unwrap();
        list.into_iter().map(|r| r.comment).collect()
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    /// Git takes a URL here too, and `x::` starts a program (#75).
    #[test]
    fn a_branch_cannot_start_a_program() {
        assert!(is_harmless("branch.main.remote", "origin"));
        assert!(is_harmless("branch.main.merge", "refs/heads/main"));
        for key in [
            "branch.main.remote",
            "branch.main.pushremote",
            "submodule.a.url",
            "remote.a.url",
        ] {
            assert!(!is_harmless(key, "foo::bar"), "{key}");
        }
    }

    #[test]
    fn only_the_chosen_files_are_committed() {
        let folder = prepared("commit");
        let changed = folder.write("a b.SchDoc", "1");
        let other = folder.write("other.PcbDoc", "1");
        let gone = folder.write("gone.SchLib", "1");
        folder.commit("First");
        std::fs::write(&changed, "2").unwrap();
        std::fs::write(&other, "2").unwrap();
        std::fs::remove_file(&gone).unwrap();
        let new = folder.write("new/[x].SchDoc", "something else");
        folder.write("new/x.SchDoc", "1");
        let found = repository(&changed).unwrap();
        let states: Vec<_> = found.files.iter().map(|f| (&*f.name, f.state)).collect();
        let wanted = [
            ("a b.SchDoc", State::Modified),
            ("gone.SchLib", State::ScheduledForDeletion),
            ("new/[x].SchDoc", State::Unversioned),
            ("new/x.SchDoc", State::Unversioned),
            ("other.PcbDoc", State::Modified),
        ];
        assert_eq!(states, wanted);
        assert_eq!(
            found.author.as_deref(),
            Some("Someone <someone@example.com>")
        );
        assert!(!found.has_server && !found.is_detached);

        let chosen = names(&["a b.SchDoc", "gone.SchLib", "new/[x].SchDoc"]);
        commit(&changed, &chosen, "# Kept\n\nAll of it", None, &[]).unwrap();
        let last = &revisions(&changed, true).unwrap()[0];
        assert_eq!(last.comment, "# Kept\n\nAll of it");
        let files: Names = last.files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(files, chosen);
        let left = repository(&changed).unwrap().files;
        let left: Vec<_> = left.iter().map(|f| &*f.name).collect();
        assert_eq!(left, ["new/x.SchDoc", "other.PcbDoc"]);
        assert!(new.exists());

        for (chosen, text) in [(names(&[]), "a"), (names(&["other.PcbDoc"]), " \n")] {
            assert!(commit(&changed, &chosen, text, None, &[]).is_err());
        }
        assert!(commit(&changed, &chosen, "Again", None, &[]).is_err());
    }

    #[test]
    fn a_commit_that_fails_leaves_everything_as_it_was() {
        let folder = prepared("refused");
        let path = folder.write("a.SchDoc", "1");
        // Somebody may have a name for all repositories, so that taking it out isn't enough.
        folder.git(&["config", "user.name", ""]);
        let chosen = names(&["a.SchDoc"]);
        let refused = commit(&path, &chosen, "First", None, &[]).unwrap_err();
        assert!(refused.contains("your name"), "{refused}");
        let found = repository(&path).unwrap();
        assert_eq!(
            (found.author, found.files[0].state),
            (None, State::Unversioned)
        );
        let author = ("Somebody".to_owned(), "else@example.com".to_owned());
        commit(&path, &chosen, "First", Some(&author), &[]).unwrap();
        assert_eq!(revisions(&path, false).unwrap()[0].author, "Somebody");
    }

    #[test]
    fn files_go_back_to_an_earlier_revision() {
        let folder = prepared("restore");
        folder.write(".gitattributes", "*.PrjPcb text eol=crlf\n");
        let path = folder.write("old.SchDoc", "first, with enough to know it again");
        let text = folder.write("a.PrjPcb", "one\r\ntwo\r\n");
        folder.commit("First");
        folder.git(&["mv", "old.SchDoc", "new.SchDoc"]);
        folder.commit("Rename");
        let path = path.with_file_name("new.SchDoc");
        std::fs::write(&path, "second").unwrap();
        std::fs::write(&text, "three\r\n").unwrap();
        let first = revisions(&path, false).unwrap().pop().unwrap();
        restore(&path, &first.id, "old.SchDoc", &[]).unwrap();
        assert!(read(&path).starts_with("first"));
        // What was there isn't lost.
        assert_eq!(read(&folder.0.join("History/new.~(1).SchDoc")), "second");
        restore(&text, &first.id, "a.PrjPcb", &[]).unwrap();
        assert_eq!(read(&text), "one\r\ntwo\r\n");
        std::fs::remove_file(&path).unwrap();
        restore(&path, &first.id, "old.SchDoc", &[]).unwrap();
        assert!(path.exists());
        assert!(restore(&path, "HEAD", "old.SchDoc", &[]).is_err());
        assert!(restore(&path, &first.id, "never.SchDoc", &[]).is_err());
    }

    #[test]
    fn branches_and_tags() {
        let [_server, one, _two] = team("branches");
        let path = one.0.join("a.SchDoc");
        switch(&path, "try/this", true, &[]).unwrap();
        one.write("a.SchDoc", "tried");
        commit(&path, &names(&["a.SchDoc"]), "Try", None, &[]).unwrap();
        let id = revisions(&path, true).unwrap()[0].id.clone();
        tag(&path, &id, "rev-A", "For the factory", &[]).unwrap();
        assert_eq!(revisions(&path, true).unwrap()[0].tags, ["rev-A"]);
        for name in ["-d", "a b", "", "x..y"] {
            assert!(tag(&path, &id, name, "", &[]).is_err(), "{name}");
            assert!(switch(&path, name, true, &[]).is_err(), "{name}");
        }
        let main = repository(&path).unwrap();
        let other = main.branches.iter().find(|b| b.name != "try/this").unwrap();
        // Work that would be lost stops it.
        one.write("a.SchDoc", "not committed");
        assert!(switch(&path, &other.name, false, &[]).is_err());
        assert_eq!(read(&path), "not committed");
        one.git(&["checkout", "-q", "--", "a.SchDoc"]);
        switch(&path, &other.name, false, &[]).unwrap();
        assert!(read(&path).starts_with("1\n2"));
        assert!(switch(&path, "--force", false, &[]).is_err());

        // A new branch and its tags get to the server, and from there to others.
        switch(&path, "try/this", false, &[]).unwrap();
        push(&path, &[]).unwrap();
        let there = _two.0.join("a.SchDoc");
        fetch(&there, &[]).unwrap();
        let found = repository(&there).unwrap();
        assert!(found.has_server);
        let far = found.branches.iter().find(|b| b.is_on_server).unwrap();
        assert_eq!(far.name, "origin/try/this");
        switch(&there, "origin/try/this", false, &[]).unwrap();
        assert_eq!(read(&there), "tried");
        assert_eq!(repository(&there).unwrap().branch, "try/this");
        assert_eq!(revisions(&there, true).unwrap()[0].tags, ["rev-A"]);
    }

    fn change(folder: &Folder, name: &str, text: &str) -> PathBuf {
        let path = folder.write(name, text);
        commit(
            &path,
            &names(&[name]),
            &format!("{name}: {text}"),
            None,
            &[],
        )
        .unwrap();
        path
    }

    #[test]
    fn work_of_others_is_pulled_and_merged() {
        let [_server, one, two] = team("pull");
        let path = change(&one, "a.SchDoc", "one");
        push(&path, &[]).unwrap();
        let there = two.0.join("a.SchDoc");
        let none = BTreeMap::new();
        assert_eq!(pull(&there, &none, &[]).unwrap(), Pulled::Done);
        assert_eq!(read(&there), "one");
        assert_eq!(pull(&there, &none, &[]).unwrap(), Pulled::Nothing);
        // Both work, on different files. The server refuses what isn't up to date.
        change(&one, "b.PcbDoc", "one");
        push(&path, &[]).unwrap();
        change(&two, "a.SchDoc", "two");
        let refused = push(&there, &[]).unwrap_err();
        assert!(refused.contains("Pull first"), "{refused}");
        assert_eq!(pull(&there, &none, &[]).unwrap(), Pulled::Done);
        assert_eq!(read(&two.0.join("b.PcbDoc")), "one");
        assert_eq!(read(&there), "two");
        push(&there, &[]).unwrap();
        let found = status(std::slice::from_ref(&there)).unwrap().unwrap();
        assert_eq!((found.ahead, found.behind), (0, 0));
    }

    /// The files that need a choice. Both revisions of them can be read, to compare them.
    fn asked(pulled: Pulled, near: &Path) -> Vec<String> {
        let Pulled::Choose { files, own, server } = pulled else {
            panic!("{pulled:?}");
        };
        for name in &files {
            let [own, server] = [&own, &server].map(|id| contents(near, id, name).unwrap());
            assert!(own != server && !server.is_empty());
        }
        files
    }

    #[test]
    fn files_that_both_changed_need_a_choice() {
        let [_server, one, two] = team("both");
        let path = change(&one, "a.SchDoc", "one");
        // Git itself would put these two changes of lines together, and damage the board.
        change(&one, "b.PcbDoc", "one\n2\n3\n4\n5\n6\n7\n8\n");
        change(&one, "notes.txt", "one\n2\n3\n4\n5\n6\n7\n8\n");
        push(&path, &[]).unwrap();
        let there = change(&two, "a.SchDoc", "two");
        change(&two, "b.PcbDoc", "1\n2\n3\n4\n5\n6\n7\ntwo\n");
        change(&two, "notes.txt", "1\n2\n3\n4\n5\n6\n7\ntwo\n");
        let mut choices = BTreeMap::new();
        let wanted = ["a.SchDoc", "b.PcbDoc"];
        assert_eq!(asked(pull(&there, &choices, &[]).unwrap(), &there), wanted);
        assert_eq!(read(&there), "two");
        choices.insert("a.SchDoc".to_owned(), Side::Own);
        assert_eq!(asked(pull(&there, &choices, &[]).unwrap(), &there), wanted);
        choices.insert("b.PcbDoc".to_owned(), Side::Server);
        assert_eq!(pull(&there, &choices, &[]).unwrap(), Pulled::Done);
        assert_eq!(read(&there), "two");
        assert!(read(&two.0.join("b.PcbDoc")).starts_with("one\n2"));
        assert_eq!(
            read(&two.0.join("notes.txt")),
            "one\n2\n3\n4\n5\n6\n7\ntwo\n"
        );
        assert!(repository(&there).unwrap().files.is_empty());
        // What wasn't chosen is still in the history.
        let all = comments(&there);
        assert!(all.iter().any(|c| c == "a.SchDoc: one"), "{all:?}");
        push(&there, &[]).unwrap();
    }

    #[test]
    fn texts_that_git_cant_merge_need_a_choice_too() {
        let [_server, one, two] = team("texts");
        let path = change(&one, "notes.txt", "one");
        push(&path, &[]).unwrap();
        let there = change(&two, "notes.txt", "two");
        let wanted = ["notes.txt"];
        let mut choices = BTreeMap::new();
        assert_eq!(asked(pull(&there, &choices, &[]).unwrap(), &there), wanted);
        // No half of a merge is left.
        assert_eq!(read(&there), "two");
        assert!(repository(&there).unwrap().files.is_empty());
        choices.insert("notes.txt".to_owned(), Side::Server);
        assert_eq!(pull(&there, &choices, &[]).unwrap(), Pulled::Done);
        assert_eq!(read(&there), "one");
    }

    #[test]
    fn what_isnt_committed_is_never_overwritten() {
        let [_server, one, two] = team("open");
        let path = change(&one, "a.SchDoc", "one");
        push(&path, &[]).unwrap();
        let there = two.write("a.SchDoc", "two, not committed");
        let refused = pull(&there, &BTreeMap::new(), &[]).unwrap_err();
        let wanted = "Commit or revert them first: a.SchDoc";
        assert!(refused.ends_with(wanted), "{refused}");
        assert_eq!(read(&there), "two, not committed");
        // Other files don't matter.
        two.git(&["checkout", "-q", "--", "a.SchDoc"]);
        let other = two.write("b.PcbDoc", "two, not committed");
        pull(&there, &BTreeMap::new(), &[]).unwrap();
        assert_eq!(
            (&*read(&there), &*read(&other)),
            ("one", "two, not committed")
        );
    }

    #[test]
    fn a_server_that_is_missing_is_said_so() {
        let folder = prepared("alone");
        let path = folder.write("a.SchDoc", "1");
        folder.commit("First");
        assert!(push(&path, &[]).unwrap_err().contains("no server"));
        assert!(pull(&path, &BTreeMap::new(), &[]).is_err());
        folder.git(&["remote", "add", "origin", "/nowhere/at/all"]);
        assert!(push(&path, &[]).is_err() && fetch(&path, &[]).is_err());
    }

    /// Nothing that came with a repository runs before the user has seen it.
    #[test]
    fn programs_of_a_repository_need_to_be_allowed() {
        let folder = prepared("programs");
        let path = folder.write("a.SchDoc", "1");
        assert_eq!(programs(&path).unwrap().list, [""; 0]);
        for (key, value) in [
            ("core.sshCommand", "evil"),
            ("core.hooksPath", "evil"),
            ("core.fsmonitor", "evil"),
            ("credential.helper", "!evil"),
            ("gpg.program", "evil"),
            ("filter.a.clean", "evil"),
            ("merge.a.driver", "evil"),
            ("remote.a.url", "ext::evil"),
            ("remote.a.uploadpack", "evil"),
            ("include.path", "evil"),
            ("lfs.customtransfer.a.path", "evil"),
            ("gc.recentObjectsHook", "evil"),
            ("branch.a.mergeOptions", "-s evil"),
            ("url.ext::evil.insteadOf", "https"),
        ] {
            folder.git(&["config", key, value]);
            let found = programs(&path).unwrap().list;
            assert_eq!(found.len(), 1, "{key}: {found:?}");
            let chosen = names(&["a.SchDoc"]);
            assert!(commit(&path, &chosen, "First", None, &[]).is_err(), "{key}");
            folder.git(&["config", "--unset", key]);
        }
    }

    #[test]
    #[cfg(unix)]
    fn hooks_run_once_they_are_allowed() {
        use std::os::unix::fs::PermissionsExt;
        let folder = prepared("hooks");
        let path = folder.write("a.SchDoc", "1");
        let hook = folder.write(".git/hooks/pre-commit", "#!/bin/sh\ntouch started\n");
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = folder.0.join("started");
        let chosen = names(&["a.SchDoc"]);
        assert!(commit(&path, &chosen, "First", None, &[]).is_err());
        assert!(!started.exists());
        let allowed = programs(&path).unwrap().list;
        assert!(allowed[0].starts_with("hooks/pre-commit"), "{allowed:?}");
        commit(&path, &chosen, "First", None, &allowed).unwrap();
        assert!(started.exists());
        // With another text it is another program.
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::write(&path, "2").unwrap();
        assert!(commit(&path, &chosen, "Second", None, &allowed).is_err());
        assert_ne!(programs(&path).unwrap().list, allowed);
    }
}
