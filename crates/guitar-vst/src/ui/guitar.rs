//! The picture of the guitar: a close-up from the nut to the bridge, drawn to scale, so frets,
//! pickups and the pick are where the sound model has them.

use tiny_skia::{Path, PathBuilder};

use super::paint::*;
use crate::dsp::engine::StringView;
use crate::dsp::model::{BodyKind, MODELS, Model};
use crate::dsp::util::Rng;

pub const X: f32 = 0.0;
pub const Y: f32 = 86.0;
pub const W: f32 = super::WIDTH;
pub const H: f32 = 204.0;
const MID: f32 = Y + H * 0.5;
const NUT: f32 = 66.0;
const BRIDGE: f32 = 902.0;
const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

struct Finish {
    /// Body colour from the middle to the edge.
    body: [Ink; 3],
    edge: Ink,
    grain: f32,
    board: Ink,
    inlay: Ink,
    neck: Ink,
    /// Where the body starts.
    joint: f32,
}

const FINISHES: [Finish; 7] = [
    Finish {
        body: [Ink::hex(0xc98a3c), Ink::hex(0x8a4219), Ink::hex(0x1c0d09)],
        edge: Ink::hex(0x0d0706),
        grain: 0.1,
        board: Ink::hex(0x2c1c15),
        inlay: Ink::hex(0xd8d2c4),
        neck: Ink::hex(0xb98a50),
        joint: 598.0,
    },
    Finish {
        body: [Ink::hex(0x8e1f24), Ink::hex(0x64131a), Ink::hex(0x2a070b)],
        edge: Ink::hex(0xcdbd97),
        grain: 0.09,
        board: Ink::hex(0x241712),
        inlay: Ink::hex(0xd9d4c6),
        neck: Ink::hex(0x5a2a1a),
        joint: 566.0,
    },
    Finish {
        body: [Ink::hex(0xd29a4e), Ink::hex(0xb87431), Ink::hex(0x6b3615)],
        edge: Ink::hex(0xe2d3ac),
        grain: 0.14,
        board: Ink::hex(0x19130f),
        inlay: Ink::hex(0xe0dac9),
        neck: Ink::hex(0x8a5a30),
        joint: 532.0,
    },
    Finish {
        body: [Ink::hex(0xdcb076), Ink::hex(0xcf9d60), Ink::hex(0xa87643)],
        edge: Ink::hex(0x2a1a10),
        grain: 0.2,
        board: Ink::hex(0x231812),
        inlay: Ink::hex(0xdcd6c6),
        neck: Ink::hex(0x7a4a2a),
        joint: 530.0,
    },
    Finish {
        body: [Ink::hex(0xb8743e), Ink::hex(0xa5612f), Ink::hex(0x74401d)],
        edge: Ink::hex(0x2a160c),
        grain: 0.2,
        board: Ink::hex(0x15100d),
        inlay: Ink::hex(0x15100d),
        neck: Ink::hex(0x6e4426),
        joint: 484.0,
    },
    Finish {
        body: [Ink::hex(0x8d4d2a), Ink::hex(0x713a1f), Ink::hex(0x43200f)],
        edge: Ink::hex(0xd8c69c),
        grain: 0.22,
        board: Ink::hex(0x231812),
        inlay: Ink::hex(0xdcd6c6),
        neck: Ink::hex(0x5c3219),
        joint: 530.0,
    },
    Finish {
        body: [Ink::hex(0x41464d), Ink::hex(0x2c3035), Ink::hex(0x15171a)],
        edge: Ink::hex(0x0a0b0c),
        grain: 0.0,
        board: Ink::hex(0xc2935a),
        inlay: Ink::hex(0x1c1712),
        neck: Ink::hex(0xa87a45),
        joint: 598.0,
    },
];

pub fn fret_x(n: f32) -> f32 {
    NUT + (BRIDGE - NUT) * (1.0 - 2f32.powf(-n / 12.0))
}

