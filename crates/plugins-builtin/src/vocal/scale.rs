//! Keys and scales: which notes a voice is allowed to land on.

/// Choices for a "Key" parameter, as a parameter unit (see `docs/DSPF_SPEC.md`).
pub const KEYS: &str = "C|C#|D|D#|E|F|F#|G|G#|A|A#|B";
/// Choices for a "Scale" parameter, in the order of [`Scale::from_value`].
pub const SCALES: &str = "Chromatic|Major|Minor|Harmonic minor|Major pentatonic|Minor pentatonic|Blues";

/// The notes of a scale, as a bit per semitone above the key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scale {
    key: i32,
    notes: u16,
}

const fn bits(notes: &[u8]) -> u16 {
    let mut out = 0;
    let mut i = 0;
    while i < notes.len() {
        out |= 1 << notes[i];
        i += 1;
    }
    out
}

const TABLE: [u16; 7] = [
    0x0FFF,
    bits(&[0, 2, 4, 5, 7, 9, 11]),
    bits(&[0, 2, 3, 5, 7, 8, 10]),
    bits(&[0, 2, 3, 5, 7, 8, 11]),
    bits(&[0, 2, 4, 7, 9]),
    bits(&[0, 3, 5, 7, 10]),
    bits(&[0, 3, 5, 6, 7, 10]),
];

impl Scale {
    /// From the values of a key parameter and a scale parameter.
    pub fn from_value(key: f32, scale: f32) -> Self {
        let i = (scale.round().max(0.0) as usize).min(TABLE.len() - 1);
        Self { key: key.round() as i32, notes: TABLE[i] }
    }

    pub fn contains(&self, note: i32) -> bool {
        self.notes & (1 << (note - self.key).rem_euclid(12)) != 0
    }

    /// The scale note closest to a (fractional) MIDI pitch.
    pub fn nearest(&self, pitch: f32) -> i32 {
        let base = pitch.round() as i32;
        (base - 7..=base + 7)
            .filter(|n| self.contains(*n))
            .min_by(|a, b| (*a as f32 - pitch).abs().total_cmp(&(*b as f32 - pitch).abs()))
            .unwrap_or(base)
    }

    /// The scale note `steps` scale steps above (or below) `note`, which should be in the scale.
    pub fn step(&self, note: i32, steps: i32) -> i32 {
        let mut n = note;
        let dir = steps.signum();
        for _ in 0..steps.abs() {
            n += dir;
            while !self.contains(n) {
                n += dir;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_the_scale() {
        let a_minor = Scale::from_value(9.0, 2.0);
        assert_eq!(a_minor.nearest(69.3), 69);
        // C# is not in A minor: it goes to the nearer of C and D.
        assert_eq!(a_minor.nearest(60.9), 60);
        assert_eq!(a_minor.nearest(61.1), 62);
        assert_eq!(Scale::from_value(0.0, 0.0).nearest(60.9), 61);
    }

    #[test]
    fn harmony_steps_follow_the_key() {
        let c_major = Scale::from_value(0.0, 1.0);
        // A third above C is major, above D minor.
        assert_eq!(c_major.step(60, 2), 64);
        assert_eq!(c_major.step(62, 2), 65);
        assert_eq!(c_major.step(60, -2), 57);
        assert_eq!(c_major.step(60, 7), 72);
    }
}
