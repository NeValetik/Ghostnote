//! Prints how in tune, how loud and how long-lived single notes are on every guitar.
//!
//! `cargo run --release -p ghostnote-guitar --example measure`

use std::f32::consts::TAU;

use ghostnote_guitar::dsp::engine::{Controllers, Engine, Event, Note};
use ghostnote_guitar::dsp::model::MODELS;
use ghostnote_guitar::params::{P, Values};

const SR: f32 = 48_000.0;

fn note(guitar: usize, note: u8, secs: f32) -> Vec<f32> {
    let v = Values::default();
    v.set_plain(P::Guitar, guitar as f32);
    v.set_plain(P::Amp, 0.0);
    v.set_plain(P::Cabinet, 0.0);
    v.set_plain(P::ReverbMix, 0.0);
    v.set_plain(P::Resonance, 0.0);
    v.set_plain(P::Pickup, 1.0);
    let n = (secs * SR) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let ev = [Event { at: 0, note: Note::On { note, velocity: 0.7 } }];
    Engine::new(SR).process(&v, Controllers::default(), 120.0, &ev, &mut l, &mut r);
    l
}

/// Level of `x` at `hz`, over a Hann window.
fn tone(x: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    let n = x.len() as f32;
    for (i, s) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f32 / n).cos();
        let ph = (TAU as f64 * hz as f64 * i as f64 / SR as f64).sin_cos();
        re += (s * w) as f64 * ph.1;
        im += (s * w) as f64 * ph.0;
    }
    (4.0 / n as f64 * (re * re + im * im).sqrt()) as f32
}

/// Frequency of the partial near `hz`, by climbing to the top of its spectral peak.
fn peak_near(x: &[f32], hz: f32) -> f32 {
    let (mut lo, mut hi) = (hz * 0.98, hz * 1.02);
    for _ in 0..30 {
        let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if tone(x, a) < tone(x, b) { lo = a } else { hi = b }
    }
    0.5 * (lo + hi)
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn main() {
    let rows: Vec<String> = std::thread::scope(|s| {
        let jobs: Vec<_> = MODELS
            .iter()
            .enumerate()
            .map(|(g, m)| {
                s.spawn(move || {
                    let mut out = String::new();
                    let low = m.open[0];
                    for n in [low, low + 5, low + 12, low + 19, low + 24, low + 31, low + 38] {
                        let hz = 440.0 * 2f32.powf((n as f32 - 69.0) / 12.0);
                        let x = note(g, n, 3.0);
                        let at = |t: f32| (t * SR) as usize;
                        let mid = &x[at(0.4)..at(0.9)];
                        let cents = 1200.0 * (peak_near(mid, hz) / hz).log2();
                        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                        let rms = |a: f32, b: f32| (x[at(a)..at(b)].iter().map(|v| v * v).sum::<f32>() / ((b - a) * SR)).sqrt();
                        let harmonics: Vec<String> =
                            [1, 2, 3, 4, 6, 8, 12, 16].iter().map(|&k| {
                                let f = hz * k as f32;
                                if f < 16000.0 { format!("{:4.0}", db(tone(&x[at(0.03)..at(0.23)], f)) ) } else { "   .".into() }
                            }).collect();
                        out += &format!(
                            "{:<15} {:>3} {:6.0} Hz {:+5.1} ct  peak {:6.1}  rms .1s {:6.1}  1s {:6.1}  2.5s {:6.1}   h {}\n",
                            m.name, n, hz, cents, db(peak), db(rms(0.05, 0.15)), db(rms(0.95, 1.05)), db(rms(2.4, 2.6)), harmonics.join(" ")
                        );
                    }
                    out
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    print!("{}", rows.join("\n"));
}
