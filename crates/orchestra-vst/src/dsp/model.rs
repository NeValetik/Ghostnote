//! The instruments: what they are made of, as numbers.
//!
//! Resonances are those measured on real instruments (a violin's body near 280, 460 and 2500 Hz, a
//! trumpet's bell near 1200 Hz, a bassoon's 500 Hz), rounded. Projects save an instrument by its place in
//! [`MODELS`], so never reorder them: only add new ones at the end.

use super::util::{db, midi_hz};

/// Most partials a sound has. Enough for a double bass to reach 4 kHz.
pub const PARTIALS: usize = 96;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    Strings,
    Woodwinds,
    Brass,
    Percussion,
    Keys,
    Ensembles,
}

pub const FAMILIES: [(Family, &str); 6] = [
    (Family::Strings, "Strings"),
    (Family::Woodwinds, "Woodwinds"),
    (Family::Brass, "Brass"),
    (Family::Percussion, "Percussion"),
    (Family::Keys, "Harp, keys & choir"),
    (Family::Ensembles, "Ensembles"),
];

/// A resonance: where, how wide in octaves, how strong in dB.
pub type Formant = (f32, f32, f32);

/// How a held note is made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Bow,
    Lips,
    /// Reeds and air jets.
    Breath,
    Voice,
    Pipe,
}

pub struct Held {
    pub by: By,
    pub players: usize,
    /// Partial `k` starts at `k^-slope`.
    pub slope: f32,
    /// Above this frequency partials get weaker, played softly and loudly.
    pub corner: (f32, f32),
    /// How fast, in units of 6 dB per octave.
    pub steep: f32,
    pub formants: &'static [Formant],
    /// Level of the even partials, in dB: a clarinet lacks the low ones.
    pub even: f32,
    /// In milliseconds.
    pub attack: f32,
    pub release: f32,
    /// Breath or bow noise: level in dB below the tone, centre, and width as a filter's Q.
    pub noise: (f32, f32, f32),
    /// Vibrato in cents and Hz.
    pub vibrato: (f32, f32),
    /// Cents below the note at which it is approached.
    pub scoop: f32,
}

#[derive(Clone, Copy)]
pub enum Ring {
    /// A string: partials nearly harmonic, stretched by stiffness, plucked or struck at a point.
    String { stiffness: f32, point: f32 },
    /// `(ratio, level, decay)` of each mode, decay relative to the first.
    Modes(&'static [(f32, f32, f32)]),
    /// Modes too many to name, spread between two frequencies in Hz: cymbals.
    Cloud { count: usize, from: f32, to: f32 },
}

pub struct Struck {
    pub ring: Ring,
    pub slope: f32,
    pub corner: (f32, f32),
    pub formants: &'static [Formant],
    /// Seconds until middle C is 60 dB down.
    pub decay: f32,
    /// How much faster it dies away an octave higher: 1 is twice as fast.
    pub track: f32,
    /// Partials above this frequency die sooner.
    pub damping: f32,
    /// The blow itself: level in dB, centre in Hz, Q, and decay in seconds.
    pub blow: (f32, f32, f32, f32),
    /// Milliseconds until a released key is silent; `None` rings on.
    pub damper: Option<f32>,
    /// The note a drum without a pitch sounds at when middle C is played.
    pub fixed: Option<f32>,
    /// Seconds the high partials take to build up: a gong opens slowly.
    pub bloom: f32,
}

pub enum Sound {
    Held(Held),
    Struck(Struck),
    /// Other instruments, by the note played.
    Zones(fn(u8) -> Layers),
}

/// Up to three instruments for one note: model, note to play, level.
pub type Layers = [Option<(usize, u8, f32)>; 3];

pub struct Model {
    pub name: &'static str,
    pub family: Family,
    /// The notes the instrument has.
    pub range: (u8, u8),
    /// Where it sits: left to right `-1..=1`, and front to back `0..=1`.
    pub seat: (f32, f32),
    /// Level in dB, to sit well beside the others.
    pub level: f32,
    pub sound: Sound,
}

impl Model {
    pub fn is_held(&self) -> bool {
        matches!(self.sound, Sound::Held(_))
    }

