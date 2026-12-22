use std::f32::consts::{PI, TAU};

use dspf_api::{DspfHostInfo, DspfPlugin};

use super::*;

const SR: f32 = 48_000.0;

fn host(sr: f32) -> DspfHostInfo {
    DspfHostInfo { sample_rate: sr, bpm: 120.0, is_playing: true }
}

/// A sung "ah": glottal pulses through three formants. `note` gives the pitch over time.
fn sung(sr: f32, seconds: f32, note: impl Fn(f32) -> f32) -> Vec<f32> {
    let n = (sr * seconds) as usize;
    let mut phase = 0.0f32;
    let mut out = vec![0.0; n];
    let mut state = [[0.0f32; 2]; 3];
    let mut before = 0.0;
    for (i, y) in out.iter_mut().enumerate() {
        let f0 = 440.0 * 2f32.powf((note(i as f32 / sr) - 69.0) / 12.0);
        phase += f0 / sr;
        if phase >= 1.0 {
            phase -= 1.0;
        }
        // An opening and closing pulse (Rosenberg).
        let glottis = if phase < 0.4 { 0.5 - 0.5 * (PI * phase / 0.4).cos() } else if phase < 0.56 { (PI * 0.5 * (phase - 0.4) / 0.16).cos() } else { 0.0 };
        // Lips let out the change in air flow, not the flow itself.
        let mut v = (glottis - before) * sr / 2_000.0;
        before = glottis;
        for (s, (f, bw)) in state.iter_mut().zip([(700.0, 90.0), (1_150.0, 110.0), (2_800.0, 160.0)]) {
            let r = (-PI * bw / sr).exp();
            let (a1, a2) = (2.0 * r * (TAU * f / sr).cos(), -r * r);
            let w = v * (1.0 - a1 - a2) + a1 * s[0] + a2 * s[1];
            s[1] = s[0];
            s[0] = w;
            v = w;
        }
        *y = v * 0.4;
    }
    out
}

fn run<P: DspfPlugin>(fx: &mut P, input: &[f32], sr: f32, block: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (input.to_vec(), input.to_vec());
    for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        fx.process(a, b, &[], &host(sr));
    }
    (l, r)
}

/// Pitch of a steady stretch as a MIDI note, by autocorrelation: a different method than the
/// tracker's, over a far longer window.
fn note_of(x: &[f32], sr: f32, around: f32) -> f32 {
    let guess = sr / (440.0 * 2f32.powf((around - 69.0) / 12.0));
    // Eight periods apart, so a small error in the period shows eightfold.
    let k = 8.0;
    let corr = |lag: usize| x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f32>();
    let (lo, hi) = ((guess * k * 0.95) as usize, (guess * k * 1.05) as usize);
    let best = (lo..=hi).max_by(|a, b| corr(*a).total_cmp(&corr(*b))).unwrap();
    let (a, b, c) = (corr(best - 1), corr(best), corr(best + 1));
    let period = (best as f32 + 0.5 * (a - c) / (a - 2.0 * b + c)) / k;
    69.0 + 12.0 * (sr / period / 440.0).log2()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// Energy at one frequency (Goertzel), as an amplitude.
fn tone(x: &[f32], sr: f32, f: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
        let p = std::f64::consts::TAU * f as f64 * i as f64 / sr as f64;
        re += *v as f64 * w * p.cos();
        im += *v as f64 * w * p.sin();
    }
    ((re * re + im * im).sqrt() * 4.0 / x.len() as f64) as f32
}

fn tuner(values: &[(u32, f32)]) -> TuneFx {
    let mut fx = TuneFx::create(SR);
    for (id, v) in values {
        fx.set_param(*id, *v);
    }
    fx
}

#[test]
fn hard_tuning_lands_on_the_note() {
    // C major; sung notes are off by up to 45 cents, in every register.
    for (note, voice) in [(45.0f32, 0.0f32), (48.0, 1.0), (55.0, 1.0), (60.0, 1.0), (67.0, 1.0), (72.0, 2.0), (79.0, 2.0)] {
        for off in [-0.45, -0.2, 0.0, 0.3, 0.45] {
            let mut fx = tuner(&[(1, 1.0), (2, 0.0), (4, 0.0), (8, voice)]);
            let x = sung(SR, 1.0, |_| note + off);
            let (y, _) = run(&mut fx, &x, SR, 480);
            let got = note_of(&y[24_000..44_000], SR, note);
            assert!((got - note).abs() < 0.03, "sang {} and got {got}", note + off);
            let level = rms(&y[24_000..44_000]) / rms(&x[24_000..44_000]);
            assert!((0.8..1.25).contains(&level), "level changed {level}x at {note}");
        }
    }
}

