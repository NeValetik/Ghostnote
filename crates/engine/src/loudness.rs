//! Loudness metering after ITU-R BS.1770-4 / EBU R128: momentary (400 ms), short-term (3 s) and
//! gated integrated loudness in LUFS.
//!
//! The meter never allocates, so the audio thread can feed it directly. For offline files use
//! [`measure`].

/// What the meters show for silence (and for anything quieter than the absolute gate).
pub const LUFS_FLOOR: f32 = -120.0;

const ABSOLUTE_GATE: f64 = -70.0;
const RELATIVE_GATE_LU: f64 = -10.0;
/// Histogram of gating blocks: 0.1 LU bins from -70 to +30 LUFS.
const BINS: usize = 1000;
const BIN_WIDTH: f64 = 0.1;
/// A gating block is 400 ms, stepped every 100 ms (75 % overlap).
const SUB_BLOCKS_MOMENTARY: usize = 4;
const SUB_BLOCKS_SHORT_TERM: usize = 30;

#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    /// The BS.1770 "pre" filter: a high shelf of about +4 dB above 1.5 kHz (head response).
    fn shelf(sample_rate: f64) -> Self {
        let f0 = 1681.974450955533;
        let gain_db = 3.999843853973347;
        let q = 0.7071752369554196;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let vh = 10f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// The BS.1770 "RLB" filter: a high-pass around 38 Hz.
    fn high_pass(sample_rate: f64) -> Self {
        let f0 = 38.13547087602444;
        let q = 0.5003270373238773;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: 1.0,
            b1: -2.0,
            b2: 1.0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }
}

fn lufs(energy: f64) -> f64 {
    if energy <= 0.0 { f64::NEG_INFINITY } else { -0.691 + 10.0 * energy.log10() }
}

fn bin_of(l: f64) -> usize {
    (((l - ABSOLUTE_GATE) / BIN_WIDTH).floor().max(0.0) as usize).min(BINS - 1)
}

/// A stereo loudness meter.
#[derive(Debug, Clone)]
pub struct LoudnessMeter {
    shelf: [Biquad; 2],
    high_pass: [Biquad; 2],
    sub_len: usize,
    sub_count: usize,
    sub_energy: f64,
    /// Mean energy of the last 100 ms sub-blocks, newest overwriting oldest.
    ring: [f64; SUB_BLOCKS_SHORT_TERM],
    ring_pos: usize,
    ring_filled: usize,
    hist_count: [u32; BINS],
    hist_energy: [f64; BINS],
    momentary: f32,
    short_term: f32,
}

