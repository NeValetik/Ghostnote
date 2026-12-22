//! Built-in studio mixing and mastering audio effects (`DspfCategory::Effect`).
//!
//! All effects process stereo audio in-place with zero allocations inside `process()`.

use std::f32::consts::{PI, TAU};

use dspf_api::{DspfCategory, DspfEvent, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

#[inline]
pub(crate) fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// Standard RBJ stereo biquad filter.
#[derive(Clone, Copy, Default)]
pub(crate) struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1_l: f32,
    z2_l: f32,
    z1_r: f32,
    z2_r: f32,
}

impl Biquad {
    pub(crate) fn identity() -> Self {
        Self {
            b0: 1.0,
            ..Default::default()
        }
    }

    pub(crate) fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    pub(crate) fn set_low_shelf(&mut self, sr: f32, freq: f32, gain_db: f32) {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = TAU * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / 2.0 * 2.0_f32.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha;
        self.normalize(b0, b1, b2, a0, a1, a2);
    }

    pub(crate) fn set_high_shelf(&mut self, sr: f32, freq: f32, gain_db: f32) {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = TAU * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / 2.0 * 2.0_f32.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha;
        self.normalize(b0, b1, b2, a0, a1, a2);
    }

    pub(crate) fn set_peaking(&mut self, sr: f32, freq: f32, q: f32, gain_db: f32) {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = TAU * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / (2.0 * q.max(0.2));

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha / a;
        self.normalize(b0, b1, b2, a0, a1, a2);
    }

    pub(crate) fn set_highpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = TAU * (freq / sr.max(1.0)).clamp(0.0004, 0.45);
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / (2.0 * q.max(0.3));
        let b0 = (1.0 + cos_w) * 0.5;
        let b1 = -(1.0 + cos_w);
        let b2 = (1.0 + cos_w) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha;
        self.normalize(b0, b1, b2, a0, a1, a2);
    }

    pub(crate) fn set_lowpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = TAU * (freq / sr.max(1.0)).clamp(0.0004, 0.45);
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / (2.0 * q.max(0.3));
        let b0 = (1.0 - cos_w) * 0.5;
        let b1 = 1.0 - cos_w;
        let b2 = (1.0 - cos_w) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha;
        self.normalize(b0, b1, b2, a0, a1, a2);
    }

    #[inline]
    fn normalize(&mut self, b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) {
        let inv = 1.0 / a0.max(1e-9);
        self.b0 = b0 * inv;
        self.b1 = b1 * inv;
        self.b2 = b2 * inv;
        self.a1 = a1 * inv;
        self.a2 = a2 * inv;
    }

    #[inline]
    pub(crate) fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let ol = self.b0 * l + self.z1_l;
        self.z1_l = self.b1 * l - self.a1 * ol + self.z2_l;
        self.z2_l = self.b2 * l - self.a2 * ol;

        let or = self.b0 * r + self.z1_r;
        self.z1_r = self.b1 * r - self.a1 * or + self.z2_r;
        self.z2_r = self.b2 * r - self.a2 * or;
        (ol, or)
    }
}

// ===========================================================================
// 1. 3-BAND EQ (`org.depeche.fx.eq3`)
// ===========================================================================
const EQ3_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Low", "dB", -12.0, 12.0, 0.0),
    ParamSpec::new(1, "Mid", "dB", -12.0, 12.0, 0.0),
    ParamSpec::new(2, "High", "dB", -12.0, 12.0, 0.0),
    ParamSpec::new(3, "HPF", "Hz", 20.0, 400.0, 20.0),
    ParamSpec::new(4, "Output", "dB", -12.0, 12.0, 0.0),
];

pub struct Eq3Fx {
    sr: f32,
    low_db: f32,
    mid_db: f32,
    high_db: f32,
    hpf_hz: f32,
    out_db: f32,
    low: Biquad,
    mid: Biquad,
    high: Biquad,
    hpf: Biquad,
}