    pub fn is_bowed(&self) -> bool {
        matches!(&self.sound, Sound::Held(h) if h.by == By::Bow)
    }
}

const VIOLIN: &[Formant] = &[(280.0, 0.35, 5.0), (470.0, 0.4, 6.0), (1000.0, 0.5, 2.0), (2600.0, 0.8, 8.0)];
const VIOLA: &[Formant] = &[(230.0, 0.35, 6.0), (400.0, 0.4, 5.0), (850.0, 0.5, 4.0), (1900.0, 0.8, 5.0)];
const CELLO: &[Formant] = &[(105.0, 0.4, 5.0), (190.0, 0.4, 6.0), (600.0, 0.6, 5.0), (1700.0, 0.8, 5.0)];
const BASS: &[Formant] = &[(65.0, 0.4, 5.0), (120.0, 0.4, 6.0), (340.0, 0.6, 4.0), (900.0, 0.8, 4.0)];

const fn bowed(players: usize, corner: (f32, f32), formants: &'static [Formant], attack: f32, noise_hz: f32) -> Held {
    Held {
        by: By::Bow,
        players,
        slope: 1.0,
        corner,
        steep: 2.0,
        formants,
        even: 0.0,
        attack,
        release: if players > 1 { 260.0 } else { 160.0 },
        noise: (-33.0, noise_hz, 0.6),
        vibrato: if players > 1 { (12.0, 5.4) } else { (17.0, 5.7) },
        scoop: 0.0,
    }
}

const fn wind(slope: f32, corner: (f32, f32), steep: f32, formants: &'static [Formant], attack: f32, noise: (f32, f32, f32), vibrato: (f32, f32)) -> Held {
    Held { by: By::Breath, players: 1, slope, corner, steep, formants, even: 0.0, attack, release: 110.0, noise, vibrato, scoop: 0.0 }
}

const fn reed_odd(corner: (f32, f32), formants: &'static [Formant], attack: f32) -> Held {
    Held { even: -22.0, ..wind(0.9, corner, 2.2, formants, attack, (-42.0, 2500.0, 0.6), (0.0, 5.0)) }
}

const fn brass(players: usize, corner: (f32, f32), formants: &'static [Formant], attack: f32) -> Held {
    Held {
        by: By::Lips,
        players,
        slope: 0.45,
        corner,
        steep: 2.6,
        formants,
        even: 0.0,
        attack,
        release: if players > 1 { 190.0 } else { 130.0 },
        noise: (-44.0, 1200.0, 0.5),
        vibrato: (4.0, 5.0),
        scoop: 22.0,
    }
}

const TRUMPET: &[Formant] = &[(1250.0, 0.9, 6.0), (2600.0, 0.6, 3.0)];
const HORN: &[Formant] = &[(400.0, 0.8, 6.0), (800.0, 0.5, 2.0)];
const TROMBONE: &[Formant] = &[(560.0, 0.8, 6.0), (1500.0, 0.7, 3.0)];
const TUBA: &[Formant] = &[(240.0, 0.8, 5.0), (500.0, 0.6, 2.0)];

/// Bars tuned the way the instrument makers do, with the blow of a mallet.
const fn bar(modes: &'static [(f32, f32, f32)], corner: (f32, f32), decay: f32, blow: (f32, f32, f32, f32), damper: Option<f32>) -> Struck {
    Struck { ring: Ring::Modes(modes), slope: 0.0, corner, formants: &[], decay, track: 0.8, damping: 9000.0, blow, damper, fixed: None, bloom: 0.0 }
}

const fn drum(modes: &'static [(f32, f32, f32)], corner: (f32, f32), decay: f32, blow: (f32, f32, f32, f32), fixed: f32) -> Struck {
    Struck { ring: Ring::Modes(modes), slope: 0.0, corner, formants: &[], decay, track: 0.2, damping: 3000.0, blow, damper: None, fixed: Some(fixed), bloom: 0.0 }
}

const fn cymbal(count: usize, from: f32, to: f32, slope: f32, decay: f32, blow: (f32, f32, f32, f32), bloom: f32) -> Struck {
    Struck {
        ring: Ring::Cloud { count, from, to },
        slope,
        corner: (4000.0, 14000.0),
        formants: &[],
        decay,
        track: 0.0,
        damping: 7000.0,
        blow,
        damper: None,
        fixed: Some(60.0),
        bloom,
    }
}

const fn string(stiffness: f32, point: f32, corner: (f32, f32), formants: &'static [Formant], decay: f32, damper: Option<f32>, blow: (f32, f32, f32, f32)) -> Struck {
    Struck {
        ring: Ring::String { stiffness, point },
        slope: 1.0,
        corner,
        formants,
        decay,
        track: 0.6,
        damping: 1800.0,
        blow,
        damper,
        fixed: None,
        bloom: 0.0,
    }
}

/// A finger pulling a bowed instrument's string.
const fn plucked(decay: f32, corner: (f32, f32), formants: &'static [Formant]) -> Struck {
    Struck { damping: 700.0, ..string(0.0001, 0.21, corner, formants, decay, Some(120.0), (-26.0, 900.0, 0.7, 0.03)) }
}

/// What a bowed instrument does when it is plucked.
pub static PIZZICATO: [Struck; 4] = [
    plucked(0.8, (1500.0, 4200.0), VIOLIN),
    plucked(1.0, (1200.0, 3400.0), VIOLA),
    plucked(1.4, (900.0, 2600.0), CELLO),
    plucked(1.7, (600.0, 1700.0), BASS),
];

/// Which of [`PIZZICATO`] belongs to a bowed instrument, by its lowest note.
pub fn pizzicato(m: &Model) -> usize {
    match m.range.0 {
        55.. => 0,
        48.. => 1,
        36.. => 2,
        _ => 3,
    }
}

const TIMPANI: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.0), (1.5, 0.75, 0.8), (1.99, 0.5, 0.6), (2.44, 0.32, 0.45), (2.9, 0.2, 0.35), (0.63, 0.4, 0.12), (3.4, 0.1, 0.25)];
const DRUM: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.0), (1.59, 0.6, 0.6), (2.14, 0.4, 0.45), (2.3, 0.3, 0.4), (2.65, 0.25, 0.35), (2.92, 0.2, 0.3), (3.5, 0.12, 0.25)];
const TRIANGLE: &[(f32, f32, f32)] = &[(1.0, 0.35, 1.0), (1.63, 0.8, 0.95), (2.47, 0.7, 0.9), (3.41, 1.0, 0.8), (4.6, 0.6, 0.7), (5.77, 0.5, 0.6), (7.1, 0.35, 0.5)];
const XYLOPHONE: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.0), (3.0, 0.45, 0.45), (6.1, 0.22, 0.25), (9.9, 0.1, 0.15)];
const MARIMBA: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.0), (4.0, 0.22, 0.3), (9.2, 0.07, 0.15)];
const VIBRAPHONE: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.0), (4.0, 0.25, 0.35), (10.1, 0.06, 0.12)];
const GLOCKENSPIEL: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.0), (2.76, 0.35, 0.5), (5.4, 0.2, 0.3), (8.93, 0.08, 0.2)];
const BELLS: &[(f32, f32, f32)] = &[(0.5, 0.25, 0.9), (1.0, 0.8, 1.0), (1.51, 0.55, 0.85), (2.0, 1.0, 0.9), (2.59, 0.7, 0.7), (3.24, 0.45, 0.55), (3.95, 0.3, 0.45), (4.72, 0.2, 0.35)];
const CELESTA: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.0), (2.02, 0.12, 0.6), (4.05, 0.16, 0.35), (8.9, 0.04, 0.2)];

