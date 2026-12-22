//! Built-in plucked-string instrument (`org.depeche.pluck`): a Karplus-Strong string with a
//! tuned fractional delay, a pick-position comb and an optional drive stage, so one instrument
//! covers nylon, steel and (with Drive up) rough electric guitar, and plucked bass in the low
//! octaves. Unlike the VST guitars it renders in the command-line tool too.

use dspf_api::{
    DspfCategory, DspfEvent, DspfEventKind, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata,
    midi_to_hz,
};

pub const PLUCK_ID: &str = "org.depeche.pluck";

const MAX_VOICES: usize = 12;
/// Lowest string frequency; below this the delay line would need to be longer than we allocate.
const MIN_HZ: f32 = 20.0;

const PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Brightness", "%", 0.0, 100.0, 55.0),
    ParamSpec::new(1, "Decay", "s", 0.2, 10.0, 2.6),
    ParamSpec::new(2, "Pick Position", "%", 5.0, 50.0, 22.0),
    ParamSpec::new(3, "Tone", "Hz", 500.0, 12000.0, 6500.0),
    ParamSpec::new(4, "Drive", "%", 0.0, 100.0, 0.0),
    ParamSpec::new(5, "Release", "ms", 10.0, 1500.0, 140.0),
];

/// Phase delay in samples at angular frequency `omega` of the first-order allpass
/// `(c + z^-1) / (1 + c z^-1)`, which is `(1 - c) / (1 + c)` at DC and drifts upward with pitch.
fn phase_delay(omega: f32, c: f32) -> f32 {
    let (s, c0) = omega.sin_cos();
    let arg = (-s).atan2(c + c0) - (-c * s).atan2(1.0 + c * c0);
    -arg / omega
}

struct Voice {
    active: bool,
    releasing: bool,
    note: u8,
    gain: f32,
    pan: f32,
    /// The string: `len` samples are in use.
    buf: Vec<f32>,
    len: usize,
    idx: usize,
    /// Side weight of the loop lowpass: 0 keeps every harmonic, 0.25 damps the most.
    damp: f32,
    /// Loop gain per round trip, from the Decay time.
    loop_gain: f32,
    /// First-order allpass that tunes the fractional part of the delay.
    ap_c: f32,
    ap_x1: f32,
    ap_y1: f32,
    tone_state: f32,
    /// The string's previous output sample: the second tap of the loop lowpass.
    prev_out: f32,
    release_env: f32,
    follower: f32,
    age: u64,
    started: u64,
    /// The last two samples of the string, and how far between them a bent one is.
    last: f32,
    before: f32,
    between: f32,
}

impl Voice {
    fn new(capacity: usize) -> Self {
        Self {
            active: false,
            releasing: false,
            note: 0,
            gain: 0.0,
            pan: 0.0,
            buf: vec![0.0; capacity],
            len: 2,
            idx: 0,
            damp: 0.1,
            loop_gain: 0.99,
            ap_c: 0.0,
            ap_x1: 0.0,
            ap_y1: 0.0,
            tone_state: 0.0,
            prev_out: 0.0,
            release_env: 1.0,
            follower: 0.0,
            age: 0,
            started: 0,
            last: 0.0,
            before: 0.0,
            between: 0.0,
        }
    }

    /// The string's next sample.
    #[inline]
    fn turn(&mut self) -> f32 {
        let next = if self.idx + 1 >= self.len { 0 } else { self.idx + 1 };
        // Output tap is the string itself.
        let cur = self.buf[self.idx];
        // Loop: two-tap lowpass, loss, then the tuning allpass.
        let lp = (1.0 - 2.0 * self.damp) * cur + self.damp * (self.prev_out + self.buf[next]);
        self.prev_out = cur;
        let damped = lp * self.loop_gain;
        let ap = self.ap_c * damped + self.ap_x1 - self.ap_c * self.ap_y1;
        self.ap_x1 = damped;
        self.ap_y1 = ap;
        self.buf[self.idx] = ap;
        self.idx = next;
        cur
    }
}

