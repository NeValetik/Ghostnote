//! Built-in procedural drum instruments implementing `DspfPlugin`.

use std::f32::consts::TAU;

use dspf_api::{
    DspfCategory, DspfEvent, DspfEventKind, DspfHostInfo, DspfPlugin, ParamSpec, PluginMetadata,
};

/// Fast deterministic xorshift32 PRNG for audio-thread-safe noise synthesis.
#[derive(Clone)]
struct NoiseGen {
    state: u32,
}

impl NoiseGen {
    fn new(seed: u32) -> Self {
        Self {
            state: seed.max(1),
        }
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        // Map to [-1.0, 1.0]
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

// ============================================================================
// 1. Kick Drum (`org.depeche.kick`)
// ============================================================================

const KICK_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Pitch", "Hz", 32.0, 90.0, 48.0),
    ParamSpec::new(1, "Punch", "Hz", 40.0, 320.0, 170.0),
    ParamSpec::new(2, "Decay", "ms", 60.0, 700.0, 260.0),
    ParamSpec::new(3, "Drive", "%", 0.0, 100.0, 25.0),
];

pub struct KickSynth {
    sample_rate: f32,
    pitch_hz: f32,
    punch_hz: f32,
    decay_ms: f32,
    drive: f32,
    active: bool,
    phase: f32,
    age_samples: f32,
    velocity: f32,
    click_env: f32,
}

impl DspfPlugin for KickSynth {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.kick".into(),
            name: "Analog Kick".into(),
            vendor: "Depeche Studio".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            pitch_hz: 48.0,
            punch_hz: 170.0,
            decay_ms: 260.0,
            drive: 25.0,
            active: false,
            phase: 0.0,
            age_samples: 0.0,
            velocity: 1.0,
            click_env: 0.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.active = false;
        self.phase = 0.0;
        self.age_samples = 0.0;
    }

    fn params(&self) -> &[ParamSpec] {
        KICK_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.pitch_hz,
            1 => self.punch_hz,
            2 => self.decay_ms,
            3 => self.drive,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.pitch_hz = value.clamp(32.0, 90.0),
            1 => self.punch_hz = value.clamp(40.0, 320.0),
            2 => self.decay_ms = value.clamp(60.0, 700.0),
            3 => self.drive = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        _host: &DspfHostInfo,
    ) {
        let frames = left.len().min(right.len());
        let mut ev_idx = 0;

        for i in 0..frames {
            while ev_idx < events.len() && events[ev_idx].sample_offset as usize <= i {
                let ev = &events[ev_idx];
                match ev.kind {
                    DspfEventKind::NoteOn => {
                        self.active = true;
                        self.phase = 0.0;
                        self.age_samples = 0.0;
                        self.velocity = ev.velocity.clamp(0.05, 1.0);
                        self.click_env = 1.0;
                    }
                    DspfEventKind::AllNotesOff => {
                        self.active = false;
                    }
                    DspfEventKind::ParamChange => {
                        self.set_param(ev.param_id, ev.param_value);
                    }
                    DspfEventKind::NoteOff => {}
                }
                ev_idx += 1;
            }

            if !self.active {
                continue;
            }

            let t = self.age_samples / self.sample_rate;
            let decay_sec = (self.decay_ms * 0.001).max(0.02);
            let amp = (-t / (decay_sec * 0.45)).exp();
            if amp < 0.0005 {
                self.active = false;
                continue;
            }

            // Fast pitch envelope for punchy transient
            let pitch_env = (-t / 0.028).exp();
            let freq = self.pitch_hz + self.punch_hz * pitch_env;
            self.phase = (self.phase + TAU * freq / self.sample_rate) % TAU;

            // Subtle transient click
            let click = (self.phase * 3.0).sin() * self.click_env * 0.18;
            self.click_env *= (-1.0 / (self.sample_rate * 0.004)).exp();

            let raw = (self.phase.sin() * amp + click) * self.velocity;
            let drive_gain = 1.0 + (self.drive / 100.0) * 3.0;
            let sample = (raw * drive_gain).tanh() * 0.85;

            left[i] += sample;
            right[i] += sample;
            self.age_samples += 1.0;
        }
    }
}

// ============================================================================
// 2. Snare Drum (`org.depeche.snare`)
// ============================================================================

const SNARE_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Tone", "Hz", 110.0, 320.0, 185.0),
    ParamSpec::new(1, "Snappy", "%", 0.0, 100.0, 72.0),
    ParamSpec::new(2, "Decay", "ms", 50.0, 450.0, 165.0),
    ParamSpec::new(3, "Drive", "%", 0.0, 100.0, 20.0),
];

pub struct SnareSynth {
    sample_rate: f32,
    tone_hz: f32,
    snappy: f32,
    decay_ms: f32,
    drive: f32,
    active: bool,
    phase: f32,
    age_samples: f32,
    velocity: f32,
    noise: NoiseGen,
    hp_prev_in: f32,
    hp_prev_out: f32,
}

