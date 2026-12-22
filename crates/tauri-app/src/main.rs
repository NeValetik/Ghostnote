#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use dspf_api::DspfCategory;
use dspf_host::{ParamInfo, PluginInstance, PluginRegistry};
use plugins_builtin::{SAMPLER_ID, SampleData, SamplerInstance};
use vst_host::{EditorHandle, EditorWindow, VstFile, VstFormat, VstInfo};
use engine::{
    ArrangementClip, AudioChannelInit, AutomationClip, AudioEngine, AudioTelemetry, Channel, EffectSlot,
    EngineCommand, ExportFormat, FX_SLOTS, MIXER_INSERTS, Pattern, PianoNote,
    PluginGarbage, Project, RecordPhase, RenderChannel, RenderFxSlot, SCOPE_LEN, SPECTRUM_BINS, SongSchedule,
};
mod agent_clients;
mod agents;
mod document;
mod freeze;
mod history;
mod midi_in;
mod recording;
mod recovery;
mod routing;
mod samples;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

const CHANNEL_PALETTE: [[u8; 3]; 8] = [
    [224, 106, 78],  // terracotta
    [232, 166, 62],  // amber ochre
    [104, 184, 146], // studio sage
    [186, 124, 158], // dusty rose
    [98, 168, 212],  // slate cyan
    [158, 188, 84],  // moss green
    [214, 134, 82],  // copper
    [148, 142, 198], // muted lavender
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParamInfoDto {
    pub id: u32,
    pub name: String,
    pub unit: String,
    pub min: f32,
    pub max: f32,
    pub default_value: f32,
}

impl From<&ParamInfo> for ParamInfoDto {
    fn from(p: &ParamInfo) -> Self {
        Self {
            id: p.id,
            name: p.name.clone(),
            unit: p.unit.clone(),
            min: p.min,
            max: p.max,
            default_value: p.default_value,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginDescriptorDto {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub category: String,
    pub format: String, // "builtin" | "dspf" | "vst3" | "vst2"
    pub is_external: bool,
    pub loadable: bool,
    pub path: Option<String>,
    pub params: Vec<ParamInfoDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserNodeDto {
    pub name: String,
    pub path: String,
    pub kind: String, // "folder" | "audio"
    pub extension: Option<String>,
    pub children: Vec<BrowserNodeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryDto {
    pub playhead_step: f32,
    pub is_playing: bool,
    /// Playing the arrangement; `playhead_step` is then a song position.
    pub song_mode: bool,
    pub peak_left: f32,
    pub peak_right: f32,
    pub sample_rate: u32,
    /// The output device in use; changes when the system default changes or one is picked.
    pub device_name: String,
    pub scope: Vec<f32>,
    pub channel_peaks: Vec<(u32, f32)>,
    /// Peaks of mixer inserts 1..=MIXER_INSERTS, in order.
    pub insert_peaks: Vec<f32>,
    /// Log-spaced 20 Hz..20 kHz FFT spectrum magnitudes (`0..=1`, -72..0 dB).
    pub spectrum: Vec<f32>,
    /// Master loudness in LUFS (momentary, short-term, integrated); -120 when silent.
    pub lufs_momentary: f32,
    pub lufs_short_term: f32,
    pub lufs_integrated: f32,
    /// "off", "count_in" or "recording".
    pub record: String,
    /// Beats left of the count-in.
    pub count_in: f32,
    /// Song position where the recording started, in steps.
    pub record_start: f32,
    /// Loudest recent sample of the open microphone; 1 is too loud.
    pub input_level: f32,
    /// How far behind effects make what is heard, in milliseconds.
    pub latency_ms: f32,
    /// Why the recording can't go on, if it can't.
    pub record_problem: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitialStateDto {
    pub project: Project,
    pub plugins: Vec<PluginDescriptorDto>,
    pub discovered_vst: Vec<PluginDescriptorDto>,
    pub device_name: String,
    pub sample_rate: f32,
    pub plugins_dir: String,
    pub sample_trees: Vec<BrowserNodeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RescanResultDto {
    pub plugins: Vec<PluginDescriptorDto>,
    pub discovered_vst: Vec<PluginDescriptorDto>,
    pub message: String,
}

/// Thread-safe handle communicating with the dedicated `AudioEngine` host thread.
/// Keeping `cpal::Stream` on its own thread makes `EngineBridge` strictly `Send + Sync`.
struct EngineBridge {
    msg_tx: mpsc::Sender<HostMsg>,
    telemetry: Arc<AudioTelemetry>,
    garbage: PluginGarbage,
    record_problem: RecordProblem,
}

/// Set while a recording has to end by itself.
type RecordProblem = Arc<Mutex<Option<&'static str>>>;

/// Messages to the thread that owns the audio stream.
enum HostMsg {
    Engine(EngineCommand),
    /// Runs on that thread, with the engine.
    Call(Box<dyn FnOnce(&mut AudioEngine) + Send>),
    /// `None` follows the system default output.
    SetOutput(Option<String>, mpsc::Sender<Result<(), String>>),
    /// Reply: the device names, and the one picked by name (if any).
    ListOutputs(mpsc::Sender<(Vec<String>, Option<String>)>),
}

/// Talks to the engine without holding on to the rest of the app.
#[derive(Clone)]
struct EngineHandle(mpsc::Sender<HostMsg>);

impl EngineHandle {
    /// Runs `f` with the engine and waits for its answer.
    fn call<T: Send + 'static>(&self, f: impl FnOnce(&mut AudioEngine) -> T + Send + 'static) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        let job = Box::new(move |e: &mut AudioEngine| {
            let _ = tx.send(f(e));
        });
        self.0.send(HostMsg::Call(job)).map_err(|_| "The audio engine has stopped".to_string())?;
        rx.recv_timeout(Duration::from_secs(20)).map_err(|_| "The audio device did not respond".to_string())
    }
}

impl EngineBridge {
    fn handle(&self) -> EngineHandle {
        EngineHandle(self.msg_tx.clone())
    }

    fn start(initial_pattern: Pattern, bpm: f32, master_volume: f32) -> Self {
        let (msg_tx, msg_rx) = mpsc::channel::<HostMsg>();
        let (ready_tx, ready_rx) = mpsc::channel::<(Arc<AudioTelemetry>, PluginGarbage)>();
        let record_problem = RecordProblem::default();
        let problem = Arc::clone(&record_problem);

        std::thread::Builder::new()
            .name("depeche-audio-host".into())
            .spawn(move || {
                let mut engine = AudioEngine::start(initial_pattern, bpm, master_volume);
                let _ = ready_tx.send((engine.telemetry_arc(), engine.garbage()));

                // Commands pass straight through; between them, about once a second, check
                // whether the output went away or Windows switched the default device.
                let mut last_poll = std::time::Instant::now();
                loop {
                    match msg_rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(HostMsg::Engine(cmd)) => engine.send(cmd),
                        Ok(HostMsg::Call(job)) => job(&mut engine),
                        Ok(HostMsg::SetOutput(name, reply)) => {
                            let result = if engine.is_recording() {
                                Err("Stop recording before changing the audio output".into())
                            } else {
                                engine.set_output_device(name)
                            };
                            let _ = reply.send(result);
                        }
                        Ok(HostMsg::ListOutputs(reply)) => {
                            let picked = engine.requested_output_device().map(str::to_owned);
                            let _ = reply.send((engine::output_device_names(), picked));
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    if last_poll.elapsed() >= Duration::from_secs(1) {
                        last_poll = std::time::Instant::now();
                        engine.poll_output();
                        if let Ok(mut p) = problem.lock() {
                            *p = engine.recording_must_end();
                        }
                    }
                }
            })
            .expect("spawn audio host thread");

        let (telemetry, garbage) = ready_rx.recv().expect("audio host thread failed to initialize");
        Self { msg_tx, telemetry, garbage, record_problem }
    }

    fn send(&self, cmd: EngineCommand) {
        let _ = self.msg_tx.send(HostMsg::Engine(cmd));
    }

    /// The live output's sample rate (it changes with the device).
    fn sample_rate(&self) -> f32 {
        self.telemetry.sample_rate() as f32
    }

    fn device_name(&self) -> String {
        self.telemetry.device_name()
    }

    fn set_output(&self, name: Option<String>) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.msg_tx
            .send(HostMsg::SetOutput(name, tx))
            .map_err(|_| "The audio engine has stopped".to_string())?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "The audio device did not respond".to_string())?
    }

    fn list_outputs(&self) -> (Vec<String>, Option<String>) {
        let (tx, rx) = mpsc::channel();
        if self.msg_tx.send(HostMsg::ListOutputs(tx)).is_err() {
            return (Vec::new(), None);
        }
        rx.recv_timeout(Duration::from_secs(10)).unwrap_or_default()
    }
}

struct DawState {
    project: Project,
    registry: PluginRegistry,
    engine: EngineBridge,
    plugins_dir: PathBuf,
    param_cache: HashMap<String, Vec<ParamInfoDto>>,
    sample_folders: Vec<PathBuf>,
    /// VST2/VST3 files found in `plugins/` and the system plugin folders.
    vst_files: Vec<VstFile>,
    /// What each VST reported about itself once loaded, by plugin id.
    vst_info: HashMap<String, VstInfo>,
    /// Main-thread handles of loaded VSTs, by channel id, for their editor windows.
    editors: HashMap<u32, EditorHandle>,
    /// What VSTs were set to when their channel was frozen or undone.
    resting: HashMap<u32, Resting>,
    /// Open plugin editor windows, by channel id.
    editor_windows: HashMap<u32, EditorWindow>,
    /// Main-thread handles of loaded VST effects, by `(bus, slot)` (`bus == 0` = Master).
    fx_editors: HashMap<(usize, usize), EditorHandle>,
    /// Open VST effect editor windows, by `(bus, slot)`.
    fx_editor_windows: HashMap<(usize, usize), EditorWindow>,
    /// Decoded audio for sampler channels, by file path.
    sample_cache: HashMap<String, SampleData>,
    samples: samples::Samples,
    /// A song export is rendering in the background.
    exporting: bool,
    /// Set to stop the running export.
    export_cancel: Arc<AtomicBool>,
    /// The `.gnote` file this project lives in. `None` until an unsaved project is saved.
    document: Option<ghostnote_project::Document>,
    recording: recording::RecordState,
    recovery: recovery::Recovery,
}

/// A VST that isn't loaded at the moment.
struct Resting {
    plugin_id: String,
    state: vst_host::PluginState,
    /// The channel's parameters at the time. Ones that were changed since are newer than `state`.
    params: Vec<(u32, f32)>,
}

impl Resting {
    fn wake(&self, ch: &Channel, editor: &EditorHandle, plugin: &mut dyn PluginInstance) {
        if self.plugin_id != ch.plugin_id || !editor.set_state(&self.state) {
            return;
        }
        for param in ch.param_values.iter().filter(|p| !self.params.contains(p)) {
            plugin.set_param(param.0, param.1);
        }
    }
}

struct AppState {
    daw: Mutex<DawState>,
    telemetry: Arc<AudioTelemetry>,
    garbage: PluginGarbage,
    channel_ids: Mutex<Vec<u32>>,
    shutdown: Arc<AtomicBool>,
    midi: midi_in::MidiState,
    record_problem: RecordProblem,
    /// A project the system asked us to open (double-clicked `.gnote`), until the window takes it.
    pending_open: Mutex<Option<PathBuf>>,
}

impl DawState {
    fn new() -> Self {
        let mut registry = PluginRegistry::new();
        plugins_builtin::register_builtins(&mut registry);

        let plugins_dir = resolve_plugins_dir();
        let _ = std::fs::create_dir_all(&plugins_dir);
        let _ = registry.scan_directory(&plugins_dir);

        let sample_folders = default_sample_folders();
        let project = fresh_project("Untitled Beat", &sample_folders);
        let engine = EngineBridge::start(
            project.active_pattern().clone(),
            project.bpm,
            project.master_volume,
        );

        let vst_files = scan_vst_files(&plugins_dir);
        let recovery = recovery::Recovery::new(&project);

        let mut state = Self {
            project,
            registry,
            engine,
            plugins_dir,
            param_cache: HashMap::new(),
            sample_folders,
            vst_files,
            vst_info: HashMap::new(),
            editors: HashMap::new(),
            resting: HashMap::new(),
            editor_windows: HashMap::new(),
            fx_editors: HashMap::new(),
            fx_editor_windows: HashMap::new(),
            sample_cache: HashMap::new(),
            samples: samples::Samples::default(),
            exporting: false,
            export_cancel: Arc::new(AtomicBool::new(false)),
            document: None,
            recording: recording::RecordState::default(),
            recovery,
        };

        state.sync_all_channels_to_engine();
        state
            .engine
            .send(EngineCommand::SetSwing(state.project.swing));
        state
            .engine
            .send(EngineCommand::SetMetronome(state.project.metronome));
        state
    }

    fn params_for_plugin(&mut self, plugin_id: &str) -> Vec<ParamInfoDto> {
        if let Some(cached) = self.param_cache.get(plugin_id) {
            return cached.clone();
        }
        if plugin_id == SAMPLER_ID {
            let params: Vec<ParamInfoDto> =
                plugins_builtin::sampler_params().iter().map(ParamInfoDto::from).collect();
            self.param_cache.insert(plugin_id.to_string(), params.clone());
            return params;
        }
        let sr = self.engine.sample_rate();
        if let Ok(inst) = self.registry.instantiate(plugin_id, sr) {
            let params: Vec<ParamInfoDto> = inst.params().iter().map(ParamInfoDto::from).collect();
            self.param_cache
                .insert(plugin_id.to_string(), params.clone());
            params
        } else {
            Vec::new()
        }
    }

    fn load_sample(&mut self, path: &str) -> Result<SampleData, String> {
        if let Some(data) = self.sample_cache.get(path) {
            return Ok(data.clone());
        }
        let data = plugins_builtin::decode_file(Path::new(path))?;
        if self.sample_cache.len() >= 64 {
            self.sample_cache.clear();
        }
        self.sample_cache.insert(path.to_string(), data.clone());
        Ok(data)
    }

    /// Creates the audio-side instance for a channel: a sampler, or a plugin from the registry.
    fn create_instance(&mut self, ch: &Channel) -> Result<Box<dyn PluginInstance>, String> {
        let sr = self.engine.sample_rate();
        if ch.plugin_id == SAMPLER_ID {
            let (sound, slot) = self.live_sound(ch)?;
            return Ok(Box::new(SamplerInstance::with_slot(sound, sr, slot)));
        }
        if let Some((format, path)) = self.vst_location(ch) {
            let (inst, info, editor) = vst_host::load(format, &path, sr)?;
            self.vst_info.insert(ch.plugin_id.clone(), info);
            self.editors.insert(ch.id, editor);
            return Ok(inst);
        }
        self.registry
            .instantiate(&ch.plugin_id, sr)
            .map_err(|e| e.to_string())
    }

    fn vst_file(&self, plugin_id: &str) -> Option<&VstFile> {
        self.vst_files.iter().find(|f| vst_id(f) == plugin_id)
    }

    /// Format and file of a VST channel: its saved path if still there, else the scanned file.
    fn vst_location(&self, ch: &Channel) -> Option<(VstFormat, PathBuf)> {
        let format = if ch.plugin_id.starts_with("ext.vst3.") {
            VstFormat::Vst3
        } else if ch.plugin_id.starts_with("ext.vst2.") {
            VstFormat::Vst2
        } else {
            return None;
        };
        let saved = ch.plugin_path.as_ref().map(PathBuf::from).filter(|p| p.exists());
        let path = saved.or_else(|| self.vst_file(&ch.plugin_id).map(|f| f.path.clone()))?;
        Some((format, path))
    }

    /// Browser entries for scanned VSTs, with names and parameters once a plugin has been loaded.
    fn vst_descriptors(&self) -> Vec<PluginDescriptorDto> {
        let mut out: Vec<PluginDescriptorDto> = self
            .vst_files
            .iter()
            .map(|f| {
                let id = vst_id(f);
                let info = self.vst_info.get(&id);
                PluginDescriptorDto {
                    name: info.map(|i| i.name.clone()).unwrap_or_else(|| f.name.clone()),
                    vendor: info
                        .map(|i| i.vendor.clone())
                        .filter(|v| !v.is_empty())
                        .unwrap_or_else(|| f.format.as_str().to_ascii_uppercase()),
                    version: if info.is_some() { "loaded".into() } else { "detected".into() },
                    category: match info {
                        Some(i) if i.is_instrument => "Instrument".into(),
                        Some(_) => "Effect".into(),
                        None => "VST Plugin".into(),
                    },
                    format: f.format.as_str().into(),
                    is_external: true,
                    loadable: true,
                    path: Some(f.path.to_string_lossy().into_owned()),
                    params: self.param_cache.get(&id).cloned().unwrap_or_default(),
                    id,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out
    }

    fn instantiate_for_channel(&mut self, ch: &Channel) -> Option<AudioChannelInit> {
        match self.create_instance(ch) {
            Ok(mut inst) => {
                let params: Vec<ParamInfoDto> =
                    inst.params().iter().map(ParamInfoDto::from).collect();
                self.param_cache.insert(ch.plugin_id.clone(), params);
                for &(pid, val) in &ch.param_values {
                    inst.set_param(pid, val);
                }
                if let (Some(resting), Some(editor)) = (self.resting.remove(&ch.id), self.editors.get(&ch.id)) {
                    resting.wake(ch, editor, &mut *inst);
                }
                Some(AudioChannelInit {
                    channel_id: ch.id,
                    plugin: inst,
                    volume: ch.volume,
                    pan: ch.pan,
                    muted: ch.muted,
                    solo: ch.solo,
                    mixer_track: ch.mixer_track,
                })
            }
            Err(err) => {
                log::warn!("Could not instantiate plugin {}: {err}", ch.plugin_id);
                None
            }
        }
    }

    /// Closes a channel's editor window and forgets its editor handle. Must happen before the
    /// channel's plugin is dropped.
    fn release_editor(&mut self, channel_id: u32) {
        if let Some(win) = self.editor_windows.remove(&channel_id) {
            win.close();
        }
        self.editors.remove(&channel_id);
    }

    fn release_all_editors(&mut self) {
        for (_, win) in self.editor_windows.drain() {
            win.close();
        }
        self.editors.clear();
        for (_, win) in self.fx_editor_windows.drain() {
            win.close();
        }
        self.fx_editors.clear();
    }

    fn release_fx_editor(&mut self, bus: usize, slot: usize) {
        if let Some(win) = self.fx_editor_windows.remove(&(bus, slot)) {
            win.close();
        }
        self.fx_editors.remove(&(bus, slot));
    }

    fn vst_location_for_id(&self, plugin_id: &str, saved_path: Option<&str>) -> Option<(VstFormat, PathBuf)> {
        let format = if plugin_id.starts_with("ext.vst3.") {
            VstFormat::Vst3
        } else if plugin_id.starts_with("ext.vst2.") {
            VstFormat::Vst2
        } else {
            return None;
        };
        if let Some(path) = saved_path {
            let p = PathBuf::from(path);
            if p.exists() {
                return Some((format, p));
            }
        }
        self.vst_files
            .iter()
            .find(|f| vst_id(f) == plugin_id)
            .map(|f| (f.format, f.path.clone()))
    }

    fn instantiate_fx(&mut self, bus: usize, slot: usize, fx: &EffectSlot) -> Result<Box<dyn PluginInstance>, String> {
        let sr = self.engine.sample_rate();
        if let Some((format, path)) = self.vst_location_for_id(&fx.plugin_id, fx.plugin_path.as_deref()) {
            let (mut inst, info, editor) = vst_host::load(format, &path, sr)?;
            for &(pid, val) in &fx.param_values {
                inst.set_param(pid, val);
            }
            let params: Vec<ParamInfoDto> = inst.params().iter().map(ParamInfoDto::from).collect();
            self.param_cache.insert(fx.plugin_id.clone(), params);
            self.vst_info.insert(fx.plugin_id.clone(), info);
            self.fx_editors.insert((bus, slot), editor);
            return Ok(inst);
        }
        let mut inst = self
            .registry
            .instantiate(&fx.plugin_id, sr)
            .map_err(|e| e.to_string())?;
        for &(pid, val) in &fx.param_values {
            inst.set_param(pid, val);
        }
        Ok(inst)
    }

    fn render_fx_instance(
        &mut self,
        bus: usize,
        slot: usize,
        fx: &EffectSlot,
        sample_rate: f32,
    ) -> Result<Box<dyn PluginInstance>, String> {
        if let Some((format, path)) = self.vst_location_for_id(&fx.plugin_id, fx.plugin_path.as_deref()) {
            let (mut inst, _info, copy) = vst_host::load(format, &path, sample_rate)?;
            let state = self.fx_editors.get(&(bus, slot)).and_then(|live| live.get_state());
            let restored = state.is_some_and(|st| copy.set_state(&st));
            if !restored {
                for &(pid, val) in &fx.param_values {
                    inst.set_param(pid, val);
                }
            }
            return Ok(inst);
        }
        let mut inst = self
            .registry
            .instantiate(&fx.plugin_id, sample_rate)
            .map_err(|e| e.to_string())?;
        for &(pid, val) in &fx.param_values {
            inst.set_param(pid, val);
        }
        Ok(inst)
    }

    /// Fresh plugin instances for an offline render: `only` limits it to some instruments, `fx`
    /// says which mixer effect chains to build. Anything that fails to load is skipped (logged).
    fn build_render_graph(
        &mut self,
        project: &Project,
        sample_rate: f32,
        only: Option<&[u32]>,
        fx: FxScope,
    ) -> RenderGraph {
        let mut channels = Vec::new();
        let tempos = project.tempo_map().tempos();
        for ch in &project.channels {
            if only.is_some_and(|ids| !ids.contains(&ch.id)) || project.is_frozen(ch) {
                continue;
            }
            match self.render_instance(ch, &tempos, sample_rate) {
                Ok(plugin) => channels.push(RenderChannel { channel_id: ch.id, plugin }),
                Err(err) => log::warn!("Export: skipping {}: {err}", ch.name),
            }
        }
        let mut insert_fx: Vec<Vec<RenderFxSlot>> = Vec::with_capacity(MIXER_INSERTS);
        for (b, ins) in project.mixer.iter().enumerate() {
            let mut chain = Vec::new();
            let wanted = match &fx {
                FxScope::All => true,
                FxScope::Inserts(list) => list.contains(&(b + 1)),
            };
            if wanted {
                for (slot, fx_opt) in ins.effects.iter().enumerate() {
                    if let Some(fx) = fx_opt.as_ref().filter(|f| f.enabled) {
                        match self.render_fx_instance(b + 1, slot, fx, sample_rate) {
                            Ok(plugin) => chain.push(RenderFxSlot::new(slot, plugin, fx.mix)),
                            Err(err) => log::warn!("Export: skipping FX {}: {err}", fx.name),
                        }
                    }
                }
            }
            insert_fx.push(chain);
        }
        let mut master_fx: Vec<RenderFxSlot> = Vec::new();
        if matches!(fx, FxScope::All) {
            for (slot, fx_opt) in project.master_effects.iter().enumerate() {
                if let Some(fx) = fx_opt.as_ref().filter(|f| f.enabled) {
                    match self.render_fx_instance(0, slot, fx, sample_rate) {
                        Ok(plugin) => master_fx.push(RenderFxSlot::new(slot, plugin, fx.mix)),
                        Err(err) => log::warn!("Export: skipping Master FX {}: {err}", fx.name),
                    }
                }
            }
        }
        RenderGraph { channels, insert_fx, master_fx }
    }

    fn sync_all_channels_to_engine(&mut self) {
        // Another project: a running recording ends here. Its file is kept.
        self.recording.forget();
        let _ = self.engine.msg_tx.send(HostMsg::Call(Box::new(|e| {
            if e.is_recording() {
                let _ = e.finish_recording();
            }
        })));
        self.release_all_editors();
        self.resting.clear();
        self.engine.send(EngineCommand::ClearAllFx);
        let mut channels = self.project.channels.clone();
        channels.retain(|c| !self.project.is_frozen(c));
        let mut inits = Vec::with_capacity(channels.len());
        for ch in &channels {
            if let Some(init) = self.instantiate_for_channel(ch) {
                inits.push(init);
            }
        }
        self.engine.send(EngineCommand::ReplaceAllChannels(inits));
        let mixer = self.project.mixer.clone();
        for (index, insert) in mixer.iter().enumerate() {
            self.engine.send(EngineCommand::SetInsertMix {
                index,
                insert: insert.clone(),
            });
            for (slot, fx_opt) in insert.effects.iter().enumerate() {
                if let Some(fx) = fx_opt {
                    if let Ok(plugin) = self.instantiate_fx(index + 1, slot, fx) {
                        self.engine.send(EngineCommand::SetFxSlot {
                            bus: index + 1,
                            slot,
                            plugin: Some(plugin),
                            enabled: fx.enabled,
                            mix: fx.mix,
                        });
                    }
                }
            }
        }
        let master_fx = self.project.master_effects.clone();
        for (slot, fx_opt) in master_fx.iter().enumerate() {
            if let Some(fx) = fx_opt {
                if let Ok(plugin) = self.instantiate_fx(0, slot, fx) {
                    self.engine.send(EngineCommand::SetFxSlot {
                        bus: 0,
                        slot,
                        plugin: Some(plugin),
                        enabled: fx.enabled,
                        mix: fx.mix,
                    });
                }
            }
        }
        self.sync_routing();
        self.engine
            .send(EngineCommand::UpdatePattern(self.project.active_pattern().clone()));
        self.sync_song();
    }

    fn sync_active_pattern(&self) {
        self.engine
            .send(EngineCommand::UpdatePattern(self.project.active_pattern().clone()));
        // Pattern edits change what the arrangement plays too.
        self.sync_song();
    }

    /// Sends the arrangement's notes to the engine for song-mode playback.
    fn sync_song(&self) {
        self.engine
            .send(EngineCommand::UpdateSong(Arc::new(SongSchedule::build(&self.project))));
    }

    /// A second instance of a channel's plugin for offline rendering, set up like the live one:
    /// for VSTs a copy of the live plugin's full state (including edits made in its window),
    /// otherwise the channel's parameter values.
    fn render_instance(&mut self, ch: &Channel, tempos: &[f32], sample_rate: f32) -> Result<Box<dyn PluginInstance>, String> {
        if ch.plugin_id == SAMPLER_ID {
            let sound = self.render_sound(ch, tempos)?;
            let mut inst: Box<dyn PluginInstance> = Box::new(SamplerInstance::new(sound, sample_rate));
            for &(pid, val) in &ch.param_values {
                inst.set_param(pid, val);
            }
            return Ok(inst);
        }
        if let Some((format, path)) = self.vst_location(ch) {
            let (mut inst, _info, copy) = vst_host::load(format, &path, sample_rate)?;
            let state = self.editors.get(&ch.id).and_then(|live| live.get_state());
            let restored = state.is_some_and(|st| copy.set_state(&st));
            if !restored {
                for &(pid, val) in &ch.param_values {
                    inst.set_param(pid, val);
                }
                if let Some(resting) = self.resting.get(&ch.id) {
                    resting.wake(ch, &copy, &mut *inst);
                }
            }
            return Ok(inst);
        }
        let mut inst = self
            .registry
            .instantiate(&ch.plugin_id, sample_rate)
            .map_err(|e| e.to_string())?;
        for &(pid, val) in &ch.param_values {
            inst.set_param(pid, val);
        }
        Ok(inst)
    }

    fn plugin_descriptors(&mut self) -> Vec<PluginDescriptorDto> {
        let sampler_params = self.params_for_plugin(SAMPLER_ID);
        let raw: Vec<(String, String, String, String, DspfCategory, bool, Option<PathBuf>)> = self
            .registry
            .list()
            .iter()
            .map(|p| {
                (
                    p.metadata.id.clone(),
                    p.metadata.name.clone(),
                    p.metadata.vendor.clone(),
                    p.metadata.version.clone(),
                    p.metadata.category,
                    p.is_external,
                    p.path.clone(),
                )
            })
            .collect();

        raw.into_iter()
            .map(|(id, name, vendor, version, cat, is_external, path)| {
                let params = self.params_for_plugin(&id);
                PluginDescriptorDto {
                    id,
                    name,
                    vendor,
                    version,
                    category: match cat {
                        DspfCategory::Instrument => "Instrument".into(),
                        DspfCategory::Effect => "Effect".into(),
                    },
                    format: if is_external {
                        "dspf".into()
                    } else {
                        "builtin".into()
                    },
                    is_external,
                    loadable: true,
                    path: path.map(|p| p.to_string_lossy().into_owned()),
                    params,
                }
            })
            .chain(std::iter::once(PluginDescriptorDto {
                // Created by dropping an audio file on the rack, not from the instrument list.
                id: SAMPLER_ID.into(),
                name: "Sampler".into(),
                vendor: "Ghostnote".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                category: "Instrument".into(),
                format: "builtin".into(),
                is_external: false,
                loadable: false,
                path: None,
                params: sampler_params,
            }))
            .collect()
    }

    fn sample_trees(&self) -> Vec<BrowserNodeDto> {
        self.sample_folders
            .iter()
            .filter_map(|dir| scan_audio_tree(dir, 0, 4))
            .collect()
    }
}

fn update_channel_ids(state: &AppState, project: &Project) {
    if let Ok(mut ids) = state.channel_ids.lock() {
        *ids = project.channels.iter().map(|c| c.id).collect();
    }
}

/// Opens one of the About window's links in the default browser. Nothing else can be opened.
#[tauri::command]
fn open_link(link: String) -> Result<(), String> {
    const ALLOWED: [&str; 3] = [
        "https://timurcravtov.github.io/Ghostnote/",
        "https://github.com/TimurCravtov/Ghostnote",
        "https://github.com/sponsors/TimurCravtov",
    ];
    if !ALLOWED.contains(&link.as_str()) {
        return Err("That link is not one the app opens".into());
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(&link).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_pattern(state: State<AppState>, index: usize, name: String) -> Result<Project, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("The name can't be empty".into());
    }
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let pattern = daw.project.patterns.get_mut(index).ok_or("That pattern no longer exists")?;
    pattern.name = name.to_string();
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

#[tauri::command]
fn delete_pattern(state: State<AppState>, index: usize) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let removed = daw.project.delete_pattern(index).ok_or("A project needs at least one pattern")?;

    // A sound came with a sampler channel of its own. Once nothing plays it, that goes too.
    let has_content = |t: &engine::ChannelPattern| !t.notes.is_empty() || t.steps.iter().any(|s| s.active);
    let mut used = removed.tracks.iter().filter(|t| has_content(t));
    if let (Some(track), None) = (used.next(), used.next()) {
        let id = track.channel_id;
        let is_sound = track.steps.iter().all(|s| !s.active)
            && matches!(track.notes.as_slice(), [n] if n.start_step == 0.0 && n.pitch == 60);
        let is_sampler = daw.project.channels.iter().any(|c| c.id == id && c.plugin_id == SAMPLER_ID);
        let still_used = daw.project.patterns.iter().any(|p| p.track(id).is_some_and(|t| has_content(t)));
        if is_sound && is_sampler && !still_used && daw.project.channels.len() > 1 {
            daw.release_editor(id);
            daw.project.channels.retain(|c| c.id != id);
            for pattern in &mut daw.project.patterns {
                pattern.tracks.retain(|t| t.channel_id != id);
            }
            daw.engine.send(EngineCommand::RemoveChannel(id));
        }
    }

    daw.sync_active_pattern();
    daw.sync_song();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

#[tauri::command]
fn get_initial_state(state: State<AppState>) -> Result<InitialStateDto, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let plugins = daw.plugin_descriptors();
    let sample_trees = daw.sample_trees();
    let dto = InitialStateDto {
        project: daw.project.clone(),
        plugins,
        discovered_vst: daw.vst_descriptors(),
        device_name: daw.engine.device_name(),
        sample_rate: daw.engine.sample_rate(),
        plugins_dir: daw.plugins_dir.to_string_lossy().into_owned(),
        sample_trees,
    };
    update_channel_ids(&state, &daw.project);
    Ok(dto)
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioOutputsDto {
    /// Output devices the system offers.
    pub devices: Vec<String>,
    /// The device picked by name; `None` follows the system default.
    pub selected: Option<String>,
    /// The device audio is going to right now.
    pub current: String,
    pub sample_rate: f32,
}

fn audio_outputs(daw: &DawState) -> AudioOutputsDto {
    let (devices, selected) = daw.engine.list_outputs();
    AudioOutputsDto {
        devices,
        selected,
        current: daw.engine.device_name(),
        sample_rate: daw.engine.sample_rate(),
    }
}

#[tauri::command]
fn list_audio_outputs(state: State<AppState>) -> Result<AudioOutputsDto, String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    Ok(audio_outputs(&daw))
}

/// Sends audio to `name`, or with `None` to the system default output (and follows it).
#[tauri::command]
fn set_audio_output(state: State<AppState>, name: Option<String>) -> Result<AudioOutputsDto, String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine.set_output(name)?;
    Ok(audio_outputs(&daw))
}

#[tauri::command]
fn get_telemetry(state: State<AppState>) -> TelemetryDto {
    snapshot_telemetry(&state)
}

#[tauri::command]
fn set_spectrum_bus(state: State<AppState>, bus: u32) {
    state.telemetry.set_spectrum_bus(bus);
}

fn snapshot_telemetry(state: &AppState) -> TelemetryDto {
    let (telemetry, channel_ids) = (&*state.telemetry, &state.channel_ids);
    let (peak_left, peak_right) = telemetry.peaks();
    let mut scope_arr = [0.0_f32; SCOPE_LEN];
    telemetry.read_scope(&mut scope_arr);
    let mut spectrum_arr = [0.0_f32; SPECTRUM_BINS];
    telemetry.read_spectrum(&mut spectrum_arr);
    let (lufs_momentary, lufs_short_term, lufs_integrated) = telemetry.loudness();

    let ch_peaks = if let Ok(ids) = channel_ids.lock() {
        ids.iter()
            .map(|&id| (id, telemetry.channel_peak(id)))
            .collect()
    } else {
        Vec::new()
    };

    TelemetryDto {
        playhead_step: telemetry.playhead_step(),
        is_playing: telemetry.is_playing(),
        song_mode: telemetry.song_mode(),
        peak_left,
        peak_right,
        sample_rate: telemetry.sample_rate(),
        device_name: telemetry.device_name(),
        scope: scope_arr.to_vec(),
        channel_peaks: ch_peaks,
        insert_peaks: (1..=MIXER_INSERTS).map(|t| telemetry.insert_peak(t)).collect(),
        spectrum: spectrum_arr.to_vec(),
        lufs_momentary,
        lufs_short_term,
        lufs_integrated,
        record: match telemetry.record_phase() {
            RecordPhase::Off => "off",
            RecordPhase::CountIn => "count_in",
            RecordPhase::Recording => "recording",
        }
        .into(),
        count_in: telemetry.count_in(),
        record_start: telemetry.record_start_step(),
        input_level: telemetry.input_level(),
        latency_ms: telemetry.latency_samples() as f32 / telemetry.sample_rate().max(1) as f32 * 1_000.0,
        record_problem: state.record_problem.lock().ok().and_then(|p| p.map(str::to_owned)),
    }
}

/// Starts the integrated loudness measurement over.
#[tauri::command]
fn reset_loudness(state: State<AppState>) {
    state.telemetry.reset_loudness();
}

#[tauri::command]
fn set_playing(state: State<AppState>, playing: bool) -> Result<(), String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine.send(EngineCommand::SetPlaying(playing));
    Ok(())
}

#[tauri::command]
fn stop_playback(state: State<AppState>) -> Result<(), String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine.send(EngineCommand::Stop);
    Ok(())
}

/// Sets the tempo at the start of the song and the changes of tempo and time signature in it.
/// Returns the project if more than that had to change: see `Project::set_tempo`.
#[tauri::command]
fn set_tempo(state: State<AppState>, bpm: f32, changes: Vec<engine::TimeChange>) -> Result<Option<Project>, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if state.telemetry.record_phase() != RecordPhase::Off {
        return Err("The tempo can't change while recording".into());
    }
    if !bpm.is_finite() {
        return Err("The tempo must be a number".into());
    }
    let mut project = daw.project.clone();
    if project.set_tempo(bpm, changes) {
        daw.apply_project(project);
        update_channel_ids(&state, &daw.project);
        return Ok(Some(daw.project.clone()));
    }
    daw.project = project;
    let bpm = daw.project.bpm;
    daw.engine.send(EngineCommand::SetBpm(bpm));
    daw.sync_song();
    daw.refresh_samples();
    Ok(None)
}

#[tauri::command]
fn set_project_name(state: State<AppState>, name: String) -> Result<String, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        daw.project.name = trimmed.chars().take(80).collect();
    }
    Ok(daw.project.name.clone())
}

#[tauri::command]
fn set_swing(state: State<AppState>, swing: f32) -> Result<f32, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let clamped = swing.clamp(0.0, 0.45);
    daw.project.swing = clamped;
    daw.engine.send(EngineCommand::SetSwing(clamped));
    Ok(clamped)
}

#[tauri::command]
fn set_master_volume(state: State<AppState>, volume: f32) -> Result<f32, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let clamped = volume.clamp(0.0, 1.5);
    daw.project.master_volume = clamped;
    daw.engine.send(EngineCommand::SetMasterVolume(clamped));
    Ok(clamped)
}

