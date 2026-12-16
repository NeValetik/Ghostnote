//! **Depeche Equalizer** — 7-band parametric equalizer inspired by FL Studio Parametric EQ 2.
//!
//! Features:
//! - 7 independent stereo bands (Low Shelf, Peaking ×5, High Shelf by default)
//! - 8 filter modes per band: Off, Low Pass, Band Pass, High Pass, Notch, Low Shelf, Peaking, High Shelf
//! - Per-band filter order / steepness (12 / 24 / 36 / 48 dB/oct via cascaded biquad stages)
//! - Smooth coefficient interpolation (click-free live dragging) & Main Output Level
//! - Zero heap allocations inside `process()`

use std::f32::consts::TAU;

use dspf_api::{DspfCategory, DspfEvent, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

pub const DEPECHE_EQ_ID: &str = "org.depeche.fx.depeche_eq";
pub const NUM_BANDS: usize = 7;
pub const PARAMS_PER_BAND: usize = 5;
pub const PARAM_MAIN_LEVEL: u32 = (NUM_BANDS * PARAMS_PER_BAND) as u32; // 35
const MAX_STAGES: usize = 4;

pub const DEFAULT_FREQS: [f32; NUM_BANDS] = [45.0, 125.0, 320.0, 800.0, 2000.0, 5500.0, 12000.0];
pub const DEFAULT_QS: [f32; NUM_BANDS] = [0.71, 1.2, 1.2, 1.2, 1.2, 1.2, 0.71];
/// Default filter types: Band 1 = Low Shelf (5), Bands 2–6 = Peaking (6), Band 7 = High Shelf (7).
pub const DEFAULT_TYPES: [f32; NUM_BANDS] = [5.0, 6.0, 6.0, 6.0, 6.0, 6.0, 7.0];

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BandType {
    Off = 0,
    LowPass = 1,
    BandPass = 2,
    HighPass = 3,
    Notch = 4,
    LowShelf = 5,
    Peaking = 6,
    HighShelf = 7,
}

impl BandType {
    pub fn from_f32(v: f32) -> Self {
        match v.round() as i32 {
            0 => Self::Off,
            1 => Self::LowPass,
            2 => Self::BandPass,
            3 => Self::HighPass,
            4 => Self::Notch,
            5 => Self::LowShelf,
            7 => Self::HighShelf,
            _ => Self::Peaking,
        }
    }
}

#[derive(Clone, Copy)]
struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Default for Coeffs {
    fn default() -> Self {
        Self::identity()
    }
}

impl Coeffs {
    #[inline]
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    #[inline]
    fn normalize(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        let inv = if a0.abs() > 1e-12 { 1.0 / a0 } else { 1.0 };
        Self {
            b0: b0 * inv,
            b1: b1 * inv,
            b2: b2 * inv,
            a1: a1 * inv,
            a2: a2 * inv,
        }
    }

    fn design(kind: BandType, sr: f32, freq: f32, gain_db: f32, q: f32) -> Self {
        if kind == BandType::Off {
            return Self::identity();
        }
        let nyq_ratio = (freq / sr.max(1.0)).clamp(0.00035, 0.485);
        let w0 = TAU * nyq_ratio;
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let q = q.clamp(0.2, 12.0);
        let alpha = sin_w / (2.0 * q);

        match kind {
            BandType::Off => Self::identity(),
            BandType::LowPass => {
                let b0 = (1.0 - cos_w) * 0.5;
                let b1 = 1.0 - cos_w;
                let b2 = (1.0 - cos_w) * 0.5;
                let a0 = 1.0 + alpha;
                let a1 = -2.0 * cos_w;
                let a2 = 1.0 - alpha;
                Self::normalize(b0, b1, b2, a0, a1, a2)
            }
            BandType::HighPass => {
                let b0 = (1.0 + cos_w) * 0.5;
                let b1 = -(1.0 + cos_w);
                let b2 = (1.0 + cos_w) * 0.5;
                let a0 = 1.0 + alpha;
                let a1 = -2.0 * cos_w;
                let a2 = 1.0 - alpha;
                Self::normalize(b0, b1, b2, a0, a1, a2)
            }
            BandType::BandPass => {
                let b0 = alpha;
                let b1 = 0.0;
                let b2 = -alpha;
                let a0 = 1.0 + alpha;
                let a1 = -2.0 * cos_w;
                let a2 = 1.0 - alpha;
                Self::normalize(b0, b1, b2, a0, a1, a2)
            }
            BandType::Notch => {
                let b0 = 1.0;
                let b1 = -2.0 * cos_w;
                let b2 = 1.0;
                let a0 = 1.0 + alpha;
                let a1 = -2.0 * cos_w;
                let a2 = 1.0 - alpha;
                Self::normalize(b0, b1, b2, a0, a1, a2)
            }
            BandType::Peaking => {
                if gain_db.abs() < 0.005 {
                    return Self::identity();
                }
                let a = 10.0_f32.powf(gain_db / 40.0);
                let b0 = 1.0 + alpha * a;
                let b1 = -2.0 * cos_w;
                let b2 = 1.0 - alpha * a;
                let a0 = 1.0 + alpha / a;
                let a1 = -2.0 * cos_w;
                let a2 = 1.0 - alpha / a;
                Self::normalize(b0, b1, b2, a0, a1, a2)
            }
            BandType::LowShelf => {
                if gain_db.abs() < 0.005 {
                    return Self::identity();
                }
                let a = 10.0_f32.powf(gain_db / 40.0);
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha);
                let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w);
                let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha);
                let a0 = (a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha;
                let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w);
                let a2 = (a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha;
                Self::normalize(b0, b1, b2, a0, a1, a2)
            }
            BandType::HighShelf => {
                if gain_db.abs() < 0.005 {
                    return Self::identity();
                }
                let a = 10.0_f32.powf(gain_db / 40.0);
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha);
                let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w);
                let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha);
                let a0 = (a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha;
                let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w);
                let a2 = (a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha;
                Self::normalize(b0, b1, b2, a0, a1, a2)
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadStage {
    z1_l: f32,
    z2_l: f32,
    z1_r: f32,
    z2_r: f32,
}

impl BiquadStage {
    fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    #[inline]
    fn process_stereo(&mut self, c: &Coeffs, l: f32, r: f32) -> (f32, f32) {
        let out_l = c.b0 * l + self.z1_l;
        self.z1_l = flush_denormal(c.b1 * l - c.a1 * out_l + self.z2_l);
        self.z2_l = flush_denormal(c.b2 * l - c.a2 * out_l);

        let out_r = c.b0 * r + self.z1_r;
        self.z1_r = flush_denormal(c.b1 * r - c.a1 * out_r + self.z2_r);
        self.z2_r = flush_denormal(c.b2 * r - c.a2 * out_r);
        (out_l, out_r)
    }
}

#[inline]
fn flush_denormal(x: f32) -> f32 {
    if x.abs() < 1e-24 { 0.0 } else { x }
}

#[derive(Clone, Copy)]
struct BandState {
    // Target parameters
    freq: f32,
    gain_db: f32,
    q: f32,
    kind: BandType,
    order: usize, // 0..=3 -> 1..=4 cascaded stages for cut/pass/notch
    // Smoothed parameters for zipper-free real-time dragging
    cur_freq: f32,
    cur_gain_db: f32,
    cur_q: f32,
    coeffs: Coeffs,
    stages: [BiquadStage; MAX_STAGES],
}

impl BandState {
    fn new(idx: usize, sr: f32) -> Self {
        let freq = DEFAULT_FREQS[idx];
        let q = DEFAULT_QS[idx];
        let kind = BandType::from_f32(DEFAULT_TYPES[idx]);
        let coeffs = Coeffs::design(kind, sr, freq, 0.0, q);
        Self {
            freq,
            gain_db: 0.0,
            q,
            kind,
            order: 0,
            cur_freq: freq,
            cur_gain_db: 0.0,
            cur_q: q,
            coeffs,
            stages: [BiquadStage::default(); MAX_STAGES],
        }
    }

    fn reset(&mut self, sr: f32) {
        self.cur_freq = self.freq;
        self.cur_gain_db = self.gain_db;
        self.cur_q = self.q;
        self.coeffs = Coeffs::design(self.kind, sr, self.cur_freq, self.cur_gain_db, self.cur_q);
        for st in &mut self.stages {
            st.reset();
        }
    }

    #[inline]
    fn active_stages(&self) -> usize {
        match self.kind {
            BandType::Off => 0,
            BandType::LowPass | BandType::HighPass | BandType::BandPass | BandType::Notch => {
                (self.order + 1).min(MAX_STAGES)
            }
            BandType::LowShelf | BandType::Peaking | BandType::HighShelf => {
                if self.cur_gain_db.abs() < 0.005 && self.gain_db.abs() < 0.005 {
                    0
                } else {
                    1
                }
            }
        }
    }

    fn update_smoothing(&mut self, sr: f32, chunk_frames: usize) {
        if self.kind == BandType::Off {
            self.coeffs = Coeffs::identity();
            return;
        }
        // ~18 ms exponential smoothing per control step
        let alpha = 1.0 - (-(chunk_frames as f32) / (sr.max(1.0) * 0.018)).exp();
        let df = (self.freq - self.cur_freq).abs();
        let dg = (self.gain_db - self.cur_gain_db).abs();
        let dq = (self.q - self.cur_q).abs();
        if df > 0.01 || dg > 0.001 || dq > 0.0005 {
            self.cur_freq += (self.freq - self.cur_freq) * alpha;
            self.cur_gain_db += (self.gain_db - self.cur_gain_db) * alpha;
            self.cur_q += (self.q - self.cur_q) * alpha;
            self.coeffs = Coeffs::design(self.kind, sr, self.cur_freq, self.cur_gain_db, self.cur_q);
        }
    }
}

pub struct DepecheEqualizer {
    sr: f32,
    bands: [BandState; NUM_BANDS],
    main_level_db: f32,
    cur_main_gain: f32,
}

static DEPECHE_EQ_PARAMS: [ParamSpec; NUM_BANDS * PARAMS_PER_BAND + 1] = [
    // Band 1
    ParamSpec { id: 0, name: "Band 1 Freq", unit: "Hz", min: 20.0, max: 20000.0, default_value: 45.0 },
    ParamSpec { id: 1, name: "Band 1 Gain", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
    ParamSpec { id: 2, name: "Band 1 Q", unit: "", min: 0.2, max: 12.0, default_value: 0.71 },
    ParamSpec { id: 3, name: "Band 1 Type", unit: "", min: 0.0, max: 7.0, default_value: 5.0 },
    ParamSpec { id: 4, name: "Band 1 Order", unit: "", min: 0.0, max: 3.0, default_value: 0.0 },
    // Band 2
    ParamSpec { id: 5, name: "Band 2 Freq", unit: "Hz", min: 20.0, max: 20000.0, default_value: 125.0 },
    ParamSpec { id: 6, name: "Band 2 Gain", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
    ParamSpec { id: 7, name: "Band 2 Q", unit: "", min: 0.2, max: 12.0, default_value: 1.2 },
    ParamSpec { id: 8, name: "Band 2 Type", unit: "", min: 0.0, max: 7.0, default_value: 6.0 },
    ParamSpec { id: 9, name: "Band 2 Order", unit: "", min: 0.0, max: 3.0, default_value: 0.0 },
    // Band 3
    ParamSpec { id: 10, name: "Band 3 Freq", unit: "Hz", min: 20.0, max: 20000.0, default_value: 320.0 },
    ParamSpec { id: 11, name: "Band 3 Gain", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
    ParamSpec { id: 12, name: "Band 3 Q", unit: "", min: 0.2, max: 12.0, default_value: 1.2 },
    ParamSpec { id: 13, name: "Band 3 Type", unit: "", min: 0.0, max: 7.0, default_value: 6.0 },
    ParamSpec { id: 14, name: "Band 3 Order", unit: "", min: 0.0, max: 3.0, default_value: 0.0 },
    // Band 4
    ParamSpec { id: 15, name: "Band 4 Freq", unit: "Hz", min: 20.0, max: 20000.0, default_value: 800.0 },
    ParamSpec { id: 16, name: "Band 4 Gain", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
    ParamSpec { id: 17, name: "Band 4 Q", unit: "", min: 0.2, max: 12.0, default_value: 1.2 },
    ParamSpec { id: 18, name: "Band 4 Type", unit: "", min: 0.0, max: 7.0, default_value: 6.0 },
    ParamSpec { id: 19, name: "Band 4 Order", unit: "", min: 0.0, max: 3.0, default_value: 0.0 },
    // Band 5
    ParamSpec { id: 20, name: "Band 5 Freq", unit: "Hz", min: 20.0, max: 20000.0, default_value: 2000.0 },
    ParamSpec { id: 21, name: "Band 5 Gain", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
    ParamSpec { id: 22, name: "Band 5 Q", unit: "", min: 0.2, max: 12.0, default_value: 1.2 },
    ParamSpec { id: 23, name: "Band 5 Type", unit: "", min: 0.0, max: 7.0, default_value: 6.0 },
    ParamSpec { id: 24, name: "Band 5 Order", unit: "", min: 0.0, max: 3.0, default_value: 0.0 },
    // Band 6
    ParamSpec { id: 25, name: "Band 6 Freq", unit: "Hz", min: 20.0, max: 20000.0, default_value: 5500.0 },
    ParamSpec { id: 26, name: "Band 6 Gain", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
    ParamSpec { id: 27, name: "Band 6 Q", unit: "", min: 0.2, max: 12.0, default_value: 1.2 },
    ParamSpec { id: 28, name: "Band 6 Type", unit: "", min: 0.0, max: 7.0, default_value: 6.0 },
    ParamSpec { id: 29, name: "Band 6 Order", unit: "", min: 0.0, max: 3.0, default_value: 0.0 },
    // Band 7
    ParamSpec { id: 30, name: "Band 7 Freq", unit: "Hz", min: 20.0, max: 20000.0, default_value: 12000.0 },
    ParamSpec { id: 31, name: "Band 7 Gain", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
    ParamSpec { id: 32, name: "Band 7 Q", unit: "", min: 0.2, max: 12.0, default_value: 0.71 },
    ParamSpec { id: 33, name: "Band 7 Type", unit: "", min: 0.0, max: 7.0, default_value: 7.0 },
    ParamSpec { id: 34, name: "Band 7 Order", unit: "", min: 0.0, max: 3.0, default_value: 0.0 },
    // Global Main Level
    ParamSpec { id: PARAM_MAIN_LEVEL, name: "Main Level", unit: "dB", min: -18.0, max: 18.0, default_value: 0.0 },
];

impl DspfPlugin for DepecheEqualizer {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: DEPECHE_EQ_ID.into(),
            name: "Depeche Equalizer".into(),
            vendor: "Depeche Studio".into(),
            version: "1.0.0".into(),
            category: DspfCategory::Effect,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        Self {
            sr,
            bands: std::array::from_fn(|i| BandState::new(i, sr)),
            main_level_db: 0.0,
            cur_main_gain: 1.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sr = sample_rate.max(8000.0);
        for band in &mut self.bands {
            band.reset(self.sr);
        }
        self.cur_main_gain = 10.0_f32.powf(self.main_level_db / 20.0);
    }

    fn params(&self) -> &[ParamSpec] {
        &DEPECHE_EQ_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        if id == PARAM_MAIN_LEVEL {
            return self.main_level_db;
        }
        let idx = id as usize;
        let band_idx = idx / PARAMS_PER_BAND;
        let field = idx % PARAMS_PER_BAND;
        if band_idx >= NUM_BANDS {
            return 0.0;
        }
        let b = &self.bands[band_idx];
        match field {
            0 => b.freq,
            1 => b.gain_db,
            2 => b.q,
            3 => b.kind as u8 as f32,
            4 => b.order as f32,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if id == PARAM_MAIN_LEVEL {
            self.main_level_db = value.clamp(-18.0, 18.0);
            return;
        }
        let idx = id as usize;
        let band_idx = idx / PARAMS_PER_BAND;
        let field = idx % PARAMS_PER_BAND;
        if band_idx >= NUM_BANDS {
            return;
        }
        let b = &mut self.bands[band_idx];
        match field {
            0 => b.freq = value.clamp(20.0, 20000.0),
            1 => b.gain_db = value.clamp(-18.0, 18.0),
            2 => b.q = value.clamp(0.2, 12.0),
            3 => {
                let next_kind = BandType::from_f32(value);
                if next_kind != b.kind {
                    b.kind = next_kind;
                    b.cur_freq = b.freq;
                    b.cur_gain_db = b.gain_db;
                    b.cur_q = b.q;
                    b.coeffs = Coeffs::design(b.kind, self.sr, b.cur_freq, b.cur_gain_db, b.cur_q);
                    for st in &mut b.stages {
                        st.reset();
                    }
                }
            }
            4 => {
                let next_order = (value.round() as i32).clamp(0, (MAX_STAGES - 1) as i32) as usize;
                if next_order != b.order {
                    for st in &mut b.stages[b.order + 1..=next_order.max(b.order)] {
                        st.reset();
                    }
                    b.order = next_order;
                }
            }
            _ => {}
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        _events: &[DspfEvent],
        host: &DspfHostInfo,
    ) {
        if (host.sample_rate - self.sr).abs() > 1.0 && host.sample_rate > 8000.0 {
            self.reset(host.sample_rate);
        }

        let frames = left.len().min(right.len());
        let target_gain = 10.0_f32.powf(self.main_level_db / 20.0);
        let gain_alpha = 1.0 - (-1.0 / (self.sr * 0.012)).exp();

        // Process in 32-sample sub-blocks so live parameter drags stay silky smooth.
        const SUB: usize = 32;
        let mut start = 0;
        while start < frames {
            let end = (start + SUB).min(frames);
            let chunk = end - start;

            for band in &mut self.bands {
                band.update_smoothing(self.sr, chunk);
            }

            for i in start..end {
                let mut l = left[i];
                let mut r = right[i];

                for band in &mut self.bands {
                    let n_stages = band.active_stages();
                    if n_stages == 0 {
                        continue;
                    }
                    let c = band.coeffs;
                    for st in 0..n_stages {
                        (l, r) = band.stages[st].process_stereo(&c, l, r);
                    }
                }

                self.cur_main_gain += (target_gain - self.cur_main_gain) * gain_alpha;
                left[i] = l * self.cur_main_gain;
                right[i] = r * self.cur_main_gain;
            }

            start = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highpass_attenuates_sub_bass_and_preserves_treble() {
        let sr = 44100.0;
        let mut eq = DepecheEqualizer::create(sr);
        // Set Band 1 to 24 dB/oct High Pass at 500 Hz
        eq.set_param(0, 500.0);
        eq.set_param(3, BandType::HighPass as u8 as f32);
        eq.set_param(4, 1.0); // 24 dB/oct

        let host = DspfHostInfo { sample_rate: sr, bpm: 120.0, is_playing: true };
        let run_tone = |eq: &mut DepecheEqualizer, freq: f32| {
            eq.reset(sr);
            let mut l: Vec<f32> = (0..4096)
                .map(|i| (i as f32 * freq * TAU / sr).sin())
                .collect();
            let mut r = l.clone();
            eq.process(&mut l, &mut r, &[], &host);
            l[2048..].iter().fold(0.0_f32, |m, &s| m.max(s.abs()))
        };

        let low_peak = run_tone(&mut eq, 60.0);
        let high_peak = run_tone(&mut eq, 4000.0);
        assert!(low_peak < 0.05, "expected 60 Hz attenuated, got {low_peak}");
        assert!(high_peak > 0.9, "expected 4 kHz preserved, got {high_peak}");
    }

    #[test]
    fn peaking_boost_amplifies_target_frequency() {
        let sr = 44100.0;
        let mut eq = DepecheEqualizer::create(sr);
        // Band 4 at 1000 Hz, +12 dB
        eq.set_param(15, 1000.0);
        eq.set_param(16, 12.0);
        eq.set_param(17, 1.5);
        eq.reset(sr);

        let host = DspfHostInfo { sample_rate: sr, bpm: 120.0, is_playing: true };
        let mut l: Vec<f32> = (0..4096)
            .map(|i| (i as f32 * 1000.0 * TAU / sr).sin() * 0.25)
            .collect();
        let mut r = l.clone();
        eq.process(&mut l, &mut r, &[], &host);
        let peak = l[2048..].iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        // +12 dB is ~3.98x, so 0.25 * 3.98 ~= 0.995
        assert!(peak > 0.85 && peak < 1.15, "expected ~1.0 peak after +12 dB boost, got {peak}");
    }
}
