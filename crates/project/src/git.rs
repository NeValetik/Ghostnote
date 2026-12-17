//! A thin, dependency-free wrapper around the system `git`.
//!
//! Ghostnote does not bundle Git: it needs a Git of at least [`MIN_GIT_VERSION`] on the machine.
//! [`check`] says whether that is the case and, if not, how to install it.

use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};

/// Oldest Git that has `git switch` and `git restore`.
pub const MIN_GIT_VERSION: (u32, u32, u32) = (2, 23, 0);

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("Git is not installed (or is not on your PATH)")]
    NotInstalled,
    #[error("Git {found} is too old; Ghostnote needs {}.{}.{} or newer", MIN_GIT_VERSION.0, MIN_GIT_VERSION.1, MIN_GIT_VERSION.2)]
    TooOld { found: String },
    #[error("{} is not a Git repository", .0.display())]
    NotARepo(PathBuf),
    #[error("there is nothing staged to commit")]
    NothingStaged,
    #[error("the commit message is empty")]
    EmptyMessage,
    #[error("{0}")]
    Invalid(String),
    #[error("git {args} failed: {stderr}")]
    Failed { args: String, stderr: String },
    #[error("could not run git: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, GitError>;

/* ================================================================== is git there? */

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// The text after "git version ", e.g. `2.45.1.windows.1`.
    pub raw: String,
}

impl GitVersion {
    pub fn meets_minimum(&self) -> bool {
        (self.major, self.minor, self.patch) >= MIN_GIT_VERSION
    }
}

/// Parses the output of `git --version`: `git version 2.43.0`, `git version 2.39.3 (Apple Git-146)`,
/// `git version 2.45.1.windows.1`.
pub fn parse_version(output: &str) -> Option<GitVersion> {
    let raw = output.trim().strip_prefix("git version ")?.trim().to_string();
    let mut nums = raw.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse::<u32>());
    let major = nums.next()?.ok()?;
    let minor = nums.next().and_then(|n| n.ok()).unwrap_or(0);
    let patch = nums.next().and_then(|n| n.ok()).unwrap_or(0);
    Some(GitVersion { major, minor, patch, raw })
}

/// Runs `git --version`.
pub fn detect() -> Result<GitVersion> {
    let out = match git().arg("--version").output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(GitError::NotInstalled),
        Err(e) => return Err(e.into()),
    };
    if !out.status.success() {
        return Err(GitError::NotInstalled);
    }
    parse_version(&String::from_utf8_lossy(&out.stdout)).ok_or(GitError::NotInstalled)
}

/// Like [`detect`], but also fails when the version is too old.
pub fn require() -> Result<GitVersion> {
    let v = detect()?;
    if v.meets_minimum() { Ok(v) } else { Err(GitError::TooOld { found: v.raw }) }
}

pub fn lfs_installed() -> bool {
    git().args(["lfs", "version"]).output().map(|o| o.status.success()).unwrap_or(false)
}

/// Everything the interface needs to explain the Git requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCheck {
    pub installed: bool,
    pub version: Option<String>,
    pub meets_minimum: bool,
    pub minimum: String,
    pub lfs: bool,
    pub help: InstallHelp,
}

pub fn check() -> GitCheck {
    let minimum = format!("{}.{}", MIN_GIT_VERSION.0, MIN_GIT_VERSION.1);
    match detect() {
        Ok(v) => GitCheck {
            installed: true,
            meets_minimum: v.meets_minimum(),
            version: Some(v.raw),
            minimum,
            lfs: lfs_installed(),
            help: install_help(),
        },
        Err(_) => GitCheck { installed: false, version: None, meets_minimum: false, minimum, lfs: false, help: install_help() },
    }
}

