//! One note: a bank of partials for each player, and the noise that comes with playing.

use super::model::{Baked, By, Held, MODELS, PARTIALS, PIZZICATO, Sound, Struck, pizzicato};
use super::util::{Biquad, Rng, db, lerp, midi_hz, sine};

/// Most samples calculated in one go.
pub const CHUNK: usize = 64;
const PLAYERS: usize = 6;
const LANES: usize = 8;
/// Level of one loud note.
const LEVEL: f32 = 0.15;
/// Struck sounds die away at once, so they start louder to be heard beside held ones.
const STRUCK: f32 = 1.6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Articulation {
    Long,
    Short,
    Accent,
    Swell,
    Tremolo,
    Pizzicato,
    Muted,
}

pub const ARTICULATIONS: [Articulation; 7] = [
    Articulation::Long,
    Articulation::Short,
    Articulation::Accent,
    Articulation::Swell,
    Articulation::Tremolo,
    Articulation::Pizzicato,
    Articulation::Muted,
];

/// What the knobs and controllers say, the same for all notes of a chunk.
#[derive(Clone, Copy)]
pub struct Feel {
    /// How loud a note of full velocity is, `0..=1`, before the mod wheel.
    pub dynamics: f32,
    pub velocity: f32,
    pub wheel: f32,
    /// Semitones added to every note.
    pub bend: f32,
    pub attack: f32,
    pub release: f32,
    pub vibrato: f32,
    pub vibrato_rate: f32,
    pub noise: f32,
    pub loose: f32,
    pub tremolo_hz: f32,
    pub hardness: f32,
    pub ring: f32,
    /// How far apart the seats are.
    pub seating: f32,
    pub distance: f32,
}

#[derive(Clone)]
struct Player {
    re: [f32; PARTIALS],
    im: [f32; PARTIALS],
    amp: [f32; PARTIALS],
    /// Struck sounds: how strongly each partial still rings.
    ring: [f32; PARTIALS],
    partials: usize,
    /// Seconds until this player comes in.
    wait: f32,
    detune: f32,
    side: f32,
    skill: f32,
    vibrato: f32,
    vibrato_speed: f32,
    stroke: f32,
    drift: [f32; 2],
    drift_to: [f32; 2],
    drift_left: f32,
}

impl Player {
    fn new() -> Self {
        Self {
            re: [1.0; PARTIALS],
            im: [0.0; PARTIALS],
            amp: [0.0; PARTIALS],
            ring: [0.0; PARTIALS],
            partials: 0,
            wait: 0.0,
            detune: 0.0,
            side: 0.0,
            skill: 1.0,
            vibrato: 0.0,
            vibrato_speed: 1.0,
            stroke: 0.0,
            drift: [0.0; 2],
            drift_to: [0.0; 2],
            drift_left: 0.0,
        }
    }

    /// Nobody holds a note perfectly still: slow random movement of pitch and level.
    fn wander(&mut self, dt: f32, rng: &mut Rng) {
        self.drift_left -= dt;
        if self.drift_left <= 0.0 {
            self.drift_left = 0.06 + 0.12 * rng.unit();
            self.drift_to = [rng.bipolar(), rng.bipolar()];
        }
        let k = (dt / 0.07).min(1.0);
        for (d, to) in self.drift.iter_mut().zip(self.drift_to) {
            *d += k * (to - *d);
        }
    }

