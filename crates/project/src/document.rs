//! A Ghostnote project as one `.gnote` file, with its own version history.
//!
//! The file is an SQLite database. A project is a set of small named files (the layout
//! [`crate::folder`] writes: manifest, channels, patterns, samples, ...), and the database keeps
//! them content-addressed:
//!
//! * `objects`: file contents by SHA-256, stored once however many versions use them;
//! * `files`: two trees of `path -> hash`, the **saved** project and the **staged** changes;
//! * `commits` and `branches`: versions (commits), each pointing at a tree object and its parent.
//!
//! An older version can be opened without moving the branch, like a detached checkout in Git. Which
//! one is open is kept in `meta`, so it survives closing the file.
//!
//! An open [`Document`] unpacks the saved tree into a private temporary folder. That folder is the
//! working copy: the engine plays samples from it and the list of unstaged changes is computed
//! against it. The `.gnote` file itself changes only on [`Document::save`] and on version-control
//! operations, each in a single transaction.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine::Project;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::error::{ProjectError, Result, io_at};
use crate::files::{ARRANGEMENT, CHANNELS_DIR, LOCKFILE, MANIFEST, MIXER, PATTERNS_DIR, SAMPLES_DIR, STATE_DIR};
use crate::folder::{self, LoadReport, SaveReport};
use crate::resolve::safe_archive_path;
use crate::states::{self, SavedState};

/// File extension of a project, without the dot.
pub const EXTENSION: &str = "gnote";

/// `GNOT`, in the SQLite header, so another program's database is not mistaken for a project.
const APPLICATION_ID: i32 = 0x474E_4F54;
/// Version of the database schema.
const SCHEMA_VERSION: i32 = 1;
const FIRST_BRANCH: &str = "main";

const SAVED: &str = "saved";
const STAGED: &str = "staged";

const SCHEMA: &str = "
CREATE TABLE objects (hash TEXT PRIMARY KEY, data BLOB NOT NULL);
CREATE TABLE files (area TEXT NOT NULL, path TEXT NOT NULL, hash TEXT NOT NULL, PRIMARY KEY (area, path));
CREATE TABLE commits (
    id      TEXT PRIMARY KEY,
    parent  TEXT REFERENCES commits(id),
    tree    TEXT NOT NULL REFERENCES objects(hash),
    message TEXT NOT NULL,
    author  TEXT NOT NULL,
    time    INTEGER NOT NULL
);
CREATE TABLE branches (name TEXT PRIMARY KEY, head TEXT REFERENCES commits(id));
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

type Tree = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Modified,
    Added,
    Deleted,
    Untracked,
}

