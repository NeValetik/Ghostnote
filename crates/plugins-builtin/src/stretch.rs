//! Changing a recording's length without changing its pitch, and the listening that goes with it:
//! finding hits and guessing the tempo. All of it works on whole samples and allocates, so it runs
//! on the host's side, never on the audio thread.
//!
//! The method is WSOLA: the output is overlapping pieces of the input, each taken from close to
//! where it should be, at the spot where it best continues the piece before it.

use std::sync::Arc;

use crate::sampler::SampleData;

/// How far a sample can be stretched: to a quarter or to four times its length.
pub const MIN_RATIO: f64 = 0.25;
pub const MAX_RATIO: f64 = 4.0;

/// The coarse search compares every eighth frame.
const COARSE: usize = 8;

/// `ratio` times as long, at the same pitch. A ratio of 1 gives back the same audio.
pub fn stretch(sample: &SampleData, ratio: f64) -> SampleData {
    let ratio = if ratio.is_finite() { ratio.clamp(MIN_RATIO, MAX_RATIO) } else { 1.0 };
    let len = sample.len();
    if (ratio - 1.0).abs() < 1e-6 || len < 2 {
        return sample.clone();
    }
    let sr = sample.sample_rate as f64;
    // 40 ms pieces, half overlapping, moved by up to 12 ms to line up.
    let hop = ((sr * 0.02) as usize).max(COARSE * 2);
    let piece = hop * 2;
    let reach = (sr * 0.012) as usize;
    let out_len = ((len as f64 * ratio).round() as usize).max(1);

    let mono: Vec<f32> = sample.left.iter().zip(sample.right.iter()).map(|(l, r)| (l + r) * 0.5).collect();
    let fade_in: Vec<f32> = (0..hop).map(|i| 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 + 0.5) / hop as f32).cos()).collect();
    let mut left = vec![0.0f32; out_len + piece];
    let mut right = vec![0.0f32; out_len + piece];

    let mut from = 0usize;
    let mut at = 0usize;
    while at < out_len {
        if at > 0 {
            let wanted = (at as f64 / ratio).round() as usize;
            from = best_match(&mono, from + hop, wanted, reach, hop);
        }
        for i in 0..piece {
            let Some(src) = Some(from + i).filter(|&s| s < len) else { break };
            // The very first half has nothing to fade in over.
            let w = if i < hop { if at == 0 { 1.0 } else { fade_in[i] } } else { 1.0 - fade_in[i - hop] };
            left[at + i] += sample.left[src] * w;
            right[at + i] += sample.right[src] * w;
        }
        at += hop;
    }
    left.truncate(out_len);
    right.truncate(out_len);
    SampleData { left: Arc::new(left), right: Arc::new(right), sample_rate: sample.sample_rate }
}

/// The start near `wanted` whose first `hop` frames look most like the ones at `next`, which is how
/// the previous piece would have gone on.
fn best_match(x: &[f32], next: usize, wanted: usize, reach: usize, hop: usize) -> usize {
    if next + hop > x.len() {
        return wanted.min(x.len() - 1);
    }
    let model = &x[next..next + hop];
    let score = |start: usize, step: usize| -> f32 {
        let (mut dot, mut energy) = (0.0f32, 1e-9f32);
        for (m, s) in model.iter().step_by(step).zip(x[start..].iter().step_by(step)) {
            dot += m * s;
            energy += s * s;
        }
        dot / energy.sqrt()
    };
    let lo = wanted.saturating_sub(reach);
    let hi = (wanted + reach).min(x.len() - hop);
    if lo >= hi {
        return wanted.min(x.len() - 1);
    }
    // In silence, or when everything matches equally well, stay where the piece belongs.
    let pick = |range: &mut dyn Iterator<Item = usize>, step: usize, start: usize| {
        let mut best = (score(start, step) + 1e-6, start);
        for s in range {
            let v = score(s, step);
            if v > best.0 {
                best = (v, s);
            }
        }
        best.1
    };
    let coarse = pick(&mut (lo..=hi).step_by(COARSE / 2), COARSE, wanted.clamp(lo, hi));
    pick(&mut (coarse.saturating_sub(COARSE).max(lo)..=(coarse + COARSE).min(hi)), 1, coarse)
}

/// How suddenly the sound gets louder, per block of `HOP` frames.
const HOP: usize = 256;

fn onset_strength(sample: &SampleData) -> Vec<f32> {
    let mut last = [0.0f32; 2];
    let mut low = 0.0f32;
    let mut out = Vec::with_capacity(sample.len() / HOP + 1);
    for (l, r) in sample.left.chunks(HOP).zip(sample.right.chunks(HOP)) {
        let (mut bass, mut treble) = (0.0f32, 0.0f32);
        for (a, b) in l.iter().zip(r) {
            let x = (a + b) * 0.5;
            low += (x - low) * 0.04;
            bass += low * low;
            treble += (x - low) * (x - low);
        }
        // Logarithmic, so quiet hits count too; the floor keeps noise out.
        let level = |e: f32| (1.0 + 1000.0 * (e / l.len() as f32).sqrt()).ln();
        let now = [level(bass), level(treble)];
        out.push((now[0] - last[0]).max(0.0) + (now[1] - last[1]).max(0.0));
        last = now;
    }
    out
}