    /// Runs the first partials for `out.len()` samples while their levels move to `to`.
    fn sing(&mut self, count: usize, cos: &[f32; PARTIALS], sin: &[f32; PARTIALS], to: &[f32; PARTIALS], out: &mut [f32]) {
        let n = out.len();
        let mut sum = [[0.0f32; LANES]; CHUNK];
        let step = 1.0 / n as f32;
        for b in 0..count.max(self.partials).div_ceil(LANES) {
            let at = b * LANES;
            let lanes = |x: &[f32; PARTIALS]| -> [f32; LANES] { std::array::from_fn(|j| x[at + j]) };
            let (mut re, mut im, mut a) = (lanes(&self.re), lanes(&self.im), lanes(&self.amp));
            let (c, s, goal) = (lanes(cos), lanes(sin), lanes(to));
            let da: [f32; LANES] = std::array::from_fn(|j| (goal[j] - a[j]) * step);
            for sum in &mut sum[..n] {
                for j in 0..LANES {
                    let r = re[j] * c[j] - im[j] * s[j];
                    im[j] = re[j] * s[j] + im[j] * c[j];
                    re[j] = r;
                    a[j] += da[j];
                    sum[j] += im[j] * a[j];
                }
            }
            for j in 0..LANES {
                // Rounding would slowly make the circle larger or smaller.
                let fix = 1.5 - 0.5 * (re[j] * re[j] + im[j] * im[j]);
                self.re[at + j] = re[j] * fix;
                self.im[at + j] = im[j] * fix;
                self.amp[at + j] = goal[j];
            }
        }
        self.partials = count;
        for (o, s) in out.iter_mut().zip(&sum) {
            *o = s.iter().sum();
        }
    }
}

/// Where [`Baked`] tables of plucked bowed instruments start, after those of the models.
pub const PIZZICATO_AT: usize = MODELS.len();

fn sound_of(table: usize) -> Result<&'static Held, &'static Struck> {
    if table >= PIZZICATO_AT {
        return Err(&PIZZICATO[table - PIZZICATO_AT]);
    }
    match &MODELS[table].sound {
        Sound::Held(h) => Ok(h),
        Sound::Struck(s) => Err(s),
        // The engine asks the instruments of an ensemble, never the ensemble itself.
        Sound::Zones(_) => Err(&PIZZICATO[0]),
    }
}

/// All tables, made once before playing.
pub fn bake() -> Vec<Option<Baked>> {
    (0..PIZZICATO_AT + PIZZICATO.len())
        .map(|i| match i < PIZZICATO_AT && matches!(MODELS[i].sound, Sound::Zones(_)) {
            true => None,
            false => Some(match sound_of(i) {
                Ok(h) => Baked::held(h),
                Err(s) => Baked::struck(s),
            }),
        })
        .collect()
}

pub struct Start {
    pub model: usize,
    pub note: u8,
    /// The key that was pressed; an ensemble may play another note for it.
    pub key: u8,
    pub velocity: f32,
    pub level: f32,
    pub articulation: Articulation,
    pub age: u64,
}

#[derive(Clone)]
pub struct Voice {
    pub active: bool,
    pub key: u8,
    pub released: bool,
    /// The key is up, but the sustain pedal is down.
    pub pedalled: bool,
    pub age: u64,
    /// How loud it was in the last chunk.
    pub loudness: f32,
    model: usize,
    table: usize,
    articulation: Articulation,
    velocity: f32,
    level: f32,
    pitch: f32,
    pitch_to: f32,
    pitch_speed: f32,
    time: f32,
    envelope: f32,
    norm: f32,
    /// Falls from 1 to 0 when the voice has to go at once.
    fade: f32,
    fading: Option<f32>,
    rates: [f32; PARTIALS],
    players: [Player; PLAYERS],
    count: usize,
    next_blow: f32,
    noise: f32,
    noise_filter: [Biquad; 2],
    noise_gain: f32,
    rng: Rng,
}

impl Voice {
    pub fn new(seed: u32) -> Self {
        Self {
            active: false,
            key: 0,
            released: false,
            pedalled: false,
            age: 0,
            loudness: 0.0,
            model: 0,
            table: 0,
            articulation: Articulation::Long,
            velocity: 0.0,
            level: 0.0,
            pitch: 60.0,
            pitch_to: 60.0,
            pitch_speed: 0.0,
            time: 0.0,
            envelope: 0.0,
            norm: 1.0,
            fade: 1.0,
            fading: None,
            rates: [0.0; PARTIALS],
            players: std::array::from_fn(|_| Player::new()),
            count: 1,
            next_blow: 0.0,
            noise: 0.0,
            noise_filter: [Biquad::default(); 2],
            noise_gain: 0.0,
            rng: Rng::new(seed.wrapping_mul(0x9e37_79b9) | 1),
        }
    }

    pub fn is_held_sound(&self) -> bool {
        sound_of(self.table).is_ok()
    }

    pub fn model(&self) -> usize {
        self.model
    }

