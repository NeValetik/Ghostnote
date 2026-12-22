//! Changes the pitch of a voice without changing who is singing.
//!
//! The voice is cut into grains, two periods long and centred on the pulses of the vocal cords,
//! and the grains are laid out again closer together or further apart (PSOLA). The shape of a
//! grain is the sound of the mouth, and it stays as it was. Consonants, breaths and silence come
//! out untouched.

use super::pitch::{PitchTracker, voice_range};

const RING: usize = 1 << 14;
const MASK: usize = RING - 1;
const MARKS: usize = 64;

/// One pulse of the voice.
#[derive(Clone, Copy, Default)]
struct Mark {
    at: f64,
    period: f32,
}

/// Listens to the voice and finds its pulses. Shared by every shifted copy.
pub struct VoiceAnalysis {
    pub tracker: PitchTracker,
    left: Vec<f32>,
    right: Vec<f32>,
    mono: Vec<f32>,
    n: i64,
    longest: usize,
    /// Spare samples on top of the grains, for interpolation and for lining marks up.
    margin: usize,
    unvoiced_step: f64,
    marks: [Mark; MARKS],
    marks_len: usize,
    /// How far marks have been looked for.
    searched: f64,
}

impl VoiceAnalysis {
    pub fn new(sr: f32, voice: f32) -> Self {
        let range = voice_range(voice);
        let longest = ((sr / range.0) as usize + 1).min(RING / 4);
        Self {
            tracker: PitchTracker::new(sr, range),
            left: vec![0.0; RING],
            right: vec![0.0; RING],
            mono: vec![0.0; RING],
            n: 0,
            longest,
            margin: 64 + longest / 8,
            unvoiced_step: (sr as f64 * 0.004).round(),
            marks: [Mark::default(); MARKS],
            marks_len: 0,
            searched: 0.0,
        }
    }

    /// Samples between what goes in and what comes out.
    pub fn latency(&self) -> usize {
        2 * self.longest + self.margin
    }

    pub fn push(&mut self, l: f32, r: f32) {
        let i = self.n as usize & MASK;
        self.left[i] = l;
        self.right[i] = r;
        self.mono[i] = (l + r) * 0.5;
        self.tracker.push(self.mono[i]);
        self.n += 1;
    }

    /// Finds the pulses that have arrived in full.
    fn find_marks(&mut self) {
        loop {
            let last = self.last_mark();
            let going = last.period > 0.0;
            let from = if going { last.at } else { self.searched };
            let period = self.tracker.period_at(from);
            let ready = |to: f64| to + self.longest as f64 * 0.5 + 8.0 < self.n as f64;
            if period <= 0.0 {
                let next = from + self.unvoiced_step;
                if !ready(next) {
                    return;
                }
                self.searched = next;
                self.forget_voice();
                continue;
            }
            let p = period as f64;
            if !ready(from + p * 1.1) {
                return;
            }
            let at = if going { self.line_up(last.at, from + p, period) } else { self.loudest(from, p) };
            self.searched = at;
            self.add_mark(Mark { at, period });
        }
    }

    fn last_mark(&self) -> Mark {
        if self.marks_len == 0 { Mark::default() } else { self.marks[self.marks_len - 1] }
    }

    /// Marks an end of singing, so the next note starts with a fresh pulse.
    fn forget_voice(&mut self) {
        if self.last_mark().period > 0.0 {
            self.add_mark(Mark { at: self.searched, period: 0.0 });
        }
    }

    fn add_mark(&mut self, m: Mark) {
        if self.marks_len == MARKS {
            self.marks.copy_within(1.., 0);
            self.marks_len -= 1;
        }
        self.marks[self.marks_len] = m;
        self.marks_len += 1;
    }

    /// The highest peak within one period: where a pulse is.
    fn loudest(&self, from: f64, period: f64) -> f64 {
        let start = from as i64;
        let end = (from + period) as i64;
        (start..end)
            .filter(|i| *i >= 0)
            .max_by(|a, b| self.mono[*a as usize & MASK].abs().total_cmp(&self.mono[*b as usize & MASK].abs()))
            .unwrap_or(start) as f64
    }