const fn model(name: &'static str, family: Family, range: (u8, u8), seat: (f32, f32), level: f32, sound: Sound) -> Model {
    Model { name, family, range, seat, level, sound }
}

use Family::*;
use Sound::{Held as H, Struck as S, Zones as Z};

pub static MODELS: [Model; 50] = [
    // Strings
    model("Violins", Strings, (55, 100), (-0.6, 0.15), 0.0, H(bowed(6, (1500.0, 5200.0), VIOLIN, 130.0, 3200.0))),
    model("Violas", Strings, (48, 91), (0.2, 0.25), 0.0, H(bowed(5, (1200.0, 4200.0), VIOLA, 140.0, 2600.0))),
    model("Cellos", Strings, (36, 81), (0.5, 0.2), 0.5, H(bowed(5, (900.0, 3400.0), CELLO, 150.0, 1900.0))),
    model("Double Basses", Strings, (24, 67), (0.8, 0.35), 1.5, H(bowed(4, (600.0, 2200.0), BASS, 170.0, 1200.0))),
    model("Solo Violin", Strings, (55, 103), (-0.3, 0.05), -1.0, H(bowed(1, (1700.0, 6000.0), VIOLIN, 75.0, 3400.0))),
    model("Solo Viola", Strings, (48, 93), (0.1, 0.08), -1.0, H(bowed(1, (1300.0, 4600.0), VIOLA, 80.0, 2700.0))),
    model("Solo Cello", Strings, (36, 84), (0.3, 0.06), -0.5, H(bowed(1, (1000.0, 3800.0), CELLO, 85.0, 2000.0))),
    model("Solo Bass", Strings, (24, 67), (0.6, 0.2), 1.0, H(bowed(1, (650.0, 2400.0), BASS, 95.0, 1300.0))),
    // Woodwinds
    model("Piccolo", Woodwinds, (74, 108), (-0.35, 0.45), -5.0, H(wind(1.8, (3500.0, 8000.0), 1.5, &[(3200.0, 1.0, 3.0)], 45.0, (-30.0, 5000.0, 0.7), (12.0, 5.6)))),
    model("Flute", Woodwinds, (59, 98), (-0.25, 0.45), -2.0, H(wind(1.3, (1100.0, 3000.0), 2.0, &[(800.0, 1.2, 4.0)], 60.0, (-26.0, 2600.0, 0.5), (14.0, 5.2)))),
    model("Alto Flute", Woodwinds, (55, 91), (-0.2, 0.47), -1.0, H(wind(1.3, (700.0, 2000.0), 2.0, &[(550.0, 1.2, 4.0)], 75.0, (-24.0, 1900.0, 0.5), (14.0, 4.9)))),
    model("Oboe", Woodwinds, (58, 93), (0.1, 0.45), -4.0, H(wind(0.35, (2400.0, 5200.0), 2.4, &[(1150.0, 0.7, 12.0), (3000.0, 0.6, 7.0)], 45.0, (-46.0, 3500.0, 0.6), (10.0, 5.5)))),
    model("English Horn", Woodwinds, (52, 84), (0.18, 0.47), -3.0, H(wind(0.4, (1800.0, 3900.0), 2.4, &[(930.0, 0.7, 11.0), (2300.0, 0.6, 5.0)], 55.0, (-46.0, 2800.0, 0.6), (10.0, 5.2)))),
    model("Clarinet", Woodwinds, (50, 94), (-0.15, 0.55), -2.0, H(reed_odd((1100.0, 3800.0), &[(1600.0, 0.8, 5.0), (3400.0, 0.6, 3.0)], 50.0))),
    model("Bass Clarinet", Woodwinds, (34, 77), (-0.05, 0.57), 0.0, H(reed_odd((700.0, 2600.0), &[(900.0, 0.9, 4.0), (2000.0, 0.7, 3.0)], 65.0))),
    model("Bassoon", Woodwinds, (34, 75), (0.2, 0.55), -1.0, H(wind(0.4, (900.0, 2600.0), 2.4, &[(480.0, 0.6, 11.0), (1150.0, 0.6, 6.0)], 50.0, (-46.0, 1800.0, 0.6), (6.0, 5.0)))),
    model("Contrabassoon", Woodwinds, (22, 58), (0.32, 0.57), 1.0, H(wind(0.4, (550.0, 1700.0), 2.2, &[(260.0, 0.7, 8.0), (700.0, 0.7, 5.0)], 75.0, (-42.0, 1200.0, 0.6), (3.0, 4.6)))),
    // Brass
    model("Trumpet", Brass, (54, 86), (0.25, 0.75), -3.0, H(brass(1, (1100.0, 6500.0), TRUMPET, 35.0))),
    model("Cornet", Brass, (54, 84), (0.2, 0.75), -3.0, H(brass(1, (900.0, 4200.0), &[(1000.0, 0.9, 6.0), (2000.0, 0.6, 2.0)], 45.0))),
    model("French Horn", Brass, (34, 77), (-0.5, 0.7), -1.0, H(brass(1, (480.0, 2600.0), HORN, 60.0))),
    model("Trombone", Brass, (40, 74), (0.5, 0.78), -2.0, H(brass(1, (650.0, 4200.0), TROMBONE, 50.0))),
    model("Bass Trombone", Brass, (28, 67), (0.6, 0.78), -1.0, H(brass(1, (500.0, 3400.0), &[(420.0, 0.8, 6.0), (1200.0, 0.7, 3.0)], 60.0))),
    model("Tuba", Brass, (26, 65), (0.7, 0.8), 0.5, H(brass(1, (380.0, 1700.0), TUBA, 70.0))),
    model("Trumpets", Brass, (54, 86), (0.25, 0.75), -2.0, H(brass(3, (1100.0, 6500.0), TRUMPET, 45.0))),
    model("Horns", Brass, (34, 77), (-0.5, 0.7), 0.0, H(brass(4, (500.0, 2900.0), HORN, 75.0))),
    model("Trombones", Brass, (34, 74), (0.5, 0.78), -1.0, H(brass(3, (650.0, 4200.0), TROMBONE, 60.0))),
    // Percussion
    model("Timpani", Percussion, (36, 60), (-0.1, 0.95), 5.0, S(Struck {
        track: 0.5, damping: 1500.0, ..drum(TIMPANI, (400.0, 1800.0), 1.6, (-20.0, 300.0, 0.7, 0.05), 60.0)
    }.pitched())),
    model("Bass Drum", Percussion, (48, 72), (-0.35, 0.95), 7.0, S(drum(DRUM, (120.0, 500.0), 1.3, (-14.0, 110.0, 0.7, 0.12), 30.0))),
    model("Snare Drum", Percussion, (48, 72), (-0.2, 0.92), 0.0, S(drum(DRUM, (900.0, 3000.0), 0.22, (-1.0, 3800.0, 0.35, 0.24), 54.0))),
    model("Crash Cymbals", Percussion, (48, 72), (0.1, 0.95), 2.0, S(cymbal(80, 340.0, 13000.0, 0.15, 3.6, (-4.0, 7000.0, 0.4, 1.1), 0.02))),
    model("Suspended Cymbal", Percussion, (48, 72), (0.0, 0.95), 1.0, S(cymbal(80, 280.0, 11000.0, 0.35, 5.0, (-14.0, 6000.0, 0.4, 1.6), 0.18))),
    model("Tam-tam", Percussion, (48, 72), (0.3, 0.97), 4.0, S(cymbal(90, 65.0, 5200.0, 0.75, 9.0, (-24.0, 1500.0, 0.4, 2.5), 0.45))),
    model("Triangle", Percussion, (48, 72), (0.2, 0.9), -4.0, S(Struck {
        damping: 20000.0, ..drum(TRIANGLE, (6000.0, 14000.0), 3.2, (-22.0, 7000.0, 0.7, 0.01), 97.0)
    })),
    model("Tambourine", Percussion, (48, 72), (0.15, 0.9), 0.0, S(Struck {
        ring: Ring::Cloud { count: 40, from: 5200.0, to: 14000.0 }, ..cymbal(40, 5200.0, 14000.0, 0.0, 0.35, (-2.0, 8200.0, 0.8, 0.14), 0.0)
    })),
    model("Xylophone", Percussion, (65, 108), (-0.45, 0.88), 1.0, S(bar(XYLOPHONE, (3500.0, 12000.0), 1.0, (-20.0, 2500.0, 0.8, 0.012), None))),
    model("Marimba", Percussion, (36, 96), (-0.5, 0.88), 1.0, S(bar(MARIMBA, (600.0, 4500.0), 1.1, (-26.0, 700.0, 0.8, 0.015), None))),
    model("Vibraphone", Percussion, (53, 89), (-0.55, 0.86), -1.0, S(bar(VIBRAPHONE, (1600.0, 6000.0), 7.0, (-32.0, 1500.0, 0.8, 0.01), Some(180.0)))),
    model("Glockenspiel", Percussion, (79, 108), (-0.4, 0.86), -4.0, S(bar(GLOCKENSPIEL, (6000.0, 16000.0), 9.0, (-28.0, 6000.0, 0.8, 0.006), None))),
    model("Tubular Bells", Percussion, (60, 77), (-0.6, 0.92), -2.0, S(bar(BELLS, (2200.0, 8000.0), 6.5, (-26.0, 3000.0, 0.7, 0.02), None))),
    // Harp, keys and voices
    model("Harp", Keys, (24, 103), (-0.75, 0.4), 1.0, S(string(0.00008, 0.32, (1500.0, 5500.0), &[(220.0, 0.8, 3.0), (450.0, 0.8, 2.0)], 3.6, None, (-34.0, 1500.0, 0.7, 0.012)))),
    model("Piano", Keys, (21, 108), (-0.7, 0.35), 0.0, S(string(0.0004, 0.12, (900.0, 5000.0), &[(180.0, 1.0, 2.0), (1200.0, 1.2, 2.0)], 7.0, Some(170.0), (-30.0, 500.0, 0.6, 0.03)))),
    model("Celesta", Keys, (60, 108), (-0.65, 0.45), -3.0, S(bar(CELESTA, (3000.0, 9000.0), 3.4, (-34.0, 3000.0, 0.8, 0.008), Some(250.0)))),
    model("Harpsichord", Keys, (29, 89), (-0.6, 0.3), -4.0, S(Struck {
        slope: 0.45, damping: 4500.0, ..string(0.00006, 0.09, (6500.0, 7500.0), &[(700.0, 1.0, 3.0), (2500.0, 1.0, 4.0)], 3.2, Some(90.0), (-28.0, 4000.0, 0.7, 0.008))
    })),
    model("Organ", Keys, (24, 96), (0.0, 1.0), -2.0, H(Held {
        by: By::Pipe, players: 2, release: 220.0, even: 3.0, ..wind(1.15, (2600.0, 2600.0), 1.6, &[(500.0, 1.5, 3.0)], 70.0, (-44.0, 3000.0, 0.5), (0.0, 5.0))
    })),
    model("Choir Women", Keys, (55, 84), (-0.3, 1.0), 0.0, H(Held {
        by: By::Voice, players: 6, release: 320.0, scoop: 30.0,
        ..wind(1.1, (2000.0, 4200.0), 2.0, &[(850.0, 0.4, 13.0), (1220.0, 0.35, 10.0), (2900.0, 0.35, 10.0)], 190.0, (-34.0, 3000.0, 0.5), (18.0, 5.4))
    })),
    model("Choir Men", Keys, (36, 67), (0.3, 1.0), 1.0, H(Held {
        by: By::Voice, players: 6, release: 320.0, scoop: 30.0,
        ..wind(1.0, (1500.0, 3400.0), 2.0, &[(620.0, 0.4, 13.0), (1050.0, 0.35, 10.0), (2600.0, 0.35, 9.0)], 190.0, (-34.0, 2400.0, 0.5), (15.0, 5.0))
    })),
    // Ensembles
    model("Full Strings", Ensembles, (24, 100), (0.0, 0.2), 0.0, Z(strings)),
    model("Full Winds", Ensembles, (22, 108), (0.0, 0.5), 0.0, Z(winds)),
    model("Full Brass", Ensembles, (26, 86), (0.0, 0.75), 0.0, Z(full_brass)),
    model("Tutti", Ensembles, (24, 100), (0.0, 0.5), -2.0, Z(tutti)),
];