impl LoudnessMeter {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0) as f64;
        Self {
            shelf: [Biquad::shelf(sr); 2],
            high_pass: [Biquad::high_pass(sr); 2],
            sub_len: ((sr * 0.1).round() as usize).max(1),
            sub_count: 0,
            sub_energy: 0.0,
            ring: [0.0; SUB_BLOCKS_SHORT_TERM],
            ring_pos: 0,
            ring_filled: 0,
            hist_count: [0; BINS],
            hist_energy: [0.0; BINS],
            momentary: LUFS_FLOOR,
            short_term: LUFS_FLOOR,
        }
    }

    /// Forgets everything, including the integrated value.
    pub fn reset(&mut self) {
        let fresh = Self {
            shelf: [Biquad { z1: 0.0, z2: 0.0, ..self.shelf[0] }; 2],
            high_pass: [Biquad { z1: 0.0, z2: 0.0, ..self.high_pass[0] }; 2],
            sub_len: self.sub_len,
            sub_count: 0,
            sub_energy: 0.0,
            ring: [0.0; SUB_BLOCKS_SHORT_TERM],
            ring_pos: 0,
            ring_filled: 0,
            hist_count: [0; BINS],
            hist_energy: [0.0; BINS],
            momentary: LUFS_FLOOR,
            short_term: LUFS_FLOOR,
        };
        *self = fresh;
    }

    /// Feeds one stereo sample.
    #[inline]
    pub fn process(&mut self, left: f32, right: f32) {
        let l = self.high_pass[0].run(self.shelf[0].run(left as f64));
        let r = self.high_pass[1].run(self.shelf[1].run(right as f64));
        self.sub_energy += l * l + r * r;
        self.sub_count += 1;
        if self.sub_count >= self.sub_len {
            let energy = self.sub_energy / self.sub_len as f64;
            self.sub_energy = 0.0;
            self.sub_count = 0;
            self.finish_sub_block(energy);
        }
    }

    fn mean_of_last(&self, n: usize) -> f64 {
        let n = n.min(self.ring_filled);
        if n == 0 {
            return 0.0;
        }
        let mut sum = 0.0;
        for i in 0..n {
            sum += self.ring[(self.ring_pos + SUB_BLOCKS_SHORT_TERM - 1 - i) % SUB_BLOCKS_SHORT_TERM];
        }
        sum / n as f64
    }

    fn finish_sub_block(&mut self, energy: f64) {
        self.ring[self.ring_pos] = energy;
        self.ring_pos = (self.ring_pos + 1) % SUB_BLOCKS_SHORT_TERM;
        self.ring_filled = (self.ring_filled + 1).min(SUB_BLOCKS_SHORT_TERM);

        let momentary = self.mean_of_last(SUB_BLOCKS_MOMENTARY);
        let short = self.mean_of_last(SUB_BLOCKS_SHORT_TERM);
        self.momentary = (lufs(momentary) as f32).max(LUFS_FLOOR);
        self.short_term = (lufs(short) as f32).max(LUFS_FLOOR);

        // Only full 400 ms blocks count towards the integrated value.
        if self.ring_filled >= SUB_BLOCKS_MOMENTARY {
            let l = lufs(momentary);
            if l > ABSOLUTE_GATE {
                let bin = bin_of(l);
                self.hist_count[bin] += 1;
                self.hist_energy[bin] += momentary;
            }
        }
    }

    /// Loudness of the last 400 ms.
    pub fn momentary(&self) -> f32 {
        self.momentary
    }

    /// Loudness of the last 3 s.
    pub fn short_term(&self) -> f32 {
        self.short_term
    }

    /// Gated loudness of everything since the last reset, or [`LUFS_FLOOR`] before anything
    /// above the gate has played.
    pub fn integrated(&self) -> f32 {
        let (mut count, mut energy) = (0u64, 0.0f64);
        for b in 0..BINS {
            count += self.hist_count[b] as u64;
            energy += self.hist_energy[b];
        }
        if count == 0 {
            return LUFS_FLOOR;
        }
        let threshold = lufs(energy / count as f64) + RELATIVE_GATE_LU;
        let (mut gated_count, mut gated_energy) = (0u64, 0.0f64);
        for b in bin_of(threshold)..BINS {
            gated_count += self.hist_count[b] as u64;
            gated_energy += self.hist_energy[b];
        }
        if gated_count == 0 {
            return LUFS_FLOOR;
        }
        (lufs(gated_energy / gated_count as f64) as f32).max(LUFS_FLOOR)
    }
}

/// The loudness of a finished render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Gated programme loudness; `None` when nothing was above the gate.
    pub integrated: Option<f32>,
    /// Loudest 400 ms and 3 s windows.
    pub momentary_max: f32,
    pub short_term_max: f32,
    /// Highest sample, in dBFS (`f32::NEG_INFINITY` for silence).
    pub sample_peak_db: f32,
}

