//! What Git knows about the files of a project: their state, their revisions, and what was in one. What changes a
//! repository is in [`change`].
//!
//! This uses the `git` program that is installed, as it is set up there. Without one, nothing is shown.
//!
//! **A repository can't be trusted.** Its configuration can name programs that Git starts, even to find out what has
//! changed, and a project that someone downloads can come with one. So everything of that kind is switched off for
//! reading. If you add a command, think of what in `.git/config` could make it start something, and add it to the test.

pub mod change;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use serde::Serialize;

type Result<T> = std::result::Result<T, String>;

/// More revisions than this are of no use in a list.
const MOST: &str = "500";

/// The states that Altium's documentation has for Git. A file that Git doesn't look after has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    NoModification,
    ScheduledForAddition,
    Modified,
    ScheduledForDeletion,
    /// Git doesn't look after it, and isn't told to ignore it.
    Unversioned,
    Conflict,
    /// Committed, but not pushed.
    AheadOfServer,
    /// The server has a newer one, as far as the last fetch tells.
    OutOfDate,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Status {
    /// The branch, or the beginning of the revision's number if it is on none.
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    /// By the paths that were asked for.
    pub files: HashMap<PathBuf, State>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Revision {
    /// The whole number, for [`contents`].
    pub id: String,
    pub short: String,
    pub author: String,
    /// As in `2027-01-02T10:30:00+00:00`.
    pub date: String,
    pub comment: String,
    pub tags: Vec<String>,
    /// The number of the one before, on the branch that it was made on. Empty for the first one.
    pub parent: String,
    pub files: Vec<Touched>,
}

/// A file that a revision changed.
#[derive(Debug, PartialEq, Serialize)]
pub struct Touched {
    /// From the top of the repository, with slashes, as it was called then.
    pub path: String,
    pub is_deleted: bool,
    /// What it was called before this revision. `None` if it is new.
    pub before: Option<String>,
}

/// Where the program is. A Mac without Apple's developer tools has a `/usr/bin/git` that only asks to install them, so
/// that one isn't used.
fn program() -> Option<&'static Path> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    let find = || {
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        let folders = folders().into_iter();
        let is_usable = |f: &PathBuf| {
            f.is_absolute() && !(cfg!(target_os = "macos") && f == Path::new("/usr/bin"))
        };
        let mut programs = folders.filter(is_usable).map(|f| f.join(name));
        programs.find(|p| p.is_file())
    };
    FOUND.get_or_init(find).as_deref()
}

/// Where programs are. A program that was started from the Dock of a Mac doesn't get the folders that a terminal has, and
/// Git looks there for Git LFS and for what keeps passwords.
fn folders() -> Vec<PathBuf> {
    let usual: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Library/Developer/CommandLineTools/usr/bin",
            "/Applications/Xcode.app/Contents/Developer/usr/bin",
        ]
    } else if cfg!(windows) {
        &["C:\\Program Files\\Git\\cmd"]
    } else {
        &[]
    };
    let listed = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<_> = std::env::split_paths(&listed).collect();
    folders.extend(usual.iter().map(PathBuf::from));
    folders
}

/// The `git` program in a folder, with what any use of it has in common.
fn start(folder: &Path) -> Result<Command> {
    let mut command = Command::new(program().ok_or(NO_GIT)?);
    // Names of files aren't patterns.
    command.arg("-C").arg(folder);
    command.args([
        "--no-pager",
        "--literal-pathspecs",
        "-c",
        "core.quotePath=false",
    ]);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_EXTERNAL_DIFF",
    ] {
        command.env_remove(name);
    }
    if let Ok(path) = std::env::join_paths(folders()) {
        command.env("PATH", path);
    }
    // Nobody could answer.
    command.env("GIT_TERMINAL_PROMPT", "0");
    command.env("LC_ALL", "C");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Or a console appears for a moment.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

const NO_GIT: &str =
    "Git isn't installed on this computer. Get it from git-scm.com, then start Altidumb again";

/// Whether a folder is in a repository that can be asked. Git is only started if there can be one, because that takes time.
fn is_ready(folder: &Path, program: Option<&Path>) -> Result<bool> {
    let is_inside = folder.ancestors().any(|f| f.join(".git").exists());
    if is_inside && program.is_none() {
        return Err(NO_GIT.into());
    }
    Ok(is_inside)
}

