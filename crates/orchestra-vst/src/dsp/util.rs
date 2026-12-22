//! Small DSP building blocks shared by the string, body, amp and effect code.

use std::f32::consts::{PI, TAU};

/// xorshift32: deterministic, so the same song renders the same way every time.
#[derive(Clone)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }

    /// Uniform in `-1.0..=1.0`.
    pub fn bipolar(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Uniform in `0.0..=1.0`.
    pub fn unit(&mut self) -> f32 {
        self.bipolar() * 0.5 + 0.5
    }
}

/// While this lives, numbers too small to hear count as zero on this thread. A string dying away
/// would otherwise end in denormal numbers, which are many times slower to calculate with.
pub struct FlushTiny(#[allow(dead_code)] u64);

impl FlushTiny {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let mut old = 0u32;
            // SAFETY: only sets the flush-to-zero (15) and denormals-are-zero (6) bits of MXCSR,
            // which `drop` puts back.
            unsafe {
                std::arch::asm!("stmxcsr [{}]", in(reg) &mut old, options(nostack));
                let new = old | 1 << 15 | 1 << 6;
                std::arch::asm!("ldmxcsr [{}]", in(reg) &new, options(nostack, readonly));
            }
            Self(old as u64)
        }
        #[cfg(target_arch = "aarch64")]
        {
            let old: u64;
            // SAFETY: only sets the flush-to-zero bit (24) of FPCR, which `drop` puts back.
            unsafe {
                std::arch::asm!("mrs {}, fpcr", out(reg) old, options(nomem, nostack));
                std::arch::asm!("msr fpcr, {}", in(reg) old | 1 << 24, options(nomem, nostack));
            }
            Self(old)
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        Self(0)
    }
}

impl Drop for FlushTiny {
    fn drop(&mut self) {
        // SAFETY: restores the value read in `new` on the same thread.
        #[cfg(target_arch = "x86_64")]
        unsafe {
            let old = self.0 as u32;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &old, options(nostack, readonly));
        }
        #[cfg(target_arch = "aarch64")]
        unsafe {
            std::arch::asm!("msr fpcr, {}", in(reg) self.0, options(nomem, nostack));
        }
    }
}

pub fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Interpolates between positive numbers on a logarithmic scale.
pub fn lerp_log(a: f32, b: f32, t: f32) -> f32 {
    a * (b / a).powf(t)
}

pub fn midi_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// Rational tanh, exact enough for saturation and flat beyond +-3.
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Coefficient of a one-pole lowpass with its corner at `hz`.
pub fn pole(hz: f32, sr: f32) -> f32 {
    1.0 - (-TAU * (hz / sr).min(0.49)).exp()
}

#[derive(Clone, Copy, Default)]
pub struct OnePole {
    pub a: f32,
    pub z: f32,
}

impl OnePole {
    pub fn new(hz: f32, sr: f32) -> Self {
        Self { a: pole(hz, sr), z: 0.0 }
    }

    #[inline]
    pub fn low(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }

    #[inline]
    pub fn high(&mut self, x: f32) -> f32 {
        x - self.low(x)
    }
}

/// Second-order filter (RBJ cookbook), transposed direct form II.
#[derive(Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }
}

impl Biquad {
    fn set(&mut self, b: [f32; 3], a: [f32; 3]) {
        let k = 1.0 / a[0];
        self.b0 = b[0] * k;
        self.b1 = b[1] * k;
        self.b2 = b[2] * k;
        self.a1 = a[1] * k;
        self.a2 = a[2] * k;
    }

    fn angle(hz: f32, q: f32, sr: f32) -> (f32, f32) {
        let w = TAU * hz.clamp(5.0, sr * 0.47) / sr;
        (w.cos(), w.sin() / (2.0 * q))
    }

    pub fn lowpass(&mut self, hz: f32, q: f32, sr: f32) {
        let (c, al) = Self::angle(hz, q, sr);
        self.set([(1.0 - c) * 0.5, 1.0 - c, (1.0 - c) * 0.5], [1.0 + al, -2.0 * c, 1.0 - al]);
    }

    pub fn highpass(&mut self, hz: f32, q: f32, sr: f32) {
        let (c, al) = Self::angle(hz, q, sr);
        self.set([(1.0 + c) * 0.5, -1.0 - c, (1.0 + c) * 0.5], [1.0 + al, -2.0 * c, 1.0 - al]);
    }

