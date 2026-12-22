//! Autosave and recovery. While a project has unsaved edits, a copy of it is kept in the app's data
//! folder as a `.gnote` file of its own; the user's file is never touched. Copies left behind by a
//! crash, or by quitting without saving, are offered at the next start.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use engine::Project;
use ghostnote_project::document::Document;
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use super::{AppState, DawState, document::install_project};

/// Copies from earlier sessions that are kept; older ones are deleted.
const KEEP: usize = 5;

/// One copy is written at a time.
static WRITING: Mutex<()> = Mutex::new(());

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryEntry {
    id: String,
    /// The project's name.
    name: String,
    /// Milliseconds since the epoch.
    saved_at: u64,
    /// The `.gnote` file the project belongs to, if it was ever saved.
    file: Option<String>,
}

/// The folder of copies. Each is `<id>.gnote` and a small `<id>.json` about it.
#[derive(Debug, Clone)]
struct Store {
    dir: PathBuf,
}

impl Store {
    fn paths(&self, id: &str) -> (PathBuf, PathBuf) {
        (self.dir.join(format!("{id}.gnote")), self.dir.join(format!("{id}.json")))
    }

    /// Entries, newest first. Anything unreadable is left out.
    fn list(&self) -> Vec<RecoveryEntry> {
        let Ok(files) = fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<RecoveryEntry> = files
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter_map(|p| serde_json::from_slice::<RecoveryEntry>(&fs::read(&p).ok()?).ok().filter(|e| p.file_stem().is_some_and(|s| s == e.id.as_str())))
            .filter(|e| self.paths(&e.id).0.is_file())
            .collect();
        out.sort_by_key(|e| std::cmp::Reverse(e.saved_at));
        out
    }

    /// Only ids that are in the folder are accepted, so an id can never name another path.
    fn find(&self, id: &str) -> Result<RecoveryEntry, String> {
        self.list().into_iter().find(|e| e.id == id).ok_or_else(|| "That copy no longer exists".into())
    }

    fn write(&self, id: &str, mut project: Project, file: Option<String>) -> Result<RecoveryEntry, String> {
        let _one = WRITING.lock().map_err(err)?;
        fs::create_dir_all(&self.dir).map_err(err)?;
        let entry = RecoveryEntry { id: id.into(), name: project.name.clone(), saved_at: now_ms(), file };
        let (copy, about) = self.paths(id);
        // Written beside and renamed into place, so a crash can't leave half a copy.
        Document::create(&copy, &mut project, "Autosave").map_err(err)?;
        let part = about.with_extension("part");
        fs::write(&part, serde_json::to_vec(&entry).map_err(err)?).map_err(err)?;
        fs::rename(&part, &about).map_err(err)?;
        Ok(entry)
    }

    fn remove(&self, id: &str) {
        let (copy, about) = self.paths(id);
        let _ = fs::remove_file(about);
        let _ = fs::remove_file(copy);
    }