impl Eq3Fx {
    fn update(&mut self) {
        self.low.set_low_shelf(self.sr, 120.0, self.low_db);
        self.mid.set_peaking(self.sr, 1000.0, 0.9, self.mid_db);
        self.high.set_high_shelf(self.sr, 6500.0, self.high_db);
        self.hpf.set_highpass(self.sr, self.hpf_hz, 0.707);
    }
}

impl DspfPlugin for Eq3Fx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.eq3".into(),
            name: "3-Band EQ".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            low_db: 0.0,
            mid_db: 0.0,
            high_db: 0.0,
            hpf_hz: 20.0,
            out_db: 0.0,
            low: Biquad::identity(),
            mid: Biquad::identity(),
            high: Biquad::identity(),
            hpf: Biquad::identity(),
        };
        s.update();
        s
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        self.low.reset();
        self.mid.reset();
        self.high.reset();
        self.hpf.reset();
        self.update();
    }

    fn params(&self) -> &'static [ParamSpec] {
        EQ3_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.low_db,
            1 => self.mid_db,
            2 => self.high_db,
            3 => self.hpf_hz,
            4 => self.out_db,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.low_db = value.clamp(-12.0, 12.0),
            1 => self.mid_db = value.clamp(-12.0, 12.0),
            2 => self.high_db = value.clamp(-12.0, 12.0),
            3 => self.hpf_hz = value.clamp(20.0, 400.0),
            4 => self.out_db = value.clamp(-12.0, 12.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let gain = db_to_gain(self.out_db);
        let use_hpf = self.hpf_hz > 21.0;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (mut sl, mut sr) = (*l, *r);
            if use_hpf {
                (sl, sr) = self.hpf.process_stereo(sl, sr);
            }
            (sl, sr) = self.low.process_stereo(sl, sr);
            (sl, sr) = self.mid.process_stereo(sl, sr);
            (sl, sr) = self.high.process_stereo(sl, sr);
            *l = sl * gain;
            *r = sr * gain;
        }
    }
}

// ===========================================================================
// 2. COMPRESSOR (`org.depeche.fx.compressor`)
// ===========================================================================
const COMP_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Threshold", "dB", -40.0, 0.0, -14.0),
    ParamSpec::new(1, "Ratio", ":1", 1.0, 16.0, 4.0),
    ParamSpec::new(2, "Attack", "ms", 1.0, 80.0, 10.0),
    ParamSpec::new(3, "Release", "ms", 20.0, 500.0, 110.0),
    ParamSpec::new(4, "Makeup", "dB", 0.0, 18.0, 3.0),
];

pub struct CompressorFx {
    sr: f32,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
    env: f32,
}

impl DspfPlugin for CompressorFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.compressor".into(),
            name: "Compressor".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            threshold_db: -14.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 110.0,
            makeup_db: 3.0,
            env: 0.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        self.env = 0.0;
    }

    fn params(&self) -> &'static [ParamSpec] {
        COMP_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.threshold_db,
            1 => self.ratio,
            2 => self.attack_ms,
            3 => self.release_ms,
            4 => self.makeup_db,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.threshold_db = value.clamp(-40.0, 0.0),
            1 => self.ratio = value.clamp(1.0, 16.0),
            2 => self.attack_ms = value.clamp(1.0, 80.0),
            3 => self.release_ms = value.clamp(20.0, 500.0),
            4 => self.makeup_db = value.clamp(0.0, 18.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        self.compress(left, right, None);
    }

    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: (&[f32], &[f32]),
        _events: &[DspfEvent],
        _host: &DspfHostInfo,
    ) {
        self.compress(left, right, Some(key));
    }
}

