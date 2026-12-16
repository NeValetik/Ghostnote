#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use dspf_api::DspfCategory;
use dspf_host::{ParamInfo, PluginInstance, PluginRegistry};
use plugins_builtin::{SAMPLER_ID, SampleData, SamplerInstance};
use engine::{
    AudioChannelInit, AudioEngine, AudioTelemetry, Channel, EngineCommand, MIXER_INSERTS,
    MixerInsert, Pattern, PianoNote, Project, SCOPE_LEN,
};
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
    pub peak_left: f32,
    pub peak_right: f32,
    pub sample_rate: u32,
    pub scope: Vec<f32>,
    pub channel_peaks: Vec<(u32, f32)>,
    /// Peaks of mixer inserts 1..=MIXER_INSERTS, in order.
    pub insert_peaks: Vec<f32>,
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
    cmd_tx: mpsc::Sender<EngineCommand>,
    telemetry: Arc<AudioTelemetry>,
    device_name: String,
    sample_rate: f32,
}

impl EngineBridge {
    fn start(initial_pattern: Pattern, bpm: f32, master_volume: f32) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<EngineCommand>();
        let (ready_tx, ready_rx) = mpsc::channel::<(Arc<AudioTelemetry>, String, f32)>();

        std::thread::Builder::new()
            .name("depeche-audio-host".into())
            .spawn(move || {
                let mut engine = AudioEngine::start(initial_pattern, bpm, master_volume);
                let telemetry = engine.telemetry_arc();
                let device_name = engine.device_name.clone();
                let sample_rate = engine.sample_rate;
                let _ = ready_tx.send((telemetry, device_name, sample_rate));

                while let Ok(cmd) = cmd_rx.recv() {
                    engine.send(cmd);
                }
            })
            .expect("spawn audio host thread");

        let (telemetry, device_name, sample_rate) =
            ready_rx.recv().expect("audio host thread failed to initialize");

        Self {
            cmd_tx,
            telemetry,
            device_name,
            sample_rate,
        }
    }

    fn send(&self, cmd: EngineCommand) {
        let _ = self.cmd_tx.send(cmd);
    }
}

struct DawState {
    project: Project,
    registry: PluginRegistry,
    engine: EngineBridge,
    plugins_dir: PathBuf,
    param_cache: HashMap<String, Vec<ParamInfoDto>>,
    sample_folders: Vec<PathBuf>,
    discovered_vst: Vec<PluginDescriptorDto>,
    /// Decoded audio for sampler channels, by file path.
    sample_cache: HashMap<String, SampleData>,
}

struct AppState {
    daw: Mutex<DawState>,
    telemetry: Arc<AudioTelemetry>,
    channel_ids: Mutex<Vec<u32>>,
    shutdown: Arc<AtomicBool>,
}

