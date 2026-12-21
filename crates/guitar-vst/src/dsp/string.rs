//! A plucked string as a digital waveguide.
//!
//! A wave travels round a delay line one period long. Each trip it loses energy (more at high
//! frequencies) and passes through a few allpass filters that let high harmonics run ahead, as
//! they do on a stiff steel string. A string has two such loops, for motion towards and along
//! the body: they decay at different speeds and are a hair out of tune with each other, which is
//! what gives a real string its bloom and its slow beating.

use std::f32::consts::TAU;

use super::util::{OnePole, Rng, pole};

const STAGES: usize = 6;

/// Loss and stiffness of a string at one pitch.
#[derive(Clone, Copy)]
pub struct Material {
    /// 60 dB decay time of the low harmonics, seconds.
    pub ring: f32,
    /// Extra loss per kHz: seconds of 60 dB decay it would cause alone at 1 kHz.
    pub sheen: f32,
    /// Extra loss at every frequency (a damping finger), as a 60 dB decay time. Infinite for none.
    pub hold: f32,
    /// Inharmonicity coefficient at this fret.
    pub stiffness: f32,
}

impl Material {
    /// Gain per trip round the loop at frequency `f`.
    fn gain(&self, f: f32, hz: f32) -> f32 {
        let rate = 1.0 / self.ring + f / 1000.0 / self.sheen + 1.0 / self.hold;
        10f32.powf(-3.0 * rate / hz)
    }
}

/// Phase delay in samples of `(a + z^-1) / (1 + a z^-1)` at `w` radians per sample.
fn allpass_delay(a: f32, w: f32) -> f32 {
    let (s, c) = w.sin_cos();
    ((s).atan2(a + c) - (a * s).atan2(1.0 + a * c)) / w
}

/// Phase delay in samples of the one-pole lowpass `(1 - p) / (1 - p z^-1)`.
fn lowpass_delay(p: f32, w: f32) -> f32 {
    let (s, c) = w.sin_cos();
    (p * s).atan2(1.0 - p * c) / w
}

#[derive(Clone)]
pub struct Waveguide {
    buf: Vec<f32>,
    w: usize,
    delay: f32,
    step: f32,
    tap: usize,
    lagrange: [f32; 6],
    gain: f32,
    pole: f32,
    lp: f32,
    ap: f32,
    ap_z: [f32; STAGES + 1],
    /// Delay of the filters in the loop at the fundamental, which the line has to make up for.
    filter_delay: f32,
    hz: f32,
    sr: f32,
}

impl Waveguide {
    pub fn new(sr: f32) -> Self {
        let size = ((sr / 7.0) as usize).next_power_of_two();
        let mut g = Self {
            buf: vec![0.0; size],
            w: 0,
            delay: 100.0,
            step: 0.0,
            tap: 0,
            lagrange: [0.0; 6],
            gain: 0.0,
            pole: 0.0,
            lp: 0.0,
            ap: 0.0,
            ap_z: [0.0; STAGES + 1],
            filter_delay: 0.0,
            hz: 100.0,
            sr,
        };
        g.place_tap();
        g
    }

    /// Sets up loss and stiffness for a string sounding at `hz`. The line itself is retuned by
    /// [`tune`](Self::tune).
    pub fn shape(&mut self, hz: f32, m: &Material) {
        let sr = self.sr;
        self.hz = hz;
        let w1 = TAU * hz / sr;
        // One-pole lowpass through the wanted loss at the fundamental and at a high frequency.
        let hf = (hz * 4.0).clamp(3000.0, sr * 0.4);
        let wh = TAU * hf / sr;
        let g1 = m.gain(hz, hz);
        let gh = m.gain(hf, hz);
        let r = (gh / g1).powi(2).min(0.999_999);
        let k = (w1.cos() - r * wh.cos()) / (1.0 - r);
        let p = if k > 1.0 { k - (k * k - 1.0).sqrt() } else { 0.0 }.clamp(0.0, 0.985);
        self.pole = p;
        let at_f0 = (1.0 - 2.0 * p * w1.cos() + p * p).sqrt() / (1.0 - p);
        self.gain = (g1 * at_f0).min(0.999_995);
        let lp1 = lowpass_delay(p, w1);

        // Allpass coefficient that puts one high harmonic where stiffness puts it.
        let period = sr / hz;
        let n = (1600.0 / hz).clamp(3.0, 13.0).min(sr * 0.4 / hz).floor();
        self.ap = 0.0;
        if n >= 2.0 && m.stiffness > 0.0 {
            let b = m.stiffness;
            let fnr = n * ((1.0 + b * n * n) / (1.0 + b)).sqrt();
            let wn = w1 * fnr;
            // Delay the loop must lose between the fundamental and harmonic n.
            let want = period - period * n / fnr - (lp1 - lowpass_delay(p, wn));
            if want > 0.0 {
                // Keep the filters from eating the whole period on short strings.
                let room = ((period - lp1 - 5.0) / STAGES as f32).max(1.0);
                let deepest = ((1.0 - room) / (1.0 + room)).max(-0.93);
                let (mut lo, mut hi) = (deepest.min(0.0), 0.0);
                for _ in 0..18 {
                    let a = 0.5 * (lo + hi);
                    let got = STAGES as f32 * (allpass_delay(a, w1) - allpass_delay(a, wn));
                    if got > want { lo = a } else { hi = a }
                }
                self.ap = 0.5 * (lo + hi);
            }
        }
        self.filter_delay = lp1 + STAGES as f32 * allpass_delay(self.ap, w1);
    }

