//! Vocal Doubler: the same singer a second and third time, a little off, left and right
//! (`org.depeche.fx.doubler`).

use std::f32::consts::PI;

use dspf_api::{DspfCategory, DspfEvent, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

pub const DOUBLER_ID: &str = "org.depeche.fx.doubler";

const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Detune", "ct", 0.0, 40.0, 11.0),
    ParamSpec::new(1, "Delay", "ms", 5.0, 60.0, 20.0),
    ParamSpec::new(2, "Width", "%", 0.0, 100.0, 90.0),
    ParamSpec::new(3, "Doubles", "%", 0.0, 100.0, 45.0),
];

/// Length of the stretch that is played faster or slower before jumping back, in seconds.
const WINDOW: f32 = 0.045;

/// A copy with a slightly different pitch: two playheads that drift through a delay line and
/// fade into each other.
struct Copy {
    buf: Vec<f32>,
    pos: usize,
    phase: f32,
}

impl Copy {
    fn new(sr: f32, phase: f32) -> Self {
        Self { buf: vec![0.0; ((0.07 + WINDOW) * sr) as usize + 8], pos: 0, phase }
    }

    #[inline]
    fn next(&mut self, x: f32, cents: f32, delay: f32, window: f32) -> f32 {
        let len = self.buf.len();
        self.buf[self.pos] = x;
        let drift = 1.0 - 2f32.powf(cents / 1200.0);
        self.phase = (self.phase + drift / window).rem_euclid(1.0);
        let mut out = 0.0;
        for p in [self.phase, (self.phase + 0.5) % 1.0] {
            let at = self.pos as f32 + len as f32 - delay - p * window;
            let i = at.floor();
            let u = at - i;
            let i = i as usize;
            out += (self.buf[i % len] * (1.0 - u) + self.buf[(i + 1) % len] * u) * (PI * p).sin().powi(2);
        }
        self.pos = (self.pos + 1) % len;
        out
    }
}

pub struct DoublerFx {
    sr: f32,
    values: [f32; PARAMS.len()],
    copies: [Copy; 2],
}

impl DspfPlugin for DoublerFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: DOUBLER_ID.into(),
            name: "Vocal Doubler".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            values: std::array::from_fn(|i| PARAMS[i].default_value),
            copies: [Copy::new(sample_rate, 0.0), Copy::new(sample_rate, 0.37)],
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        *self = Self { values: self.values, ..Self::create(sample_rate) };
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
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let [detune, delay, width, doubles] = self.values;
        let window = WINDOW * self.sr;
        let delay = delay * 0.001 * self.sr;
        let level = doubles / 100.0;
        let far = 0.5 + width / 200.0;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = (*l + *r) * 0.5;
            let a = self.copies[0].next(x, detune, delay, window) * level;
            let b = self.copies[1].next(x, -detune, delay * 1.27, window) * level;
            *l += a * far + b * (1.0 - far);
            *r += b * far + a * (1.0 - far);
        }
    }
}
