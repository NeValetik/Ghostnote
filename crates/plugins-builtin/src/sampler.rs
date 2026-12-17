//! Built-in sampler: plays a decoded audio file, pitched by MIDI note relative to a root note.
//!
//! Unlike the other built-ins it is not a `DspfPlugin`: it needs the decoded sample, so the
//! host creates it directly with [`SamplerInstance::new`] after [`decode_file`].

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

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
    ]
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    note: u8,
    pos: f64,
    /// Where a cropped note stops, in source frames.
    end: f64,
    step: f64,
    velocity: f32,
    env: f32,
    releasing: bool,
    age: u64,
}

impl Voice {
    const IDLE: Voice = Voice {
        active: false,
        note: 0,
        pos: 0.0,
        end: f64::INFINITY,
        step: 1.0,
        velocity: 0.0,
        env: 0.0,
        releasing: false,
        age: 0,
    };
}

pub struct SamplerInstance {
    sample: SampleData,
    params: Vec<ParamInfo>,
    values: Vec<f32>,
    sample_rate: f32,
    voices: [Voice; MAX_VOICES],
    clock: u64,
    /// Region (start, length in seconds) for the next note-on.
    next_start: f64,
    next_len: Option<f64>,
}

impl SamplerInstance {
    pub fn new(sample: SampleData, sample_rate: f32) -> Self {
        let params = sampler_params();
        let values = params.iter().map(|p| p.default_value).collect();
        Self {
            sample,
            params,
            values,
            sample_rate,
            voices: [Voice::IDLE; MAX_VOICES],
            clock: 0,
            next_start: 0.0,
            next_len: None,
        }
    }

    fn value(&self, id: u32) -> f32 {
        self.values.get(id as usize).copied().unwrap_or(0.0)
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        let root = self.value(P_ROOT).round();
        let step = 2f64.powf((note as f64 - root as f64) / 12.0) * self.sample.sample_rate as f64
            / self.sample_rate as f64;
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
        let start = std::mem::take(&mut self.next_start).max(0.0);
        let frames_per_sec = self.sample_rate as f64 * step;
        let end = self.next_len.take().map_or(f64::INFINITY, |len| (start + len) * frames_per_sec);
        let instant_attack = self.value(P_ATTACK) <= 0.0 && start == 0.0;
        self.voices[slot] = Voice {
            active: true,
            note,
            pos: start * frames_per_sec,
            end,
            step,
            velocity,
            env: if instant_attack { 1.0 } else { 0.0 },
            releasing: false,
            age: self.clock,
        };
    }

    fn note_off(&mut self, note: u8) {
        if self.value(P_ONE_SHOT) >= 0.5 {
            return;
        }
        for v in self.voices.iter_mut().filter(|v| v.active && v.note == note) {
            v.releasing = true;
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = self.sample.len();
        if len < 2 {
            return;
        }
        let gain = 10f32.powf(self.value(P_GAIN) / 20.0);
        let attack_inc = 1.0 / (self.value(P_ATTACK).max(0.01) * 0.001 * self.sample_rate);
        let release_dec = 1.0 / (self.value(P_RELEASE).max(1.0) * 0.001 * self.sample_rate);
        let (src_l, src_r) = (&self.sample.left, &self.sample.right);
        let last = (len - 1) as f64;

        for v in self.voices.iter_mut().filter(|v| v.active) {
            for (out_l, out_r) in left.iter_mut().zip(right.iter_mut()) {
                if v.pos >= last || v.pos >= v.end {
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
                let i = v.pos as usize;
                let frac = (v.pos - i as f64) as f32;
                let l = src_l[i] + (src_l[i + 1] - src_l[i]) * frac;
                let r = src_r[i] + (src_r[i + 1] - src_r[i]) * frac;
                // The last 3 ms before a crop fade out, so the cut doesn't click.
                let fade = ((v.end - v.pos) / (v.step * 0.003 * self.sample_rate as f64)).min(1.0) as f32;
                let amp = gain * v.velocity * v.env * fade;
                *out_l += l * amp;
                *out_r += r * amp;
                v.pos += v.step;
            }
        }
    }
}

impl PluginInstance for SamplerInstance {
    fn resume_note(&mut self, note: u8, velocity: f32, elapsed_secs: f64, region: Option<(f64, f64)>) -> bool {
        if let Some((start, len)) = region {
            self.next_start = start;
            self.next_len = Some(len);
        }
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.releasing = true;
        }
        self.note_on(note, velocity);
        if let Some(v) = self.voices.iter_mut().find(|v| v.active && v.age == self.clock) {
            v.pos += elapsed_secs.max(0.0) * self.sample_rate as f64 * v.step;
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
}