impl FileStatus {
    /// The one-letter code shown in Source Control.
    pub fn code(self) -> char {
        match self {
            FileStatus::Modified => 'M',
            FileStatus::Added => 'A',
            FileStatus::Deleted => 'D',
            FileStatus::Untracked => 'U',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub status: FileStatus,
    pub staged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub branch: String,
    /// The older version that is open, or `None` when the project is at the tip of `branch`.
    pub viewing: Option<String>,
    pub branches: Vec<String>,
    pub has_commits: bool,
    pub files: Vec<FileChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInfo {
    pub id: String,
    pub short: String,
    pub author: String,
    /// Seconds since the epoch.
    pub timestamp: i64,
    pub message: String,
}

/// True for a path with the `.gnote` extension.
pub fn has_extension(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// True when `path` is a file that starts like a `.gnote` database. Cheap; used to pick a project
/// out of command-line arguments.
pub fn is_document(path: &Path) -> bool {
    use std::io::Read;
    let mut header = [0u8; 72];
    has_extension(path)
        && fs::File::open(path).and_then(|mut f| f.read_exact(&mut header)).is_ok()
        && header.starts_with(b"SQLite format 3\0")
        && header[68..72] == APPLICATION_ID.to_be_bytes()
}

/// An open `.gnote` project.
#[derive(Debug)]
pub struct Document {
    path: PathBuf,
    work: tempfile::TempDir,
}

fn invalid(message: impl Into<String>) -> ProjectError {
    ProjectError::Invalid(message.into())
}

fn db(e: rusqlite::Error) -> ProjectError {
    ProjectError::Invalid(format!("project file: {e}"))
}

impl Document {
    /* ================================================================== opening */

    /// Writes `project` as a new `.gnote` file at `path`, with one checkpoint holding all of it.
    /// An existing file at `path` is replaced, and only once the new one is complete.
    pub fn create(path: &Path, project: &mut Project, message: &str) -> Result<(Document, SaveReport)> {
        Self::create_with(path, project, &[], message)
    }

    /// The same, with the plugins' own settings.
    pub fn create_with(path: &Path, project: &mut Project, states: &[SavedState], message: &str) -> Result<(Document, SaveReport)> {
        let work = work_dir()?;
        let report = folder::save(project, work.path())?;
        states::write(work.path(), states)?;
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let staging = tempfile::Builder::new().prefix(".ghostnote-").tempdir_in(parent).map_err(io_at(parent))?;
        let fresh = staging.path().join("new.gnote");
        {
            let mut conn = Connection::open(&fresh).map_err(db)?;
            let tx = conn.transaction().map_err(db)?;
            tx.execute_batch(SCHEMA).map_err(db)?;
            tx.pragma_update(None, "application_id", APPLICATION_ID).map_err(db)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION).map_err(db)?;
            tx.execute("INSERT INTO branches (name, head) VALUES (?1, NULL)", [FIRST_BRANCH]).map_err(db)?;
            tx.execute("INSERT INTO meta (key, value) VALUES ('branch', ?1)", [FIRST_BRANCH]).map_err(db)?;
            let tree = store_working_tree(&tx, work.path())?;
            write_area(&tx, SAVED, &tree)?;
            write_area(&tx, STAGED, &tree)?;
            add_commit(&tx, &tree, message)?;
            tx.commit().map_err(db)?;
        }
        fs::rename(&fresh, path).map_err(io_at(path))?;
        Ok((Document { path: path.to_path_buf(), work }, report))
    }

    /// Opens a `.gnote` file and loads the project as it was last saved.
    pub fn open(path: &Path) -> Result<(Document, Project, LoadReport)> {
        let doc = Document { path: path.to_path_buf(), work: work_dir()? };
        let conn = doc.connect()?;
        materialize(&conn, doc.work.path(), &read_area(&conn, SAVED)?)?;
        let (project, report) = doc.load()?;
        Ok((doc, project, report))
    }

    /// Copies this document, history included, to `path` and returns the copy, opened.
    /// Unsaved edits are not included; call [`Document::save`] on the result.
    pub fn copy_to(&self, path: &Path) -> Result<Document> {
        let same = path.canonicalize().ok().zip(self.path.canonicalize().ok()).is_some_and(|(a, b)| a == b);
        if !same {
            let parent = match path.parent() {
                Some(p) if !p.as_os_str().is_empty() => p,
                _ => Path::new("."),
            };
            let staging = tempfile::Builder::new().prefix(".ghostnote-").tempdir_in(parent).map_err(io_at(parent))?;
            let fresh = staging.path().join("copy.gnote");
            fs::copy(&self.path, &fresh).map_err(io_at(&self.path))?;
            fs::rename(&fresh, path).map_err(io_at(path))?;
        }
        let copy = Document { path: path.to_path_buf(), work: work_dir()? };
        let conn = copy.connect()?;
        materialize(&conn, copy.work.path(), &read_area(&conn, SAVED)?)?;
        Ok(copy)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The private folder holding the unpacked project (manifest, lock file, samples, ...).
    pub fn work_dir(&self) -> &Path {
        self.work.path()
    }

    fn connect(&self) -> Result<Connection> {
        // Never create a database here: a moved or deleted project must be an error.
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if !self.path.is_file() {
            return Err(invalid(format!("{} does not exist (was it moved or deleted?)", self.path.display())));
        }
        let conn = Connection::open_with_flags(&self.path, flags).map_err(db)?;
        conn.busy_timeout(Duration::from_secs(3)).map_err(db)?;
        let not_ours = || invalid(format!("{} is not a Ghostnote project file", self.path.display()));
        let id: i32 = conn.pragma_query_value(None, "application_id", |r| r.get(0)).map_err(|_| not_ours())?;
        if id != APPLICATION_ID {
            return Err(not_ours());
        }
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).map_err(db)?;
        if version > SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedFormat { found: version as u32, supported: SCHEMA_VERSION as u32 });
        }
        Ok(conn)
    }

    fn load(&self) -> Result<(Project, LoadReport)> {
        let (mut project, mut report) = folder::load(self.work.path())?;
        // A project file from someone else must not be able to point a sampler at a file on this
        // computer (which the next save would then copy into the project).
        let root = self.work.path().canonicalize().map_err(io_at(self.work.path()))?;
        for ch in &mut project.channels {
            let Some(path) = ch.sample_path.as_deref() else { continue };
            let inside = match Path::new(path).canonicalize() {
                Ok(full) => full.starts_with(&root),
                Err(_) => Path::new(path)
                    .strip_prefix(self.work.path())
                    .is_ok_and(|rel| safe_archive_path(&rel.to_string_lossy())),
            };
            if !inside {
                report.warnings.push(format!("{}: ignored a sample path that points outside the project", ch.name));
                ch.sample_path = None;
            }
        }
        Ok((project, report))
    }

    /* ================================================================== saving */

    /// Writes `project` into the working copy only. The `.gnote` file is not touched, so this is
    /// what Source Control calls to see what has changed.
    pub fn sync(&self, project: &mut Project) -> Result<SaveReport> {
        folder::save(project, self.work.path())
    }

    /// Puts the plugins' own settings into the working copy, in place of the ones there. Like
    /// [`Document::sync`], this doesn't touch the file.
    pub fn set_states(&self, states: &[SavedState]) -> Result<()> {
        states::write(self.work.path(), states)
    }

    /// The plugins' own settings in the working copy.
    pub fn states(&self) -> Vec<SavedState> {
        states::read(self.work.path())
    }

    /// Saves `project` into the `.gnote` file.
    pub fn save(&self, project: &mut Project) -> Result<SaveReport> {
        let report = self.sync(project)?;
        self.write(|_| Ok(()))?;
        Ok(report)
    }

    /// Runs `op` in one transaction that also records the working copy as the saved project.
    fn write<T>(&self, op: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.connect()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
        let tree = store_working_tree(&tx, self.work.path())?;
        write_area(&tx, SAVED, &tree)?;
        let out = op(&tx)?;
        collect_garbage(&tx)?;
        tx.commit().map_err(db)?;
        Ok(out)
    }

    /* ================================================================== version control */

    /// What differs between the last checkpoint, the staged changes and the working copy.
    pub fn status(&self) -> Result<Status> {
        let conn = self.connect()?;
        let branch = current_branch(&conn)?;
        let head = head_tree(&conn)?;
        let staged = read_area(&conn, STAGED)?;
        let work = hash_working_tree(self.work.path())?;

        let mut files = Vec::new();
        diff(&head, &staged, true, &mut files);
        diff(&staged, &work, false, &mut files);
        let mut stmt = conn.prepare("SELECT name FROM branches ORDER BY name").map_err(db)?;
        let branches = stmt.query_map([], |r| r.get(0)).map_err(db)?.collect::<rusqlite::Result<_>>().map_err(db)?;
        Ok(Status { branch, viewing: viewing_id(&conn)?, branches, has_commits: head_id(&conn)?.is_some(), files })
    }

    /// Stages one changed file, or everything when `path` is `None`.
    pub fn stage(&self, path: Option<&str>) -> Result<()> {
        self.write(|tx| {
            let work = read_area(tx, SAVED)?;
            let Some(path) = path else { return write_area(tx, STAGED, &work) };
            let mut staged = read_area(tx, STAGED)?;
            copy_entry(&work, &mut staged, path);
            write_area(tx, STAGED, &staged)
        })
    }

    /// Takes one file, or everything when `path` is `None`, out of the staged changes.
    pub fn unstage(&self, path: Option<&str>) -> Result<()> {
        self.write(|tx| {
            let head = head_tree(tx)?;
            let Some(path) = path else { return write_area(tx, STAGED, &head) };
            let mut staged = read_area(tx, STAGED)?;
            copy_entry(&head, &mut staged, path);
            write_area(tx, STAGED, &staged)
        })
    }

    /// Throws away the unstaged changes to one file, or to every file that is already tracked when
    /// `path` is `None` (new files are only removed when named). Returns the project to show.
    pub fn discard(&self, path: Option<&str>) -> Result<(Project, LoadReport)> {
        let conn = self.connect()?;
        let staged = read_area(&conn, STAGED)?;
        let mut target = hash_working_tree(self.work.path())?;
        match path {
            Some(path) => copy_entry(&staged, &mut target, path),
            None => target.extend(staged.clone()),
        }
        self.replace_working_copy(conn, &target, |_| Ok(()))
    }

    /// Records the staged changes as a checkpoint and returns its short id.
    pub fn commit(&self, message: &str) -> Result<String> {
        let message = message.trim();
        if message.is_empty() {
            return Err(invalid("the commit message is empty"));
        }
        self.write(|tx| {
            ensure_on_branch(tx)?;
            let staged = read_area(tx, STAGED)?;
            if staged == head_tree(tx)? {
                return Err(invalid("there is nothing staged to commit"));
            }
            Ok(short(&add_commit(tx, &staged, message)?))
        })
    }

    /// Saves everything in the working copy as a new version, staged or not. Returns its id, or
    /// `None` when nothing has changed since the last version.
    pub fn save_version(&self, message: &str) -> Result<Option<String>> {
        let message = message.trim();
        if message.is_empty() {
            return Err(invalid("give the version a name"));
        }
        self.write(|tx| {
            ensure_on_branch(tx)?;
            let tree = read_area(tx, SAVED)?;
            write_area(tx, STAGED, &tree)?;
            if tree == head_tree(tx)? {
                return Ok(None);
            }
            add_commit(tx, &tree, message).map(Some)
        })
    }

    /// Versions on the current branch, newest first. The whole branch, also while an older
    /// version is open.
    pub fn log(&self, limit: usize) -> Result<Vec<CommitInfo>> {
        let conn = self.connect()?;
        let mut out = Vec::new();
        let mut next = branch_head(&conn)?;
        let mut stmt = conn.prepare("SELECT parent, message, author, time FROM commits WHERE id = ?1").map_err(db)?;
        while let Some(id) = next.take() {
            if out.len() >= limit {
                break;
            }
            let (parent, info) = stmt
                .query_row([&id], |r| {
                    let info = CommitInfo { id: id.clone(), short: short(&id), message: r.get(1)?, author: r.get(2)?, timestamp: r.get(3)? };
                    Ok((r.get::<_, Option<String>>(0)?, info))
                })
                .map_err(db)?;
            out.push(info);
            next = parent;
        }
        Ok(out)
    }

    /// Creates a branch at the current checkpoint and switches to it. Changes in progress come
    /// along. Spaces in the name become dashes.
    pub fn create_branch(&self, name: &str) -> Result<String> {
        let name = name.split_whitespace().collect::<Vec<_>>().join("-");
        if name.is_empty() || name.len() > 100 || name.chars().any(char::is_control) {
            return Err(invalid(format!("{name:?} is not a valid branch name")));
        }
        self.write(|tx| {
            let exists = tx.query_row("SELECT 1 FROM branches WHERE name = ?1", [&name], |_| Ok(())).optional().map_err(db)?;
            if exists.is_some() {
                return Err(invalid(format!("a branch named {name} already exists")));
            }
            tx.execute("INSERT INTO branches (name, head) VALUES (?1, ?2)", params![name, head_id(tx)?]).map_err(db)?;
            set_current_branch(tx, &name)?;
            set_viewing(tx, None)
        })?;
        Ok(name)
    }

    /// Switches to another branch and returns its project. Refused while there are changes that
    /// are not in a checkpoint, because they would be lost.
    pub fn switch_branch(&self, name: &str) -> Result<(Project, LoadReport)> {
        let conn = self.connect()?;
        let head: Option<String> = conn
            .query_row("SELECT head FROM branches WHERE name = ?1", [name], |r| r.get(0))
            .optional()
            .map_err(db)?
            .ok_or_else(|| invalid(format!("no branch named {name}")))?;
        self.ensure_clean(&conn, "switching branches")?;
        let target = tree_of(&conn, head.as_deref())?;
        self.replace_working_copy(conn, &target, |tx| {
            write_area(tx, STAGED, &target)?;
            set_current_branch(tx, name)?;
            set_viewing(tx, None)
        })
    }

    /// Opens a version as it was, without changing the branch. Opening the newest version of the
    /// branch is the same as going back to the branch. Refused while there are changes that would
    /// be lost.
    pub fn open_version(&self, id: &str) -> Result<(Project, LoadReport)> {
        let conn = self.connect()?;
        ensure_known(&conn, id)?;
        self.ensure_clean(&conn, "opening another version")?;
        let viewing = (branch_head(&conn)?.as_deref() != Some(id)).then(|| id.to_string());
        let target = tree_of(&conn, Some(id))?;
        self.replace_working_copy(conn, &target, |tx| {
            write_area(tx, STAGED, &target)?;
            set_viewing(tx, viewing.as_deref())
        })
    }

    /// The files a version changed compared with the one before it.
    pub fn version_changes(&self, id: &str) -> Result<Vec<FileChange>> {
        let conn = self.connect()?;
        ensure_known(&conn, id)?;
        let parent: Option<String> = conn.query_row("SELECT parent FROM commits WHERE id = ?1", [id], |r| r.get(0)).map_err(db)?;
        let mut files = Vec::new();
        diff(&tree_of(&conn, parent.as_deref())?, &tree_of(&conn, Some(id))?, true, &mut files);
        Ok(files)
    }

    /// Writes a version into `dir` as a `.gnote` file of its own and returns its path. The copy
    /// holds that version and the ones leading up to it: nothing newer, and no other branches.
    pub fn export_version(&self, id: &str, dir: &Path) -> Result<PathBuf> {
        let message: String = {
            let conn = self.connect()?;
            ensure_known(&conn, id)?;
            conn.query_row("SELECT message FROM commits WHERE id = ?1", [id], |r| r.get(0)).map_err(db)?
        };
        if !dir.is_dir() {
            return Err(invalid(format!("{} is not a folder", dir.display())));
        }
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Project".into());
        let label: String = message
            .chars()
            .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
            .take(60)
            .collect();
        let dest = dir.join(format!("{stem} - {} ({}).{EXTENSION}", label.trim(), short(id)));
        if dest.exists() {
            return Err(invalid(format!("{} already exists", dest.display())));
        }

        let staging = tempfile::Builder::new().prefix(".ghostnote-").tempdir_in(dir).map_err(io_at(dir))?;
        let fresh = staging.path().join("version.gnote");
        fs::copy(&self.path, &fresh).map_err(io_at(&self.path))?;
        {
            let mut conn = Connection::open(&fresh).map_err(db)?;
            let tx = conn.transaction().map_err(db)?;
            tx.pragma_update(None, "defer_foreign_keys", true).map_err(db)?;
            tx.execute("DELETE FROM branches", []).map_err(db)?;
            tx.execute(
                "WITH RECURSIVE keep(id) AS (
                     SELECT ?1 UNION SELECT c.parent FROM commits c JOIN keep k ON c.id = k.id WHERE c.parent IS NOT NULL
                 )
                 DELETE FROM commits WHERE id NOT IN (SELECT id FROM keep)",
                [id],
            )
            .map_err(db)?;
            tx.execute("INSERT INTO branches (name, head) VALUES (?1, ?2)", params![FIRST_BRANCH, id]).map_err(db)?;
            set_current_branch(&tx, FIRST_BRANCH)?;
            set_viewing(&tx, None)?;
            let tree = tree_of(&tx, Some(id))?;
            write_area(&tx, SAVED, &tree)?;
            write_area(&tx, STAGED, &tree)?;
            collect_garbage(&tx)?;
            tx.commit().map_err(db)?;
            // Deleted rows stay readable in the file's free pages until it is rebuilt.
            conn.execute_batch("VACUUM").map_err(db)?;
        }
        fs::rename(&fresh, &dest).map_err(io_at(&dest))?;
        Ok(dest)
    }

