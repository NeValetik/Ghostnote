//! Built-in sampler: plays a decoded audio file, pitched by MIDI note relative to a root note.
//!
//! Unlike the other built-ins it is not a `DspfPlugin`: it needs the decoded sample, so the
//! host creates it directly with [`SamplerInstance::new`] after [`decode_file`].

use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Mutex};

use dspf_api::{DspfEvent, DspfEventKind, DspfHostInfo};
use dspf_host::{ParamInfo, PluginInstance};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Plugin id stored on sampler channels.
pub const SAMPLER_ID: &str = "org.depeche.sampler";

/// Longest file the sampler will load, to keep memory bounded. Whole songs go on the playlist.
const MAX_SECONDS: f32 = 600.0;
const MAX_VOICES: usize = 16;

const P_GAIN: u32 = 0;
const P_ROOT: u32 = 1;
const P_ATTACK: u32 = 2;
const P_RELEASE: u32 = 3;
const P_ONE_SHOT: u32 = 4;
// Saved in projects by id: only ever add to the end.
const P_START: u32 = 5;
const P_END: u32 = 6;
const P_REVERSE: u32 = 7;
const P_LOOP: u32 = 8;
const P_CUTOFF: u32 = 9;
const P_RESONANCE: u32 = 10;
const P_FADE_IN: u32 = 11;
const P_FADE_OUT: u32 = 12;

/// The filter is out of the way at its highest setting.
const CUTOFF_OPEN: f32 = 20_000.0;
/// A loop's end overlaps its beginning by this much, so it doesn't click.
const LOOP_FADE_SECONDS: f64 = 0.01;
/// Middle C, whatever the root note is: that only says how the whole sample is pitched.
const FIRST_SLICE: u8 = 60;

/// Decoded stereo audio shared between sampler instances.
#[derive(Clone)]
pub struct SampleData {
    pub left: Arc<Vec<f32>>,
    pub right: Arc<Vec<f32>>,
    pub sample_rate: f32,
}

impl SampleData {
    pub fn len(&self) -> usize {
        self.left.len()
    }

    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }
}

/// What a sampler plays: audio, and the slices of it when it is cut up. Slice `n` is played by
/// the note `FIRST_SLICE + n`, always at the original speed. In a song with several tempos there
/// is a version of it for each.
#[derive(Clone)]
pub struct Sound(Arc<Vec<Version>>);

struct Version {
    /// In beats per minute.
    tempo: f32,
    data: SampleData,
    /// Where each slice starts, in frames, ascending. Empty: the whole sample, pitched by note.
    slices: Vec<f64>,
}

impl Sound {
    /// `audio` is the sample after stretching by `ratio`; `slices` are in seconds of the original.
    pub fn new(audio: SampleData, ratio: f64, slices: &[f32]) -> Self {
        Self::with_tempos(vec![(0.0, audio, ratio)], slices)
    }

    /// The sample as it is at each tempo, with what it was stretched by. At least one; the first
    /// is for notes that don't say which they want.
    pub fn with_tempos(versions: Vec<(f32, SampleData, f64)>, slices: &[f32]) -> Self {
        Self(Arc::new(versions.into_iter().map(|(tempo, audio, ratio)| Version::new(tempo, audio, ratio, slices)).collect()))
    }

    fn nearest(&self, tempo: Option<f32>) -> usize {
        let Some(tempo) = tempo else { return 0 };
        let off = |i: &usize| (self.0[*i].tempo - tempo).abs();
        (0..self.0.len()).min_by(|a, b| off(a).total_cmp(&off(b))).unwrap_or(0)
    }
}

impl Version {
    fn new(tempo: f32, audio: SampleData, ratio: f64, slices: &[f32]) -> Self {
        let last = audio.len().saturating_sub(1) as f64;
        let mut frames: Vec<f64> = slices
            .iter()
            .map(|s| (*s as f64 * ratio * audio.sample_rate as f64).max(0.0))
            .filter(|f| *f < last)
            .collect();
        frames.sort_by(f64::total_cmp);
        frames.dedup();
        Self { tempo, data: audio, slices: frames }
    }
}

impl From<SampleData> for Sound {
    fn from(data: SampleData) -> Self {
        Self::new(data, 1.0, &[])
    }
}

#[derive(Default)]
struct Exchange {
    /// On its way to the sampler.
    next: Option<Sound>,
    /// What the sampler played before. Dropped here, not on the audio thread.
    old: Option<Sound>,
}

/// Gives a playing sampler another version of its sound, such as one stretched to a new tempo.
/// Notes that are sounding carry on from the same place in it.
#[derive(Clone, Default)]
pub struct SoundSlot(Arc<Mutex<Exchange>>);

