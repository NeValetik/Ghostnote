//! Follows the pitch of a single voice.
//!
//! YIN on a decimated copy of the signal finds the period, a second look at the full rate makes it
//! exact. Everything is allocated up front.

/// Choices for a "Voice" parameter, as a parameter unit.
pub const VOICES: &str = "Low|Medium|High";

/// The pitches a voice type is searched for, in Hz. A lower limit needs more look-ahead.
pub fn voice_range(value: f32) -> (f32, f32) {
    match value.round() as i32 {
        i32::MIN..=0 => (60.0, 500.0),
        1 => (80.0, 800.0),
        _ => (150.0, 1300.0),
    }
}

/// Full-rate samples between two looks at the pitch.
const HOP: usize = 256;
const RING: usize = 1 << 13;
const HISTORY: usize = 64;
/// Dips in the difference function below this are a clear pitch.
const CLEAR: f32 = 0.12;
/// Without a clear dip, the best one still counts up to here...
const VOICED: f32 = 0.28;
/// ...or here when it carries on from the pitch before.
const HELD: f32 = 0.45;
/// Quieter than this (-62 dBFS) is silence.
const SILENCE: f32 = 8.0e-4;

/// One look: the period in samples around `at`, or 0 when nothing is sung.
#[derive(Clone, Copy, Default, Debug)]
pub struct Reading {
    pub at: i64,
    pub period: f32,
}

pub struct PitchTracker {
    sr: f32,
    decimate: usize,
    lag_min: usize,
    lag_max: usize,
    window: usize,
    /// Two one-pole pairs in front of the decimator.
    lp: [f32; 4],
    lp_k: f32,
    full: Vec<f32>,
    low: Vec<f32>,
    /// Samples seen at the full rate.
    n: i64,
    low_n: i64,
    phase: usize,
    since: usize,
    diff: Vec<f32>,
    history: [Reading; HISTORY],
    history_len: usize,
    /// A sudden jump, waiting for the next look to agree with it.
    pending: f32,
}

impl PitchTracker {
    pub fn new(sr: f32, range: (f32, f32)) -> Self {
        let decimate = ((sr / 12_000.0).round() as usize).max(1);
        let low_sr = sr / decimate as f32;
        let lag_max = (low_sr / range.0).ceil() as usize + 1;
        let lag_min = ((low_sr / range.1).floor() as usize).max(3);
        Self {
            sr,
            decimate,
            lag_min,
            lag_max,
            window: lag_max + lag_max / 5,
            lp: [0.0; 4],
            lp_k: 1.0 - (-std::f32::consts::TAU * 2_800.0 / sr).exp(),
            full: vec![0.0; RING],
            low: vec![0.0; RING],
            n: 0,
            low_n: 0,
            phase: 0,
            since: 0,
            diff: vec![0.0; lag_max + 3],
            history: [Reading::default(); HISTORY],
            history_len: 0,
            pending: 0.0,
        }
    }

    pub fn push(&mut self, x: f32) {
        self.full[self.n as usize & (RING - 1)] = x;
        self.n += 1;
        let mut y = x;
        for z in &mut self.lp {
            *z += self.lp_k * (y - *z);
            y = *z;
        }
        self.phase += 1;
        if self.phase == self.decimate {
            self.phase = 0;
            self.low[self.low_n as usize & (RING - 1)] = y;
            self.low_n += 1;
        }
        self.since += 1;
        if self.since == HOP {
            self.since = 0;
            self.look();
        }
    }

    /// The period at sample `at`, or 0 when nothing is sung there.
    pub fn period_at(&self, at: f64) -> f32 {
        let list = &self.history[..self.history_len];
        let Some(i) = list.iter().rposition(|r| r.at as f64 <= at) else {
            return list.first().map_or(0.0, |r| r.period);
        };
        let a = list[i];
        let Some(b) = list.get(i + 1) else { return a.period };
        if a.period > 0.0 && b.period > 0.0 && (a.period / b.period - 1.0).abs() < 0.12 {
            let u = ((at - a.at as f64) / (b.at - a.at) as f64) as f32;
            return a.period + (b.period - a.period) * u;
        }
        if at - (a.at as f64) < (b.at as f64) - at { a.period } else { b.period }
    }

    /// The newest reading.
    pub fn latest(&self) -> Reading {
        if self.history_len == 0 { Reading::default() } else { self.history[self.history_len - 1] }
    }

