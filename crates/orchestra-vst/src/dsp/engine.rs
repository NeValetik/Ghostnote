//! The whole instrument: which notes sound, who plays them, and the hall around them.

use super::fx::Reverb;
use super::model::{Baked, Layers, MODELS, Sound};
use super::util::{Biquad, FlushTiny, db, soft};
use super::voice::{ARTICULATIONS, Articulation, CHUNK, Feel, Start, Voice, bake};
use crate::params::{P, Values};

const VOICES: usize = 40;
/// With more than this, the quietest are let go.
const COMFORTABLE: usize = 30;
const HELD: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    On { note: u8, velocity: f32 },
    Off { note: u8 },
    AllOff,
}

/// A note event `at` samples into the block.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub at: usize,
    pub note: Note,
}

/// Positions of the controllers a MIDI keyboard has.
#[derive(Clone, Copy, Default)]
pub struct Controllers {
    /// In semitones.
    pub bend: f32,
    pub wheel: f32,
    pub pedal: bool,
}

pub struct Engine {
    sr: f32,
    tables: Vec<Option<Baked>>,
    voices: Vec<Voice>,
    age: u64,
    /// Keys that are down, the newest last, for legato.
    held: [u8; HELD],
    down: usize,
    /// An articulation chosen with a key, and the knob's position it replaces.
    switched: Option<(usize, usize)>,
    articulation: usize,
    reverb: Reverb,
    shelves: [[Biquad; 2]; 2],
    shelf_gains: [f32; 2],
    volume: f32,
    reverb_mix: f32,
}