#[tauri::command]
fn set_metronome(state: State<AppState>, enabled: bool) -> Result<bool, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.project.metronome = enabled;
    daw.engine.send(EngineCommand::SetMetronome(enabled));
    Ok(enabled)
}

#[tauri::command]
fn select_pattern(state: State<AppState>, index: usize) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if index < daw.project.patterns.len() {
        daw.project.active_pattern = index;
        daw.sync_active_pattern();
    }
    Ok(daw.project.clone())
}

#[tauri::command]
fn clone_active_pattern(state: State<AppState>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if daw.project.patterns.len() >= engine::MAX_PATTERNS {
        return Err(format!("A project can have {} patterns at most", engine::MAX_PATTERNS));
    }
    let mut cloned = daw.project.active_pattern().clone();
    let new_idx = daw.project.patterns.len();
    cloned.name = format!("Pattern {}", new_idx + 1);
    daw.project.patterns.push(cloned);
    daw.project.active_pattern = new_idx;
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

#[tauri::command]
fn set_pattern_steps(state: State<AppState>, num_steps: usize) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.project.active_pattern_mut().set_num_steps(num_steps);
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

#[tauri::command]
fn clear_active_pattern(state: State<AppState>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let pat = daw.project.active_pattern_mut();
    for track in &mut pat.tracks {
        for cell in &mut track.steps {
            cell.active = false;
        }
        track.notes.clear();
    }
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

#[tauri::command]
fn add_channel(
    state: State<AppState>,
    plugin_id: String,
    custom_name: Option<String>,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if plugin_id == SAMPLER_ID {
        return Err("Drop an audio file on the channel rack to create a sampler".into());
    }
    if let Some(file) = daw.vst_file(&plugin_id).cloned() {
        let project = add_vst_channel(&mut daw, file, custom_name)?;
        update_channel_ids(&state, &daw.project);
        return Ok(project);
    }
    let Some(entry) = daw.registry.find(&plugin_id) else {
        return Err(format!(
            "Plugin '{plugin_id}' is not loaded yet (VST2/VST3 audio hosting comes in Phase 2)."
        ));
    };
    let plugin_name = custom_name.unwrap_or_else(|| entry.metadata.name.clone());
    let id = daw.project.alloc_channel_id();
    let color = CHANNEL_PALETTE[(id as usize) % CHANNEL_PALETTE.len()];

    let params = daw.params_for_plugin(&plugin_id);
    let param_values: Vec<(u32, f32)> = params.iter().map(|p| (p.id, p.default_value)).collect();

    let ch = Channel {
        id,
        name: plugin_name,
        plugin_id,
        color,
        volume: 0.82,
        pan: 0.0,
        muted: false,
        solo: false,
        param_values,
        mixer_track: daw.project.free_mixer_track(),
        sample_path: None,
        stretch: None,
        slices: Vec::new(),
        frozen: None,
        plugin_path: None,
    };

    if let Some(init) = daw.instantiate_for_channel(&ch) {
        daw.engine.send(EngineCommand::AddChannel(init));
    }

    daw.project.channels.push(ch);
    for pat in &mut daw.project.patterns {
        pat.ensure_track(id);
    }
    daw.sync_active_pattern();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}


fn add_vst_channel(
    daw: &mut DawState,
    file: VstFile,
    custom_name: Option<String>,
) -> Result<Project, String> {
    let plugin_id = vst_id(&file);
    let id = daw.project.alloc_channel_id();
    let mut ch = Channel {
        id,
        name: custom_name.clone().unwrap_or_else(|| file.name.clone()),
        plugin_id: plugin_id.clone(),
        color: CHANNEL_PALETTE[(id as usize) % CHANNEL_PALETTE.len()],
        volume: 0.82,
        pan: 0.0,
        muted: false,
        solo: false,
        param_values: Vec::new(),
        mixer_track: daw.project.free_mixer_track(),
        sample_path: None,
        stretch: None,
        slices: Vec::new(),
        frozen: None,
        plugin_path: Some(file.path.to_string_lossy().into_owned()),
    };
    // Loaded here, on the main thread, before the audio thread ever sees it.
    let inst = daw.create_instance(&ch)?;
    let info = daw.vst_info.get(&plugin_id).cloned();
    if let Some(info) = &info {
        if !info.is_instrument {
            daw.release_editor(id);
            return Err(format!(
                "{} is an effect. Effects can't go on channels yet — mixer effect slots come next.",
                info.name
            ));
        }
        if custom_name.is_none() && !info.name.is_empty() {
            ch.name = info.name.clone();
        }
    }
    let params: Vec<ParamInfoDto> = inst.params().iter().map(ParamInfoDto::from).collect();
    ch.param_values = inst.params().iter().map(|p| (p.id, inst.get_param(p.id))).collect();
    daw.param_cache.insert(plugin_id, params);

    daw.engine.send(EngineCommand::AddChannel(AudioChannelInit {
        channel_id: ch.id,
        plugin: inst,
        volume: ch.volume,
        pan: ch.pan,
        muted: ch.muted,
        solo: ch.solo,
        mixer_track: ch.mixer_track,
    }));
    daw.project.channels.push(ch);
    for pat in &mut daw.project.patterns {
        pat.ensure_track(id);
    }
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

/// Built-in and DSPF plugins plus scanned VSTs, without rescanning disk. VST entries gain
/// names and parameters once they've been loaded.
#[tauri::command]
fn list_plugins(state: State<AppState>) -> Result<RescanResultDto, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    Ok(RescanResultDto {
        plugins: daw.plugin_descriptors(),
        discovered_vst: daw.vst_descriptors(),
        message: String::new(),
    })
}

/// Adds a sampler channel that plays `path` (wav, flac, mp3, ogg or aiff).
#[tauri::command]
fn add_sample_channel(
    state: State<AppState>,
    path: String,
    custom_name: Option<String>,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    // Decode first so a bad file is reported instead of creating a silent channel.
    daw.load_sample(&path)?;
    let name = custom_name.unwrap_or_else(|| {
        Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().replace('_', " "))
            .unwrap_or_else(|| "Sample".into())
    });
    let id = daw.project.alloc_channel_id();
    let color = CHANNEL_PALETTE[(id as usize) % CHANNEL_PALETTE.len()];
    let param_values = daw
        .params_for_plugin(SAMPLER_ID)
        .iter()
        .map(|p| (p.id, p.default_value))
        .collect();
    let ch = Channel {
        id,
        name,
        plugin_id: SAMPLER_ID.into(),
        color,
        volume: 0.82,
        pan: 0.0,
        muted: false,
        solo: false,
        param_values,
        mixer_track: daw.project.free_mixer_track(),
        sample_path: Some(path),
        stretch: None,
        slices: Vec::new(),
        frozen: None,
        plugin_path: None,
    };
    let init = daw
        .instantiate_for_channel(&ch)
        .ok_or("Could not create the sampler")?;
    daw.engine.send(EngineCommand::AddChannel(init));
    daw.project.channels.push(ch);
    for pat in &mut daw.project.patterns {
        pat.ensure_track(id);
    }
    daw.sync_active_pattern();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

/// Drops an audio sample directly onto the Arrangement: reuses or creates a sampler channel,
/// creates a dedicated clip pattern triggering the sample at unity pitch, and places it on `(track, bar)`.
#[tauri::command]
fn drop_sample_to_arrangement(
    state: State<AppState>,
    path: String,
    custom_name: Option<String>,
    track: u32,
    bar: f64,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let sample = daw.load_sample(&path)?;
    let clean_name = custom_name
        .map(|s| {
            Path::new(&s)
                .file_stem()
                .map(|st| st.to_string_lossy().replace('_', " "))
                .unwrap_or(s)
        })
        .unwrap_or_else(|| {
            Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().replace('_', " "))
                .unwrap_or_else(|| "Sample".into())
        });

    let channel_id = if let Some(existing) = daw
        .project
        .channels
        .iter()
        .find(|c| c.sample_path.as_deref() == Some(path.as_str()) && c.slices.is_empty())
    {
        existing.id
    } else {
        let id = daw.project.alloc_channel_id();
        let color = CHANNEL_PALETTE[(id as usize) % CHANNEL_PALETTE.len()];
        let param_values = daw
            .params_for_plugin(SAMPLER_ID)
            .iter()
            .map(|p| (p.id, p.default_value))
            .collect();
        let ch = Channel {
            id,
            name: clean_name.clone(),
            plugin_id: SAMPLER_ID.into(),
            color,
            volume: 0.85,
            pan: 0.0,
            muted: false,
            solo: false,
            param_values,
            mixer_track: daw.project.free_mixer_track(),
            sample_path: Some(path.clone()),
            stretch: None,
            slices: Vec::new(),
            frozen: None,
            plugin_path: None,
        };
        let init = daw
            .instantiate_for_channel(&ch)
            .ok_or("Could not create the sampler")?;
        daw.engine.send(EngineCommand::AddChannel(init));
        daw.project.channels.push(ch);
        for pat in &mut daw.project.patterns {
            pat.ensure_track(id);
        }
        id
    };

    // A channel that was there before may play the file stretched.
    let bpm = daw.project.bpm;
    let ratio = daw.project.channels.iter().find(|c| c.id == channel_id).map_or(1.0, |c| c.stretch_ratio(bpm));
    let dur_sec = sample.len() as f32 / sample.sample_rate.max(1.0) * ratio as f32;
    let steps_per_sec = (daw.project.bpm.clamp(40.0, 260.0) / 60.0) * 4.0;
    let note_steps = (dur_sec * steps_per_sec).max(1.0);
    let clip_bars = (note_steps as f64 / 16.0).ceil().max(1.0);
    let pat_steps = ((clip_bars as usize) * 16).clamp(16, 64);

    // Reuse an existing single-shot clip pattern for this exact sample if one already exists.
    let pat_idx = if let Some(idx) = daw.project.patterns.iter().position(|p| {
        p.name == clean_name
            && p.tracks
                .iter()
                .filter(|t| !t.notes.is_empty() || t.steps.iter().any(|s| s.active))
                .count()
                == 1
            && p.track(channel_id).map(|t| t.notes.len() == 1).unwrap_or(false)
    }) {
        idx
    } else {
        let ids: Vec<u32> = daw.project.channels.iter().map(|c| c.id).collect();
        let mut pat = Pattern::new(clean_name.clone(), pat_steps, &ids);
        let note_id = daw.project.alloc_note_id();
        pat.ensure_track(channel_id).notes.push(PianoNote {
            id: note_id,
            pitch: 60,
            start_step: 0.0,
            duration_steps: note_steps.max(2.0),
            velocity: 0.9,
        });
        daw.project.patterns.push(pat);
        daw.project.patterns.len() - 1
    };

    let clip_id = daw.project.arrangement.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    daw.project.arrangement.push(ArrangementClip {
        id: clip_id,
        track,
        bar: bar.max(0.0),
        pattern: pat_idx,
        length_bars: clip_bars,
        muted: false, offset_bars: 0.0,
        fade_in_bars: 0.0,
        fade_out_bars: 0.0,
    });

    daw.sync_active_pattern();
    daw.sync_song();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}


/// Drops a built-in pack sound/instrument onto the Arrangement as a 1-bar trigger clip.
#[tauri::command]
fn drop_plugin_to_arrangement(
    state: State<AppState>,
    plugin_id: String,
    custom_name: Option<String>,
    track: u32,
    bar: f64,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let Some(entry) = daw.registry.find(&plugin_id) else {
        return Err(format!("Plugin '{plugin_id}' is not loaded."));
    };
    let clean_name = custom_name.unwrap_or_else(|| entry.metadata.name.clone());

    let channel_id = if let Some(existing) = daw
        .project
        .channels
        .iter()
        .find(|c| c.plugin_id == plugin_id && c.name == clean_name)
    {
        existing.id
    } else {
        let id = daw.project.alloc_channel_id();
        let color = CHANNEL_PALETTE[(id as usize) % CHANNEL_PALETTE.len()];
        let params = daw.params_for_plugin(&plugin_id);
        let param_values: Vec<(u32, f32)> = params.iter().map(|p| (p.id, p.default_value)).collect();
        let ch = Channel {
            id,
            name: clean_name.clone(),
            plugin_id,
            color,
            volume: 0.82,
            pan: 0.0,
            muted: false,
            solo: false,
            param_values,
            mixer_track: daw.project.free_mixer_track(),
            sample_path: None,
            stretch: None,
            slices: Vec::new(),
            frozen: None,
            plugin_path: None,
        };
        if let Some(init) = daw.instantiate_for_channel(&ch) {
            daw.engine.send(EngineCommand::AddChannel(init));
        }
        daw.project.channels.push(ch);
        for pat in &mut daw.project.patterns {
            pat.ensure_track(id);
        }
        id
    };

    let pat_idx = if let Some(idx) = daw.project.patterns.iter().position(|p| {
        p.name == clean_name
            && p.track(channel_id).map(|t| t.notes.len() == 1).unwrap_or(false)
    }) {
        idx
    } else {
        let ids: Vec<u32> = daw.project.channels.iter().map(|c| c.id).collect();
        let mut pat = Pattern::new(clean_name.clone(), 16, &ids);
        let note_id = daw.project.alloc_note_id();
        pat.ensure_track(channel_id).notes.push(PianoNote {
            id: note_id,
            pitch: 60,
            start_step: 0.0,
            duration_steps: 4.0,
            velocity: 0.9,
        });
        daw.project.patterns.push(pat);
        daw.project.patterns.len() - 1
    };

    let clip_id = daw.project.arrangement.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    daw.project.arrangement.push(ArrangementClip {
        id: clip_id,
        track,
        bar: bar.max(0.0),
        pattern: pat_idx,
        length_bars: 1.0,
        muted: false, offset_bars: 0.0,
        fade_in_bars: 0.0,
        fade_out_bars: 0.0,
    });

    daw.sync_active_pattern();
    daw.sync_song();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

/// Replaces an existing channel's sound with an audio sample while keeping its id, mix,
/// mixer routing, and all step-sequencer & piano-roll notes across every pattern.
#[tauri::command]
fn replace_channel_sample(
    state: State<AppState>,
    channel_id: u32,
    path: String,
    custom_name: Option<String>,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.load_sample(&path)?;
    let clean_name = custom_name
        .map(|s| {
            Path::new(&s)
                .file_stem()
                .map(|st| st.to_string_lossy().replace('_', " "))
                .unwrap_or(s)
        })
        .unwrap_or_else(|| {
            Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().replace('_', " "))
                .unwrap_or_else(|| "Sample".into())
        });
    let param_values = daw
        .params_for_plugin(SAMPLER_ID)
        .iter()
        .map(|p| (p.id, p.default_value))
        .collect();

    let Some(idx) = daw.project.channels.iter().position(|c| c.id == channel_id) else {
        return Err(format!("Channel {channel_id} not found"));
    };
    daw.release_editor(channel_id);
    if daw.project.is_frozen(&daw.project.channels[idx]) {
        return Err(format!("Unfreeze {} first", daw.project.channels[idx].name));
    }
    let mut updated = daw.project.channels[idx].clone();
    updated.name = clean_name;
    updated.plugin_id = SAMPLER_ID.into();
    updated.sample_path = Some(path);
    updated.stretch = None;
    updated.slices = Vec::new();
    updated.plugin_path = None;
    updated.param_values = param_values;

    let init = daw
        .instantiate_for_channel(&updated)
        .ok_or("Could not create the sampler")?;
    daw.engine.send(EngineCommand::RemoveChannel(channel_id));
    daw.engine.send(EngineCommand::AddChannel(init));
    daw.project.channels[idx] = updated;
    daw.sync_active_pattern();
    daw.sync_song();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

/// Replaces an existing channel's sound with a built-in/DSPF/VST plugin while keeping its id,
/// mix, mixer routing, and all step-sequencer & piano-roll notes across every pattern.
#[tauri::command]
fn replace_channel_plugin(
    state: State<AppState>,
    channel_id: u32,
    plugin_id: String,
    custom_name: Option<String>,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let Some(idx) = daw.project.channels.iter().position(|c| c.id == channel_id) else {
        return Err(format!("Channel {channel_id} not found"));
    };

    if daw.project.is_frozen(&daw.project.channels[idx]) {
        return Err(format!("Unfreeze {} first", daw.project.channels[idx].name));
    }
    let mut updated = daw.project.channels[idx].clone();
    updated.sample_path = None;
    updated.stretch = None;
    updated.slices = Vec::new();

    if plugin_id.starts_with("ext.") {
        let Some(file) = daw
            .vst_files
            .iter()
            .find(|f| vst_id(f) == plugin_id)
            .cloned()
        else {
            return Err(format!("VST plugin '{plugin_id}' not found"));
        };
        updated.plugin_id = plugin_id.clone();
        updated.plugin_path = Some(file.path.to_string_lossy().into_owned());
        updated.name = custom_name.clone().unwrap_or_else(|| file.name.clone());
        daw.release_editor(channel_id);
        let inst = daw.create_instance(&updated)?;
        let info = daw.vst_info.get(&plugin_id).cloned();
        if let Some(info) = &info {
            if !info.is_instrument {
                daw.release_editor(channel_id);
                return Err(format!("{} is an effect and can't replace an instrument channel.", info.name));
            }
            if custom_name.is_none() && !info.name.is_empty() {
                updated.name = info.name.clone();
            }
        }
        let params: Vec<ParamInfoDto> = inst.params().iter().map(ParamInfoDto::from).collect();
        updated.param_values = inst.params().iter().map(|p| (p.id, inst.get_param(p.id))).collect();
        daw.param_cache.insert(plugin_id, params);
        daw.engine.send(EngineCommand::RemoveChannel(channel_id));
        daw.engine.send(EngineCommand::AddChannel(AudioChannelInit {
            channel_id: updated.id,
            plugin: inst,
            volume: updated.volume,
            pan: updated.pan,
            muted: updated.muted,
            solo: updated.solo,
            mixer_track: updated.mixer_track,
        }));
    } else {
        let Some(entry) = daw.registry.find(&plugin_id) else {
            return Err(format!("Plugin '{plugin_id}' is not loaded."));
        };
        updated.name = custom_name.unwrap_or_else(|| entry.metadata.name.clone());
        updated.plugin_id = plugin_id.clone();
        updated.plugin_path = None;
        let params = daw.params_for_plugin(&plugin_id);
        updated.param_values = params.iter().map(|p| (p.id, p.default_value)).collect();
        daw.release_editor(channel_id);
        let init = daw
            .instantiate_for_channel(&updated)
            .ok_or("Could not instantiate plugin")?;
        daw.engine.send(EngineCommand::RemoveChannel(channel_id));
        daw.engine.send(EngineCommand::AddChannel(init));
    }

    daw.project.channels[idx] = updated;
    daw.sync_active_pattern();
    daw.sync_song();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

/// Duplicates channels: each copy lands right after its source with the same sound (for VSTs
/// a copy of the plugin's current state), mix, routing, and steps and notes in every pattern.
#[tauri::command]
fn duplicate_channels(state: State<AppState>, channel_ids: Vec<u32>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    for src_id in channel_ids {
        let Some(src) = daw.project.channels.iter().find(|c| c.id == src_id).cloned() else {
            continue;
        };
        let id = daw.project.alloc_channel_id();
        let name = unique_channel_name(&daw.project, &src.name);
        let ch = Channel { id, name, frozen: None, ..src.clone() };

        let Some(init) = daw.instantiate_for_channel(&ch) else {
            return Err(format!("Could not copy {}: its plugin failed to load", src.name));
        };
        // A VST copy starts from the source's current sound, not the plugin's default preset.
        if let (Some(from), Some(to)) = (daw.editors.get(&src.id), daw.editors.get(&id)) {
            if let Some(st) = from.get_state() {
                to.set_state(&st);
            }
        }
        daw.engine.send(EngineCommand::AddChannel(init));

        let pos = daw
            .project
            .channels
            .iter()
            .position(|c| c.id == src.id)
            .map_or(daw.project.channels.len(), |p| p + 1);
        daw.project.channels.insert(pos, ch);

        let mut next_note = daw.project.next_note_id;
        for pat in &mut daw.project.patterns {
            let copy = pat.track(src.id).cloned();
            let track = pat.ensure_track(id);
            if let Some(copy) = copy {
                track.steps = copy.steps;
                track.notes = copy
                    .notes
                    .into_iter()
                    .map(|mut n| {
                        n.id = next_note;
                        next_note += 1;
                        n
                    })
                    .collect();
            }
        }
        daw.project.next_note_id = next_note;
    }
    daw.sync_active_pattern();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}


/// "Kick" -> "Kick 2", "Kick 2" -> "Kick 3", skipping names already taken.
fn unique_channel_name(project: &Project, name: &str) -> String {
    let base = match name.rsplit_once(' ') {
        Some((head, tail)) if tail.parse::<u32>().is_ok() => head,
        _ => name,
    };
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|candidate| !project.channels.iter().any(|c| &c.name == candidate))
        .unwrap_or_else(|| name.to_string())
}

#[tauri::command]
fn remove_channel(state: State<AppState>, channel_id: u32) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if daw.project.channels.len() <= 1 {
        return Err("Cannot remove the last channel".into());
    }
    // Without its recording a frozen instrument plays itself again.
    if daw.project.frozen_behind(channel_id).is_some() {
        daw.unfreeze(channel_id)?;
        update_channel_ids(&state, &daw.project);
        return Ok(daw.project.clone());
    }
    daw.release_editor(channel_id);
    daw.project.channels.retain(|c| c.id != channel_id);
    for pat in &mut daw.project.patterns {
        pat.tracks.retain(|t| t.channel_id != channel_id);
    }
    daw.engine.send(EngineCommand::RemoveChannel(channel_id));
    daw.sync_active_pattern();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}


#[tauri::command]
fn set_channel_mix(
    state: State<AppState>,
    channel_id: u32,
    volume: f32,
    pan: f32,
    muted: bool,
    solo: bool,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let updated = if let Some(ch) = daw.project.channels.iter_mut().find(|c| c.id == channel_id) {
        ch.volume = volume.clamp(0.0, 1.5);
        ch.pan = pan.clamp(-1.0, 1.0);
        ch.muted = muted;
        ch.solo = solo;
        Some((ch.volume, ch.pan, ch.muted, ch.solo))
    } else {
        None
    };
    if let Some((volume, pan, muted, solo)) = updated {
        daw.engine.send(EngineCommand::SetChannelMix {
            channel_id,
            volume,
            pan,
            muted,
            solo,
        });
    }
    Ok(())
}

/// Route a channel to mixer insert `mixer_track` (1-based), or straight to master with `None`.
#[tauri::command]
fn set_channel_route(
    state: State<AppState>,
    channel_id: u32,
    mixer_track: Option<u32>,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if let Some(t) = mixer_track {
        if t == 0 || t as usize > MIXER_INSERTS {
            return Err(format!("Mixer track must be 1–{MIXER_INSERTS}"));
        }
    }
    let ch = daw
        .project
        .channels
        .iter_mut()
        .find(|c| c.id == channel_id)
        .ok_or("No such channel")?;
    ch.mixer_track = mixer_track;
    daw.engine.send(EngineCommand::SetChannelRoute {
        channel_id,
        mixer_track,
    });
    Ok(daw.project.clone())
}

/// Set a mixer insert's fader, pan, mute and solo. `track` is 1-based.
#[tauri::command]
fn set_insert_mix(
    state: State<AppState>,
    track: usize,
    volume: f32,
    pan: f32,
    muted: bool,
    solo: bool,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if track == 0 || track > MIXER_INSERTS {
        return Err(format!("Mixer track must be 1–{MIXER_INSERTS}"));
    }
    let insert = &mut daw.project.mixer[track - 1];
    insert.volume = volume.clamp(0.0, 1.5);
    insert.pan = pan.clamp(-1.0, 1.0);
    insert.muted = muted;
    insert.solo = solo;
    let insert = insert.clone();
    daw.engine.send(EngineCommand::SetInsertMix {
        index: track - 1,
        insert,
    });
    Ok(())
}

fn fx_slot_mut(project: &mut Project, bus: usize, slot: usize) -> Result<&mut Option<EffectSlot>, String> {
    if slot >= FX_SLOTS {
        return Err(format!("Effect slot must be 0..{FX_SLOTS}"));
    }
    if bus == 0 {
        project.master_effects.resize(FX_SLOTS, None);
        Ok(&mut project.master_effects[slot])
    } else if bus <= MIXER_INSERTS {
        let ins = &mut project.mixer[bus - 1];
        ins.effects.resize(FX_SLOTS, None);
        Ok(&mut ins.effects[slot])
    } else {
        Err(format!("Mixer bus must be 0 (Master) or 1–{MIXER_INSERTS}"))
    }
}

/// Load, replace, or remove an effect in a mixer insert (`bus = 1..=16`) or Master (`bus = 0`) slot.
#[tauri::command]
fn set_fx_slot(
    state: State<AppState>,
    bus: usize,
    slot: usize,
    plugin_id: Option<String>,
    custom_name: Option<String>,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if slot >= FX_SLOTS || bus > MIXER_INSERTS {
        return Err("Invalid mixer bus or FX slot".into());
    }
    daw.release_fx_editor(bus, slot);

    let Some(pid) = plugin_id else {
        *fx_slot_mut(&mut daw.project, bus, slot)? = None;
        daw.engine.send(EngineCommand::SetFxSlot {
            bus,
            slot,
            plugin: None,
            enabled: false,
            mix: 1.0,
        });
        daw.sync_routing();
        return Ok(daw.project.clone());
    };

    let mut fx = if pid.starts_with("ext.") {
        let Some(file) = daw.vst_files.iter().find(|f| vst_id(f) == pid).cloned() else {
            return Err(format!("VST effect '{pid}' not found"));
        };
        EffectSlot {
            plugin_id: pid.clone(),
            name: custom_name.clone().unwrap_or_else(|| file.name.clone()),
            enabled: true,
            param_values: Vec::new(),
            plugin_path: Some(file.path.to_string_lossy().into_owned()),
            mix: 1.0,
            sidechain: None,
        }
    } else {
        let Some(default_name) = daw.registry.find(&pid).map(|e| e.metadata.name.clone()) else {
            return Err(format!("Effect '{pid}' not found"));
        };
        let params = daw.params_for_plugin(&pid);
        EffectSlot {
            plugin_id: pid.clone(),
            name: custom_name.clone().unwrap_or(default_name),
            enabled: true,
            param_values: params.iter().map(|p| (p.id, p.default_value)).collect(),
            plugin_path: None,
            mix: 1.0,
            sidechain: None,
        }
    };

    let inst = daw.instantiate_fx(bus, slot, &fx)?;
    if pid.starts_with("ext.") {
        if let Some(info) = daw.vst_info.get(&pid) {
            if custom_name.is_none() && !info.name.is_empty() {
                fx.name = info.name.clone();
            }
        }
        fx.param_values = inst.params().iter().map(|p| (p.id, inst.get_param(p.id))).collect();
    }

    *fx_slot_mut(&mut daw.project, bus, slot)? = Some(fx);
    daw.engine.send(EngineCommand::SetFxSlot {
        bus,
        slot,
        plugin: Some(inst),
        enabled: true,
        mix: 1.0,
    });
    daw.sync_routing();
    Ok(daw.project.clone())
}

/// How much of an effect is heard, 0 (untouched signal) to 1 (the effect alone).
#[tauri::command]
fn set_fx_mix(state: State<AppState>, bus: usize, slot: usize, mix: f32) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let mix = mix.clamp(0.0, 1.0);
    if let Some(fx) = fx_slot_mut(&mut daw.project, bus, slot)?.as_mut() {
        fx.mix = mix;
        daw.engine.send(EngineCommand::SetFxMix { bus, slot, mix });
    }
    Ok(())
}