    /// Makes the project match an older checkpoint, as staged changes that can be committed as a
    /// new one. History is not rewritten. Refused while there are changes that would be lost.
    pub fn restore_version(&self, id: &str) -> Result<(Project, LoadReport)> {
        let conn = self.connect()?;
        ensure_known(&conn, id)?;
        self.ensure_clean(&conn, "restoring an older version")?;
        let target = tree_of(&conn, Some(id))?;
        self.replace_working_copy(conn, &target, |tx| {
            write_area(tx, STAGED, &target)?;
            set_viewing(tx, None)
        })
    }

    fn ensure_clean(&self, conn: &Connection, action: &str) -> Result<()> {
        let head = head_tree(conn)?;
        if read_area(conn, STAGED)? != head || hash_working_tree(self.work.path())? != head {
            return Err(invalid(if viewing_id(conn)?.is_some() {
                format!("you changed this older version: create a branch to keep the changes, or discard them before {action}")
            } else {
                format!("save a version or discard your changes before {action}, or they would be lost")
            }));
        }
        Ok(())
    }

    /// Makes `target` the working copy and the saved project, and runs `op` in the same
    /// transaction. If any step fails, the working copy is put back.
    fn replace_working_copy(
        &self,
        mut conn: Connection,
        target: &Tree,
        op: impl FnOnce(&Transaction) -> Result<()>,
    ) -> Result<(Project, LoadReport)> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
        // Store the current contents first: they are what a rollback needs.
        let before = store_working_tree(&tx, self.work.path())?;
        let result = materialize(&tx, self.work.path(), target).and_then(|()| {
            let loaded = self.load()?;
            write_area(&tx, SAVED, target)?;
            op(&tx)?;
            collect_garbage(&tx)?;
            Ok(loaded)
        });
        match result {
            Ok(loaded) => {
                tx.commit().map_err(db)?;
                Ok(loaded)
            }
            Err(e) => {
                let _ = materialize(&tx, self.work.path(), &before);
                Err(e)
            }
        }
    }
}