impl DspfPlugin for SnareSynth {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.snare".into(),
            name: "Crisp Snare".into(),
            vendor: "Depeche Studio".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            tone_hz: 185.0,
            snappy: 72.0,
            decay_ms: 165.0,
            drive: 20.0,
            active: false,
            phase: 0.0,
            age_samples: 0.0,
            velocity: 1.0,
            noise: NoiseGen::new(0x5A17_93E1),
            hp_prev_in: 0.0,
            hp_prev_out: 0.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.active = false;
        self.hp_prev_in = 0.0;
        self.hp_prev_out = 0.0;
    }

    fn params(&self) -> &[ParamSpec] {
        SNARE_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.tone_hz,
            1 => self.snappy,
            2 => self.decay_ms,
            3 => self.drive,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.tone_hz = value.clamp(110.0, 320.0),
            1 => self.snappy = value.clamp(0.0, 100.0),
            2 => self.decay_ms = value.clamp(50.0, 450.0),
            3 => self.drive = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        _host: &DspfHostInfo,
    ) {
        let frames = left.len().min(right.len());
        let mut ev_idx = 0;

        for i in 0..frames {
            while ev_idx < events.len() && events[ev_idx].sample_offset as usize <= i {
                let ev = &events[ev_idx];
                match ev.kind {
                    DspfEventKind::NoteOn => {
                        self.active = true;
                        self.phase = 0.0;
                        self.age_samples = 0.0;
                        self.velocity = ev.velocity.clamp(0.05, 1.0);
                    }
                    DspfEventKind::AllNotesOff => self.active = false,
                    DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
                    DspfEventKind::NoteOff => {}
                }
                ev_idx += 1;
            }

            if !self.active {
                continue;
            }

            let t = self.age_samples / self.sample_rate;
            let decay_sec = (self.decay_ms * 0.001).max(0.02);
            let noise_env = (-t / (decay_sec * 0.45)).exp();
            if noise_env < 0.0005 {
                self.active = false;
                continue;
            }

            let body_env = (-t / (decay_sec * 0.22)).exp();
            let freq = self.tone_hz + 90.0 * (-t / 0.015).exp();
            self.phase = (self.phase + TAU * freq / self.sample_rate) % TAU;
            let body = self.phase.sin() * body_env * 0.65;

            // High-pass filtered noise for snare wires
            let n = self.noise.next_f32();
            let hp = 0.82 * (self.hp_prev_out + n - self.hp_prev_in);
            self.hp_prev_in = n;
            self.hp_prev_out = hp;

            let wires = hp * noise_env * (self.snappy / 100.0) * 0.9;
            let drive_gain = 1.0 + (self.drive / 100.0) * 2.5;
            let sample = ((body + wires) * self.velocity * drive_gain).tanh() * 0.72;

            left[i] += sample;
            right[i] += sample;
            self.age_samples += 1.0;
        }
    }
}

// ============================================================================
// 3. Hi-Hat (`org.depeche.hihat`)
// ============================================================================

const HIHAT_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Decay", "ms", 18.0, 500.0, 55.0),
    ParamSpec::new(1, "Tone", "%", 0.0, 100.0, 68.0),
    ParamSpec::new(2, "Metallic", "%", 0.0, 100.0, 45.0),
];

pub struct HiHatSynth {
    sample_rate: f32,
    decay_ms: f32,
    tone: f32,
    metallic: f32,
    active: bool,
    age_samples: f32,
    velocity: f32,
    noise: NoiseGen,
    phases: [f32; 4],
    hp_in: f32,
    hp_out: f32,
}

impl DspfPlugin for HiHatSynth {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.hihat".into(),
            name: "Metal Hi-Hat".into(),
            vendor: "Depeche Studio".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            decay_ms: 55.0,
            tone: 68.0,
            metallic: 45.0,
            active: false,
            age_samples: 0.0,
            velocity: 1.0,
            noise: NoiseGen::new(0x1337_CAFE),
            phases: [0.0; 4],
            hp_in: 0.0,
            hp_out: 0.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.active = false;
        self.hp_in = 0.0;
        self.hp_out = 0.0;
    }

    fn params(&self) -> &[ParamSpec] {
        HIHAT_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.decay_ms,
            1 => self.tone,
            2 => self.metallic,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.decay_ms = value.clamp(18.0, 500.0),
            1 => self.tone = value.clamp(0.0, 100.0),
            2 => self.metallic = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        _host: &DspfHostInfo,
    ) {
        const RATIOS: [f32; 4] = [317.0, 463.0, 619.0, 829.0];
        let frames = left.len().min(right.len());
        let mut ev_idx = 0;

        for i in 0..frames {
            while ev_idx < events.len() && events[ev_idx].sample_offset as usize <= i {
                let ev = &events[ev_idx];
                match ev.kind {
                    DspfEventKind::NoteOn => {
                        self.active = true;
                        self.age_samples = 0.0;
                        self.velocity = ev.velocity.clamp(0.05, 1.0);
                    }
                    DspfEventKind::AllNotesOff => self.active = false,
                    DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
                    DspfEventKind::NoteOff => {}
                }
                ev_idx += 1;
            }

            if !self.active {
                continue;
            }

            let t = self.age_samples / self.sample_rate;
            let decay_sec = (self.decay_ms * 0.001).max(0.01);
            let env = (-t / (decay_sec * 0.42)).exp();
            if env < 0.0005 {
                self.active = false;
                continue;
            }

            let mut metal = 0.0;
            let pitch_scale = 0.7 + (self.tone / 100.0) * 1.1;
            for (idx, base) in RATIOS.iter().enumerate() {
                self.phases[idx] =
                    (self.phases[idx] + TAU * (*base * pitch_scale) / self.sample_rate) % TAU;
                metal += if self.phases[idx] < std::f32::consts::PI {
                    1.0
                } else {
                    -1.0
                };
            }
            metal *= 0.25;

            let n = self.noise.next_f32();
            let raw = n * (1.0 - self.metallic / 140.0) + metal * (self.metallic / 100.0);

            // Steep high-pass filter for shimmer
            let alpha = 0.78 + (self.tone / 100.0) * 0.16;
            let hp = alpha * (self.hp_out + raw - self.hp_in);
            self.hp_in = raw;
            self.hp_out = hp;

            let sample = hp * env * self.velocity * 0.48;
            left[i] += sample;
            right[i] += sample;
            self.age_samples += 1.0;
        }
    }
}

