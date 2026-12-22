//! What sampler channels play: stretching their audio to the song, and cutting it into slices.
//!
//! A channel starts with the audio it can have right away. When it should be another length, a
//! worker thread makes that version and hands it to the playing sampler, so neither the interface
//! nor the audio waits.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use engine::{Channel, EngineCommand, Project, SampleStretch};
use plugins_builtin::{SAMPLER_ID, SampleData, Sound, SoundSlot, stretch};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use super::{AppState, DawState, update_channel_ids};

/// While the tempo is being dragged, wait for it to rest this long.
const REST: Duration = Duration::from_millis(180);
/// Stretched versions kept, so going back to a tempo is instant.
const KEPT: usize = 24;
/// One octave of drum pads is common; this is as many as fit above the root note.
const MAX_SLICES: usize = 64;

type Version = (String, u64);

/// What a live sampler was last given.
struct Live {
    slot: SoundSlot,
    version: Version,
    slices: Vec<f32>,
}

pub struct Samples {
    live: HashMap<u32, Live>,
    stretched: HashMap<Version, SampleData>,
    wake: Sender<()>,
    /// Until the worker starts.
    sleeping: Option<Receiver<()>>,
}

impl Default for Samples {
    fn default() -> Self {
        let (wake, rx) = channel();
        Self { live: HashMap::new(), stretched: HashMap::new(), wake, sleeping: Some(rx) }
    }
}

impl Samples {
    /// Forgets stretched audio: the files may have changed.
    pub fn clear(&mut self) {
        self.stretched.clear();
    }

    fn keep(&mut self, version: Version, audio: SampleData) {
        if self.stretched.len() >= KEPT {
            self.stretched.clear();
        }
        self.stretched.insert(version, audio);
    }
}

fn version(ch: &Channel, bpm: f32) -> Option<(Version, f64)> {
    let path = ch.sample_path.clone().filter(|_| ch.plugin_id == SAMPLER_ID)?;
    let ratio = ch.stretch_ratio(bpm);
    Some(((path, ratio.to_bits()), ratio))
}

struct Job {
    channel: u32,
    version: Version,
    ratio: f64,
    slices: Vec<f32>,
    /// The original, and the stretched audio if there is some already.
    original: SampleData,
    ready: Option<SampleData>,
}

impl DawState {
    /// The sound of a sampler that starts to play now, and the way to replace it. If it still has
    /// to be stretched, it plays as it is until the worker is done.
    pub(crate) fn live_sound(&mut self, ch: &Channel) -> Result<(Sound, SoundSlot), String> {
        let ((path, bits), ratio) = version(ch, self.project.bpm).ok_or("Sampler channel has no sample")?;
        let original = self.load_sample(&path)?;
        let ready = if ratio == 1.0 { Some(original.clone()) } else { self.samples.stretched.get(&(path.clone(), bits)).cloned() };
        let (audio, ratio) = match ready {
            Some(audio) => (audio, ratio),
            None => {
                self.refresh_samples();
                (original, 1.0)
            }
        };
        let slot = SoundSlot::default();
        let live = Live { slot: slot.clone(), version: (path, ratio.to_bits()), slices: ch.slices.clone() };
        self.samples.live.insert(ch.id, live);
        Ok((Sound::new(audio, ratio, &ch.slices), slot))
    }

    /// The sound for an export, stretched here and now.
    pub(crate) fn render_sound(&mut self, ch: &Channel, bpm: f32) -> Result<Sound, String> {
        let (version, ratio) = version(ch, bpm).ok_or("Sampler channel has no sample")?;
        let original = self.load_sample(&version.0)?;
        let audio = match self.samples.stretched.get(&version) {
            Some(audio) => audio.clone(),
            None if ratio == 1.0 => original,
            None => {
                let audio = stretch::stretch(&original, ratio);
                self.samples.keep(version, audio.clone());
                audio
            }
        };
        Ok(Sound::new(audio, ratio, &ch.slices))
    }

    /// Call when the tempo, a stretch or slices changed: live samplers get their new sound soon.
    pub(crate) fn refresh_samples(&self) {
        let _ = self.samples.wake.send(());
    }

    /// Live samplers that don't play what the project says.
    fn stale_samples(&mut self) -> Vec<Job> {
        let bpm = self.project.bpm;
        let channels = self.project.channels.clone();
        let ids: HashSet<u32> = channels.iter().map(|c| c.id).collect();
        self.samples.live.retain(|id, _| ids.contains(id));
        let mut jobs = Vec::new();
        for ch in channels {
            let Some((version, ratio)) = version(&ch, bpm) else { continue };
            let Some(live) = self.samples.live.get(&ch.id) else { continue };
            if live.version == version && live.slices == ch.slices {
                continue;
            }
            let Ok(original) = self.load_sample(&version.0) else { continue };
            let ready = if ratio == 1.0 { Some(original.clone()) } else { self.samples.stretched.get(&version).cloned() };
            jobs.push(Job { channel: ch.id, version, ratio, slices: ch.slices, original, ready });
        }
        jobs
    }
}