/// Height of string `i` (0 is the lowest, drawn at the bottom as in tablature) at `x`.
fn string_y(m: &Model, i: usize, x: f32) -> f32 {
    let t = (x - NUT) / (BRIDGE - NUT);
    let wide = if m.body == BodyKind::Classical { 1.12 } else { 1.0 };
    let spread = (62.0 + 20.0 * t) * wide;
    MID + spread * (0.5 - i as f32 / (m.strings - 1) as f32)
}

fn neck_half(m: &Model, x: f32) -> f32 {
    string_y(m, 0, x) - MID + 9.0
}

/// String and fret under the mouse. Over the body the strings sound open.
pub fn hit(model: usize, x: f32, y: f32) -> Option<(usize, i32)> {
    let m = &MODELS[model];
    if !(Y..Y + H).contains(&y) || x > BRIDGE + 10.0 {
        return None;
    }
    let (s, d) = (0..m.strings).map(|s| (s, (string_y(m, s, x) - y).abs())).min_by(|a, b| a.1.total_cmp(&b.1))?;
    if d > 9.5 {
        return None;
    }
    if x <= NUT {
        return Some((s, 0));
    }
    let fret = (1..=m.frets as i32).find(|&n| x < fret_x(n as f32)).unwrap_or(0);
    Some((s, fret))
}

fn body_path(m: &Model, f: &Finish) -> Option<Path> {
    let j = f.joint;
    let (top, bottom, right) = (Y - 60.0, Y + H + 60.0, W + 60.0);
    let mut p = PathBuilder::new();
    match m.body {
        BodyKind::Solid | BodyKind::Hollow => {
            // Cutaway on the high side, the longer horn on the low side.
            let deep = if m.body == BodyKind::Hollow { 74.0 } else { 58.0 };
            p.move_to(right, top);
            p.line_to(j - 4.0, top);
            p.cubic_to(j - 38.0, top + 40.0, j - 26.0, Y + 22.0, j + deep * 0.6, Y + 30.0);
            p.cubic_to(j + deep, Y + 34.0, j + deep * 0.9, MID - 38.0, j + 8.0, MID - 40.0);
            p.line_to(j + 8.0, MID + 40.0);
            p.cubic_to(j + 34.0, MID + 42.0, j + 30.0, Y + H - 34.0, j - 6.0, Y + H - 26.0);
            p.cubic_to(j - 70.0, Y + H - 14.0, j - 78.0, bottom - 30.0, j - 60.0, bottom);
            p.line_to(right, bottom);
        }
        _ => {
            // The shoulders of an acoustic fall away from the neck on both sides.
            p.move_to(right, top);
            p.line_to(j + 40.0, top);
            p.cubic_to(j + 4.0, Y - 20.0, j, Y + 24.0, j, MID);
            p.cubic_to(j, Y + H - 24.0, j + 4.0, Y + H + 20.0, j + 40.0, bottom);
            p.line_to(right, bottom);
        }
    }
    p.close();
    p.finish()
}

fn screw(c: &mut Canvas, x: f32, y: f32) {
    c.circle(x, y, 2.6, Ink::hex(0x8f8f8f));
    c.line(x - 1.4, y - 1.0, x + 1.4, y + 1.0, 0.7, Ink::hex(0x3a3a3a));
}