impl CompressorFx {
    /// Turns the signal down by how loud it is, or by how loud `key` is.
    fn compress(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let atk = (-1.0 / ((self.attack_ms * 0.001) * self.sr).max(1.0)).exp();
        let rel = (-1.0 / ((self.release_ms * 0.001) * self.sr).max(1.0)).exp();
        let makeup = db_to_gain(self.makeup_db);
        let knee = 4.0_f32;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let (key_l, key_r) = key.map_or((*l, *r), |(kl, kr)| (kl[i], kr[i]));
            let det = key_l.abs().max(key_r.abs());
            let coeff = if det > self.env { atk } else { rel };
            self.env = det + coeff * (self.env - det);
            let env_db = 20.0 * self.env.max(1e-6).log10();
            let over = env_db - self.threshold_db;
            let gr_db = if over <= -knee * 0.5 {
                0.0
            } else if over >= knee * 0.5 {
                over * (1.0 - 1.0 / self.ratio)
            } else {
                let x = over + knee * 0.5;
                (1.0 - 1.0 / self.ratio) * (x * x) / (2.0 * knee)
            };
            let g = db_to_gain(-gr_db) * makeup;
            *l *= g;
            *r *= g;
        }
    }
}

// ===========================================================================
// 3. STUDIO REVERB (`org.depeche.fx.reverb`) — Freeverb-style stereo tank
// ===========================================================================
const REVERB_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Size", "%", 10.0, 100.0, 62.0),
    ParamSpec::new(1, "Damping", "%", 0.0, 100.0, 42.0),
    ParamSpec::new(2, "Width", "%", 0.0, 100.0, 85.0),
    ParamSpec::new(3, "Mix", "%", 0.0, 100.0, 28.0),
];

struct Comb {
    buf: Vec<f32>,
    pos: usize,
    filter: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(8)],
            pos: 0,
            filter: 0.0,
        }
    }
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
        self.filter = 0.0;
    }
    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.pos];
        self.filter = out * (1.0 - damp) + self.filter * damp;
        self.buf[self.pos] = input + self.filter * feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(8)],
            pos: 0,
        }
    }
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.buf[self.pos];
        let out = -input + delayed;
        self.buf[self.pos] = input + delayed * 0.5;
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

pub struct ReverbFx {
    size: f32,
    damp: f32,
    width: f32,
    mix: f32,
    combs_l: [Comb; 4],
    combs_r: [Comb; 4],
    ap_l: [Allpass; 2],
    ap_r: [Allpass; 2],
}

impl ReverbFx {
    fn build(sr: f32) -> Self {
        let scale = (sr / 44100.0).clamp(0.5, 4.0);
        let s = |n: usize| ((n as f32) * scale) as usize;
        Self {
            size: 62.0,
            damp: 42.0,
            width: 85.0,
            mix: 28.0,
            combs_l: [
                Comb::new(s(1116)),
                Comb::new(s(1277)),
                Comb::new(s(1422)),
                Comb::new(s(1617)),
            ],
            combs_r: [
                Comb::new(s(1139)),
                Comb::new(s(1300)),
                Comb::new(s(1445)),
                Comb::new(s(1640)),
            ],
            ap_l: [Allpass::new(s(556)), Allpass::new(s(441))],
            ap_r: [Allpass::new(s(579)), Allpass::new(s(464))],
        }
    }
}