/* ================================================================== installing git */

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallCommand {
    pub label: &'static str,
    pub command: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallHelp {
    pub os: &'static str,
    /// The official download page for this system.
    pub download_url: &'static str,
    /// Package-manager commands that install Git, to copy into a terminal.
    pub commands: Vec<InstallCommand>,
}

pub fn install_help() -> InstallHelp {
    install_help_for(std::env::consts::OS)
}

pub fn install_help_for(os: &str) -> InstallHelp {
    match os {
        "windows" => InstallHelp {
            os: "windows",
            download_url: "https://git-scm.com/download/win",
            commands: vec![InstallCommand { label: "winget", command: "winget install --id Git.Git -e --source winget" }],
        },
        "macos" => InstallHelp {
            os: "macos",
            download_url: "https://git-scm.com/download/mac",
            commands: vec![
                InstallCommand { label: "Xcode tools", command: "xcode-select --install" },
                InstallCommand { label: "Homebrew", command: "brew install git" },
            ],
        },
        _ => InstallHelp {
            os: "linux",
            download_url: "https://git-scm.com/download/linux",
            commands: vec![
                InstallCommand { label: "Debian / Ubuntu", command: "sudo apt install git" },
                InstallCommand { label: "Fedora", command: "sudo dnf install git" },
                InstallCommand { label: "Arch", command: "sudo pacman -S git" },
                InstallCommand { label: "openSUSE", command: "sudo zypper install git" },
            ],
        },
    }
}

/// Links the app may open in the browser on request. Anything else is refused.
pub fn is_allowed_external_url(url: &str) -> bool {
    const ALLOWED: &[&str] = &["https://git-scm.com/", "https://git-lfs.com/", "https://github.com/TimurCravtov/Ghostnote"];
    ALLOWED.iter().any(|p| url == p.trim_end_matches('/') || url.starts_with(p)) && !url.contains(char::is_whitespace)
}

/* ================================================================== running git */

fn git() -> Command {
    let mut cmd = Command::new("git");
    cmd.env("LC_ALL", "C").env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn run_raw(dir: &Path, args: &[&str]) -> Result<Output> {
    let out = git().arg("-C").arg(dir).args(args).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { GitError::NotInstalled } else { GitError::Io(e) }
    })?;
    Ok(out)
}

fn run(dir: &Path, args: &[&str]) -> Result<String> {
    let out = run_raw(dir, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let mut stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.is_empty() {
            stderr = String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
        Err(GitError::Failed { args: args.join(" "), stderr })
    }
}

fn succeeds(dir: &Path, args: &[&str]) -> bool {
    run_raw(dir, args).map(|o| o.status.success()).unwrap_or(false)
}

/// A path from the interface must stay inside the repository.
fn checked_path(path: &str) -> Result<&str> {
    let p = Path::new(path);
    let bad = path.is_empty()
        || p.is_absolute()
        || p.components().any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir));
    if bad { Err(GitError::Invalid(format!("not a path inside the project: {path:?}"))) } else { Ok(path) }
}

fn checked_rev(rev: &str) -> Result<&str> {
    if (4..=64).contains(&rev.len()) && rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(rev)
    } else {
        Err(GitError::Invalid(format!("not a commit id: {rev:?}")))
    }
}

/* ================================================================== the repository */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Modified,
    Added,
    Deleted,
    Untracked,
    Renamed,
    Conflicted,
}