impl SoundSlot {
    /// Host side. Never makes the audio thread wait: that side only tries the lock.
    pub fn swap(&self, sound: Sound) {
        let mut sound = Some(sound);
        while sound.is_some() {
            if let Ok(mut x) = self.0.try_lock() {
                let done = (x.old.take(), std::mem::replace(&mut x.next, sound.take()));
                drop(x);
                drop(done);
            } else {
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
    }
}

/// Decodes wav, flac, mp3, ogg/vorbis or aiff into stereo f32 (mono is duplicated).
pub fn decode_file(path: &Path) -> Result<SampleData, String> {
    let file = File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("Unsupported audio file: {e}"))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or("Audio file has no playable track")?
        .clone();
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Unsupported codec: {e}"))?;

    let sample_rate = track.codec_params.sample_rate.unwrap_or(44_100) as f32;
    let max_frames = (sample_rate * MAX_SECONDS) as usize;
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(format!("Decode failed: {e}")),
        };
        if packet.track_id() != track.id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A corrupt packet: skip it, like most players do.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("Decode failed: {e}")),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let sb = buf.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if sb.capacity() < decoded.capacity() * channels {
            *sb = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        sb.copy_interleaved_ref(decoded);
        for frame in sb.samples().chunks(channels) {
            let l = frame[0];
            let r = if channels > 1 { frame[1] } else { l };
            left.push(l);
            right.push(r);
        }
        if left.len() >= max_frames {
            left.truncate(max_frames);
            right.truncate(max_frames);
            break;
        }
    }

    if left.is_empty() {
        return Err("Audio file is empty".into());
    }
    Ok(SampleData {
        left: Arc::new(left),
        right: Arc::new(right),
        sample_rate,
    })
}

/// Parameters every sampler channel exposes.
pub fn sampler_params() -> Vec<ParamInfo> {
    let p = |id, name: &str, unit: &str, min, max, default_value| ParamInfo {
        id,
        name: name.into(),
        unit: unit.into(),
        min,
        max,
        default_value,
    };
    vec![
        p(P_GAIN, "Gain", "dB", -24.0, 12.0, 0.0),
        p(P_ROOT, "Root", "note", 24.0, 96.0, 60.0),
        p(P_ATTACK, "Attack", "ms", 0.0, 200.0, 1.0),
        p(P_RELEASE, "Release", "ms", 5.0, 2000.0, 80.0),
        p(P_ONE_SHOT, "One-shot", "", 0.0, 1.0, 1.0),
        p(P_START, "Start", "%", 0.0, 100.0, 0.0),
        p(P_END, "End", "%", 0.0, 100.0, 100.0),
        p(P_REVERSE, "Reverse", "Off|On", 0.0, 1.0, 0.0),
        p(P_LOOP, "Loop", "Off|On", 0.0, 1.0, 0.0),
        p(P_CUTOFF, "Cutoff", "Hz", 40.0, CUTOFF_OPEN, CUTOFF_OPEN),
        p(P_RESONANCE, "Resonance", "%", 0.0, 100.0, 0.0),
        p(P_FADE_IN, "Fade in", "ms", 0.0, 10_000.0, 0.0),
        p(P_FADE_OUT, "Fade out", "ms", 0.0, 10_000.0, 0.0),
    ]
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    note: u8,
    /// The part of the sample this note plays: `width` frames from `from`.
    from: f64,
    width: f64,
    /// How far into that part it is, in source frames. Backwards playback counts from its end.
    pos: f64,
    /// Where a cropped note stops, counted like `pos`.
    end: f64,
    step: f64,
    velocity: f32,
    env: f32,
    releasing: bool,
    /// Gone round a loop, so the fade-in is over.
    looped: bool,
    filter: [f32; 4],
    age: u64,
    fade: Option<ClipFade>,
    /// Samples since the note began, unlike `pos` not turned back by a loop.
    played: f64,
    /// The tempo the note asked for, and which version of the sound that is.
    tempo: Option<f32>,
    version: usize,
}

/// Fades of the playlist clip a note belongs to, in output samples.
#[derive(Clone, Copy, Default)]
struct ClipFade {
    fade_in: f64,
    fade_out: f64,
    /// How much of the clip was over when the note began, and how much there was to go.
    before: f64,
    left: f64,
}

impl ClipFade {
    /// Two of these over each other keep the loudness even (equal power).
    #[inline]
    fn gain(&self, played: f64) -> f32 {
        let part = |done: f64, len: f64| if len > 0.0 { (done / len).clamp(0.0, 1.0) } else { 1.0 };
        let (a, b) = (part(self.before + played, self.fade_in), part(self.left - played, self.fade_out));
        if a >= 1.0 && b >= 1.0 {
            return 1.0;
        }
        ((a * std::f64::consts::FRAC_PI_2).sin() * (b * std::f64::consts::FRAC_PI_2).sin()) as f32
    }
}

impl Voice {
    const IDLE: Voice = Voice {
        active: false,
        note: 0,
        from: 0.0,
        width: 0.0,
        pos: 0.0,
        end: f64::INFINITY,
        step: 1.0,
        velocity: 0.0,
        env: 0.0,
        releasing: false,
        looped: false,
        filter: [0.0; 4],
        age: 0,
        fade: None,
        played: 0.0,
        tempo: None,
        version: 0,
    };