/* ================================================================== trees and objects */

fn work_dir() -> Result<tempfile::TempDir> {
    let base = std::env::temp_dir();
    tempfile::Builder::new().prefix("ghostnote-project-").tempdir().map_err(io_at(base))
}

fn hash_bytes(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn short(id: &str) -> String {
    id.chars().take(7).collect()
}

/// Reads the files that make up the project in `dir`: `path -> contents`. Samples that no channel
/// uses any more are left out.
fn read_working_files(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut out = BTreeMap::new();
    for name in [MANIFEST, LOCKFILE, ARRANGEMENT, MIXER] {
        let path = dir.join(name);
        if path.is_file() {
            out.insert(name.to_string(), fs::read(&path).map_err(io_at(&path))?);
        }
    }
    let mut used_samples = BTreeSet::new();
    for sub in [CHANNELS_DIR, PATTERNS_DIR, STATE_DIR] {
        let folder = dir.join(sub);
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries {
            let path = entry.map_err(io_at(&folder))?.path();
            if !path.is_file() || !path.extension().is_some_and(|e| e == "json") {
                continue;
            }
            let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let data = fs::read(&path).map_err(io_at(&path))?;
            if sub == CHANNELS_DIR {
                if let Ok(ch) = serde_json::from_slice::<crate::files::ChannelFile>(&data) {
                    used_samples.extend(ch.sample.map(|s| s.path));
                }
            }
            out.insert(format!("{sub}/{name}"), data);
        }
    }
    for rel in used_samples {
        if !rel.starts_with(&format!("{SAMPLES_DIR}/")) || !safe_archive_path(&rel) {
            continue;
        }
        let path = dir.join(&rel);
        if path.is_file() {
            out.insert(rel, fs::read(&path).map_err(io_at(&path))?);
        }
    }
    Ok(out)
}

fn hash_working_tree(dir: &Path) -> Result<Tree> {
    Ok(read_working_files(dir)?.into_iter().map(|(path, data)| (path, hash_bytes(&data))).collect())
}

fn store_object(conn: &Connection, data: &[u8]) -> Result<String> {
    let hash = hash_bytes(data);
    conn.execute("INSERT OR IGNORE INTO objects (hash, data) VALUES (?1, ?2)", params![hash, data]).map_err(db)?;
    Ok(hash)
}

fn read_object(conn: &Connection, hash: &str) -> Result<Vec<u8>> {
    let data: Vec<u8> = conn
        .query_row("SELECT data FROM objects WHERE hash = ?1", [hash], |r| r.get(0))
        .optional()
        .map_err(db)?
        .ok_or_else(|| invalid(format!("the project file is damaged: {} is missing", short(hash))))?;
    if hash_bytes(&data) != hash {
        return Err(invalid(format!("the project file is damaged: {} does not match its checksum", short(hash))));
    }
    Ok(data)
}

fn store_working_tree(conn: &Connection, dir: &Path) -> Result<Tree> {
    read_working_files(dir)?.into_iter().map(|(path, data)| Ok((path, store_object(conn, &data)?))).collect()
}

fn read_area(conn: &Connection, area: &str) -> Result<Tree> {
    let mut stmt = conn.prepare("SELECT path, hash FROM files WHERE area = ?1").map_err(db)?;
    stmt.query_map([area], |r| Ok((r.get(0)?, r.get(1)?))).map_err(db)?.collect::<rusqlite::Result<_>>().map_err(db)
}

fn write_area(conn: &Connection, area: &str, tree: &Tree) -> Result<()> {
    conn.execute("DELETE FROM files WHERE area = ?1", [area]).map_err(db)?;
    let mut stmt = conn.prepare("INSERT INTO files (area, path, hash) VALUES (?1, ?2, ?3)").map_err(db)?;
    for (path, hash) in tree {
        stmt.execute(params![area, path, hash]).map_err(db)?;
    }
    Ok(())
}

fn copy_entry(from: &Tree, to: &mut Tree, path: &str) {
    match from.get(path) {
        Some(hash) => {
            to.insert(path.to_string(), hash.clone());
        }
        None => {
            to.remove(path);
        }
    }
}

fn diff(old: &Tree, new: &Tree, staged: bool, out: &mut Vec<FileChange>) {
    let paths: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for path in paths {
        let status = match (old.get(path), new.get(path)) {
            (None, Some(_)) if staged => FileStatus::Added,
            (None, Some(_)) => FileStatus::Untracked,
            (Some(_), None) => FileStatus::Deleted,
            (Some(a), Some(b)) if a != b => FileStatus::Modified,
            _ => continue,
        };
        out.push(FileChange { path: path.clone(), status, staged });
    }
}

/// Makes the files in `dir` match `tree`. Samples that are not in the tree stay on disk, so an
/// undo in the app can still find them; they are simply not part of the project.
fn materialize(conn: &Connection, dir: &Path, tree: &Tree) -> Result<()> {
    // Paths come from the project file, which may come from anywhere.
    if let Some(bad) = tree.keys().find(|p| !safe_archive_path(p)) {
        return Err(invalid(format!("the project file contains an unsafe path: {bad:?}")));
    }
    for sub in [CHANNELS_DIR, PATTERNS_DIR, STATE_DIR] {
        let folder = dir.join(sub);
        if folder.is_dir() {
            fs::remove_dir_all(&folder).map_err(io_at(&folder))?;
        }
    }
    for name in [MANIFEST, LOCKFILE, ARRANGEMENT, MIXER] {
        let path = dir.join(name);
        if path.is_file() && !tree.contains_key(name) {
            fs::remove_file(&path).map_err(io_at(&path))?;
        }
    }
    for (rel, hash) in tree {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_at(parent))?;
        }
        fs::write(&path, read_object(conn, hash)?).map_err(io_at(&path))?;
    }
    Ok(())
}

