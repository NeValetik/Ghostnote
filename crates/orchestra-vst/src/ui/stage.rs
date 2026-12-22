//! The stage seen from above, with a dot for every instrument, and the keyboard below it.

use super::paint::*;
use super::{family_of, members};
use crate::dsp::model::{FAMILIES, MODELS, Sound};

const STAGE: [f32; 4] = [630.0, 86.0, 398.0, 148.0];
/// The keyboard.
pub const KEYS: [f32; 4] = [12.0, 278.0, 1016.0, 72.0];

const LOW: u8 = 21;
const HIGH: u8 = 108;
const WHITES: f32 = 52.0;
const WHITE_W: f32 = KEYS[2] / WHITES;
const BLACK_W: f32 = WHITE_W * 0.6;
const BLACK_H: f32 = KEYS[3] * 0.6;

fn is_black(n: u8) -> bool {
    matches!(n % 12, 1 | 3 | 6 | 8 | 10)
}

/// Left edge and width of a key.
fn key_span(n: u8) -> (f32, f32) {
    let whites = (LOW..n).filter(|k| !is_black(*k)).count() as f32;
    let x = KEYS[0] + whites * WHITE_W;
    if is_black(n) { (x - BLACK_W * 0.5, BLACK_W) } else { (x, WHITE_W) }
}

pub fn key_at(x: f32, y: f32) -> Option<u8> {
    if !super::inside(KEYS, x, y) {
        return None;
    }
    let on = |n: &u8| {
        let (left, w) = key_span(*n);
        x >= left && x < left + w
    };
    let black = (LOW..=HIGH).filter(|n| is_black(*n)).find(on).filter(|_| y < KEYS[1] + BLACK_H);
    black.or_else(|| (LOW..=HIGH).filter(|n| !is_black(*n)).find(on))
}

pub fn draw_keys(c: &mut Canvas, range: (u8, u8), down: [u64; 2], hover: Option<u8>) {
    let [x, y, w, h] = KEYS;
    c.rect(x, y, w, h, theme::BG);
    let ink = |n: u8, plain: Ink| {
        let sounds = down[(n >> 6) as usize & 1] >> (n & 63) & 1 == 1;
        let base = if (range.0..=range.1).contains(&n) { plain } else { theme::PANEL.mix(plain, 0.16) };
        if sounds {
            theme::ACCENT
        } else if hover == Some(n) {
            base.mix(Ink::hex(0x9a9a9a), 0.35)
        } else {
            base
        }
    };
    for n in (LOW..=HIGH).filter(|n| !is_black(*n)) {
        let (kx, kw) = key_span(n);
        c.round(kx + 0.5, y, kw - 1.0, h, 3.0, ink(n, Ink::hex(0xc9c9c9)));
        if n % 12 == 0 {
            let dark = (range.0..=range.1).contains(&n);
            let label = if dark { Ink::hex(0x4a4a4a) } else { theme::TEXT_DIM };
            c.text(kx + kw * 0.5, y + h - 9.0, 9.5, false, Align::Center, label, &format!("C{}", n as i32 / 12 - 1));
        }
    }
    for n in (LOW..=HIGH).filter(|n| is_black(*n)) {
        let (kx, kw) = key_span(n);
        c.round(kx - 0.5, y - 1.0, kw + 1.0, BLACK_H + 1.5, 2.5, theme::BG);
        c.round(kx + 0.5, y, kw - 1.0, BLACK_H, 2.0, ink(n, Ink::hex(0x3a3a3a)));
    }
}

/// Where an instrument sits, as a point in the window.
fn seat(m: usize) -> (f32, f32) {
    let [x, y, w, h] = STAGE;
    let (side, depth) = MODELS[m].seat;
    // Rows bend towards the conductor, who stands at the bottom.
    let up = 0.2 + depth * 0.72 - side * side * 0.16;
    (x + w * (0.5 + side * 0.44), y + h * (1.0 - up.clamp(0.08, 0.92)))
}

