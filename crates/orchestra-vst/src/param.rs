//! What a parameter is, and the values of all of them.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::{COUNT, P, PARAMS};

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

pub const fn pct(name: &'static str, label: &'static str, default: f32) -> Param {
    Param { name, label, unit: "%", range: Range::Percent, default }
}

pub const fn choice(name: &'static str, label: &'static str, names: &'static [&'static str], default: f32) -> Param {
    Param { name, label, unit: "", range: Range::Choice(names), default }
}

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
