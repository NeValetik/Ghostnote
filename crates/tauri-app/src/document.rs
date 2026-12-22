//! Projects as `.gnote` files: the commands behind File > New / Open / Save project and the
//! Source Control window. The file format and its version history live in `ghostnote-project`.

use std::fmt::Display;
use std::path::{Path, PathBuf};

use engine::{EngineCommand, Project};
use ghostnote_project::document::{self, Document};
use ghostnote_project::{self as gp, SavedState};
use serde::Serialize;
use tauri::State;

use super::{AppState, DawState, update_channel_ids};

fn err(e: impl Display) -> String {
    e.to_string()
}

const NO_FILE: &str = "This project is not saved as a .gnote file yet.";

/// Replaces the open project and tells the audio engine about it.
pub(crate) fn install_project(state: &AppState, daw: &mut DawState, project: Project, states: Vec<SavedState>) {
    daw.project = project;
    // Another version of the project can have different audio under the same sample path.
    daw.sample_cache.clear();
    daw.samples.clear();
    daw.engine.send(EngineCommand::Stop);
    daw.engine.send(EngineCommand::SetBpm(daw.project.bpm));
    daw.engine.send(EngineCommand::SetSwing(daw.project.swing));
    daw.engine.send(EngineCommand::SetMasterVolume(daw.project.master_volume));
    daw.engine.send(EngineCommand::SetMetronome(daw.project.metronome));
    daw.sync_all_with(states);
    update_channel_ids(state, &daw.project);
    daw.mark_clean();
}

/* ================================================================== DTOs */

#[derive(Debug, Clone, Serialize)]
pub struct VcsFileDto {
    path: String,
    /// `M`, `A`, `D` or `U` (untracked).
    status: String,
    staged: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VcsCommitDto {
    hash: String,
    short: String,
    message: String,
    author: String,
    /// Milliseconds since the epoch.
    date: i64,
    branch: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct VcsStateDto {
    /// The open project's `.gnote` file, if it has one.
    file: Option<String>,
    has_commits: bool,
    branch: Option<String>,
    /// The older version that is open, if one is.
    viewing: Option<String>,
    branches: Vec<String>,
    files: Vec<VcsFileDto>,
    commits: Vec<VcsCommitDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VcsActionResult {
    state: VcsStateDto,
    /// Set when another version of the project was loaded, so the interface must show it.
    project: Option<Project>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OpenedProjectDto {
    project: Project,
    file: String,
    warnings: Vec<String>,
}

fn file_dto(f: document::FileChange) -> VcsFileDto {
    VcsFileDto { path: f.path, status: f.status.code().to_string(), staged: f.staged }
}

fn state_dto(doc: Option<&Document>) -> Result<VcsStateDto, String> {
    let Some(doc) = doc else { return Ok(VcsStateDto::default()) };
    let status = doc.status().map_err(err)?;
    let commits = doc
        .log(100)
        .map_err(err)?
        .into_iter()
        .map(|c| VcsCommitDto {
            hash: c.id,
            short: c.short,
            message: c.message,
            author: c.author,
            date: c.timestamp * 1000,
            branch: status.branch.clone(),
        })
        .collect();
    Ok(VcsStateDto {
        file: Some(doc.path().to_string_lossy().into_owned()),
        has_commits: status.has_commits,
        branches: status.branches,
        files: status.files.into_iter().map(file_dto).collect(),
        commits,
        viewing: status.viewing,
        branch: Some(status.branch),
    })
}

/* ================================================================== project files */

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "My Project".into())
}

/// Asks where to put a `.gnote` file.
fn pick_destination(title: &str, name: &str) -> Option<PathBuf> {
    let safe: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let mut path = rfd::FileDialog::new()
        .set_title(title)
        .add_filter("Ghostnote project", &[document::EXTENSION])
        .set_file_name(format!("{safe}.{}", document::EXTENSION))
        .save_file()?;
    if !document::has_extension(&path) {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{}", document::EXTENSION));
        path.set_file_name(name);
    }
    Some(path)
}

/// Makes `doc` and `project` the open project.
fn adopt(state: &AppState, daw: &mut DawState, doc: Document, project: Project, warnings: Vec<String>) -> OpenedProjectDto {
    let file = doc.path().to_string_lossy().into_owned();
    let states = doc.states();
    daw.document = Some(doc);
    install_project(state, daw, project.clone(), states);
    OpenedProjectDto { project, file, warnings }
}

/// File > New project: a blank project in a new `.gnote` file.
#[tauri::command]
pub fn project_new_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    let Some(path) = pick_destination("New Ghostnote project", "My Song") else { return Ok(None) };
    let folders = state.daw.lock().map_err(err)?.sample_folders.clone();
    let mut project = crate::fresh_project(&file_stem(&path), &folders);
    let (doc, report) = Document::create(&path, &mut project, "New project").map_err(err)?;
    let mut daw = state.daw.lock().map_err(err)?;
    Ok(Some(adopt(&state, &mut daw, doc, project, report.warnings)))
}

/// File > Save project as: the open project in a new `.gnote` file. A project that already has a
/// file takes its history with it.
#[tauri::command]
pub fn project_save_as_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    let name = state.daw.lock().map_err(err)?.project.name.clone();
    let Some(path) = pick_destination("Save Ghostnote project", &name) else { return Ok(None) };
    let mut daw = state.daw.lock().map_err(err)?;
    let mut project = daw.project.clone();
    let states = daw.plugin_states();
    let (doc, report) = match &daw.document {
        Some(current) => {
            let doc = current.copy_to(&path).map_err(err)?;
            doc.set_states(&states).map_err(err)?;
            let report = doc.save(&mut project).map_err(err)?;
            (doc, report)
        }
        None => Document::create_with(&path, &mut project, &states, "First version").map_err(err)?,
    };
    // Sample paths now point into the new document's working copy.
    Ok(Some(adopt(&state, &mut daw, doc, project, report.warnings)))
}