/* ================================================================== commits and branches */

fn current_branch(conn: &Connection) -> Result<String> {
    conn.query_row("SELECT value FROM meta WHERE key = 'branch'", [], |r| r.get(0)).map_err(db)
}

fn set_current_branch(conn: &Connection, name: &str) -> Result<()> {
    conn.execute("UPDATE meta SET value = ?1 WHERE key = 'branch'", [name]).map(drop).map_err(db)
}

fn branch_head(conn: &Connection) -> Result<Option<String>> {
    conn.query_row("SELECT head FROM branches WHERE name = ?1", [current_branch(conn)?], |r| r.get(0)).map_err(db)
}

fn viewing_id(conn: &Connection) -> Result<Option<String>> {
    conn.query_row("SELECT value FROM meta WHERE key = 'viewing'", [], |r| r.get(0)).optional().map_err(db)
}

fn set_viewing(conn: &Connection, id: Option<&str>) -> Result<()> {
    match id {
        Some(id) => conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('viewing', ?1)", [id]),
        None => conn.execute("DELETE FROM meta WHERE key = 'viewing'", []),
    }
    .map(drop)
    .map_err(db)
}

/// The version the working copy is based on: the open older version, or the branch's newest.
fn head_id(conn: &Connection) -> Result<Option<String>> {
    match viewing_id(conn)? {
        Some(id) => Ok(Some(id)),
        None => branch_head(conn),
    }
}

