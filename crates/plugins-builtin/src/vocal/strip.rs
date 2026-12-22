//! Vocal Strip: everything a voice usually needs before the reverb, in one window
//! (`org.depeche.fx.vocal_strip`).

use dspf_api::{DspfCategory, DspfEvent, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

use super::dynamics::{rate, to_db};
use crate::effects::{Biquad, db_to_gain};

pub const STRIP_ID: &str = "org.depeche.fx.vocal_strip";

const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Low cut", "Hz", 20.0, 300.0, 90.0),
    ParamSpec::new(1, "Body", "dB", -12.0, 12.0, 0.0),
    ParamSpec::new(2, "Presence", "dB", -12.0, 12.0, 2.5),
    ParamSpec::new(3, "Air", "dB", -12.0, 12.0, 2.0),
    ParamSpec::new(4, "Compress", "%", 0.0, 100.0, 40.0),
    ParamSpec::new(5, "Warmth", "%", 0.0, 100.0, 15.0),
    ParamSpec::new(6, "Output", "dB", -12.0, 12.0, 0.0),
];

pub struct VocalStripFx {
    sr: f32,
    values: [f32; PARAMS.len()],
    low_cut: [Biquad; 2],
    body: Biquad,
    presence: Biquad,
    air: Biquad,
    level: f32,
    cut: f32,
}

impl VocalStripFx {
    fn tune(&mut self) {
        let [low_cut, body, presence, air, ..] = self.values;
        for (f, q) in self.low_cut.iter_mut().zip([0.541, 1.307]) {
            f.set_highpass(self.sr, low_cut, q);
        }
        self.body.set_peaking(self.sr, 220.0, 0.8, body);
        self.presence.set_peaking(self.sr, 3_400.0, 0.8, presence);
        self.air.set_high_shelf(self.sr, 10_500.0, air);
    }
}

impl DspfPlugin for VocalStripFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: STRIP_ID.into(),
            name: "Vocal Strip".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let mut fx = Self {
            sr: sample_rate,
            values: std::array::from_fn(|i| PARAMS[i].default_value),
            low_cut: [Biquad::identity(); 2],
            body: Biquad::identity(),
            presence: Biquad::identity(),
            air: Biquad::identity(),
            level: 0.0,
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
        PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        self.values.get(id as usize).copied().unwrap_or(0.0)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if let Some(p) = PARAMS.get(id as usize) {
            self.values[id as usize] = value.clamp(p.min, p.max);
            if id < 4 {
                self.tune();
            }
        }
    }

    /// Gain reduction in dB.
    fn meters(&self) -> [f32; 4] {
        [self.cut, 0.0, 0.0, 0.0]
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let press = self.values[4] / 100.0;
        // More compression reaches further down and holds harder; the level is made up for.
        let threshold = -10.0 - 22.0 * press;
        let slope = 1.0 - 1.0 / (1.0 + 5.0 * press);
        let makeup = db_to_gain(-threshold * slope * 0.42);
        let (rise, fall) = (rate(4.0, self.sr), rate(110.0, self.sr));
        let drive = 1.0 + self.values[5] / 100.0 * 4.0;
        let warmth = self.values[5] / 100.0;
        let out = db_to_gain(self.values[6]);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut x = (*l, *r);
            for f in self.low_cut.iter_mut().chain([&mut self.body, &mut self.presence, &mut self.air]) {
                x = f.process_stereo(x.0, x.1);
            }
            let peak = x.0.abs().max(x.1.abs());
            self.level += (peak - self.level) * if peak > self.level { rise } else { fall };
            self.cut = ((to_db(self.level) - threshold) * slope).max(0.0);
            let g = db_to_gain(-self.cut) * makeup;
            // Even harmonics, as from a tube: the curve is a little steeper on one side.
            let warm = |v: f32| {
                let bent = ((v * drive + 0.12).tanh() - 0.12f32.tanh()) / drive * 1.05;
                v + (bent - v) * warmth
            };
            *l = warm(x.0 * g) * out;
            *r = warm(x.1 * g) * out;
        }
    }
}