impl Struck {
    /// The same, playing the notes it is given.
    const fn pitched(mut self) -> Self {
        self.fixed = None;
        self
    }
}

pub fn index_of(name: &str) -> usize {
    MODELS.iter().position(|m| m.name == name).unwrap_or(0)
}

const VIOLINS: usize = 0;
const VIOLAS: usize = 1;
const CELLOS: usize = 2;
const BASSES: usize = 3;
const PICCOLO: usize = 8;
const FLUTE: usize = 9;
const OBOE: usize = 11;
const CLARINET: usize = 13;
const BASSOON: usize = 15;
const CONTRABASSOON: usize = 16;
const TUBA_AT: usize = 22;
const TRUMPETS: usize = 23;
const HORNS: usize = 24;
const TROMBONES: usize = 25;
const TIMPANI_AT: usize = 26;

fn one(n: u8, m: usize) -> Layers {
    [Some((m, n, 1.0)), None, None]
}

fn two(n: u8, a: usize, b: usize) -> Layers {
    [Some((a, n, 0.75)), Some((b, n, 0.65)), None]
}

fn strings(n: u8) -> Layers {
    match n {
        0..=35 => one(n, BASSES),
        36..=47 => [Some((CELLOS, n, 0.85)), Some((BASSES, n - 12, 0.6)), None],
        48..=54 => two(n, CELLOS, VIOLAS),
        55..=64 => two(n, VIOLAS, VIOLINS),
        _ => one(n, VIOLINS),
    }
}