fn ensure_on_branch(conn: &Connection) -> Result<()> {
    if viewing_id(conn)?.is_some() {
        return Err(invalid("you are looking at an older version: create a branch from it, or go back to the latest version first"));
    }
    Ok(())
}

fn ensure_known(conn: &Connection, id: &str) -> Result<()> {
    let known = conn.query_row("SELECT 1 FROM commits WHERE id = ?1", [id], |_| Ok(())).optional().map_err(db)?;
    known.ok_or_else(|| invalid(format!("no version {id:?} in this project")))
}

fn tree_of(conn: &Connection, commit: Option<&str>) -> Result<Tree> {
    let Some(id) = commit else { return Ok(Tree::new()) };
    let tree: String = conn.query_row("SELECT tree FROM commits WHERE id = ?1", [id], |r| r.get(0)).map_err(db)?;
    serde_json::from_slice(&read_object(conn, &tree)?).map_err(|e| invalid(format!("the project file is damaged: {e}")))
}

fn head_tree(conn: &Connection) -> Result<Tree> {
    tree_of(conn, head_id(conn)?.as_deref())
}

/// The name chosen in the app; empty means the computer's user name.
static AUTHOR: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Sets the author of versions made from now on. An empty name goes back to the computer's user name.
pub fn set_author(name: &str) {
    if let Ok(mut author) = AUTHOR.write() {
        *author = name.trim().chars().take(80).collect();
    }
}

