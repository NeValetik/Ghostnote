//! The rest of the drum kit: toms, cymbals and hand percussion. Unlike the kick and the snare they
//! follow the note's pitch (C4 is the pitch set by the knob), so one tom plays a whole fill, and a
//! hit rings on under the next one.

use std::f32::consts::{PI, TAU};

use dspf_api::{DspfCategory, DspfEvent, DspfEventKind, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata};

pub const TOM_ID: &str = "org.depeche.tom";
pub const CYMBAL_ID: &str = "org.depeche.cymbal";
pub const PERCUSSION_ID: &str = "org.depeche.percussion";

/// Below this (-74 dB) a hit is over.
const SILENCE: f32 = 0.0002;
const HITS: usize = 6;
const PARTIALS: usize = 6;

/// One hit that is still sounding.
#[derive(Clone, Copy, Default)]
struct Hit {
    active: bool,
    /// Seconds since it began.
    age: f32,
    velocity: f32,
    /// How much higher than C4 it was played.
    pitch: f32,
    phases: [f32; PARTIALS],
    high_pass: [(f32, f32); 2],
    low_pass: f32,
}

impl Hit {
    /// Moves one partial on and returns its phase, 0..TAU.
    fn turn(&mut self, partial: usize, hz: f32, sample_rate: f32) -> f32 {
        // Nothing above the highest pitch the sample rate can carry.
        let hz = hz.min(sample_rate * 0.45);
        self.phases[partial] = (self.phases[partial] + TAU * hz / sample_rate) % TAU;
        self.phases[partial]
    }

    /// 12 dB per octave below `hz` taken away.
    fn cut_lows(&mut self, x: f32, hz: f32, sample_rate: f32) -> f32 {
        let a = 1.0 / (1.0 + TAU * hz.min(sample_rate * 0.4) / sample_rate);
        self.high_pass.iter_mut().fold(x, |x, (last_in, last_out)| {
            *last_out = a * (*last_out + x - *last_in);
            *last_in = x;
            *last_out
        })
    }

    fn cut_highs(&mut self, x: f32, hz: f32, sample_rate: f32) -> f32 {
        self.low_pass += (1.0 - (-TAU * hz / sample_rate).exp()) * (x - self.low_pass);
        self.low_pass
    }
}

/// What the three have in common: hits, noise and their parameters.
struct Kit {
    sample_rate: f32,
    hits: [Hit; HITS],
    noise: u32,
    params: &'static [ParamSpec],
    values: [f32; 4],
}

impl Kit {
    fn new(sample_rate: f32, params: &'static [ParamSpec]) -> Self {
        let mut values = [0.0; 4];
        for (value, spec) in values.iter_mut().zip(params) {
            *value = spec.default_value;
        }
        Self { sample_rate: sample_rate.max(8000.0), hits: [Hit::default(); HITS], noise: 0x51F1_5EED, params, values }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.hits = [Hit::default(); HITS];
    }

    fn get(&self, id: u32) -> f32 {
        self.values.get(id as usize).copied().unwrap_or(0.0)
    }

    fn set(&mut self, id: u32, value: f32) {
        if let Some(spec) = self.params.iter().find(|p| p.id == id) {
            self.values[id as usize] = value.clamp(spec.min, spec.max);
        }
    }

    fn event(&mut self, ev: &DspfEvent) {
        match ev.kind {
            DspfEventKind::NoteOn => {
                // A free place, or that of the oldest hit.
                let at = (0..HITS)
                    .max_by(|a, b| {
                        let rank = |i: &usize| if self.hits[*i].active { self.hits[*i].age } else { f32::MAX };
                        rank(a).total_cmp(&rank(b))
                    })
                    .unwrap_or(0);
                let pitch = ((ev.note as f32 - 60.0) / 12.0).exp2();
                self.hits[at] = Hit { active: true, velocity: ev.velocity.clamp(0.05, 1.0), pitch, ..Hit::default() };
            }
            DspfEventKind::AllNotesOff => self.hits = [Hit::default(); HITS],
            DspfEventKind::ParamChange => self.set(ev.param_id, ev.param_value),
            // Drums ring out by themselves.
            DspfEventKind::NoteOff => {}
        }
    }