#[tauri::command]
fn set_fx_enabled(
    state: State<AppState>,
    bus: usize,
    slot: usize,
    enabled: bool,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if let Some(fx) = fx_slot_mut(&mut daw.project, bus, slot)?.as_mut() {
        fx.enabled = enabled;
        daw.engine.send(EngineCommand::SetFxEnabled { bus, slot, enabled });
    }
    Ok(daw.project.clone())
}

#[tauri::command]
fn set_fx_param(
    state: State<AppState>,
    bus: usize,
    slot: usize,
    param_id: u32,
    value: f32,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if let Some(fx) = fx_slot_mut(&mut daw.project, bus, slot)?.as_mut() {
        fx.set_param_value(param_id, value);
    }
    daw.engine.send(EngineCommand::SetFxParam {
        bus,
        slot,
        param_id,
        value,
    });
    Ok(())
}

#[tauri::command]
fn move_fx_slot(
    state: State<AppState>,
    bus: usize,
    from: usize,
    to: usize,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if from >= FX_SLOTS || to >= FX_SLOTS || bus > MIXER_INSERTS || from == to {
        return Ok(daw.project.clone());
    }
    if bus == 0 {
        daw.project.master_effects.resize(FX_SLOTS, None);
        daw.project.master_effects.swap(from, to);
    } else {
        daw.project.mixer[bus - 1].effects.resize(FX_SLOTS, None);
        daw.project.mixer[bus - 1].effects.swap(from, to);
    }
    // Keep VST editor handles aligned with their swapped slots.
    let e_from = daw.fx_editors.remove(&(bus, from));
    let e_to = daw.fx_editors.remove(&(bus, to));
    if let Some(e) = e_from {
        daw.fx_editors.insert((bus, to), e);
    }
    if let Some(e) = e_to {
        daw.fx_editors.insert((bus, from), e);
    }
    let w_from = daw.fx_editor_windows.remove(&(bus, from));
    let w_to = daw.fx_editor_windows.remove(&(bus, to));
    if let Some(w) = w_from {
        daw.fx_editor_windows.insert((bus, to), w);
    }
    if let Some(w) = w_to {
        daw.fx_editor_windows.insert((bus, from), w);
    }
    daw.engine.send(EngineCommand::MoveFxSlot { bus, from, to });
    daw.sync_routing();
    Ok(daw.project.clone())
}