fn winds(n: u8) -> Layers {
    match n {
        0..=33 => one(n, CONTRABASSOON),
        34..=49 => one(n, BASSOON),
        50..=59 => two(n, CLARINET, BASSOON),
        60..=73 => two(n, CLARINET, OBOE),
        74..=88 => two(n, FLUTE, OBOE),
        89..=98 => two(n, PICCOLO, FLUTE),
        _ => one(n, PICCOLO),
    }
}

fn full_brass(n: u8) -> Layers {
    match n {
        0..=39 => one(n, TUBA_AT),
        40..=52 => two(n, TROMBONES, TUBA_AT),
        53..=59 => two(n, HORNS, TROMBONES),
        60..=69 => two(n, HORNS, TRUMPETS),
        _ => one(n, TRUMPETS),
    }
}

fn tutti(n: u8) -> Layers {
    let s = strings(n)[0].map(|(m, n, _)| (m, n, 0.8));
    let b = full_brass(n)[0].map(|(m, n, _)| (m, n, 0.5));
    let third = match n {
        0..=47 => Some((TIMPANI_AT, n.max(36), 0.6)),
        _ => winds(n)[0].map(|(m, n, _)| (m, n, 0.4)),
    };
    [s, if n <= 86 { b } else { None }, third]
}

/* ---------------------------------------------------------------- tables */