impl DspfPlugin for ReverbFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.reverb".into(),
            name: "Studio Reverb".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self::build(sample_rate)
    }

    fn reset(&mut self, sample_rate: f32) {
        let mut fresh = Self::build(sample_rate);
        fresh.size = self.size;
        fresh.damp = self.damp;
        fresh.width = self.width;
        fresh.mix = self.mix;
        *self = fresh;
        for c in self.combs_l.iter_mut().chain(self.combs_r.iter_mut()) {
            c.reset();
        }
        for a in self.ap_l.iter_mut().chain(self.ap_r.iter_mut()) {
            a.reset();
        }
    }

    fn params(&self) -> &'static [ParamSpec] {
        REVERB_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.size,
            1 => self.damp,
            2 => self.width,
            3 => self.mix,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.size = value.clamp(10.0, 100.0),
            1 => self.damp = value.clamp(0.0, 100.0),
            2 => self.width = value.clamp(0.0, 100.0),
            3 => self.mix = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let feedback = 0.62 + (self.size * 0.01) * 0.34;
        let damp = 0.08 + (self.damp * 0.01) * 0.65;
        let wet = self.mix * 0.01;
        let dry = 1.0 - wet * 0.5;
        let w = self.width * 0.01;
        let wet1 = wet * (w * 0.5 + 0.5);
        let wet2 = wet * ((1.0 - w) * 0.5);

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let inp = (*l + *r) * 0.12;
            let mut ol = 0.0;
            let mut or = 0.0;
            for c in &mut self.combs_l {
                ol += c.process(inp, feedback, damp);
            }
            for c in &mut self.combs_r {
                or += c.process(inp, feedback, damp);
            }
            for a in &mut self.ap_l {
                ol = a.process(ol);
            }
            for a in &mut self.ap_r {
                or = a.process(or);
            }
            let out_l = *l * dry + ol * wet1 + or * wet2;
            let out_r = *r * dry + or * wet1 + ol * wet2;
            *l = out_l;
            *r = out_r;
        }
    }
}

// ===========================================================================
// 4. STEREO DELAY (`org.depeche.fx.delay`)
// ===========================================================================
const DELAY_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Time", "ms", 40.0, 1000.0, 320.0),
    ParamSpec::new(1, "Feedback", "%", 0.0, 90.0, 42.0),
    ParamSpec::new(2, "Tone", "Hz", 800.0, 16000.0, 5200.0),
    ParamSpec::new(3, "Ping-Pong", "%", 0.0, 100.0, 65.0),
    ParamSpec::new(4, "Mix", "%", 0.0, 100.0, 26.0),
];

pub struct DelayFx {
    sr: f32,
    time_ms: f32,
    feedback: f32,
    tone_hz: f32,
    ping_pong: f32,
    mix: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    pos: usize,
    lp_l: f32,
    lp_r: f32,
}

impl DelayFx {
    fn alloc(sr: f32) -> (Vec<f32>, Vec<f32>) {
        let len = (sr.max(8000.0) * 1.2) as usize;
        (vec![0.0; len], vec![0.0; len])
    }
}

impl DspfPlugin for DelayFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.delay".into(),
            name: "Stereo Delay".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let (buf_l, buf_r) = Self::alloc(sample_rate);
        Self {
            sr: sample_rate,
            time_ms: 320.0,
            feedback: 42.0,
            tone_hz: 5200.0,
            ping_pong: 65.0,
            mix: 26.0,
            buf_l,
            buf_r,
            pos: 0,
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        let (bl, br) = Self::alloc(sample_rate);
        self.buf_l = bl;
        self.buf_r = br;
        self.pos = 0;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
    }

    fn params(&self) -> &'static [ParamSpec] {
        DELAY_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.time_ms,
            1 => self.feedback,
            2 => self.tone_hz,
            3 => self.ping_pong,
            4 => self.mix,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.time_ms = value.clamp(40.0, 1000.0),
            1 => self.feedback = value.clamp(0.0, 90.0),
            2 => self.tone_hz = value.clamp(800.0, 16000.0),
            3 => self.ping_pong = value.clamp(0.0, 100.0),
            4 => self.mix = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let len = self.buf_l.len();
        let delay_samps = ((self.time_ms * 0.001 * self.sr) as usize).clamp(1, len - 2);
        let fb = self.feedback * 0.01;
        let pp = self.ping_pong * 0.01;
        let wet = self.mix * 0.01;
        let dry = 1.0 - wet * 0.4;
        let alpha = 1.0 - (-TAU * self.tone_hz / self.sr.max(1.0)).exp();

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let rd = (self.pos + len - delay_samps) % len;
            let dl = self.buf_l[rd];
            let dr = self.buf_r[rd];
            self.lp_l += alpha * (dl - self.lp_l);
            self.lp_r += alpha * (dr - self.lp_r);

            let fb_l = self.lp_l * (1.0 - pp) + self.lp_r * pp;
            let fb_r = self.lp_r * (1.0 - pp) + self.lp_l * pp;
            self.buf_l[self.pos] = *l + fb_l * fb;
            self.buf_r[self.pos] = *r + fb_r * fb;
            self.pos = (self.pos + 1) % len;

            *l = *l * dry + self.lp_l * wet;
            *r = *r * dry + self.lp_r * wet;
        }
    }
}