/// Instruments an ensemble is made of; the instrument itself for the others.
fn who(m: usize) -> Vec<usize> {
    let model = &MODELS[m];
    let Sound::Zones(zones) = model.sound else { return vec![m] };
    let mut out: Vec<usize> = (model.range.0..=model.range.1).flat_map(|n| zones(n).into_iter().flatten().map(|l| l.0)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The instrument of the open family whose dot is under the mouse.
pub fn seat_at(family: usize, x: f32, y: f32) -> Option<usize> {
    let far = |m: &usize| {
        let (sx, sy) = seat(*m);
        (sx - x).hypot(sy - y)
    };
    members(family)
        .filter(|m| !matches!(MODELS[*m].sound, Sound::Zones(_)))
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .filter(|m| far(m) < 9.0)
}

pub fn draw(c: &mut Canvas, family: usize, now: usize, hot: Option<usize>) {
    let [x, y, w, h] = STAGE;
    c.round(x, y, w, h, 9.0, theme::PANEL);
    c.outline(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 9.0, 1.0, Ink(255, 255, 255, 0.045));
    // The rows, and the conductor.
    for depth in [0.18f32, 0.48, 0.76, 0.95] {
        let point = |side: f32| {
            let up = 0.2 + depth * 0.72 - side * side * 0.16;
            (x + w * (0.5 + side * 0.46), y + h * (1.0 - up))
        };
        for i in 0..24 {
            let (a, b) = (point(i as f32 / 12.0 - 1.0), point((i + 1) as f32 / 12.0 - 1.0));
            c.line(a.0, a.1, b.0, b.1, 1.0, Ink(255, 255, 255, 0.05));
        }
    }
    c.round(x + w * 0.5 - 9.0, y + h - 12.0, 18.0, 5.0, 2.0, theme::TRACK);
    for m in (0..MODELS.len()).filter(|m| !matches!(MODELS[*m].sound, Sound::Zones(_))) {
        let (sx, sy) = seat(m);
        let ink = if family_of(m) == family { theme::TEXT_SUB } else { theme::TRACK };
        c.circle(sx, sy, 3.0, ink);
    }
    for m in who(now) {
        let (sx, sy) = seat(m);
        c.circle(sx, sy, 5.0, theme::TEXT_HI);
    }
    if let Some(m) = hot {
        for m in who(m) {
            let (sx, sy) = seat(m);
            c.ring(sx, sy, 7.5, 1.4, theme::TEXT);
        }
    }
    let shown = hot.unwrap_or(now);
    c.text(x + 12.0, y + h - 12.0, 11.0, true, Align::Left, theme::TEXT, MODELS[shown].name);
    let (low, high) = MODELS[shown].range;
    let name = |n: u8| format!("{}{}", ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"][n as usize % 12], n as i32 / 12 - 1);
    let text = match &MODELS[shown].sound {
        Sound::Struck(s) if s.fixed.is_some() => "no fixed pitch".to_string(),
        _ => format!("{} to {}", name(low), name(high)),
    };
    c.text(x + w - 12.0, y + h - 12.0, 11.0, false, Align::Right, theme::TEXT_SUB, &text);
    debug_assert!(family < FAMILIES.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_can_be_pressed() {
        for n in LOW..=HIGH {
            let (x, w) = key_span(n);
            let y = KEYS[1] + if is_black(n) { 5.0 } else { KEYS[3] - 5.0 };
            assert_eq!(key_at(x + w * 0.5, y), Some(n));
        }
        assert!((key_span(HIGH).0 + WHITE_W - KEYS[0] - KEYS[2]).abs() < 0.1);
    }

    #[test]
    fn everybody_sits_on_the_stage() {
        for m in 0..MODELS.len() {
            let (x, y) = seat(m);
            assert!(super::super::inside(STAGE, x, y), "{}", MODELS[m].name);
        }
    }
}