#[test]
fn slides_and_vibrato_follow_the_speed_setting() {
    // A wide vibrato around E4.
    let x = sung(SR, 2.0, |t| 64.0 + 0.4 * (TAU * 5.5 * t).sin());
    let wobble = |speed: f32| {
        let mut fx = tuner(&[(1, 1.0), (2, speed), (4, 0.0)]);
        let (y, _) = run(&mut fx, &x, SR, 256);
        let notes: Vec<f32> = (0..24).map(|i| note_of(&y[40_000 + i * 1_500..][..4_800], SR, 64.0)).collect();
        notes.iter().fold(f32::MIN, |a, b| a.max(*b)) - notes.iter().fold(f32::MAX, |a, b| a.min(*b))
    };
    let (hard, soft) = (wobble(0.0), wobble(400.0));
    assert!(hard < 0.1, "hard tuning left {hard} semitones of vibrato");
    assert!(soft > 0.3, "a slow setting flattened the vibrato to {soft}");
}

#[test]
fn breath_and_silence_pass_through_untouched() {
    let mut seed = 1u32;
    let x: Vec<f32> = (0..24_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32 * 0.2 - 0.1
        })
        .collect();
    let mut fx = tuner(&[(5, 4.0)]);
    let delay = fx.latency() as usize;
    let (y, _) = run(&mut fx, &x, SR, 512);
    for i in 2_000..20_000 {
        assert!((y[i + delay] - x[i]).abs() < 1.0e-4, "sample {i}: {} became {}", x[i], y[i + delay]);
    }
}

#[test]
fn transposing_keeps_the_mouth_the_same_size() {
    let x = sung(SR, 1.2, |_| 50.0);
    let mut fx = tuner(&[(2, 0.0), (4, 0.0), (5, 5.0)]);
    let (y, _) = run(&mut fx, &x, SR, 512);
    let y = &y[20_000..50_000];
    assert!((note_of(y, SR, 55.0) - 55.0).abs() < 0.03);
    // The strongest harmonic stays near the first formant (700 Hz) instead of moving up with it.
    let f0 = 440.0 * 2f32.powf((55.0 - 69.0) / 12.0);
    let loudest = (1..16).max_by(|a, b| tone(y, SR, f0 * *a as f32).total_cmp(&tone(y, SR, f0 * *b as f32))).unwrap();
    let peak = f0 * loudest as f32;
    assert!((560.0..840.0).contains(&peak), "the first formant moved to {peak} Hz");
}

#[test]
fn formant_moves_the_mouth_and_not_the_note() {
    let x = sung(SR, 1.2, |_| 48.0);
    let peak_of = |formant: f32| {
        let mut fx = tuner(&[(2, 0.0), (4, 0.0), (6, formant)]);
        let (y, _) = run(&mut fx, &x, SR, 512);
        let y = y[20_000..50_000].to_vec();
        assert!((note_of(&y, SR, 48.0) - 48.0).abs() < 0.03);
        let f0 = 440.0 * 2f32.powf((48.0 - 69.0) / 12.0);
        f0 * (1..20).max_by(|a, b| tone(&y, SR, f0 * *a as f32).total_cmp(&tone(&y, SR, f0 * *b as f32))).unwrap() as f32
    };
    let (dark, bright) = (peak_of(-5.0), peak_of(5.0));
    assert!(bright > dark * 1.4, "formants at {dark} and {bright} Hz");
}

#[test]
fn works_at_every_sample_rate_and_block_size() {
    for sr in [44_100.0, 88_200.0, 96_000.0, 192_000.0] {
        for block in [64, 1_024] {
            let mut fx = TuneFx::create(sr);
            fx.set_param(2, 0.0);
            fx.set_param(4, 0.0);
            let (y, _) = run(&mut fx, &sung(sr, 0.7, |_| 57.3), sr, block);
            let from = (sr * 0.3) as usize;
            let got = note_of(&y[from..from + (sr * 0.35) as usize], sr, 57.0);
            assert!((got - 57.0).abs() < 0.03, "{got} at {sr} Hz");
        }
    }
}