    fn prune(&self, keep: usize) {
        for old in self.list().into_iter().skip(keep) {
            self.remove(&old.id);
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// Identifies the project's content. Which pattern is on screen and where samples are unpacked are
/// not edits.
fn fingerprint(project: &Project) -> u64 {
    let mut p = project.clone();
    p.active_pattern = 0;
    p.next_channel_id = 0;
    p.next_note_id = 0;
    for ch in &mut p.channels {
        ch.sample_path = ch.sample_path.as_ref().map(|_| String::new());
    }
    let mut h = DefaultHasher::new();
    serde_json::to_vec(&p).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Autosave's part of the app state.
pub struct Recovery {
    store: Option<Store>,
    /// This run's copy.
    session: String,
    /// The content that is safe in the user's file (or that a new project started with).
    clean: u64,
    /// The content of the newest copy.
    copied: Option<u64>,
    /// A recovered project's samples live in this document's private folder.
    source: Option<Document>,
}

impl Recovery {
    pub fn new(project: &Project) -> Self {
        Self { store: None, session: now_ms().to_string(), clean: fingerprint(project), copied: None, source: None }
    }

    /// Called once the app knows its data folder.
    pub fn open(&mut self, dir: PathBuf) {
        let store = Store { dir };
        store.prune(KEEP);
        self.store = Some(store);
    }
}

impl DawState {
    /// The project on screen is safely stored: there is nothing to recover.
    pub fn mark_clean(&mut self) {
        self.recovery.clean = fingerprint(&self.project);
        self.recovery.copied = None;
        if let Some(store) = &self.recovery.store {
            store.remove(&self.recovery.session);
        }
    }

    /// What to write, if there are edits no copy has yet.
    fn pending_copy(&self) -> Option<(Store, String, Project, Option<String>, u64)> {
        let r = &self.recovery;
        let mark = fingerprint(&self.project);
        if mark == r.clean || Some(mark) == r.copied {
            return None;
        }
        let file = self.document.as_ref().map(|d| d.path().to_string_lossy().into_owned());
        Some((r.store.clone()?, r.session.clone(), self.project.clone(), file, mark))
    }
}

/// Copies unsaved edits. Returns when the copy was made, or `None` if there was nothing new.
#[tauri::command(async)]
pub fn autosave(state: State<AppState>) -> Result<Option<u64>, String> {
    // The lock is not held while writing: that can take a moment with long recordings.
    let Some((store, id, project, file, mark)) = state.daw.lock().map_err(err)?.pending_copy() else { return Ok(None) };
    let entry = store.write(&id, project, file)?;
    let mut daw = state.daw.lock().map_err(err)?;
    if mark == daw.recovery.clean {
        // Saved in the meantime.
        store.remove(&id);
        return Ok(None);
    }
    daw.recovery.copied = Some(mark);
    Ok(Some(entry.saved_at))
}

/// The last chance to copy, as the app quits.
pub fn flush(state: &AppState) {
    let Some((store, id, project, file, _)) = state.daw.lock().ok().and_then(|d| d.pending_copy()) else { return };
    if let Err(e) = store.write(&id, project, file) {
        log::warn!("Could not keep unsaved changes: {e}");
    }
}

/// Copies left by earlier sessions.
#[tauri::command]
pub fn recovery_list(state: State<AppState>) -> Result<Vec<RecoveryEntry>, String> {
    let daw = state.daw.lock().map_err(err)?;
    let r = &daw.recovery;
    Ok(r.store.as_ref().map(Store::list).unwrap_or_default().into_iter().filter(|e| e.id != r.session).collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoveredDto {
    project: Project,
    /// The file that Save will write to.
    file: Option<String>,
    warnings: Vec<String>,
}

/// Opens a copy as unsaved edits of the file it belongs to.
#[tauri::command]
pub fn recovery_restore(state: State<AppState>, id: String) -> Result<RecoveredDto, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    let store = daw.recovery.store.clone().ok_or("Recovery is not available")?;
    let entry = store.find(&id)?;
    let (source, project, report) = Document::open(&store.paths(&id).0).map_err(err)?;
    let mut warnings = report.warnings;
    let document = entry.file.as_deref().and_then(|f| match Document::open(Path::new(f)) {
        Ok((doc, _, _)) => Some(doc),
        Err(e) => {
            warnings.push(format!("The original file could not be opened, so save this one under a new name ({e})"));
            None
        }
    });
    daw.document = document;
    install_project(&state, &mut daw, project);
    daw.recovery.source = Some(source);
    // Not clean: these edits are in no file yet. The copy goes on as this session's.
    daw.recovery.clean = 0;
    daw.recovery.copied = None;
    if let Some((store, session, project, file, mark)) = daw.pending_copy() {
        if store.write(&session, project, file).is_ok() {
            daw.recovery.copied = Some(mark);
            store.remove(&id);
        }
    }
    let file = daw.document.as_ref().map(|d| d.path().to_string_lossy().into_owned());
    Ok(RecoveredDto { project: daw.project.clone(), file, warnings })
}

#[tauri::command]
pub fn recovery_discard(state: State<AppState>, id: String) -> Result<(), String> {
    let daw = state.daw.lock().map_err(err)?;
    let store = daw.recovery.store.as_ref().ok_or("Recovery is not available")?;
    store.remove(&store.find(&id)?.id);
    Ok(())
}

/// The name written into new versions; empty goes back to the computer's user name.
#[tauri::command]
pub fn set_version_author(name: String) {
    ghostnote_project::document::set_author(&name);
}

pub fn data_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("recovery"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store { dir: dir.path().join("recovery") };
        (dir, store)
    }

    #[test]
    fn a_copy_comes_back_as_it_was() {
        let (_dir, store) = store();
        let mut project = Project::starter();
        project.name = "Night drive".into();
        project.bpm = 133.0;
        store.write("1", project.clone(), Some("/songs/night.gnote".into())).unwrap();

        let entry = store.find("1").unwrap();
        assert_eq!((entry.name.as_str(), entry.file.as_deref()), ("Night drive", Some("/songs/night.gnote")));
        let (_doc, back, _) = Document::open(&store.paths("1").0).unwrap();
        assert_eq!(fingerprint(&back), fingerprint(&project));
    }

    #[test]
    fn writing_again_replaces_the_copy_and_removing_leaves_nothing() {
        let (_dir, store) = store();
        store.write("1", Project::starter(), None).unwrap();
        store.write("1", Project::blank(), None).unwrap();
        assert_eq!(store.list().len(), 1);
        store.remove("1");
        assert_eq!(fs::read_dir(&store.dir).unwrap().count(), 0);
    }

    #[test]
    fn only_the_newest_copies_are_kept_and_ids_cannot_be_paths() {
        let (_dir, store) = store();
        for id in ["1", "2", "3"] {
            store.write(id, Project::blank(), None).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        store.prune(2);
        assert_eq!(store.list().iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["3", "2"]);
        assert!(store.find("../3").is_err());
    }

    #[test]
    fn looking_at_another_pattern_is_not_an_edit() {
        let a = Project::starter();
        let mut b = a.clone();
        b.active_pattern = 1;
        assert_eq!(fingerprint(&a), fingerprint(&b));
        b.bpm += 1.0;
        assert_ne!(fingerprint(&a), fingerprint(&b));
    }
}
