//! Example external open-source DSPF plugin (`cdylib`): 2-Operator FM Bell Synth.
//!
//! Build with:
//!   cargo build --release -p dspf-fm-bell
//! Then copy the resulting `.dll` / `.so` / `.dylib` into Depeche Studio's `plugins/` folder.

use std::f32::consts::TAU;

use dspf_api::{
    DspfCategory, DspfEvent, DspfEventKind, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata,
    export_dspf_plugin, midi_to_hz,
};

const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "FM Ratio", "x", 0.5, 8.0, 2.0),
    ParamSpec::new(1, "FM Index", "", 0.0, 10.0, 3.2),
    ParamSpec::new(2, "Decay", "ms", 80.0, 2500.0, 680.0),
    ParamSpec::new(3, "Brightness", "%", 0.0, 100.0, 60.0),
];

#[derive(Clone, Copy, Default)]
struct FmVoice {
    active: bool,
    note: u8,
    velocity: f32,
    carrier_phase: f32,
    mod_phase: f32,
    age_samples: f32,
    age_id: u64,
}

pub struct FmBellSynth {
    sample_rate: f32,
    ratio: f32,
    index: f32,
    decay_ms: f32,
    brightness: f32,
    voices: [FmVoice; 8],
    counter: u64,
}

impl DspfPlugin for FmBellSynth {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.example.fm-bell".into(),
            name: "FM Bell".into(),
            vendor: "Open DSPF Community".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            ratio: 2.0,
            index: 3.2,
            decay_ms: 680.0,
            brightness: 60.0,
            voices: [FmVoice::default(); 8],
            counter: 0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.voices = [FmVoice::default(); 8];
    }

    fn params(&self) -> &[ParamSpec] {
        PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.ratio,
            1 => self.index,
            2 => self.decay_ms,
            3 => self.brightness,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.ratio = value.clamp(0.5, 8.0),
            1 => self.index = value.clamp(0.0, 10.0),
            2 => self.decay_ms = value.clamp(80.0, 2500.0),
            3 => self.brightness = value.clamp(0.0, 100.0),
            _ => {}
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
        let mut ev_idx = 0;
        let sr = self.sample_rate;
        let decay_sec = (self.decay_ms * 0.001).max(0.04);
        let mod_decay_sec = decay_sec * (0.25 + 0.55 * (self.brightness / 100.0));

        for i in 0..frames {
            while ev_idx < events.len() && events[ev_idx].sample_offset as usize <= i {
                let ev = &events[ev_idx];
                match ev.kind {
                    DspfEventKind::NoteOn => {
                        self.counter = self.counter.wrapping_add(1);
                        let slot = self
                            .voices
                            .iter()
                            .position(|v| !v.active)
                            .unwrap_or_else(|| {
                                self.voices
                                    .iter()
                                    .enumerate()
                                    .min_by_key(|(_, v)| v.age_id)
                                    .map(|(idx, _)| idx)
                                    .unwrap_or(0)
                            });
                        self.voices[slot] = FmVoice {
                            active: true,
                            note: ev.note,
                            velocity: ev.velocity.clamp(0.05, 1.0),
                            carrier_phase: 0.0,
                            mod_phase: 0.0,
                            age_samples: 0.0,
                            age_id: self.counter,
                        };
                    }
                    DspfEventKind::AllNotesOff => {
                        for v in &mut self.voices {
                            v.active = false;
                        }
                    }
                    DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
                    DspfEventKind::NoteOff => {}
                }
                ev_idx += 1;
            }

            let mut out = 0.0_f32;
            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                let t = v.age_samples / sr;
                let amp_env = (-t / (decay_sec * 0.45)).exp();
                if amp_env < 0.0005 {
                    v.active = false;
                    continue;
                }
                let mod_env = (-t / (mod_decay_sec * 0.45)).exp();

                let f_c = midi_to_hz(v.note);
                let f_m = f_c * self.ratio;
                v.carrier_phase = (v.carrier_phase + TAU * f_c / sr) % TAU;
                v.mod_phase = (v.mod_phase + TAU * f_m / sr) % TAU;

                let modulator = v.mod_phase.sin() * self.index * mod_env;
                let sample = (v.carrier_phase + modulator).sin() * amp_env * v.velocity * 0.25;
                out += sample;
                v.age_samples += 1.0;
            }

            left[i] += out;
            right[i] += out;
        }
    }
}

export_dspf_plugin!(
    FmBellSynth,
    id: c"org.depeche.example.fm-bell",
    name: c"FM Bell",
    vendor: c"Open DSPF Community",
    version: c"0.1.0",
    category: DspfCategory::Instrument
);