    /// Highest partial worth playing: sections are blurred up there anyway.
    fn limit(&self, sr: f32) -> f32 {
        (if self.count > 1 && self.is_held_sound() { 9500.0f32 } else { 15000.0 }).min(sr * 0.45)
    }

    /// The factor that makes notes and instruments about equally loud.
    fn norm_at(&self, pitch: f32, b: &Baked, sr: f32) -> f32 {
        let hz = midi_hz(pitch);
        let (octave, limit) = (hz.log2(), self.limit(sr));
        let power: f32 = (0..b.partials)
            .take_while(|&i| hz * b.ratios[i] < limit)
            .map(|i| (b.source[i] * b.loud.at(octave + b.octaves[i])).powi(2))
            .sum();
        LEVEL * (power * 0.5).max(1e-9).powf(-0.45)
    }

    pub fn start(&mut self, s: &Start, feel: &Feel, tables: &[Option<Baked>], sr: f32) {
        let m = &MODELS[s.model];
        let plucked = s.articulation == Articulation::Pizzicato && m.is_bowed();
        self.table = if plucked { PIZZICATO_AT + pizzicato(m) } else { s.model };
        let Some(b) = &tables[self.table] else { return };
        self.model = s.model;
        self.articulation = match s.articulation {
            // Nothing to pluck on a trumpet; a short note is the nearest thing.
            Articulation::Pizzicato if !plucked => Articulation::Short,
            a => a,
        };
        self.active = true;
        self.key = s.key;
        self.released = false;
        self.pedalled = false;
        self.age = s.age;
        self.velocity = s.velocity;
        self.level = s.level * db(m.level);
        self.time = 0.0;
        self.envelope = 0.0;
        self.fade = 1.0;
        self.fading = None;
        self.next_blow = 0.0;
        self.noise = 0.0;
        self.count = match &m.sound {
            Sound::Held(h) => h.players.min(PLAYERS),
            _ => 1,
        };
        let sound = sound_of(self.table);
        self.pitch = match sound {
            Err(Struck { fixed: Some(f), .. }) => f + s.note as f32 - 60.0,
            _ => s.note as f32,
        };
        self.pitch_to = self.pitch;
        self.norm = self.norm_at(self.pitch, b, sr) / (self.count as f32).sqrt();

        let (centre, q) = match sound {
            Ok(h) => (h.noise.1, h.noise.2),
            Err(s) => (s.blow.1, s.blow.2),
        };
        let wide = 1.0 + 0.6 / q;
        self.noise_filter.iter_mut().for_each(Biquad::clear);
        self.noise_filter[0].highpass(centre / wide, 0.7, sr);
        self.noise_filter[1].lowpass(centre * wide, 0.7, sr);
        // White noise loses most of itself in the filters; this gives it back.
        self.noise_gain = 1.7 / ((centre * (wide - 1.0 / wide)) / (sr * 0.5)).clamp(1e-3, 1.0).sqrt();

        if let Err(s) = sound {
            let hz = midi_hz(self.pitch);
            let short = match self.articulation {
                Articulation::Short if !plucked => 0.35,
                Articulation::Muted => 0.22,
                _ => 1.0,
            };
            let t = s.decay * feel.ring * short * 2f32.powf(-(self.pitch - 60.0) / 12.0 * s.track);
            for i in 0..b.partials {
                self.rates[i] = 6.9 * (1.0 + hz * b.ratios[i] / s.damping) / (t * b.decays[i]).max(0.01);
            }
        }
        let count = self.count;
        for (i, p) in self.players[..count].iter_mut().enumerate() {
            for k in 0..PARTIALS {
                let phase = if sound.is_ok() { self.rng.unit() } else { 0.0 };
                (p.re[k], p.im[k]) = (sine((phase + 0.25).fract()), sine(phase));
            }
            p.amp = [0.0; PARTIALS];
            p.ring = [0.0; PARTIALS];
            p.partials = 0;
            let group = count > 1;
            p.wait = if group { self.rng.unit() * 0.035 * feel.loose } else { 0.0 };
            p.detune = if group { self.rng.bipolar() * 0.13 * feel.loose } else { self.rng.bipolar() * 0.02 * feel.loose };
            p.side = if group { (i as f32 / (count - 1) as f32 - 0.5) * 0.5 } else { 0.0 };
            p.skill = if group { 1.0 + 0.2 * self.rng.bipolar() } else { 1.0 };
            p.vibrato = self.rng.unit();
            p.vibrato_speed = 1.0 + 0.12 * self.rng.bipolar();
            p.stroke = if group { self.rng.unit() } else { 0.0 };
            p.drift = [0.0; 2];
            p.drift_left = 0.0;
        }
    }

