//! Compressor, tube amp and speaker cabinet.

use super::util::{Biquad, OnePole, Oversampler, db, lerp, soft};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AmpKind {
    Direct,
    Clean,
    Crunch,
    Lead,
}

impl AmpKind {
    pub fn from_index(i: usize) -> Self {
        [Self::Direct, Self::Clean, Self::Crunch, Self::Lead][i.min(3)]
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AmpSettings {
    pub kind: AmpKind,
    /// All knobs are `0..=1`; tone knobs are flat at 0.5.
    pub gain: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub presence: f32,
    /// 0 none, 1 open 1x12, 2 closed 4x12, 3 bass 8x10.
    pub cab: usize,
}

/// One triode stage: clips softly on one side and harder on the other, which adds the even
/// harmonics tubes are known for. `bias` moves the resting point.
#[inline]
fn tube(x: f32, bias: f32) -> f32 {
    let v = x + bias;
    let y = if v < 0.0 { soft(v * 1.25) * 0.8 } else { soft(v) };
    let rest = soft(bias);
    y - rest
}

pub struct Amp {
    sr: f32,
    set: Option<AmpSettings>,
    os: Oversampler,
    input_hp: Biquad,
    bright: Biquad,
    couple: [OnePole; 3],
    miller: [OnePole; 2],
    tone: [Biquad; 4],
    cab: [Biquad; 8],
    cab_stages: usize,
    drive: [f32; 3],
    out: f32,
    dc: OnePole,
}

impl Amp {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            set: None,
            os: Oversampler::new(),
            input_hp: Biquad::default(),
            bright: Biquad::default(),
            couple: [OnePole::default(); 3],
            miller: [OnePole::default(); 2],
            tone: [Biquad::default(); 4],
            cab: [Biquad::default(); 8],
            cab_stages: 0,
            drive: [1.0; 3],
            out: 1.0,
            dc: OnePole::new(12.0, sr),
        }
    }

    pub fn configure(&mut self, s: &AmpSettings) {
        if self.set == Some(*s) {
            return;
        }
        let sr = self.sr;
        let hi = sr * Oversampler::FACTOR;
        let kind_changed = self.set.is_none_or(|old| old.kind != s.kind);
        if kind_changed {
            // How tight the low end is before each clipping stage: high gain needs much less.
            let (hp, c, m) = match s.kind {
                AmpKind::Direct | AmpKind::Clean => (35.0, [20.0, 20.0, 20.0], [16000.0, 16000.0]),
                AmpKind::Crunch => (75.0, [45.0, 70.0, 30.0], [11000.0, 9000.0]),
                AmpKind::Lead => (110.0, [80.0, 130.0, 60.0], [9000.0, 7500.0]),
            };
            self.input_hp.highpass(hp, 0.7, sr);
            for (f, hz) in self.couple.iter_mut().zip(c) {
                *f = OnePole::new(hz, hi);
            }
            for (f, hz) in self.miller.iter_mut().zip(m) {
                *f = OnePole::new(hz, hi);
            }
        }
        // A tube amp's bright capacitor matters most at low gain.
        let bright = match s.kind {
            AmpKind::Direct => 0.0,
            AmpKind::Clean => 3.0,
            AmpKind::Crunch => 5.0 * (1.0 - 0.6 * s.gain),
            AmpKind::Lead => 4.0,
        };
        self.bright.high_shelf(1500.0, bright, sr);
        let g = s.gain;
        (self.drive, self.out) = match s.kind {
            AmpKind::Direct => ([1.0; 3], 1.0),
            AmpKind::Clean => {
                let d = db(lerp(-4.0, 20.0, g));
                ([d, 1.0, 1.0], 1.35 / d.powf(0.62))
            }
            AmpKind::Crunch => ([db(lerp(6.0, 34.0, g)), 3.2, 1.0], lerp(0.46, 0.36, g)),
            AmpKind::Lead => ([db(lerp(20.0, 44.0, g)), 4.5, 3.0], 0.36),
        };
        let knob = |k: f32, range: f32| (k - 0.5) * 2.0 * range;
        // Passive guitar tone controls always leave a dip in the middle.
        let scoop = match s.kind {
            AmpKind::Clean => -4.0,
            AmpKind::Crunch => 0.5,
            AmpKind::Lead => 1.0,
            AmpKind::Direct => 0.0,
        };
        self.tone[0].low_shelf(140.0, knob(s.bass, 11.0), sr);
        self.tone[1].peak(620.0, 0.6, knob(s.mid, 11.0) + scoop, sr);
        self.tone[2].high_shelf(2300.0, knob(s.treble, 11.0), sr);
        self.tone[3].peak(4000.0, 0.7, knob(s.presence, 9.0), sr);
        self.set_cab(s.cab);
        self.set = Some(*s);
    }