/// Magnetic pickup centred at `x`; `coils` 1 or 2.
fn pickup(c: &mut Canvas, m: &Model, x: f32, coils: usize, chrome: bool, slant: f32) {
    let half = neck_half(m, x) + 7.0;
    if coils == 1 {
        let mut p = PathBuilder::new();
        let w = 9.5;
        p.move_to(x - w + slant, MID - half);
        p.line_to(x + w + slant, MID - half);
        p.line_to(x + w - slant, MID + half);
        p.line_to(x - w - slant, MID + half);
        p.close();
        if let Some(p) = p.finish() {
            c.stroke(&p, 7.0, Ink(0, 0, 0, 0.35));
            c.stroke(&p, 5.0, Ink::hex(0xe4e0d4));
            c.fill(&p, Ink::hex(0xe4e0d4));
        }
        for s in 0..m.strings {
            let y = string_y(m, s, x);
            let dx = slant * (MID - y) / half;
            c.circle(x + dx, y, 3.4, Ink::hex(0x6f7072));
            c.circle(x + dx - 0.6, y - 0.6, 2.2, Ink::hex(0xb4b5b7));
        }
    } else {
        let w = 23.0;
        c.round(x - w - 5.0, MID - half - 5.0, w * 2.0 + 10.0, half * 2.0 + 10.0, 5.0, Ink(0, 0, 0, 0.45));
        c.round(x - w - 4.0, MID - half - 4.0, w * 2.0 + 8.0, half * 2.0 + 8.0, 4.0, Ink::hex(0x161616));
        if let Some(p) = rounded(x - w, MID - half, w * 2.0, half * 2.0, 5.0) {
            let stops = if chrome {
                [(0.0, Ink::hex(0xd9dadc)), (0.45, Ink::hex(0x9b9da0)), (1.0, Ink::hex(0x65676a))]
            } else {
                [(0.0, Ink::hex(0x2e2e2e)), (0.5, Ink::hex(0x202020)), (1.0, Ink::hex(0x151515))]
            };
            c.fill_with(&p, linear(x - w, MID - half, x + w, MID + half, &stops), None);
        }
        for s in 0..m.strings {
            let y = string_y(m, s, x);
            c.circle(x - 11.0, y, 3.0, if chrome { Ink::hex(0x55585b) } else { Ink::hex(0xa9abad) });
            if !chrome {
                c.circle(x + 11.0, y, 3.0, Ink::hex(0x8a8c8e));
            }
        }
    }
}

fn soundhole(c: &mut Canvas, x: f32, r: f32, classical: bool) {
    for (dr, w, ink) in if classical {
        [(17.0, 11.0, Ink::hex(0x5a2d16)), (17.0, 7.0, Ink::hex(0xc79a5c)), (17.0, 2.5, Ink::hex(0x3c5a3f))]
    } else {
        [(13.0, 7.0, Ink::hex(0x2a1b12)), (13.0, 4.0, Ink::hex(0xe0d3b0)), (13.0, 1.4, Ink::hex(0x2a1b12))]
    } {
        c.ring(x, MID, r + dr, w, ink);
    }
    if let Some(p) = PathBuilder::from_circle(x, MID, r) {
        let dark = [(0.0, Ink::hex(0x1b120d)), (0.75, Ink::hex(0x0d0806)), (1.0, Ink::hex(0x050303))];
        c.fill_with(&p, radial(x + 8.0, MID + 12.0, r * 1.1, &dark, 1.0), None);
        c.stroke(&p, 1.2, Ink(0, 0, 0, 0.6));
    }
}

/// Everything that doesn't move.
pub fn draw(c: &mut Canvas, model: usize) {
    let m = &MODELS[model];
    let f = &FINISHES[model];
    if let Some(p) = rounded(X, Y, W, H, 0.0) {
        let back = [(0.0, Ink::hex(0x191919)), (1.0, Ink::hex(0x111111))];
        c.fill_with(&p, linear(0.0, Y, 0.0, Y + H, &back), None);
    }

    let Some(stage) = rounded(X, Y, W, H, 0.0) else { return };
    let Some(clip) = c.mask(&stage) else { return };
    let Some(body) = body_path(m, f) else { return };
    // Shadow, wood, grain and binding.
    c.stroke_clipped(&body, 16.0, Ink(0, 0, 0, 0.16), Some(&clip));
    c.stroke_clipped(&body, 9.0, Ink(0, 0, 0, 0.24), Some(&clip));
    let centre = f.joint + (W - f.joint) * 0.62;
    let stops = [(0.0, f.body[0]), (0.55, f.body[1]), (1.0, f.body[2])];
    c.fill_with(&body, radial(centre, MID, (W - f.joint) * 0.78, &stops, 0.52), Some(&clip));
    if let Some(mut inside) = c.mask(&body) {
        inside.intersect_path(&stage, tiny_skia::FillRule::Winding, true, tiny_skia::Transform::from_scale(c.scale, c.scale));
        let mut rng = Rng::new(0x5eed + model as u32 * 977);
        if f.grain > 0.0 {
            let mut y = Y;
            while y < Y + H {
                let mut p = PathBuilder::new();
                p.move_to(f.joint - 80.0, y);
                let bow = rng.bipolar() * 3.0;
                p.cubic_to(f.joint + 120.0, y + bow, W - 160.0, y - bow, W + 10.0, y + rng.bipolar() * 2.0);
                if let Some(p) = p.finish() {
                    let dark = rng.unit();
                    let ink = if dark > 0.35 { Ink(30, 12, 4, f.grain * dark) } else { Ink(255, 226, 180, f.grain * 0.5) };
                    c.stroke_clipped(&p, 0.6 + rng.unit(), ink, Some(&inside));
                }
                y += 1.8 + 2.6 * rng.unit();
            }
        }
        c.stroke_clipped(&body, 7.0, f.edge, Some(&inside));
        c.stroke_clipped(&body, 1.4, Ink(0, 0, 0, 0.45), Some(&clip));
        details(c, model, f, &inside);
    }

    neck(c, m, f);
    hardware(c, m, model);
}