/// Opens (or brings to front) the native GUI editor window for a VST effect slot.
#[tauri::command]
fn open_fx_editor(
    window: tauri::WebviewWindow,
    state: State<AppState>,
    bus: usize,
    slot: usize,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if let Some(win) = daw.fx_editor_windows.get(&(bus, slot)) {
        if win.is_open() {
            win.focus();
            return Ok(());
        }
    }
    let fx_name = fx_slot_mut(&mut daw.project, bus, slot)?
        .as_ref()
        .map(|f| f.name.clone())
        .ok_or("Empty FX slot")?;
    let bus_label = if bus == 0 {
        "Master".to_string()
    } else {
        format!("Insert {bus}")
    };
    let title = format!("{fx_name} — {bus_label} (Slot {})", slot + 1);
    let editor = daw
        .fx_editors
        .get(&(bus, slot))
        .ok_or("This effect has no native VST window")?;

    #[cfg(windows)]
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    #[cfg(not(windows))]
    let owner = {
        let _ = &window;
        0
    };
    let win = editor.open_editor(&title, owner, 0)?;
    daw.fx_editor_windows.insert((bus, slot), win);
    Ok(())
}

#[tauri::command]
fn set_channel_param(
    state: State<AppState>,
    channel_id: u32,
    param_id: u32,
    value: f32,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if let Some(ch) = daw.project.channels.iter_mut().find(|c| c.id == channel_id) {
        ch.set_param_value(param_id, value);
        daw.engine.send(EngineCommand::SetChannelParam {
            channel_id,
            param_id,
            value,
        });
        // Keep an open plugin editor showing the same value.
        if let Some(editor) = daw.editors.get(&channel_id) {
            editor.set_param(param_id, value);
        }
    }
    Ok(())
}