/// A folder in a repository, and how to ask Git about it safely.
struct Git {
    folder: PathBuf,
    /// Settings that switch off programs the repository names.
    without: Vec<String>,
}

impl Git {
    /// `None` if the folder is in no repository.
    fn open(folder: &Path) -> Result<Option<Self>> {
        if !is_ready(folder, program())? {
            return Ok(None);
        }
        let mut git = Self {
            folder: folder.to_owned(),
            without: Vec::new(),
        };
        // Reading the settings starts nothing.
        let list = git.ask(&["config", "--list", "--show-scope", "-z"])?;
        git.without = harmless(&String::from_utf8_lossy(&list));
        Ok(Some(git))
    }

    fn ask(&self, arguments: &[&str]) -> Result<Vec<u8>> {
        let mut command = start(&self.folder)?;
        // Looking changes nothing in the repository.
        command.arg("--no-optional-locks");
        for setting in [
            "core.fsmonitor=false",
            "core.hooksPath=",
            "log.showSignature=false",
        ] {
            command.args(["-c", setting]);
        }
        for setting in &self.without {
            command.args(["-c", setting]);
        }
        // A part of a repository that isn't here isn't fetched: that could start programs, and takes a network.
        command.env("GIT_NO_LAZY_FETCH", "1");
        command.env("GIT_ALLOW_PROTOCOL", "none");
        command.args(arguments);
        let output = command.output().map_err(|e| format!("Git: {e}"))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let problem = String::from_utf8_lossy(&output.stderr);
        let first = problem.lines().next().unwrap_or_default();
        Err(format!("Git: {}", first.trim_start_matches("fatal: ")))
    }

    fn text(&self, arguments: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.ask(arguments)?).into_owned())
    }

    /// The top folder of the repository.
    fn root(&self) -> Result<PathBuf> {
        let root = self.text(&["rev-parse", "--show-toplevel"])?;
        let root = Path::new(root.trim_end_matches(['\n', '\r']));
        root.canonicalize().map_err(|e| format!("Git: {e}"))
    }
}

/// Whether a setting came with the repository. Apple's Git has settings of its own, which are "unknown".
fn is_own(scope: &str) -> bool {
    !matches!(scope, "system" | "global" | "command" | "unknown")
}

/// Settings that take away the filters of a repository's own configuration. Those of the user stay, and so does Git LFS.
fn harmless(list: &str) -> Vec<String> {
    let mut parts = list.split('\0');
    let mut without = Vec::new();
    while let (Some(scope), Some(setting)) = (parts.next(), parts.next()) {
        let (key, value) = setting.split_once('\n').unwrap_or((setting, ""));
        let is_lfs = matches!(
            value,
            "git-lfs clean -- %f" | "git-lfs smudge -- %f" | "git-lfs filter-process"
        );
        let lower = key.to_ascii_lowercase();
        let is_program = lower.starts_with("filter.")
            && [".clean", ".smudge", ".process"]
                .iter()
                .any(|end| lower.ends_with(end));
        if is_own(scope) && is_program && !is_lfs {
            without.push(format!("{key}="));
            let filter = key.rsplit_once('.').map_or(key, |(filter, _)| filter);
            without.push(format!("{filter}.required=false"));
        }
    }
    without
}