/// File > Import project folder: a folder project from an older Ghostnote, as a new `.gnote` file.
/// The folder is only read.
#[tauri::command]
pub fn project_import_folder_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    let Some(dir) = rfd::FileDialog::new().set_title("Choose the project folder to import").pick_folder() else {
        return Ok(None);
    };
    let (mut project, loaded) = gp::load(&dir).map_err(err)?;
    let Some(path) = pick_destination("Save the imported project as", &project.name) else { return Ok(None) };
    let (doc, saved) = Document::create(&path, &mut project, "Imported from a project folder").map_err(err)?;
    let warnings = loaded.warnings.into_iter().chain(saved.warnings).collect();
    let mut daw = state.daw.lock().map_err(err)?;
    Ok(Some(adopt(&state, &mut daw, doc, project, warnings)))
}

fn open_file(state: &AppState, path: &Path) -> Result<OpenedProjectDto, String> {
    if document::has_extension(path) && !document::is_document(path) && path.parent().is_some_and(gp::is_project_dir) {
        return Err("This project was made by an older Ghostnote, which used folders. Use File > Import project folder to turn it into a .gnote file.".into());
    }
    let (doc, project, report) = Document::open(path).map_err(err)?;
    let mut daw = state.daw.lock().map_err(err)?;
    Ok(adopt(state, &mut daw, doc, project, report.warnings))
}

/// File > Open project.
#[tauri::command]
pub fn project_open_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    let Some(file) = rfd::FileDialog::new()
        .set_title("Open a Ghostnote project")
        .add_filter("Ghostnote project", &[document::EXTENSION])
        .pick_file()
    else {
        return Ok(None);
    };
    open_file(&state, &file).map(Some)
}

/// Opens a `.gnote` file the system handed over.
#[tauri::command]
pub fn project_open_path(state: State<AppState>, path: String) -> Result<OpenedProjectDto, String> {
    open_file(&state, Path::new(&path))
}

/// The project the system asked Ghostnote to open (a double-clicked `.gnote` file), handed out once.
#[tauri::command]
pub fn project_pending_open(state: State<AppState>) -> Option<String> {
    let mut pending = state.pending_open.lock().ok()?;
    pending.take().map(|p| p.to_string_lossy().into_owned())
}

/// The first command-line argument that names a `.gnote` file. `args[0]` is the program itself and
/// is skipped.
pub fn project_path_from_args(args: &[String]) -> Option<PathBuf> {
    args.iter().skip(1).filter(|a| !a.starts_with('-')).map(PathBuf::from).find(|p| p.is_file() && document::has_extension(p))
}