    /// Moves `pos` back into a loop that is `width` long and overlaps itself by `fade`.
    fn wrap(&mut self, fade: f64) {
        let round = self.width - fade;
        if self.pos >= self.width && round > 0.0 {
            self.pos = fade + (self.pos - self.width) % round;
            self.looped = true;
        }
    }
}

/// Reads between two frames, clear of the last one.
#[inline]
fn read(src: &[f32], at: f64) -> f32 {
    let i = (at.max(0.0) as usize).min(src.len() - 2);
    let frac = (at - i as f64) as f32;
    src[i] + (src[i + 1] - src[i]) * frac
}

/// Resonant low-pass (state-variable, stable while its cutoff moves).
struct LowPass {
    a1: f32,
    a2: f32,
    a3: f32,
}

impl LowPass {
    fn new(cutoff: f32, resonance: f32, sample_rate: f32) -> Self {
        let g = (std::f32::consts::PI * (cutoff / sample_rate).min(0.49)).tan();
        // From no peak at all to a strong one, short of ringing by itself.
        let k = 1.414 * (1.0 - 0.95 * (resonance / 100.0));
        let a1 = 1.0 / (1.0 + g * (g + k));
        Self { a1, a2: g * a1, a3: g * g * a1 }
    }

    #[inline]
    fn run(&self, state: &mut [f32], x: f32) -> f32 {
        let v3 = x - state[1];
        let v1 = self.a1 * state[0] + self.a2 * v3;
        let v2 = state[1] + self.a2 * state[0] + self.a3 * v3;
        state[0] = 2.0 * v1 - state[0];
        state[1] = 2.0 * v2 - state[1];
        v2
    }
}

pub struct SamplerInstance {
    sound: Sound,
    slot: SoundSlot,
    params: Vec<ParamInfo>,
    values: Vec<f32>,
    sample_rate: f32,
    voices: [Voice; MAX_VOICES],
    clock: u64,
    /// Region (start, length in seconds) for the next note-on.
    next_start: f64,
    next_len: Option<f64>,
    /// Its clip's fades: in, out, and the clip before and after the region, in seconds.
    next_fade: Option<[f64; 4]>,
    /// The tempo whose version of the sound the next note plays.
    next_tempo: Option<f32>,
    /// What the pitch wheel multiplies the speed by.
    bend: f64,
}

impl SamplerInstance {
    pub fn new(sound: impl Into<Sound>, sample_rate: f32) -> Self {
        Self::with_slot(sound.into(), sample_rate, SoundSlot::default())
    }

    /// A sampler whose sound can be replaced through `slot` while it plays.
    pub fn with_slot(sound: Sound, sample_rate: f32, slot: SoundSlot) -> Self {
        let params = sampler_params();
        let values = params.iter().map(|p| p.default_value).collect();
        Self {
            sound,
            slot,
            params,
            values,
            sample_rate,
            voices: [Voice::IDLE; MAX_VOICES],
            clock: 0,
            next_start: 0.0,
            next_len: None,
            next_fade: None,
            next_tempo: None,
            bend: 1.0,
        }
    }

    fn value(&self, id: u32) -> f32 {
        self.values.get(id as usize).copied().unwrap_or(0.0)
    }

    fn is_on(&self, id: u32) -> bool {
        self.value(id) >= 0.5
    }

    /// The part of the sample a note plays, as (first frame, frames), and how much it is
    /// transposed in semitones. `None` for a note no slice belongs to.
    fn part(&self, version: usize, note: u8) -> Option<(f64, f64, f64)> {
        let Version { data, slices, .. } = &self.sound.0[version];
        let last = data.len().saturating_sub(1) as f64;
        if slices.is_empty() {
            let from = self.value(P_START) as f64 / 100.0 * last;
            let to = self.value(P_END) as f64 / 100.0 * last;
            return Some((from, (to - from).max(0.0), note as f64 - self.value(P_ROOT).round() as f64));
        }
        let n = note.checked_sub(FIRST_SLICE)? as usize;
        let from = *slices.get(n)?;
        Some((from, slices.get(n + 1).copied().unwrap_or(last) - from, 0.0))
    }

