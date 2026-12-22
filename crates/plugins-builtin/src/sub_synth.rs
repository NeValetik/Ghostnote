//! Built-in polyphonic subtractive synthesizer (`org.depeche.sub-synth`).

use std::f32::consts::TAU;

use dspf_api::{
    DspfCategory, DspfEvent, DspfEventKind, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata,
    midi_to_hz,
};

const MAX_VOICES: usize = 8;

const SUBSYNTH_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Wave", "0-3", 0.0, 3.0, 0.0),
    ParamSpec::new(1, "Cutoff", "Hz", 120.0, 12000.0, 2800.0),
    ParamSpec::new(2, "Resonance", "%", 0.0, 90.0, 22.0),
    ParamSpec::new(3, "Detune", "ct", 0.0, 30.0, 7.0),
    ParamSpec::new(4, "Attack", "ms", 1.0, 500.0, 8.0),
    ParamSpec::new(5, "Decay", "ms", 20.0, 1200.0, 220.0),
    ParamSpec::new(6, "Sustain", "%", 0.0, 100.0, 62.0),
    ParamSpec::new(7, "Release", "ms", 10.0, 1500.0, 180.0),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnvStage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    note: u8,
    velocity: f32,
    phase_a: f32,
    phase_b: f32,
    stage: EnvStage,
    env: f32,
    // State-variable filter states
    svf_low: f32,
    svf_band: f32,
    age: u64,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: 0,
            velocity: 0.0,
            phase_a: 0.0,
            phase_b: 0.0,
            stage: EnvStage::Idle,
            env: 0.0,
            svf_low: 0.0,
            svf_band: 0.0,
            age: 0,
        }
    }
}

pub struct SubSynth {
    sample_rate: f32,
    wave: f32,
    cutoff_hz: f32,
    resonance: f32,
    detune_cents: f32,
    attack_ms: f32,
    decay_ms: f32,
    sustain: f32,
    release_ms: f32,
    voices: [Voice; MAX_VOICES],
    voice_counter: u64,
    /// What the pitch wheel multiplies frequencies by.
    bend: f32,
}

impl SubSynth {
    fn note_on(&mut self, note: u8, velocity: f32) {
        self.voice_counter = self.voice_counter.wrapping_add(1);
        // Reuse existing voice for the same note, else idle voice, else oldest voice.
        let slot = self
            .voices
            .iter()
            .position(|v| v.stage != EnvStage::Idle && v.note == note)
            .or_else(|| self.voices.iter().position(|v| v.stage == EnvStage::Idle))
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });

        let v = &mut self.voices[slot];
        v.note = note;
        v.velocity = velocity.clamp(0.05, 1.0);
        v.phase_a = 0.0;
        v.phase_b = 0.0;
        v.stage = EnvStage::Attack;
        v.svf_low = 0.0;
        v.svf_band = 0.0;
        v.age = self.voice_counter;
    }

    fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.stage != EnvStage::Idle && v.stage != EnvStage::Release && v.note == note {
                v.stage = EnvStage::Release;
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.stage != EnvStage::Idle {
                v.stage = EnvStage::Release;
            }
        }
    }

    #[inline]
    fn osc(phase: f32, wave_idx: u8) -> f32 {
        let norm = phase / TAU; // 0..1
        match wave_idx {
            // Sawtooth
            0 => 2.0 * norm - 1.0,
            // Square
            1 => {
                if norm < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            // Triangle
            2 => 4.0 * (norm - 0.5).abs() - 1.0,
            // Sine
            _ => phase.sin(),
        }
    }
}