/// Measures a stereo buffer.
pub fn measure(left: &[f32], right: &[f32], sample_rate: u32) -> Loudness {
    let mut meter = LoudnessMeter::new(sample_rate as f32);
    let (mut momentary_max, mut short_max) = (LUFS_FLOOR, LUFS_FLOOR);
    let mut peak = 0.0f32;
    let step = meter.sub_len;
    for (i, (&l, &r)) in left.iter().zip(right).enumerate() {
        meter.process(l, r);
        peak = peak.max(l.abs()).max(r.abs());
        if (i + 1) % step == 0 {
            momentary_max = momentary_max.max(meter.momentary());
            short_max = short_max.max(meter.short_term());
        }
    }
    let integrated = meter.integrated();
    Loudness {
        integrated: (integrated > LUFS_FLOOR).then_some(integrated),
        momentary_max,
        short_term_max: short_max,
        sample_peak_db: if peak > 0.0 { 20.0 * peak.log10() } else { f32::NEG_INFINITY },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(sr: u32, seconds: f32, hz: f32, amp: f32) -> Vec<f32> {
        (0..(sr as f32 * seconds) as usize)
            .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin())
            .collect()
    }

    #[test]
    fn a_stereo_1khz_sine_reads_its_level_in_lufs() {
        // EBU Tech 3341: a 1 kHz sine at -20 dBFS in both channels is -20 LUFS.
        for sr in [44_100, 48_000, 96_000] {
            let s = sine(sr, 8.0, 1000.0, 0.1);
            let l = measure(&s, &s, sr);
            let i = l.integrated.expect("loud enough");
            assert!((i - (-20.0)).abs() < 0.15, "{sr} Hz: integrated {i}");
            assert!((l.momentary_max - (-20.0)).abs() < 0.15, "momentary {}", l.momentary_max);
            assert!((l.short_term_max - (-20.0)).abs() < 0.15, "short-term {}", l.short_term_max);
            assert!((l.sample_peak_db - (-20.0)).abs() < 0.1);
        }
    }

    #[test]
    fn silence_has_no_loudness() {
        let z = vec![0.0f32; 48_000 * 3];
        let l = measure(&z, &z, 48_000);
        assert_eq!(l.integrated, None);
        assert_eq!(l.momentary_max, LUFS_FLOOR);
        assert_eq!(l.sample_peak_db, f32::NEG_INFINITY);
    }

    #[test]
    fn quiet_passages_are_gated_out_of_the_integrated_value() {
        let sr = 48_000;
        let loud = sine(sr, 10.0, 1000.0, 0.1);
        let alone = measure(&loud, &loud, sr).integrated.unwrap();
        // The same programme followed by a very quiet tail (below the -10 LU relative gate).
        let mut with_tail = loud.clone();
        with_tail.extend(sine(sr, 20.0, 1000.0, 0.001));
        let gated = measure(&with_tail, &with_tail, sr).integrated.unwrap();
        // A few 400 ms blocks straddle the cut and are legitimately counted, hence the tolerance.
        assert!((alone - gated).abs() < 0.1, "{alone} vs {gated}");
    }

    #[test]
    fn low_frequencies_count_for_less_than_mid_frequencies() {
        let sr = 48_000;
        let mid = sine(sr, 6.0, 1000.0, 0.1);
        let low = sine(sr, 6.0, 30.0, 0.1);
        let m = measure(&mid, &mid, sr).integrated.unwrap();
        let l = measure(&low, &low, sr).integrated.unwrap();
        assert!(l < m - 5.0, "30 Hz at {l}, 1 kHz at {m}: the RLB high-pass should cut the lows");
    }

    #[test]
    fn the_meter_follows_changes_and_resets() {
        let sr = 48_000;
        let mut meter = LoudnessMeter::new(sr as f32);
        for x in sine(sr, 5.0, 1000.0, 0.1) {
            meter.process(x, x);
        }
        assert!((meter.momentary() - (-20.0)).abs() < 0.2);
        for _ in 0..(sr as usize) {
            meter.process(0.0, 0.0);
        }
        assert_eq!(meter.momentary(), LUFS_FLOOR, "a second of silence empties the 400 ms window");
        assert!(meter.integrated() > LUFS_FLOOR, "but the programme is remembered");
        meter.reset();
        assert_eq!(meter.integrated(), LUFS_FLOOR);
    }
}