fn details(c: &mut Canvas, model: usize, f: &Finish, inside: &tiny_skia::Mask) {
    match model {
        0 => {
            // Pickguard around the pickups.
            let mut p = PathBuilder::new();
            p.move_to(f.joint + 10.0, MID - 38.0);
            p.cubic_to(700.0, Y + 14.0, 840.0, Y + 8.0, 868.0, Y + 34.0);
            p.cubic_to(884.0, MID - 30.0, 880.0, MID + 30.0, 872.0, MID + 62.0);
            p.cubic_to(800.0, Y + H - 4.0, 690.0, Y + H - 6.0, f.joint + 10.0, MID + 40.0);
            p.close();
            if let Some(p) = p.finish() {
                c.fill(&p, Ink::hex(0x1d1d1d));
                c.stroke(&p, 1.6, Ink::hex(0xcfcabb));
            }
            for (x, y) in [(640.0, Y + 30.0), (760.0, Y + 18.0), (858.0, Y + 32.0), (860.0, MID + 62.0), (745.0, Y + H - 14.0), (650.0, MID + 62.0)] {
                screw(c, x, y);
            }
        }
        2 => {
            for side in [-1.0f32, 1.0] {
                let y = MID + side * 74.0;
                let mut p = PathBuilder::new();
                p.move_to(752.0, y + side * 6.0);
                p.cubic_to(800.0, y - side * 14.0, 850.0, y + side * 16.0, 902.0, y - side * 6.0);
                if let Some(p) = p.finish() {
                    c.stroke_clipped(&p, 9.0, Ink::hex(0xe2d3ac), Some(inside));
                    c.stroke_clipped(&p, 6.5, Ink::hex(0x0b0706), Some(inside));
                }
                for (x, dy) in [(752.0, side * 9.0), (902.0, -side * 9.0)] {
                    c.circle(x, y + dy, 8.0, Ink::hex(0xe2d3ac));
                    c.circle(x, y + dy, 6.6, Ink::hex(0x0b0706));
                }
            }
        }
        3 | 5 => {
            soundhole(c, 716.0, 62.0, false);
            let mut p = PathBuilder::new();
            p.move_to(650.0, MID - 60.0);
            p.cubic_to(700.0, MID - 92.0, 770.0, MID - 84.0, 792.0, MID - 50.0);
            p.cubic_to(850.0, Y + 18.0, 880.0, Y + 4.0, 846.0, Y - 20.0);
            p.line_to(640.0, Y - 20.0);
            p.close();
            if let (Some(p), 3) = (p.finish(), model) {
                c.fill_with(&p, linear(650.0, Y, 850.0, Y + 60.0, &[(0.0, Ink::hex(0x1c120d)), (1.0, Ink::hex(0x38231a))]), Some(inside));
                soundhole(c, 716.0, 62.0, false);
            }
        }
        4 => soundhole(c, 700.0, 60.0, true),
        6 => {
            let mut p = PathBuilder::new();
            p.move_to(f.joint + 16.0, MID + 40.0);
            p.cubic_to(700.0, MID + 78.0, 800.0, MID + 60.0, 850.0, Y + H + 10.0);
            p.line_to(640.0, Y + H + 10.0);
            p.close();
            if let Some(p) = p.finish() {
                c.fill_with(&p, linear(640.0, MID, 800.0, Y + H, &[(0.0, Ink::hex(0xdcd8cb)), (1.0, Ink::hex(0xbdb8a8))]), Some(inside));
            }
        }
        _ => {}
    }
}