const PER_OCTAVE: f32 = 24.0;
const LOWEST: f32 = 4.0;
const POINTS: usize = 256;

/// How much of a partial gets out, by its frequency.
pub struct Curve([f32; POINTS]);

impl Curve {
    fn new(corner: f32, steep: f32, formants: &[Formant]) -> Self {
        Self(std::array::from_fn(|i| {
            let at = LOWEST + i as f32 / PER_OCTAVE;
            let hz = at.exp2();
            let lost = -10.0 * steep * (1.0 + (hz / corner).powi(2)).log10();
            let gained: f32 = formants.iter().map(|&(f, width, gain)| gain / (1.0 + ((at - f.log2()) / (width * 0.5)).powi(2))).sum();
            // What is below everything the body resonates at is radiated badly.
            db(lost + gained)
        }))
    }

    /// At the frequency whose binary logarithm is `octave`.
    #[inline]
    pub fn at(&self, octave: f32) -> f32 {
        let x = ((octave - LOWEST) * PER_OCTAVE).clamp(0.0, (POINTS - 2) as f32);
        let i = x as usize;
        self.0[i] + (self.0[i + 1] - self.0[i]) * (x - i as f32)
    }
}

/// An instrument ready to be played: nothing here is calculated on the audio thread.
pub struct Baked {
    pub soft: Curve,
    pub loud: Curve,
    /// The same with a mute on the bridge or in the bell.
    pub muted: [Curve; 2],
    pub source: [f32; PARTIALS],
    pub ratios: [f32; PARTIALS],
    /// `log2` of the ratios.
    pub octaves: [f32; PARTIALS],
    /// Decay of each partial, relative to the note's.
    pub decays: [f32; PARTIALS],
    pub partials: usize,
}