    /// Moves a predicted mark so that it sits on its wave exactly like the mark before it.
    fn line_up(&self, before: f64, predicted: f64, period: f32) -> f64 {
        let reach = (period * 0.08).ceil() as i64 + 1;
        let half = (period * 0.5) as i64;
        let a = before.round() as i64;
        let b = predicted.round() as i64;
        let oldest = self.n - RING as i64 + 4;
        if a - half - reach < oldest.max(0) {
            return predicted;
        }
        let cost = |shift: i64| -> f32 {
            (-half..half)
                .map(|i| {
                    let e = self.mono[(a + i) as usize & MASK] - self.mono[(b + shift + i) as usize & MASK];
                    e * e
                })
                .sum()
        };
        let mut best = (0, cost(0));
        for shift in -reach..=reach {
            let c = cost(shift);
            if c < best.1 {
                best = (shift, c);
            }
        }
        let (l, r) = (cost(best.0 - 1), cost(best.0 + 1));
        let d = l - 2.0 * best.1 + r;
        let fine = if d > 1.0e-12 { (0.5 * (l - r) / d).clamp(-0.5, 0.5) } else { 0.0 };
        // The mark before is compared at a whole sample; carry its fraction along.
        (b + best.0) as f64 + fine as f64 + (before - a as f64)
    }

    /// The pulse nearest to `t`, if something is sung there.
    fn mark_near(&self, t: f64) -> Option<Mark> {
        let list = &self.marks[..self.marks_len];
        let after = list.partition_point(|m| m.at <= t);
        let a = after.checked_sub(1).map(|i| list[i]);
        let b = list.get(after).copied();
        let best = match (a, b) {
            (Some(a), Some(b)) if a.period > 0.0 && b.period > 0.0 => {
                if t - a.at <= b.at - t { a } else { b }
            }
            (Some(a), _) if a.period > 0.0 => a,
            (_, Some(b)) => b,
            _ => return None,
        };
        (best.period > 0.0 && (best.at - t).abs() <= best.period as f64).then_some(best)
    }

    /// The signal between samples (cubic interpolation).
    #[inline]
    fn read(buf: &[f32], at: f64) -> f32 {
        let i = at.floor();
        let u = (at - i) as f32;
        let i = i as i64 as usize;
        if u == 0.0 {
            return buf[i & MASK];
        }
        let (a, b, c, d) = (buf[i.wrapping_sub(1) & MASK], buf[i & MASK], buf[(i + 1) & MASK], buf[(i + 2) & MASK]);
        b + 0.5 * u * (c - a + u * (2.0 * a - 5.0 * b + 4.0 * c - d + u * (3.0 * (b - c) + d - a)))
    }
}

/// How one grain is to be sung.
#[derive(Clone, Copy)]
pub struct Sung {
    /// Output pitch over input pitch.
    pub ratio: f32,
    /// Size of the mouth: above 1 is smaller and brighter, below 1 bigger and darker.
    pub formant: f32,
    pub gain: f32,
}

/// One copy of the voice at its own pitch.
pub struct ShiftedVoice {
    left: Vec<f32>,
    right: Vec<f32>,
    weight: Vec<f32>,
    /// Where the next grain goes, in input time.
    next: f64,
    voiced: bool,
}

impl ShiftedVoice {
    pub fn new() -> Self {
        Self { left: vec![0.0; RING], right: vec![0.0; RING], weight: vec![0.0; RING], next: 0.0, voiced: false }
    }