    pub fn peak(&mut self, hz: f32, q: f32, gain_db: f32, sr: f32) {
        let (c, al) = Self::angle(hz, q, sr);
        let a = db(gain_db * 0.5);
        self.set([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a]);
    }

    pub fn low_shelf(&mut self, hz: f32, gain_db: f32, sr: f32) {
        self.shelf(hz, gain_db, sr, 1.0);
    }

    pub fn high_shelf(&mut self, hz: f32, gain_db: f32, sr: f32) {
        self.shelf(hz, gain_db, sr, -1.0);
    }

    fn shelf(&mut self, hz: f32, gain_db: f32, sr: f32, s: f32) {
        let (c, al) = Self::angle(hz, std::f32::consts::FRAC_1_SQRT_2, sr);
        let a = db(gain_db * 0.5);
        let r = 2.0 * a.sqrt() * al;
        self.set(
            [
                a * ((a + 1.0) - s * (a - 1.0) * c + r),
                s * 2.0 * a * ((a - 1.0) - s * (a + 1.0) * c),
                a * ((a + 1.0) - s * (a - 1.0) * c - r),
            ],
            [
                (a + 1.0) + s * (a - 1.0) * c + r,
                -s * 2.0 * ((a - 1.0) + s * (a + 1.0) * c),
                (a + 1.0) + s * (a - 1.0) * c - r,
            ],
        );
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    pub fn clear(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Coefficients of an elliptic half-band filter made of two allpass chains (Valenzuela and
/// Constantinides). `transition` is the width of the transition band relative to the higher rate.
fn halfband_coefs(count: usize, transition: f64) -> Vec<f32> {
    use std::f64::consts::PI;
    let mut k = ((1.0 - transition * 2.0) * PI / 4.0).tan();
    k *= k;
    let root = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - root) / (1.0 + root);
    let e4 = e.powi(4);
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (count * 2 + 1) as f64;
    (1..=count)
        .map(|c| {
            let c = c as f64;
            let (mut num, mut den) = (0.0, 0.5);
            let mut sign = 1.0;
            for i in 0..12 {
                let i = i as f64;
                num += sign * q.powf(i * (i + 1.0)) * ((2.0 * i + 1.0) * c * PI / order).sin();
                sign = -sign;
            }
            sign = -1.0;
            for i in 1..12 {
                let i = i as f64;
                den += sign * q.powf(i * i) * (2.0 * i * c * PI / order).cos();
                sign = -sign;
            }
            let ww = (num * q.powf(0.25) / den).powi(2);
            let x = ((1.0 - ww * k) * (1.0 - ww / k)).sqrt() / (1.0 + ww);
            ((1.0 - x) / (1.0 + x)) as f32
        })
        .collect()
}

/// One half-band filter used to double or halve the sample rate. `N` allpasses per branch.
#[derive(Clone)]
struct HalfBand<const N: usize> {
    coef: [[f32; N]; 2],
    x: [[f32; N]; 2],
    y: [[f32; N]; 2],
}

impl<const N: usize> HalfBand<N> {
    fn new(transition: f64) -> Self {
        let all = halfband_coefs(N * 2, transition);
        let mut coef = [[0.0; N]; 2];
        for (i, c) in all.into_iter().enumerate() {
            coef[i & 1][i >> 1] = c;
        }
        Self { coef, x: [[0.0; N]; 2], y: [[0.0; N]; 2] }
    }

    #[inline]
    fn branch(&mut self, b: usize, mut v: f32) -> f32 {
        for i in 0..N {
            let out = self.coef[b][i] * (v - self.y[b][i]) + self.x[b][i];
            self.x[b][i] = v;
            self.y[b][i] = out;
            v = out;
        }
        v
    }

    #[inline]
    fn up(&mut self, x: f32) -> [f32; 2] {
        [self.branch(0, x), self.branch(1, x)]
    }

    #[inline]
    fn down(&mut self, x: [f32; 2]) -> f32 {
        0.5 * (self.branch(0, x[1]) + self.branch(1, x[0]))
    }
}

/// Runs a nonlinear function at four times the sample rate, so the harmonics it creates above
/// half the sample rate are filtered out instead of folding back as inharmonic noise.
#[derive(Clone)]
pub struct Oversampler {
    up1: HalfBand<4>,
    up2: HalfBand<2>,
    down2: HalfBand<2>,
    down1: HalfBand<4>,
}

impl Oversampler {
    pub const FACTOR: f32 = 4.0;

    pub fn new() -> Self {
        Self {
            up1: HalfBand::new(0.03),
            up2: HalfBand::new(0.12),
            down2: HalfBand::new(0.12),
            down1: HalfBand::new(0.03),
        }
    }

    #[inline]
    pub fn run(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        let mut mid = [0.0; 2];
        for (m, a) in mid.iter_mut().zip(self.up1.up(x)) {
            let [p, q] = self.up2.up(a);
            let pair = [f(p), f(q)];
            *m = self.down2.down(pair);
        }
        self.down1.down(mid)
    }
}

/// A delay line read at fractional positions with linear interpolation.
#[derive(Clone)]
pub struct Line {
    buf: Vec<f32>,
    w: usize,
}

impl Line {
    pub fn new(max: usize) -> Self {
        Self { buf: vec![0.0; (max + 4).next_power_of_two()], w: 0 }
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        self.w = (self.w + 1) & (self.buf.len() - 1);
        self.buf[self.w] = x;
    }

    /// The sample pushed `d` pushes ago (0 is the newest).
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let i = d as usize;
        let f = d - i as f32;
        let mask = self.buf.len() - 1;
        let a = self.buf[self.w.wrapping_sub(i) & mask];
        let b = self.buf[self.w.wrapping_sub(i + 1) & mask];
        a + (b - a) * f
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// Phase in `0..1` to a sine, for slow modulation.
pub fn sine(phase: f32) -> f32 {
    (phase * 2.0 * PI).sin()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(mut f: impl FnMut(f32) -> f32, hz: f32, sr: f32) -> f32 {
        let n = 8192;
        let mut sum = 0.0;
        for i in 0..n * 2 {
            let y = f((TAU * hz * i as f32 / sr).sin());
            if i >= n {
                sum += y * y;
            }
        }
        20.0 * (sum / n as f32 * 2.0).sqrt().max(1e-9).log10()
    }

    #[test]
    fn oversampler_is_flat_in_band() {
        for hz in [100.0, 1000.0, 5000.0, 12000.0, 18000.0] {
            let mut os = Oversampler::new();
            let l = level(|x| os.run(x, |v| v), hz, 48000.0);
            assert!(l.abs() < 0.1, "{hz} Hz: {l} dB");
        }
    }

    #[test]
    fn oversampler_removes_folded_harmonics() {
        // A 15 kHz tone's third harmonic (45 kHz) folds to 3 kHz without oversampling.
        let sr = 48000.0;
        let fold = |mut f: Box<dyn FnMut(f32) -> f32>| {
            let n = 16384;
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for i in 0..n * 2 {
                let t = i as f32 / sr;
                let y = f((TAU * 15000.0 * t).sin());
                if i >= n {
                    let w = 0.5 - 0.5 * (TAU * (i - n) as f32 / n as f32).cos();
                    re += y * w * (TAU * 3000.0 * t).cos();
                    im += y * w * (TAU * 3000.0 * t).sin();
                }
            }
            20.0 * ((re * re + im * im).sqrt() * 4.0 / n as f32).max(1e-9).log10()
        };
        let mut os = Oversampler::new();
        let plain = fold(Box::new(|x| soft(x * 3.0)));
        let clean = fold(Box::new(move |x| os.run(x, |v| soft(v * 3.0))));
        assert!(plain > -20.0, "the test tone does fold: {plain} dB");
        // What is left is the 13th harmonic (195 kHz), which folds even at four times the rate.
        assert!(clean < -55.0, "folded tone is still {clean} dB");
    }

    #[test]
    fn shelves_and_peaks_hit_their_gain() {
        let sr = 48000.0;
        let mut b = Biquad::default();
        b.low_shelf(200.0, 6.0, sr);
        assert!((level(|x| b.run(x), 30.0, sr) - 6.0).abs() < 0.3);
        let mut b = Biquad::default();
        b.high_shelf(2000.0, -9.0, sr);
        assert!((level(|x| b.run(x), 15000.0, sr) + 9.0).abs() < 0.3);
        let mut b = Biquad::default();
        b.peak(1000.0, 1.0, 8.0, sr);
        assert!((level(|x| b.run(x), 1000.0, sr) - 8.0).abs() < 0.3);
    }
}