fn neck(c: &mut Canvas, m: &Model, f: &Finish) {
    let last = fret_x(m.frets as f32) + 9.0;
    let (h0, h1) = (neck_half(m, NUT), neck_half(m, last));
    // Headstock.
    let mut p = PathBuilder::new();
    p.move_to(NUT - 4.0, MID - h0);
    p.cubic_to(NUT - 24.0, MID - h0 - 2.0, 30.0, MID - h0 - 22.0, -10.0, MID - h0 - 24.0);
    p.line_to(-10.0, MID + h0 + 24.0);
    p.cubic_to(30.0, MID + h0 + 22.0, NUT - 24.0, MID + h0 + 2.0, NUT - 4.0, MID + h0);
    p.close();
    if let Some(p) = p.finish() {
        c.fill_with(&p, linear(0.0, MID - h0, 0.0, MID + h0, &[(0.0, f.neck.mix(Ink::hex(0xffffff), 0.12)), (1.0, f.neck.mix(Ink::hex(0), 0.35))]), None);
    }
    let board = |grow: f32, dy: f32| {
        let mut p = PathBuilder::new();
        p.move_to(NUT, MID - h0 - grow + dy);
        p.line_to(last, MID - h1 - grow + dy);
        p.line_to(last, MID + h1 + grow + dy);
        p.line_to(NUT, MID + h0 + grow + dy);
        p.close();
        p.finish()
    };
    if let (Some(shadow), Some(edge), Some(wood)) = (board(3.0, 3.0), board(1.5, 0.0), board(0.0, 0.0)) {
        c.fill(&shadow, Ink(0, 0, 0, 0.45));
        c.fill(&edge, f.neck);
        let shade = [(0.0, f.board.mix(Ink::hex(0), 0.25)), (0.35, f.board.mix(Ink::hex(0xffffff), 0.05)), (1.0, f.board.mix(Ink::hex(0), 0.3))];
        c.fill_with(&wood, linear(0.0, MID - h1, 0.0, MID + h1, &shade), None);
        if let Some(clip) = c.mask(&wood) {
            let mut rng = Rng::new(99);
            for _ in 0..70 {
                let (x, y) = (NUT + rng.unit() * (last - NUT), MID + rng.bipolar() * h1);
                let mut p = PathBuilder::new();
                p.move_to(x, y);
                p.line_to(x + 30.0 + 90.0 * rng.unit(), y + rng.bipolar());
                if let Some(p) = p.finish() {
                    c.stroke_clipped(&p, 0.8, Ink(0, 0, 0, 0.16), Some(&clip));
                }
            }
        }
    }
    let dot = |c: &mut Canvas, x: f32, y: f32| {
        c.circle(x, y + 0.6, 4.6, Ink(0, 0, 0, 0.3));
        c.circle(x, y, 4.2, f.inlay);
    };
    for n in [3, 5, 7, 9, 12, 15, 17, 19, 21] {
        if n > m.frets as i32 || m.body == BodyKind::Classical {
            continue;
        }
        let x = 0.5 * (fret_x(n as f32) + fret_x(n as f32 - 1.0));
        if n == 12 {
            let d = neck_half(m, x) * 0.52;
            dot(c, x, MID - d);
            dot(c, x, MID + d);
        } else {
            dot(c, x, MID);
        }
    }
    for n in 1..=m.frets {
        let x = fret_x(n as f32);
        let h = neck_half(m, x);
        c.line(x + 1.0, MID - h + 1.0, x + 1.0, MID + h - 1.0, 2.0, Ink(0, 0, 0, 0.4));
        c.line(x, MID - h + 1.0, x, MID + h - 1.0, 1.7, Ink::hex(0xb9babc));
    }
    c.round(NUT - 4.0, MID - h0, 5.0, h0 * 2.0, 1.0, Ink::hex(0xe9e4d6));
    for n in [3, 5, 7, 9, 12, 15, 17] {
        let x = 0.5 * (fret_x(n as f32) + fret_x(n as f32 - 1.0));
        if n <= m.frets as i32 && x < f.joint - 90.0 {
            c.text(x, MID + neck_half(m, x) + 13.0, 9.5, false, Align::Center, theme::TEXT_DIM, &n.to_string());
        }
    }
}