/// Where the hits in a sample start, in seconds, beginning with 0. `sensitivity` is 0 (only the
/// clearest hits) to 1 (every small one). At most `max` of them: the strongest.
pub fn detect_hits(sample: &SampleData, sensitivity: f32, max: usize) -> Vec<f32> {
    let strength = onset_strength(sample);
    let peak = strength.iter().copied().fold(0.0f32, f32::max);
    if peak < 0.2 || max == 0 {
        return vec![0.0];
    }
    let threshold = peak * (0.6 - 0.52 * sensitivity.clamp(0.0, 1.0));
    let block = HOP as f32 / sample.sample_rate;
    let gap = (0.05 / block).ceil() as usize;

    let mut hits: Vec<(usize, f32)> = Vec::new();
    for (i, &s) in strength.iter().enumerate() {
        let around = &strength[i.saturating_sub(2)..(i + 3).min(strength.len())];
        if s < threshold || around.iter().any(|&o| o > s) {
            continue;
        }
        match hits.last_mut() {
            Some(prev) if i - prev.0 < gap => {
                if s > prev.1 {
                    *prev = (i, s);
                }
            }
            _ => hits.push((i, s)),
        }
    }
    hits.sort_by(|a, b| b.1.total_cmp(&a.1));
    // A sound before the first hit is a slice of its own, so there is always one at 0.
    let early = (0.03 / block) as usize;
    hits.retain(|h| h.0 > early);
    hits.truncate(max - 1);
    let mut out: Vec<f32> = hits.iter().map(|h| refine(sample, h.0 * HOP) as f32 / sample.sample_rate).collect();
    out.push(0.0);
    out.sort_by(f32::total_cmp);
    out
}

/// The exact frame a hit found in the block at `block` starts: just before the sound rises.
fn refine(sample: &SampleData, block: usize) -> usize {
    let from = block.saturating_sub(HOP);
    let to = (block + HOP).min(sample.len());
    let level = |i: usize| sample.left[i].abs().max(sample.right[i].abs());
    let before = (from.saturating_sub(HOP)..from).map(level).fold(0.0f32, f32::max);
    let peak = (from..to).map(level).fold(0.0f32, f32::max);
    let rise = before + (peak - before) * 0.15;
    let first = (from..to).find(|&i| level(i) > rise).unwrap_or(block);
    first.saturating_sub((sample.sample_rate * 0.001) as usize)
}