    /// Renders every hit with `voice`, which gives a sample and how loud the hit still is.
    fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[DspfEvent], voice: impl Fn(&mut Hit, f32, f32, &[f32; 4]) -> (f32, f32)) {
        let mut next = 0;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            while let Some(ev) = events.get(next).filter(|e| e.sample_offset as usize <= i) {
                self.event(ev);
                next += 1;
            }
            self.noise ^= self.noise << 13;
            self.noise ^= self.noise >> 17;
            self.noise ^= self.noise << 5;
            let noise = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
            for hit in self.hits.iter_mut().filter(|h| h.active) {
                let (sample, level) = voice(hit, noise, self.sample_rate, &self.values);
                hit.age += 1.0 / self.sample_rate;
                if level < SILENCE {
                    hit.active = false;
                    continue;
                }
                let sample = sample * hit.velocity;
                *l += sample;
                *r += sample;
            }
        }
    }
}

/// Gone (-60 dB) after `seconds`.
fn fade(age: f32, seconds: f32) -> f32 {
    (-6.9 * age / seconds.max(0.001)).exp()
}

macro_rules! kit_plugin {
    ($name:ident, $id:expr, $label:literal, $params:ident, $voice:path) => {
        pub struct $name(Kit);

        impl DspfPlugin for $name {
            fn metadata() -> PluginMetadata {
                PluginMetadata {
                    id: $id.into(),
                    name: $label.into(),
                    vendor: "Ghostnote".into(),
                    version: "0.1.0".into(),
                    category: DspfCategory::Instrument,
                }
            }
            fn create(sample_rate: f32) -> Self {
                Self(Kit::new(sample_rate, $params))
            }
            fn reset(&mut self, sample_rate: f32) {
                self.0.reset(sample_rate);
            }
            fn params(&self) -> &[ParamSpec] {
                $params
            }
            fn get_param(&self, id: u32) -> f32 {
                self.0.get(id)
            }
            fn set_param(&mut self, id: u32, value: f32) {
                self.0.set(id, value);
            }
            fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[DspfEvent], _host: &DspfHostInfo) {
                self.0.process(left, right, events, $voice);
            }
        }
    };
}

// The ids and the order of the choices are saved in projects: add to them, never change them.

const TOM_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Pitch", "Hz", 50.0, 320.0, 130.0),
    ParamSpec::new(1, "Bend", "%", 0.0, 100.0, 35.0),
    ParamSpec::new(2, "Decay", "ms", 80.0, 1500.0, 550.0),
    ParamSpec::new(3, "Attack", "%", 0.0, 100.0, 35.0),
];
kit_plugin!(TomSynth, TOM_ID, "Studio Tom", TOM_PARAMS, tom);

fn tom(hit: &mut Hit, noise: f32, sr: f32, &[pitch, bend, decay, attack]: &[f32; 4]) -> (f32, f32) {
    let level = fade(hit.age, decay * 0.001);
    let hz = pitch * hit.pitch * (1.0 + bend * 0.01 * (-hit.age / 0.035).exp());
    let body = hit.turn(0, hz, sr).sin();
    // The second mode of a drum skin, gone sooner.
    let skin = hit.turn(1, hz * 1.59, sr).sin() * fade(hit.age, decay * 0.0004) * 0.35;
    let stick = hit.cut_highs(noise, 3_500.0, sr) * fade(hit.age, 0.03) * attack * 0.014;
    ((body * level + skin + stick) * 0.62, level)
}

const CYMBAL_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Decay", "ms", 150.0, 6000.0, 2400.0),
    ParamSpec::new(1, "Tone", "%", 0.0, 100.0, 60.0),
    ParamSpec::new(2, "Bell", "%", 0.0, 100.0, 10.0),
    ParamSpec::new(3, "Wash", "%", 0.0, 100.0, 80.0),
];
kit_plugin!(CymbalSynth, CYMBAL_ID, "Studio Cymbal", CYMBAL_PARAMS, cymbal);