    /// Goes on to another note without a new attack.
    pub fn slide_to(&mut self, key: u8, note: u8, seconds: f32) {
        self.key = key;
        self.pitch_to = note as f32;
        self.pitch_speed = (self.pitch_to - self.pitch).abs() / seconds.max(0.004);
    }

    pub fn release(&mut self) {
        self.released = true;
        self.pedalled = false;
    }

    pub fn is_fading(&self) -> bool {
        self.fading.is_some()
    }

    /// Makes room within `seconds`.
    pub fn fade_out(&mut self, seconds: f32) {
        self.fading = Some(self.fading.map_or(seconds, |s| s.min(seconds)));
    }

    /// Adds the next samples to `out`, and to `send` what the hall hears.
    pub fn render(&mut self, feel: &Feel, tables: &[Option<Baked>], sr: f32, out: [&mut [f32]; 2], send: [&mut [f32]; 2]) {
        let Some(b) = &tables[self.table] else {
            self.active = false;
            return;
        };
        let n = out[0].len();
        let dt = n as f32 / sr;
        let sound = sound_of(self.table);

        let far = self.pitch_to - self.pitch;
        if far != 0.0 {
            self.pitch += far.signum() * far.abs().min(self.pitch_speed * dt);
            if sound.is_ok() {
                self.norm = self.norm_at(self.pitch, b, sr) / (self.count as f32).sqrt();
            }
        }
        let fade_from = self.fade;
        if let Some(s) = self.fading {
            self.fade = (self.fade - dt / s).max(0.0);
        }

        // How hard it is played right now.
        let struck = (self.velocity * feel.velocity + 1.0 - feel.velocity).clamp(0.0, 1.0);
        let base = (struck * feel.dynamics * 2.0).clamp(0.0, 1.0);
        let mut force = base + (1.0 - base) * feel.wheel;
        match self.articulation {
            Articulation::Accent => force = (force + 0.35 * (-self.time / 0.11).exp()).min(1.0),
            Articulation::Swell => {
                let t = (self.time / 2.2).min(1.0);
                force *= 0.12 + 0.88 * t * t;
            }
            _ => {}
        }
        let seat = &MODELS[self.model].seat;
        let depth = seat.1 * feel.distance;
        let (dry, wet) = (lerp(1.0, 0.5, depth), lerp(0.6, 1.1, depth));
        let mut mono = [0.0f32; CHUNK];
        let mut loudness = 0.0f32;
        let mut heard = false;
        let limit = self.limit(sr);

        let (level, blow) = match sound {
            Ok(h) => self.breathe(h, feel, force, dt),
            Err(s) => self.strike(s, b, feel, force, dt),
        };
        let muted = self.articulation == Articulation::Muted;
        let (soft, loud) = if muted { (&b.muted[0], &b.muted[1]) } else { (&b.soft, &b.loud) };
        let [out_l, out_r] = out;
        let [send_l, send_r] = send;
        let stop = match sound {
            Err(s) if self.released => self.damping(s, feel),
            _ => 0.0,
        };
        let (mut cos, mut sin, mut to) = ([1.0f32; PARTIALS], [0.0f32; PARTIALS], [0.0f32; PARTIALS]);
        for i in 0..self.count {
            let p = &mut self.players[i];
            if p.wait > 0.0 {
                p.wait -= dt;
                heard = true;
                continue;
            }
            p.wander(dt, &mut self.rng);
            let mut pitch = self.pitch + feel.bend + p.detune;
            let mut gain = self.norm * level * p.skill;
            if let Ok(h) = sound {
                let depth = h.vibrato.0 * feel.vibrato * ((self.time - 0.12) / 0.35).clamp(0.0, 1.0);
                p.vibrato = (p.vibrato + h.vibrato.1 * feel.vibrato_rate * p.vibrato_speed * dt).fract();
                let swing = sine(p.vibrato);
                pitch += (swing * depth + p.drift[0] * 5.0 * feel.loose - h.scoop * (-self.time / 0.03).exp()) * 0.01;
                // Wind players make vibrato with the breath as much as with the pitch.
                let by_breath = if h.by == By::Breath || h.by == By::Voice { 0.012 } else { 0.004 };
                gain *= 1.0 + swing * depth * by_breath + p.drift[1] * 0.14 * feel.loose;
                if self.articulation == Articulation::Tremolo {
                    gain *= if h.by == By::Bow {
                        p.stroke = (p.stroke + feel.tremolo_hz * p.vibrato_speed * dt).fract();
                        0.2 + 1.0 * (p.stroke * std::f32::consts::PI).sin().sqrt()
                    } else {
                        // Rolling the tongue: a fixed, fast flutter.
                        p.stroke = (p.stroke + 23.0 * dt).fract();
                        0.75 + 0.4 * sine(p.stroke)
                    };
                }
            }
            let hz = midi_hz(pitch);
            let octave = hz.log2();
            let mut count = 0;
            let w = std::f32::consts::TAU * hz / sr;
            let turn = w.sin_cos();
            let (mut s, mut c) = (0.0, 1.0);
            for k in 0..b.partials {
                let f = hz * b.ratios[k];
                if f >= limit {
                    if sound.is_ok() { break } else { to[k] = 0.0; continue }
                }
                if sound.is_ok() {
                    // The next multiple of the same angle.
                    (s, c) = (s * turn.1 + c * turn.0, c * turn.1 - s * turn.0);
                } else {
                    (s, c) = (w * b.ratios[k]).sin_cos();
                }
                (sin[k], cos[k]) = (s, c);
                let at = octave + b.octaves[k];
                let edge = ((limit - f) / (limit * 0.15)).min(1.0);
                let a = match sound {
                    Ok(_) => b.source[k] * lerp(soft.at(at), loud.at(at), force * self.envelope),
                    Err(s) => {
                        let open = if s.bloom > 0.0 {
                            let slow = s.bloom * ((at - 8.0) * 0.25).clamp(0.05, 1.0);
                            1.0 - (-self.time / slow).exp()
                        } else {
                            1.0
                        };
                        let x = (self.rates[k] + stop) * dt;
                        p.ring[k] /= 1.0 + x + 0.5 * x * x;
                        p.ring[k] * open
                    }
                } * edge * gain;
                to[k] = a;
                if a > 1e-6 {
                    count = k + 1;
                }
                loudness += a * a;
            }
            to[count..].fill(0.0);
            p.sing(count, &cos, &sin, &to, &mut mono[..n]);
            let pan = ((seat.0 + p.side) * feel.seating).clamp(-1.0, 1.0);
            let angle = (pan * 0.8 + 1.0) * std::f32::consts::FRAC_PI_4;
            let (r, l) = angle.sin_cos();
            for (k, x) in mono[..n].iter().enumerate() {
                let x = x * lerp(fade_from, self.fade, k as f32 / n as f32);
                out_l[k] += x * l * dry;
                out_r[k] += x * r * dry;
                send_l[k] += x * lerp(l, 0.7, 0.5) * wet;
                send_r[k] += x * lerp(r, 0.7, 0.5) * wet;
            }
        }
        let (from, to) = blow;
        if from.max(to) > 1e-6 {
            let angle = ((seat.0 * feel.seating).clamp(-1.0, 1.0) * 0.8 + 1.0) * std::f32::consts::FRAC_PI_4;
            let (r, l) = angle.sin_cos();
            for k in 0..n {
                let t = k as f32 / n as f32;
                let x = self.noise_filter[0].run(self.rng.bipolar());
                let x = self.noise_filter[1].run(x) * self.noise_gain * lerp(from, to, t) * lerp(fade_from, self.fade, t);
                out_l[k] += x * l * dry;
                out_r[k] += x * r * dry;
                send_l[k] += x * 0.7 * wet;
                send_r[k] += x * 0.7 * wet;
            }
            loudness += to * to;
        }
        self.time += dt;
        self.loudness = loudness.sqrt() * self.fade;
        let rolling = !self.released && matches!(self.articulation, Articulation::Tremolo | Articulation::Swell);
        let over = match sound {
            Ok(_) => self.released && self.envelope < 2e-4,
            Err(_) => !rolling && self.time > 0.1 && self.loudness < 1e-5,
        };
        if (over && !heard) || self.fade == 0.0 {
            self.active = false;
            self.loudness = 0.0;
        }
    }