pub struct PluckSynth {
    sample_rate: f32,
    brightness: f32,
    decay_s: f32,
    pick_pos: f32,
    tone_hz: f32,
    drive: f32,
    release_ms: f32,
    voices: Vec<Voice>,
    counter: u64,
    rng: u32,
    /// What the pitch wheel multiplies frequencies by.
    bend: f32,
}

impl PluckSynth {
    fn capacity(sr: f32) -> usize {
        (sr / MIN_HZ) as usize + 8
    }

    fn noise(&mut self) -> f32 {
        // xorshift32: deterministic, so a render is reproducible.
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        self.counter = self.counter.wrapping_add(1);
        let slot = self
            .voices
            .iter()
            .position(|v| v.active && v.note == note)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .unwrap_or_else(|| {
                self.voices.iter().enumerate().min_by_key(|(_, v)| v.started).map(|(i, _)| i).unwrap_or(0)
            });

        let sr = self.sample_rate;
        let vel = velocity.clamp(0.05, 1.0);
        let hz = midi_to_hz(note).clamp(MIN_HZ, sr * 0.25);
        // A harder pick sounds brighter: velocity raises both the string's starting brightness
        // and how little the loop damps the upper harmonics.
        let bright = (self.brightness / 100.0) * (0.55 + 0.45 * vel);
        // Loop filter: a zero-phase 3-tap lowpass [c, 1-2c, c]. It adds no delay, and its loss grows
        // with frequency squared, so upper harmonics die first as on a real string.
        let damp = 0.25 * (1.0 - bright).clamp(0.0, 1.0);
        // Loop delay = D + the tuning allpass. The allpass is only `frac` samples at DC, so measure
        // what it really is at this pitch to keep high notes in tune.
        let omega = std::f32::consts::TAU * hz / sr;
        let period = sr / hz;
        let d = (period.round() as i64 - 1).max(2);
        let frac = period - d as f32; // in [0.5, 1.5)
        let mut frac_eff = frac;
        for _ in 0..4 {
            let c = (1.0 - frac_eff) / (1.0 + frac_eff);
            frac_eff = (frac_eff + frac - phase_delay(omega, c)).clamp(0.3, 1.9);
        }
        let frac = frac_eff;
        let len = (d as usize).min(self.voices[slot].buf.len() - 2);
        let period_s = period / sr;
        let loop_gain = 10f32.powf(-3.0 * period_s / self.decay_s.max(0.05));

        // Excitation: noise shaped to a few harmonics of the note (more of them for a bright,
        // hard pick), then a comb for the pick position.
        let cutoff = hz * (2.0 + 8.0 * bright);
        let a = (1.0 - (-std::f32::consts::TAU * cutoff / sr).exp()).clamp(0.01, 0.98);
        let mut poles = [0.0f32; 3];
        let mut tmp = Vec::with_capacity(len);
        for _ in 0..len {
            let mut x = self.noise();
            for p in &mut poles {
                *p += a * (x - *p);
                x = *p;
            }
            tmp.push(x);
        }
        let offset = ((self.pick_pos / 100.0) * len as f32).round() as usize;
        let mut sum_sq = 0.0f32;
        let v = &mut self.voices[slot];
        for i in 0..len {
            let shifted = if offset > 0 && i >= offset { tmp[i - offset] } else { 0.0 };
            let s = tmp[i] - shifted;
            v.buf[i] = s;
            sum_sq += s * s;
        }
        // Normalise so every string starts at the same level, then scale by velocity.
        let rms = (sum_sq / len as f32).sqrt().max(1e-6);
        for s in &mut v.buf[..len] {
            *s /= rms;
        }
        v.active = true;
        v.releasing = false;
        v.note = note;
        v.gain = vel * 0.22;
        v.pan = (((note as f32) - 60.0) / 48.0).clamp(-1.0, 1.0) * 0.25;
        v.len = len;
        v.idx = 0;
        v.damp = damp;
        v.loop_gain = loop_gain.min(0.9999);
        v.ap_c = (1.0 - frac) / (1.0 + frac);
        v.ap_x1 = 0.0;
        v.ap_y1 = 0.0;
        v.tone_state = 0.0;
        v.prev_out = 0.0;
        v.release_env = 1.0;
        v.follower = 1.0;
        v.age = 0;
        (v.last, v.before, v.between) = (0.0, 0.0, 0.0);
        v.started = self.counter;
    }

    fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active && v.note == note {
                v.releasing = true;
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active {
                v.releasing = true;
            }
        }
    }
}

impl DspfPlugin for PluckSynth {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: PLUCK_ID.into(),
            name: "Ghostnote Pluck".into(),
            vendor: "Ghostnote".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        Self {
            sample_rate: sr,
            brightness: 55.0,
            decay_s: 2.6,
            pick_pos: 22.0,
            tone_hz: 6500.0,
            drive: 0.0,
            release_ms: 140.0,
            voices: (0..MAX_VOICES).map(|_| Voice::new(Self::capacity(sr))).collect(),
            counter: 0,
            rng: 0x9E37_79B9,
            bend: 1.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        let cap = Self::capacity(self.sample_rate);
        self.voices = (0..MAX_VOICES).map(|_| Voice::new(cap)).collect();
    }

    fn params(&self) -> &[ParamSpec] {
        PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.brightness,
            1 => self.decay_s,
            2 => self.pick_pos,
            3 => self.tone_hz,
            4 => self.drive,
            5 => self.release_ms,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.brightness = value.clamp(0.0, 100.0),
            1 => self.decay_s = value.clamp(0.2, 10.0),
            2 => self.pick_pos = value.clamp(5.0, 50.0),
            3 => self.tone_hz = value.clamp(500.0, 12000.0),
            4 => self.drive = value.clamp(0.0, 100.0),
            5 => self.release_ms = value.clamp(10.0, 1500.0),
            _ => {}
        }
    }

    fn pitch_bend(&mut self, semitones: f32) {
        self.bend = 2f32.powf(semitones / 12.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[DspfEvent], _host: &DspfHostInfo) {
        let frames = left.len().min(right.len());
        let sr = self.sample_rate;
        let tone_a = 1.0 - (-std::f32::consts::TAU * self.tone_hz / sr).exp();
        let release_step = 1.0 / (self.release_ms * 0.001 * sr).max(1.0);
        let drive_gain = 1.0 + self.drive / 100.0 * 9.0;
        let drive_norm = if self.drive > 0.0 { 1.0 / drive_gain.tanh() } else { 1.0 };
        let mut ev_idx = 0;

        for i in 0..frames {
            while ev_idx < events.len() && events[ev_idx].sample_offset as usize <= i {
                let ev = &events[ev_idx];
                match ev.kind {
                    DspfEventKind::NoteOn => self.note_on(ev.note, ev.velocity),
                    DspfEventKind::NoteOff => self.note_off(ev.note),
                    DspfEventKind::AllNotesOff => self.all_notes_off(),
                    DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
                }
                ev_idx += 1;
            }

            let mut mix_l = 0.0f32;
            let mut mix_r = 0.0f32;
            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                // A bent string is the same one, run faster or slower.
                let out = if self.bend == 1.0 && v.between == 0.0 {
                    v.last = v.turn();
                    v.last
                } else {
                    v.between += self.bend;
                    while v.between >= 1.0 {
                        v.between -= 1.0;
                        v.before = v.last;
                        v.last = v.turn();
                    }
                    v.before + (v.last - v.before) * v.between
                };

                if v.releasing {
                    v.release_env -= release_step;
                    if v.release_env <= 0.0 {
                        v.active = false;
                        continue;
                    }
                }
                v.follower = v.follower.max(out.abs()) * 0.9995;
                v.age += 1;
                if v.age > (sr * 0.05) as u64 && v.follower < 1e-4 {
                    v.active = false;
                    continue;
                }

                v.tone_state += tone_a * (out - v.tone_state);
                let mut sig = v.tone_state;
                if self.drive > 0.0 {
                    sig = (sig * drive_gain).tanh() * drive_norm;
                }
                sig *= v.gain * v.release_env;
                mix_l += sig * (1.0 - v.pan);
                mix_r += sig * (1.0 + v.pan);
            }
            left[i] += mix_l;
            right[i] += mix_r;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(synth: &mut PluckSynth, note: u8, frames: usize) -> Vec<f32> {
        let host = DspfHostInfo { sample_rate: 44100.0, bpm: 120.0, is_playing: true };
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        synth.process(&mut l, &mut r, &[DspfEvent::note_on(0, note, 0.9)], &host);
        l
    }

    #[test]
    fn the_pitch_wheel_bends_the_string() {
        let pitch = |bend: f32| {
            let mut s = PluckSynth::create(44100.0);
            s.pitch_bend(bend);
            period_near(&render(&mut s, 57, 22050)[4410..], 44100.0 / 220.0 / 2f32.powf(bend / 12.0))
        };
        for bend in [-2.0, 0.0, 1.0, 2.0] {
            let cents = 1200.0 * (44100.0f32 / pitch(bend) / 220.0).log2() - bend * 100.0;
            assert!(cents.abs() < 6.0, "bent by {bend}: off by {cents} cents");
        }
    }

    /// Period of the strongest repeat in `x`, in samples. The lag is searched around eight
    /// periods and divided back down, which resolves a fraction of a sample.
    fn period_near(x: &[f32], guess: f32) -> f32 {
        const K: f32 = 8.0;
        let lo = (guess * K * 0.97) as usize;
        let hi = (guess * K * 1.03) as usize;
        let mut best = (lo, f32::MIN);
        for lag in lo..hi {
            let c: f32 = (0..x.len() - lag).map(|i| x[i] * x[i + lag]).sum();
            if c > best.1 {
                best = (lag, c);
            }
        }
        best.0 as f32 / K
    }

    #[test]
    fn plays_in_tune_across_the_range() {
        for note in [40u8, 52, 57, 64, 76] {
            let mut s = PluckSynth::create(44100.0);
            let x = render(&mut s, note, 16_384);
            let hz = midi_to_hz(note);
            let measured = 44100.0 / period_near(&x[1024..], 44100.0 / hz);
            let cents = 1200.0 * (measured / hz).log2().abs();
            assert!(cents < 8.0, "note {note}: {measured} Hz vs {hz} Hz ({cents:.1} cents off)");
        }
    }

    #[test]
    fn rings_then_dies_out_and_stays_finite() {
        let mut s = PluckSynth::create(44100.0);
        let x = render(&mut s, 52, 44100 * 2);
        assert!(x.iter().all(|v| v.is_finite()));
        let early = x[..4410].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let late = x[x.len() - 4410..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(early > 0.05, "too quiet: {early}");
        assert!(late < early, "does not decay");
        assert!(early < 1.0, "clips: {early}");
    }

    #[test]
    fn note_off_releases_and_frees_the_voice() {
        let mut s = PluckSynth::create(44100.0);
        let host = DspfHostInfo { sample_rate: 44100.0, bpm: 120.0, is_playing: true };
        let mut l = vec![0.0; 44100];
        let mut r = vec![0.0; 44100];
        s.process(&mut l, &mut r, &[DspfEvent::note_on(0, 60, 0.9), DspfEvent::note_off(2000, 60)], &host);
        assert!(l[30000..].iter().all(|v| v.abs() < 1e-6));
        assert!(s.voices.iter().all(|v| !v.active));
    }

    #[test]
    fn drive_stays_bounded() {
        let mut s = PluckSynth::create(48000.0);
        s.set_param(4, 100.0);
        let x = render(&mut s, 45, 20_000);
        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 1.0));
    }
}