    /// Lays out every grain the next output sample needs. `sing` gets the sung period (in
    /// samples) and the seconds since the last grain and says how to sing it.
    fn lay(&mut self, a: &VoiceAnalysis, mut sing: impl FnMut(Option<f32>, f64) -> Sung) {
        let until = (a.n - a.longest as i64 - (a.margin - 20) as i64) as f64;
        while self.next <= until {
            match a.mark_near(self.next) {
                Some(mut mark) => {
                    if !self.voiced {
                        // Start on the pulse itself, so the note begins exactly as it was sung.
                        if mark.at < self.next {
                            mark = a.mark_near(mark.at + mark.period as f64).filter(|m| m.at >= self.next).unwrap_or(mark);
                        }
                        self.next = self.next.max(mark.at);
                        self.voiced = true;
                    }
                    let sung = sing(Some(mark.period), mark.period as f64);
                    let f = sung.formant.clamp(0.5, 2.0);
                    let half = mark.period / f.max(1.0);
                    self.grain(a, self.next, mark.at, half, f, sung.gain);
                    self.next += (mark.period / sung.ratio.clamp(0.25, 4.0)) as f64;
                }
                None => {
                    if self.voiced {
                        // Consonants come out sample for sample.
                        self.next = self.next.round();
                        self.voiced = false;
                    }
                    let sung = sing(None, a.unvoiced_step);
                    self.grain(a, self.next, self.next, a.unvoiced_step as f32, 1.0, sung.gain);
                    self.next += a.unvoiced_step;
                }
            }
        }
    }

    fn grain(&mut self, a: &VoiceAnalysis, to: f64, from: f64, half: f32, formant: f32, gain: f32) {
        let first = (to - half as f64).ceil() as i64;
        let last = (to + half as f64).floor() as i64;
        let step = std::f32::consts::PI / half;
        for m in first.max(0)..=last {
            let k = m as f64 - to;
            let w = 0.5 + 0.5 * (k as f32 * step).cos();
            let at = from + k * formant as f64;
            if at < 2.0 {
                continue;
            }
            let i = m as usize & MASK;
            self.left[i] += w * gain * VoiceAnalysis::read(&a.left, at);
            self.right[i] += w * gain * VoiceAnalysis::read(&a.right, at);
            self.weight[i] += w;
        }
    }

    /// Takes the finished sample `m` out.
    fn take(&mut self, m: i64) -> (f32, f32) {
        if m < 0 {
            return (0.0, 0.0);
        }
        let i = m as usize & MASK;
        // Overlapping grains add up to more than one; gaps between them are left as gaps.
        let g = 1.0 / self.weight[i].max(0.5);
        let out = (self.left[i] * g, self.right[i] * g);
        self.left[i] = 0.0;
        self.right[i] = 0.0;
        self.weight[i] = 0.0;
        out
    }
}

/// A voice and its shifted copies.
pub struct VoiceShifter<const V: usize> {
    pub analysis: VoiceAnalysis,
    voices: [ShiftedVoice; V],
}

impl<const V: usize> VoiceShifter<V> {
    pub fn new(sr: f32, voice: f32) -> Self {
        Self { analysis: VoiceAnalysis::new(sr, voice), voices: std::array::from_fn(|_| ShiftedVoice::new()) }
    }

    pub fn latency(&self) -> usize {
        self.analysis.latency()
    }

    /// One sample in, one sample of every copy out, [`latency`](Self::latency) samples later.
    /// `sing(copy, period, elapsed)` says how to sing each grain; the period is `None` where
    /// nothing is sung.
    #[inline]
    pub fn process(&mut self, l: f32, r: f32, mut sing: impl FnMut(usize, Option<f32>, f64) -> Sung) -> [(f32, f32); V] {
        self.analysis.push(l, r);
        // Grains are far longer than this; there is no need to look at every sample.
        if self.analysis.n & 15 == 0 {
            self.analysis.find_marks();
            for (v, voice) in self.voices.iter_mut().enumerate() {
                voice.lay(&self.analysis, |p, t| sing(v, p, t));
            }
        }
        let m = self.analysis.n - 1 - self.latency() as i64;
        std::array::from_fn(|v| self.voices[v].take(m))
    }

    /// The input as it was, at the same delay as the copies.
    pub fn dry(&self) -> (f32, f32) {
        let m = self.analysis.n - 1 - self.latency() as i64;
        if m < 0 { (0.0, 0.0) } else { (self.analysis.left[m as usize & MASK], self.analysis.right[m as usize & MASK]) }
    }
}