fn hardware(c: &mut Canvas, m: &Model, model: usize) {
    let place = |share: f32| BRIDGE - share * (BRIDGE - NUT);
    let [near, far] = m.pickups.map(place);
    let half = neck_half(m, BRIDGE);
    match model {
        0 => {
            pickup(c, m, far, 1, false, 0.0);
            pickup(c, m, place(0.157), 1, false, 0.0);
            pickup(c, m, near, 1, false, 5.0);
        }
        1 => {
            pickup(c, m, far - 8.0, 2, true, 0.0);
            pickup(c, m, near - 12.0, 2, true, 0.0);
        }
        2 => {
            pickup(c, m, far - 8.0, 2, false, 0.0);
            pickup(c, m, near - 12.0, 2, false, 0.0);
        }
        6 => {
            // A split pickup and a slim one near the bridge.
            pickup(c, m, near, 1, false, 0.0);
            pickup(c, m, far, 2, false, 0.0);
        }
        _ => {}
    }
    if m.is_acoustic() {
        let classical = m.body == BodyKind::Classical;
        let tall = half + if classical { 44.0 } else { 34.0 };
        let wood = Ink::hex(0x24160f);
        c.round(BRIDGE - 13.0, MID - tall + 2.0, 40.0, tall * 2.0, 9.0, Ink(0, 0, 0, 0.35));
        c.round(BRIDGE - 14.0, MID - tall, 38.0, tall * 2.0, 9.0, wood);
        c.round(BRIDGE - 2.5, MID - half - 3.0, 5.0, half * 2.0 + 6.0, 2.0, Ink::hex(0xe9e4d6));
        for s in 0..m.strings {
            let y = string_y(m, s, BRIDGE);
            if classical {
                c.round(BRIDGE + 9.0, y - 4.0, 9.0, 8.0, 2.0, Ink::hex(0xd9cfae));
            } else {
                c.circle(BRIDGE + 15.0, y, 4.0, Ink::hex(0xe4ddca));
                c.circle(BRIDGE + 15.0, y, 1.4, Ink::hex(0x2a1b12));
            }
        }
    } else {
        c.round(BRIDGE - 15.0, MID - half - 9.0, 44.0, half * 2.0 + 20.0, 4.0, Ink(0, 0, 0, 0.4));
        if let Some(p) = rounded(BRIDGE - 16.0, MID - half - 10.0, 42.0, half * 2.0 + 20.0, 4.0) {
            let steel = [(0.0, Ink::hex(0xc3c5c8)), (0.5, Ink::hex(0x8b8e92)), (1.0, Ink::hex(0x5b5e62))];
            c.fill_with(&p, linear(BRIDGE, MID - half, BRIDGE + 20.0, MID + half, &steel), None);
        }
        for s in 0..m.strings {
            let y = string_y(m, s, BRIDGE);
            c.round(BRIDGE - 6.0, y - 5.0, 24.0, 10.0, 2.0, Ink::hex(0x4b4e52));
            c.round(BRIDGE - 5.0, y - 4.0, 22.0, 8.0, 1.5, Ink::hex(0xaeb1b5));
        }
    }
}

fn string_look(m: &Model, i: usize) -> (f32, Ink) {
    let t = i as f32 / (m.strings - 1) as f32;
    if m.strings == 4 {
        return (3.8 - 1.6 * t, Ink::hex(0xb8babd));
    }
    match m.body {
        BodyKind::Classical if i >= 3 => (1.9 - 0.25 * (i - 3) as f32, Ink::hex(0xe6e0cd)),
        BodyKind::Classical => (2.5 - 0.3 * i as f32, Ink::hex(0xc9c2ae)),
        BodyKind::Dreadnought if i < 4 => (2.9 - 0.45 * i as f32, Ink::hex(0xc79a63)),
        _ => (2.7 - 1.5 * t, Ink::hex(0xc4c6c9)),
    }
}

