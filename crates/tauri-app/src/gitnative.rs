//! Git-native project folders: the commands behind File > project folders, the Git requirement
//! dialog and the Source Control window. The format and the Git wrapper live in `ghostnote-project`.

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::process::Command;

use engine::{EngineCommand, Project};
use ghostnote_project::git::{self, Repo};
use ghostnote_project::{self as gp};
use serde::Serialize;
use tauri::State;

use super::{AppState, DawState, update_channel_ids};

fn err(e: impl Display) -> String {
    e.to_string()
}

/// Replaces the open project and tells the audio engine about it.
fn install_project(state: &AppState, daw: &mut DawState, project: Project, dir: Option<PathBuf>) {
    daw.project = project;
    daw.project_dir = dir;
    daw.engine.send(EngineCommand::Stop);
    daw.engine.send(EngineCommand::SetBpm(daw.project.bpm));
    daw.engine.send(EngineCommand::SetSwing(daw.project.swing));
    daw.engine.send(EngineCommand::SetMasterVolume(daw.project.master_volume));
    daw.engine.send(EngineCommand::SetMetronome(daw.project.metronome));
    daw.sync_all_channels_to_engine();
    update_channel_ids(state, &daw.project);
}

/// A project with the starter's sounds but no notes.
fn blank_project(name: &str) -> Project {
    let mut proj = Project::starter();
    proj.name = name.into();
    for pat in &mut proj.patterns {
        for track in &mut pat.tracks {
            for cell in &mut track.steps {
                cell.active = false;
            }
            track.notes.clear();
        }
    }
    proj
}

/* ================================================================== DTOs */