/// The tempo of a rhythmic recording in beats per minute, if one can be heard. Tempos an octave
/// apart fit equally well; the one nearest to 120 is given.
pub fn guess_tempo(sample: &SampleData) -> Option<f32> {
    let strength = onset_strength(sample);
    let rate = sample.sample_rate as f64 / HOP as f64;
    let seconds = sample.len() as f64 / sample.sample_rate as f64;
    if seconds < 1.0 {
        return None;
    }
    let strength = &strength[..strength.len().min((rate * 60.0) as usize)];
    let mean = strength.iter().sum::<f32>() / strength.len() as f32;
    let x: Vec<f32> = strength.iter().map(|s| s - mean).collect();
    let energy: f32 = x.iter().map(|v| v * v).sum::<f32>();
    if energy < 1e-3 {
        return None;
    }
    let similar = |lag: f64| -> f64 {
        let (whole, part) = (lag.floor() as usize, lag.fract() as f32);
        if whole + 1 >= x.len() {
            return 0.0;
        }
        let sum: f32 = (0..x.len() - whole - 1).map(|i| x[i] * (x[i + whole] * (1.0 - part) + x[i + whole + 1] * part)).sum();
        sum as f64 / energy as f64
    };
    // Several beats at once: that is what makes a tempo exact.
    let score = |bpm: f64| -> f64 {
        let beat = rate * 60.0 / bpm;
        let heard: f64 = [1.0, 2.0, 4.0].iter().map(|n| similar(beat * n)).sum();
        heard * (-0.5 * ((bpm / 120.0).log2() / 0.7).powi(2)).exp()
    };
    let mut best = (0.0, 0.0);
    let mut bpm = 70.0;
    while bpm < 180.0 {
        let s = score(bpm);
        if s > best.0 {
            best = (s, bpm);
        }
        bpm += 0.25;
    }
    if best.0 < 0.15 {
        return None;
    }
    // A loop is a whole number of beats long. If one fits, its length says the tempo exactly.
    let beats = seconds * best.1 / 60.0;
    let whole = beats.round();
    if whole >= 2.0 && whole <= 256.0 {
        let exact = whole * 60.0 / seconds;
        if (exact - best.1).abs() / best.1 < 0.02 {
            return Some(((exact * 100.0).round() / 100.0) as f32);
        }
    }
    Some(best.1.round() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 44_100.0;

    fn mono(data: Vec<f32>) -> SampleData {
        SampleData { left: Arc::new(data.clone()), right: Arc::new(data), sample_rate: SR }
    }

    fn sine(hz: f32, seconds: f32) -> SampleData {
        mono((0..(SR * seconds) as usize).map(|i| (std::f32::consts::TAU * hz * i as f32 / SR).sin() * 0.5).collect())
    }

    /// Decaying noise bursts at the given times.
    fn hits(times: &[f32], seconds: f32) -> SampleData {
        let mut data = vec![0.0f32; (SR * seconds) as usize];
        let mut seed = 1u32;
        for t in times {
            let at = (t * SR) as usize;
            for i in 0..(SR * 0.08) as usize {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if let Some(d) = data.get_mut(at + i) {
                    *d += (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * 0.7 * (-(i as f32) / (SR * 0.015)).exp();
                }
            }
        }
        mono(data)
    }

    /// Frequency by counting rising zero crossings, away from the ends.
    fn pitch(s: &SampleData) -> f32 {
        let x = &s.left[4_000..s.len() - 4_000];
        let cross: Vec<f32> = (1..x.len()).filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0).map(|i| i as f32 - x[i] / (x[i] - x[i - 1])).collect();
        (cross.len() - 1) as f32 * SR / (cross[cross.len() - 1] - cross[0])
    }

    #[test]
    fn stretching_changes_the_length_and_keeps_the_pitch() {
        for hz in [110.0, 440.0, 1_567.0] {
            let s = sine(hz, 2.0);
            for ratio in [0.5, 0.8, 1.25, 2.0] {
                let out = stretch(&s, ratio);
                assert_eq!(out.len(), (s.len() as f64 * ratio).round() as usize);
                let cents = 1200.0 * (pitch(&out) / hz).log2();
                assert!(cents.abs() < 5.0, "{hz} Hz x{ratio}: {cents} cents off");
                let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
                let db = 20.0 * (rms(&out.left[2_000..out.len() - 2_000]) / rms(&s.left)).log10();
                assert!(db.abs() < 0.5, "{hz} Hz x{ratio}: level off by {db} dB");
            }
        }
    }

    #[test]
    fn a_ratio_of_one_is_the_same_audio() {
        let s = sine(440.0, 0.2);
        assert!(Arc::ptr_eq(&stretch(&s, 1.0).left, &s.left));
    }

    #[test]
    fn very_short_and_odd_input_does_not_fail() {
        for n in [1, 2, 100, 900, 2_000] {
            for ratio in [0.25, 0.9, 4.0, f64::NAN] {
                stretch(&mono(vec![0.1; n]), ratio);
            }
            detect_hits(&mono(vec![0.1; n]), 0.5, 64);
            guess_tempo(&mono(vec![0.0; n]));
        }
    }

    #[test]
    fn hits_move_with_the_stretch() {
        let out = stretch(&hits(&[0.5, 1.0, 1.5], 2.0), 1.5);
        let found = detect_hits(&out, 0.3, 64);
        for want in [0.75, 1.5, 2.25] {
            assert!(found.iter().any(|t| (t - want).abs() < 0.03), "{want} not in {found:?}");
        }
    }

    #[test]
    fn finds_every_hit_where_it_starts() {
        let times = [0.0, 0.25, 0.5, 0.8125, 1.0, 1.5];
        let found = detect_hits(&hits(&times, 2.0), 0.5, 64);
        assert_eq!(found.len(), times.len(), "{found:?}");
        for (f, t) in found.iter().zip(times) {
            assert!((f - t).abs() < 0.004, "{f} instead of {t}");
        }
        assert_eq!(detect_hits(&hits(&times, 2.0), 0.5, 3).len(), 3);
        assert_eq!(detect_hits(&mono(vec![0.0; 44_100]), 1.0, 64), [0.0]);
    }

    #[test]
    fn hears_the_tempo_of_a_loop() {
        for bpm in [90.0f32, 124.0, 140.0, 172.0] {
            let beat = 60.0 / bpm;
            let times: Vec<f32> = (0..8).map(|i| i as f32 * beat).collect();
            let got = guess_tempo(&hits(&times, 8.0 * beat)).expect("a tempo");
            let ratio = got / bpm;
            assert!([0.5, 1.0, 2.0].iter().any(|k| (ratio / k - 1.0).abs() < 0.01), "{bpm}: got {got}");
        }
        assert_eq!(guess_tempo(&mono(vec![0.0; 100_000])), None);
    }
}