impl DawState {
    fn new() -> Self {
        let mut registry = PluginRegistry::new();
        plugins_builtin::register_builtins(&mut registry);

        let plugins_dir = resolve_plugins_dir();
        let _ = std::fs::create_dir_all(&plugins_dir);
        let _ = registry.scan_directory(&plugins_dir);

        let project = Project::starter();
        let engine = EngineBridge::start(
            project.active_pattern().clone(),
            project.bpm,
            project.master_volume,
        );

        let discovered_vst = scan_system_vst_folders();
        let sample_folders = default_sample_folders();

        let mut state = Self {
            project,
            registry,
            engine,
            plugins_dir,
            param_cache: HashMap::new(),
            sample_folders,
            discovered_vst,
            sample_cache: HashMap::new(),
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
        let sr = self.engine.sample_rate;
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
        let sr = self.engine.sample_rate;
        if ch.plugin_id == SAMPLER_ID {
            let path = ch.sample_path.as_deref().ok_or("Sampler channel has no sample")?;
            let data = self.load_sample(path)?;
            return Ok(Box::new(SamplerInstance::new(data, sr)));
        }
        self.registry
            .instantiate(&ch.plugin_id, sr)
            .map_err(|e| e.to_string())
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

    fn sync_all_channels_to_engine(&mut self) {
        let channels = self.project.channels.clone();
        let mut inits = Vec::with_capacity(channels.len());
        for ch in &channels {
            if let Some(init) = self.instantiate_for_channel(ch) {
                inits.push(init);
            }
        }
        self.engine.send(EngineCommand::ReplaceAllChannels(inits));
        for (index, insert) in self.project.mixer.iter().enumerate() {
            self.engine.send(EngineCommand::SetInsertMix {
                index,
                insert: insert.clone(),
            });
        }
        self.engine
            .send(EngineCommand::UpdatePattern(self.project.active_pattern().clone()));
    }

    fn sync_active_pattern(&self) {
        self.engine
            .send(EngineCommand::UpdatePattern(self.project.active_pattern().clone()));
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
                vendor: "Depeche".into(),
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
            .filter_map(|dir| scan_audio_tree(dir, 0, 3))
            .collect()
    }
}

fn update_channel_ids(state: &AppState, project: &Project) {
    if let Ok(mut ids) = state.channel_ids.lock() {
        *ids = project.channels.iter().map(|c| c.id).collect();
    }
}

#[tauri::command]
fn get_initial_state(state: State<AppState>) -> Result<InitialStateDto, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let plugins = daw.plugin_descriptors();
    let sample_trees = daw.sample_trees();
    let dto = InitialStateDto {
        project: daw.project.clone(),
        plugins,
        discovered_vst: daw.discovered_vst.clone(),
        device_name: daw.engine.device_name.clone(),
        sample_rate: daw.engine.sample_rate,
        plugins_dir: daw.plugins_dir.to_string_lossy().into_owned(),
        sample_trees,
    };
    update_channel_ids(&state, &daw.project);
    Ok(dto)
}

#[tauri::command]
fn get_telemetry(state: State<AppState>) -> TelemetryDto {
    snapshot_telemetry(&state.telemetry, &state.channel_ids)
}

fn snapshot_telemetry(
    telemetry: &AudioTelemetry,
    channel_ids: &Mutex<Vec<u32>>,
) -> TelemetryDto {
    let (peak_left, peak_right) = telemetry.peaks();
    let mut scope_arr = [0.0_f32; SCOPE_LEN];
    telemetry.read_scope(&mut scope_arr);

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
        peak_left,
        peak_right,
        sample_rate: telemetry.sample_rate(),
        scope: scope_arr.to_vec(),
        channel_peaks: ch_peaks,
        insert_peaks: (1..=MIXER_INSERTS).map(|t| telemetry.insert_peak(t)).collect(),
    }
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

#[tauri::command]
fn set_bpm(state: State<AppState>, bpm: f32) -> Result<f32, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let clamped = bpm.clamp(40.0, 260.0);
    daw.project.bpm = clamped;
    daw.engine.send(EngineCommand::SetBpm(clamped));
    Ok(clamped)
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
    if daw.project.patterns.len() >= 8 {
        return Err("Maximum of 8 patterns reached".into());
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

#[tauri::command]
fn remove_channel(state: State<AppState>, channel_id: u32) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if daw.project.channels.len() <= 1 {
        return Err("Cannot remove the last channel".into());
    }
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
    let insert = MixerInsert {
        volume: volume.clamp(0.0, 1.5),
        pan: pan.clamp(-1.0, 1.0),
        muted,
        solo,
    };
    daw.project.mixer[track - 1] = insert.clone();
    daw.engine.send(EngineCommand::SetInsertMix {
        index: track - 1,
        insert,
    });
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
    }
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

#[tauri::command]
fn preview_note_on(
    state: State<AppState>,
    channel_id: u32,
    note: u8,
    velocity: f32,
) -> Result<(), String> {
    let daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.engine.send(EngineCommand::PreviewNoteOn {
        channel_id,
        note,
        velocity: velocity.clamp(0.05, 1.0),
    });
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
    let mut proj = Project::starter();
    proj.name = "New Project".into();
    for pat in &mut proj.patterns {
        for track in &mut pat.tracks {
            for cell in &mut track.steps {
                cell.active = false;
            }
            track.notes.clear();
        }
    }
    daw.project = proj;
    daw.engine.send(EngineCommand::Stop);
    daw.engine.send(EngineCommand::SetBpm(daw.project.bpm));
    daw.engine.send(EngineCommand::SetSwing(daw.project.swing));
    daw.engine
        .send(EngineCommand::SetMasterVolume(daw.project.master_volume));
    daw.engine
        .send(EngineCommand::SetMetronome(daw.project.metronome));
    daw.sync_all_channels_to_engine();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

#[tauri::command]
fn load_starter_project(state: State<AppState>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.project = Project::starter();
    daw.engine.send(EngineCommand::Stop);
    daw.engine.send(EngineCommand::SetBpm(daw.project.bpm));
    daw.engine.send(EngineCommand::SetSwing(daw.project.swing));
    daw.engine
        .send(EngineCommand::SetMasterVolume(daw.project.master_volume));
    daw.engine
        .send(EngineCommand::SetMetronome(daw.project.metronome));
    daw.sync_all_channels_to_engine();
    update_channel_ids(&state, &daw.project);
    Ok(daw.project.clone())
}

#[tauri::command]
fn save_project_dialog(state: State<AppState>) -> Result<Option<String>, String> {
    let (name, json) = {
        let daw = state.daw.lock().map_err(|e| e.to_string())?;
        let json = daw.project.to_json().map_err(|e| e.to_string())?;
        (daw.project.name.clone(), json)
    };

    let Some(path) = rfd::FileDialog::new()
        .add_filter("Depeche Studio Project", &["dsp", "json"])
        .set_file_name(format!("{}.dsp", name.replace(' ', "_")))
        .save_file()
    else {
        return Ok(None);
    };

    std::fs::write(&path, json).map_err(|e| format!("Save failed: {e}"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn open_project_dialog(state: State<AppState>) -> Result<Option<Project>, String> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Depeche Studio Project", &["dsp", "json"])
        .pick_file()
    else {
        return Ok(None);
    };

    let text = std::fs::read_to_string(&path).map_err(|e| format!("Read failed: {e}"))?;
    let proj = Project::from_json(&text).map_err(|e| format!("Invalid project file: {e}"))?;

    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    daw.project = proj;
    daw.engine.send(EngineCommand::Stop);
    daw.engine.send(EngineCommand::SetBpm(daw.project.bpm));
    daw.engine.send(EngineCommand::SetSwing(daw.project.swing));
    daw.engine
        .send(EngineCommand::SetMasterVolume(daw.project.master_volume));
    daw.engine
        .send(EngineCommand::SetMetronome(daw.project.metronome));
    daw.sync_all_channels_to_engine();
    update_channel_ids(&state, &daw.project);
    Ok(Some(daw.project.clone()))
}

#[tauri::command]
fn rescan_plugins(state: State<AppState>) -> Result<RescanResultDto, String> {
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    let dir = daw.plugins_dir.clone();
    let results = daw.registry.scan_directory(&dir);
    let ok_count = results.iter().filter(|r| r.is_ok()).count();
    let err_count = results.iter().filter(|r| r.is_err()).count();
    daw.discovered_vst = scan_system_vst_folders();
    let vst_count = daw.discovered_vst.len();
    let plugins = daw.plugin_descriptors();
    let discovered_vst = daw.discovered_vst.clone();

    let message = if err_count > 0 {
        format!("Scanned: {ok_count} DSPF, {vst_count} VST2/VST3 found ({err_count} failed)")
    } else {
        format!("Scanned: {ok_count} DSPF loaded · {vst_count} VST2/VST3 discovered")
    };

    Ok(RescanResultDto {
        plugins,
        discovered_vst,
        message,
    })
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

fn default_sample_folders() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        for rel in ["samples", "sounds", "../../samples", "../../sounds"] {
            let p = cwd.join(rel);
            if p.is_dir() && !dirs.contains(&p) {
                dirs.push(p);
            }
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

/// Safe filesystem-only discovery of installed VST3 and VST2 plugins on the system.
/// Does NOT load or execute third-party DLLs (actual VST2/VST3 audio hosting comes in Phase 2).
fn scan_system_vst_folders() -> Vec<PluginDescriptorDto> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();

    #[cfg(target_os = "windows")]
    let vst3_dirs: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files\Common Files\VST3"),
        PathBuf::from(r"C:\Program Files (x86)\Common Files\VST3"),
    ];
    #[cfg(target_os = "macos")]
    let vst3_dirs: Vec<PathBuf> = vec![PathBuf::from("/Library/Audio/Plug-Ins/VST3")];
    #[cfg(target_os = "linux")]
    let vst3_dirs: Vec<PathBuf> = vec![PathBuf::from("/usr/lib/vst3"), PathBuf::from("/usr/local/lib/vst3")];

    #[cfg(target_os = "windows")]
    let vst2_dirs: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files\VstPlugins"),
        PathBuf::from(r"C:\Program Files\Steinberg\VstPlugins"),
        PathBuf::from(r"C:\Program Files\Common Files\VST2"),
    ];
    #[cfg(target_os = "macos")]
    let vst2_dirs: Vec<PathBuf> = vec![PathBuf::from("/Library/Audio/Plug-Ins/VST")];
    #[cfg(target_os = "linux")]
    let vst2_dirs: Vec<PathBuf> = vec![PathBuf::from("/usr/lib/vst"), PathBuf::from("/usr/lib/lxvst")];

    for dir in vst3_dirs {
        collect_vst_entries(&dir, "vst3", 0, 3, &mut seen, &mut found);
    }
    for dir in vst2_dirs {
        collect_vst_entries(&dir, "vst2", 0, 2, &mut seen, &mut found);
    }

    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    found
}

fn collect_vst_entries(
    dir: &Path,
    format: &str,
    depth: usize,
    max_depth: usize,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<PluginDescriptorDto>,
) {
    if depth > max_depth || !dir.is_dir() || out.len() >= 300 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());

        let is_match = match format {
            "vst3" => ext.as_deref() == Some("vst3"),
            "vst2" => {
                #[cfg(target_os = "windows")]
                {
                    path.is_file() && ext.as_deref() == Some("dll")
                }
                #[cfg(target_os = "macos")]
                {
                    ext.as_deref() == Some("vst")
                }
                #[cfg(target_os = "linux")]
                {
                    path.is_file() && ext.as_deref() == Some("so")
                }
            }
            _ => false,
        };

        if is_match {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Unknown Plugin".into());
            let key = format!("{format}:{name}");
            if seen.insert(key.clone()) {
                out.push(PluginDescriptorDto {
                    id: format!("ext.{format}.{}", name.to_lowercase().replace(' ', "-")),
                    name,
                    vendor: format.to_ascii_uppercase(),
                    version: "detected".into(),
                    category: "VST Plugin".into(),
                    format: format.into(),
                    is_external: true,
                    loadable: false,
                    path: Some(path.to_string_lossy().into_owned()),
                    params: Vec::new(),
                });
            }
            // Don't recurse inside `.vst3` bundle directories.
            continue;
        }

        if path.is_dir() {
            collect_vst_entries(&path, format, depth + 1, max_depth, seen, out);
        }
    }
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

    let daw = DawState::new();
    let telemetry = Arc::clone(&daw.engine.telemetry);
    let initial_ids: Vec<u32> = daw.project.channels.iter().map(|c| c.id).collect();
    let shutdown = Arc::new(AtomicBool::new(false));

    let app_state = AppState {
        daw: Mutex::new(daw),
        telemetry: Arc::clone(&telemetry),
        channel_ids: Mutex::new(initial_ids),
        shutdown: Arc::clone(&shutdown),
    };

    tauri::Builder::default()
        .manage(app_state)
        .setup(|app| {
            let app_handle = app.handle().clone();
            std::thread::Builder::new()
                .name("depeche-telemetry-pump".into())
                .spawn(move || {
                    loop {
                        let state = app_handle.state::<AppState>();
                        if state.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        let snap = snapshot_telemetry(&state.telemetry, &state.channel_ids);
                        let _ = app_handle.emit("daw-telemetry", &snap);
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
            get_telemetry,
            set_playing,
            stop_playback,
            set_bpm,
            set_swing,
            set_master_volume,
            set_metronome,
            select_pattern,
            clone_active_pattern,
            set_pattern_steps,
            clear_active_pattern,
            add_channel,
            add_sample_channel,
            remove_channel,
            set_channel_mix,
            set_channel_route,
            set_insert_mix,
            set_channel_param,
            toggle_step,
            fill_steps,
            clear_channel_steps,
            update_channel_notes,
            preview_note_on,
            preview_note_off,
            new_project,
            load_starter_project,
            save_project_dialog,
            open_project_dialog,
            rescan_plugins,
            add_sample_folder_dialog,
            read_audio_file_base64,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Depeche Studio Tauri application");
}