// ===========================================================================
// 5. WARM SATURATOR (`org.depeche.fx.saturator`)
// ===========================================================================
const SAT_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Drive", "%", 0.0, 100.0, 35.0),
    ParamSpec::new(1, "Tone", "Hz", 1000.0, 18000.0, 11000.0),
    ParamSpec::new(2, "Output", "dB", -12.0, 6.0, 0.0),
    ParamSpec::new(3, "Mix", "%", 0.0, 100.0, 80.0),
];

pub struct SaturatorFx {
    sr: f32,
    drive: f32,
    tone_hz: f32,
    out_db: f32,
    mix: f32,
    lp: Biquad,
}

impl DspfPlugin for SaturatorFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.saturator".into(),
            name: "Warm Saturator".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let mut lp = Biquad::identity();
        lp.set_lowpass(sample_rate, 11000.0, 0.707);
        Self {
            sr: sample_rate,
            drive: 35.0,
            tone_hz: 11000.0,
            out_db: 0.0,
            mix: 80.0,
            lp,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        self.lp.reset();
        self.lp.set_lowpass(self.sr, self.tone_hz, 0.707);
    }

    fn params(&self) -> &'static [ParamSpec] {
        SAT_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.drive,
            1 => self.tone_hz,
            2 => self.out_db,
            3 => self.mix,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.drive = value.clamp(0.0, 100.0),
            1 => {
                self.tone_hz = value.clamp(1000.0, 18000.0);
                self.lp.set_lowpass(self.sr, self.tone_hz, 0.707);
            }
            2 => self.out_db = value.clamp(-12.0, 6.0),
            3 => self.mix = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let k = 1.0 + (self.drive * 0.01) * 9.0;
        let inv = 1.0 / k.tanh();
        let wet = self.mix * 0.01;
        let out_g = db_to_gain(self.out_db);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let sl = ((*l * k).tanh() * inv).clamp(-1.5, 1.5);
            let sr = ((*r * k).tanh() * inv).clamp(-1.5, 1.5);
            let (fl, fr) = self.lp.process_stereo(sl, sr);
            *l = (*l * (1.0 - wet) + fl * wet) * out_g;
            *r = (*r * (1.0 - wet) + fr * wet) * out_g;
        }
    }
}

// ===========================================================================
// 5b. GHOSTNOTE SOFT CLIP (`org.depeche.fx.softclip`)
// ===========================================================================
//
// A waveshaper whose transfer curve is the thing you edit. Up to the knee the level passes
// untouched; past it the curve bends smoothly and settles at the ceiling, so peaks are rounded
// off instead of chopped. The UI draws the same curve (`ui/src/softClip.ts`), keep them in sync.

pub const SOFT_CLIP_ID: &str = "org.depeche.fx.softclip";

const SOFT_CLIP_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Drive", "dB", 0.0, 24.0, 6.0),
    ParamSpec::new(1, "Ceiling", "dB", -12.0, 0.0, -1.0),
    ParamSpec::new(2, "Knee", "%", 0.0, 100.0, 60.0),
    ParamSpec::new(3, "Output", "dB", -12.0, 12.0, 0.0),
    ParamSpec::new(4, "Mix", "%", 0.0, 100.0, 100.0),
];