    /// Takes a replacement sound, if the host has left one.
    fn receive(&mut self) {
        let Ok(mut x) = self.slot.0.try_lock() else { return };
        // Not until the host has cleared the last one away: it must not be dropped here.
        if x.old.is_some() {
            return;
        }
        let Some(next) = x.next.take() else { return };
        // The lock is held to the end, so that the old sound can't go away meanwhile.
        let old = &*x.old.insert(std::mem::replace(&mut self.sound, next));
        for i in 0..MAX_VOICES {
            if !self.voices[i].active {
                continue;
            }
            let Voice { tempo, version, note, .. } = self.voices[i];
            let now = self.sound.nearest(tempo);
            match self.part(now, note) {
                Some((from, width, _)) => {
                    let scale = self.sound.0[now].data.len() as f64 / old.0[version].data.len().max(1) as f64;
                    let v = &mut self.voices[i];
                    v.version = now;
                    v.pos *= scale;
                    v.end *= scale;
                    (v.from, v.width) = (from, width);
                }
                None => self.voices[i].active = false,
            }
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        let (skip, length) = (std::mem::take(&mut self.next_start), self.next_len.take());
        let fade = self.next_fade.take().zip(length).map(|([fade_in, fade_out, before, after], len)| {
            let rate = self.sample_rate as f64;
            ClipFade { fade_in: fade_in * rate, fade_out: fade_out * rate, before: before * rate, left: (len + after) * rate }
        });
        let tempo = self.next_tempo.take();
        let version = self.sound.nearest(tempo);
        let Some((from, width, semitones)) = self.part(version, note) else { return };
        let step = 2f64.powf(semitones / 12.0) * self.sound.0[version].data.sample_rate as f64 / self.sample_rate as f64;
        let slot = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                // Steal the oldest voice.
                (0..MAX_VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0)
            });
        self.clock += 1;
        // A crop from the left starts mid-recording, so it always fades in.
        let start = skip.max(0.0);
        let frames_per_sec = self.sample_rate as f64 * step;
        let end = length.map_or(f64::INFINITY, |len| (start + len) * frames_per_sec);
        let instant_attack = self.value(P_ATTACK) <= 0.0 && start == 0.0;
        self.voices[slot] = Voice {
            active: true,
            note,
            from,
            width,
            pos: start * frames_per_sec,
            end,
            step,
            velocity,
            env: if instant_attack { 1.0 } else { 0.0 },
            releasing: false,
            looped: false,
            filter: [0.0; 4],
            age: self.clock,
            fade,
            played: 0.0,
            tempo,
            version,
        };
    }

    fn note_off(&mut self, note: u8) {
        // A loop would never end by itself, so it always listens to note-offs.
        if self.is_on(P_ONE_SHOT) && !self.is_on(P_LOOP) {
            return;
        }
        for v in self.voices.iter_mut().filter(|v| v.active && v.note == note) {
            v.releasing = true;
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let gain = 10f32.powf(self.value(P_GAIN) / 20.0);
        let attack_inc = 1.0 / (self.value(P_ATTACK).max(0.01) * 0.001 * self.sample_rate);
        let release_dec = 1.0 / (self.value(P_RELEASE).max(1.0) * 0.001 * self.sample_rate);
        let looping = self.is_on(P_LOOP);
        let reverse = self.is_on(P_REVERSE);
        let cutoff = self.value(P_CUTOFF);
        let filter = (cutoff < CUTOFF_OPEN).then(|| LowPass::new(cutoff, self.value(P_RESONANCE), self.sample_rate));
        let (fade_in, fade_out) = (self.value(P_FADE_IN) as f64, self.value(P_FADE_OUT) as f64);
        let sample_rate = self.sample_rate as f64;
        let bend = self.bend;

        for v in self.voices.iter_mut().filter(|v| v.active) {
            let Version { data, slices, .. } = &self.sound.0[v.version];
            if data.len() < 2 {
                continue;
            }
            let (src_l, src_r) = (&data.left[..], &data.right[..]);
            let loop_fade = (LOOP_FADE_SECONDS * data.sample_rate as f64).min(v.width / 4.0);
            // Too short a loop would be a buzz, and an empty one would never end.
            let looping = looping && v.width >= 64.0;
            let (from, width) = (v.from, v.width);
            let place = move |pos: f64| if reverse { from + width - pos } else { from + pos };
            let per_ms = v.step * 0.001 * sample_rate;
            // A slice ends in the middle of the sound, so it is faded like a crop.
            let stop = if slices.is_empty() || looping { v.end } else { v.end.min(v.width) };
            for (out_l, out_r) in left.iter_mut().zip(right.iter_mut()) {
                if looping {
                    v.wrap(loop_fade);
                }
                if v.pos >= v.width || v.pos >= stop {
                    v.active = false;
                    break;
                }
                if v.releasing {
                    v.env -= release_dec;
                    if v.env <= 0.0 {
                        v.active = false;
                        break;
                    }
                } else if v.env < 1.0 {
                    v.env = (v.env + attack_inc).min(1.0);
                }
                let mut l = read(src_l, place(v.pos));
                let mut r = read(src_r, place(v.pos));
                let into_fade = v.pos - (v.width - loop_fade);
                if looping && into_fade > 0.0 {
                    let mix = (into_fade / loop_fade) as f32;
                    l += (read(src_l, place(into_fade)) - l) * mix;
                    r += (read(src_r, place(into_fade)) - r) * mix;
                }
                if let Some(f) = &filter {
                    l = f.run(&mut v.filter[..2], l);
                    r = f.run(&mut v.filter[2..], r);
                }
                // The last 3 ms before a crop fade out, so the cut doesn't click.
                let mut fade = ((stop - v.pos) / (v.step * 0.003 * self.sample_rate as f64)).min(1.0) as f32;
                if fade_in > 0.0 && !v.looped {
                    fade *= (v.pos / (fade_in * per_ms)).min(1.0) as f32;
                }
                if fade_out > 0.0 {
                    let end = if looping { v.end } else { v.end.min(v.width) };
                    fade *= ((end - v.pos) / (fade_out * per_ms)).clamp(0.0, 1.0) as f32;
                }
                if let Some(f) = &v.fade {
                    fade *= f.gain(v.played);
                }
                let amp = gain * v.velocity * v.env * fade;
                *out_l += l * amp;
                *out_r += r * amp;
                v.pos += v.step * bend;
                v.played += 1.0;
            }
        }
    }
}