fn cymbal(hit: &mut Hit, noise: f32, sr: f32, &[decay, tone, bell, wash]: &[f32; 4]) -> (f32, f32) {
    const METAL: [f32; 4] = [1_047.0, 1_553.0, 2_213.0, 3_181.0];
    let (decay, tone, bell, wash) = (decay * 0.001, tone * 0.01, bell * 0.01, wash * 0.01);
    let level = fade(hit.age, decay);
    let mut metal = 0.0;
    for (i, hz) in METAL.iter().enumerate() {
        metal += if hit.turn(i, hz * hit.pitch * (0.8 + tone * 0.5), sr) < PI { 0.25 } else { -0.25 };
    }
    // Loud and full where the stick lands, then a thinner ring.
    let wide = noise * (0.35 + 0.65 * wash) + metal * 0.7;
    let thin = hit.cut_lows(wide, 2_500.0 + tone * 4_500.0, sr);
    let ring = thin * (level * (0.25 + 0.45 * wash) + fade(hit.age, 0.12) * 0.5);
    let ping = (hit.turn(4, 830.0 * hit.pitch, sr).sin() + 0.6 * hit.turn(5, 1_237.0 * hit.pitch, sr).sin()) * fade(hit.age, decay * 0.7) * bell * 0.3;
    (ring * 0.7 + ping, level)
}

/// What the percussion instrument can be, in the order of its first parameter.
pub const PERCUSSION_SOUNDS: &str = "Rimshot|Cowbell|Wood block|Shaker|Tambourine|Conga|Triangle";
const PERCUSSION_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Sound", PERCUSSION_SOUNDS, 0.0, 6.0, 1.0),
    ParamSpec::new(1, "Tune", "st", -12.0, 12.0, 0.0),
    ParamSpec::new(2, "Length", "%", 25.0, 300.0, 100.0),
    ParamSpec::new(3, "Tone", "%", 0.0, 100.0, 50.0),
];
kit_plugin!(PercussionSynth, PERCUSSION_ID, "Percussion", PERCUSSION_PARAMS, percussion);