/// How far a string swings on screen for its level.
fn swing(level: f32) -> f32 {
    (level.max(0.0).sqrt() * 5.5).min(6.0)
}

/// The strings, the fingers on them, and where a click would land.
pub fn draw_strings(c: &mut Canvas, m: &Model, views: &[StringView; 6], phase: f32, hover: Option<(usize, i32)>) {
    let end = BRIDGE + if m.is_acoustic() { 12.0 } else { 6.0 };
    for i in 0..m.strings {
        let (w, ink) = string_look(m, i);
        let v = &views[i];
        let fret = v.fret.filter(|f| *f > 0).map(|f| f.min(m.frets as i32));
        let x0 = fret.map_or(NUT, |f| fret_x(f as f32));
        let line = |x: f32| string_y(m, i, x);
        let wave = swing(v.level);
        c.line(0.0, line(NUT) + 1.6, end, line(end) + 1.6, w, Ink(0, 0, 0, 0.35));
        c.line(0.0, line(NUT), x0, line(x0), w, ink);
        if wave < 0.25 {
            c.line(x0, line(x0), end, line(end), w, ink);
            continue;
        }
        // The blur of a vibrating string: the space it sweeps, and where it is right now.
        let points = 24;
        let shape = |k: usize, a: f32| {
            let t = k as f32 / points as f32;
            let x = x0 + (BRIDGE - x0) * t;
            (x, line(x) + a * (std::f32::consts::PI * t).sin())
        };
        let mut blur = PathBuilder::new();
        for k in 0..=points {
            let (x, y) = shape(k, -wave);
            if k == 0 { blur.move_to(x, y) } else { blur.line_to(x, y) }
        }
        for k in (0..=points).rev() {
            let (x, y) = shape(k, wave);
            blur.line_to(x, y);
        }
        blur.close();
        if let Some(p) = blur.finish() {
            c.fill(&p, theme::ACCENT.alpha(0.2));
        }
        let now = wave * (phase * (3.1 + i as f32 * 0.7)).sin();
        let mut p = PathBuilder::new();
        for k in 0..=points {
            let (x, y) = shape(k, now);
            if k == 0 { p.move_to(x, y) } else { p.line_to(x, y) }
        }
        p.line_to(end, line(end));
        if let Some(p) = p.finish() {
            c.stroke(&p, w, ink.mix(theme::ACCENT_HI, (wave / 3.0).min(0.85)));
        }
    }
    if let Some((s, fret)) = hover.filter(|(s, _)| *s < m.strings) {
        let x = finger_x(fret);
        c.circle(x, string_y(m, s, x), 7.5, Ink(255, 255, 255, 0.22));
    }
    for (s, v) in views.iter().enumerate().take(m.strings) {
        let Some(fret) = v.fret else { continue };
        let fade = if v.held { 1.0 } else { (v.level * 6.0).min(0.55) };
        let x = finger_x(fret.min(m.frets as i32));
        let y = string_y(m, s, x);
        c.circle(x, y, 8.0, theme::ACCENT.alpha(fade));
        let note = (m.open[s] as i32 + fret).rem_euclid(12) as usize;
        c.text(x, y, 8.5, true, Align::Center, Ink::hex(0x14111f).alpha(fade), NAMES[note]);
    }
}

fn finger_x(fret: i32) -> f32 {
    if fret <= 0 {
        return NUT - 17.0;
    }
    let (a, b) = (fret_x(fret as f32 - 1.0), fret_x(fret as f32));
    a + (b - a) * 0.55
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_find_the_string_and_fret_drawn_there() {
        for (g, m) in MODELS.iter().enumerate() {
            for s in 0..m.strings {
                for fret in 0..=12 {
                    let x = finger_x(fret);
                    assert_eq!(hit(g, x, string_y(m, s, x)), Some((s, fret)), "{} string {s} fret {fret}", m.name);
                }
                assert_eq!(hit(g, 800.0, string_y(m, s, 800.0)), Some((s, 0)));
            }
        }
        assert_eq!(hit(0, 300.0, Y + 2.0), None);
    }
}
