//! Exporting the song in the background. What it needs is noted in one go, so later edits don't get
//! into the file; the plugins are then loaded one at a time, and work goes on in the window.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, mpsc};

use dspf_host::PluginInstance;
use engine::{ExportFormat, Project, RenderChannel, RenderFxSlot, SongSchedule};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use vst_host::{PluginState, VstFormat};

use crate::{AppState, DawState, Resting};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The export that runs, if one does. Read without the project's lock, e.g. when the window closes.
#[derive(Default)]
pub struct Exports {
    running: AtomicBool,
    /// The user wants to quit although an export runs.
    quit: AtomicBool,
    /// What the last export wrote, for "Show in folder".
    last: Mutex<Option<PathBuf>>,
}

/* ================================================================= plugins for a render */

/// A plugin for an offline render, noted down so that it can be made later.
pub enum PlannedPlugin {
    Ready(Box<dyn PluginInstance>),
    Vst(Box<PlannedVst>),
}

pub struct PlannedVst {
    pub format: VstFormat,
    pub path: PathBuf,
    pub sample_rate: f32,
    /// All settings of the live one, when there is one.
    pub state: Option<PluginState>,
    pub params: Vec<(u32, f32)>,
    /// What it was set to when it was put aside.
    pub resting: Option<Resting>,
}

impl PlannedPlugin {
    /// Loads it. VSTs have to be made on the main thread.
    pub fn make(self) -> Result<Box<dyn PluginInstance>, String> {
        let vst = match self {
            Self::Ready(plugin) => return Ok(plugin),
            Self::Vst(vst) => *vst,
        };
        let (mut plugin, _info, editor) = crate::plugin_check::load(vst.format, &vst.path, vst.sample_rate)?;
        if !vst.state.is_some_and(|state| editor.set_state(&state)) {
            Resting::wake(vst.resting.as_ref(), &vst.params, &editor, &mut *plugin);
        }
        Ok(plugin)
    }
}

pub struct PlannedChannel {
    pub channel_id: u32,
    pub name: String,
    pub plugin: PlannedPlugin,
}

pub struct PlannedFx {
    pub slot: usize,
    pub mix: f32,
    pub name: String,
    pub plugin: PlannedPlugin,
}

/// The plugins an offline render needs.
pub struct GraphPlan {
    pub channels: Vec<PlannedChannel>,
    pub insert_fx: Vec<Vec<PlannedFx>>,
    pub master_fx: Vec<PlannedFx>,
}

/// Which mixer effect chains a render has.
pub enum FxScope {
    /// Every insert chain and the master chain.
    All,
    /// Only these inserts (1-based); no master effects.
    Inserts(Vec<usize>),
}

struct RenderGraph {
    channels: Vec<RenderChannel>,
    insert_fx: Vec<Vec<RenderFxSlot>>,
    master_fx: Vec<RenderFxSlot>,
}

impl GraphPlan {
    /// Makes the plugins with `make`. One that fails to load is left out (logged).
    fn build(self, make: &mut dyn FnMut(PlannedPlugin) -> Result<Box<dyn PluginInstance>, String>) -> RenderGraph {
        let mut channels = Vec::with_capacity(self.channels.len());
        for ch in self.channels {
            match make(ch.plugin) {
                Ok(plugin) => channels.push(RenderChannel { channel_id: ch.channel_id, plugin }),
                Err(e) => log::warn!("Export: skipping {}: {e}", ch.name),
            }
        }
        let mut chain = |planned: Vec<PlannedFx>| -> Vec<RenderFxSlot> {
            let made = planned.into_iter().filter_map(|fx| match make(fx.plugin) {
                Ok(plugin) => Some(RenderFxSlot::new(fx.slot, plugin, fx.mix)),
                Err(e) => {
                    log::warn!("Export: skipping effect {}: {e}", fx.name);
                    None
                }
            });
            made.collect()
        };
        let insert_fx = self.insert_fx.into_iter().map(&mut chain).collect();
        let master_fx = chain(self.master_fx);
        RenderGraph { channels, insert_fx, master_fx }
    }
}

/// Makes a plugin from another thread. The window stays usable between two of them.
fn make_on_main(app: &AppHandle, planned: PlannedPlugin) -> Result<Box<dyn PluginInstance>, String> {
    if let PlannedPlugin::Ready(plugin) = planned {
        return Ok(plugin);
    }
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(planned.make());
    })
    .map_err(err)?;
    rx.recv().map_err(err)?
}

/// Plugins are torn down on the main thread, like the live ones, and one at a time.
fn drop_on_main(app: &AppHandle, graph: RenderGraph) {
    let fx = graph.insert_fx.into_iter().flatten().chain(graph.master_fx).map(|fx| fx.plugin);
    for plugin in graph.channels.into_iter().map(|c| c.plugin).chain(fx) {
        let _ = app.run_on_main_thread(move || drop(plugin));
    }
}