fn percussion(hit: &mut Hit, noise: f32, sr: f32, &[sound, tune, length, tone]: &[f32; 4]) -> (f32, f32) {
    let pitch = hit.pitch * (tune / 12.0).exp2();
    let (length, bright) = (length * 0.01, 0.5 + tone * 0.01);
    let age = hit.age;
    match sound.round() as u32 {
        0 => {
            let level = fade(age, 0.09 * length);
            let wood = hit.turn(0, 1_720.0 * pitch, sr).sin() * 0.6 + hit.turn(1, 520.0 * pitch, sr).sin() * 0.7;
            let snap = hit.cut_lows(noise, 1_800.0 * bright, sr) * fade(age, 0.02) * 0.6 * bright;
            ((wood * level + snap) * 0.5, level)
        }
        1 => {
            let level = fade(age, 0.55 * length);
            let square = |phase: f32| if phase < PI { 1.0 } else { -1.0 };
            let raw = square(hit.turn(0, 540.0 * pitch, sr)) + square(hit.turn(1, 800.0 * pitch, sr));
            let thin = hit.cut_lows(raw, 500.0, sr);
            let body = hit.cut_highs(thin, 3_200.0 * bright, sr);
            (body * (level * 0.55 + fade(age, 0.06) * 0.45) * 0.42, level)
        }
        2 => {
            let level = fade(age, 0.11 * length);
            let wood = hit.turn(0, 1_050.0 * pitch, sr).sin() + hit.turn(1, 2_580.0 * pitch, sr).sin() * 0.45 * bright * fade(age, 0.03);
            (wood * level * 0.5, level)
        }
        3 => {
            // Beads take a moment to reach the wall.
            let swell = (age / 0.018).min(1.0);
            let level = fade(age, 0.17 * length);
            (hit.cut_lows(noise, 4_200.0 * bright * pitch.powf(0.3), sr) * swell * level * 1.1, level)
        }
        4 => {
            let level = fade(age, 0.4 * length);
            let mut jingle = 0.0;
            for (i, hz) in [5_210.0, 6_340.0, 7_930.0, 9_170.0].iter().enumerate() {
                jingle += hit.turn(i, hz * pitch, sr).sin() * 0.2;
            }
            let rattle = hit.cut_lows(noise, 5_200.0 * bright, sr) * 0.7;
            ((jingle + rattle) * (level * 0.6 + fade(age, 0.05) * 0.5) * 0.7, level)
        }
        5 => {
            let level = fade(age, 0.42 * length);
            let hz = 205.0 * pitch * (1.0 + 0.12 * (-age / 0.02).exp());
            let skin = hit.turn(0, hz, sr).sin() + hit.turn(1, hz * 2.14, sr).sin() * 0.3 * fade(age, 0.09);
            let slap = hit.cut_highs(noise, 2_600.0 * bright, sr) * fade(age, 0.018) * 0.8 * bright;
            ((skin * level + slap) * 0.55, level)
        }
        _ => {
            let level = fade(age, 2.2 * length);
            let mut ring = 0.0;
            for (i, (hz, amount)) in [(1_310.0, 0.12), (3_470.0, 0.4), (5_090.0, 0.3), (7_760.0, 0.22 * bright)].into_iter().enumerate() {
                ring += hit.turn(i, hz * pitch, sr).sin() * amount;
            }
            (ring * level * 0.5, level)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(plugin: &mut impl DspfPlugin, events: &[DspfEvent], sr: f32, seconds: f32) -> Vec<f32> {
        let host = DspfHostInfo { sample_rate: sr, bpm: 120.0, is_playing: true };
        let n = (sr * seconds) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        plugin.process(&mut l, &mut r, events, &host);
        assert_eq!(l, r);
        l
    }
    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |a, s| {
            assert!(s.is_finite());
            a.max(s.abs())
        })
    }

    /// Loud enough, never clipping by itself, and it ends.
    fn check(plugin: &mut impl DspfPlugin, what: &str) {
        for sr in [44_100.0, 96_000.0] {
            plugin.reset(sr);
            for note in [40, 60, 80] {
                let out = render(plugin, &[DspfEvent::note_on(0, note, 1.0)], sr, 9.0);
                let p = peak(&out);
                println!("{what} note {note} at {sr}: peak {p:.2}");
                assert!((0.15..=0.99).contains(&p), "{what} note {note} at {sr}: peak {p}");
                assert_eq!(peak(&out[out.len() - 1_000..]), 0.0, "{what} rings forever");
            }
        }
    }

    #[test]
    fn every_drum_is_loud_enough_and_ends() {
        check(&mut TomSynth::create(44_100.0), "tom");
        check(&mut CymbalSynth::create(44_100.0), "cymbal");
        for (i, name) in PERCUSSION_SOUNDS.split('|').enumerate() {
            let mut p = PercussionSynth::create(44_100.0);
            p.set_param(0, i as f32);
            check(&mut p, name);
        }
    }

    #[test]
    fn a_tom_follows_the_note() {
        let mut tom = TomSynth::create(48_000.0);
        tom.set_param(1, 0.0);
        tom.set_param(3, 0.0);
        let mut crossings = |note| {
            tom.reset(48_000.0);
            let out = render(&mut tom, &[DspfEvent::note_on(0, note, 1.0)], 48_000.0, 0.5);
            // After the second mode is gone.
            out[12_000..].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32
        };
        let (low, high) = (crossings(60), crossings(72));
        assert!((low - 130.0 * 0.25).abs() < 2.0, "{low}");
        assert!((high / low - 2.0).abs() < 0.1, "{low} {high}");
    }

    #[test]
    fn a_hit_rings_on_under_the_next() {
        let mut cymbal = CymbalSynth::create(48_000.0);
        let hits: Vec<_> = (0..20).map(|i| DspfEvent::note_on(i * 2_400, 60, 1.0)).collect();
        render(&mut cymbal, &hits, 48_000.0, 1.0);
        assert!(cymbal.0.hits.iter().all(|h| h.active));
        render(&mut cymbal, &[DspfEvent::all_notes_off(0)], 48_000.0, 0.01);
        assert!(cymbal.0.hits.iter().all(|h| !h.active));
    }
}