/// Leaves quiet sound alone and rounds off what would clip.
fn limit(x: f32) -> f32 {
    const KNEE: f32 = 0.7;
    if x.abs() <= KNEE { x } else { x.signum() * (KNEE + (1.0 - KNEE) * soft((x.abs() - KNEE) / (1.0 - KNEE))) }
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            tables: bake(),
            voices: (0..VOICES).map(|i| Voice::new(i as u32 + 1)).collect(),
            age: 0,
            held: [0; HELD],
            down: 0,
            switched: None,
            articulation: 0,
            reverb: Reverb::new(sr),
            shelves: Default::default(),
            shelf_gains: [0.0; 2],
            volume: -1.0,
            reverb_mix: 0.0,
        }
    }

    /// The articulation in use: the knob's, or the one a key switched to.
    pub fn articulation(&self) -> usize {
        self.articulation
    }

    /// Which keys sound, as bits.
    pub fn sounding(&self) -> [u64; 2] {
        let mut out = [0; 2];
        for v in self.voices.iter().filter(|v| v.active && !v.released && v.loudness > 1e-4) {
            out[(v.key >> 6) as usize & 1] |= 1 << (v.key & 63);
        }
        out
    }

    pub fn voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    fn feel(v: &Values, ctl: Controllers) -> Feel {
        let percent = |p| v.plain(p) / 100.0;
        Feel {
            dynamics: v.plain(P::Dynamics),
            velocity: v.plain(P::Velocity),
            wheel: ctl.wheel,
            bend: ctl.bend + percent(P::Tune),
            attack: percent(P::Attack),
            release: percent(P::Release),
            vibrato: percent(P::Vibrato),
            vibrato_rate: percent(P::VibratoRate),
            noise: percent(P::Noise),
            loose: v.plain(P::Looseness) * 2.0,
            tremolo_hz: v.plain(P::TremoloRate),
            hardness: v.plain(P::Hardness),
            ring: percent(P::Ring),
            seating: v.plain(P::Seating),
            distance: v.plain(P::Distance),
        }
    }

    pub fn process(&mut self, v: &Values, ctl: Controllers, _bpm: f32, events: &[Event], l: &mut [f32], r: &mut [f32]) {
        let _flush = FlushTiny::new();
        let feel = Self::feel(v, ctl);
        let knob = v.choice(P::Articulation);
        self.switched = self.switched.filter(|(_, was)| *was == knob && v.choice(P::Keyswitches) == 1);
        self.articulation = self.switched.map_or(knob, |(a, _)| a).min(ARTICULATIONS.len() - 1);
        if !ctl.pedal {
            self.voices.iter_mut().filter(|v| v.pedalled).for_each(Voice::release);
        }
        for (i, p) in [P::Low, P::High].into_iter().enumerate() {
            let gain = v.plain(p);
            if gain != self.shelf_gains[i] {
                self.shelf_gains[i] = gain;
                for side in &mut self.shelves {
                    if i == 0 { side[0].low_shelf(220.0, gain, self.sr) } else { side[1].high_shelf(3500.0, gain, self.sr) }
                }
            }
        }

        let volume = db(v.plain(P::Volume));
        if self.volume < 0.0 {
            self.volume = volume;
            self.reverb_mix = v.plain(P::ReverbMix);
        }
        let mut next = 0;
        let mut at = 0;
        while at < l.len() {
            while next < events.len() && events[next].at <= at {
                self.play(events[next].note, v, ctl, &feel);
                next += 1;
            }
            let mut end = (at + CHUNK).min(l.len());
            if let Some(e) = events.get(next) {
                end = end.min(e.at);
            }
            let (l, r) = (&mut l[at..end], &mut r[at..end]);
            l.fill(0.0);
            r.fill(0.0);
            let n = l.len();
            let (mut sl, mut sr) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
            for voice in self.voices.iter_mut().filter(|v| v.active) {
                voice.render(&feel, &self.tables, self.sr, [&mut *l, &mut *r], [&mut sl[..n], &mut sr[..n]]);
            }
            // The reverb adds itself to what it is given; here only what it adds is wanted.
            let (dl, dr) = (sl, sr);
            self.reverb.run(&mut sl[..n], &mut sr[..n], 1.0, v.plain(P::ReverbSize));
            let k = n as f32 / (0.02 * self.sr);
            self.volume += (volume - self.volume) * k.min(1.0);
            self.reverb_mix += (v.plain(P::ReverbMix) - self.reverb_mix) * k.min(1.0);
            for i in 0..n {
                let wet = [sl[i] - dl[i], sr[i] - dr[i]];
                for (side, (x, wet)) in [&mut l[i], &mut r[i]].into_iter().zip(wet).enumerate() {
                    let [low, high] = &mut self.shelves[side];
                    *x = limit(high.run(low.run(*x + wet * self.reverb_mix * 1.4)) * self.volume);
                }
            }
            at = end;
        }
        // Events at the very end of the block still count.
        for e in &events[next..] {
            self.play(e.note, v, ctl, &feel);
        }
    }

    fn play(&mut self, note: Note, v: &Values, ctl: Controllers, feel: &Feel) {
        match note {
            Note::On { note, velocity } => {
                if v.choice(P::Keyswitches) == 1 && (note as usize) < ARTICULATIONS.len() {
                    self.switched = Some((note as usize, v.choice(P::Articulation)));
                    self.articulation = note as usize;
                    return;
                }
                if velocity > 0.0 { self.note_on(note, velocity, v, feel) } else { self.note_off(note, v, ctl) }
            }
            Note::Off { note } => self.note_off(note, v, ctl),
            Note::AllOff => {
                self.down = 0;
                self.voices.iter_mut().filter(|v| v.active).for_each(Voice::release);
            }
        }
    }

    fn layers(model: usize, note: u8) -> Layers {
        match MODELS[model].sound {
            Sound::Zones(zones) => zones(note),
            _ => [Some((model, note, 1.0)), None, None],
        }
    }

    /// Takes a key out of the list of those that are down.
    fn lift(&mut self, note: u8) {
        if let Some(i) = self.held[..self.down].iter().position(|n| *n == note) {
            self.held.copy_within(i + 1..self.down, i);
            self.down -= 1;
        }
    }

    /// In legato, slides the notes that sound now to `key`, if the same instruments play both.
    fn slide(&mut self, key: u8, model: usize, seconds: f32) -> bool {
        let layers = Self::layers(model, key);
        let sounding = |v: &&mut Voice| v.active && !v.released && v.is_held_sound();
        let now = self.voices.iter_mut().filter(sounding).count();
        if now == 0 || now != layers.iter().flatten().count() {
            return false;
        }
        let place = |m: usize| layers.iter().flatten().find(|(l, _, _)| *l == m).map(|(_, n, _)| *n);
        if !self.voices.iter_mut().filter(sounding).all(|v| place(v.model()).is_some()) {
            return false;
        }
        for v in self.voices.iter_mut().filter(sounding) {
            if let Some(n) = place(v.model()) {
                v.slide_to(key, n, seconds);
                v.pedalled = false;
            }
        }
        true
    }

    fn note_on(&mut self, note: u8, velocity: f32, v: &Values, feel: &Feel) {
        let model = v.choice(P::Instrument).min(MODELS.len() - 1);
        let articulation = ARTICULATIONS[self.articulation];
        let legato = v.choice(P::Mode) == 1;
        let overlapping = self.down > 0;
        self.lift(note);
        if self.down == HELD {
            self.lift(self.held[0]);
        }
        self.held[self.down] = note;
        self.down += 1;
        if legato {
            if overlapping && articulation != Articulation::Short && self.slide(note, model, v.plain(P::Glide) / 1000.0) {
                return;
            }
            self.voices.iter_mut().filter(|v| v.active && !v.released).for_each(Voice::release);
        }
        for old in self.voices.iter_mut().filter(|v| v.active && v.key == note) {
            old.fade_out(0.15);
        }
        self.age += 1;
        for (model, n, level) in Self::layers(model, note).into_iter().flatten() {
            let start = Start { model, note: n, key: note, velocity, level, articulation, age: self.age };
            let i = self.free();
            self.voices[i].start(&start, feel, &self.tables, self.sr);
        }
        let active = self.voices.iter().filter(|v| v.active).count();
        for _ in COMFORTABLE..active {
            let newest = self.age;
            let quiet = self.voices.iter_mut().filter(|v| v.active && v.age != newest && !v.is_fading()).min_by(|a, b| {
                (!a.released, a.loudness).partial_cmp(&(!b.released, b.loudness)).unwrap_or(std::cmp::Ordering::Equal)
            });
            if let Some(v) = quiet {
                v.fade_out(0.03);
            }
        }
    }

    fn free(&self) -> usize {
        let by = |a: &(usize, &Voice), b: &(usize, &Voice)| a.1.loudness.total_cmp(&b.1.loudness);
        self.voices
            .iter()
            .position(|v| !v.active)
            .or_else(|| self.voices.iter().enumerate().filter(|(_, v)| v.age != self.age).min_by(by).map(|(i, _)| i))
            .unwrap_or(0)
    }

    fn note_off(&mut self, note: u8, v: &Values, ctl: Controllers) {
        self.lift(note);
        if v.choice(P::Mode) == 1 && self.down > 0 && self.voices.iter().any(|v| v.active && !v.released && v.key == note) {
            // Back to the key that is still down.
            let back = self.held[self.down - 1];
            let model = v.choice(P::Instrument).min(MODELS.len() - 1);
            if self.slide(back, model, v.plain(P::Glide) / 1000.0) {
                return;
            }
        }
        for voice in self.voices.iter_mut().filter(|v| v.active && v.key == note && !v.released) {
            if ctl.pedal { voice.pedalled = true } else { voice.release() }
        }
    }
}