#[derive(Debug, Clone, Serialize)]
pub struct InstallCommandDto {
    label: String,
    command: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitCheckDto {
    installed: bool,
    version: Option<String>,
    meets_minimum: bool,
    minimum: String,
    lfs: bool,
    os: String,
    download_url: String,
    commands: Vec<InstallCommandDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitFileDto {
    path: String,
    /// `M`, `A`, `D`, `U` (untracked), `R` (renamed) or `C` (conflicted).
    status: String,
    staged: bool,
    from: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitCommitDto {
    hash: String,
    short: String,
    message: String,
    author: String,
    /// Milliseconds since the epoch.
    date: i64,
    branch: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct GitStateDto {
    /// The open project's folder, if it has one.
    project_dir: Option<String>,
    /// The folder is a Git repository.
    is_repo: bool,
    has_commits: bool,
    branch: Option<String>,
    branches: Vec<String>,
    files: Vec<GitFileDto>,
    commits: Vec<GitCommitDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitActionResult {
    state: GitStateDto,
    /// Set when files on disk changed under the open project, so the interface must reload it.
    project: Option<Project>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OpenedProjectDto {
    project: Project,
    dir: String,
    is_repo: bool,
    warnings: Vec<String>,
}

fn check_dto() -> GitCheckDto {
    let c = git::check();
    GitCheckDto {
        installed: c.installed,
        version: c.version,
        meets_minimum: c.meets_minimum,
        minimum: c.minimum,
        lfs: c.lfs,
        os: c.help.os.into(),
        download_url: c.help.download_url.into(),
        commands: c
            .help
            .commands
            .into_iter()
            .map(|c| InstallCommandDto { label: c.label.into(), command: c.command.into() })
            .collect(),
    }
}

fn state_dto(dir: Option<&Path>) -> Result<GitStateDto, String> {
    let Some(dir) = dir else { return Ok(GitStateDto::default()) };
    let base = GitStateDto { project_dir: Some(dir.to_string_lossy().into_owned()), ..Default::default() };
    let repo = match Repo::open(dir) {
        Ok(r) => r,
        Err(git::GitError::NotARepo(_)) => return Ok(base),
        Err(e) => return Err(err(e)),
    };
    let status = repo.status().map_err(err)?;
    let branch = status.branch.clone().unwrap_or_else(|| "HEAD".into());
    Ok(GitStateDto {
        is_repo: true,
        has_commits: status.has_commits,
        branches: repo.branches().map_err(err)?,
        files: status
            .files
            .iter()
            .map(|f| GitFileDto {
                path: f.path.clone(),
                status: f.status.code().to_string(),
                staged: f.staged,
                from: f.from.clone(),
            })
            .collect(),
        commits: repo
            .log(100)
            .map_err(err)?
            .into_iter()
            .map(|c| GitCommitDto {
                hash: c.hash,
                short: c.short,
                message: c.message,
                author: c.author,
                date: c.timestamp * 1000,
                branch: branch.clone(),
            })
            .collect(),
        branch: status.branch,
        ..base
    })
}

/* ================================================================== is Git there? */

#[tauri::command]
pub fn git_check() -> GitCheckDto {
    check_dto()
}

/// Opens one of a few known links (the Git download page, ...) in the system browser.
#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    if !git::is_allowed_external_url(&url) {
        return Err("That link is not on the list of links Ghostnote opens.".into());
    }
    // No shell is involved, so the URL cannot be interpreted as a command.
    #[cfg(target_os = "windows")]
    let mut cmd = Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    cmd.arg(&url).spawn().map(drop).map_err(|e| format!("Could not open your browser: {e}"))
}

fn require_git() -> Result<(), String> {
    git::require().map(drop).map_err(err)
}

/* ================================================================== project folders */

/// A folder to put a new project in: it must be empty (a lone `.git` is fine).
fn ensure_empty(dir: &Path) -> Result<(), String> {
    let others = std::fs::read_dir(dir)
        .map_err(err)?
        .flatten()
        .filter(|e| e.file_name() != ".git")
        .count();
    if others == 0 {
        Ok(())
    } else {
        Err(format!("Choose an empty folder: {} has {others} item(s) in it already.", dir.display()))
    }
}

/// `git init` (if needed) and a first commit with everything that is there.
fn start_repository(dir: &Path, message: &str) -> Result<(), String> {
    let repo = if Repo::is_repo(dir) { Repo::open(dir) } else { Repo::init(dir) }.map_err(err)?;
    repo.stage_all().map_err(err)?;
    repo.commit(message).map(drop).map_err(err)
}

fn folder_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "My Project".into())
}

/// File > New project folder: a blank project in an empty folder, under Git from the start.
#[tauri::command]
pub fn project_new_folder_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    require_git()?;
    let Some(dir) = rfd::FileDialog::new().set_title("Choose an empty folder for the new project").pick_folder() else {
        return Ok(None);
    };
    ensure_empty(&dir)?;
    let mut project = blank_project(&folder_name(&dir));
    let report = gp::save(&mut project, &dir).map_err(err)?;
    start_repository(&dir, "init: new project")?;

    let mut daw = state.daw.lock().map_err(err)?;
    install_project(&state, &mut daw, project.clone(), Some(dir.clone()));
    Ok(Some(OpenedProjectDto { project, dir: dir.to_string_lossy().into_owned(), is_repo: true, warnings: report.warnings }))
}

/// File > Save as project folder: the open project, as a folder under Git.
#[tauri::command]
pub fn project_save_folder_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    require_git()?;
    let Some(dir) = rfd::FileDialog::new().set_title("Choose an empty folder to save this project in").pick_folder() else {
        return Ok(None);
    };
    ensure_empty(&dir)?;
    let mut daw = state.daw.lock().map_err(err)?;
    let mut project = daw.project.clone();
    let report = gp::save(&mut project, &dir).map_err(err)?;
    start_repository(&dir, "init: first version of this project")?;
    // Copied samples now point inside the folder.
    install_project(&state, &mut daw, project.clone(), Some(dir.clone()));
    Ok(Some(OpenedProjectDto { project, dir: dir.to_string_lossy().into_owned(), is_repo: true, warnings: report.warnings }))
}

/// Loads the project in `dir` and makes it the open one.
fn open_dir(state: &AppState, dir: PathBuf) -> Result<OpenedProjectDto, String> {
    let (project, report) = gp::load(&dir).map_err(err)?;
    // Projects saved before the `.gnote` file existed get one now, so they can be double-clicked.
    // A read-only folder just goes without.
    let _ = gp::ensure_launcher(&dir);
    let is_repo = Repo::is_repo(&dir);
    let mut daw = state.daw.lock().map_err(err)?;
    install_project(state, &mut daw, project.clone(), Some(dir.clone()));
    Ok(OpenedProjectDto { project, dir: dir.to_string_lossy().into_owned(), is_repo, warnings: report.warnings })
}

