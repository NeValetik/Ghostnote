//! The plugin's parameters: ids, ranges and how values are written out.
//!
//! Ids are saved in projects, so never renumber them: only add new ones at the end.

use crate::dsp::model::MODELS;

#[path = "param.rs"]
mod param;
pub use param::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum P {
    Instrument,
    Articulation,
    Dynamics,
    Velocity,
    Attack,
    Release,
    Vibrato,
    VibratoRate,
    Noise,
    Looseness,
    Mode,
    Glide,
    TremoloRate,
    Hardness,
    Ring,
    Keyswitches,
    Seating,
    Distance,
    ReverbMix,
    ReverbSize,
    Low,
    High,
    Tune,
    Volume,
}

pub const COUNT: usize = P::Volume as usize + 1;

const INSTRUMENTS: [&str; MODELS.len()] = {
    let mut names = [""; MODELS.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = MODELS[i].name;
        i += 1;
    }
    names
};

/// In the order of [`crate::dsp::voice::ARTICULATIONS`].
pub const ARTICULATION_NAMES: [&str; 7] = ["Long", "Short", "Accent", "Swell", "Tremolo", "Pizzicato", "Muted"];

const fn scaled(name: &'static str, label: &'static str, range: Range) -> Param {
    Param { name, label, unit: "%", range, default: 100.0 }
}

pub static PARAMS: [Param; COUNT] = [
    choice("Instrument", "Instrument", &INSTRUMENTS, 0.0),
    choice("Articulation", "Articulation", &ARTICULATION_NAMES, 0.0),
    pct("Dynamics", "Dynamics", 0.5),
    pct("Velocity", "Velocity", 1.0),
    scaled("Attack", "Attack", Range::Log(25.0, 400.0)),
    scaled("Release", "Release", Range::Log(25.0, 400.0)),
    scaled("Vibrato", "Vibrato", Range::Linear(0.0, 200.0)),
    scaled("Vibrato Rate", "Rate", Range::Linear(50.0, 150.0)),
    scaled("Breath and Bow Noise", "Breath", Range::Linear(0.0, 200.0)),
    pct("Looseness", "Looseness", 0.5),
    choice("Play Mode", "Mode", &["Chords", "Legato"], 0.0),
    Param { name: "Glide", label: "Glide", unit: "ms", range: Range::Linear(5.0, 400.0), default: 45.0 },
    Param { name: "Tremolo Rate", label: "Tremolo", unit: "Hz", range: Range::Linear(4.0, 24.0), default: 13.0 },
    pct("Mallet Hardness", "Mallet", 0.5),
    scaled("Ring", "Ring", Range::Log(20.0, 300.0)),
    choice("Keyswitches", "Key switch", &["Off", "On"], 1.0),
    pct("Seating", "Seating", 0.8),
    pct("Distance", "Distance", 0.5),
    pct("Reverb Mix", "Hall", 0.35),
    pct("Reverb Size", "Size", 0.62),
    Param { name: "Low", label: "Low", unit: "dB", range: Range::Linear(-12.0, 12.0), default: 0.0 },
    Param { name: "High", label: "High", unit: "dB", range: Range::Linear(-12.0, 12.0), default: 0.0 },
    Param { name: "Tune", label: "Fine tune", unit: "ct", range: Range::Linear(-100.0, 100.0), default: 0.0 },
    Param { name: "Volume", label: "Volume", unit: "dB", range: Range::Linear(-36.0, 12.0), default: 0.0 },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_survive_the_trip_to_normalized_and_text() {
        for p in &PARAMS {
            assert!((p.plain(p.default_normalized()) - p.default).abs() < 1e-3 * p.default.abs().max(1.0), "{}", p.name);
            for i in 0..=10 {
                let n = p.normalized(p.plain(i as f32 / 10.0));
                let back = p.parse(&p.text(n)).unwrap_or_else(|| panic!("{}: {}", p.name, p.text(n)));
                assert!((back - n).abs() < 0.02, "{}: {n} became {back}", p.name);
            }
        }
    }

    #[test]
    fn table_order_matches_the_ids() {
        for (p, name) in [
            (P::Instrument, "Instrument"), (P::Dynamics, "Dynamics"), (P::Vibrato, "Vibrato"), (P::Mode, "Play Mode"),
            (P::Ring, "Ring"), (P::Distance, "Distance"), (P::High, "High"), (P::Volume, "Volume"),
        ] {
            assert_eq!(PARAMS[p as usize].name, name);
        }
    }
}