impl FileStatus {
    /// The one-letter code shown in Source Control.
    pub fn code(self) -> char {
        match self {
            FileStatus::Modified => 'M',
            FileStatus::Added => 'A',
            FileStatus::Deleted => 'D',
            FileStatus::Untracked => 'U',
            FileStatus::Renamed => 'R',
            FileStatus::Conflicted => 'C',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub status: FileStatus,
    pub staged: bool,
    /// For renames: the old path.
    pub from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    /// `None` while HEAD is detached.
    pub branch: Option<String>,
    pub has_commits: bool,
    pub files: Vec<FileChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInfo {
    pub hash: String,
    pub short: String,
    pub author: String,
    /// Seconds since the epoch.
    pub timestamp: i64,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct Repo {
    dir: PathBuf,
}

impl Repo {
    /// Opens the repository whose root is exactly `dir`. A folder that merely sits inside some other
    /// repository does not count.
    pub fn open(dir: &Path) -> Result<Repo> {
        let top = run(dir, &["rev-parse", "--show-toplevel"]).map_err(|e| match e {
            GitError::Failed { .. } => GitError::NotARepo(dir.to_path_buf()),
            other => other,
        })?;
        let top = PathBuf::from(top.trim());
        let same = match (top.canonicalize(), dir.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if same { Ok(Repo { dir: dir.to_path_buf() }) } else { Err(GitError::NotARepo(dir.to_path_buf())) }
    }

    pub fn is_repo(dir: &Path) -> bool {
        Repo::open(dir).is_ok()
    }

    /// `git init`, with `main` as the first branch.
    pub fn init(dir: &Path) -> Result<Repo> {
        std::fs::create_dir_all(dir)?;
        run(dir, &["init", "-q"])?;
        run(dir, &["symbolic-ref", "HEAD", "refs/heads/main"])?;
        Repo::open(dir)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        run(&self.dir, args)
    }

    pub fn has_commits(&self) -> bool {
        succeeds(&self.dir, &["rev-parse", "--verify", "-q", "HEAD"])
    }

    pub fn current_branch(&self) -> Option<String> {
        self.run(&["symbolic-ref", "--short", "-q", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn branches(&self) -> Result<Vec<String>> {
        let out = self.run(&["for-each-ref", "--format=%(refname:short)", "refs/heads"])?;
        let mut list: Vec<String> = out.lines().map(str::to_string).filter(|l| !l.is_empty()).collect();
        // A fresh repository has no branch ref yet, but it is on one.
        if let Some(cur) = self.current_branch() {
            if !list.contains(&cur) {
                list.push(cur);
            }
        }
        list.sort();
        Ok(list)
    }

    /* ---- status ---- */

    pub fn status(&self) -> Result<RepoStatus> {
        let out = self.run(&["status", "--porcelain=v1", "-z", "--branch", "--untracked-files=all"])?;
        let mut status = parse_status(&out);
        status.has_commits = self.has_commits();
        if status.branch.is_none() && self.current_branch().is_some() {
            status.branch = self.current_branch();
        }
        Ok(status)
    }

    /* ---- staging ---- */

    pub fn stage(&self, path: &str) -> Result<()> {
        self.run(&["add", "-A", "--", checked_path(path)?]).map(drop)
    }

    pub fn stage_all(&self) -> Result<()> {
        self.run(&["add", "-A"]).map(drop)
    }

    pub fn unstage(&self, path: &str) -> Result<()> {
        let path = checked_path(path)?;
        if self.has_commits() {
            self.run(&["restore", "--staged", "--", path]).map(drop)
        } else {
            self.run(&["rm", "--cached", "-r", "-q", "--ignore-unmatch", "--", path]).map(drop)
        }
    }

    pub fn unstage_all(&self) -> Result<()> {
        if self.has_commits() {
            self.run(&["restore", "--staged", "--", "."]).map(drop)
        } else {
            self.run(&["rm", "--cached", "-r", "-q", "--ignore-unmatch", "--", "."]).map(drop)
        }
    }

    /// Throws away the working-tree changes to one file. An untracked file is deleted.
    pub fn discard(&self, path: &str) -> Result<()> {
        let path = checked_path(path)?;
        let untracked = self.status()?.files.iter().any(|f| f.path == path && f.status == FileStatus::Untracked);
        if untracked {
            self.run(&["clean", "-f", "-q", "--", path]).map(drop)
        } else {
            self.run(&["restore", "--", path]).map(drop)
        }
    }

    /// Throws away changes to tracked files. Untracked files are left alone.
    pub fn discard_all(&self) -> Result<()> {
        if self.has_commits() { self.run(&["restore", "--", "."]).map(drop) } else { Ok(()) }
    }

    /* ---- history ---- */

    /// Commits what is staged and returns the short hash. If Git has no name and email configured,
    /// a placeholder identity is used for this commit only.
    pub fn commit(&self, message: &str) -> Result<String> {
        let message = message.trim();
        if message.is_empty() {
            return Err(GitError::EmptyMessage);
        }
        if !self.status()?.files.iter().any(|f| f.staged) {
            return Err(GitError::NothingStaged);
        }
        let mut args: Vec<&str> = Vec::new();
        let has = |key: &str| self.run(&["config", "--get", key]).map(|v| !v.trim().is_empty()).unwrap_or(false);
        if !has("user.name") {
            args.extend(["-c", "user.name=Ghostnote user"]);
        }
        if !has("user.email") {
            args.extend(["-c", "user.email=ghostnote@localhost"]);
        }
        args.extend(["commit", "-q", "-m", message]);
        self.run(&args)?;
        Ok(self.run(&["rev-parse", "--short", "HEAD"])?.trim().to_string())
    }

    /// Commits on the current branch, newest first.
    pub fn log(&self, limit: usize) -> Result<Vec<CommitInfo>> {
        if !self.has_commits() {
            return Ok(Vec::new());
        }
        let n = format!("-n{}", limit.max(1));
        let out = self.run(&["log", &n, "--format=%H%x1f%h%x1f%an%x1f%at%x1f%s%x1e"])?;
        Ok(out
            .split('\x1e')
            .filter_map(|rec| {
                let mut f = rec.trim_start_matches('\n').split('\x1f');
                Some(CommitInfo {
                    hash: f.next()?.to_string(),
                    short: f.next()?.to_string(),
                    author: f.next()?.to_string(),
                    timestamp: f.next()?.parse().ok()?,
                    message: f.next()?.to_string(),
                })
            })
            .collect())
    }

    /* ---- branches and versions ---- */

    pub fn switch_branch(&self, name: &str) -> Result<()> {
        if !self.branches()?.iter().any(|b| b == name) {
            return Err(GitError::Invalid(format!("no branch named {name}")));
        }
        if !self.has_commits() {
            return self.run(&["symbolic-ref", "HEAD", &format!("refs/heads/{name}")]).map(drop);
        }
        self.run(&["switch", "-q", name]).map(drop)
    }

    /// Creates a branch from the current commit and switches to it. Spaces become dashes.
    pub fn create_branch(&self, name: &str) -> Result<String> {
        let name = name.trim().split_whitespace().collect::<Vec<_>>().join("-");
        if name.is_empty() || name.starts_with('-') || !succeeds(&self.dir, &["check-ref-format", "--branch", &name]) {
            return Err(GitError::Invalid(format!("{name:?} is not a valid branch name")));
        }
        if self.branches()?.contains(&name) {
            return Err(GitError::Invalid(format!("a branch named {name} already exists")));
        }
        if self.has_commits() {
            self.run(&["switch", "-q", "-c", &name])?;
        } else {
            self.run(&["symbolic-ref", "HEAD", &format!("refs/heads/{name}")])?;
        }
        Ok(name)
    }

    /// Makes the files match an older commit, leaving the result as uncommitted changes you can
    /// commit as a new checkpoint. History is not rewritten.
    pub fn restore_version(&self, rev: &str) -> Result<()> {
        let rev = checked_rev(rev)?;
        self.run(&["read-tree", "--reset", "-u", rev]).map(drop)
    }
}

/// Parses `git status --porcelain=v1 -z --branch`.
pub fn parse_status(out: &str) -> RepoStatus {
    let mut branch = None;
    let mut files = Vec::new();
    let mut tokens = out.split('\0').filter(|t| !t.is_empty());
    while let Some(tok) = tokens.next() {
        if let Some(head) = tok.strip_prefix("## ") {
            branch = parse_branch_line(head);
            continue;
        }
        if tok.len() < 4 {
            continue;
        }
        let (xy, path) = tok.split_at(3);
        let (x, y) = (xy.as_bytes()[0] as char, xy.as_bytes()[1] as char);
        let path = path.to_string();
        let from = if matches!(x, 'R' | 'C') { tokens.next().map(str::to_string) } else { None };

        if (x, y) == ('?', '?') {
            files.push(FileChange { path, status: FileStatus::Untracked, staged: false, from: None });
        } else if (x, y) == ('!', '!') {
            continue;
        } else if matches!((x, y), ('D', 'D') | ('A', 'A') | ('U', _) | (_, 'U')) {
            files.push(FileChange { path, status: FileStatus::Conflicted, staged: false, from: None });
        } else {
            if x != ' ' {
                files.push(FileChange { path: path.clone(), status: code_to_status(x), staged: true, from: from.clone() });
            }
            if y != ' ' {
                files.push(FileChange { path, status: code_to_status(y), staged: false, from: None });
            }
        }
    }
    RepoStatus { branch, has_commits: true, files }
}

fn code_to_status(c: char) -> FileStatus {
    match c {
        'A' => FileStatus::Added,
        'D' => FileStatus::Deleted,
        'R' | 'C' => FileStatus::Renamed,
        _ => FileStatus::Modified, // M, T
    }
}

fn parse_branch_line(head: &str) -> Option<String> {
    if head.starts_with("HEAD (no branch)") {
        return None;
    }
    if let Some(rest) = head.strip_prefix("No commits yet on ").or_else(|| head.strip_prefix("Initial commit on ")) {
        return Some(rest.trim().to_string());
    }
    Some(head.split("...").next().unwrap_or(head).split(' ').next().unwrap_or(head).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_version_strings_git_prints() {
        let v = parse_version("git version 2.43.0\n").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (2, 43, 0));
        let v = parse_version("git version 2.39.3 (Apple Git-146)").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (2, 39, 3));
        let v = parse_version("git version 2.45.1.windows.1").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (2, 45, 1));
        let v = parse_version("git version 2.23").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (2, 23, 0));
        assert!(parse_version("not git").is_none());
        assert!(parse_version("").is_none());
    }

    #[test]
    fn minimum_version_is_enforced() {
        assert!(parse_version("git version 2.23.0").unwrap().meets_minimum());
        assert!(parse_version("git version 3.0.0").unwrap().meets_minimum());
        assert!(!parse_version("git version 2.22.9").unwrap().meets_minimum());
        assert!(!parse_version("git version 1.9.1").unwrap().meets_minimum());
    }

    #[test]
    fn every_platform_has_a_download_page_and_a_command() {
        for os in ["windows", "macos", "linux", "freebsd"] {
            let h = install_help_for(os);
            assert!(h.download_url.starts_with("https://git-scm.com/download/"), "{os}");
            assert!(!h.commands.is_empty(), "{os}");
            assert!(is_allowed_external_url(h.download_url), "{os}");
        }
        assert_eq!(install_help_for("windows").os, "windows");
        assert_eq!(install_help_for("freebsd").os, "linux");
    }

    #[test]
    fn only_known_links_can_be_opened() {
        assert!(is_allowed_external_url("https://git-scm.com/download/win"));
        assert!(is_allowed_external_url("https://git-lfs.com/"));
        assert!(!is_allowed_external_url("https://git-scm.com.evil.example/"));
        assert!(!is_allowed_external_url("http://git-scm.com/"));
        assert!(!is_allowed_external_url("file:///etc/passwd"));
        assert!(!is_allowed_external_url("https://example.com/ https://git-scm.com/"));
        assert!(!is_allowed_external_url("calc.exe"));
    }

    #[test]
    fn parses_status_output() {
        let out = "## main...origin/main [ahead 1]\0 M channels/001-kick.json\0M  mixer.json\0MM patterns/01-a.json\0\
                   R  new.json\0old.json\0?? samples/a.wav\0 D gone.json\0UU both.json\0";
        let s = parse_status(out);
        assert_eq!(s.branch.as_deref(), Some("main"));
        let find = |p: &str, staged: bool| s.files.iter().find(|f| f.path == p && f.staged == staged);
        assert_eq!(find("channels/001-kick.json", false).unwrap().status, FileStatus::Modified);
        assert_eq!(find("mixer.json", true).unwrap().status, FileStatus::Modified);
        assert!(find("patterns/01-a.json", true).is_some() && find("patterns/01-a.json", false).is_some());
        let r = find("new.json", true).unwrap();
        assert_eq!((r.status, r.from.as_deref()), (FileStatus::Renamed, Some("old.json")));
        assert_eq!(find("samples/a.wav", false).unwrap().status, FileStatus::Untracked);
        assert_eq!(find("gone.json", false).unwrap().status, FileStatus::Deleted);
        assert_eq!(find("both.json", false).unwrap().status, FileStatus::Conflicted);
    }

    #[test]
    fn parses_branch_lines() {
        assert_eq!(parse_branch_line("main"), Some("main".into()));
        assert_eq!(parse_branch_line("feat/x...origin/feat/x [behind 2]"), Some("feat/x".into()));
        assert_eq!(parse_branch_line("No commits yet on main"), Some("main".into()));
        assert_eq!(parse_branch_line("Initial commit on dev"), Some("dev".into()));
        assert_eq!(parse_branch_line("HEAD (no branch)"), None);
    }

    #[test]
    fn paths_and_revisions_are_validated() {
        assert!(checked_path("channels/001-kick.json").is_ok());
        assert!(checked_path("../outside").is_err());
        assert!(checked_path("/etc/passwd").is_err());
        assert!(checked_path("").is_err());
        assert!(checked_rev("a41c9e2").is_ok());
        assert!(checked_rev("--hard").is_err());
        assert!(checked_rev("HEAD~1; rm -rf").is_err());
    }
}
