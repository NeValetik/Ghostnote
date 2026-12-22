//! Ghostnote Tune: pitch correction for a voice (`org.depeche.fx.tune`).

use dspf_api::{DspfCategory, DspfEvent, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

use super::pitch::VOICES;
use super::scale::{KEYS, SCALES, Scale};
use super::shift::{Sung, VoiceShifter};

pub const TUNE_ID: &str = "org.depeche.fx.tune";

const P_KEY: u32 = 0;
const P_SCALE: u32 = 1;
const P_SPEED: u32 = 2;
const P_AMOUNT: u32 = 3;
const P_HUMANIZE: u32 = 4;
const P_TRANSPOSE: u32 = 5;
const P_FORMANT: u32 = 6;
const P_FINE: u32 = 7;
const P_VOICE: u32 = 8;

const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(P_KEY, "Key", KEYS, 0.0, 11.0, 0.0),
    ParamSpec::new(P_SCALE, "Scale", SCALES, 0.0, 6.0, 0.0),
    ParamSpec::new(P_SPEED, "Speed", "ms", 0.0, 400.0, 30.0),
    ParamSpec::new(P_AMOUNT, "Amount", "%", 0.0, 100.0, 100.0),
    ParamSpec::new(P_HUMANIZE, "Humanize", "%", 0.0, 100.0, 20.0),
    ParamSpec::new(P_TRANSPOSE, "Transpose", "st", -12.0, 12.0, 0.0),
    ParamSpec::new(P_FORMANT, "Formant", "st", -7.0, 7.0, 0.0),
    ParamSpec::new(P_FINE, "Fine tune", "ct", -50.0, 50.0, 0.0),
    ParamSpec::new(P_VOICE, "Voice", VOICES, 0.0, 2.0, 1.0),
];

/// A note is kept until the voice is this much closer to another one (in semitones), so a pitch
/// halfway between two notes doesn't flicker.
const STICKY: f32 = 0.2;

/// Decides where the pitch should go, grain by grain.
struct Corrector {
    note: Option<i32>,
    /// Correction in semitones, on its way to the note.
    correction: f32,
    /// Seconds the note has been held.
    held: f32,
    /// What is heard: sung pitch and corrected pitch, as MIDI notes.
    shown: (f32, f32),
}

struct Settings {
    scale: Scale,
    speed: f32,
    amount: f32,
    humanize: f32,
    transpose: f32,
    formant: f32,
    fine: f32,
}

impl Corrector {
    fn new() -> Self {
        Self { note: None, correction: 0.0, held: 0.0, shown: (0.0, 0.0) }
    }

    fn sing(&mut self, s: &Settings, sr: f32, period: Option<f32>, samples: f64) -> Sung {
        let formant = 2f32.powf(s.formant / 12.0);
        let Some(period) = period else {
            self.note = None;
            self.held = 0.0;
            self.shown = (0.0, 0.0);
            return Sung { ratio: 1.0, formant, gain: 1.0 };
        };
        let dt = samples as f32 / sr;
        let pitch = 69.0 + 12.0 * (sr / period / 440.0).log2() - s.fine / 100.0;
        let nearest = s.scale.nearest(pitch);
        let fresh = self.note.is_none();
        let note = match self.note {
            Some(n) if s.scale.contains(n) && (pitch - n as f32).abs() < (pitch - nearest as f32).abs() + STICKY => n,
            _ => nearest,
        };
        if self.note != Some(note) {
            self.note = Some(note);
            self.held = 0.0;
        }
        self.held += dt;

        let wanted = note as f32 - pitch;
        // Humanize lets go of a note that is held, so vibrato and slides survive.
        let ease = (self.held / 0.25).min(1.0) * s.humanize;
        let speed = s.speed * 0.001 + ease * 0.35;
        if speed < 0.001 {
            self.correction = wanted;
        } else if fresh {
            // A new phrase starts as it was sung and slides in at the chosen speed.
            self.correction = wanted * (1.0 - (-0.015 / speed).exp());
        } else {
            self.correction += (wanted - self.correction) * (1.0 - (-dt / speed).exp());
        }
        let shift = self.correction * s.amount + s.transpose;
        // The note it is moved to, not the pitch on the way there, which passes others.
        self.shown = (pitch + s.fine / 100.0, note as f32 + s.transpose);
        Sung { ratio: 2f32.powf(shift / 12.0), formant, gain: 1.0 }
    }
}

pub struct TuneFx {
    sr: f32,
    values: [f32; PARAMS.len()],
    shifter: VoiceShifter<1>,
    corrector: Corrector,
}

impl TuneFx {
    fn settings(&self) -> Settings {
        let v = |id: u32| self.values[id as usize];
        Settings {
            scale: Scale::from_value(v(P_KEY), v(P_SCALE)),
            speed: v(P_SPEED),
            amount: v(P_AMOUNT) / 100.0,
            humanize: v(P_HUMANIZE) / 100.0,
            transpose: v(P_TRANSPOSE).round(),
            formant: v(P_FORMANT),
            fine: v(P_FINE),
        }
    }
}

impl DspfPlugin for TuneFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: TUNE_ID.into(),
            name: "Ghostnote Tune".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let values: [f32; PARAMS.len()] = std::array::from_fn(|i| PARAMS[i].default_value);
        Self {
            sr: sample_rate,
            shifter: VoiceShifter::new(sample_rate, values[P_VOICE as usize]),
            values,
            corrector: Corrector::new(),
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        self.shifter = VoiceShifter::new(sample_rate, self.values[P_VOICE as usize]);
        self.corrector = Corrector::new();
    }

    fn params(&self) -> &[ParamSpec] {
        PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        self.values.get(id as usize).copied().unwrap_or(0.0)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        let Some(spec) = PARAMS.get(id as usize) else { return };
        let value = value.clamp(spec.min, spec.max);
        let old = std::mem::replace(&mut self.values[id as usize], value);
        if id == P_VOICE && old.round() != value.round() {
            self.shifter = VoiceShifter::new(self.sr, value);
            self.corrector = Corrector::new();
        }
    }

    fn latency(&self) -> u32 {
        self.shifter.latency() as u32
    }

    /// The pitch being sung and the note it is moved to, as MIDI notes; 0 while nothing is sung.
    fn meters(&self) -> [f32; 4] {
        [self.corrector.shown.0, self.corrector.shown.1, 0.0, 0.0]
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let s = self.settings();
        let sr = self.sr;
        let corrector = &mut self.corrector;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let [out] = self.shifter.process(*l, *r, |_, period, dt| corrector.sing(&s, sr, period, dt));
            (*l, *r) = out;
        }
    }
}