/// Stores the playlist and rebuilds song-mode playback from it.
#[tauri::command]
fn set_arrangement(
    state: State<AppState>,
    arrangement: Vec<ArrangementClip>,
    muted_tracks: Vec<u32>,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.project.arrangement = arrangement;
    daw.project.muted_tracks = muted_tracks;
    daw.sync_song();
    Ok(())
}

/// Stores the automation curves and rebuilds song-mode playback from them.
#[tauri::command]
fn set_automation(state: State<AppState>, automation: Vec<AutomationClip>) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.project.automation = automation;
    daw.sync_song();
    Ok(())
}

#[tauri::command]
fn set_midi_controls(state: State<AppState>, controls: Vec<engine::MidiControl>) -> Result<(), String> {
    state.daw.lock().map_err(|e| e.to_string())?.project.midi_controls = controls;
    Ok(())
}

/// Stores the named parts of the song. They change nothing in the sound.
#[tauri::command]
fn set_markers(state: State<AppState>, markers: Vec<engine::SongMarker>) -> Result<(), String> {
    state.daw.lock().map_err(|e| e.to_string())?.project.markers = markers;
    Ok(())
}

/// Song mode plays the arrangement; pattern mode loops the current pattern.
#[tauri::command]
fn set_song_mode(state: State<AppState>, song: bool) -> Result<(), String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine.send(EngineCommand::SetSongMode(song));
    Ok(())
}