    /// Held sounds: moves the envelope on. Returns the tone's level and the noise's, before and after.
    fn breathe(&mut self, h: &Held, feel: &Feel, force: f32, dt: f32) -> (f32, (f32, f32)) {
        let (attack, short) = match self.articulation {
            Articulation::Short => (0.3, true),
            Articulation::Accent => (0.35, false),
            Articulation::Tremolo => (0.5, false),
            _ => (1.0, false),
        };
        // Hard notes start faster.
        let attack = h.attack * 0.001 * attack * feel.attack * lerp(1.3, 0.7, force);
        if short && self.time > attack + 0.09 {
            self.released = true;
        }
        if self.released {
            let t = h.release * 0.001 * feel.release * if short { 0.7 } else { 1.0 };
            self.envelope *= (-dt * 4.6 / t.max(0.01)).exp();
        } else {
            // Approaches 1 from anywhere, straight at first.
            self.envelope += (1.0 - self.envelope).min(0.6) * (dt / attack.max(0.004) * 1.8).min(1.0);
        }
        let level = db(lerp(-30.0, 0.0, force)) * (force * 12.0).min(1.0) * self.envelope * self.level;
        let start = 1.0 + 2.5 * (-self.time / 0.04).exp();
        let from = self.noise;
        self.noise = LEVEL * level * db(h.noise.0) * feel.noise * start;
        (level, (from, self.noise))
    }