/// File > Open project folder.
#[tauri::command]
pub fn project_open_folder_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    require_git()?;
    let Some(dir) = rfd::FileDialog::new().set_title("Open a Ghostnote project folder").pick_folder() else {
        return Ok(None);
    };
    open_dir(&state, dir).map(Some)
}

/// File > Open project: pick a `.gnote` file (or a `ghostnote.toml`).
#[tauri::command]
pub fn project_open_file_dialog(state: State<AppState>) -> Result<Option<OpenedProjectDto>, String> {
    require_git()?;
    let Some(file) = rfd::FileDialog::new()
        .set_title("Open a Ghostnote project")
        .add_filter("Ghostnote project", &["gnote", "toml"])
        .pick_file()
    else {
        return Ok(None);
    };
    open_dir(&state, gp::project_dir_for(&file).map_err(err)?).map(Some)
}

/// Opens whatever path the system handed over: a project folder, a `.gnote` file or `ghostnote.toml`.
#[tauri::command]
pub fn project_open_path(state: State<AppState>, path: String) -> Result<OpenedProjectDto, String> {
    require_git()?;
    open_dir(&state, gp::project_dir_for(Path::new(&path)).map_err(err)?)
}

/// The project the system asked Ghostnote to open (a double-clicked `.gnote` file), handed out once.
#[tauri::command]
pub fn project_pending_open(state: State<AppState>) -> Option<String> {
    let mut pending = state.pending_open.lock().ok()?;
    pending.take().map(|p| p.to_string_lossy().into_owned())
}

/// The first command-line argument that names a project: a `.gnote` file, a `ghostnote.toml`, or a
/// project folder. `args[0]` is the program itself and is skipped.
pub fn project_path_from_args(args: &[String]) -> Option<PathBuf> {
    args.iter().skip(1).filter(|a| !a.starts_with('-')).map(PathBuf::from).find(|p| gp::project_dir_for(p).is_ok())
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

/// Ctrl+S: writes the project into its folder. Returns `None` when it has no folder yet, in which
/// case the interface asks for one with "Save as project folder".
#[tauri::command]
pub fn project_save(state: State<AppState>) -> Result<Option<String>, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    let Some(dir) = daw.project_dir.clone() else { return Ok(None) };
    gp::save(&mut daw.project, &dir).map_err(err)?;
    Ok(Some(dir.to_string_lossy().into_owned()))
}

/// For a project folder that is not a Git repository yet.
#[tauri::command]
pub fn project_init_git(state: State<AppState>) -> Result<GitStateDto, String> {
    require_git()?;
    let mut daw = state.daw.lock().map_err(err)?;
    let dir = daw.project_dir.clone().ok_or("This project is not saved in a folder yet.")?;
    gp::save(&mut daw.project, &dir).map_err(err)?;
    start_repository(&dir, "init: put the project under Git")?;
    state_dto(Some(&dir))
}

/* ================================================================== source control */

/// The Source Control window's state. With `sync`, the open project is written to its folder first,
/// so the list of changes matches what is on screen.
#[tauri::command]
pub fn git_state(state: State<AppState>, sync: bool) -> Result<GitStateDto, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    let Some(dir) = daw.project_dir.clone() else { return Ok(GitStateDto::default()) };
    if sync {
        gp::save(&mut daw.project, &dir).map_err(err)?;
    }
    state_dto(Some(&dir))
}

/// Runs `op` on the project's repository after saving the open project, then returns the new state.
/// With `reload`, files on disk may have changed, so the project is read back and swapped in.
fn with_repo(state: &AppState, reload: bool, op: impl FnOnce(&Repo) -> Result<(), String>) -> Result<GitActionResult, String> {
    require_git()?;
    let mut daw = state.daw.lock().map_err(err)?;
    let dir = daw.project_dir.clone().ok_or("This project is not saved in a folder yet.")?;
    gp::save(&mut daw.project, &dir).map_err(err)?;
    let repo = Repo::open(&dir).map_err(err)?;
    op(&repo)?;

    let project = if reload {
        let (project, _report) = gp::load(&dir).map_err(err)?;
        install_project(state, &mut daw, project.clone(), Some(dir.clone()));
        Some(project)
    } else {
        None
    };
    Ok(GitActionResult { state: state_dto(Some(&dir))?, project })
}

#[tauri::command]
pub fn git_stage(state: State<AppState>, path: Option<String>) -> Result<GitActionResult, String> {
    with_repo(&state, false, |r| match &path {
        Some(p) => r.stage(p),
        None => r.stage_all(),
    }.map_err(err))
}