/// Starts the thread that stretches audio for live samplers.
pub fn start(app: AppHandle) {
    let Some(rx) = app.state::<AppState>().daw.lock().ok().and_then(|mut daw| daw.samples.sleeping.take()) else { return };
    let run = move || {
        while rx.recv().is_ok() {
            while rx.recv_timeout(REST).is_ok() {}
            let state = app.state::<AppState>();
            let Ok(jobs) = state.daw.lock().map(|mut daw| daw.stale_samples()) else { return };
            for job in jobs {
                let audio = job.ready.unwrap_or_else(|| stretch::stretch(&job.original, job.ratio));
                let sound = Sound::new(audio.clone(), job.ratio, &job.slices);
                let Ok(mut daw) = state.daw.lock() else { return };
                if job.ratio != 1.0 {
                    daw.samples.keep(job.version.clone(), audio);
                }
                // A newer change may have come meanwhile; it has woken us again, so this is only
                // a step on the way. A sampler with another file must not get this one, though.
                let Some(live) = daw.samples.live.get_mut(&job.channel).filter(|l| l.version.0 == job.version.0) else { continue };
                live.version = job.version;
                live.slices = job.slices;
                let slot = live.slot.clone();
                drop(daw);
                slot.swap(sound);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("samples".into()).spawn(run) {
        log::warn!("Samples can't be stretched: {e}");
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// A sampler channel's original audio. Decodes without holding up the rest of the app.
fn original(state: &AppState, channel_id: u32) -> Result<SampleData, String> {
    let path = {
        let daw = state.daw.lock().map_err(err)?;
        let ch = daw.project.channels.iter().find(|c| c.id == channel_id).ok_or("That channel is gone")?;
        let path = ch.sample_path.clone().filter(|_| ch.plugin_id == SAMPLER_ID).ok_or("This channel doesn't play a sample")?;
        if let Some(data) = daw.sample_cache.get(&path) {
            return Ok(data.clone());
        }
        path
    };
    let data = plugins_builtin::decode_file(Path::new(&path))?;
    state.daw.lock().map_err(err)?.sample_cache.insert(path, data.clone());
    Ok(data)
}

fn seconds(sample: &SampleData) -> f64 {
    sample.len() as f64 / sample.sample_rate.max(1.0) as f64
}

#[derive(Debug, Clone, Serialize)]
pub struct SampleInfoDto {
    /// Length of the file in seconds.
    duration: f64,
    /// The tempo it seems to have, if one can be heard.
    tempo: Option<f32>,
}

#[tauri::command(async)]
pub fn sample_info(state: State<AppState>, channel_id: u32) -> Result<SampleInfoDto, String> {
    let sample = original(&state, channel_id)?;
    Ok(SampleInfoDto { duration: seconds(&sample), tempo: stretch::guess_tempo(&sample) })
}

/// Where the hits are, in seconds of the file. `sensitivity` is 0 to 1.
#[tauri::command(async)]
pub fn detect_slices(state: State<AppState>, channel_id: u32, sensitivity: f32) -> Result<Vec<f32>, String> {
    Ok(stretch::detect_hits(&original(&state, channel_id)?, sensitivity, MAX_SLICES))
}

#[tauri::command(async)]
pub fn set_sample_stretch(state: State<AppState>, channel_id: u32, stretch: Option<SampleStretch>) -> Result<Project, String> {
    if stretch.is_some_and(|s| !(20.0..=400.0).contains(&s.source_bpm) || !(0.25..=4.0).contains(&s.ratio)) {
        return Err("The tempo must be 20 to 400, and the length 25% to 400%".into());
    }
    let length = seconds(&original(&state, channel_id)?);
    let mut daw = state.daw.lock().map_err(err)?;
    daw.project.set_stretch(channel_id, stretch, length);
    daw.refresh_samples();
    daw.sync_active_pattern();
    daw.sync_song();
    Ok(daw.project.clone())
}

#[derive(Debug, Clone, Serialize)]
pub struct SlicedDto {
    project: Project,
    /// The channel that plays the slices: a new one if the original is used elsewhere.
    channel_id: u32,
}

/// Cuts the sample at `slices` (seconds of the file) and writes them to the active pattern.
#[tauri::command(async)]
pub fn slice_to_pattern(state: State<AppState>, channel_id: u32, slices: Vec<f32>) -> Result<SlicedDto, String> {
    let length = seconds(&original(&state, channel_id)?);
    let slices = clean_slices(slices, length)?;
    let mut daw = state.daw.lock().map_err(err)?;
    if daw.project.channels.iter().any(|c| c.id == channel_id && daw.project.is_frozen(c)) {
        return Err("Unfreeze this channel first".into());
    }
    let id = daw.project.write_slices(channel_id, slices, length).ok_or("That channel is gone")?;
    if id != channel_id {
        let ch = daw.project.channels.iter().find(|c| c.id == id).cloned().ok_or("That channel is gone")?;
        let init = daw.instantiate_for_channel(&ch).ok_or("Could not create the sampler")?;
        daw.engine.send(EngineCommand::AddChannel(init));
    }
    daw.refresh_samples();
    daw.sync_active_pattern();
    daw.sync_song();
    update_channel_ids(&state, &daw.project);
    Ok(SlicedDto { project: daw.project.clone(), channel_id: id })
}

fn clean_slices(mut slices: Vec<f32>, length: f64) -> Result<Vec<f32>, String> {
    slices.retain(|s| s.is_finite() && *s >= 0.0 && (*s as f64) < length - 0.005);
    slices.sort_by(f32::total_cmp);
    slices.dedup_by(|a, b| *a - *b < 0.005);
    slices.truncate(MAX_SLICES);
    if slices.is_empty() { Err("There is nothing to slice".into()) } else { Ok(slices) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_are_sorted_and_inside_the_sample() {
        assert_eq!(clean_slices(vec![1.0, 0.0, f32::NAN, 0.001, 5.0, -1.0], 2.0).unwrap(), [0.0, 1.0]);
        assert!(clean_slices(vec![9.0], 2.0).is_err());
        assert_eq!(clean_slices((0..200).map(|i| i as f32 * 0.1).collect(), 60.0).unwrap().len(), MAX_SLICES);
    }
}
