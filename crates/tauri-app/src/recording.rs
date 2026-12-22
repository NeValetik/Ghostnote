//! Recording into the playlist: choosing the input, hearing yourself, takes and vocal effects.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use engine::{
    ArrangementClip, AudioEngine, EffectSlot, EngineCommand, FX_SLOTS, InputConfig, InputSource, MIXER_INSERTS, Monitor,
    BeatGrid, Pattern, PianoNote, Project, RECORDING_PREFIX, RecordRequest, Take, place_passes, recording_insert, song_key,
};
use plugins_builtin::{HARMONY_ID, SAMPLER_ID, TUNE_ID, VOCAL_CHAINS};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::{AppState, CHANNEL_PALETTE, DawState, update_channel_ids};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// What this session remembers about recording.
#[derive(Default)]
pub struct RecordState {
    /// Mixer tracks set aside for playlist tracks that have no recording yet.
    inserts: Vec<(u32, u32)>,
    /// The take being recorded: playlist track and mixer track.
    target: Option<(u32, Option<u32>)>,
    last: Option<LastTake>,
}

/// Enough to take the last take back.
struct LastTake {
    before: Vec<ArrangementClip>,
    after: Vec<ArrangementClip>,
    channel: u32,
    path: PathBuf,
}

impl RecordState {
    /// The mixer track a recording on `track` goes through.
    fn insert_for(&mut self, project: &Project, track: u32) -> Option<u32> {
        if let Some(insert) = recording_insert(project, track) {
            return Some(insert);
        }
        let in_use = |t: u32| project.channels.iter().any(|c| c.mixer_track == Some(t));
        // One set aside for another track is kept only if effects were put on it.
        let has_effects = |t: u32| project.mixer.get(t as usize - 1).is_some_and(|m| m.effects.iter().any(Option::is_some));
        self.inserts.retain(|(for_track, t)| !in_use(*t) && (*for_track == track || has_effects(*t)));
        if let Some((_, insert)) = self.inserts.iter().find(|(t, _)| *t == track) {
            return Some(*insert);
        }
        let set_aside: Vec<u32> = self.inserts.iter().map(|(_, t)| *t).collect();
        let insert = project
            .free_mixer_track()
            .filter(|t| !set_aside.contains(t))
            .or_else(|| (1..=MIXER_INSERTS as u32).find(|t| !in_use(*t) && !set_aside.contains(t)))?;
        self.inserts.push((track, insert));
        Some(insert)
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/* ================================================================== the input */

#[derive(Debug, Clone, Serialize)]
pub struct AudioInputDto {
    name: String,
    channels: u16,
    sample_rate: u32,
    is_default: bool,
}

#[tauri::command(async)]
pub fn list_audio_inputs() -> Vec<AudioInputDto> {
    engine::input_devices()
        .into_iter()
        .map(|d| AudioInputDto { name: d.name, channels: d.channels, sample_rate: d.sample_rate, is_default: d.is_default })
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
pub struct InputSettingsDto {
    /// `None` is the system's default input.
    device: Option<String>,
    /// "auto", "1" (one channel) or "1+2" (a stereo pair).
    source: String,
    gain_db: f32,
    /// "off", "direct" or "effects".
    monitor: String,
    /// The playlist track being recorded, for its effects.
    track: u32,
}

fn parse_source(s: &str) -> InputSource {
    let channel = |s: &str| s.trim().parse::<u16>().ok().filter(|n| *n >= 1).map(|n| n - 1);
    match s.split_once('+') {
        Some((a, _)) => channel(a).map_or(InputSource::Auto, InputSource::Stereo),
        None => channel(s).map_or(InputSource::Auto, InputSource::Mono),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OpenInputDto {
    /// The device that was opened.
    name: String,
    /// The mixer track the recording goes through; `None` when all are in use.
    insert: Option<u32>,
}

/// Opens the microphone, or applies changed settings to it.
#[tauri::command(async)]
pub fn open_audio_input(state: State<AppState>, settings: InputSettingsDto) -> Result<OpenInputDto, String> {
    let (engine, insert) = {
        let mut daw = state.daw.lock().map_err(err)?;
        let DawState { recording, project, engine, .. } = &mut *daw;
        (engine.handle(), recording.insert_for(project, settings.track))
    };
    let config = InputConfig {
        device: settings.device,
        source: parse_source(&settings.source),
        gain: 10f32.powf(settings.gain_db.clamp(-40.0, 24.0) / 20.0),
    };
    let mode = match settings.monitor.as_str() {
        "direct" => Monitor::Direct,
        "effects" => Monitor::Effects,
        _ => Monitor::Off,
    };
    let name = engine.call(move |e| {
        let name = e.open_input(config)?;
        e.send(EngineCommand::SetMonitor { mode, insert });
        Ok::<_, String>(name)
    })??;
    Ok(OpenInputDto { name, insert })
}

/// Lets go of the microphone. Does nothing during a recording.
#[tauri::command(async)]
pub fn close_audio_input(state: State<AppState>) -> Result<(), String> {
    let engine = state.daw.lock().map_err(err)?.engine.handle();
    engine.call(AudioEngine::close_input)
}

/* ================================================================== takes */

#[derive(Debug, Clone, Deserialize)]
pub struct StartRecordingDto {
    track: u32,
    /// Song position in steps; `None` starts right where the song is playing.
    from: Option<f64>,
    count_in_bars: u32,
    /// Record these many bars over and over, every pass its own take.
    loop_bars: Option<f64>,
    offset_ms: f64,
    /// Local date and time for the file name, such as "20261224-183000".
    stamp: String,
}

/// Where the app keeps sounds it makes until the project is saved, which copies them into its file.
pub fn sounds_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let path = app.path();
    let music = path.audio_dir().or_else(|_| path.document_dir()).or_else(|_| path.home_dir()).map_err(err)?;
    Ok(music.join("Ghostnote"))
}

fn recordings_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(sounds_dir(app)?.join("Recordings"))
}

fn new_recording_path(dir: &Path, stamp: &str) -> PathBuf {
    let clean: String = stamp.chars().filter(|c| c.is_ascii_digit() || *c == '-').take(20).collect();
    (1..)
        .map(|n| if n == 1 { format!("{RECORDING_PREFIX}{clean}.wav") } else { format!("{RECORDING_PREFIX}{clean}-{n}.wav") })
        .map(|name| dir.join(name))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(format!("{RECORDING_PREFIX}{clean}.wav")))
}

#[tauri::command(async)]
pub fn start_recording(app: AppHandle, state: State<AppState>, request: StartRecordingDto) -> Result<(), String> {
    let path = new_recording_path(&recordings_dir(&app)?, &request.stamp);
    let playhead = state.telemetry.playhead_step() as f64;
    let (engine, beat_secs, signature) = {
        let mut daw = state.daw.lock().map_err(err)?;
        let DawState { recording, project, .. } = &mut *daw;
        let insert = recording.insert_for(project, request.track);
        recording.target = Some((request.track, insert));
        let from = request.from.unwrap_or(playhead);
        let signature = BeatGrid::new(&daw.project).signature_at(from);
        let beat_secs = signature.beat_steps() * 15.0 / daw.project.tempo_map().bpm_at(from) as f64;
        (daw.engine.handle(), beat_secs, signature)
    };
    engine.call(move |e| {
        e.start_recording(RecordRequest {
            path,
            from: request.from,
            count_in_beats: request.count_in_bars.min(4) * signature.beats as u32,
            loop_steps: request.loop_bars.filter(|b| *b > 0.0).map(|b| b * 16.0),
            offset_ms: request.offset_ms.clamp(-500.0, 500.0),
            beat_secs,
            beats_per_bar: signature.beats as u32,
        })
    })?
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordedDto {
    project: Project,
    /// The new clips, the audible one first. Empty if it was stopped during the count-in.
    clips: Vec<ArrangementClip>,
    name: String,
}

/// Ends the recording and puts it on the playlist.
#[tauri::command(async)]
pub fn stop_recording(state: State<AppState>) -> Result<RecordedDto, String> {
    let engine = state.daw.lock().map_err(err)?.engine.handle();
    let take = engine.call(AudioEngine::finish_recording)??;
    // Reading a long take takes a moment; the rest of the app goes on meanwhile.
    let sample = plugins_builtin::decode_file(&take.path);
    let mut daw = state.daw.lock().map_err(err)?;
    let (track, insert) = daw.recording.target.take().unwrap_or((0, None));
    if take.passes(&daw.project.tempo_map()).is_empty() {
        return Ok(RecordedDto { project: daw.project.clone(), clips: Vec::new(), name: String::new() });
    }
    let key = take.path.to_string_lossy().into_owned();
    daw.sample_cache.insert(key, sample?);
    let before = daw.project.arrangement.clone();
    let params = daw.params_for_plugin(SAMPLER_ID).iter().map(|p| (p.id, p.default_value)).collect();
    let (channel, clips) = add_take(&mut daw.project, &take, track, insert, params);
    let ch = daw.project.channels.iter().find(|c| c.id == channel).cloned().ok_or("The take is gone")?;
    let init = daw.instantiate_for_channel(&ch).ok_or("Could not load the take")?;
    daw.engine.send(EngineCommand::AddChannel(init));
    daw.sync_song();
    update_channel_ids(&state, &daw.project);
    daw.recording.last = Some(LastTake { before, after: daw.project.arrangement.clone(), channel, path: take.path });
    Ok(RecordedDto { project: daw.project.clone(), clips, name: ch.name })
}

/// Adds a take to the project: a sampler channel, a pattern that plays the file, and its clips.
fn add_take(
    project: &mut Project,
    take: &Take,
    track: u32,
    insert: Option<u32>,
    param_values: Vec<(u32, f32)>,
) -> (u32, Vec<ArrangementClip>) {
    let tempo = project.tempo_map();
    let passes = take.passes(&tempo);
    let name = (1..)
        .map(|n| format!("Take {n}"))
        .find(|n| !project.channels.iter().any(|c| &c.name == n))
        .unwrap_or_else(|| "Take".into());
    let id = project.alloc_channel_id();
    project.channels.push(engine::Channel {
        id,
        name: name.clone(),
        plugin_id: SAMPLER_ID.into(),
        // Takes on one track look alike.
        color: CHANNEL_PALETTE[insert.unwrap_or(track) as usize % CHANNEL_PALETTE.len()],
        volume: 0.85,
        pan: 0.0,
        muted: false,
        solo: false,
        param_values,
        mixer_track: insert,
        sample_path: Some(take.path.to_string_lossy().into_owned()),
        stretch: None,
        slices: Vec::new(),
        frozen: None,
        plugin_path: None,
    });
    for pat in &mut project.patterns {
        pat.ensure_track(id);
    }
    let ids: Vec<u32> = project.channels.iter().map(|c| c.id).collect();
    // Long enough for every pass to be heard to its end, whatever tempos it went through.
    let whole = tempo.step(take.seconds);
    let steps = passes.iter().map(|p| p.offset_steps + p.length_steps).fold(whole, f64::max).max(2.0);
    let mut pattern = Pattern::new(name, ((steps / 16.0).ceil() as usize * 16).clamp(16, 64), &ids);
    let note = PianoNote { id: project.alloc_note_id(), pitch: 60, start_step: 0.0, duration_steps: steps as f32, velocity: 0.9 };
    pattern.ensure_track(id).notes.push(note);
    project.patterns.push(pattern);
    let index = project.patterns.len() - 1;
    (id, place_passes(project, track, index, &passes))
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscardedDto {
    project: Project,
    /// The file, which stays where it is.
    file: String,
}

/// Takes the last take off the playlist again, and puts back what it replaced. The file stays in
/// the recordings folder.
#[tauri::command]
pub fn discard_last_take(state: State<AppState>) -> Result<DiscardedDto, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    let last = daw.recording.last.take().ok_or("There is no take to discard")?;
    remove_take(&mut daw.project, &last);
    daw.engine.send(EngineCommand::RemoveChannel(last.channel));
    daw.sync_active_pattern();
    update_channel_ids(&state, &daw.project);
    Ok(DiscardedDto { project: daw.project.clone(), file: last.path.to_string_lossy().into_owned() })
}

fn remove_take(project: &mut Project, last: &LastTake) {
    let plays = |p: &Pattern| p.track(last.channel).is_some_and(|t| !t.notes.is_empty());
    let pattern = project.patterns.iter().position(plays);
    // What it replaced comes back only if nothing was moved since; otherwise just the take itself
    // goes. Choosing which of its passes is heard is not a move.
    let settled = |clips: &[ArrangementClip]| -> Vec<ArrangementClip> {
        clips.iter().map(|c| ArrangementClip { muted: c.muted && Some(c.pattern) != pattern, ..c.clone() }).collect()
    };
    if settled(&project.arrangement) == settled(&last.after) {
        project.arrangement = last.before.clone();
    }
    if let Some(index) = pattern {
        project.delete_pattern(index);
    }
    project.channels.retain(|c| c.id != last.channel);
    for pat in &mut project.patterns {
        pat.tracks.retain(|t| t.channel_id != last.channel);
    }
}

/* ================================================================== timing test */

/// Plays clicks through the speakers and listens to them with the microphone, to find out how
/// late recordings come in. Returns milliseconds.
#[tauri::command(async)]
pub fn measure_record_delay(app: AppHandle, state: State<AppState>) -> Result<f64, String> {
    /// Clicks that are played, and those that are listened to.
    const COUNT_IN: u32 = 12;
    const CLICKS: u32 = 8;
    static RUNS: AtomicU32 = AtomicU32::new(0);

    let (engine, bpm) = {
        let daw = state.daw.lock().map_err(err)?;
        (daw.engine.handle(), daw.project.bpm as f64)
    };
    let dir = app.path().temp_dir().map_err(err)?;
    let path = dir.join(format!("ghostnote-timing-{}-{}.wav", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed)));
    let file = path.clone();
    engine.call(move |e| {
        e.send(EngineCommand::SetMonitor { mode: Monitor::Off, insert: None });
        e.start_recording(RecordRequest { path: file, from: Some(0.0), count_in_beats: COUNT_IN, loop_steps: None, offset_ms: 0.0, beat_secs: 60.0 / bpm, beats_per_bar: 4 })
    })??;
    std::thread::sleep(Duration::from_secs_f64((CLICKS as f64 + 0.7) * 60.0 / bpm));
    let take = engine.call(AudioEngine::finish_recording)?;
    let heard = take.and_then(|take| {
        let audio = plugins_builtin::decode_file(&path)?;
        Ok(AudioEngine::read_timing_test(&audio.left, &take, COUNT_IN, CLICKS, bpm))
    });
    let _ = std::fs::remove_file(&path);
    heard?.ok_or_else(|| {
        "The microphone didn't hear the clicks clearly. Use speakers instead of headphones, turn them up, and keep quiet during the test.".into()
    })
}

/* ================================================================== vocal effects */

#[derive(Debug, Clone, Serialize)]
pub struct VocalChainDto {
    id: String,
    name: String,
    about: String,
    effects: Vec<String>,
}

#[tauri::command]
pub fn vocal_chains(state: State<AppState>) -> Result<Vec<VocalChainDto>, String> {
    let daw = state.daw.lock().map_err(err)?;
    let name = |id: &str| daw.registry.find(id).map_or_else(|| id.to_string(), |e| e.metadata.name.clone());
    Ok(VOCAL_CHAINS
        .iter()
        .map(|c| VocalChainDto {
            id: c.id.into(),
            name: c.name.into(),
            about: c.about.into(),
            effects: c.effects.iter().map(|e| name(e.plugin_id)).collect(),
        })
        .collect())
}

/// The key and scale of the song as values for Ghostnote Tune and Ghostnote Harmony.
fn key_values(project: &Project) -> Option<[(u32, f32); 2]> {
    song_key(project).map(|k| [(0, k.root as f32), (1, if k.minor { 2.0 } else { 1.0 })])
}

#[derive(Debug, Clone, Serialize)]
pub struct SongKeyDto {
    key: f32,
    scale: f32,
}

/// The key of the song, worked out from its notes. `None` if there are too few.
#[tauri::command]
pub fn detect_song_key(state: State<AppState>) -> Result<Option<SongKeyDto>, String> {
    let daw = state.daw.lock().map_err(err)?;
    Ok(key_values(&daw.project).map(|[k, s]| SongKeyDto { key: k.1, scale: s.1 }))
}

/// Puts a ready-made chain on a mixer track (`bus` 1–16), in the song's key. Vocal effects that
/// are already there are replaced; anything else stays, after the chain.
#[tauri::command]
pub fn apply_vocal_chain(state: State<AppState>, bus: usize, chain: Option<String>) -> Result<Project, String> {
    let mut daw = state.daw.lock().map_err(err)?;
    if bus == 0 || bus > MIXER_INSERTS {
        return Err("Pick a mixer track for the voice first".into());
    }
    let chosen = match &chain {
        Some(id) => VOCAL_CHAINS.iter().find(|c| c.id == id).ok_or("No such vocal chain")?.effects,
        None => &[],
    };
    let key = key_values(&daw.project);
    let mut slots = Vec::new();
    for e in chosen {
        let name = daw.registry.find(e.plugin_id).map(|r| r.metadata.name.clone()).ok_or("An effect is missing")?;
        let mut fx = EffectSlot {
            plugin_id: e.plugin_id.into(),
            name,
            enabled: true,
            param_values: daw.params_for_plugin(e.plugin_id).iter().map(|p| (p.id, p.default_value)).collect(),
            plugin_path: None,
            mix: 1.0,
            sidechain: None,
        };
        e.values.iter().for_each(|(id, v)| fx.set_param_value(*id, *v));
        if [TUNE_ID, HARMONY_ID].contains(&e.plugin_id) {
            key.iter().flatten().for_each(|(id, v)| fx.set_param_value(*id, *v));
        }
        slots.push(fx);
    }
    let ours = |id: &str| VOCAL_CHAINS.iter().flat_map(|c| c.effects).any(|e| e.plugin_id == id);
    let effects = &daw.project.mixer[bus - 1].effects;
    if effects.iter().flatten().any(|e| e.plugin_id.starts_with("ext.")) {
        // Moving a VST would reload it and lose what was changed in its window.
        return Err("This mixer track has VST effects on it. Remove them first, or add the vocal effects one by one.".into());
    }
    slots.extend(effects.iter().flatten().filter(|e| !ours(&e.plugin_id)).cloned());
    if slots.len() > FX_SLOTS {
        return Err("There isn't enough room on this mixer track. Remove an effect first.".into());
    }
    let mut chain: Vec<Option<EffectSlot>> = slots.into_iter().map(Some).collect();
    chain.resize(FX_SLOTS, None);
    for (slot, fx) in chain.iter().enumerate() {
        daw.release_fx_editor(bus, slot);
        let plugin = match fx {
            Some(fx) => Some(daw.instantiate_fx(bus, slot, fx)?),
            None => None,
        };
        let (enabled, mix) = fx.as_ref().map_or((false, 1.0), |f| (f.enabled, f.mix));
        daw.engine.send(EngineCommand::SetFxSlot { bus, slot, plugin, enabled, mix });
    }
    daw.project.mixer[bus - 1].effects = chain;
    daw.sync_routing();
    Ok(daw.project.clone())
}

/// Live values of an effect, for its window.
#[tauri::command]
pub fn get_fx_meters(state: State<AppState>, bus: usize, slot: usize) -> [f32; 4] {
    state.telemetry.fx_meters(bus, slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(n: u32) -> Take {
        Take {
            path: PathBuf::from(format!("C:/rec/rec-{n}.wav")),
            sample_rate: 48_000,
            seconds: 10.0,
            start_seconds: 2.0,
            start_step: 32.0,
            loop_steps: None,
        }
    }

    #[test]
    fn a_take_can_be_taken_back() {
        let mut p = Project::starter();
        let original = p.to_json().unwrap();
        let mut state = RecordState::default();
        let insert = state.insert_for(&p, 5);
        let before = p.arrangement.clone();
        let (channel, clips) = add_take(&mut p, &take(1), 5, insert, Vec::new());
        // 120 BPM or not: the take starts at bar 3 and hides its two seconds of count-in.
        assert_eq!((clips[0].track, clips[0].bar), (5, 2.0));
        assert!((clips[0].offset_bars - 2.0 * p.bpm as f64 / 240.0).abs() < 1.0e-9);
        assert_eq!(p.channels.last().unwrap().mixer_track, insert);
        // The next one on this track gets the same effects.
        assert_eq!(state.insert_for(&p, 5), insert);
        let other = state.insert_for(&p, 6);
        assert_ne!(other, insert);
        // Only looking at a track doesn't use up a mixer track.
        assert_eq!(state.insert_for(&p, 7), other);

        let last = LastTake { before, after: p.arrangement.clone(), channel, path: PathBuf::new() };
        remove_take(&mut p, &last);
        let (now, then) = (p, Project::from_json(&original).unwrap());
        assert_eq!(now.arrangement, then.arrangement);
        assert_eq!(now.channels.len(), then.channels.len());
        assert_eq!(now.patterns.len(), then.patterns.len());
    }

    #[test]
    fn choosing_a_pass_still_lets_the_older_take_come_back() {
        let mut p = Project::starter();
        let mut state = RecordState::default();
        let insert = state.insert_for(&p, 5);
        add_take(&mut p, &take(1), 5, insert, Vec::new());
        let before = p.arrangement.clone();
        let again = Take { loop_steps: Some(16.0), ..take(2) };
        let (channel, clips) = add_take(&mut p, &again, 5, insert, Vec::new());
        assert!(clips.len() > 1);
        let last = LastTake { before: before.clone(), after: p.arrangement.clone(), channel, path: PathBuf::new() };
        for c in &mut p.arrangement {
            if clips.iter().any(|n| n.id == c.id) {
                c.muted = c.id != clips[1].id;
            }
        }
        remove_take(&mut p, &last);
        assert_eq!(p.arrangement, before);
    }

    #[test]
    fn sources_are_read_from_their_names() {
        assert_eq!(parse_source("auto"), InputSource::Auto);
        assert_eq!(parse_source("2"), InputSource::Mono(1));
        assert_eq!(parse_source("3+4"), InputSource::Stereo(2));
        assert_eq!(parse_source("0"), InputSource::Auto);
    }

    #[test]
    fn file_names_cant_leave_the_folder() {
        let p = new_recording_path(Path::new("C:/rec"), "../../2026-12\\x");
        assert_eq!(p, Path::new("C:/rec").join("rec-2026-12.wav"));
    }
}
