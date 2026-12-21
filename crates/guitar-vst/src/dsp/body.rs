//! The wooden body of an acoustic guitar, as a bank of resonances heard by two microphones.

use std::f32::consts::TAU;

use super::model::BodyKind;
use super::util::{Biquad, OnePole, Rng, db};

const MODES: usize = 72;

/// The strongest low resonances: frequency, Q and level in dB. The first is the air in the body
/// moving through the soundhole, the next ones are the top and back plates.
const DREADNOUGHT: [(f32, f32, f32); 9] = [
    (102.0, 11.0, 1.0),
    (194.0, 17.0, 3.0),
    (228.0, 24.0, -4.0),
    (287.0, 26.0, -5.0),
    (376.0, 24.0, 1.0),
    (441.0, 28.0, -4.0),
    (512.0, 30.0, -2.0),
    (603.0, 30.0, -4.0),
    (680.0, 32.0, -3.0),
];
const CLASSICAL: [(f32, f32, f32); 9] = [
    (97.0, 13.0, 1.0),
    (183.0, 18.0, 4.0),
    (221.0, 24.0, -2.0),
    (268.0, 25.0, -6.0),
    (351.0, 26.0, 0.0),
    (418.0, 28.0, -1.0),
    (497.0, 30.0, -4.0),
    (566.0, 30.0, -5.0),
    (655.0, 32.0, -6.0),
];
const HOLLOW: [(f32, f32, f32); 9] = [
    (124.0, 10.0, -1.0),
    (212.0, 16.0, 2.0),
    (268.0, 22.0, -5.0),
    (340.0, 22.0, -2.0),
    (415.0, 25.0, 0.0),
    (520.0, 26.0, -3.0),
    (610.0, 28.0, -5.0),
    (720.0, 30.0, -4.0),
    (830.0, 30.0, -5.0),
];

pub struct Body {
    b0: [f32; MODES],
    a1: [f32; MODES],
    a2: [f32; MODES],
    y1: [f32; MODES],
    y2: [f32; MODES],
    left: [f32; MODES],
    right: [f32; MODES],
    x1: f32,
    x2: f32,
    air_hp: Biquad,
    air_lp: OnePole,
    piezo: Biquad,
    /// Level of the string's own sound, above the body's strongest resonances.
    air: f32,
}

impl Body {
    pub fn new(kind: BodyKind, sr: f32) -> Self {
        let (low, seed, top_hz, tilt, air_hz, air) = match kind {
            BodyKind::Classical => (&CLASSICAL, 0x51_7cc1, 5000.0, -3.2, 8000.0, 0.3),
            BodyKind::Hollow | BodyKind::Solid => (&HOLLOW, 0x2f_a3b9, 3600.0, -5.0, 5000.0, 0.1),
            BodyKind::Dreadnought => (&DREADNOUGHT, 0x9e_3779, 8000.0, -0.8, 15000.0, 0.6),
        };
        let mut rng = Rng::new(seed);
        let mut b = Self {
            b0: [0.0; MODES],
            a1: [0.0; MODES],
            a2: [0.0; MODES],
            y1: [0.0; MODES],
            y2: [0.0; MODES],
            left: [0.0; MODES],
            right: [0.0; MODES],
            x1: 0.0,
            x2: 0.0,
            air_hp: Biquad::default(),
            air_lp: OnePole::new(air_hz, sr),
            piezo: Biquad::default(),
            air,
        };
        b.air_hp.highpass(900.0, 0.6, sr);
        b.piezo.peak(1900.0, 0.8, 5.0, sr);
        // Above the named resonances a real body has so many that only their statistics matter.
        let growth = (top_hz / 760.0f32).powf(1.0 / (MODES - low.len()) as f32);
        let mut hz = 760.0;
        for i in 0..MODES {
            let (f, q, gain_db) = if i < low.len() {
                low[i]
            } else {
                hz *= growth;
                let octaves = (hz / 760.0f32).log2();
                (hz * (1.0 + 0.02 * rng.bipolar()), 26.0 + 8.0 * rng.bipolar(), -5.0 + tilt * octaves + 4.5 * rng.bipolar())
            };
            let w = TAU * f.min(sr * 0.45) / sr;
            let al = w.sin() / (2.0 * q);
            set_mode(&mut b, i, w, al);
            let sign = if i < 2 || rng.bipolar() > 0.0 { 1.0 } else { -1.0 };
            let g = db(gain_db) * sign;
            // Each microphone hears the low resonances alike and the small ones differently.
            let spread = if i < 3 { 0.04 } else { 0.5 };
            b.left[i] = g * (1.0 + spread * rng.bipolar());
            b.right[i] = g * (1.0 + spread * rng.bipolar());
        }
        b
    }

    /// `bridge` is the force of the strings on the bridge. Returns the wood heard by the left and
    /// right microphones, and the strings' own sound, which both hear alike.
    #[inline]
    pub fn run(&mut self, bridge: f32) -> (f32, f32, f32) {
        let dx = bridge - self.x2;
        self.x2 = self.x1;
        self.x1 = bridge;
        let (mut l, mut r) = (0.0, 0.0);
        // Written as separate short loops so the compiler can vectorise them.
        let mut y = [0.0f32; MODES];
        for i in 0..MODES {
            y[i] = self.b0[i] * dx - self.a1[i] * self.y1[i] - self.a2[i] * self.y2[i];
        }
        self.y2 = self.y1;
        self.y1 = y;
        for i in 0..MODES {
            l += y[i] * self.left[i];
            r += y[i] * self.right[i];
        }
        let hp = self.air_hp.run(bridge);
        let air = self.air_lp.low(hp) * self.air;
        (l, r, air)
    }

    /// The sound of a contact pickup under the saddle: the bridge force, hardly any body.
    #[inline]
    pub fn contact(&mut self, bridge: f32) -> f32 {
        self.piezo.run(bridge) * 0.27
    }
}

fn set_mode(b: &mut Body, i: usize, w: f32, al: f32) {
    let a0 = 1.0 + al;
    b.b0[i] = al / a0;
    b.a1[i] = -2.0 * w.cos() / a0;
    b.a2[i] = (1.0 - al) / a0;
}