/// The soft-clip transfer curve: `x` in, level out.
///
/// `ceiling` is the linear level the output never exceeds. `knee` (0..=1) is how early the curve
/// starts to bend: 0 clips hard right at the ceiling, 1 starts bending at 5% of it. Below the
/// knee the curve is the identity; above it, a tanh with the same slope at the join, so there is
/// no corner there.
pub fn soft_clip_curve(x: f32, ceiling: f32, knee: f32) -> f32 {
    let t = ceiling * (1.0 - 0.95 * knee.clamp(0.0, 1.0));
    let a = x.abs();
    if a <= t {
        return x;
    }
    let w = ceiling - t;
    let y = if w <= 1e-6 { ceiling } else { t + w * ((a - t) / w).tanh() };
    y.copysign(x)
}

pub struct SoftClipFx {
    sr: f32,
    drive_db: f32,
    ceiling_db: f32,
    knee: f32,
    out_db: f32,
    mix: f32,
    /// Smoothed linear gains, so turning a knob does not click.
    drive_s: f32,
    out_s: f32,
}

impl DspfPlugin for SoftClipFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: SOFT_CLIP_ID.into(),
            name: "Ghostnote Soft Clip".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            drive_db: 6.0,
            ceiling_db: -1.0,
            knee: 0.6,
            out_db: 0.0,
            mix: 100.0,
            drive_s: db_to_gain(6.0),
            out_s: 1.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        self.drive_s = db_to_gain(self.drive_db);
        self.out_s = db_to_gain(self.out_db);
    }

    fn params(&self) -> &'static [ParamSpec] {
        SOFT_CLIP_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.drive_db,
            1 => self.ceiling_db,
            2 => self.knee * 100.0,
            3 => self.out_db,
            4 => self.mix,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.drive_db = value.clamp(0.0, 24.0),
            1 => self.ceiling_db = value.clamp(-12.0, 0.0),
            2 => self.knee = (value * 0.01).clamp(0.0, 1.0),
            3 => self.out_db = value.clamp(-12.0, 12.0),
            4 => self.mix = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let drive_t = db_to_gain(self.drive_db);
        let out_t = db_to_gain(self.out_db);
        let ceiling = db_to_gain(self.ceiling_db);
        let knee = self.knee;
        let wet = self.mix * 0.01;
        // ~5 ms glide towards the target gains.
        let k = 1.0 - (-1.0 / (0.005 * self.sr.max(8000.0))).exp();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.drive_s += (drive_t - self.drive_s) * k;
            self.out_s += (out_t - self.out_s) * k;
            let wl = soft_clip_curve(*l * self.drive_s, ceiling, knee);
            let wr = soft_clip_curve(*r * self.drive_s, ceiling, knee);
            *l = (*l * (1.0 - wet) + wl * wet) * self.out_s;
            *r = (*r * (1.0 - wet) + wr * wet) * self.out_s;
        }
    }
}

// ===========================================================================
// 6. STEREO CHORUS (`org.depeche.fx.chorus`)
// ===========================================================================
const CHORUS_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Rate", "Hz", 0.1, 6.0, 0.85),
    ParamSpec::new(1, "Depth", "%", 0.0, 100.0, 55.0),
    ParamSpec::new(2, "Mix", "%", 0.0, 100.0, 40.0),
];

pub struct ChorusFx {
    sr: f32,
    rate: f32,
    depth: f32,
    mix: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    pos: usize,
    phase: f32,
}

impl ChorusFx {
    fn alloc(sr: f32) -> (Vec<f32>, Vec<f32>) {
        let len = (sr.max(8000.0) * 0.08) as usize;
        (vec![0.0; len.max(256)], vec![0.0; len.max(256)])
    }
}