    /// Struck sounds: hits when it is time to. Returns the level and that of the blow's noise.
    fn strike(&mut self, s: &Struck, b: &Baked, feel: &Feel, force: f32, dt: f32) -> (f32, (f32, f32)) {
        let mut from = self.noise;
        let roll = matches!(self.articulation, Articulation::Tremolo | Articulation::Swell);
        self.next_blow -= dt;
        if self.time == 0.0 || (roll && !self.released && self.next_blow <= 0.0) {
            self.next_blow = (1.0 / feel.tremolo_hz) * (1.0 + 0.12 * self.rng.bipolar());
            let bright = (force + feel.hardness - 0.5).clamp(0.0, 1.0);
            let hard = db(lerp(-30.0, 0.0, force)) * (force * 12.0).min(1.0) * if roll { 0.7 } else { 1.0 };
            let octave = midi_hz(self.pitch).log2();
            let muted = self.articulation == Articulation::Muted;
            let (soft, loud) = if muted { (&b.muted[0], &b.muted[1]) } else { (&b.soft, &b.loud) };
            for p in &mut self.players[..self.count] {
                for k in 0..b.partials {
                    let at = octave + b.octaves[k];
                    let a = b.source[k] * lerp(soft.at(at), loud.at(at), bright) * hard * (0.85 + 0.15 * self.rng.unit());
                    p.ring[k] = p.ring[k].hypot(a);
                }
            }
            let blow = LEVEL * db(s.blow.0) * hard * lerp(0.4, 1.6, feel.hardness) * feel.noise * self.level * STRUCK;
            self.noise = self.noise.max(blow);
            from = self.noise;
        }
        let ring = match self.articulation {
            Articulation::Muted | Articulation::Short => 0.4,
            _ => feel.ring.min(1.5),
        };
        let stop = if self.released { self.damping(s, feel) } else { 0.0 };
        self.noise *= (-dt * (4.6 / (s.blow.3 * ring) + stop)).exp();
        (self.level * STRUCK, (from, self.noise))
    }

    /// How much faster a released key stops the sound.
    fn damping(&self, s: &Struck, feel: &Feel) -> f32 {
        match (s.damper, self.articulation) {
            (Some(ms), _) => 6900.0 / (ms * feel.release),
            (None, Articulation::Short) => 6900.0 / (120.0 * feel.release),
            (None, _) => 0.0,
        }
    }
}
