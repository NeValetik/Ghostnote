//! Sounds that come with the plugin. A preset lists what differs from the defaults.

use crate::dsp::model::index_of;
use crate::params::{P, P::*, PARAMS, Values};

pub struct Preset {
    pub name: &'static str,
    pub group: &'static str,
    instrument: &'static str,
    set: &'static [(P, f32)],
}

pub const GROUPS: [&str; 4] = ["Strings", "Winds and brass", "Percussion and keys", "Together"];

const SHORT: f32 = 1.0;
const ACCENT: f32 = 2.0;
const SWELL: f32 = 3.0;
const TREMOLO: f32 = 4.0;
const PIZZICATO: f32 = 5.0;
const MUTED: f32 = 6.0;
const LEGATO: f32 = 1.0;

const fn preset(name: &'static str, group: usize, instrument: &'static str, set: &'static [(P, f32)]) -> Preset {
    Preset { name, group: GROUPS[group], instrument, set }
}

pub static PRESETS: [Preset; 36] = [
    preset("Violins", 0, "Violins", &[]),
    preset("Warm Cellos", 0, "Cellos", &[(High, -3.0), (Attack, 130.0)]),
    preset("Spiccato Strings", 0, "Full Strings", &[(Articulation, SHORT), (Attack, 60.0), (Release, 70.0)]),
    preset("Pizzicato", 0, "Full Strings", &[(Articulation, PIZZICATO)]),
    preset("Tremolo Tension", 0, "Full Strings", &[(Articulation, TREMOLO), (Looseness, 0.7)]),
    preset("Muted Violins", 0, "Violins", &[(Articulation, MUTED), (Attack, 150.0), (ReverbMix, 0.45)]),
    preset("Violin Solo", 0, "Solo Violin", &[(Mode, LEGATO), (Glide, 55.0), (Distance, 0.2)]),
    preset("Cello Solo", 0, "Solo Cello", &[(Mode, LEGATO), (Glide, 65.0), (Distance, 0.2)]),
    preset("Bass Section", 0, "Double Basses", &[]),
    preset("Flute Solo", 1, "Flute", &[(Mode, LEGATO), (Glide, 25.0), (Distance, 0.25)]),
    preset("Oboe Solo", 1, "Oboe", &[(Mode, LEGATO), (Glide, 25.0), (Distance, 0.25)]),
    preset("Clarinet Solo", 1, "Clarinet", &[(Mode, LEGATO), (Glide, 25.0), (Distance, 0.25)]),
    preset("Bassoon Staccato", 1, "Bassoon", &[(Articulation, SHORT)]),
    preset("Trumpet Solo", 1, "Trumpet", &[(Mode, LEGATO), (Glide, 20.0), (Vibrato, 140.0), (Distance, 0.3)]),
    preset("Trumpet with Mute", 1, "Trumpet", &[(Articulation, MUTED)]),
    preset("Noble Horns", 1, "Horns", &[(Attack, 125.0), (Release, 140.0), (ReverbMix, 0.5)]),
    preset("Heavy Brass", 1, "Full Brass", &[(Articulation, ACCENT), (Dynamics, 0.65), (Low, 2.0)]),
    preset("Brass Swell", 1, "Full Brass", &[(Articulation, SWELL), (Release, 150.0)]),
    preset("Timpani", 2, "Timpani", &[]),
    preset("Timpani Roll", 2, "Timpani", &[(Articulation, SWELL), (TremoloRate, 15.0), (Hardness, 0.35)]),
    preset("Cymbal Swell", 2, "Suspended Cymbal", &[(Articulation, SWELL), (TremoloRate, 17.0), (Hardness, 0.4)]),
    preset("Cinematic Drum", 2, "Bass Drum", &[(Ring, 170.0), (Low, 4.0), (ReverbMix, 0.6), (ReverbSize, 0.8)]),
    preset("Snare Roll", 2, "Snare Drum", &[(Articulation, TREMOLO), (TremoloRate, 22.0)]),
    preset("Marimba", 2, "Marimba", &[(Distance, 0.3)]),
    preset("Vibraphone", 2, "Vibraphone", &[(Distance, 0.3)]),
    preset("Glockenspiel", 2, "Glockenspiel", &[]),
    preset("Harp", 2, "Harp", &[(Distance, 0.3)]),
    preset("Celesta", 2, "Celesta", &[(ReverbMix, 0.45)]),
    preset("Concert Grand", 2, "Piano", &[(Distance, 0.15), (Seating, 0.2), (ReverbMix, 0.25)]),
    preset("Full Strings", 3, "Full Strings", &[]),
    preset("Woodwind Choir", 3, "Full Winds", &[]),
    preset("Brass Section", 3, "Full Brass", &[]),
    preset("Tutti", 3, "Tutti", &[(Dynamics, 0.6)]),
    preset("Orchestral Hits", 3, "Tutti", &[(Articulation, SHORT), (Dynamics, 0.8), (Attack, 50.0), (ReverbMix, 0.5)]),
    preset("Women's Choir", 3, "Choir Women", &[(ReverbMix, 0.5), (ReverbSize, 0.75)]),
    preset("Cathedral Organ", 3, "Organ", &[(ReverbMix, 0.6), (ReverbSize, 0.95)]),
];

impl Preset {
    /// Every parameter's normalized value in this preset. Volume, tuning and key switches belong to
    /// the song, not the sound, so they are left out (`None`).
    pub fn values(&self) -> impl Iterator<Item = (usize, Option<f32>)> + '_ {
        let instrument = index_of(self.instrument) as f32;
        PARAMS.iter().enumerate().map(move |(i, p)| {
            if [Volume as usize, Tune as usize, Keyswitches as usize].contains(&i) {
                return (i, None);
            }
            if i == Instrument as usize {
                return (i, Some(p.normalized(instrument)));
            }
            let plain = self.set.iter().find(|(id, _)| *id as usize == i).map_or(p.default, |(_, v)| *v);
            (i, Some(p.normalized(plain)))
        })
    }

    pub fn apply(&self, values: &Values) {
        for (i, v) in self.values() {
            if let Some(v) = v {
                values.set(i, v);
            }
        }
    }

    /// Whether `values` still hold this preset, untouched.
    pub fn matches(&self, values: &Values) -> bool {
        self.values().all(|(i, v)| v.is_none_or(|v| (v - values.get(i)).abs() < 1e-3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::model::MODELS;

    #[test]
    fn presets_are_distinct_and_in_range() {
        for (i, p) in PRESETS.iter().enumerate() {
            assert_eq!(MODELS[index_of(p.instrument)].name, p.instrument, "{}", p.name);
            for (id, plain) in p.set {
                let param = &PARAMS[*id as usize];
                assert!((param.plain(param.normalized(*plain)) - plain).abs() < 0.01 * plain.abs().max(1.0), "{}: {}", p.name, param.name);
            }
            let values = Values::default();
            p.apply(&values);
            let matching: Vec<_> = PRESETS.iter().enumerate().filter(|(_, q)| q.matches(&values)).map(|(k, _)| k).collect();
            assert_eq!(matching, [i], "{}", p.name);
        }
    }
}