/// Remembers a project the system wants opened and tells the window, which then fetches it with
/// `project_pending_open`. Used for a second launch and for macOS open events.
pub fn request_open(app: &tauri::AppHandle, path: PathBuf) {
    use tauri::{Emitter, Manager};
    if let Ok(mut pending) = app.state::<AppState>().pending_open.lock() {
        *pending = Some(path.clone());
    }
    let _ = app.emit("open-project", path.to_string_lossy().into_owned());
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Ctrl+S: saves into the open `.gnote` file. Returns `None` when there is no file yet, in which
/// case the interface asks for one with "Save project as".
#[tauri::command]
pub fn project_save(state: State<AppState>) -> Result<Option<String>, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    if daw.document.is_none() {
        return Ok(None);
    }
    let states = daw.plugin_states();
    let DawState { document, project, .. } = &mut *daw;
    let Some(doc) = document else { return Ok(None) };
    doc.set_states(&states).map_err(err)?;
    doc.save(project).map_err(err)?;
    let file = doc.path().to_string_lossy().into_owned();
    daw.mark_clean();
    Ok(Some(file))
}

/* ================================================================== source control */

/// The Source Control window's state. With `sync`, the open project is written to the document's
/// working copy first, so the list of changes matches what is on screen. That does not save.
#[tauri::command]
pub fn vcs_state(state: State<AppState>, sync: bool) -> Result<VcsStateDto, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    let DawState { document, project, .. } = &mut *daw;
    if let (true, Some(doc)) = (sync, document.as_ref()) {
        doc.sync(project).map_err(err)?;
    }
    state_dto(document.as_ref())
}

/// Runs `op` on the open document, with the project as it is on screen, then returns the new state.
/// If `op` returns a project, that becomes the open one.
fn with_document(state: &AppState, op: impl FnOnce(&Document) -> gp::Result<Option<Project>>) -> Result<VcsActionResult, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    let states = daw.plugin_states();
    let project = {
        let DawState { document, project, .. } = &mut *daw;
        let doc = document.as_ref().ok_or(NO_FILE)?;
        doc.set_states(&states).map_err(err)?;
        doc.sync(project).map_err(err)?;
        op(doc).map_err(err)?
    };
    if let Some(project) = &project {
        let states = daw.document.as_ref().map(Document::states).unwrap_or_default();
        install_project(state, &mut daw, project.clone(), states);
    }
    Ok(VcsActionResult { state: state_dto(daw.document.as_ref())?, project })
}

#[tauri::command]
pub fn vcs_stage(state: State<AppState>, path: Option<String>) -> Result<VcsActionResult, String> {
    with_document(&state, |d| d.stage(path.as_deref()).map(|()| None))
}

#[tauri::command]
pub fn vcs_unstage(state: State<AppState>, path: Option<String>) -> Result<VcsActionResult, String> {
    with_document(&state, |d| d.unstage(path.as_deref()).map(|()| None))
}

#[tauri::command]
pub fn vcs_discard(state: State<AppState>, path: Option<String>) -> Result<VcsActionResult, String> {
    with_document(&state, |d| d.discard(path.as_deref()).map(|(p, _)| Some(p)))
}

#[tauri::command]
pub fn vcs_commit(state: State<AppState>, message: String) -> Result<VcsActionResult, String> {
    let done = with_document(&state, |d| d.commit(&message).map(|_| None))?;
    // Committing writes the project as it is on screen into the file.
    state.daw.lock().map_err(err)?.mark_clean();
    Ok(done)
}

#[tauri::command]
pub fn vcs_switch_branch(state: State<AppState>, name: String) -> Result<VcsActionResult, String> {
    with_document(&state, |d| d.switch_branch(&name).map(|(p, _)| Some(p)))
}

#[tauri::command]
pub fn vcs_create_branch(state: State<AppState>, name: String) -> Result<VcsActionResult, String> {
    with_document(&state, |d| d.create_branch(&name).map(|_| None))
}

