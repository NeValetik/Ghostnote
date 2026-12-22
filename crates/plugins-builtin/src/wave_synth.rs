//! Plain waveform instruments: Sine, Triangle, Square and Saw (`org.depeche.wave-*`).
//!
//! The simplest possible voices, like a bare oscillator: one wave, an attack and a release, no
//! filter. Square and saw are band-limited with PolyBLEP so high notes do not alias.

use std::f32::consts::TAU;

use dspf_api::{
    DspfCategory, DspfEvent, DspfEventKind, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata,
    midi_to_hz,
};

const MAX_VOICES: usize = 8;
const LEVEL: f32 = 0.22;

const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Attack", "ms", 1.0, 500.0, 4.0),
    ParamSpec::new(1, "Release", "ms", 10.0, 1500.0, 120.0),
];

pub const SINE: u8 = 0;
pub const TRIANGLE: u8 = 1;
pub const SQUARE: u8 = 2;
pub const SAW: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Held,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    note: u8,
    velocity: f32,
    /// 0..1
    phase: f32,
    stage: Stage,
    env: f32,
    age: u64,
}

impl Default for Voice {
    fn default() -> Self {
        Self { note: 0, velocity: 0.0, phase: 0.0, stage: Stage::Idle, env: 0.0, age: 0 }
    }
}

/// One waveform per type, so each shows up as its own instrument in the browser.
pub struct WaveSynth<const WAVE: u8> {
    sample_rate: f32,
    attack_ms: f32,
    release_ms: f32,
    voices: [Voice; MAX_VOICES],
    counter: u64,
    /// What the pitch wheel multiplies frequencies by.
    bend: f32,
}

/// Correction that removes the aliasing from a hard edge. `t` is the phase (0..1), `dt` its step.
#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// One sample of a waveform. `phase` and `dt` are in cycles (0..1).
#[inline]
pub fn oscillator(wave: u8, phase: f32, dt: f32) -> f32 {
    match wave {
        SINE => (phase * TAU).sin(),
        TRIANGLE => 4.0 * (phase - 0.5).abs() - 1.0,
        SQUARE => {
            let naive = if phase < 0.5 { 1.0 } else { -1.0 };
            naive + poly_blep(phase, dt) - poly_blep((phase + 0.5) % 1.0, dt)
        }
        _ => 2.0 * phase - 1.0 - poly_blep(phase, dt),
    }
}

impl<const WAVE: u8> WaveSynth<WAVE> {
    fn note_on(&mut self, note: u8, velocity: f32) {
        self.counter = self.counter.wrapping_add(1);
        let slot = self
            .voices
            .iter()
            .position(|v| v.stage != Stage::Idle && v.note == note)
            .or_else(|| self.voices.iter().position(|v| v.stage == Stage::Idle))
            .unwrap_or_else(|| {
                self.voices.iter().enumerate().min_by_key(|(_, v)| v.age).map(|(i, _)| i).unwrap_or(0)
            });
        let v = &mut self.voices[slot];
        v.note = note;
        v.velocity = velocity.clamp(0.05, 1.0);
        v.phase = 0.0;
        v.stage = Stage::Attack;
        v.age = self.counter;
    }

    fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if matches!(v.stage, Stage::Attack | Stage::Held) && v.note == note {
                v.stage = Stage::Release;
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.stage != Stage::Idle {
                v.stage = Stage::Release;
            }
        }
    }
}

impl<const WAVE: u8> DspfPlugin for WaveSynth<WAVE> {
    fn metadata() -> PluginMetadata {
        let (id, name) = match WAVE {
            SINE => ("org.depeche.wave-sine", "Sine"),
            TRIANGLE => ("org.depeche.wave-triangle", "Triangle"),
            SQUARE => ("org.depeche.wave-square", "Square"),
            _ => ("org.depeche.wave-saw", "Saw"),
        };
        PluginMetadata {
            id: id.into(),
            name: name.into(),
            vendor: "Ghostnote".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            attack_ms: 4.0,
            release_ms: 120.0,
            voices: [Voice::default(); MAX_VOICES],
            counter: 0,
            bend: 1.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.voices = [Voice::default(); MAX_VOICES];
    }

    fn params(&self) -> &[ParamSpec] {
        PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.attack_ms,
            1 => self.release_ms,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.attack_ms = value.clamp(1.0, 500.0),
            1 => self.release_ms = value.clamp(10.0, 1500.0),
            _ => {}
        }
    }