/// Moves the playhead, in steps (16ths).
#[tauri::command]
fn set_position(state: State<AppState>, step: f64) -> Result<(), String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine.send(EngineCommand::SetPosition(step));
    Ok(())
}

/// The plugin instances an offline render needs.
struct RenderGraph {
    channels: Vec<RenderChannel>,
    insert_fx: Vec<Vec<RenderFxSlot>>,
    master_fx: Vec<RenderFxSlot>,
}

/// Which mixer effect chains a render builds.
enum FxScope {
    /// Every insert chain and the master chain.
    All,
    /// Only these inserts (1-based); no master effects.
    Inserts(Vec<usize>),
}

#[derive(Debug, Deserialize)]
struct ExportOptionsDto {
    /// "wav" or "mp3".
    format: String,
    /// WAV bit depth: 16, 24, or 32 (float).
    bits: Option<u16>,
    /// MP3 bitrate.
    kbps: Option<u16>,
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

/// Asks where to save, then renders the arrangement in the background. Progress arrives as
/// `export-progress` (0..1) events, then `export-done` or `export-failed`. Returns the chosen
/// path, or `None` if the dialog was cancelled.
#[tauri::command]
fn export_song(
    app: tauri::AppHandle,
    state: State<AppState>,
    options: ExportOptionsDto,
) -> Result<Option<String>, String> {
    let (format, ext, label) = match options.format.as_str() {
        "mp3" => (ExportFormat::Mp3 { kbps: options.kbps.unwrap_or(320) }, "mp3", "MP3 audio"),
        _ => (ExportFormat::Wav { bits: options.bits.unwrap_or(24) }, "wav", "WAV audio"),
    };
    let file_name = {
        let daw = state.daw.lock().map_err(|e| e.to_string())?;
        if daw.exporting {
            return Err("An export is already running".into());
        }
        if SongSchedule::build(&daw.project).length_steps <= 0.0 {
            return Err("The arrangement is empty: place some patterns on the playlist first".into());
        }
        let stem: String = daw
            .project
            .name
            .chars()
            .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
            .collect();
        format!("{}.{ext}", stem.trim())
    };
    // The lock is released while the dialog is open.
    let Some(path) = rfd::FileDialog::new()
        .set_title("Export song")
        .add_filter(label, &[ext])
        .set_file_name(&file_name)
        .save_file()
    else {
        return Ok(None);
    };

    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let sample_rate = options
        .sample_rate
        .filter(|sr| (22_050..=192_000).contains(sr))
        .unwrap_or(daw.engine.sample_rate() as u32) as f32;
    let project = daw.project.clone();
    let RenderGraph { mut channels, mut insert_fx, mut master_fx } =
        daw.build_render_graph(&project, sample_rate, None, FxScope::All);
    daw.exporting = true;
    let cancel = Arc::clone(&daw.export_cancel);
    cancel.store(false, Ordering::Relaxed);
    drop(daw);

    let shown = path.display().to_string();
    std::thread::Builder::new()
        .name("depeche-export".into())
        .spawn(move || {
            let mut last = -1.0f32;
            let result = engine::render_song_with_fx(
                &project,
                &mut channels,
                &mut insert_fx,
                &mut master_fx,
                sample_rate,
                |p| {
                    if p - last >= 0.01 || p >= 1.0 {
                        last = p;
                        let _ = app.emit("export-progress", p);
                    }
                    !cancel.load(Ordering::Relaxed)
                },
            )
            .and_then(|audio| {
                engine::write_audio(&path, &audio, format)?;
                let loud = engine::measure_loudness(&audio.left, &audio.right, audio.sample_rate);
                Ok((audio.left.len() as f32 / audio.sample_rate as f32, loud))
            });
            // Plugin instances are torn down on the main thread, like the live ones.
            let _ = app.run_on_main_thread(move || {
                drop(channels);
                drop(insert_fx);
                drop(master_fx);
            });
            if let Ok(mut daw) = app.state::<AppState>().daw.lock() {
                daw.exporting = false;
            }
            match result {
                Ok((seconds, loud)) => {
                    let _ = app.emit(
                        "export-done",
                        ExportDoneDto {
                            path: path.display().to_string(),
                            seconds,
                            files: None,
                            lufs: loud.integrated,
                            peak_db: loud.sample_peak_db.is_finite().then_some(loud.sample_peak_db),
                        },
                    );
                }
                Err(err) => {
                    let _ = std::fs::remove_file(&path);
                    let _ = app.emit("export-failed", err);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Some(shown))
}

#[derive(Debug, Deserialize)]
struct StemOptionsDto {
    /// WAV bit depth: 16, 24, or 32 (float).
    bits: Option<u16>,
    sample_rate: Option<u32>,
}

/// Asks for a folder, then renders one WAV per mixer track into `<project> - stems` inside it.
/// Same events as `export_song`; `export-done` carries the number of files. Returns the folder
/// the stems go to, or `None` if the dialog was cancelled.
#[tauri::command]
fn export_stems(
    app: tauri::AppHandle,
    state: State<AppState>,
    options: StemOptionsDto,
) -> Result<Option<String>, String> {
    let (project_name, groups) = {
        let daw = state.daw.lock().map_err(|e| e.to_string())?;
        if daw.exporting {
            return Err("An export is already running".into());
        }
        if SongSchedule::build(&daw.project).length_steps <= 0.0 {
            return Err("The arrangement is empty: place some patterns on the playlist first".into());
        }
        let groups = engine::stem_groups(&daw.project);
        if groups.is_empty() {
            return Err("No instrument plays in the arrangement, so there is nothing to export".into());
        }
        (daw.project.name.clone(), groups)
    };
    let Some(parent) = rfd::FileDialog::new().set_title("Export stems to…").pick_folder() else {
        return Ok(None);
    };
    let clean: String = project_name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let dir = parent.join(format!("{} - stems", clean.trim()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;

    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let sample_rate = options
        .sample_rate
        .filter(|sr| (22_050..=192_000).contains(sr))
        .unwrap_or(daw.engine.sample_rate() as u32) as f32;
    let bits = options.bits.unwrap_or(24);
    let project = daw.project.clone();
    let length = engine::stem_length_samples(&project, sample_rate as u32);

    // Every stem gets its own project (only its instruments heard) and its own plugin instances.
    let mut jobs = Vec::with_capacity(groups.len());
    for (i, group) in groups.iter().enumerate() {
        let stem = engine::stem_project(&project, group);
        let needs = engine::stem_needs(&project, group);
        let fx = FxScope::Inserts(needs.inserts);
        let graph = daw.build_render_graph(&stem, sample_rate, Some(&needs.channel_ids), fx);
        let file = dir.join(format!("{}.wav", engine::stem_file_stem(i, group)));
        jobs.push((stem, graph, file));
    }
    daw.exporting = true;
    let cancel = Arc::clone(&daw.export_cancel);
    cancel.store(false, Ordering::Relaxed);
    drop(daw);

    let shown = dir.display().to_string();
    std::thread::Builder::new()
        .name("ghostnote-stems".into())
        .spawn(move || {
            let total = jobs.len();
            let mut written: Vec<PathBuf> = Vec::new();
            let mut seconds = 0.0f32;
            let mut last = -1.0f32;
            let mut result: Result<(), String> = Ok(());
            for (i, (stem, graph, file)) in jobs.iter_mut().enumerate() {
                let RenderGraph { channels, insert_fx, master_fx } = graph;
                let rendered = engine::render_song_with_fx(stem, channels, insert_fx, master_fx, sample_rate, |p| {
                    let overall = (i as f32 + p) / total as f32;
                    if overall - last >= 0.01 || overall >= 1.0 {
                        last = overall;
                        let _ = app.emit("export-progress", overall);
                    }
                    !cancel.load(Ordering::Relaxed)
                });
                let step = rendered.and_then(|mut audio| {
                    engine::conform_length(&mut audio, length);
                    seconds = audio.left.len() as f32 / audio.sample_rate as f32;
                    engine::write_audio(file, &audio, ExportFormat::Wav { bits })
                });
                match step {
                    Ok(()) => written.push(file.clone()),
                    Err(err) => {
                        result = Err(err);
                        break;
                    }
                }
            }
            // Plugin instances are torn down on the main thread, like the live ones.
            let _ = app.run_on_main_thread(move || drop(jobs));
            if let Ok(mut daw) = app.state::<AppState>().daw.lock() {
                daw.exporting = false;
            }
            match result {
                Ok(()) => {
                    let _ = app.emit(
                        "export-done",
                        ExportDoneDto { path: dir.display().to_string(), seconds, files: Some(written.len()), lufs: None, peak_db: None },
                    );
                }
                Err(err) => {
                    for f in &written {
                        let _ = std::fs::remove_file(f);
                    }
                    let _ = std::fs::remove_dir(&dir);
                    let _ = app.emit("export-failed", err);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Some(shown))
}

/// Writes the song (or just the active pattern) as a Standard MIDI File the user picks the
/// place for. Returns the path, or `None` if the dialog was cancelled.
#[tauri::command]
fn export_midi(state: State<AppState>, pattern_only: bool) -> Result<Option<String>, String> {
    let (name, bytes) = {
        let daw = state.daw.lock().map_err(|e| e.to_string())?;
        let bytes = if pattern_only {
            engine::midi::write_pattern(&daw.project, daw.project.active_pattern)?
        } else {
            engine::midi::write_song(&daw.project)?
        };
        let stem = if pattern_only {
            format!("{} - {}", daw.project.name, daw.project.active_pattern().name)
        } else {
            daw.project.name.clone()
        };
        (stem, bytes)
    };
    let clean: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let Some(path) = rfd::FileDialog::new()
        .set_title("Export MIDI")
        .add_filter("MIDI file", &["mid"])
        .set_file_name(format!("{}.mid", clean.trim()))
        .save_file()
    else {
        return Ok(None);
    };
    std::fs::write(&path, bytes).map_err(|e| format!("Save failed: {e}"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[derive(Serialize)]
struct MidiImportDto {
    project: Project,
    /// The new pattern's index.
    pattern: usize,
    /// Instruments created.
    channels: usize,
    warnings: Vec<String>,
}

/// Asks for a `.mid` file and adds it as a new pattern (placed after the song), creating a
/// synth for each melodic track and drum instruments for the drum channel.
#[tauri::command]
fn import_midi(state: State<AppState>) -> Result<Option<MidiImportDto>, String> {
    let Some(path) = rfd::FileDialog::new().set_title("Import MIDI").add_filter("MIDI file", &["mid", "midi"]).pick_file() else {
        return Ok(None);
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("Read failed: {e}"))?;
    let file = engine::midi::parse(&bytes)?;
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "MIDI".into());
    let plan = engine::midi::plan_import(&file, &name);
    if plan.channels.is_empty() {
        return Err(plan.warnings.first().cloned().unwrap_or_else(|| "The file has no notes".into()));
    }
    {
        let daw = state.daw.lock().map_err(|e| e.to_string())?;
        if daw.project.patterns.len() >= engine::MAX_PATTERNS {
            return Err(format!("The project already has {} patterns; delete one first", engine::MAX_PATTERNS));
        }
    }
    let mut ids = Vec::with_capacity(plan.channels.len());
    for planned in &plan.channels {
        let project = add_channel(state.clone(), planned.plugin_id.clone(), Some(planned.name.clone()))?;
        let id = project.channels.last().map(|c| c.id).ok_or("The instrument could not be created")?;
        for (param, value) in &planned.params {
            set_channel_param(state.clone(), id, *param, *value)?;
        }
        ids.push(id);
    }
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let index = engine::midi::apply_import(&mut daw.project, &plan, &ids)?;
    daw.project.active_pattern = index;
    if plan.bpm.is_some() || !plan.changes.is_empty() {
        let bpm = daw.project.bpm;
        daw.engine.send(EngineCommand::SetBpm(bpm));
        daw.refresh_samples();
    }
    daw.sync_active_pattern();
    daw.sync_song();
    Ok(Some(MidiImportDto { project: daw.project.clone(), pattern: index, channels: ids.len(), warnings: plan.warnings }))
}

/// The MIDI input ports the system lists.
#[tauri::command]
fn list_midi_inputs() -> Result<Vec<String>, String> {
    midi_in::list_inputs()
}

/// Plays notes from the named MIDI input on the selected channel; `None` disconnects.
#[tauri::command]
fn connect_midi_input(app: tauri::AppHandle, state: State<AppState>, name: Option<String>) -> Result<Option<String>, String> {
    midi_in::connect(&app, &state.midi, name)
}

/// The channel hardware MIDI notes play (the one selected in the app).
#[tauri::command]
fn set_midi_target(state: State<AppState>, channel_id: u32) {
    state.midi.set_target(channel_id);
}

#[tauri::command]
fn cancel_export(state: State<AppState>) -> Result<(), String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.export_cancel.store(true, Ordering::Relaxed);
    Ok(())
}

#[derive(Clone, Serialize)]
struct PluginKeyDto {
    channel_id: u32,
    code: &'static str,
    down: bool,
    repeat: bool,
}

/// Opens (or brings to front) the plugin's own editor window for a VST channel.
#[tauri::command]
fn open_plugin_editor(
    window: tauri::WebviewWindow,
    state: State<AppState>,
    channel_id: u32,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if let Some(win) = daw.editor_windows.get(&channel_id) {
        if win.is_open() {
            win.focus();
            return Ok(());
        }
    }
    let ch = daw
        .project
        .channels
        .iter()
        .find(|c| c.id == channel_id)
        .ok_or("No such channel")?;
    if daw.project.is_frozen(ch) {
        return Err(format!("{} is frozen: unfreeze it to change its sound", ch.name));
    }
    let plugin_name = daw
        .vst_info
        .get(&ch.plugin_id)
        .map(|i| i.name.clone())
        .unwrap_or_default();
    let title = if plugin_name.is_empty() || plugin_name == ch.name {
        ch.name.clone()
    } else {
        format!("{} — {plugin_name}", ch.name)
    };
    let editor = daw
        .editors
        .get(&channel_id)
        .ok_or("This channel's plugin has no editor")?;

    #[cfg(windows)]
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    #[cfg(not(windows))]
    let owner = {
        let _ = &window;
        0
    };
    let win = editor.open_editor(&title, owner, channel_id)?;
    daw.editor_windows.insert(channel_id, win);
    Ok(())
}

#[tauri::command]
fn toggle_step(
    state: State<AppState>,
    channel_id: u32,
    step_index: usize,
    active: bool,
    velocity: Option<f32>,
) -> Result<(), String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let track = daw.project.active_pattern_mut().ensure_track(channel_id);
    if let Some(cell) = track.steps.get_mut(step_index) {
        cell.active = active;
        if let Some(v) = velocity {
            cell.velocity = v.clamp(0.05, 1.0);
        }
    }
    daw.sync_active_pattern();
    Ok(())
}

#[tauri::command]
fn fill_steps(
    state: State<AppState>,
    channel_id: u32,
    every_n: usize,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let stride = every_n.max(1);
    let track = daw.project.active_pattern_mut().ensure_track(channel_id);
    for (idx, cell) in track.steps.iter_mut().enumerate() {
        cell.active = idx % stride == 0;
    }
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

#[tauri::command]
fn clear_channel_steps(state: State<AppState>, channel_id: u32) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let track = daw.project.active_pattern_mut().ensure_track(channel_id);
    for cell in &mut track.steps {
        cell.active = false;
    }
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

#[tauri::command]
fn update_channel_notes(
    state: State<AppState>,
    channel_id: u32,
    notes: Vec<PianoNote>,
) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let max_id = notes.iter().map(|n| n.id).max().unwrap_or(0);
    if max_id >= daw.project.next_note_id {
        daw.project.next_note_id = max_id + 1;
    }
    let track = daw.project.active_pattern_mut().ensure_track(channel_id);
    track.notes = notes;
    daw.sync_active_pattern();
    Ok(daw.project.clone())
}

/// Plays a note, and returns the step of the pattern that was heard when it came.
#[tauri::command]
fn preview_note_on(
    state: State<AppState>,
    channel_id: u32,
    note: u8,
    velocity: f32,
) -> Result<f64, String> {
    let step = state.telemetry.heard_step();
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine.send(EngineCommand::PreviewNoteOn {
        channel_id,
        note,
        velocity: velocity.clamp(0.05, 1.0),
    });
    Ok(step)
}

/// Loops the pattern over at least this many steps while notes are recorded; 0 is its own length.
#[tauri::command]
fn set_min_loop(state: State<AppState>, steps: usize) -> Result<(), String> {
    state.daw.lock().map_err(|e| e.to_string())?.engine.send(EngineCommand::SetMinLoop(steps.min(16 * 64)));
    Ok(())
}

#[tauri::command]
fn preview_note_off(state: State<AppState>, channel_id: u32, note: u8) -> Result<(), String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine
        .send(EngineCommand::PreviewNoteOff { channel_id, note });
    Ok(())
}

#[tauri::command]
fn new_project(state: State<AppState>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let proj = fresh_project("New Project", &daw.sample_folders);
    daw.project = proj;
    daw.document = None;
    daw.engine.send(EngineCommand::Stop);
    daw.engine.send(EngineCommand::SetBpm(daw.project.bpm));
    daw.engine.send(EngineCommand::SetSwing(daw.project.swing));
    daw.engine
        .send(EngineCommand::SetMasterVolume(daw.project.master_volume));
    daw.engine
        .send(EngineCommand::SetMetronome(daw.project.metronome));
    daw.sync_all_channels_to_engine();
    update_channel_ids(&state, &daw.project);
    daw.mark_clean();
    Ok(daw.project.clone())
}

#[tauri::command]
fn load_starter_project(state: State<AppState>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.project = fresh_project("Untitled Beat", &daw.sample_folders);
    daw.document = None;
    daw.engine.send(EngineCommand::Stop);
    daw.engine.send(EngineCommand::SetBpm(daw.project.bpm));
    daw.engine.send(EngineCommand::SetSwing(daw.project.swing));
    daw.engine
        .send(EngineCommand::SetMasterVolume(daw.project.master_volume));
    daw.engine
        .send(EngineCommand::SetMetronome(daw.project.metronome));
    daw.sync_all_channels_to_engine();
    update_channel_ids(&state, &daw.project);
    daw.mark_clean();
    Ok(daw.project.clone())
}

#[tauri::command]
fn rescan_plugins(state: State<AppState>) -> Result<RescanResultDto, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    Ok(rescan(&mut daw))
}

/// Looks for plugins again: DSPF plugins in the plugins folder, VST2/VST3 in every folder searched.
fn rescan(daw: &mut DawState) -> RescanResultDto {
    let dir = daw.plugins_dir.clone();
    let results = daw.registry.scan_directory(&dir);
    let ok_count = results.iter().filter(|r| r.is_ok()).count();
    let err_count = results.iter().filter(|r| r.is_err()).count();
    daw.vst_files = scan_vst_files(&dir);
    let vst_count = daw.vst_files.len();
    let plugins = daw.plugin_descriptors();
    let discovered_vst = daw.vst_descriptors();

    let message = if err_count > 0 {
        format!("Scanned: {ok_count} DSPF, {vst_count} VST2/VST3 found ({err_count} failed)")
    } else {
        format!("Scanned: {ok_count} DSPF loaded · {vst_count} VST2/VST3 discovered")
    };

    RescanResultDto {
        plugins,
        discovered_vst,
        message,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginFolderDto {
    pub path: String,
    /// Folders Ghostnote always searches (its own plugins folder and the system ones); not editable.
    pub builtin: bool,
    pub exists: bool,
    /// How many VST2/VST3 plugins were found in it.
    pub found: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginFoldersDto {
    pub folders: Vec<PluginFolderDto>,
    pub scan: RescanResultDto,
}

fn plugin_folder_list(plugins_dir: &Path) -> Vec<PluginFolderDto> {
    let row = |p: &PathBuf, builtin: bool| PluginFolderDto {
        path: p.to_string_lossy().into_owned(),
        builtin,
        exists: p.is_dir(),
        found: if p.is_dir() { vst_host::scan_dir(p).len() } else { 0 },
    };
    let mut out: Vec<PluginFolderDto> = vst_host::default_dirs(plugins_dir).iter().map(|p| row(p, true)).collect();
    out.extend(vst_host::folders::saved_dirs().iter().map(|p| row(p, false)));
    out
}

/// The folders searched for plugins, with how many plugins each holds.
#[tauri::command]
fn plugin_folders(state: State<AppState>) -> Result<Vec<PluginFolderDto>, String> {
    let dir = state.daw.lock().map_err(|e| e.to_string())?.plugins_dir.clone();
    Ok(plugin_folder_list(&dir))
}

/// Saves the new list of extra folders and searches again.
fn apply_plugin_folders(state: &State<AppState>, dirs: Vec<PathBuf>) -> Result<PluginFoldersDto, String> {
    vst_host::folders::save_dirs(&dirs).map_err(|e| format!("Could not save the plugin folders: {e}"))?;
    let (scan, plugins_dir) = {
        let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
        (rescan(&mut daw), daw.plugins_dir.clone())
    };
    // Counting what each folder holds takes a moment, so the app is not locked meanwhile.
    Ok(PluginFoldersDto { folders: plugin_folder_list(&plugins_dir), scan })
}

/// Asks for a folder, adds it to the ones searched for plugins and searches again.
/// `None` when the picker was cancelled.
#[tauri::command]
fn add_plugin_folder_dialog(state: State<AppState>) -> Result<Option<PluginFoldersDto>, String> {
    let Some(folder) = rfd::FileDialog::new().set_title("Add a folder with VST2 / VST3 plugins").pick_folder() else {
        return Ok(None);
    };
    let mut dirs = vst_host::folders::saved_dirs();
    let known = {
        let dir = state.daw.lock().map_err(|e| e.to_string())?.plugins_dir.clone();
        vst_host::default_dirs(&dir)
    };
    if !dirs.contains(&folder) && !known.contains(&folder) {
        dirs.push(folder);
    }
    apply_plugin_folders(&state, dirs).map(Some)
}

/// Stops searching a folder the user added, and searches again.
#[tauri::command]
fn remove_plugin_folder(state: State<AppState>, path: String) -> Result<PluginFoldersDto, String> {
    let target = PathBuf::from(path);
    let dirs: Vec<PathBuf> = vst_host::folders::saved_dirs().into_iter().filter(|d| *d != target).collect();
    apply_plugin_folders(&state, dirs)
}

#[tauri::command]
fn add_sample_folder_dialog(state: State<AppState>) -> Result<Vec<BrowserNodeDto>, String> {
    let Some(folder) = rfd::FileDialog::new()
        .set_title("Add Sounds / Sample Pack Folder")
        .pick_folder()
    else {
        let daw = state.daw.lock().map_err(|e| e.to_string())?;
        return Ok(daw.sample_trees());
    };

    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if !daw.sample_folders.contains(&folder) {
        daw.sample_folders.push(folder);
    }
    Ok(daw.sample_trees())
}

#[tauri::command]
fn read_audio_file_base64(path: String) -> Result<String, String> {
    let p = Path::new(&path);
    if !p.is_file() || !is_audio_file(p) {
        return Err("Not a supported audio file".into());
    }
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if meta.len() > 25 * 1024 * 1024 {
        return Err("Audio preview limited to 25 MB".into());
    }
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    Ok(base64_encode(&bytes))
}

fn resolve_plugins_dir() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        let candidate = cwd.join("plugins");
        if candidate.exists() {
            return candidate;
        }
        // When launched via `cargo run` from `crates/tauri-app`, check workspace root.
        if let Some(root) = cwd.parent().and_then(|p| p.parent()) {
            let root_plugins = root.join("plugins");
            if root_plugins.exists() {
                return root_plugins;
            }
        }
        return candidate;
    }
    PathBuf::from("plugins")
}

fn push_unique_dir(dirs: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !candidate.is_dir() {
        return;
    }
    let canon = std::fs::canonicalize(&candidate).unwrap_or(candidate);
    let name_lower = canon
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase());
    let already = dirs.iter().any(|existing| {
        if existing == &canon {
            return true;
        }
        // Avoid duplicate bundled packs (e.g. workspace `packs/Ghostnote Pack` vs `target/debug/packs/Ghostnote Pack`).
        existing
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            == name_lower
            && name_lower.is_some()
    });
    if !already {
        dirs.push(canon);
    }
}

fn collect_packs_from_root(packs_root: &Path, dirs: &mut Vec<PathBuf>) {
    if !packs_root.is_dir() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(packs_root) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subdirs.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        for sub in subdirs {
            push_unique_dir(dirs, sub);
        }
    }
}

/// The sounds a new project starts with, all from the bundled "Ghostnote Pack" pack:
/// channel name, folder in the pack, file name.
const STARTER_SOUNDS: [(&str, &str, &str); 7] = [
    ("Kick", "Kicks", "DS Kick 01 - 808 Punch.wav"),
    ("Snare", "Snares", "DS Snare 01 - 808 Snap.wav"),
    ("Hi-Hat", "Hi-Hats", "DS Hat 01 - 808 Closed.wav"),
    ("Open Hat", "Hi-Hats", "DS Hat 02 - 808 Open.wav"),
    ("Clap", "Claps", "DS Clap 01 - 808 Classic.wav"),
    ("808", "808s", "DS 808 01 - Clean Sub C.wav"),
    ("Cowbell", "Percs", "DS Perc 01 - 808 Cowbell.wav"),
];

/// An empty project (no notes, nothing on the playlist) whose channels already hold a few
/// sounds from the main pack, so there is something to click straight away. If the pack is not
/// installed it falls back to the built-in drum instruments.
fn fresh_project(name: &str, sample_folders: &[PathBuf]) -> Project {
    let mut project = Project::blank();
    project.name = name.into();
    let pack = sample_folders.iter().find(|d| {
        d.file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("Ghostnote Pack"))
    });
    let sampler_params: Vec<(u32, f32)> = plugins_builtin::sampler_params()
        .iter()
        .map(|p| (p.id, p.default_value))
        .collect();
    let mut channels = Vec::new();
    if let Some(pack) = pack {
        for (name, folder, file) in STARTER_SOUNDS {
            let path = pack.join(folder).join(file);
            if !path.is_file() {
                continue;
            }
            let id = project.alloc_channel_id();
            channels.push(Channel {
                id,
                name: name.into(),
                plugin_id: SAMPLER_ID.into(),
                color: CHANNEL_PALETTE[(id as usize) % CHANNEL_PALETTE.len()],
                volume: 0.82,
                pan: 0.0,
                muted: false,
                solo: false,
                param_values: sampler_params.clone(),
                mixer_track: None,
                sample_path: Some(path.to_string_lossy().into_owned()),
                stretch: None,
                slices: Vec::new(),
                frozen: None,
                plugin_path: None,
            });
        }
    }
    if channels.is_empty() {
        // No pack on disk: the first four built-in sounds, as ready-made channels.
        for ch in Project::starter().channels.into_iter().take(4) {
            let id = project.alloc_channel_id();
            channels.push(Channel { id, ..ch });
        }
    }
    for ch in channels {
        let id = ch.id;
        let mixer_track = project.free_mixer_track();
        project.channels.push(Channel { mixer_track, ..ch });
        for pat in &mut project.patterns {
            pat.ensure_track(id);
        }
    }
    project
}

fn default_sample_folders() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // 1. Bundled/workspace `packs/` directory (each subfolder is a Pack, e.g. `Ghostnote Pack`).
    if let Ok(cwd) = std::env::current_dir() {
        for rel in ["packs", "../../packs"] {
            collect_packs_from_root(&cwd.join(rel), &mut dirs);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            for rel in ["packs", "resources/packs"] {
                collect_packs_from_root(&exe_dir.join(rel), &mut dirs);
            }
        }
    }
    // 2. Legacy `samples/` and `sounds/` folders if present.
    if let Ok(cwd) = std::env::current_dir() {
        for rel in ["samples", "sounds", "../../samples", "../../sounds"] {
            push_unique_dir(&mut dirs, cwd.join(rel));
        }
    }
    dirs
}

fn is_audio_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "wav" | "mp3" | "ogg" | "flac" | "aif" | "aiff" | "m4a"
    )
}

fn scan_audio_tree(dir: &Path, depth: usize, max_depth: usize) -> Option<BrowserNodeDto> {
    if !dir.is_dir() {
        return None;
    }
    let name = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned());

    let mut children = Vec::new();
    if depth < max_depth {
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            paths.sort_by(|a, b| {
                let a_dir = a.is_dir();
                let b_dir = b.is_dir();
                b_dir.cmp(&a_dir).then_with(|| a.file_name().cmp(&b.file_name()))
            });

            for path in paths.into_iter().take(250) {
                if path.is_dir() {
                    if let Some(sub) = scan_audio_tree(&path, depth + 1, max_depth) {
                        if !sub.children.is_empty() {
                            children.push(sub);
                        }
                    }
                } else if is_audio_file(&path) {
                    let fname = path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let ext = path
                        .extension()
                        .map(|s| s.to_string_lossy().to_ascii_lowercase());
                    children.push(BrowserNodeDto {
                        name: fname,
                        path: path.to_string_lossy().into_owned(),
                        kind: "audio".into(),
                        extension: ext,
                        children: Vec::new(),
                    });
                }
            }
        }
    }

