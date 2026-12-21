//! Chorus, tempo-synced delay and reverb, all stereo.

use super::util::{Line, OnePole, lerp, sine};

pub struct Chorus {
    sr: f32,
    lines: [Line; 2],
    phase: f32,
    low: [OnePole; 2],
}

impl Chorus {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            lines: [Line::new((sr * 0.03) as usize), Line::new((sr * 0.03) as usize)],
            phase: 0.0,
            low: [OnePole::new(150.0, sr); 2],
        }
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], amount: f32) {
        let step = 0.62 / self.sr;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            // The lines always run, so switching the chorus on never plays old sound.
            let (lo_l, lo_r) = (self.low[0].low(*l), self.low[1].low(*r));
            self.lines[0].push(*l - lo_l);
            self.lines[1].push(*r - lo_r);
            if amount < 0.001 {
                continue;
            }
            self.phase = (self.phase + step).fract();
            let depth = lerp(0.6, 2.4, amount) * 0.001 * self.sr;
            let base = 0.0085 * self.sr;
            let at = |p: f32| base + depth * sine((self.phase + p).fract());
            let wl = self.lines[0].read(at(0.0)) * 0.75 + self.lines[0].read(at(0.4)) * 0.4;
            let wr = self.lines[1].read(at(0.25)) * 0.75 + self.lines[1].read(at(0.7)) * 0.4;
            let dry = 1.0 - 0.3 * amount;
            *l = *l * dry + wl * amount * 0.75;
            *r = *r * dry + wr * amount * 0.75;
        }
    }
}

pub struct Delay {
    sr: f32,
    lines: [Line; 2],
    time: f32,
    high: [OnePole; 2],
    low: [OnePole; 2],
}

impl Delay {
    /// Longest echo, in seconds.
    pub const MAX: f32 = 2.5;

    pub fn new(sr: f32) -> Self {
        let n = (sr * Self::MAX) as usize + 8;
        Self {
            sr,
            lines: [Line::new(n), Line::new(n)],
            time: 0.0,
            high: [OnePole::new(3200.0, sr); 2],
            low: [OnePole::new(130.0, sr); 2],
        }
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], mix: f32, seconds: f32, feedback: f32) {
        let target = seconds.clamp(0.02, Self::MAX) * self.sr;
        if self.time == 0.0 {
            self.time = target;
        }
        // Follow tempo changes like a tape machine changing speed.
        let glide = 1.0 - (-1.0 / (0.12 * self.sr)).exp();
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            self.time += glide * (target - self.time);
            let el = self.lines[0].read(self.time);
            let er = self.lines[1].read(self.time);
            let input = (*l + *r) * 0.5;
            // Echoes bounce between the sides and get darker each time.
            let fl = self.low[0].high(self.high[0].low(er * feedback + input));
            let fr = self.low[1].high(self.high[1].low(el));
            self.lines[0].push(fl);
            self.lines[1].push(fr);
            *l += (el + er * 0.25) * mix;
            *r += (er + el * 0.25) * mix;
        }
    }
}

const LINES: usize = 8;

/// Feedback delay network: eight delay lines feeding each other through a Hadamard matrix.
pub struct Reverb {
    sr: f32,
    pre: Line,
    diffuse: [(Line, f32); 4],
    lines: Vec<Line>,
    damp: [OnePole; LINES],
    low: [OnePole; 2],
    phase: f32,
    size: f32,
}

impl Reverb {
    const LENGTHS: [f32; LINES] = [0.0297, 0.0371, 0.0411, 0.0437, 0.0533, 0.0617, 0.0683, 0.0797];

    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            pre: Line::new((sr * 0.05) as usize),
            diffuse: [0.0047, 0.0036, 0.0127, 0.0093].map(|s| (Line::new((s * sr) as usize + 4), (s * sr).floor())),
            lines: Self::LENGTHS.iter().map(|s| Line::new((s * sr * 1.6) as usize + 64)).collect(),
            damp: [OnePole::new(5000.0, sr); LINES],
            low: [OnePole::new(170.0, sr); 2],
            phase: 0.0,
            size: 0.5,
        }
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], mix: f32, size: f32) {
        self.size += 0.05 * (size - self.size);
        let scale = lerp(0.55, 1.45, self.size);
        let t60 = lerp(0.45, 4.5, self.size * self.size);
        let mut gain = [0.0; LINES];
        for (g, len) in gain.iter_mut().zip(Self::LENGTHS) {
            *g = 10f32.powf(-3.0 * len * scale / t60);
        }
        let pre = lerp(0.006, 0.028, self.size) * self.sr;
        let step = 0.31 / self.sr;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            self.pre.push((*l + *r) * 0.5);
            let mut x = self.pre.read(pre);
            for (line, d) in &mut self.diffuse {
                let z = line.read(*d - 1.0);
                let v = x - 0.62 * z;
                line.push(v);
                x = z + 0.62 * v;
            }
            self.phase = (self.phase + step).fract();
            let wobble = 5.0 * sine(self.phase);
            let mut v = [0.0; LINES];
            for i in 0..LINES {
                let m = if i % 2 == 0 { wobble } else { -wobble };
                let d = Self::LENGTHS[i] * scale * self.sr + m;
                v[i] = self.damp[i].low(self.lines[i].read(d)) * gain[i];
            }
            let wl = v[0] - v[2] + v[4] - v[6] + v[1];
            let wr = v[1] - v[3] + v[5] - v[7] + v[0];
            let mut n = 1;
            while n < LINES {
                for i in (0..LINES).step_by(n * 2) {
                    for j in i..i + n {
                        (v[j], v[j + n]) = (v[j] + v[j + n], v[j] - v[j + n]);
                    }
                }
                n *= 2;
            }
            let norm = 1.0 / (LINES as f32).sqrt();
            for (i, line) in self.lines.iter_mut().enumerate() {
                let sign = if i & 2 == 0 { 1.0 } else { -1.0 };
                line.push(v[i] * norm + x * sign * 0.35);
            }
            *l += self.low[0].high(wl) * mix;
            *r += self.low[1].high(wr) * mix;
        }
    }
}
