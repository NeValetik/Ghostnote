//! The plugin's parameters: ids, ranges and how values are written out.
//!
//! Hosts see every parameter as `0..=1` ("normalized"); [`Param::plain`] turns that into the
//! real value. Ids are saved in projects, so never renumber them: only add new ones at the end.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::dsp::model::{MODELS, TUNINGS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum P {
    Guitar,
    Pickup,
    Tone,
    Body,
    PickPosition,
    PickHardness,
    PickNoise,
    Sustain,
    StringAge,
    PalmMute,
    SoftMute,
    Release,
    Resonance,
    Mode,
    Glide,
    Strum,
    StrumDirection,
    VibratoDepth,
    VibratoRate,
    Tune,
    DoubleTrack,
    Width,
    Amp,
    Gain,
    Bass,
    Mid,
    Treble,
    Presence,
    Cabinet,
    AmpLevel,
    Compressor,
    Chorus,
    DelayMix,
    DelayTime,
    DelayFeedback,
    ReverbMix,
    ReverbSize,
    Volume,
    Tuning,
}

pub const COUNT: usize = P::Tuning as usize + 1;

/// Parameters only MIDI controllers move (through the host's controller mapping).
pub const PITCH_BEND: u32 = 1000;
pub const MOD_WHEEL: u32 = 1001;
pub const SUSTAIN_PEDAL: u32 = 1002;
/// Loads one of the presets; its value is only ever derived from the others, never saved.
pub const PRESET: u32 = 1003;

#[derive(Clone, Copy)]
pub enum Range {
    /// Percent, stored as `0..=1`.
    Percent,
    Linear(f32, f32),
    /// Even steps on the knob are even ratios of the value.
    Log(f32, f32),
    Choice(&'static [&'static str]),
}

pub struct Param {
    pub name: &'static str,
    /// Label under the knob.
    pub label: &'static str,
    pub unit: &'static str,
    pub range: Range,
    /// Default as a plain value (choice index, percent as `0..=1`).
    pub default: f32,
}

const GUITARS: [&str; MODELS.len()] = {
    let mut names = [""; MODELS.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = MODELS[i].name;
        i += 1;
    }
    names
};

pub const DELAY_TIMES: [(&str, f32); 9] = [
    ("1/16", 0.25),
    ("1/8 T", 1.0 / 3.0),
    ("1/16 D", 0.375),
    ("1/8", 0.5),
    ("1/4 T", 2.0 / 3.0),
    ("1/8 D", 0.75),
    ("1/4", 1.0),
    ("1/4 D", 1.5),
    ("1/2", 2.0),
];
const DELAY_NAMES: [&str; DELAY_TIMES.len()] = {
    let mut names = [""; DELAY_TIMES.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = DELAY_TIMES[i].0;
        i += 1;
    }
    names
};

const fn pct(name: &'static str, label: &'static str, default: f32) -> Param {
    Param { name, label, unit: "%", range: Range::Percent, default }
}

const fn choice(name: &'static str, label: &'static str, names: &'static [&'static str], default: f32) -> Param {
    Param { name, label, unit: "", range: Range::Choice(names), default }
}

pub static PARAMS: [Param; COUNT] = [
    choice("Guitar", "Guitar", &GUITARS, 0.0),
    pct("Pickup", "Pickup", 0.5),
    pct("Tone", "Tone", 0.8),
    pct("Body", "Body", 0.6),
    Param { name: "Pick Position", label: "Position", unit: "%", range: Range::Linear(4.0, 48.0), default: 14.0 },
    pct("Pick Hardness", "Hardness", 0.7),
    pct("Pick Noise", "Scrape", 0.35),
    pct("Sustain", "Sustain", 0.6),
    pct("String Age", "Age", 0.2),
    pct("Palm Mute", "Palm mute", 0.0),
    choice("Soft Notes Palm Muted", "Mute soft", &["Off", "On"], 0.0),
    Param { name: "Release", label: "Release", unit: "ms", range: Range::Log(30.0, 6000.0), default: 160.0 },
    pct("Resonance", "Resonance", 0.15),
    choice("Play Mode", "Mode", &["Chords", "Solo"], 0.0),
    Param { name: "Glide", label: "Glide", unit: "ms", range: Range::Linear(0.0, 250.0), default: 25.0 },
    Param { name: "Strum", label: "Strum", unit: "ms", range: Range::Linear(0.0, 60.0), default: 12.0 },
    choice("Strum Direction", "Stroke", &["Down", "Up", "Both"], 0.0),
    Param { name: "Vibrato Depth", label: "Vibrato", unit: "ct", range: Range::Linear(0.0, 60.0), default: 0.0 },
    Param { name: "Vibrato Rate", label: "Rate", unit: "Hz", range: Range::Linear(3.0, 8.0), default: 5.2 },
    Param { name: "Tune", label: "Fine tune", unit: "ct", range: Range::Linear(-100.0, 100.0), default: 0.0 },
    choice("Double Track", "Double", &["Off", "On"], 0.0),
    pct("Width", "Width", 0.8),
    choice("Amp", "Amp", &["Direct", "Clean", "Crunch", "Lead"], 1.0),
    pct("Amp Gain", "Gain", 0.4),
    pct("Amp Bass", "Bass", 0.5),
    pct("Amp Mid", "Mid", 0.5),
    pct("Amp Treble", "Treble", 0.5),
    pct("Amp Presence", "Presence", 0.5),
    choice("Cabinet", "Cabinet", &["Off", "1x12", "4x12", "8x10"], 1.0),
    Param { name: "Amp Level", label: "Level", unit: "dB", range: Range::Linear(-24.0, 12.0), default: 0.0 },
    pct("Compressor", "Comp", 0.0),
    pct("Chorus", "Chorus", 0.0),
    pct("Delay Mix", "Delay", 0.0),
    choice("Delay Time", "Time", &DELAY_NAMES, 5.0),
    pct("Delay Feedback", "Repeats", 0.35),
    pct("Reverb Mix", "Reverb", 0.15),
    pct("Reverb Size", "Size", 0.45),
    Param { name: "Volume", label: "Volume", unit: "dB", range: Range::Linear(-36.0, 12.0), default: 0.0 },
    choice("Tuning", "Tuning", &TUNINGS, 0.0),
];