#[tauri::command]
pub fn vcs_restore_version(state: State<AppState>, hash: String) -> Result<VcsActionResult, String> {
    with_document(&state, |d| d.restore_version(&hash).map(|(p, _)| Some(p)))
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedVersionDto {
    state: VcsStateDto,
    /// False when nothing had changed, so the newest version was already this one.
    created: bool,
    /// The `.gnote` file written to the chosen folder, if a folder was chosen.
    copy: Option<String>,
}

#[tauri::command]
pub fn vcs_pick_directory() -> Option<String> {
    let dir = rfd::FileDialog::new().set_title("Choose a folder for the version").pick_folder()?;
    Some(dir.to_string_lossy().into_owned())
}

/// File > Save version: records the project as it is on screen as a new version and, if `dir` is
/// given, also writes that version there as a `.gnote` file of its own.
#[tauri::command]
pub fn vcs_save_version(state: State<AppState>, message: String, dir: Option<String>) -> Result<SavedVersionDto, String> {
    let dir = dir.map(PathBuf::from);
    // Before anything is recorded, so a mistyped folder does not leave half the job done.
    if let Some(dir) = dir.as_deref().filter(|d| !d.is_dir()) {
        return Err(format!("{} is not a folder", dir.display()));
    }
    let mut daw = state.daw.lock().map_err(err)?;
    let states = daw.plugin_states();
    let DawState { document, project, .. } = &mut *daw;
    let doc = document.as_ref().ok_or(NO_FILE)?;
    doc.set_states(&states).map_err(err)?;
    doc.sync(project).map_err(err)?;
    let created = doc.save_version(&message).map_err(err)?.is_some();
    let copy = match &dir {
        Some(dir) => {
            let newest = doc.log(1).map_err(err)?.into_iter().next().ok_or("This project has no versions yet.")?;
            let path = doc.export_version(&newest.id, dir).map_err(|e| {
                if created { format!("The version is saved in the history, but the copy could not be written: {e}") } else { err(e) }
            })?;
            Some(path.to_string_lossy().into_owned())
        }
        None if !created => return Err("Nothing has changed since the last version.".into()),
        None => None,
    };
    let state = state_dto(Some(doc))?;
    if created {
        daw.mark_clean();
    }
    Ok(SavedVersionDto { state, created, copy })
}

#[tauri::command]
pub fn vcs_open_version(state: State<AppState>, hash: String) -> Result<VcsActionResult, String> {
    with_document(&state, |d| d.open_version(&hash).map(|(p, _)| Some(p)))
}

#[tauri::command]
pub fn vcs_version_changes(state: State<AppState>, hash: String) -> Result<Vec<VcsFileDto>, String> {
    let daw = state.daw.lock().map_err(err)?;
    let doc = daw.document.as_ref().ok_or(NO_FILE)?;
    Ok(doc.version_changes(&hash).map_err(err)?.into_iter().map(file_dto).collect())
}

#[tauri::command]
pub fn vcs_export_version(state: State<AppState>, hash: String, dir: String) -> Result<String, String> {
    let daw = state.daw.lock().map_err(err)?;
    let doc = daw.document.as_ref().ok_or(NO_FILE)?;
    let path = doc.export_version(&hash, Path::new(&dir)).map_err(err)?;
    Ok(path.to_string_lossy().into_owned())
}

/* ================================================================== plugins named in the project */

use std::sync::atomic::{AtomicBool, Ordering};

use ghostnote_project::{install as gp_install, registry as gp_registry, resolve as gp_resolve};
use tauri::{AppHandle, Emitter, Manager};

/// Only one install runs at a time, so two clicks cannot unpack into the same folder.
static INSTALLING: AtomicBool = AtomicBool::new(false);

/// True when this machine can already load the plugin: it is built in, a DSPF plugin, or a scanned VST.
/// The sampler is built in but is not in the registry, so it is named here.
fn plugin_available(daw: &DawState, id: &str) -> bool {
    id == plugins_builtin::SAMPLER_ID
        || daw.registry.list().iter().any(|p| p.metadata.id == id) || daw.vst_files.iter().any(|f| super::vst_id(f) == id)
}

/// The plugins the open project asks for that this machine lacks, and how to get each.
/// Plugins that are already installed are included with `status: installed`.
#[tauri::command]
pub fn project_plugin_needs(state: State<AppState>) -> Result<Vec<gp_resolve::PluginNeed>, String> {
    let daw = state.daw.lock().map_err(err)?;
    let Some(dir) = daw.document.as_ref().map(|d| d.work_dir().to_path_buf()) else { return Ok(Vec::new()) };
    gp_resolve::plan(&dir, &|id| plugin_available(&daw, id), &gp_registry::current_platform()).map_err(err)
}

/// Every free plugin Ghostnote can download, with what this computer already has marked as
/// installed. Feeds the "Get free plugins" window.
#[tauri::command]
pub fn plugin_catalog(state: State<AppState>) -> Result<Vec<gp_resolve::PluginNeed>, String> {
    let daw = state.daw.lock().map_err(err)?;
    Ok(gp_resolve::catalog(&|id| plugin_available(&daw, id), &gp_registry::current_platform()))
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginProgressDto {
    id: String,
    downloaded: u64,
    total: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginInstallResultDto {
    id: String,
    name: String,
    ok: bool,
    path: Option<String>,
    error: Option<String>,
}

/// Downloads the given plugins (checked against their pinned SHA-256) into the plugins folder.
/// Progress arrives as `plugin-install-progress` events. The interface then calls
/// `rescan_plugins` and `project_resync_plugins`, which must run on the main thread.
#[tauri::command]
pub async fn project_install_plugins(app: AppHandle, ids: Vec<String>) -> Result<Vec<PluginInstallResultDto>, String> {
    run_install(app, ids, true).await
}

/// Same download for the "Get free plugins" window: plugins come from the bundled registry, no
/// project needed.
#[tauri::command]
pub async fn plugin_catalog_install(app: AppHandle, ids: Vec<String>) -> Result<Vec<PluginInstallResultDto>, String> {
    run_install(app, ids, false).await
}

async fn run_install(app: AppHandle, ids: Vec<String>, from_project: bool) -> Result<Vec<PluginInstallResultDto>, String> {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("Plugins are already being downloaded.".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || install_plugins_blocking(&app, &ids, from_project)).await;
    INSTALLING.store(false, Ordering::SeqCst);
    result.map_err(err)?
}

fn install_plugins_blocking(app: &AppHandle, ids: &[String], from_project: bool) -> Result<Vec<PluginInstallResultDto>, String> {
    let (dir, plugins_dir) = {
        let state = app.state::<AppState>();
        let daw = state.daw.lock().map_err(err)?;
        let dir = if from_project { Some(daw.document.as_ref().ok_or(NO_FILE)?.work_dir().to_path_buf()) } else { None };
        (dir, daw.plugins_dir.clone())
    };
    let platform = gp_registry::current_platform();
    let mut results = Vec::new();
    for id in ids {
        let found = match &dir {
            Some(dir) => gp_resolve::download_for(dir, id, &platform),
            None => Ok(gp_resolve::registry_download(id, &platform)),
        };
        let outcome = match found {
            Ok(Some(d)) => {
                let name = d.name.clone();
                let events = app.clone();
                let emit_id = id.clone();
                let r = gp_install::install(&d, &plugins_dir, move |p| {
                    let _ = events.emit("plugin-install-progress", PluginProgressDto { id: emit_id.clone(), downloaded: p.downloaded, total: p.total });
                });
                (name, r.map_err(err))
            }
            Ok(None) => (id.clone(), Err("Ghostnote cannot download this plugin; install it yourself.".to_string())),
            Err(e) => (id.clone(), Err(err(e))),
        };
        results.push(match outcome {
            (name, Ok(path)) => PluginInstallResultDto { id: id.clone(), name, ok: true, path: Some(path.to_string_lossy().into_owned()), error: None },
            (name, Err(e)) => PluginInstallResultDto { id: id.clone(), name, ok: false, path: None, error: Some(e) },
        });
    }
    Ok(results)
}

/// After new plugins were installed and scanned: hands every channel to the audio engine again, so
/// channels that were silent for want of a plugin start playing.
#[tauri::command]
pub fn project_resync_plugins(state: State<AppState>) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(err)?;
    daw.reload_plugins();
    Ok(())
}

#[cfg(test)]
mod open_tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_double_clicked_gnote_file_is_found_among_the_arguments() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("Song.gnote");
        std::fs::write(&file, "x").unwrap();
        let arg = file.to_string_lossy().into_owned();
        assert_eq!(project_path_from_args(&args(&["ghostnote.exe", "--verbose", &arg])), Some(file));
    }

    #[test]
    fn arguments_that_are_not_projects_are_ignored() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("notes.txt"), "x").unwrap();
        let other = t.path().join("notes.txt").to_string_lossy().into_owned();
        assert_eq!(project_path_from_args(&args(&["ghostnote"])), None);
        assert_eq!(project_path_from_args(&args(&["ghostnote", &other, "missing.gnote"])), None);
    }
}