impl DspfPlugin for ChorusFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.chorus".into(),
            name: "Stereo Chorus".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let (buf_l, buf_r) = Self::alloc(sample_rate);
        Self {
            sr: sample_rate,
            rate: 0.85,
            depth: 55.0,
            mix: 40.0,
            buf_l,
            buf_r,
            pos: 0,
            phase: 0.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        let (bl, br) = Self::alloc(sample_rate);
        self.buf_l = bl;
        self.buf_r = br;
        self.pos = 0;
        self.phase = 0.0;
    }

    fn params(&self) -> &'static [ParamSpec] {
        CHORUS_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.rate,
            1 => self.depth,
            2 => self.mix,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.rate = value.clamp(0.1, 6.0),
            1 => self.depth = value.clamp(0.0, 100.0),
            2 => self.mix = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let len = self.buf_l.len();
        let base = 0.012 * self.sr;
        let mod_amp = (self.depth * 0.01) * 0.008 * self.sr;
        let inc = TAU * self.rate / self.sr.max(1.0);
        let wet = self.mix * 0.01;
        let dry = 1.0 - wet * 0.35;

        let read_interp = |buf: &[f32], pos: usize, delay: f32| -> f32 {
            let d = delay.clamp(1.0, (len - 2) as f32);
            let i0 = d.floor() as usize;
            let frac = d - i0 as f32;
            let a = buf[(pos + len - i0) % len];
            let b = buf[(pos + len - i0 - 1) % len];
            a + (b - a) * frac
        };

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.buf_l[self.pos] = *l;
            self.buf_r[self.pos] = *r;

            let lfo_l = self.phase.sin();
            let lfo_r = (self.phase + PI * 0.5).sin();
            self.phase = (self.phase + inc) % TAU;

            let dl = read_interp(&self.buf_l, self.pos, base + lfo_l * mod_amp);
            let dr = read_interp(&self.buf_r, self.pos, base + lfo_r * mod_amp);
            self.pos = (self.pos + 1) % len;

            *l = *l * dry + dl * wet;
            *r = *r * dry + dr * wet;
        }
    }
}

// ===========================================================================
// 7. MASTER LIMITER (`org.depeche.fx.limiter`)
// ===========================================================================
const LIMITER_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Gain", "dB", 0.0, 18.0, 3.0),
    ParamSpec::new(1, "Ceiling", "dB", -6.0, 0.0, -0.3),
    ParamSpec::new(2, "Release", "ms", 15.0, 400.0, 80.0),
];

pub struct LimiterFx {
    sr: f32,
    gain_db: f32,
    ceiling_db: f32,
    release_ms: f32,
    env: f32,
}

impl DspfPlugin for LimiterFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.limiter".into(),
            name: "Master Limiter".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate,
            gain_db: 3.0,
            ceiling_db: -0.3,
            release_ms: 80.0,
            env: 1.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        self.env = 1.0;
    }

    fn params(&self) -> &'static [ParamSpec] {
        LIMITER_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.gain_db,
            1 => self.ceiling_db,
            2 => self.release_ms,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.gain_db = value.clamp(0.0, 18.0),
            1 => self.ceiling_db = value.clamp(-6.0, 0.0),
            2 => self.release_ms = value.clamp(15.0, 400.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let drive = db_to_gain(self.gain_db);
        let ceil = db_to_gain(self.ceiling_db);
        let rel = (-1.0 / ((self.release_ms * 0.001) * self.sr).max(1.0)).exp();

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let sl = *l * drive;
            let sr = *r * drive;
            let peak = sl.abs().max(sr.abs());
            let target_gain = if peak > ceil { ceil / peak } else { 1.0 };
            if target_gain < self.env {
                self.env = target_gain;
            } else {
                self.env = target_gain + rel * (self.env - target_gain);
            }
            *l = (sl * self.env).clamp(-ceil, ceil);
            *r = (sr * self.env).clamp(-ceil, ceil);
        }
    }
}

// ===========================================================================
// 8. MASTER TONE & WIDTH (`org.depeche.fx.master_tone`)
// ===========================================================================
const MASTER_TONE_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Sub", "dB", -6.0, 6.0, 1.0),
    ParamSpec::new(1, "Air", "dB", -6.0, 6.0, 1.5),
    ParamSpec::new(2, "Width", "%", 0.0, 180.0, 110.0),
    ParamSpec::new(3, "Trim", "dB", -6.0, 6.0, 0.0),
];