impl DspfPlugin for SubSynth {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.sub-synth".into(),
            name: "SubSynth".into(),
            vendor: "Ghostnote".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            wave: 0.0,
            cutoff_hz: 2800.0,
            resonance: 22.0,
            detune_cents: 7.0,
            attack_ms: 8.0,
            decay_ms: 220.0,
            sustain: 62.0,
            release_ms: 180.0,
            voices: [Voice::default(); MAX_VOICES],
            voice_counter: 0,
            bend: 1.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        for v in &mut self.voices {
            *v = Voice::default();
        }
    }

    fn params(&self) -> &[ParamSpec] {
        SUBSYNTH_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.wave,
            1 => self.cutoff_hz,
            2 => self.resonance,
            3 => self.detune_cents,
            4 => self.attack_ms,
            5 => self.decay_ms,
            6 => self.sustain,
            7 => self.release_ms,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.wave = value.clamp(0.0, 3.0),
            1 => self.cutoff_hz = value.clamp(120.0, 12000.0),
            2 => self.resonance = value.clamp(0.0, 90.0),
            3 => self.detune_cents = value.clamp(0.0, 30.0),
            4 => self.attack_ms = value.clamp(1.0, 500.0),
            5 => self.decay_ms = value.clamp(20.0, 1200.0),
            6 => self.sustain = value.clamp(0.0, 100.0),
            7 => self.release_ms = value.clamp(10.0, 1500.0),
            _ => {}
        }
    }

    fn pitch_bend(&mut self, semitones: f32) {
        self.bend = 2f32.powf(semitones / 12.0);
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        _host: &DspfHostInfo,
    ) {
        let frames = left.len().min(right.len());
        let mut ev_idx = 0;

        let sr = self.sample_rate;
        let atk_step = 1.0 / ((self.attack_ms * 0.001 * sr).max(1.0));
        let dec_step = 1.0 / ((self.decay_ms * 0.001 * sr).max(1.0));
        let rel_step = 1.0 / ((self.release_ms * 0.001 * sr).max(1.0));
        let sustain_lvl = (self.sustain / 100.0).clamp(0.0, 1.0);
        let wave_idx = self.wave.round() as u8;
        let detune_ratio = 2.0_f32.powf(self.detune_cents / 1200.0);
        let q = 1.0 - (self.resonance / 100.0) * 0.85;

        for i in 0..frames {
            while ev_idx < events.len() && events[ev_idx].sample_offset as usize <= i {
                let ev = &events[ev_idx];
                match ev.kind {
                    DspfEventKind::NoteOn => self.note_on(ev.note, ev.velocity),
                    DspfEventKind::NoteOff => self.note_off(ev.note),
                    DspfEventKind::AllNotesOff => self.all_notes_off(),
                    DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
                }
                ev_idx += 1;
            }

            let mut mix_l = 0.0_f32;
            let mut mix_r = 0.0_f32;

            for v in &mut self.voices {
                if v.stage == EnvStage::Idle {
                    continue;
                }

                // ADSR envelope
                match v.stage {
                    EnvStage::Attack => {
                        v.env += atk_step;
                        if v.env >= 1.0 {
                            v.env = 1.0;
                            v.stage = EnvStage::Decay;
                        }
                    }
                    EnvStage::Decay => {
                        v.env -= dec_step * (1.0 - sustain_lvl).max(0.001);
                        if v.env <= sustain_lvl {
                            v.env = sustain_lvl;
                            v.stage = EnvStage::Sustain;
                        }
                    }
                    EnvStage::Sustain => {
                        v.env = sustain_lvl;
                    }
                    EnvStage::Release => {
                        v.env -= rel_step;
                        if v.env <= 0.0005 {
                            v.env = 0.0;
                            v.stage = EnvStage::Idle;
                            continue;
                        }
                    }
                    EnvStage::Idle => continue,
                }

                let base_hz = midi_to_hz(v.note) * self.bend;
                let inc_a = TAU * (base_hz * detune_ratio) / sr;
                let inc_b = TAU * (base_hz / detune_ratio) / sr;
                v.phase_a = (v.phase_a + inc_a) % TAU;
                v.phase_b = (v.phase_b + inc_b) % TAU;

                let osc_a = Self::osc(v.phase_a, wave_idx);
                let osc_b = Self::osc(v.phase_b, wave_idx);
                let raw = (osc_a + osc_b) * 0.5;

                // Envelope-modulated Chamberlin SVF low-pass
                let mod_cutoff = (self.cutoff_hz * (0.35 + 0.65 * v.env)).clamp(80.0, sr * 0.42);
                let f = (2.0 * (std::f32::consts::PI * mod_cutoff / sr).sin()).min(0.85);
                v.svf_low += f * v.svf_band;
                let high = raw - v.svf_low - q * v.svf_band;
                v.svf_band += f * high;

                let sig = v.svf_low * v.env * v.velocity * 0.28;
                // Slight stereo spread between the two detuned oscillators
                mix_l += sig * (0.95 + 0.05 * osc_a);
                mix_r += sig * (0.95 + 0.05 * osc_b);
            }

            left[i] += mix_l;
            right[i] += mix_r;
        }
    }
}