impl Baked {
    pub fn held(h: &Held) -> Self {
        let even = |k: usize| if k % 2 == 0 { db(h.even * if h.even < 0.0 { (1.0 - k as f32 / 14.0).max(0.1) } else { 1.0 }) } else { 1.0 };
        let mute: &[Formant] = match h.by {
            By::Bow => &[(500.0, 1.0, 3.0)],
            // A straight mute: thin and nasal.
            _ => &[(1900.0, 1.0, 14.0), (450.0, 1.2, -9.0)],
        };
        let mut formants = h.formants.to_vec();
        formants.extend(mute);
        let dark = if h.by == By::Bow { 0.45 } else { 0.9 };
        Self {
            soft: Curve::new(h.corner.0, h.steep, h.formants),
            loud: Curve::new(h.corner.1, h.steep, h.formants),
            muted: [Curve::new(h.corner.0 * dark, h.steep, &formants), Curve::new(h.corner.1 * dark, h.steep, &formants)],
            source: std::array::from_fn(|i| ((i + 1) as f32).powf(-h.slope) * even(i + 1)),
            ratios: std::array::from_fn(|i| (i + 1) as f32),
            octaves: std::array::from_fn(|i| ((i + 1) as f32).log2()),
            decays: [1.0; PARTIALS],
            partials: PARTIALS,
        }
    }