impl PluginInstance for SamplerInstance {
    fn midi_control(&mut self, controller: u8, value: f32) {
        if controller == dspf_host::PITCH_BEND {
            self.bend = 2f64.powf(dspf_host::bend_semitones(value) as f64 / 12.0);
        }
    }

    fn resume_note(&mut self, note: u8, velocity: f32, elapsed_secs: f64, region: Option<(f64, f64)>) -> bool {
        if let Some((start, len)) = region {
            self.next_start = start;
            self.next_len = Some(len);
        }
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.releasing = true;
        }
        let before = self.clock;
        self.note_on(note, velocity);
        if self.clock == before {
            return true; // no slice for this note
        }
        if let Some(v) = self.voices.iter_mut().find(|v| v.active && v.age == self.clock) {
            v.played = elapsed_secs.max(0.0) * self.sample_rate as f64;
            v.pos += v.played * v.step;
            // Always fade in: the middle of a recording is rarely at a zero crossing.
            v.env = 0.0;
        }
        true
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.voices = [Voice::IDLE; MAX_VOICES];
    }

    fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    fn get_param(&self, id: u32) -> f32 {
        self.value(id)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            dspf_host::PARAM_REGION_START => {
                self.next_start = value as f64;
                return;
            }
            dspf_host::PARAM_REGION_LEN => {
                self.next_len = Some(value as f64);
                return;
            }
            dspf_host::PARAM_SOUND_TEMPO => {
                self.next_tempo = Some(value);
                return;
            }
            dspf_host::PARAM_FADE_IN..=dspf_host::PARAM_CLIP_AFTER => {
                self.next_fade.get_or_insert_default()[(id - dspf_host::PARAM_FADE_IN) as usize] = value.max(0.0) as f64;
                return;
            }
            _ => {}
        }
        if let (Some(slot), Some(info)) = (self.values.get_mut(id as usize), self.params.get(id as usize)) {
            *slot = value.clamp(info.min, info.max);
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        _host: &DspfHostInfo,
    ) {
        self.receive();
        let frames = left.len().min(right.len());
        let mut cursor = 0usize;
        for ev in events {
            let at = (ev.sample_offset as usize).min(frames);
            if at > cursor {
                self.render(&mut left[cursor..at], &mut right[cursor..at]);
                cursor = at;
            }
            match ev.kind {
                DspfEventKind::NoteOn => self.note_on(ev.note, ev.velocity),
                DspfEventKind::NoteOff => self.note_off(ev.note),
                DspfEventKind::AllNotesOff => {
                    for v in self.voices.iter_mut().filter(|v| v.active) {
                        v.releasing = true;
                    }
                }
                DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
            }
        }
        if cursor < frames {
            self.render(&mut left[cursor..frames], &mut right[cursor..frames]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(len: usize) -> SampleData {
        let data: Vec<f32> = (0..len).map(|i| (i as f32 * 0.05).sin()).collect();
        SampleData {
            left: Arc::new(data.clone()),
            right: Arc::new(data),
            sample_rate: 44_100.0,
        }
    }

    fn host() -> DspfHostInfo {
        DspfHostInfo {
            sample_rate: 44_100.0,
            bpm: 120.0,
            is_playing: true,
        }
    }

    #[test]
    fn the_pitch_wheel_changes_the_speed() {
        let length = |wheel: f32| {
            let mut s = SamplerInstance::new(ramp(300), 44_100.0);
            s.set_param(P_ATTACK, 0.0);
            s.midi_control(dspf_host::PITCH_BEND, wheel);
            let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
            s.process(&mut l, &mut r, &[DspfEvent::note_on(0, 60, 1.0)], &host());
            l.iter().rposition(|x| *x != 0.0).unwrap()
        };
        // Two semitones up are 12% faster.
        let (rest, up) = (length(0.5) as f32, length(1.0) as f32);
        assert!((rest / up - 1.1225).abs() < 0.01, "{rest} {up}");
    }

    #[test]
    fn plays_root_note_at_original_speed_and_stops_at_end() {
        let mut s = SamplerInstance::new(ramp(300), 44_100.0);
        s.set_param(P_ATTACK, 0.0);
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        s.process(&mut l, &mut r, &[DspfEvent::note_on(0, 60, 1.0)], &host());
        assert!(l[10].abs() > 0.0, "voice should sound");
        assert_eq!(l[400], 0.0, "voice should stop after the sample ends");
        assert!(s.voices.iter().all(|v| !v.active));
    }

    #[test]
    fn resumes_from_the_middle() {
        let mut s = SamplerInstance::new(ramp(10_000), 44_100.0);
        assert!(s.resume_note(60, 1.0, 5_000.0 / 44_100.0, None));
        assert!((s.voices[0].pos - 5_000.0).abs() < 1e-6);
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        s.process(&mut l, &mut r, &[], &host());
        let expected = (5_300.0_f32 * 0.05).sin();
        assert!((l[300] - expected).abs() < 1e-3, "got {} want {expected}", l[300]);
    }

    #[test]
    fn resuming_past_the_end_is_silent() {
        let mut s = SamplerInstance::new(ramp(300), 44_100.0);
        s.resume_note(60, 1.0, 1.0, None);
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        s.process(&mut l, &mut r, &[], &host());
        assert!(l.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn a_cropped_note_plays_only_its_region() {
        let mut s = SamplerInstance::new(ramp(40_000), 44_100.0);
        let secs = |frames: f32| frames / 44_100.0;
        let events = [
            DspfEvent::param_change(0, dspf_host::PARAM_REGION_START, secs(10_000.0)),
            DspfEvent::param_change(0, dspf_host::PARAM_REGION_LEN, secs(2_000.0)),
            DspfEvent::note_on(0, 60, 1.0),
        ];
        let (mut l, mut r) = (vec![0.0; 4096], vec![0.0; 4096]);
        s.process(&mut l, &mut r, &events, &host());
        let expected = (10_500.0_f32 * 0.05).sin();
        assert!((l[500] - expected).abs() < 2e-2, "got {} want {expected}", l[500]);
        assert!(l[2_100..].iter().all(|x| *x == 0.0), "silent after the crop");
    }

    #[test]
    fn a_crop_applies_to_one_note_only() {
        let mut s = SamplerInstance::new(ramp(40_000), 44_100.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        s.process(&mut l, &mut r, &[
            DspfEvent::param_change(0, dspf_host::PARAM_REGION_START, 0.2),
            DspfEvent::param_change(0, dspf_host::PARAM_REGION_LEN, 0.1),
            DspfEvent::note_on(0, 60, 1.0),
            DspfEvent::note_on(1, 60, 1.0),
        ], &host());
        assert!(s.voices[0].end.is_finite());
        assert!(s.voices[1].end.is_infinite() && s.voices[1].pos < 100.0);
    }

    #[test]
    fn resuming_inside_a_crop_counts_from_the_crop() {
        let mut s = SamplerInstance::new(ramp(40_000), 44_100.0);
        s.resume_note(60, 1.0, 1_000.0 / 44_100.0, Some((10_000.0 / 44_100.0, 5_000.0 / 44_100.0)));
        assert!((s.voices[0].pos - 11_000.0).abs() < 1e-3);
        assert!((s.voices[0].end - 15_000.0).abs() < 1e-3);
    }

    #[test]
    fn octave_up_plays_twice_as_fast() {
        let mut s = SamplerInstance::new(ramp(1000), 44_100.0);
        s.process(&mut [0.0; 1], &mut [0.0; 1], &[DspfEvent::note_on(0, 72, 1.0)], &host());
        assert!((s.voices[0].step - 2.0).abs() < 1e-9);
    }

    #[test]
    fn one_shot_ignores_note_off() {
        let mut s = SamplerInstance::new(ramp(10_000), 44_100.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        s.process(
            &mut l,
            &mut r,
            &[DspfEvent::note_on(0, 60, 1.0), DspfEvent::note_off(8, 60)],
            &host(),
        );
        assert!(s.voices[0].active && !s.voices[0].releasing);
    }

    #[test]
    fn clip_fades_rise_and_fall_and_cross_at_even_power() {
        let flat = SampleData { left: Arc::new(vec![1.0; 60_000]), right: Arc::new(vec![1.0; 60_000]), sample_rate: 44_100.0 };
        let mut s = SamplerInstance::new(flat, 44_100.0);
        s.set_param(P_ATTACK, 0.0);
        // Half a second, with a tenth of a second in and two tenths out.
        for (id, v) in [
            (dspf_host::PARAM_REGION_START, 0.0),
            (dspf_host::PARAM_REGION_LEN, 0.5),
            (dspf_host::PARAM_FADE_IN, 0.1),
            (dspf_host::PARAM_FADE_OUT, 0.2),
            (dspf_host::PARAM_CLIP_BEFORE, 0.0),
            (dspf_host::PARAM_CLIP_AFTER, 0.0),
        ] {
            s.set_param(id, v);
        }
        let mut play = |events: &[DspfEvent]| {
            let (mut l, mut r) = (vec![0.0; 30_000], vec![0.0; 30_000]);
            s.process(&mut l, &mut r, events, &host());
            l
        };
        let out = play(&[DspfEvent::note_on(0, 60, 1.0)]);
        assert!(out[0].abs() < 1e-3 && (out[2_205] - 0.7071).abs() < 1e-3 && out[8_000] == 1.0);
        assert!((out[17_640] - 0.7071).abs() < 1e-3 && out[22_040] < 1e-2 && out[22_060] == 0.0);
        assert!((out[2_205].powi(2) + out[17_640].powi(2) - 1.0).abs() < 1e-2);
        // They belong to that one note.
        assert_eq!(play(&[DspfEvent::note_on(0, 60, 1.0)])[100], 1.0);
    }

    /// Playback started in the middle of a clip's fade-out goes on from there.
    #[test]
    fn a_fade_goes_on_where_playback_starts() {
        let flat = SampleData { left: Arc::new(vec![1.0; 60_000]), right: Arc::new(vec![1.0; 60_000]), sample_rate: 44_100.0 };
        let mut s = SamplerInstance::new(flat, 44_100.0);
        s.set_param(dspf_host::PARAM_FADE_OUT, 0.5);
        assert!(s.resume_note(60, 1.0, 0.25, Some((0.0, 0.5))));
        let (mut l, mut r) = (vec![0.0; 2_000], vec![0.0; 2_000]);
        s.process(&mut l, &mut r, &[], &host());
        let left = 1.0 - (0.25 * 44_100.0 + 1_000.0) / 22_050.0;
        assert!((l[1_000] - (left * std::f32::consts::FRAC_PI_2).sin()).abs() < 1e-3);
    }

    /// The voice loop as it was before start, end, loop, filter and fades existed.
    fn before(sample: &SampleData, out_rate: f32, note: u8, velocity: f32, region: Option<(f32, f32)>, off_at: Option<usize>, frames: usize) -> Vec<f32> {
        let (attack, release) = (1.0f32, 80.0f32);
        let step = 2f64.powf((note as f64 - 60.0) / 12.0) * sample.sample_rate as f64 / out_rate as f64;
        let per_sec = out_rate as f64 * step;
        let start = region.map_or(0.0, |r| r.0 as f64);
        let end = region.map_or(f64::INFINITY, |r| (start + r.1 as f64) * per_sec);
        let (mut pos, mut env) = (start * per_sec, 0.0f32);
        let gain = 10f32.powf(0.0);
        let attack_inc = 1.0 / (attack.max(0.01) * 0.001 * out_rate);
        let release_dec = 1.0 / (release.max(1.0) * 0.001 * out_rate);
        let mut out = vec![0.0; frames];
        for (n, o) in out.iter_mut().enumerate() {
            if pos >= (sample.len() - 1) as f64 || pos >= end {
                break;
            }
            if off_at.is_some_and(|at| n >= at) {
                env -= release_dec;
                if env <= 0.0 {
                    break;
                }
            } else if env < 1.0 {
                env = (env + attack_inc).min(1.0);
            }
            let i = pos as usize;
            let frac = (pos - i as f64) as f32;
            let x = sample.left[i] + (sample.left[i + 1] - sample.left[i]) * frac;
            let fade = ((end - pos) / (step * 0.003 * out_rate as f64)).min(1.0) as f32;
            *o += x * (gain * velocity * env * fade);
            pos += step;
        }
        out
    }

    #[test]
    fn default_settings_sound_exactly_as_before() {
        let sample = ramp(9_000);
        for (rate, note, region, off) in [
            (44_100.0, 60, None, None),
            (48_000.0, 67, None, None),
            (48_000.0, 53, Some((0.05, 0.08)), None),
            (44_100.0, 60, None, Some(3_000)),
        ] {
            let mut s = SamplerInstance::new(sample.clone(), rate);
            let mut events = Vec::new();
            if let Some((from, len)) = region {
                events.push(DspfEvent::param_change(0, dspf_host::PARAM_REGION_START, from));
                events.push(DspfEvent::param_change(0, dspf_host::PARAM_REGION_LEN, len));
            }
            events.push(DspfEvent::note_on(0, note, 0.8));
            if let Some(at) = off {
                s.set_param(P_ONE_SHOT, 0.0);
                events.push(DspfEvent::note_off(at as u32, note));
            }
            let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
            s.process(&mut l, &mut r, &events, &host());
            assert_eq!(l, before(&sample, rate, note, 0.8, region, off, 12_000), "note {note} at {rate}");
        }
    }

    /// One note with the given settings. The attack is off, so frames can be compared.
    fn play(sound: impl Into<Sound>, settings: &[(u32, f32)], note: u8, frames: usize) -> Vec<f32> {
        let mut s = SamplerInstance::new(sound, 44_100.0);
        s.set_param(P_ATTACK, 0.0);
        settings.iter().for_each(|&(id, v)| s.set_param(id, v));
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        s.process(&mut l, &mut r, &[DspfEvent::note_on(0, note, 1.0)], &host());
        l
    }

    #[test]
    fn start_and_end_choose_the_part_and_reverse_plays_it_backwards() {
        let sample = ramp(10_001);
        let part = [(P_START, 20.0), (P_END, 60.0)];
        let forwards = play(sample.clone(), &part, 60, 6_000);
        let backwards = play(sample.clone(), &[part[0], part[1], (P_REVERSE, 1.0)], 60, 6_000);
        for i in [0, 100, 3_999] {
            assert!((forwards[i] - sample.left[2_000 + i]).abs() < 1e-3);
            assert!((backwards[i] - sample.left[6_000 - i]).abs() < 1e-3);
        }
        assert!(forwards[4_001..].iter().chain(&backwards[4_001..]).all(|x| *x == 0.0));
    }

    #[test]
    fn a_loop_goes_on_without_a_click_until_the_note_ends() {
        let sample = ramp(10_001);
        let mut s = SamplerInstance::new(sample.clone(), 44_100.0);
        s.set_param(P_LOOP, 1.0);
        s.set_param(P_RELEASE, 5.0);
        let (mut l, mut r) = (vec![0.0; 60_000], vec![0.0; 60_000]);
        s.process(&mut l, &mut r, &[DspfEvent::note_on(0, 60, 1.0), DspfEvent::note_off(50_000, 60)], &host());
        assert!(l[45_000..49_000].iter().any(|x| x.abs() > 0.5), "still sounding after four rounds");
        // The sine itself never moves more than 0.05 a frame.
        let jump = l[1_000..49_000].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.06, "a jump of {jump}");
        assert!(l[50_300..].iter().all(|x| *x == 0.0), "one-shot or not, a loop ends with its note");
    }

    #[test]
    fn fades_and_filter_shape_the_sound() {
        let flat = SampleData { left: Arc::new(vec![0.5; 10_001]), right: Arc::new(vec![0.5; 10_001]), sample_rate: 44_100.0 };
        let faded = play(flat, &[(P_FADE_IN, 100.0), (P_FADE_OUT, 100.0)], 60, 10_000);
        assert!((faded[2_205] - 0.25).abs() < 1e-3 && (faded[5_000] - 0.5).abs() < 1e-3);
        assert!((faded[10_000 - 2_205] - 0.25).abs() < 1e-3 && faded[9_999] < 1e-3);

        let tone = |hz: f32| {
            let x: Vec<f32> = (0..20_000).map(|i| (std::f32::consts::TAU * hz * i as f32 / 44_100.0).sin()).collect();
            SampleData { left: Arc::new(x.clone()), right: Arc::new(x), sample_rate: 44_100.0 }
        };
        let level = |hz, settings: &[(u32, f32)]| play(tone(hz), settings, 60, 18_000)[8_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(level(100.0, &[(P_CUTOFF, 1_000.0)]) > 0.97);
        assert!(level(8_000.0, &[(P_CUTOFF, 1_000.0)]) < 0.03);
        let peak = level(1_000.0, &[(P_CUTOFF, 1_000.0), (P_RESONANCE, 100.0)]);
        assert!(peak > 2.0 && peak < 20.0, "resonance lifts the cutoff by {peak}");
    }

    #[test]
    fn each_slice_has_its_own_note_and_no_other_note_sounds() {
        let sample = ramp(44_100);
        let sound = Sound::new(sample.clone(), 1.0, &[0.0, 0.25, 0.5]);
        for (note, first, frames) in [(60, 0, 11_025), (61, 11_025, 11_025), (62, 22_050, 22_049)] {
            let out = play(sound.clone(), &[(P_ROOT, 48.0)], note, 30_000);
            assert!((out[500] - sample.left[first + 500]).abs() < 1e-3, "slice {note}");
            assert!(out[frames..].iter().all(|x| *x == 0.0) && out[frames - 1_000..frames].iter().any(|x| *x != 0.0));
        }
        for note in [59, 63] {
            assert!(play(sound.clone(), &[], note, 100).iter().all(|x| *x == 0.0));
        }
        let mut s = SamplerInstance::new(sound, 44_100.0);
        assert!(s.resume_note(99, 1.0, 1.0, None) && s.voices.iter().all(|v| !v.active));
    }

    #[test]
    fn a_new_sound_takes_over_at_the_same_place() {
        let (short, long) = (ramp(10_000), ramp(20_000));
        let slot = SoundSlot::default();
        let mut s = SamplerInstance::with_slot(short.into(), 44_100.0, slot.clone());
        s.process(&mut [0.0; 4_000], &mut [0.0; 4_000], &[DspfEvent::note_on(0, 60, 1.0)], &host());
        slot.swap(long.into());
        s.process(&mut [0.0; 1], &mut [0.0; 1], &[], &host());
        assert!(s.voices[0].active && (s.voices[0].pos - 8_001.0).abs() < 1e-6 && s.sound.0[0].data.len() == 20_000);
        // And again, though the first replacement was never picked up by anyone but the sampler.
        slot.swap(ramp(5_000).into());
        slot.swap(ramp(10_000).into());
        s.process(&mut [0.0; 1], &mut [0.0; 1], &[], &host());
        assert_eq!(s.sound.0[0].data.len(), 10_000);
    }
}