fn author() -> String {
    if let Some(name) = AUTHOR.read().ok().filter(|n| !n.is_empty()) {
        return name.clone();
    }
    ["USERNAME", "USER"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| "Ghostnote user".into())
}

fn add_commit(conn: &Connection, tree: &Tree, message: &str) -> Result<String> {
    let tree_hash = store_object(conn, &serde_json::to_vec(tree).expect("a tree always serializes"))?;
    let parent = head_id(conn)?;
    let author = author();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let identity = format!("{tree_hash}\0{}\0{author}\0{}\0{message}", parent.as_deref().unwrap_or(""), now.as_nanos());
    let id = hash_bytes(identity.as_bytes());
    conn.execute(
        "INSERT INTO commits (id, parent, tree, message, author, time) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, parent, tree_hash, message, author, now.as_secs() as i64],
    )
    .map_err(db)?;
    conn.execute("UPDATE branches SET head = ?1 WHERE name = ?2", params![id, current_branch(conn)?]).map_err(db)?;
    Ok(id)
}

/// Drops contents that no checkpoint and neither tree refers to (superseded saves).
fn collect_garbage(conn: &Connection) -> Result<()> {
    let mut live: BTreeSet<String> = BTreeSet::new();
    live.extend(read_area(conn, SAVED)?.into_values());
    live.extend(read_area(conn, STAGED)?.into_values());
    let mut stmt = conn.prepare("SELECT DISTINCT tree FROM commits").map_err(db)?;
    let trees: Vec<String> = stmt.query_map([], |r| r.get(0)).map_err(db)?.collect::<rusqlite::Result<_>>().map_err(db)?;
    for hash in trees {
        let tree: Tree = serde_json::from_slice(&read_object(conn, &hash)?).map_err(|e| invalid(format!("the project file is damaged: {e}")))?;
        live.extend(tree.into_values());
        live.insert(hash);
    }
    let mut stmt = conn.prepare("SELECT hash FROM objects").map_err(db)?;
    let all: Vec<String> = stmt.query_map([], |r| r.get(0)).map_err(db)?.collect::<rusqlite::Result<_>>().map_err(db)?;
    for hash in all.into_iter().filter(|h| !live.contains(h)) {
        conn.execute("DELETE FROM objects WHERE hash = ?1", [hash]).map_err(db)?;
    }
    Ok(())
}