    Some(BrowserNodeDto {
        name,
        path: dir.to_string_lossy().into_owned(),
        kind: "folder".into(),
        extension: None,
        children,
    })
}

/// Stable plugin id for a scanned VST file (shared with the command-line tool).
fn vst_id(f: &VstFile) -> String {
    vst_host::plugin_id(f)
}

/// VSTs in the app's own `plugins/vst3` and `plugins/vst2` folders first, then the system folders.
fn scan_vst_files(plugins_dir: &Path) -> Vec<VstFile> {
    vst_host::scan_all(plugins_dir)
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn main() {
    env_logger::init();
    if agents::run_if_asked() {
        return;
    }

    let daw = DawState::new();
    let telemetry = Arc::clone(&daw.engine.telemetry);
    let garbage = Arc::clone(&daw.engine.garbage);
    let record_problem = Arc::clone(&daw.engine.record_problem);
    let initial_ids: Vec<u32> = daw.project.channels.iter().map(|c| c.id).collect();
    let shutdown = Arc::new(AtomicBool::new(false));

    let app_state = AppState {
        daw: Mutex::new(daw),
        telemetry: Arc::clone(&telemetry),
        garbage,
        channel_ids: Mutex::new(initial_ids),
        shutdown: Arc::clone(&shutdown),
        midi: midi_in::MidiState::default(),
        record_problem,
        // Double-clicking a `.gnote` file starts Ghostnote with its path as an argument.
        pending_open: Mutex::new(document::project_path_from_args(&std::env::args().collect::<Vec<_>>())),
    };

    tauri::Builder::default()
        // Must be the first plugin. Double-clicking a `.gnote` file while Ghostnote is running
        // starts a second process; it hands the path to this one and exits.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(path) = document::project_path_from_args(&argv) {
                document::request_open(app, path);
            } else if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .manage(app_state)
        .manage(agents::Agents::default())
        .setup(|app| {
            let app_handle = app.handle().clone();
            samples::start(app_handle.clone());
            agents::start(&app_handle);

            if let (Some(dir), Ok(mut daw)) = (recovery::data_dir(&app_handle), app.state::<AppState>().daw.lock()) {
                daw.recovery.open(dir);
            }

            // Register bundled packs shipped inside Tauri's resource_dir (production builds).
            if let Ok(res_dir) = app.path().resource_dir() {
                let bundled_packs = res_dir.join("packs");
                if bundled_packs.is_dir() {
                    let state = app.state::<AppState>();
                    if let Ok(mut daw) = state.daw.lock() {
                        collect_packs_from_root(&bundled_packs, &mut daw.sample_folders);
                    }
                }
            }

            // Note keys typed while a plugin window has focus play through the app's keyboard
            // mapping (on that plugin's channel) instead of the plugin's own keyboard.
            let key_handle = app_handle.clone();
            vst_host::set_key_forwarder(Box::new(move |channel_id, code, down, repeat| {
                let _ = key_handle.emit(
                    "plugin-key",
                    PluginKeyDto {
                        channel_id,
                        code,
                        down,
                        repeat,
                    },
                );
            }));
            std::thread::Builder::new()
                .name("depeche-telemetry-pump".into())
                .spawn(move || {
                    loop {
                        let state = app_handle.state::<AppState>();
                        if state.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        let snap = snapshot_telemetry(&state);
                        let _ = app_handle.emit("daw-telemetry", &snap);

                        // Plugins removed by the audio thread are dropped on the main thread,
                        // where they were created (JUCE plugins in particular need this).
                        let dead: Vec<_> = match state.garbage.try_lock() {
                            Ok(mut rx) => std::iter::from_fn(|| rx.pop().ok()).collect(),
                            Err(_) => Vec::new(),
                        };
                        if !dead.is_empty() {
                            let _ = app_handle.run_on_main_thread(move || drop(dead));
                        }
                        std::thread::sleep(Duration::from_millis(16));
                    }
                })
                .ok();
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                let state = window.state::<AppState>();
                state.shutdown.store(true, Ordering::Relaxed);
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            rename_pattern,
            delete_pattern,
            open_link,
            history::history_apply,
            agents::agents_state,
            agents::agents_set_access,
            agents::agents_reply,
            agent_clients::agent_clients,
            agent_clients::agent_connect,
            samples::sample_info,
            samples::detect_slices,
            samples::set_sample_stretch,
            samples::slice_to_pattern,
            recovery::autosave,
            recovery::recovery_list,
            recovery::recovery_restore,
            recovery::recovery_discard,
            recovery::set_version_author,
            document::project_new_dialog,
            document::project_save_as_dialog,
            document::project_import_folder_dialog,
            document::project_save,
            document::project_open_dialog,
            document::project_open_path,
            document::project_pending_open,
            document::project_plugin_needs,
            document::project_install_plugins,
            document::plugin_catalog,
            document::plugin_catalog_install,
            document::project_resync_plugins,
            document::vcs_state,
            document::vcs_stage,
            document::vcs_unstage,
            document::vcs_discard,
            document::vcs_commit,
            document::vcs_switch_branch,
            document::vcs_create_branch,
            document::vcs_restore_version,
            document::vcs_pick_directory,
            document::vcs_save_version,
            document::vcs_open_version,
            document::vcs_version_changes,
            document::vcs_export_version,
            routing::set_insert_output,
            routing::create_group,
            routing::set_insert_send,
            routing::set_insert_send_level,
            routing::set_insert_name,
            routing::set_fx_sidechain,
            get_telemetry,
            set_spectrum_bus,
            export_stems,
            export_midi,
            import_midi,
            list_midi_inputs,
            connect_midi_input,
            set_midi_target,
            set_min_loop,
            reset_loudness,
            set_playing,
            stop_playback,
            set_tempo,
            set_project_name,
            set_swing,
            set_master_volume,
            set_metronome,
            select_pattern,
            clone_active_pattern,
            set_pattern_steps,
            clear_active_pattern,
            add_channel,
            add_sample_channel,
            drop_sample_to_arrangement,
            drop_plugin_to_arrangement,
            replace_channel_sample,
            replace_channel_plugin,
            remove_channel,
            set_channel_mix,
            set_channel_route,
            set_insert_mix,
            set_fx_slot,
            set_fx_enabled,
            set_fx_mix,
            set_fx_param,
            move_fx_slot,
            open_fx_editor,
            set_channel_param,
            open_plugin_editor,
            duplicate_channels,
            list_audio_outputs,
            set_audio_output,
            freeze::freeze_channel,
            freeze::unfreeze_channel,
            recording::list_audio_inputs,
            recording::open_audio_input,
            recording::close_audio_input,
            recording::start_recording,
            recording::stop_recording,
            recording::discard_last_take,
            recording::measure_record_delay,
            recording::vocal_chains,
            recording::apply_vocal_chain,
            recording::detect_song_key,
            recording::get_fx_meters,
            set_arrangement,
            set_automation,
            set_markers,
            set_midi_controls,
            set_song_mode,
            set_position,
            export_song,
            cancel_export,
            toggle_step,
            fill_steps,
            clear_channel_steps,
            update_channel_notes,
            preview_note_on,
            preview_note_off,
            new_project,
            load_starter_project,
            rescan_plugins,
            plugin_folders,
            add_plugin_folder_dialog,
            remove_plugin_folder,
            list_plugins,
            add_sample_folder_dialog,
            read_audio_file_base64,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Ghostnote")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = &event {
                recovery::flush(&app.state::<AppState>());
                agents::stop(app);
            }
            // macOS hands a double-clicked file over as an event, not as an argument.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                for url in urls {
                    if let Some(path) = url.to_file_path().ok().filter(|p| ghostnote_project::document::has_extension(p)) {
                        document::request_open(app, path);
                    }
                }
            }
        });
}