pub struct MasterToneFx {
    sr: f32,
    sub_db: f32,
    air_db: f32,
    width: f32,
    trim_db: f32,
    sub: Biquad,
    air: Biquad,
}

impl MasterToneFx {
    fn update(&mut self) {
        self.sub.set_low_shelf(self.sr, 68.0, self.sub_db);
        self.air.set_high_shelf(self.sr, 10000.0, self.air_db);
    }
}

impl DspfPlugin for MasterToneFx {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.fx.master_tone".into(),
            name: "Master Tone & Width".into(),
            vendor: "Ghostnote".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            sub_db: 1.0,
            air_db: 1.5,
            width: 110.0,
            trim_db: 0.0,
            sub: Biquad::identity(),
            air: Biquad::identity(),
        };
        s.update();
        s
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate;
        self.sub.reset();
        self.air.reset();
        self.update();
    }

    fn params(&self) -> &'static [ParamSpec] {
        MASTER_TONE_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.sub_db,
            1 => self.air_db,
            2 => self.width,
            3 => self.trim_db,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.sub_db = value.clamp(-6.0, 6.0),
            1 => self.air_db = value.clamp(-6.0, 6.0),
            2 => self.width = value.clamp(0.0, 180.0),
            3 => self.trim_db = value.clamp(-6.0, 6.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], _events: &[DspfEvent], _host: &DspfHostInfo) {
        let w = self.width * 0.01;
        let trim = db_to_gain(self.trim_db);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (sl, sr) = self.sub.process_stereo(*l, *r);
            let (al, ar) = self.air.process_stereo(sl, sr);
            let mid = 0.5 * (al + ar);
            let side = 0.5 * (al - ar) * w;
            *l = (mid + side) * trim;
            *r = (mid - side) * trim;
        }
    }
}

#[cfg(test)]
mod soft_clip_tests {
    use super::*;

    #[test]
    fn identity_below_the_knee_and_never_above_the_ceiling() {
        let ceiling = db_to_gain(-1.0);
        for knee in [0.0, 0.3, 0.6, 1.0] {
            let t = ceiling * (1.0 - 0.95 * knee);
            assert_eq!(soft_clip_curve(t * 0.5, ceiling, knee), t * 0.5);
            assert_eq!(soft_clip_curve(-t * 0.5, ceiling, knee), -t * 0.5);
            for i in 0..=400 {
                let x = i as f32 * 0.05;
                assert!(soft_clip_curve(x, ceiling, knee) <= ceiling + 1e-6, "knee {knee} x {x}");
                assert!(soft_clip_curve(-x, ceiling, knee) >= -ceiling - 1e-6);
            }
        }
    }

    #[test]
    fn curve_is_monotonic_odd_and_has_no_jump_at_the_knee() {
        let ceiling = 0.8;
        for knee in [0.0, 0.5, 1.0] {
            let mut prev = 0.0;
            for i in 0..=2000 {
                let x = i as f32 * 0.002;
                let y = soft_clip_curve(x, ceiling, knee);
                assert!(y >= prev - 1e-6, "not monotonic at {x} (knee {knee})");
                assert!((soft_clip_curve(-x, ceiling, knee) + y).abs() < 1e-6);
                assert!(y - prev < 0.0021, "jump at {x} (knee {knee})");
                prev = y;
            }
        }
    }

    #[test]
    fn effect_limits_a_hot_signal_to_the_ceiling() {
        let mut fx = SoftClipFx::create(44100.0);
        fx.set_param(0, 12.0);
        fx.set_param(1, -6.0);
        let mut l: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.05).sin() * 1.5).collect();
        let mut r = l.clone();
        let host = DspfHostInfo { sample_rate: 44100.0, bpm: 120.0, is_playing: true };
        fx.process(&mut l, &mut r, &[], &host);
        let peak = l.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!(peak <= db_to_gain(-6.0) + 1e-3 && peak > 0.4, "peak {peak}");
    }
}
