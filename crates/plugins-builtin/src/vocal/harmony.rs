//! Ghostnote Harmony: backing voices in the song's key, sung by the same singer
//! (`org.depeche.fx.harmony`).

use dspf_api::{DspfCategory, DspfEvent, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

use super::pitch::VOICES;
use super::scale::{KEYS, Scale};
use super::shift::{Sung, VoiceShifter};

pub const HARMONY_ID: &str = "org.depeche.fx.harmony";

const VOICE_COUNT: usize = 3;
/// The scales with seven notes, where a third is always two steps; the same values as `SCALES`.
const SCALES: &str = "Chromatic|Major|Minor|Harmonic minor";
const PARTS: &str = "Off|Octave down|6th below|5th below|4th below|3rd below|Unison|3rd above|4th above|5th above|6th above|Octave above";
/// Scale steps and, for the chromatic scale, semitones of each part after "Off".
const STEPS: [(i32, i32); 11] =
    [(-7, -12), (-5, -9), (-4, -7), (-3, -5), (-2, -4), (0, 0), (2, 4), (3, 5), (4, 7), (5, 9), (7, 12)];

const P_KEY: u32 = 0;
const P_SCALE: u32 = 1;
/// Then part and level of each voice, in turn.
const P_PARTS: u32 = 2;
const P_SPREAD: u32 = 8;
const P_LEAD: u32 = 9;
const P_VOICE: u32 = 10;

const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(P_KEY, "Key", KEYS, 0.0, 11.0, 0.0),
    ParamSpec::new(P_SCALE, "Scale", SCALES, 0.0, 3.0, 1.0),
    ParamSpec::new(2, "Voice 1", PARTS, 0.0, 11.0, 7.0),
    ParamSpec::new(3, "Level 1", "%", 0.0, 100.0, 55.0),
    ParamSpec::new(4, "Voice 2", PARTS, 0.0, 11.0, 9.0),
    ParamSpec::new(5, "Level 2", "%", 0.0, 100.0, 40.0),
    ParamSpec::new(6, "Voice 3", PARTS, 0.0, 11.0, 0.0),
    ParamSpec::new(7, "Level 3", "%", 0.0, 100.0, 40.0),
    ParamSpec::new(P_SPREAD, "Spread", "%", 0.0, 100.0, 70.0),
    ParamSpec::new(P_LEAD, "Lead", "%", 0.0, 100.0, 100.0),
    ParamSpec::new(P_VOICE, "Singer", VOICES, 0.0, 2.0, 1.0),
];

/// Nobody sings exactly together: how late (in seconds) and how far off (in cents) each voice is.
const LATE: [f32; VOICE_COUNT] = [0.011, 0.017, 0.023];
const OFF: [f32; VOICE_COUNT] = [4.0, -5.0, 3.0];

struct Late {
    buf: Vec<(f32, f32)>,
    pos: usize,
}

impl Late {
    fn new(len: usize) -> Self {
        Self { buf: vec![(0.0, 0.0); len.max(1)], pos: 0 }
    }

    #[inline]
    fn next(&mut self, x: (f32, f32)) -> (f32, f32) {
        let out = std::mem::replace(&mut self.buf[self.pos], x);
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

pub struct HarmonyFx {
    sr: f32,
    values: [f32; PARAMS.len()],
    shifter: VoiceShifter<VOICE_COUNT>,
    late: [Late; VOICE_COUNT],
    /// The note each voice harmonises, kept while the lead wobbles around it.
    notes: [Option<i32>; VOICE_COUNT],
}

impl DspfPlugin for HarmonyFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: HARMONY_ID.into(),
            name: "Ghostnote Harmony".into(),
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
            late: std::array::from_fn(|v| Late::new((LATE[v] * sample_rate) as usize)),
            notes: [None; VOICE_COUNT],
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        let values = self.values;
        *self = Self::create(sample_rate);
        self.values = values;
        self.shifter = VoiceShifter::new(sample_rate, values[P_VOICE as usize]);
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
        }
    }

    fn latency(&self) -> u32 {
        self.shifter.latency() as u32
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let v = |id: u32| self.values[id as usize];
        let scale = Scale::from_value(v(P_KEY), v(P_SCALE));
        let chromatic = v(P_SCALE).round() <= 0.0;
        let parts: [Option<(i32, i32)>; VOICE_COUNT] =
            std::array::from_fn(|i| (v(P_PARTS + 2 * i as u32).round() as usize).checked_sub(1).map(|p| STEPS[p.min(10)]));
        let spread = v(P_SPREAD) / 100.0;
        let gains: [(f32, f32); VOICE_COUNT] = std::array::from_fn(|i| {
            if parts[i].is_none() {
                return (0.0, 0.0);
            }
            let level = v(P_PARTS + 2 * i as u32 + 1) / 100.0;
            let pan = [-1.0, 1.0, 0.0][i] * spread;
            (level * (1.0 - pan.max(0.0)), level * (1.0 + pan.min(0.0)))
        });
        let lead = v(P_LEAD) / 100.0;
        let sr = self.sr;
        let notes = &mut self.notes;

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let voices = self.shifter.process(*l, *r, |i, period, _| {
                let (Some(period), Some((steps, semitones))) = (period, parts[i]) else {
                    notes[i] = None;
                    // One "s" is enough: the backing voices only hint at consonants.
                    return Sung { ratio: 1.0, formant: 1.0, gain: 0.3 };
                };
                let pitch = 69.0 + 12.0 * (sr / period / 440.0).log2();
                let nearest = scale.nearest(pitch);
                let note = match notes[i] {
                    Some(n) if scale.contains(n) && (pitch - n as f32).abs() < (pitch - nearest as f32).abs() + 0.3 => n,
                    _ => nearest,
                };
                notes[i] = Some(note);
                let up = if chromatic { semitones } else { scale.step(note, steps) - note };
                Sung { ratio: 2f32.powf((up as f32 + OFF[i] / 100.0) / 12.0), formant: 1.0, gain: 1.0 }
            });
            let dry = self.shifter.dry();
            let mut out = (dry.0 * lead, dry.1 * lead);
            for (i, late) in self.late.iter_mut().enumerate() {
                let x = late.next(voices[i]);
                out.0 += x.0 * gains[i].0;
                out.1 += x.1 * gains[i].1;
            }
            (*l, *r) = out;
        }
    }
}