impl Param {
    pub fn plain(&self, norm: f32) -> f32 {
        let n = norm.clamp(0.0, 1.0);
        match self.range {
            Range::Percent => n,
            Range::Linear(lo, hi) => lo + (hi - lo) * n,
            Range::Log(lo, hi) => lo * (hi / lo).powf(n),
            Range::Choice(names) => (n * (names.len() - 1) as f32).round(),
        }
    }

    pub fn normalized(&self, plain: f32) -> f32 {
        match self.range {
            Range::Percent => plain,
            Range::Linear(lo, hi) => (plain - lo) / (hi - lo),
            Range::Log(lo, hi) => (plain.max(lo) / lo).ln() / (hi / lo).ln(),
            Range::Choice(names) => plain / (names.len() - 1) as f32,
        }
        .clamp(0.0, 1.0)
    }

    pub fn default_normalized(&self) -> f32 {
        self.normalized(self.default)
    }

    /// Number of steps between the ends, 0 for a continuous parameter (as VST3 counts them).
    pub fn steps(&self) -> i32 {
        match self.range {
            Range::Choice(names) => names.len() as i32 - 1,
            _ => 0,
        }
    }

    /// The value as text, without its unit.
    pub fn number(&self, norm: f32) -> String {
        let v = self.plain(norm);
        match self.range {
            Range::Percent => format!("{:.0}", v * 100.0),
            Range::Choice(names) => names[v as usize].to_string(),
            _ if self.unit == "dB" => format!("{v:+.1}"),
            _ if self.unit == "Hz" => format!("{v:.1}"),
            _ => format!("{v:.0}"),
        }
    }

    pub fn text(&self, norm: f32) -> String {
        match self.unit {
            "" => self.number(norm),
            "%" => format!("{}%", self.number(norm)),
            unit => format!("{} {unit}", self.number(norm)),
        }
    }

    /// Reads what [`text`](Self::text) or [`number`](Self::number) wrote.
    pub fn parse(&self, text: &str) -> Option<f32> {
        let text = text.trim();
        if let Range::Choice(names) = self.range {
            let i = names.iter().position(|n| n.eq_ignore_ascii_case(text))?;
            return Some(self.normalized(i as f32));
        }
        let end = text.find(|c: char| !(c.is_ascii_digit() || "+-.".contains(c))).unwrap_or(text.len());
        let v: f32 = text[..end].parse().ok()?;
        Some(self.normalized(if matches!(self.range, Range::Percent) { v / 100.0 } else { v }))
    }
}

/// Current normalized values, shared by the audio thread, the host and the window.
pub struct Values([AtomicU32; COUNT]);

impl Default for Values {
    fn default() -> Self {
        Self(std::array::from_fn(|i| AtomicU32::new(PARAMS[i].default_normalized().to_bits())))
    }
}

impl Values {
    pub fn get(&self, i: usize) -> f32 {
        f32::from_bits(self.0[i].load(Relaxed))
    }

    pub fn set(&self, i: usize, norm: f32) {
        if norm.is_finite() {
            self.0[i].store(norm.clamp(0.0, 1.0).to_bits(), Relaxed);
        }
    }

    pub fn plain(&self, p: P) -> f32 {
        PARAMS[p as usize].plain(self.get(p as usize))
    }

    pub fn choice(&self, p: P) -> usize {
        self.plain(p) as usize
    }

    pub fn set_plain(&self, p: P, plain: f32) {
        self.set(p as usize, PARAMS[p as usize].normalized(plain));
    }
}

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
        assert_eq!(PARAMS[P::Guitar as usize].name, "Guitar");
        assert_eq!(PARAMS[P::PalmMute as usize].name, "Palm Mute");
        assert_eq!(PARAMS[P::StrumDirection as usize].name, "Strum Direction");
        assert_eq!(PARAMS[P::Amp as usize].name, "Amp");
        assert_eq!(PARAMS[P::Cabinet as usize].name, "Cabinet");
        assert_eq!(PARAMS[P::DelayTime as usize].name, "Delay Time");
        assert_eq!(PARAMS[P::Volume as usize].name, "Volume");
    }
}
