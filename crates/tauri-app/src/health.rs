//! How the plugins of the open project are doing: which ones didn't load and why, which ones were
//! switched off or hang, how much time each takes. Also safe mode, and the report for a bug.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dspf_host::PluginInstance;
use engine::{EngineCommand, Fault, Guarded, PluginHealth, Project};
use ghostnote_project::{SavedState, StateOwner};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use vst_host::{PluginState, VstFormat};

use crate::{AppState, DawState, Resting, diagnostics, plugin_check};

/// Seconds without a finished block after which a plugin counts as hanging.
const HANGS_AFTER: u32 = 4;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// `channel:3`, or `effect:2:1` for mixer track 2 (0 is the master), slot 1.
fn key(owner: StateOwner) -> String {
    match owner {
        StateOwner::Channel(id) => format!("channel:{id}"),
        StateOwner::Effect(bus, slot) => format!("effect:{bus}:{slot}"),
    }
}

fn owner(key: &str) -> Option<StateOwner> {
    let parts: Vec<&str> = key.split(':').collect();
    match parts[..] {
        ["channel", id] => Some(StateOwner::Channel(id.parse().ok()?)),
        ["effect", bus, slot] => Some(StateOwner::Effect(bus.parse().ok()?, slot.parse().ok()?)),
        _ => None,
    }
}

/// Something about a plugin the user should know.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    id: String,
    /// Where it is: the channel, or the effect and its mixer track.
    place: String,
    plugin: String,
    reason: String,
    /// It is loaded, so loading it again may help.
    restart: bool,
}

struct Watched {
    place: String,
    plugin: String,
    health: Arc<PluginHealth>,
}

/// Shared between the project, which loads plugins, and the thread that watches them. It has a lock
/// of its own, because a plugin that hangs can keep the project's.
#[derive(Default)]
pub struct Health {
    watched: HashMap<StateOwner, Watched>,
    failed: HashMap<StateOwner, Problem>,
    hanging: Vec<StateOwner>,
}

pub type SharedHealth = Arc<Mutex<Health>>;

impl Health {
    fn problems(&self) -> Vec<Problem> {
        let stopped = self.watched.iter().filter_map(|(owner, w)| {
            let reason = match w.health.stopped() {
                Some(Fault::BadSound) => "Switched off, because it put out broken sound",
                Some(Fault::Panicked) => "Switched off, because it failed while playing",
                None if self.hanging.contains(owner) => "Doesn't respond. Save under a new name and restart Ghostnote",
                None => return None,
            };
            Some(Problem { id: key(*owner), place: w.place.clone(), plugin: w.plugin.clone(), reason: reason.into(), restart: !self.hanging.contains(owner) })
        });
        let mut all: Vec<Problem> = self.failed.values().cloned().chain(stopped).collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }
}

fn lock(health: &SharedHealth) -> std::sync::MutexGuard<'_, Health> {
    health.lock().unwrap_or_else(|e| e.into_inner())
}