/* ================================================================= files */

/// Writes to a file next to `path` and puts it in place when it is whole, so a file that was there
/// before survives an export that is cancelled or fails.
struct Unfinished {
    path: PathBuf,
    part: PathBuf,
}

impl Unfinished {
    fn new(path: PathBuf) -> Self {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".part");
        Self { part: path.with_file_name(name), path }
    }

    fn finish(self) -> Result<(), String> {
        std::fs::rename(&self.part, &self.path)
            .map_err(|e| format!("Cannot write {}: {e}. Is it open in another program?", self.path.display()))
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
    }
}

fn file_stem(project: &Project) -> String {
    let clean: String = project.name.chars().map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    clean.trim().to_string()
}

/* ================================================================= exporting */

#[derive(Debug, Deserialize)]
pub struct ExportOptionsDto {
    /// "wav" or "mp3".
    format: String,
    /// WAV bit depth: 16, 24, or 32 (float).
    bits: Option<u16>,
    /// MP3 bitrate.
    kbps: Option<u16>,
    sample_rate: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct StemOptionsDto {
    /// WAV bit depth: 16, 24, or 32 (float).
    bits: Option<u16>,
    sample_rate: Option<u32>,
}

#[derive(Clone, Serialize)]
struct ExportDoneDto {
    path: String,
    seconds: f32,
    /// Number of files written (stems); absent for a single song.
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<usize>,
    /// Gated programme loudness of the rendered song, in LUFS.
    #[serde(skip_serializing_if = "Option::is_none")]
    lufs: Option<f32>,
    /// Highest sample of the rendered song, in dBFS.
    #[serde(skip_serializing_if = "Option::is_none")]
    peak_db: Option<f32>,
}

/// Something to render, and the file it goes to.
struct Job {
    project: Project,
    plan: GraphPlan,
    path: PathBuf,
}

/// Renders a job and gives its plugins back, whatever happens in between.
fn render(
    app: &AppHandle,
    project: &Project,
    plan: GraphPlan,
    sample_rate: f32,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<engine::RenderedAudio, String> {
    let mut graph = plan.build(&mut |planned| {
        if cancel.load(Ordering::Relaxed) { Err("cancelled".into()) } else { make_on_main(app, planned) }
    });
    // A plugin that panics must not leave an export running forever.
    let audio = catch_unwind(AssertUnwindSafe(|| {
        engine::render_song_with_fx(project, &mut graph.channels, &mut graph.insert_fx, &mut graph.master_fx, sample_rate, |p| {
            progress(p);
            !cancel.load(Ordering::Relaxed)
        })
    }));
    drop_on_main(app, graph);
    audio.unwrap_or_else(|_| Err("The export stopped because of an internal error".into()))
}

impl DawState {
    /// Whether an export can start now.
    fn check_export(&self) -> Result<(), String> {
        if self.exporting {
            return Err("Wait until the running export or freeze is done".into());
        }
        if self.safe_mode && !self.vsts_in_project().is_empty() {
            return Err("In safe mode the VST plugins would be missing. Turn it off first, in Help > Diagnostics".into());
        }
        if SongSchedule::build(&self.project).length_steps <= 0.0 {
            return Err("The arrangement is empty: place some patterns on the playlist first".into());
        }
        Ok(())
    }

    fn export_rate(&self, wanted: Option<u32>) -> f32 {
        wanted.filter(|sr| (22_050..=192_000).contains(sr)).unwrap_or(self.engine.sample_rate() as u32) as f32
    }
}

/// Runs `work` on a thread of its own and tells the window how it went: `export-progress` (0..1)
/// events, then `export-done`, `export-cancelled` or `export-failed`.
fn in_background(
    app: AppHandle,
    mut daw: MutexGuard<DawState>,
    work: impl FnOnce(&AppHandle, &AtomicBool, &mut dyn FnMut(f32)) -> Result<ExportDoneDto, String> + Send + 'static,
) -> Result<(), String> {
    let cancel = daw.export_cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    daw.exporting = true;
    app.state::<Exports>().running.store(true, Ordering::Relaxed);
    drop(daw);

    let handle = app.clone();
    let started = std::thread::Builder::new().name("ghostnote-export".into()).spawn(move || {
        let mut last = 0.0f32;
        let result = work(&app, &cancel, &mut |p| {
            if p - last >= 0.01 {
                last = p;
                let _ = app.emit("export-progress", p);
            }
        });
        ended(&app);
        let _ = match result {
            Ok(done) => {
                if let Ok(mut last) = app.state::<Exports>().last.lock() {
                    *last = Some(PathBuf::from(&done.path));
                }
                app.emit("export-done", done)
            }
            Err(_) if cancel.load(Ordering::Relaxed) => app.emit("export-cancelled", ()),
            Err(e) => app.emit("export-failed", e),
        };
    });
    started.map(|_| ()).map_err(|e| {
        ended(&handle);
        err(e)
    })
}

fn ended(app: &AppHandle) {
    if let Ok(mut daw) = app.state::<AppState>().daw.lock() {
        daw.exporting = false;
    }
    app.state::<Exports>().running.store(false, Ordering::Relaxed);
}

/// Asks where to save, then renders the arrangement in the background. Returns the chosen path,
/// or `None` if the user picked none.
#[tauri::command]
pub fn export_song(app: AppHandle, state: State<AppState>, options: ExportOptionsDto) -> Result<Option<String>, String> {
    let (format, ext, label) = match options.format.as_str() {
        "mp3" => (ExportFormat::Mp3 { kbps: options.kbps.unwrap_or(320) }, "mp3", "MP3 audio"),
        _ => (ExportFormat::Wav { bits: options.bits.unwrap_or(24) }, "wav", "WAV audio"),
    };
    let file_name = {
        let daw = state.daw.lock().map_err(err)?;
        daw.check_export()?;
        format!("{}.{ext}", file_stem(&daw.project))
    };
    // The lock is released while the dialog is open.
    let Some(path) = rfd::FileDialog::new().set_title("Export song").add_filter(label, &[ext]).set_file_name(&file_name).save_file() else {
        return Ok(None);
    };

    let mut daw = state.daw.lock().map_err(err)?;
    daw.check_export()?;
    let sample_rate = daw.export_rate(options.sample_rate);
    let project = daw.project.clone();
    let plan = daw.plan_render(&project, sample_rate, None, &FxScope::All);
    let shown = path.display().to_string();
    let job = Job { project, plan, path };
    in_background(app, daw, move |app, cancel, progress| {
        let file = Unfinished::new(job.path);
        let audio = render(app, &job.project, job.plan, sample_rate, cancel, progress)?;
        engine::write_audio(&file.part, &audio, format)?;
        let loud = engine::measure_loudness(&audio.left, &audio.right, audio.sample_rate);
        let path = file.path.display().to_string();
        file.finish()?;
        Ok(ExportDoneDto {
            path,
            seconds: audio.left.len() as f32 / audio.sample_rate as f32,
            files: None,
            lufs: loud.integrated,
            peak_db: loud.sample_peak_db.is_finite().then_some(loud.sample_peak_db),
        })
    })?;
    Ok(Some(shown))
}

/// Asks for a folder, then renders one WAV per mixer track into `<project> - stems` inside it, in
/// the background. Returns the folder the stems go to, or `None` if the user picked none.
#[tauri::command]
pub fn export_stems(app: AppHandle, state: State<AppState>, options: StemOptionsDto) -> Result<Option<String>, String> {
    let groups_of = |daw: &DawState| {
        daw.check_export()?;
        let groups = engine::stem_groups(&daw.project);
        if groups.is_empty() { Err("No instrument plays in the arrangement, so there is nothing to export".to_string()) } else { Ok(groups) }
    };
    groups_of(&*state.daw.lock().map_err(err)?)?;
    let Some(parent) = rfd::FileDialog::new().set_title("Export stems to…").pick_folder() else {
        return Ok(None);
    };

    let mut daw = state.daw.lock().map_err(err)?;
    let groups = groups_of(&daw)?;
    let dir = parent.join(format!("{} - stems", file_stem(&daw.project)));
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let sample_rate = daw.export_rate(options.sample_rate);
    let bits = options.bits.unwrap_or(24);
    let project = daw.project.clone();
    let length = engine::stem_length_samples(&project, sample_rate as u32);

    // Every stem gets its own project (only its instruments heard) and its own plugin instances.
    let mut jobs = Vec::with_capacity(groups.len());
    for (i, group) in groups.iter().enumerate() {
        let stem = engine::stem_project(&project, group);
        let needs = engine::stem_needs(&project, group);
        let plan = daw.plan_render(&stem, sample_rate, Some(&needs.channel_ids), &FxScope::Inserts(needs.inserts));
        let path = dir.join(format!("{}.wav", engine::stem_file_stem(i, group)));
        jobs.push(Job { project: stem, plan, path });
    }

    let shown = dir.display().to_string();
    in_background(app, daw, move |app, cancel, progress| {
        let result = render_stems(app, jobs, sample_rate, length, bits, cancel, progress);
        if result.is_err() {
            // Goes only when it is empty.
            let _ = std::fs::remove_dir(&dir);
        }
        let (files, seconds) = result?;
        Ok(ExportDoneDto { path: dir.display().to_string(), seconds, files: Some(files), lufs: None, peak_db: None })
    })?;
    Ok(Some(shown))
}

/// The number of files and their length in seconds. The files appear when all of them are ready.
fn render_stems(
    app: &AppHandle,
    jobs: Vec<Job>,
    sample_rate: f32,
    length: usize,
    bits: u16,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(usize, f32), String> {
    let total = jobs.len();
    let mut files = Vec::with_capacity(total);
    let mut seconds = 0.0;
    for (i, job) in jobs.into_iter().enumerate() {
        let file = Unfinished::new(job.path);
        let mut audio = render(app, &job.project, job.plan, sample_rate, cancel, |p| progress((i as f32 + p) / total as f32))?;
        engine::conform_length(&mut audio, length);
        seconds = audio.left.len() as f32 / audio.sample_rate as f32;
        engine::write_audio(&file.part, &audio, ExportFormat::Wav { bits })?;
        files.push(file);
    }
    for file in files {
        file.finish()?;
    }
    Ok((total, seconds))
}

/// Stops the running export or freeze.
#[tauri::command]
pub fn cancel_export(state: State<AppState>) -> Result<(), String> {
    state.daw.lock().map_err(err)?.export_cancel.store(true, Ordering::Relaxed);
    Ok(())
}

/// Opens the folder of the last export with the file selected. It takes no path, so a page can't
/// open anything else with it.
#[tauri::command]
pub fn show_export(exports: State<Exports>) -> Result<(), String> {
    let path = exports.last.lock().map_err(err)?.clone().ok_or("Nothing was exported yet")?;
    if !path.exists() {
        return Err(format!("{} is not there any more", path.display()));
    }
    reveal(&path).map_err(err)
}

#[cfg(target_os = "windows")]
fn reveal(path: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    // Explorer reads its command line in its own way: the quotes go around the path only.
    std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn().map(|_| ())
}

#[cfg(target_os = "macos")]
fn reveal(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("open").arg("-R").arg(path).spawn().map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn reveal(path: &Path) -> std::io::Result<()> {
    let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    std::process::Command::new("xdg-open").arg(folder).spawn().map(|_| ())
}

/// Shows a folder's contents in the system's file manager.
pub fn open_folder(dir: &Path) -> Result<(), String> {
    let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(program).arg(dir).spawn().map(|_| ()).map_err(err)
}

/* ================================================================= quitting */

/// The window is about to close. True when it has to stay, because an export runs: the page asks
/// the user then (`export-keeps-open`).
pub fn keeps_open(app: &AppHandle) -> bool {
    let exports = app.state::<Exports>();
    let stays = exports.running.load(Ordering::Relaxed) && !exports.quit.load(Ordering::Relaxed);
    if stays {
        let _ = app.emit("export-keeps-open", ());
    }
    stays
}

/// Stops the export and closes the window. Waits a moment for it, so that no half files stay behind.
#[tauri::command]
pub fn quit_anyway(app: AppHandle, window: tauri::WebviewWindow, state: State<AppState>, exports: State<Exports>) -> Result<(), String> {
    exports.quit.store(true, Ordering::Relaxed);
    cancel_export(state)?;
    std::thread::spawn(move || {
        for _ in 0..60 {
            if !app.state::<Exports>().running.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = window.close();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ghostnote-export-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_that_was_there_survives_an_export_that_stops() {
        let dir = folder("survives");
        let song = dir.join("Song.wav");
        std::fs::write(&song, "old").unwrap();

        let stopped = Unfinished::new(song.clone());
        std::fs::write(&stopped.part, "half").unwrap();
        drop(stopped);
        assert_eq!(std::fs::read_to_string(&song).unwrap(), "old");

        let whole = Unfinished::new(song.clone());
        std::fs::write(&whole.part, "new").unwrap();
        whole.finish().unwrap();
        assert_eq!(std::fs::read_to_string(&song).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing is left over");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_plan_is_not_changed_by_later_edits() {
        let mut daw = DawState::new();
        let project = daw.project.clone();
        let ids: Vec<u32> = project.channels.iter().map(|c| c.id).collect();
        assert!(!ids.is_empty());
        let plan = daw.plan_render(&project, 48_000.0, None, &FxScope::All);
        daw.project.channels.clear();
        let graph = plan.build(&mut PlannedPlugin::make);
        assert_eq!(graph.channels.iter().map(|c| c.channel_id).collect::<Vec<_>>(), ids);
        assert_eq!(graph.insert_fx.len(), project.mixer.len());
    }
}