    fn look(&mut self) {
        let span = (self.window + self.lag_max + 2) as i64;
        // The middle of what is compared, seen from the newest sample.
        let at = self.n - span / 2 * self.decimate as i64;
        let period = if self.low_n < span { 0.0 } else { self.find(self.low_n - span) };
        let last = self.latest().period;
        // One odd reading (an octave slip, a click) is not followed until the next one agrees.
        let jumped = period > 0.0 && last > 0.0 && (period / last).log2().abs() > 0.3;
        let agrees = self.pending > 0.0 && period > 0.0 && (period / self.pending).log2().abs() < 0.1;
        let settled = if jumped && !agrees {
            self.pending = period;
            last
        } else {
            self.pending = 0.0;
            period
        };
        if self.history_len == HISTORY {
            self.history.copy_within(1.., 0);
            self.history_len -= 1;
        }
        self.history[self.history_len] = Reading { at, period: settled };
        self.history_len += 1;
    }

    /// The period of the stretch of the decimated signal that starts at `from`.
    fn find(&mut self, from: i64) -> f32 {
        let mask = RING - 1;
        let at = |i: usize| self.low[(from as usize + i) & mask];
        let energy: f32 = (0..self.window).map(|i| at(i) * at(i)).sum::<f32>() / self.window as f32;
        if energy.sqrt() < SILENCE {
            return 0.0;
        }

        // Cumulative mean normalised difference.
        let mut sum = 0.0;
        self.diff[0] = 1.0;
        for lag in 1..=self.lag_max + 1 {
            let mut d = 0.0;
            for i in 0..self.window {
                let e = self.low[(from as usize + i) & mask] - self.low[(from as usize + i + lag) & mask];
                d += e * e;
            }
            sum += d;
            self.diff[lag] = if sum > 0.0 { d * lag as f32 / sum } else { 1.0 };
        }

        let dip = |lag: usize| self.diff[lag] <= self.diff[lag - 1] && self.diff[lag] < self.diff[lag + 1];
        let range = self.lag_min.max(2)..=self.lag_max;
        let clear = range.clone().find(|&l| self.diff[l] < CLEAR && dip(l));
        let best = clear.or_else(|| {
            let l = range.filter(|&l| dip(l)).min_by(|a, b| self.diff[*a].total_cmp(&self.diff[*b]))?;
            let last = self.latest().period / self.decimate as f32;
            let near = last > 0.0 && (l as f32 / last - 1.0).abs() < 0.15;
            (self.diff[l] < if near { HELD } else { VOICED }).then_some(l)
        });
        let Some(lag) = best else { return 0.0 };
        let coarse = (lag as f32 + parabola(self.diff[lag - 1], self.diff[lag], self.diff[lag + 1])) * self.decimate as f32;
        self.refine(coarse)
    }

    /// The same comparison at the full rate, only around `coarse`.
    fn refine(&self, coarse: f32) -> f32 {
        let mask = RING - 1;
        let reach = self.decimate as i64;
        let mid = coarse.round() as i64;
        // As much on both sides of the middle as there is signal for.
        let half = (self.window + self.lag_max) as i64 * self.decimate as i64 / 2;
        let window = ((coarse * 1.5) as i64).max(256).min(2 * half - mid - 2 * reach - 2);
        let start = self.n - half - (window + mid) / 2;
        let cost = |lag: i64| -> f32 {
            (0..window)
                .map(|i| {
                    let e = self.full[(start + i) as usize & mask] - self.full[(start + i + lag) as usize & mask];
                    e * e
                })
                .sum()
        };
        let (lo, hi) = ((mid - reach).max(2), mid + reach);
        if start < 1 || window < 16 {
            return coarse;
        }
        let mut best = (lo, f32::MAX);
        for lag in lo..=hi {
            let c = cost(lag);
            if c < best.1 {
                best = (lag, c);
            }
        }
        let exact = best.0 as f32 + parabola(cost(best.0 - 1), best.1, cost(best.0 + 1));
        exact.clamp(self.sr / 2_000.0, coarse * 1.2)
    }
}

/// Where the bottom of a parabola through three neighbours lies, from the middle one.
fn parabola(a: f32, b: f32, c: f32) -> f32 {
    let d = a - 2.0 * b + c;
    if d.abs() < 1.0e-12 { 0.0 } else { (0.5 * (a - c) / d).clamp(-0.5, 0.5) }
}