/// Looks after the plugins once a second and tells the window when something changed.
pub fn watch(app: AppHandle, health: SharedHealth) {
    let run = move || {
        let mut told: Vec<Problem> = Vec::new();
        let mut still: HashMap<StateOwner, (u32, u32)> = HashMap::new();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if app.state::<AppState>().shutdown.load(Ordering::Relaxed) {
                break;
            }
            let problems = {
                let mut h = lock(&health);
                still.retain(|owner, _| h.watched.contains_key(owner));
                for (owner, w) in &h.watched {
                    let (blocks, busy) = w.health.progress();
                    let seen = still.entry(*owner).or_insert((blocks, 0));
                    *seen = if busy && seen.0 == blocks { (blocks, seen.1 + 1) } else { (blocks, 0) };
                }
                h.hanging = still.iter().filter(|(_, s)| s.1 >= HANGS_AFTER).map(|(owner, _)| *owner).collect();
                h.problems()
            };
            if problems != told {
                for p in problems.iter().filter(|p| !told.contains(p)) {
                    log::warn!("{} ({}): {}", p.place, p.plugin, p.reason);
                }
                let _ = app.emit("plugin-problems", &problems);
                told = problems;
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("plugin-watch".into()).spawn(run) {
        log::warn!("Plugins are not watched: {e}");
    }
}

/* ================================================================= loading and settings */

/// The channel's or effect's plugin id, name and parameters.
fn plugin_of(project: &Project, owner: StateOwner) -> Option<(&str, &str, &[(u32, f32)])> {
    match owner {
        StateOwner::Channel(id) => {
            let ch = project.channels.iter().find(|c| c.id == id)?;
            Some((&ch.plugin_id, &ch.name, &ch.param_values))
        }
        StateOwner::Effect(bus, slot) => {
            let chain = if bus == 0 { &project.master_effects } else { &project.mixer.get(bus - 1)?.effects };
            let fx = chain.get(slot)?.as_ref()?;
            Some((&fx.plugin_id, &fx.name, &fx.param_values))
        }
    }
}

fn owners(project: &Project) -> Vec<StateOwner> {
    let chains = std::iter::once(&project.master_effects).chain(project.mixer.iter().map(|m| &m.effects));
    let effects = chains.enumerate().flat_map(|(bus, chain)| {
        chain.iter().enumerate().filter(|(_, fx)| fx.is_some()).map(move |(slot, _)| StateOwner::Effect(bus, slot))
    });
    project.channels.iter().map(|c| StateOwner::Channel(c.id)).chain(effects).collect()
}

impl DawState {
    /// Has a plugin watched from now on. It goes to the audio thread in the wrapping returned here.
    pub(crate) fn guard(&mut self, owner: StateOwner, place: String, plugin: &str, inner: Box<dyn PluginInstance>) -> Box<dyn PluginInstance> {
        let (guarded, health) = Guarded::new(inner);
        let mut h = lock(&self.health);
        h.failed.remove(&owner);
        h.watched.insert(owner, Watched { place, plugin: plugin.into(), health });
        guarded
    }

    /// Notes that a plugin couldn't be loaded.
    pub(crate) fn failed(&mut self, owner: StateOwner, place: String, plugin: &str, reason: &str) {
        let mut h = lock(&self.health);
        h.watched.remove(&owner);
        h.failed.insert(owner, Problem { id: key(owner), place, plugin: plugin.into(), reason: reason.into(), restart: true });
    }

    /// A plugin was taken out, or is about to be loaded again.
    pub(crate) fn unwatch(&mut self, owner: StateOwner) {
        let mut h = lock(&self.health);
        h.watched.remove(&owner);
        h.failed.remove(&owner);
    }

    pub(crate) fn unwatch_all(&mut self) {
        *lock(&self.health) = Health::default();
    }

    /// Two effects of a mixer track change places.
    pub(crate) fn swap_watched(&mut self, bus: usize, from: usize, to: usize) {
        fn swap<T>(map: &mut HashMap<StateOwner, T>, a: StateOwner, b: StateOwner) {
            let (x, y) = (map.remove(&a), map.remove(&b));
            map.extend(x.map(|x| (b, x)).into_iter().chain(y.map(|y| (a, y))));
        }
        let (a, b) = (StateOwner::Effect(bus, from), StateOwner::Effect(bus, to));
        let mut h = lock(&self.health);
        swap(&mut h.watched, a, b);
        swap(&mut h.failed, a, b);
        for (owner, p) in &mut h.failed {
            p.id = key(*owner);
        }
        drop(h);
        swap(&mut self.resting_fx, a, b);
        for s in &mut self.saved_states {
            if s.owner == a {
                s.owner = b;
            } else if s.owner == b {
                s.owner = a;
            }
        }
        self.recovery.swap_windows(a, b);
    }

    /// Everything a loaded VST is set to.
    pub(crate) fn live_state(&self, owner: StateOwner) -> Option<PluginState> {
        match owner {
            StateOwner::Channel(id) => self.editors.get(&id)?.get_state(),
            StateOwner::Effect(bus, slot) => self.fx_editors.get(&(bus, slot))?.get_state(),
        }
    }

    /// What VSTs are set to beyond their parameters, to be saved with the project. For ones that
    /// aren't loaded (missing, frozen, blocked) that is what they were set to when they last were.
    pub(crate) fn plugin_states(&mut self) -> Vec<SavedState> {
        let one = |owner: StateOwner| {
            let (plugin, _, params) = plugin_of(&self.project, owner)?;
            if !plugin.starts_with("ext.") {
                return None;
            }
            // Nothing was changed: automation that plays right now, or a plugin that describes
            // itself differently every time, is no edit.
            let same = |s: &&SavedState| s.owner == owner && s.plugin == plugin && s.params == params;
            if let Some(kept) = self.saved_states.iter().find(same).filter(|_| !self.recovery.touched(owner)) {
                return Some(kept.clone());
            }
            let r = self.resting_now(owner)?;
            Some(SavedState { owner, plugin: r.plugin_id, kind: r.state.kind().into(), params: r.params, data: r.state.to_bytes() })
        };
        let states: Vec<SavedState> = owners(&self.project).into_iter().filter_map(one).collect();
        self.saved_states.clone_from(&states);
        states
    }

    /// What a VST is set to now, or was when it was last loaded.
    pub(crate) fn resting_now(&self, owner: StateOwner) -> Option<Resting> {
        let (plugin, _, params) = plugin_of(&self.project, owner)?;
        if let Some(state) = self.live_state(owner) {
            return Some(Resting { plugin_id: plugin.into(), state, params: params.to_vec() });
        }
        let resting = match owner {
            StateOwner::Channel(id) => self.resting.get(&id),
            StateOwner::Effect(..) => self.resting_fx.get(&owner),
        };
        resting.filter(|r| r.plugin_id == plugin).cloned()
    }

    /// Another plugin is there now; what was saved says nothing about it.
    pub(crate) fn forget_saved(&mut self, owner: StateOwner) {
        self.saved_states.retain(|s| s.owner != owner);
    }

    /// Puts saved settings where the plugins look for them when they are loaded.
    pub(crate) fn rest(&mut self, states: Vec<SavedState>) {
        for s in states {
            let Some(state) = PluginState::from_bytes(&s.kind, &s.data) else { continue };
            let resting = Resting { plugin_id: s.plugin, state, params: s.params };
            match s.owner {
                StateOwner::Channel(id) => drop(self.resting.insert(id, resting)),
                StateOwner::Effect(..) => drop(self.resting_fx.insert(s.owner, resting)),
            }
        }
    }

    /// Notes what an effect is set to, for when it comes back.
    pub(crate) fn rest_fx(&mut self, bus: usize, slot: usize) {
        let owner = StateOwner::Effect(bus, slot);
        if let Some(resting) = self.resting_now(owner) {
            self.resting_fx.insert(owner, resting);
        }
    }

    /// The same for a channel's instrument.
    pub(crate) fn rest_channel(&mut self, id: u32) {
        if let Some(resting) = self.resting_now(StateOwner::Channel(id)) {
            self.resting.insert(id, resting);
        }
    }

    /// Loads all plugins of the project again, set as they are.
    pub(crate) fn reload_plugins(&mut self) {
        let states = self.plugin_states();
        self.sync_all_with(states);
    }

    /// Loads one plugin again, set as it is.
    pub(crate) fn restart(&mut self, owner: StateOwner) -> Result<(), String> {
        let gone = "That plugin is gone";
        match owner {
            StateOwner::Channel(id) => {
                let ch = self.project.channels.iter().find(|c| c.id == id).cloned().ok_or(gone)?;
                self.rest_channel(id);
                self.release_editor(id);
                self.engine.send(EngineCommand::RemoveChannel(id));
                let Some(init) = self.instantiate_for_channel(&ch) else {
                    let failed = lock(&self.health).failed.get(&owner).map(|p| p.reason.clone());
                    return Err(failed.unwrap_or_else(|| "It could not be loaded".into()));
                };
                self.engine.send(EngineCommand::AddChannel(init));
                self.sync_active_pattern();
            }
            StateOwner::Effect(bus, slot) => {
                let chain = if bus == 0 { Some(&self.project.master_effects) } else { self.project.mixer.get(bus - 1).map(|m| &m.effects) };
                let fx = chain.and_then(|c| c.get(slot)).cloned().flatten().ok_or(gone)?;
                self.rest_fx(bus, slot);
                self.release_fx_editor(bus, slot);
                let plugin = self.load_fx(bus, slot, &fx)?;
                self.engine.send(EngineCommand::SetFxSlot { bus, slot, plugin: Some(plugin), enabled: fx.enabled, mix: fx.mix });
                self.sync_routing();
            }
        }
        Ok(())
    }

    fn vst_list(&self) -> Vec<(VstFormat, String, PathBuf)> {
        self.vst_files.iter().map(|f| (f.format, f.name.clone(), f.path.clone())).collect()
    }
}

/* ================================================================= how the last run ended */

#[derive(Debug, Clone, Default, Serialize)]
pub struct StartDto {
    /// The last run didn't end properly, and this one started without VSTs.
    unclean: bool,
    /// It is known that it crashed.
    crashed: bool,
    /// The plugin that did it, if that is known. It is blocked now.
    plugin: Option<String>,
}

/// Decides how to start. After a crash VSTs stay off until the user has chosen.
pub fn start(daw: &mut DawState) -> StartDto {
    let last = diagnostics::begin();
    daw.safe_mode = last.is_some() || std::env::args().any(|a| a == "--safe-mode");
    let Some(last) = last else { return StartDto::default() };
    let culprit = last.loading.clone().or_else(|| {
        let module = last.module()?;
        daw.vst_files.iter().map(|f| f.path.clone()).find(|p| module.starts_with(p))
    });
    if let Some(path) = &culprit {
        plugin_check::blame(path);
    }
    let name = |p: &PathBuf| p.file_stem().map(|n| n.to_string_lossy().into_owned());
    StartDto { unclean: true, crashed: last.is_crash(), plugin: culprit.as_ref().and_then(name) }
}

#[tauri::command]
pub fn startup_status(start: State<StartDto>) -> StartDto {
    start.inner().clone()
}

/// Switches VSTs off or on, and loads the project's plugins again.
#[tauri::command]
pub fn set_safe_mode(state: State<AppState>, on: bool) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(err)?;
    if daw.safe_mode != on {
        // The settings come from the plugins as they are now, or from the project's file.
        let states = daw.plugin_states();
        daw.safe_mode = on;
        log::info!("Safe mode: {on}");
        daw.sync_all_with(states);
    }
    Ok(())
}

/* ================================================================= the Diagnostics window */

#[derive(Debug, Clone, Serialize)]
pub struct PluginLoadDto {
    id: String,
    place: String,
    plugin: String,
    /// Share of the time there is, 0 to 1.
    load: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PerformanceDto {
    load: f32,
    /// Blocks that came too late, each a click or a gap.
    late: u32,
    block_frames: u32,
    sample_rate: u32,
    /// The hungriest first.
    plugins: Vec<PluginLoadDto>,
}

#[tauri::command(async)]
pub fn performance(state: State<AppState>) -> PerformanceDto {
    let t = &state.telemetry;
    let mut plugins: Vec<PluginLoadDto> = lock(&state.health)
        .watched
        .iter()
        .map(|(o, w)| PluginLoadDto { id: key(*o), place: w.place.clone(), plugin: w.plugin.clone(), load: w.health.load() })
        .collect();
    plugins.sort_by(|a, b| b.load.total_cmp(&a.load).then_with(|| a.id.cmp(&b.id)));
    PerformanceDto { load: t.load(), late: t.late_blocks(), block_frames: t.block_frames(), sample_rate: t.sample_rate(), plugins }
}

#[tauri::command(async)]
pub fn reset_performance(state: State<AppState>) {
    state.telemetry.reset_late_blocks();
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticsDto {
    safe_mode: bool,
    problems: Vec<Problem>,
    checks: Vec<plugin_check::CheckDto>,
    log: String,
}

#[tauri::command(async)]
pub fn diagnostics_state(state: State<AppState>) -> Result<DiagnosticsDto, String> {
    let (safe_mode, vsts) = {
        let daw = state.daw.lock().map_err(err)?;
        (daw.safe_mode, daw.vst_list())
    };
    Ok(DiagnosticsDto { safe_mode, problems: lock(&state.health).problems(), checks: plugin_check::list(&vsts), log: diagnostics::log_tail(200) })
}

#[tauri::command(async)]
pub fn plugin_problems(state: State<AppState>) -> Vec<Problem> {
    lock(&state.health).problems()
}

#[tauri::command]
pub fn restart_plugin(state: State<AppState>, id: String) -> Result<(), String> {
    let owner = owner(&id).ok_or("There is no such plugin")?;
    state.daw.lock().map_err(err)?.restart(owner)
}

/// Allows a blocked plugin, or blocks it again. Takes effect the next time it is loaded.
#[tauri::command(async)]
pub fn plugin_allow(path: String, allowed: bool) {
    plugin_check::allow(Path::new(&path), allowed);
}

/// Checks every VST on this computer anew, each in a process of its own. Sends `plugin-check`
/// (`[done, of]`) meanwhile.
#[tauri::command(async)]
pub fn plugin_check_all(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let list: Vec<_> = state.daw.lock().map_err(err)?.vst_list().into_iter().map(|(format, _, path)| (format, path)).collect();
    plugin_check::forget();
    plugin_check::check_new(&list, &|done, of| {
        let _ = app.emit("plugin-check", (done, of));
    });
    Ok(())
}

/// Something went wrong in the interface.
#[tauri::command(async)]
pub fn log_problem(message: String) {
    let short: String = message.chars().take(4_000).collect();
    log::error!("Interface: {short}");
}

#[tauri::command]
pub fn open_logs() -> Result<(), String> {
    let dir = diagnostics::folder().ok_or("There is no log folder")?;
    crate::export::open_folder(&dir)
}

/// The text of a report. Paths don't show the user's name, and nothing of the song is in it but the
/// names of its plugins.
fn report(daw: &DawState, state: &AppState) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let t = &state.telemetry;
    let _ = writeln!(out, "Ghostnote {} on {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
    let _ = writeln!(out, "Sound: {} at {} Hz, {} samples a block", t.device_name(), t.sample_rate(), t.block_frames());
    let _ = writeln!(out, "Load: {:.0} %, late blocks: {}", t.load() * 100.0, t.late_blocks());
    let _ = writeln!(out, "Safe mode: {}", daw.safe_mode);
    let p = &daw.project;
    let _ = writeln!(out, "Project: {} channels, {} patterns, {} clips", p.channels.len(), p.patterns.len(), p.arrangement.len());
    let _ = writeln!(out, "\nPlugins in the project");
    let mut used: Vec<&str> = owners(p).into_iter().filter_map(|o| plugin_of(p, o)).map(|(id, ..)| id).collect();
    used.sort_unstable();
    used.dedup();
    for id in used {
        let _ = writeln!(out, "  {id}");
    }
    let _ = writeln!(out, "\nProblems");
    for p in lock(&state.health).problems() {
        let _ = writeln!(out, "  {}: {}", p.plugin, p.reason);
    }
    let _ = writeln!(out, "\nVST plugins on this computer");
    for c in plugin_check::list(&daw.vst_list()) {
        let _ = writeln!(out, "  {}", c.line());
    }
    if let Some(crash) = diagnostics::folder().and_then(|d| std::fs::read_to_string(d.join("last-crash.txt")).ok()) {
        let _ = writeln!(out, "\nLast crash\n{crash}");
    }
    let _ = writeln!(out, "\nLog\n{}", diagnostics::log_tail(1_000));
    diagnostics::without_home(&out)
}

/// Asks where to put a report and writes it. Returns the file, or `None` if the user cancelled.
#[tauri::command]
pub fn save_report(state: State<AppState>) -> Result<Option<String>, String> {
    let name = format!("ghostnote-report-{}.txt", diagnostics::now_secs());
    let Some(path) = rfd::FileDialog::new().set_title("Save the report").add_filter("Text", &["txt"]).set_file_name(name).save_file() else {
        return Ok(None);
    };
    let text = report(&*state.daw.lock().map_err(err)?, &state);
    std::fs::write(&path, text).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_have_a_name_that_leads_back() {
        for o in [StateOwner::Channel(12), StateOwner::Effect(0, 7), StateOwner::Effect(16, 0)] {
            assert_eq!(owner(&key(o)), Some(o));
        }
        for bad in ["", "channel", "channel:x", "effect:1", "effect:1:2:3"] {
            assert_eq!(owner(bad), None);
        }
    }

    #[test]
    fn settings_of_a_vst_that_is_not_there_are_kept() {
        let mut daw = DawState::new();
        let id = daw.project.channels[0].id;
        daw.project.channels[0].plugin_id = "ext.vst3.not-installed".into();
        daw.project.channels[0].param_values = vec![(1, 0.5)];
        let saved = |owner, plugin: &str| SavedState { owner, plugin: plugin.into(), kind: "vst3".into(), params: vec![(1, 0.5)], data: vec![9; 10] };
        let mine = saved(StateOwner::Channel(id), "ext.vst3.not-installed");
        // One for another plugin than the project has there is dropped.
        let other = saved(StateOwner::Effect(0, 0), "ext.vst3.other");
        daw.sync_all_with(vec![mine.clone(), other]);
        assert_eq!(daw.plugin_states(), [mine.clone()]);
        let problems = lock(&daw.health).problems();
        assert_eq!(problems.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), [format!("channel:{id}")]);

        daw.reload_plugins();
        assert_eq!(daw.plugin_states(), [mine], "and survive loading everything again");
    }

    /// Needs a VST3 instrument: `GHOSTNOTE_TEST_VST3=/path/to/Synth.vst3`.
    #[test]
    #[ignore]
    fn what_is_set_in_a_plugins_window_is_saved() {
        let path = std::env::var_os("GHOSTNOTE_TEST_VST3").expect("GHOSTNOTE_TEST_VST3");
        let dir = tempfile::tempdir().unwrap();
        let mut daw = DawState::new();
        daw.project = Project::starter();
        let ch = &mut daw.project.channels[0];
        let id = ch.id;
        ch.plugin_id = "ext.vst3.test".into();
        ch.param_values.clear();
        ch.plugin_path = Some(path.to_string_lossy().into_owned());
        let owner = StateOwner::Channel(id);
        daw.sync_all_with(Vec::new());
        let fresh = daw.live_state(owner).expect("the plugin loads").to_bytes();

        daw.window_opened(owner);
        daw.editors[&id].set_param(0, 0.5);
        // The plugin's own state changes, and nothing in the project does.
        let edited = PluginState::from_bytes("vst3", &fresh).unwrap();
        let mut bytes = edited.to_bytes();
        // The last value in the guitar's state.
        let at = bytes.len() - 4;
        bytes[at..].copy_from_slice(&1.0f32.to_le_bytes());
        assert!(daw.editors[&id].set_state(&PluginState::from_bytes("vst3", &bytes).unwrap()));
        let edited = daw.live_state(owner).unwrap().to_bytes();
        assert_ne!(edited, fresh);

        let file = dir.path().join("Song.gnote");
        let states = daw.plugin_states();
        let mut project = daw.project.clone();
        ghostnote_project::Document::create_with(&file, &mut project, &states, "one").unwrap();

        let (doc, project, _) = ghostnote_project::Document::open(&file).unwrap();
        daw.project = project;
        // Files name a plugin by its id only, and this one is not in a plugin folder under that id.
        daw.project.channels[0].plugin_path = Some(path.to_string_lossy().into_owned());
        daw.sync_all_with(doc.states());
        assert_eq!(daw.live_state(owner).unwrap().to_bytes(), edited);

        daw.restart(owner).unwrap();
        assert_eq!(daw.live_state(owner).unwrap().to_bytes(), edited, "loaded again");

        daw.safe_mode = true;
        daw.reload_plugins();
        assert!(daw.live_state(owner).is_none());
        assert_eq!(daw.plugin_states()[0].data, edited, "kept in safe mode");
        daw.safe_mode = false;
        daw.reload_plugins();
        assert_eq!(daw.live_state(owner).unwrap().to_bytes(), edited);
    }

    #[test]
    fn a_plugin_can_be_loaded_again() {
        let mut daw = DawState::new();
        let id = daw.project.channels[0].id;
        daw.restart(StateOwner::Channel(id)).unwrap();
        assert!(lock(&daw.health).watched.contains_key(&StateOwner::Channel(id)));
        assert!(daw.restart(StateOwner::Channel(9_999)).is_err());
        assert!(daw.restart(StateOwner::Effect(3, 0)).is_err());
    }
}