    fn pitch_bend(&mut self, semitones: f32) {
        self.bend = 2f32.powf(semitones / 12.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[DspfEvent], _host: &DspfHostInfo) {
        let frames = left.len().min(right.len());
        let sr = self.sample_rate;
        let atk = 1.0 / (self.attack_ms * 0.001 * sr).max(1.0);
        let rel = 1.0 / (self.release_ms * 0.001 * sr).max(1.0);
        let mut ev = 0;

        for i in 0..frames {
            while ev < events.len() && events[ev].sample_offset as usize <= i {
                let e = &events[ev];
                match e.kind {
                    DspfEventKind::NoteOn => self.note_on(e.note, e.velocity),
                    DspfEventKind::NoteOff => self.note_off(e.note),
                    DspfEventKind::AllNotesOff => self.all_notes_off(),
                    DspfEventKind::ParamChange => self.set_param(e.param_id, e.param_value),
                }
                ev += 1;
            }

            let mut sum = 0.0;
            for v in &mut self.voices {
                match v.stage {
                    Stage::Idle => continue,
                    Stage::Attack => {
                        v.env += atk;
                        if v.env >= 1.0 {
                            v.env = 1.0;
                            v.stage = Stage::Held;
                        }
                    }
                    Stage::Held => {}
                    Stage::Release => {
                        v.env -= rel;
                        if v.env <= 0.0005 {
                            *v = Voice::default();
                            continue;
                        }
                    }
                }
                let dt = midi_to_hz(v.note) * self.bend / sr;
                v.phase = (v.phase + dt) % 1.0;
                sum += oscillator(WAVE, v.phase, dt) * v.env * v.velocity;
            }
            let out = sum * LEVEL;
            left[i] += out;
            right[i] += out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run<const W: u8>(note: u8) -> Vec<f32> {
        let mut s = WaveSynth::<W>::create(44100.0);
        let (mut l, mut r) = (vec![0.0; 4410], vec![0.0; 4410]);
        let host = DspfHostInfo { sample_rate: 44100.0, bpm: 120.0, is_playing: true };
        s.process(&mut l, &mut r, &[DspfEvent::note_on(0, note, 1.0)], &host);
        l
    }

    #[test]
    fn every_wave_makes_sound_and_stays_in_range() {
        for out in [run::<SINE>(69), run::<TRIANGLE>(69), run::<SQUARE>(69), run::<SAW>(69)] {
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.05 && peak < 0.4, "peak {peak}");
        }
    }

    #[test]
    fn a440_sine_has_the_right_pitch() {
        let out = run::<SINE>(69);
        // Count rising zero crossings over 0.1 s: A4 is 44 cycles.
        let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((43..=45).contains(&crossings), "{crossings}");
    }

    #[test]
    fn the_pitch_wheel_reaches_the_synths() {
        let mut registry = dspf_host::PluginRegistry::new();
        crate::register_builtins(&mut registry);
        let host = DspfHostInfo { sample_rate: 44100.0, bpm: 120.0, is_playing: true };
        for id in ["org.depeche.wave-sine", "org.depeche.sub-synth"] {
            let mut crossings = |wheel: f32| {
                let mut s = registry.instantiate(id, 44100.0).unwrap();
                s.midi_control(dspf_host::PITCH_BEND, wheel);
                if id.ends_with("sub-synth") {
                    s.set_param(3, 0.0); // two oscillators in tune, so that they don't beat
                }
                let (mut l, mut r) = (vec![0.0; 44100], vec![0.0; 44100]);
                s.process(&mut l, &mut r, &[DspfEvent::note_on(0, 69, 1.0)], &host);
                l.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32
            };
            let (down, rest, up) = (crossings(0.0), crossings(0.5), crossings(1.0));
            assert!((up / rest - 1.1225).abs() < 0.02 && (rest / down - 1.1225).abs() < 0.02, "{id}: {down} {rest} {up}");
        }
    }

    #[test]
    fn each_wave_is_its_own_instrument() {
        let ids: Vec<_> = [WaveSynth::<SINE>::metadata(), WaveSynth::<TRIANGLE>::metadata(), WaveSynth::<SQUARE>::metadata(), WaveSynth::<SAW>::metadata()]
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids.len(), 4);
        assert!(ids.iter().all(|i| i.starts_with("org.depeche.wave-")));
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 4);
    }
}