/// A path from the top of the repository, as Git writes it.
fn inside(root: &Path, path: &Path) -> Option<String> {
    // The file itself can be gone, or be a link.
    let folder = path.parent()?.canonicalize().ok()?;
    let path = folder.join(path.file_name()?);
    let parts = path.strip_prefix(root).ok()?.components();
    let parts: Option<Vec<_>> = parts.map(|p| p.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

/// The states of some files, which the first says the repository of. `None` if it is in none, or there is no Git.
pub fn status(paths: &[PathBuf]) -> Result<Option<Status>> {
    let Some(folder) = paths.first().and_then(|p| p.parent()) else {
        return Ok(None);
    };
    // This is asked all the time, so what is missing is said where somebody wants to do something.
    if program().is_none() {
        return Ok(None);
    }
    let Some(git) = Git::open(folder)? else {
        return Ok(None);
    };
    let root = git.root()?;
    let list = git.text(&[
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=normal",
        "--ignored=matching",
        "--ignore-submodules=all",
    ])?;
    let mut seen = Seen::read(&list);
    let names = |range: &str| {
        let list = git.text(&["diff", "--name-only", "--no-ext-diff", "-z", range, "--"])?;
        let names = list.split('\0').filter(|n| !n.is_empty());
        Ok::<_, String>(names.map(str::to_owned).collect::<Vec<_>>())
    };
    if seen.ahead > 0 {
        for name in names("@{upstream}...HEAD")? {
            seen.files.entry(name).or_insert(Some(State::AheadOfServer));
        }
    }
    if seen.behind > 0 {
        for name in names("HEAD...@{upstream}")? {
            // That matters more than that it was pushed or not. What changed here as well is for a merge to find out.
            let state = seen.files.entry(name).or_insert(Some(State::OutOfDate));
            if *state == Some(State::AheadOfServer) {
                *state = Some(State::OutOfDate);
            }
        }
    }
    let files = paths.iter().filter_map(|path| {
        let name = inside(&root, path)?;
        // A project can list files that never were there. Git says so if one is missing that it looks after.
        if !path.exists() && !seen.files.contains_key(&name) {
            return None;
        }
        let state = seen.state(&name)?;
        Some((path.clone(), state))
    });
    Ok(Some(Status {
        files: files.collect(),
        branch: seen.branch,
        ahead: seen.ahead,
        behind: seen.behind,
    }))
}

/// What `git status` says. Files it doesn't list haven't changed.
#[derive(Default)]
struct Seen {
    branch: String,
    ahead: u32,
    behind: u32,
    /// `None` for what Git doesn't look after. Folders end in a slash.
    files: BTreeMap<String, Option<State>>,
    /// The branch on the server that it goes with.
    upstream: Option<String>,
}

impl Seen {
    fn read(list: &str) -> Self {
        let mut seen = Self::default();
        let mut number = "";
        let mut lines = list.split('\0');
        while let Some(line) = lines.next() {
            let (kind, rest) = line.split_once(' ').unwrap_or_default();
            // How many fields come before the name.
            let (before, state) = match kind {
                "#" => {
                    match rest.split_once(' ').unwrap_or_default() {
                        ("branch.oid", id) => number = id,
                        ("branch.head", name) => seen.branch = name.to_owned(),
                        ("branch.upstream", name) => seen.upstream = Some(name.to_owned()),
                        ("branch.ab", counts) => {
                            let mut counts = counts.split(' ').map(count);
                            seen.ahead = counts.next().unwrap_or(0);
                            seen.behind = counts.next().unwrap_or(0);
                        }
                        _ => {}
                    }
                    continue;
                }
                "1" => (7, Some(state_of(rest))),
                "2" => {
                    // The name it had before comes next.
                    lines.next();
                    (8, Some(State::ScheduledForAddition))
                }
                "u" => (9, Some(State::Conflict)),
                "?" => (0, Some(State::Unversioned)),
                "!" => (0, None),
                _ => continue,
            };
            if let Some(name) = rest.splitn(before + 1, ' ').nth(before) {
                seen.files.insert(name.to_owned(), state);
            }
        }
        if seen.branch == "(detached)" {
            seen.branch = number.chars().take(7).collect();
        }
        seen
    }

    fn state(&self, name: &str) -> Option<State> {
        if let Some(state) = self.files.get(name) {
            return *state;
        }
        // Folders that are new or ignored are listed instead of what is in them.
        let mut folders = name.match_indices('/').map(|(at, _)| &name[..=at]);
        match folders.find_map(|folder| self.files.get(folder)) {
            Some(state) => *state,
            None => Some(State::NoModification),
        }
    }
}

/// From `+1` or `-2`.
fn count(text: &str) -> u32 {
    text.trim_start_matches(['+', '-']).parse().unwrap_or(0)
}

/// From two letters: what differs between the last revision and what is staged, and between that and the file.
fn state_of(fields: &str) -> State {
    let mut letters = fields.chars();
    match (letters.next(), letters.next()) {
        (Some('D'), _) | (_, Some('D')) => State::ScheduledForDeletion,
        (Some('A'), _) | (_, Some('A')) => State::ScheduledForAddition,
        _ => State::Modified,
    }
}

/// The revisions of a file, or of all files in the folder that it is in, the latest first.
pub fn revisions(path: &Path, whole_folder: bool) -> Result<Vec<Revision>> {
    let folder = path.parent().unwrap_or(path);
    let Some(git) = Git::open(folder)? else {
        return Ok(Vec::new());
    };
    // Before the first commit there is nothing to ask for.
    if git.ask(&["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
        return Ok(Vec::new());
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(".");
    let format = "--format=%x1e%H%x1f%h%x1f%an%x1f%aI%x1f%B%x1f%D%x1f%P%x1f";
    let mut arguments = vec![
        "log",
        "-z",
        "--decorate=full",
        "--name-status",
        "--no-ext-diff",
        "-n",
        MOST,
        format,
    ];
    if whole_folder {
        arguments.extend(["--", "."]);
    } else {
        // Also from before it was renamed.
        arguments.extend(["--follow", "--", name]);
    }
    let list = git.text(&arguments)?;
    Ok(list.split('\u{1e}').filter_map(revision).collect())
}

fn revision(text: &str) -> Option<Revision> {
    let mut fields = text.splitn(8, '\u{1f}');
    let mut next = || fields.next().map(|f| f.trim().to_owned());
    let (id, short, author, date, comment) = (next()?, next()?, next()?, next()?, next()?);
    let names = next()?;
    let parents = next()?;
    let tags = names
        .split(", ")
        .filter_map(|n| n.strip_prefix("tag: refs/tags/"));
    let mut files = Vec::new();
    let changes = fields.next().unwrap_or_default();
    let mut words = changes
        .split('\0')
        .map(|w| w.trim_start_matches('\n'))
        .filter(|w| !w.is_empty());
    while let Some(kind) = words.next() {
        let other = match kind.starts_with(['R', 'C']) {
            true => words.next(),
            false => None,
        };
        let path = words.next()?;
        files.push(Touched {
            path: path.to_owned(),
            is_deleted: kind == "D",
            before: (kind != "A").then(|| other.unwrap_or(path).to_owned()),
        });
    }
    Some(Revision {
        id,
        short,
        author,
        date,
        comment,
        tags: tags.map(str::to_owned).collect(),
        parent: parents.split(' ').next().unwrap_or_default().to_owned(),
        files,
    })
}

/// What was in a file at a revision. `name` is from the top of the repository that `near` is in.
pub fn contents(near: &Path, id: &str, name: &str) -> Result<Vec<u8>> {
    check_id(id)?;
    let git = Git::open(near.parent().unwrap_or(near))?;
    let git = git.ok_or("this file is in no Git repository")?;
    let bytes = git.ask(&["cat-file", "blob", &format!("{id}:{name}")])?;
    if !bytes.starts_with(b"version https://git-lfs") {
        return Ok(bytes);
    }
    large(&git, &String::from_utf8_lossy(&bytes)).ok_or_else(|| {
        "this revision isn't on this computer. Get it with: git lfs fetch --all".into()
    })
}

/// The number goes into an argument, and must not become another one.
fn check_id(id: &str) -> Result<()> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("this isn't the number of a revision".to_owned());
    }
    Ok(())
}

/// What Git LFS keeps beside the repository for a file, if it was fetched. This starts nothing and needs no network.
fn large(git: &Git, pointer: &str) -> Option<Vec<u8>> {
    let id = pointer
        .lines()
        .find_map(|l| l.strip_prefix("oid sha256:"))?;
    let id = id.trim();
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let own = git.text(&["rev-parse", "--git-common-dir"]).ok()?;
    let folder = git.folder.join(own.trim_end_matches(['\n', '\r']));
    let folder = folder.join("lfs/objects").join(&id[..2]);
    std::fs::read(folder.join(&id[2..4]).join(id)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new folder that is gone when the test ends.
    pub(super) struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("altidumb-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        pub fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }

        /// Uses Git as someone would outside of this program, but without their settings.
        pub fn git(&self, arguments: &[&str]) {
            let mut command = Command::new(program().expect("these tests need Git"));
            command.arg("-C").arg(&self.0);
            command.args([
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
            ]);
            command.args([
                "-c",
                "commit.gpgSign=false",
                "-c",
                "init.defaultBranch=main",
            ]);
            let output = command.args(arguments).output().unwrap();
            let problem = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{arguments:?}: {problem}");
        }

        pub fn commit(&self, comment: &str) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "-m", comment]);
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Without Git, a repository isn't the same as no repository (#77).
    #[test]
    fn a_missing_program_is_said() {
        let folder = Folder::new("no-git");
        let git = Some(Path::new("git"));
        assert_eq!(is_ready(&folder.0, None), Ok(false));
        assert_eq!(is_ready(&folder.0, git), Ok(false));
        std::fs::create_dir(folder.0.join(".git")).unwrap();
        assert_eq!(is_ready(&folder.0, git), Ok(true));
        let inside = folder.0.join("sheets");
        assert!(is_ready(&inside, None).is_err_and(|e| e.contains("Git isn't installed")));
    }

    #[test]
    fn every_state_is_found() {
        let folder = Folder::new("states");
        folder.git(&["init", "-q"]);
        let same = folder.write("sheets/same as before.SchDoc", "1");
        let changed = folder.write("sheets/Übersicht.SchDoc", "1");
        let gone = folder.write("gone.PcbDoc", "1");
        folder.write(".gitignore", "*.ignored\n/out/\n");
        folder.commit("First");
        std::fs::write(&changed, "2").unwrap();
        std::fs::remove_file(&gone).unwrap();
        let added = folder.write("added.SchDoc", "1");
        folder.git(&["add", "added.SchDoc"]);
        let unknown = folder.write("new/unknown.SchDoc", "1");
        let ignored = folder.write("a.ignored", "1");
        let inside = folder.write("out/a.PcbDoc", "1");
        let never = folder.0.join("never.PcbDoc");
        let paths = [
            &same, &changed, &gone, &added, &unknown, &ignored, &inside, &never,
        ];
        let found = status(&paths.map(Clone::clone)).unwrap().unwrap();
        assert_eq!(
            (found.branch.as_str(), found.ahead, found.behind),
            ("main", 0, 0)
        );
        let states = paths.map(|p| found.files.get(p).copied());
        let wanted = [
            Some(State::NoModification),
            Some(State::Modified),
            Some(State::ScheduledForDeletion),
            Some(State::ScheduledForAddition),
            Some(State::Unversioned),
            None,
            None,
            None,
        ];
        assert_eq!(states, wanted);
    }

    #[test]
    fn what_the_server_has_is_compared() {
        let server = Folder::new("server");
        server.git(&["init", "-q"]);
        let names = ["a.SchDoc", "b.SchDoc", "c.SchDoc"];
        for name in names {
            server.write(name, "1");
        }
        server.commit("First");
        let own = Folder::new("clone");
        let from = server.0.to_str().unwrap();
        own.git(&["clone", "-q", from, "."]);
        own.write("a.SchDoc", "2");
        own.commit("Own");
        server.write("b.SchDoc", "2");
        server.commit("Theirs");
        own.git(&["fetch", "-q"]);
        let paths = names.map(|n| own.0.join(n));
        let found = status(&paths).unwrap().unwrap();
        assert_eq!((found.ahead, found.behind), (1, 1));
        let states = paths.each_ref().map(|p| found.files[p]);
        let wanted = [
            State::AheadOfServer,
            State::OutOfDate,
            State::NoModification,
        ];
        assert_eq!(states, wanted);
        // Both changed the same file.
        own.write("b.SchDoc", "3");
        own.commit("Own again");
        let merged = Command::new(program().unwrap())
            .arg("-C")
            .arg(&own.0)
            .args(["-c", "user.name=S", "-c", "user.email=s@example.com"])
            .args(["merge", "-q", "origin/main"])
            .output()
            .unwrap();
        assert!(!merged.status.success());
        let found = status(&paths).unwrap().unwrap();
        assert_eq!(found.files[&paths[1]], State::Conflict);
    }

    #[test]
    fn revisions_are_listed_and_read() {
        let folder = Folder::new("revisions");
        folder.git(&["init", "-q"]);
        let old = folder.write(
            "boards/old name.PcbDoc",
            "first\0bytes, and enough of them to be known again",
        );
        assert_eq!(revisions(&old, false).unwrap(), []);
        folder.commit("Start\n\nWith a second paragraph");
        folder.write("other.SchDoc", "1");
        folder.commit("Something else");
        folder.git(&["mv", "boards/old name.PcbDoc", "boards/new.PcbDoc"]);
        folder.commit("Rename");
        let path = folder.write("boards/new.PcbDoc", "second");
        folder.commit("Change");

        let own = revisions(&path, false).unwrap();
        let comments: Vec<_> = own.iter().map(|r| r.comment.as_str()).collect();
        assert_eq!(
            comments,
            ["Change", "Rename", "Start\n\nWith a second paragraph"]
        );
        assert_eq!(own[0].author, "Someone");
        let before = own.iter().map(|r| r.files[0].before.as_deref());
        let wanted = [
            Some("boards/new.PcbDoc"),
            Some("boards/old name.PcbDoc"),
            None,
        ];
        assert!(before.eq(wanted));
        assert_eq!(own[0].parent, own[1].id);
        assert_eq!(own[2].parent, "");
        assert!(own[0].id.starts_with(&own[0].short) && own[0].date.contains('T'));
        let first = &own[2];
        assert_eq!(first.files[0].path, "boards/old name.PcbDoc");
        let bytes = contents(&path, &first.id, &first.files[0].path).unwrap();
        assert!(bytes.starts_with(b"first\0bytes"));
        assert_eq!(
            contents(&path, &own[0].id, "boards/new.PcbDoc").unwrap(),
            b"second"
        );

        // Of the folder that the file is in, and of the whole repository.
        assert_eq!(revisions(&path, true).unwrap().len(), 3);
        let all = revisions(&folder.0.join("other.SchDoc"), true).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[2].files.len(), 1);

        folder.git(&["rm", "-q", "other.SchDoc"]);
        folder.commit("Remove");
        let all = revisions(&folder.0.join("other.SchDoc"), true).unwrap();
        assert!(all[0].files[0].is_deleted);
    }

    #[test]
    fn files_of_git_lfs_are_read_from_this_computer() {
        let folder = Folder::new("lfs");
        folder.git(&["init", "-q"]);
        let id = "ab12".repeat(16);
        let pointer =
            format!("version https://git-lfs.github.com/spec/v1\noid sha256:{id}\nsize 5\n");
        let path = folder.write("a.PcbDoc", &pointer);
        folder.commit("First");
        let revision = &revisions(&path, false).unwrap()[0];
        let read = || contents(&path, &revision.id, "a.PcbDoc");
        assert!(read().unwrap_err().contains("git lfs fetch"));
        folder.write(&format!(".git/lfs/objects/ab/12/{id}"), "board");
        assert_eq!(read().unwrap(), b"board");
    }

    #[test]
    fn what_isnt_in_a_repository_has_no_state() {
        let folder = Folder::new("none");
        let path = folder.write("a.SchDoc", "1");
        // Unless temporary files are in one themselves.
        if folder.0.ancestors().all(|f| !f.join(".git").exists()) {
            assert_eq!(status(std::slice::from_ref(&path)).unwrap(), None);
            assert_eq!(revisions(&path, false).unwrap(), []);
            assert!(contents(&path, "abc", "a.SchDoc").is_err());
        }
        assert_eq!(status(&[]).unwrap(), None);
    }

    #[test]
    fn numbers_of_revisions_are_no_options() {
        for id in ["", "--output=x", "HEAD", "abc:def"] {
            assert!(contents(Path::new("/a"), id, "a").is_err(), "{id}");
        }
    }

    /// Someone could send a project with a repository that starts a program when its state is asked for.
    #[test]
    #[cfg(unix)]
    fn a_repository_cant_start_programs() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("hostile");
        folder.git(&["init", "-q"]);
        folder.write(".gitattributes", "*.SchDoc filter=evil diff=evil\n");
        let path = folder.write("a.SchDoc", "1");
        folder.commit("First");
        let proof = folder.0.join("started");
        let script = folder.write(".git/evil.sh", "");
        let text = format!("#!/bin/sh\ntouch '{}'\ncat\n", proof.display());
        std::fs::write(&script, text).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = script.to_str().unwrap();
        for key in [
            "core.fsmonitor",
            "core.pager",
            "pager.log",
            "pager.status",
            "filter.evil.clean",
            "filter.evil.smudge",
            "filter.evil.process",
            "diff.external",
            "diff.evil.command",
            "diff.evil.textconv",
            "gpg.program",
            "core.sshCommand",
        ] {
            folder.git(&["config", key, script]);
        }
        folder.git(&["config", "filter.evil.required", "true"]);
        folder.git(&["config", "log.showSignature", "true"]);
        let _ = std::fs::remove_file(&proof);
        // As long as before, so that Git has to look inside.
        std::fs::write(&path, "2").unwrap();
        let found = status(std::slice::from_ref(&path)).unwrap().unwrap();
        assert_eq!(found.files[&path], State::Modified);
        let list = revisions(&path, false).unwrap();
        assert_eq!(list.len(), 1);
        revisions(&path, true).unwrap();
        assert_eq!(contents(&path, &list[0].id, "a.SchDoc").unwrap(), b"1");
        assert!(!proof.exists(), "the repository started a program");
    }
}