#[test]
fn meters_show_the_sung_and_the_corrected_note() {
    let mut fx = tuner(&[(2, 0.0), (4, 0.0)]);
    run(&mut fx, &sung(SR, 0.5, |_| 60.3), SR, 480);
    let [sang, heard, ..] = fx.meters();
    assert!((sang - 60.3).abs() < 0.05 && (heard - 60.0).abs() < 0.02, "{sang} -> {heard}");
}

#[test]
fn harmony_sings_a_third_that_fits_the_key() {
    // D in C major: the third above is F (minor), not F#.
    let x = sung(SR, 1.5, |_| 62.0);
    let mut fx = HarmonyFx::create(SR);
    for (id, v) in [(0, 0.0), (1, 1.0), (2, 7.0), (3, 100.0), (4, 0.0), (6, 0.0), (8, 0.0), (9, 0.0)] {
        fx.set_param(id, v);
    }
    let (y, _) = run(&mut fx, &x, SR, 512);
    let got = note_of(&y[30_000..60_000], SR, 65.0);
    assert!((got - 65.04).abs() < 0.03, "the harmony sang {got}");
}

#[test]
fn harmony_leaves_the_lead_alone() {
    let x = sung(SR, 1.0, |_| 62.4);
    let mut fx = HarmonyFx::create(SR);
    for id in [2, 4, 6] {
        fx.set_param(id, 0.0);
    }
    let delay = fx.latency() as usize;
    let (y, _) = run(&mut fx, &x, SR, 512);
    assert!((10_000..40_000).all(|i| y[i + delay] == x[i]));
}

#[test]
fn the_gate_closes_between_phrases() {
    let voice = sung(SR, 1.0, |_| 57.0);
    let hum = |i: usize| 0.001 * (TAU * 50.0 * i as f32 / SR).sin();
    let x: Vec<f32> = (0..96_000).map(|i| hum(i) + if i < 48_000 { voice[i] } else { 0.0 }).collect();
    let mut fx = GateFx::create(SR);
    let (y, _) = run(&mut fx, &x, SR, 512);
    assert!(rms(&y[10_000..45_000]) > rms(&x[10_000..45_000]) * 0.98);
    assert!(rms(&y[86_000..]) < rms(&x[86_000..]) * 0.03);
}

#[test]
fn the_de_esser_catches_hiss_and_leaves_vowels() {
    let vowel = sung(SR, 0.5, |_| 57.0);
    let hiss: Vec<f32> = (0..24_000).map(|i| 0.2 * (TAU * 7_500.0 * i as f32 / SR).sin()).collect();
    let mut fx = DeEsserFx::create(SR);
    let (y, _) = run(&mut fx, &[vowel.clone(), hiss.clone()].concat(), SR, 512);
    let kept = rms(&y[6_000..23_000]) / rms(&vowel[6_000..23_000]);
    let caught = 20.0 * (rms(&y[30_000..]) / rms(&hiss[6_000..])).log10();
    assert!((0.97..1.03).contains(&kept), "the vowel became {kept}x as loud");
    assert!((-9.5..-6.5).contains(&caught), "the hiss changed by {caught} dB");
}

#[test]
fn the_doubler_widens_and_keeps_the_middle() {
    let x = sung(SR, 1.0, |_| 57.0);
    let (l, r) = run(&mut DoublerFx::create(SR), &x, SR, 512);
    let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| (a - b) * 0.5).collect();
    assert!(rms(&side) > rms(&x) * 0.1);
    let mut off = DoublerFx::create(SR);
    off.set_param(3, 0.0);
    assert_eq!(run(&mut off, &x, SR, 512).0, x);
}

#[test]
fn the_strip_evens_out_loud_and_quiet() {
    let x = sung(SR, 1.0, |_| 57.0);
    let y = |gain: f32| {
        let mut fx = VocalStripFx::create(SR);
        fx.set_param(4, 80.0);
        let scaled: Vec<f32> = x.iter().map(|v| v * gain).collect();
        rms(&run(&mut fx, &scaled, SR, 512).0[20_000..])
    };
    let before = 20.0 * 10f32.log10();
    let after = 20.0 * (y(2.0) / y(0.2)).log10();
    assert!(after < before * 0.55, "20 dB apart became {after}");
}