    fn set_cab(&mut self, cab: usize) {
        if self.set.is_some_and(|s| s.cab == cab) {
            return;
        }
        let sr = self.sr;
        let c = &mut self.cab;
        self.cab_stages = match cab {
            // Open back: less thump, an airy top.
            1 => {
                c[0].highpass(85.0, 0.8, sr);
                c[1].peak(125.0, 1.3, 3.0, sr);
                c[2].peak(430.0, 0.9, -3.0, sr);
                c[3].peak(1500.0, 1.2, 1.5, sr);
                c[4].peak(2700.0, 1.4, 5.0, sr);
                c[5].lowpass(5600.0, 0.95, sr);
                c[6].lowpass(6800.0, 0.6, sr);
                7
            }
            // Closed back: deep and thick, with a bite around 3 kHz.
            2 => {
                c[0].highpass(68.0, 0.95, sr);
                c[1].peak(112.0, 1.2, 4.0, sr);
                c[2].peak(390.0, 0.9, -4.5, sr);
                c[3].peak(1700.0, 1.4, 2.0, sr);
                c[4].peak(3100.0, 1.5, 5.5, sr);
                c[5].peak(5200.0, 3.0, -6.0, sr);
                c[6].lowpass(4900.0, 0.95, sr);
                c[7].lowpass(5600.0, 0.6, sr);
                8
            }
            3 => {
                c[0].highpass(42.0, 0.9, sr);
                c[1].peak(75.0, 1.0, 3.0, sr);
                c[2].peak(480.0, 0.8, -3.5, sr);
                c[3].peak(1600.0, 1.1, 3.0, sr);
                c[4].lowpass(4200.0, 0.8, sr);
                c[5].lowpass(5200.0, 0.6, sr);
                6
            }
            _ => 0,
        };
        for f in c.iter_mut() {
            f.clear();
        }
    }

    pub fn run(&mut self, buf: &mut [f32]) {
        let Some(set) = self.set else { return };
        let [d1, d2, d3] = self.drive;
        for s in buf.iter_mut() {
            let mut x = *s;
            if set.kind != AmpKind::Direct {
                x = self.bright.run(self.input_hp.run(x));
                let (couple, miller) = (&mut self.couple, &mut self.miller);
                x = self.os.run(x, |v| match set.kind {
                    AmpKind::Direct => v,
                    AmpKind::Clean => {
                        let a = tube(v * d1, 0.12);
                        tube(couple[0].high(a) * 0.8, 0.05) * 1.2
                    }
                    AmpKind::Crunch => {
                        let a = tube(v * d1, 0.18);
                        let a = miller[0].low(couple[0].high(a));
                        let b = tube(a * d2, -0.22);
                        miller[1].low(couple[1].high(b))
                    }
                    AmpKind::Lead => {
                        let a = tube(v * d1, 0.15);
                        let a = miller[0].low(couple[0].high(a));
                        let b = tube(a * d2, -0.25);
                        let b = miller[1].low(couple[1].high(b));
                        couple[2].high(tube(b * d3, 0.2))
                    }
                });
            }
            for t in &mut self.tone {
                x = t.run(x);
            }
            for c in &mut self.cab[..self.cab_stages] {
                x = c.run(x);
            }
            *s = self.dc.high(x) * self.out;
        }
    }
}

/// One-knob compressor in front of the amp, like the pedal.
pub struct Compressor {
    env: f32,
    attack: f32,
    release: f32,
}

impl Compressor {
    pub fn new(sr: f32) -> Self {
        Self { env: 0.0, attack: 1.0 - (-1.0 / (0.004 * sr)).exp(), release: 1.0 - (-1.0 / (0.16 * sr)).exp() }
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], amount: f32) {
        if amount < 0.001 {
            return;
        }
        let threshold = db(lerp(-8.0, -30.0, amount));
        let slope = 1.0 - 1.0 / lerp(1.5, 5.0, amount);
        let makeup = (1.0 / threshold).powf(slope * 0.55);
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let x = l.abs().max(r.abs());
            let k = if x > self.env { self.attack } else { self.release };
            self.env += k * (x - self.env);
            let g = if self.env > threshold { (threshold / self.env).powf(slope) } else { 1.0 };
            *l *= g * makeup;
            *r *= g * makeup;
        }
    }
}