#[tauri::command]
pub fn git_unstage(state: State<AppState>, path: Option<String>) -> Result<GitActionResult, String> {
    with_repo(&state, false, |r| match &path {
        Some(p) => r.unstage(p),
        None => r.unstage_all(),
    }.map_err(err))
}

#[tauri::command]
pub fn git_discard(state: State<AppState>, path: Option<String>) -> Result<GitActionResult, String> {
    with_repo(&state, true, |r| match &path {
        Some(p) => r.discard(p),
        None => r.discard_all(),
    }.map_err(err))
}

#[tauri::command]
pub fn git_commit(state: State<AppState>, message: String) -> Result<GitActionResult, String> {
    with_repo(&state, false, |r| r.commit(&message).map(drop).map_err(err))
}

#[tauri::command]
pub fn git_switch_branch(state: State<AppState>, name: String) -> Result<GitActionResult, String> {
    with_repo(&state, true, |r| r.switch_branch(&name).map_err(err))
}

#[tauri::command]
pub fn git_create_branch(state: State<AppState>, name: String) -> Result<GitActionResult, String> {
    with_repo(&state, false, |r| r.create_branch(&name).map(drop).map_err(err))
}

#[tauri::command]
pub fn git_restore_version(state: State<AppState>, hash: String) -> Result<GitActionResult, String> {
    with_repo(&state, true, |r| r.restore_version(&hash).map_err(err))
}

/* ================================================================== plugins named in the project */

use std::sync::atomic::{AtomicBool, Ordering};

use ghostnote_project::{install as gp_install, registry as gp_registry, resolve as gp_resolve};
use tauri::{AppHandle, Emitter, Manager};

/// Only one install runs at a time, so two clicks cannot unpack into the same folder.
static INSTALLING: AtomicBool = AtomicBool::new(false);

/// True when this machine can already load the plugin: it is built in, a DSPF plugin, or a scanned VST.
fn plugin_available(daw: &DawState, id: &str) -> bool {
    daw.registry.list().iter().any(|p| p.metadata.id == id) || daw.vst_files.iter().any(|f| super::vst_id(f) == id)
}

/// The plugins the open project asks for that this machine lacks, and how to get each.
/// Plugins that are already installed are included with `status: installed`.
#[tauri::command]
pub fn project_plugin_needs(state: State<AppState>) -> Result<Vec<gp_resolve::PluginNeed>, String> {
    let daw = state.daw.lock().map_err(err)?;
    let Some(dir) = daw.project_dir.clone() else { return Ok(Vec::new()) };
    gp_resolve::plan(&dir, &|id| plugin_available(&daw, id), &gp_registry::current_platform()).map_err(err)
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
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("Plugins are already being downloaded.".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || install_plugins_blocking(&app, &ids)).await;
    INSTALLING.store(false, Ordering::SeqCst);
    result.map_err(err)?
}

fn install_plugins_blocking(app: &AppHandle, ids: &[String]) -> Result<Vec<PluginInstallResultDto>, String> {
    let (dir, plugins_dir) = {
        let state = app.state::<AppState>();
        let daw = state.daw.lock().map_err(err)?;
        (daw.project_dir.clone().ok_or("This project is not saved in a folder yet.")?, daw.plugins_dir.clone())
    };
    let platform = gp_registry::current_platform();
    let mut results = Vec::new();
    for id in ids {
        let outcome = match gp_resolve::download_for(&dir, id, &platform) {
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
    daw.sync_all_channels_to_engine();
    Ok(())
}

#[cfg(test)]
mod open_tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("ghostnote.toml"), "[project]\nname = \"x\"\n").unwrap();
        std::fs::write(t.path().join("Song.gnote"), "format = 1\n").unwrap();
        t
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_double_clicked_gnote_file_is_found_among_the_arguments() {
        let t = project();
        let file = t.path().join("Song.gnote").to_string_lossy().into_owned();
        assert_eq!(project_path_from_args(&args(&["ghostnote.exe", &file])), Some(t.path().join("Song.gnote")));
        // The program name is skipped, flags are ignored, and a folder works too.
        let dir = t.path().to_string_lossy().into_owned();
        assert_eq!(project_path_from_args(&args(&["ghostnote", "--verbose", &dir])), Some(t.path().to_path_buf()));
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