    pub fn struck(s: &Struck) -> Self {
        let (mut source, mut ratios, mut decays) = ([0.0; PARTIALS], [1.0; PARTIALS], [1.0; PARTIALS]);
        let partials = match s.ring {
            Ring::String { stiffness, point } => {
                for i in 0..PARTIALS {
                    let k = (i + 1) as f32;
                    ratios[i] = k * ((1.0 + stiffness * k * k) / (1.0 + stiffness)).sqrt();
                    source[i] = k.powf(-s.slope) * ((std::f32::consts::PI * k * point).sin().abs() * 0.9 + 0.1);
                }
                PARTIALS
            }
            Ring::Modes(modes) => {
                for (i, m) in modes.iter().enumerate() {
                    (ratios[i], source[i], decays[i]) = *m;
                }
                modes.len()
            }
            Ring::Cloud { count, from, to } => {
                let mut rng = super::util::Rng::new(0x51f3 + count as u32 * 7 + from as u32);
                let base = midi_hz(60.0);
                let count = count.min(PARTIALS);
                for i in 0..count {
                    let t = (i as f32 + rng.unit() * 0.9) / count as f32;
                    // Closer together the higher they are, as in a plate.
                    ratios[i] = from * (to / from).powf(t.powf(0.8)) / base;
                    source[i] = ((i + 1) as f32).powf(-s.slope) * (0.35 + 0.65 * rng.unit());
                    decays[i] = 0.6 + 0.4 * rng.unit();
                }
                count
            }
        };
        Self {
            soft: Curve::new(s.corner.0, 2.0, s.formants),
            loud: Curve::new(s.corner.1, 2.0, s.formants),
            muted: [Curve::new(s.corner.0 * 0.5, 2.0, s.formants), Curve::new(s.corner.1 * 0.5, 2.0, s.formants)],
            source,
            octaves: ratios.map(f32::log2),
            ratios,
            decays,
            partials,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ensembles_name_the_instruments_they_mean() {
        let names = [
            (VIOLINS, "Violins"), (VIOLAS, "Violas"), (CELLOS, "Cellos"), (BASSES, "Double Basses"), (PICCOLO, "Piccolo"), (FLUTE, "Flute"),
            (OBOE, "Oboe"), (CLARINET, "Clarinet"), (BASSOON, "Bassoon"), (CONTRABASSOON, "Contrabassoon"), (TUBA_AT, "Tuba"),
            (TRUMPETS, "Trumpets"), (HORNS, "Horns"), (TROMBONES, "Trombones"), (TIMPANI_AT, "Timpani"),
        ];
        for (i, name) in names {
            assert_eq!(MODELS[i].name, name);
        }
    }

    #[test]
    fn ensembles_only_ask_for_notes_the_instruments_have() {
        for m in &MODELS {
            let Sound::Zones(zones) = m.sound else { continue };
            for n in m.range.0..=m.range.1 {
                let layers: Vec<_> = zones(n).into_iter().flatten().collect();
                assert!(!layers.is_empty());
                for (i, note, _) in layers {
                    let r = MODELS[i].range;
                    assert!(note >= r.0.saturating_sub(4) && note <= r.1 + 4, "{} asks {} for {note}", m.name, MODELS[i].name);
                }
            }
        }
    }

    #[test]
    fn names_are_distinct_and_seats_are_on_the_stage() {
        for (i, m) in MODELS.iter().enumerate() {
            assert_eq!(index_of(m.name), i);
            assert!(m.seat.0.abs() <= 1.0 && (0.0..=1.0).contains(&m.seat.1) && m.range.0 < m.range.1);
        }
    }
}