#[cfg(test)]
mod fresh_project_tests {
    use super::*;

    fn bundled_packs() -> Vec<PathBuf> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        let mut dirs = Vec::new();
        collect_packs_from_root(&root, &mut dirs);
        dirs
    }

    #[test]
    fn a_new_project_is_empty_and_holds_sounds_from_the_main_pack() {
        let folders = bundled_packs();
        assert!(!folders.is_empty(), "the workspace has packs/Ghostnote Pack");
        let p = fresh_project("Test", &folders);
        assert_eq!(p.name, "Test");
        let names: Vec<_> = p.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Kick", "Snare", "Hi-Hat", "Open Hat", "Clap", "808", "Cowbell"]);
        for ch in &p.channels {
            assert_eq!(ch.plugin_id, SAMPLER_ID);
            let path = ch.sample_path.as_deref().expect("a sample");
            assert!(Path::new(path).is_file(), "{path} exists");
            assert!(ch.mixer_track.is_some());
        }
        // Routed to different mixer tracks, no notes anywhere, nothing on the playlist.
        let mut routes: Vec<_> = p.channels.iter().map(|c| c.mixer_track).collect();
        routes.dedup();
        assert_eq!(routes.len(), p.channels.len());
        assert_eq!(p.patterns.len(), 1);
        assert_eq!(p.patterns[0].tracks.len(), p.channels.len());
        assert!(p.patterns[0].tracks.iter().all(|t| t.steps.iter().all(|s| !s.active) && t.notes.is_empty()));
        assert!(p.arrangement.is_empty());
    }

    #[test]
    fn without_the_pack_it_falls_back_to_the_built_in_drums() {
        let p = fresh_project("Test", &[]);
        let ids: Vec<_> = p.channels.iter().map(|c| c.plugin_id.as_str()).collect();
        assert_eq!(ids, ["org.depeche.kick", "org.depeche.snare", "org.depeche.hihat", "org.depeche.clap"]);
        assert!(p.arrangement.is_empty());
        let json = p.to_json().unwrap();
        assert_eq!(Project::from_json(&json).unwrap().channels.len(), 4);
    }
}
