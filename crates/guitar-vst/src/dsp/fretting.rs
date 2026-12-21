//! Which string and fret a note is played on, the way a guitarist would choose.

use super::model::Model;

/// What the chooser needs to know about a string.
#[derive(Clone, Copy, Default)]
pub struct StringUse {
    /// A key is still down for it.
    pub held: bool,
    /// It is still sounding.
    pub ringing: bool,
    pub note: u8,
}

/// Fret of `note` on string `s`; negative when the string would have to be tuned down.
pub fn fret(model: &Model, s: usize, note: u8) -> i32 {
    note as i32 - model.open[s] as i32
}

fn cost(model: &Model, s: usize, note: u8, hand: f32, u: &StringUse) -> f32 {
    let f = fret(model, s, note);
    let mut c = if f < 0 {
        // Only the lowest string is ever slackened, for notes below the guitar's range.
        if s == 0 { 30.0 - f as f32 } else { return f32::INFINITY }
    } else if f == 0 {
        0.8
    } else {
        (f as f32 - hand).abs() * 0.5 + f as f32 * 0.12
    };
    if f > model.frets as i32 {
        c += 25.0 + (f - model.frets as i32) as f32;
    }
    if u.held {
        c += 60.0;
    } else if u.ringing {
        c += 1.5;
    }
    if u.note == note && (u.held || u.ringing) {
        // Picking the same note again happens on the same string.
        c -= if u.held { 70.0 } else { 6.0 };
    }
    c
}

/// Chooses strings for `notes` (sorted low to high, at most one per string) into `out`.
/// Higher notes always go on higher strings, so a chord keeps its shape.
pub fn choose(model: &Model, notes: &[u8], hand: f32, uses: &[StringUse; 6], out: &mut [usize; 6]) {
    let n = notes.len().min(model.strings);
    let mut best = f32::INFINITY;
    for mask in 0u32..1 << model.strings {
        if mask.count_ones() as usize != n {
            continue;
        }
        let mut pick = [0usize; 6];
        let (mut total, mut k) = (0.0, 0);
        let (mut lo, mut hi) = (i32::MAX, 0);
        for s in 0..model.strings {
            if mask >> s & 1 == 1 {
                total += cost(model, s, notes[k], hand, &uses[s]);
                let f = fret(model, s, notes[k]);
                if f > 0 {
                    lo = lo.min(f);
                    hi = hi.max(f);
                }
                pick[k] = s;
                k += 1;
            }
        }
        // A hand spans about four frets.
        if lo != i32::MAX && hi - lo > 4 {
            total += (hi - lo - 4) as f32 * 4.0;
        }
        if total < best {
            best = total;
            *out = pick;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::model::MODELS;

    fn frets(model: &Model, notes: &[u8]) -> Vec<(usize, i32)> {
        let mut out = [0; 6];
        choose(model, notes, 2.0, &[StringUse::default(); 6], &mut out);
        notes.iter().zip(out).map(|(&n, s)| (s, fret(model, s, n))).collect()
    }

    #[test]
    fn open_chords_use_their_usual_shapes() {
        let g = &MODELS[3];
        // E minor: 0 2 2 0 0 0. C major: x 3 2 0 1 0.
        assert_eq!(frets(g, &[40, 47, 52, 55, 59, 64]), [(0, 0), (1, 2), (2, 2), (3, 0), (4, 0), (5, 0)]);
        assert_eq!(frets(g, &[48, 52, 55, 60, 64]), [(1, 3), (2, 2), (3, 0), (4, 1), (5, 0)]);
    }

    #[test]
    fn every_note_gets_a_string() {
        for m in &MODELS {
            for note in 0..=127u8 {
                let mut out = [9; 6];
                choose(m, &[note], 3.0, &[StringUse::default(); 6], &mut out);
                assert!(out[0] < m.strings, "{} note {note}", m.name);
            }
        }
    }

    #[test]
    fn a_new_note_leaves_held_strings_alone() {
        let g = &MODELS[0];
        let mut uses = [StringUse::default(); 6];
        uses[1] = StringUse { held: true, ringing: true, note: 47 };
        let mut out = [0; 6];
        choose(g, &[48], 2.0, &uses, &mut out);
        assert_eq!(out[0], 0);
        choose(g, &[47], 2.0, &uses, &mut out);
        assert_eq!(out[0], 1, "repeating a held note picks the same string");
    }
}