    /// Moves to the pitch `hz * bend` over the next `samples` samples (0: at once).
    pub fn tune(&mut self, bend: f32, samples: usize) {
        let target = (self.sr / (self.hz * bend) - self.filter_delay).clamp(3.0, self.buf.len() as f32 - 8.0);
        if samples == 0 {
            self.delay = target;
            self.step = 0.0;
            self.place_tap();
        } else {
            self.step = (target - self.delay) / samples as f32;
            if self.step.abs() < 1e-7 {
                self.step = 0.0;
            }
        }
    }

    /// Fifth-order Lagrange interpolation around the fractional read position.
    fn place_tap(&mut self) {
        let base = (self.delay - 2.0).max(1.0) as usize;
        let mu = self.delay - base as f32;
        self.tap = base;
        const D: [f32; 6] = [-120.0, 24.0, -12.0, 12.0, -24.0, 120.0];
        for (k, out) in self.lagrange.iter_mut().enumerate() {
            let mut h = 1.0;
            for j in 0..6 {
                if j != k {
                    h *= mu - j as f32;
                }
            }
            *out = h / D[k];
        }
    }

    /// One sample: `keep` scales what is already ringing, `x` is added to it.
    #[inline]
    pub fn tick(&mut self, x: f32, keep: f32) -> f32 {
        if self.step != 0.0 {
            self.delay += self.step;
            self.place_tap();
        }
        let mask = self.buf.len() - 1;
        // `w` is where the next sample goes, so a delay of `d` reads `w - d`.
        let mut y = 0.0;
        for (k, h) in self.lagrange.iter().enumerate() {
            y += h * self.buf[self.w.wrapping_sub(self.tap + k) & mask];
        }
        self.lp = (1.0 - self.pole) * y + self.pole * self.lp;
        let mut v = self.lp * self.gain;
        if self.ap != 0.0 {
            for i in 0..STAGES {
                let out = self.ap * (v - self.ap_z[i + 1]) + self.ap_z[i];
                self.ap_z[i] = v;
                v = out;
            }
            self.ap_z[STAGES] = v;
        }
        let out = v * keep + x;
        self.buf[self.w] = out;
        self.w = (self.w + 1) & mask;
        out
    }

    /// The wave as it was `d` samples ago (0 is the sample `tick` just returned).
    #[inline]
    pub fn past(&self, d: f32) -> f32 {
        let i = d as usize;
        let f = d - i as f32;
        let mask = self.buf.len() - 1;
        let at = self.w.wrapping_sub(1 + i);
        let a = self.buf[at & mask];
        let b = self.buf[at.wrapping_sub(1) & mask];
        a + (b - a) * f
    }

    /// Longest delay [`past`](Self::past) can read that is still this period.
    pub fn reach(&self) -> f32 {
        self.sr / self.hz * 0.98
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
        self.ap_z = [0.0; STAGES + 1];
        self.lp = 0.0;
        self.step = 0.0;
    }
}

/// The pick or finger letting go of a string. A string pulled aside at one point pushes on the
/// bridge as a rectangular wave whose width is the distance from the bridge to that point, so
/// one period of that wave is fed into the loop.
#[derive(Clone, Default)]
pub struct Pluck {
    t: u32,
    period: u32,
    tail: u32,
    width: f32,
    offset: f32,
    amp: f32,
    round: [OnePole; 2],
    noise: f32,
    noise_decay: f32,
    noise_band: [OnePole; 2],
}

impl Pluck {
    /// `period` and `width` are in samples, `round_hz` is how sharp the release is, `noise` the
    /// loudness of the pick scraping over the string.
    pub fn start(&mut self, sr: f32, period: f32, width: f32, amp: f32, round_hz: f32, noise: f32) {
        self.t = 0;
        self.period = period.round().max(4.0) as u32;
        self.width = width.clamp(1.0, self.period as f32 * 0.5);
        self.offset = self.width / self.period as f32;
        self.amp = amp;
        self.tail = (sr / round_hz * 2.0) as u32 + 16;
        let a = pole(round_hz, sr);
        self.round = [OnePole { a, z: 0.0 }; 2];
        self.noise = noise * amp;
        self.noise_decay = (-1.0 / (0.0035 * sr)).exp();
        self.noise_band = [OnePole::new(1400.0, sr), OnePole::new((round_hz * 0.8).clamp(1800.0, 7000.0), sr)];
    }

    pub fn active(&self) -> bool {
        self.t < self.period + self.tail || self.noise > 1e-5
    }

    /// The push on the string and the scrape heard on its own.
    #[inline]
    pub fn next(&mut self, rng: &mut Rng) -> (f32, f32) {
        let mut x = 0.0;
        if self.t < self.period {
            let edge = (self.width - self.t as f32).clamp(0.0, 1.0);
            x = (edge - self.offset) * self.amp;
        }
        self.t += 1;
        x = self.round[0].low(x);
        x = self.round[1].low(x);
        let mut n = 0.0;
        if self.noise > 1e-5 {
            n = self.noise_band[0].high(rng.bipolar());
            n = self.noise_band[1].low(n) * self.noise;
            self.noise *= self.noise_decay;
        }
        (x + n * 0.35, n)
    }
}