// ============================================================================
// 4. Handclap (`org.depeche.clap`)
// ============================================================================

const CLAP_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(0, "Decay", "ms", 60.0, 420.0, 180.0),
    ParamSpec::new(1, "Spread", "ms", 4.0, 22.0, 11.0),
    ParamSpec::new(2, "Tone", "%", 0.0, 100.0, 55.0),
];

pub struct ClapSynth {
    sample_rate: f32,
    decay_ms: f32,
    spread_ms: f32,
    tone: f32,
    active: bool,
    age_samples: f32,
    velocity: f32,
    noise: NoiseGen,
    bp_lp: f32,
    bp_hp_in: f32,
    bp_hp_out: f32,
}

impl DspfPlugin for ClapSynth {
    fn metadata() -> PluginMetadata {
        PluginMetadata {
            id: "org.depeche.clap".into(),
            name: "Studio Clap".into(),
            vendor: "Depeche Studio".into(),
            version: "0.1.0".into(),
            category: DspfCategory::Instrument,
        }
    }

    fn create(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            decay_ms: 180.0,
            spread_ms: 11.0,
            tone: 55.0,
            active: false,
            age_samples: 0.0,
            velocity: 1.0,
            noise: NoiseGen::new(0xC1A9_2026),
            bp_lp: 0.0,
            bp_hp_in: 0.0,
            bp_hp_out: 0.0,
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.active = false;
        self.bp_lp = 0.0;
        self.bp_hp_in = 0.0;
        self.bp_hp_out = 0.0;
    }

    fn params(&self) -> &[ParamSpec] {
        CLAP_PARAMS
    }

    fn get_param(&self, id: u32) -> f32 {
        match id {
            0 => self.decay_ms,
            1 => self.spread_ms,
            2 => self.tone,
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            0 => self.decay_ms = value.clamp(60.0, 420.0),
            1 => self.spread_ms = value.clamp(4.0, 22.0),
            2 => self.tone = value.clamp(0.0, 100.0),
            _ => {}
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        _host: &DspfHostInfo,
    ) {
        let frames = left.len().min(right.len());
        let mut ev_idx = 0;

        for i in 0..frames {
            while ev_idx < events.len() && events[ev_idx].sample_offset as usize <= i {
                let ev = &events[ev_idx];
                match ev.kind {
                    DspfEventKind::NoteOn => {
                        self.active = true;
                        self.age_samples = 0.0;
                        self.velocity = ev.velocity.clamp(0.05, 1.0);
                    }
                    DspfEventKind::AllNotesOff => self.active = false,
                    DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
                    DspfEventKind::NoteOff => {}
                }
                ev_idx += 1;
            }

            if !self.active {
                continue;
            }

            let t = self.age_samples / self.sample_rate;
            let spread = self.spread_ms * 0.001;
            let decay_sec = (self.decay_ms * 0.001).max(0.03);

            // 3 rapid micro-bursts followed by a smooth tail
            let env = if t < spread * 3.0 {
                let burst_t = t % spread;
                (-burst_t / 0.006).exp()
            } else {
                let tail_t = t - spread * 3.0;
                let e = (-tail_t / (decay_sec * 0.45)).exp();
                if e < 0.0005 {
                    self.active = false;
                    continue;
                }
                e * 0.85
            };

            let n = self.noise.next_f32();
            // Band-pass noise around 1.2kHz - 2.6kHz
            let lp_coeff = 0.22 + (self.tone / 100.0) * 0.35;
            self.bp_lp += lp_coeff * (n - self.bp_lp);
            let hp = 0.84 * (self.bp_hp_out + self.bp_lp - self.bp_hp_in);
            self.bp_hp_in = self.bp_lp;
            self.bp_hp_out = hp;

            let sample = (hp * env * self.velocity * 1.35).tanh() * 0.65;
            left[i] += sample;
            right[i] += sample;
            self.age_samples += 1.0;
        }
    }
}
