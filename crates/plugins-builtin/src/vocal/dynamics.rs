//! Tools that react to how loud a voice is: a noise gate (`org.depeche.fx.gate`) and a de-esser
//! (`org.depeche.fx.deesser`).

use dspf_api::{DspfCategory, DspfEvent, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

use crate::effects::{Biquad, db_to_gain};

pub const GATE_ID: &str = "org.depeche.fx.gate";
pub const DEESSER_ID: &str = "org.depeche.fx.deesser";

/// How much of the way an envelope goes in one sample.
#[inline]
pub(super) fn rate(ms: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (ms * 0.001 * sr).max(1.0)).exp()
}

#[inline]
pub(super) fn to_db(x: f32) -> f32 {
    20.0 * x.max(1.0e-6).log10()
}

const GATE_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Threshold", "dB", -80.0, 0.0, -45.0),
    ParamSpec::new(1, "Reduction", "dB", 0.0, 80.0, 40.0),
    ParamSpec::new(2, "Attack", "ms", 0.1, 50.0, 1.5),
    ParamSpec::new(3, "Hold", "ms", 0.0, 500.0, 150.0),
    ParamSpec::new(4, "Release", "ms", 5.0, 1000.0, 180.0),
];

/// Turns the microphone down between phrases.
pub struct GateFx {
    sr: f32,
    values: [f32; GATE_PARAMS.len()],
    level: f32,
    /// Samples the gate stays open for without a loud enough signal.
    hold: f32,
    open: bool,
    gain: f32,
}

impl DspfPlugin for GateFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: GATE_ID.into(),
            name: "Noise Gate".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            values: std::array::from_fn(|i| GATE_PARAMS[i].default_value),
            level: 0.0,
            hold: 0.0,
            open: false,
            gain: 1.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        *self = Self { values: self.values, ..Self::create(sample_rate) };
    }

    fn params(&self) -> &[ParamSpec] {
        GATE_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        self.values.get(id as usize).copied().unwrap_or(0.0)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if let Some(p) = GATE_PARAMS.get(id as usize) {
            self.values[id as usize] = value.clamp(p.min, p.max);
        }
    }

    /// How far the signal is turned down, in dB, and how loud it is.
    fn meters(&self) -> [f32; 4] {
        [-to_db(self.gain), to_db(self.level), 0.0, 0.0]
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let [threshold, reduction, attack, hold, release] = self.values;
        // Closes a little below where it opens, so a fading word doesn't make it chatter.
        let (open_at, close_at) = (db_to_gain(threshold), db_to_gain(threshold - 5.0));
        let floor = db_to_gain(-reduction);
        let (up, down) = (rate(attack, self.sr), rate(release / 3.0, self.sr));
        let fall = rate(12.0, self.sr);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = l.abs().max(r.abs());
            self.level = if x > self.level { x } else { self.level + (x - self.level) * fall };
            if self.level >= open_at || (self.open && self.level >= close_at) {
                self.open = true;
                self.hold = hold * 0.001 * self.sr;
            } else if self.hold > 0.0 {
                self.hold -= 1.0;
            } else {
                self.open = false;
            }
            let target = if self.open { 1.0 } else { floor };
            self.gain += (target - self.gain) * if target > self.gain { up } else { down };
            *l *= self.gain;
            *r *= self.gain;
        }
    }
}

const DEESSER_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Frequency", "Hz", 3000.0, 10000.0, 4800.0),
    ParamSpec::new(1, "Sensitivity", "%", 0.0, 100.0, 50.0),
    ParamSpec::new(2, "Reduction", "dB", 0.0, 24.0, 9.0),
    ParamSpec::new(3, "Listen", "Off|On", 0.0, 1.0, 0.0),
];

/// Softens "s" and "sh". It goes by how much of the sound is hiss, not by how loud it is, so it
/// works the same on quiet and loud singing.
pub struct DeEsserFx {
    sr: f32,
    values: [f32; DEESSER_PARAMS.len()],
    /// Linkwitz-Riley halves: put back together they add up to the whole sound.
    high: [Biquad; 2],
    low: [Biquad; 2],
    hiss: f32,
    whole: f32,
    cut: f32,
}

impl DeEsserFx {
    fn tune(&mut self) {
        const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
        self.high.iter_mut().for_each(|f| f.set_highpass(self.sr, self.values[0], Q));
        self.low.iter_mut().for_each(|f| f.set_lowpass(self.sr, self.values[0], Q));
    }
}

impl DspfPlugin for DeEsserFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: DEESSER_ID.into(),
            name: "De-Esser".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let mut fx = Self {
            sr: sample_rate,
            values: std::array::from_fn(|i| DEESSER_PARAMS[i].default_value),
            high: [Biquad::identity(); 2],
            low: [Biquad::identity(); 2],
            hiss: 0.0,
            whole: 0.0,
            cut: 0.0,
        };
        fx.tune();
        fx
    }

    fn reset(&mut self, sample_rate: f32) {
        let values = self.values;
        *self = Self { values, ..Self::create(sample_rate) };
        self.tune();
    }

    fn params(&self) -> &[ParamSpec] {
        DEESSER_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        self.values.get(id as usize).copied().unwrap_or(0.0)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if let Some(p) = DEESSER_PARAMS.get(id as usize) {
            self.values[id as usize] = value.clamp(p.min, p.max);
            if id == 0 {
                self.tune();
            }
        }
    }

    /// How far the hiss is turned down, in dB.
    fn meters(&self) -> [f32; 4] {
        [self.cut, 0.0, 0.0, 0.0]
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let most = self.values[2];
        let listen = self.values[3] >= 0.5;
        // The share of hiss, in dB below the whole sound, from which it is turned down.
        let limit = -2.0 - 16.0 * self.values[1] / 100.0;
        let (rise, fall) = (rate(1.0, self.sr), rate(35.0, self.sr));
        let (cut_in, cut_out) = (rate(1.5, self.sr), rate(40.0, self.sr));
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let split = |f: &mut [Biquad; 2]| {
                let (a, b) = f[0].process_stereo(*l, *r);
                f[1].process_stereo(a, b)
            };
            let (hl, hr) = split(&mut self.high);
            let (ll, lr) = split(&mut self.low);
            let follow = |env: &mut f32, x: f32| *env += (x - *env) * if x > *env { rise } else { fall };
            follow(&mut self.hiss, hl.abs().max(hr.abs()));
            follow(&mut self.whole, l.abs().max(r.abs()));
            let share = to_db(self.hiss) - to_db(self.whole);
            let wanted = if self.whole < 1.0e-4 { 0.0 } else { ((share - limit) * 1.5).clamp(0.0, most) };
            self.cut += (wanted - self.cut) * if wanted > self.cut { cut_in } else { cut_out };
            let g = db_to_gain(-self.cut);
            (*l, *r) = if listen { (hl, hr) } else { (ll + hl * g, lr + hr * g) };
        }
    }
}
