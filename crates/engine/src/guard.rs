//! Keeps a plugin that misbehaves from taking the song down. A [`Guarded`] plugin is timed, sound
//! that isn't a number (or is absurdly loud) never leaves it, and a panic inside it is caught. One
//! that keeps doing it is switched off: an instrument goes silent, an effect lets the sound through.
//!
//! A crash in a VST's own code can't be caught here; see `plugin_check` in the app for that.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use dspf_api::{DspfEvent, DspfHostInfo};
use dspf_host::{ParamInfo, PluginInstance};

/// Bad blocks after which a plugin is switched off. A single one can be a hiccup.
const STRIKES: u32 = 8;
/// About +80 dB. Nothing musical gets there; a filter that blew up passes it within a few blocks.
const TOO_LOUD: f32 = 10_000.0;
/// Room for the longest block sound cards ask for, so that none is allocated on the audio thread.
const BLOCK: usize = 4_096;

/// What went wrong with a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// It put out something that isn't sound.
    BadSound,
    /// It panicked.
    Panicked,
}

/// How a plugin is doing. Written by the audio thread, read by anyone.
#[derive(Debug, Default)]
pub struct PluginHealth {
    /// Share of the time there is for a block, smoothed, as `f32` bits. 1 is all of it.
    load: AtomicU32,
    strikes: AtomicU32,
    /// 0: works, 1: bad sound, 2: panicked.
    stopped: AtomicU32,
    /// It is working on a block right now.
    busy: AtomicBool,
    blocks: AtomicU32,
}

impl PluginHealth {
    pub fn load(&self) -> f32 {
        f32::from_bits(self.load.load(Ordering::Relaxed))
    }

    /// Why it was switched off, if it was.
    pub fn stopped(&self) -> Option<Fault> {
        match self.stopped.load(Ordering::Relaxed) {
            1 => Some(Fault::BadSound),
            2 => Some(Fault::Panicked),
            _ => None,
        }
    }

    /// How many blocks it has finished, and whether it is in the middle of one. Unchanged for
    /// seconds while busy, it hangs.
    pub fn progress(&self) -> (u32, bool) {
        (self.blocks.load(Ordering::Relaxed), self.busy.load(Ordering::Relaxed))
    }
}

/// A plugin that is watched. See the module's description.
pub struct Guarded {
    inner: Box<dyn PluginInstance>,
    health: Arc<PluginHealth>,
    /// What an effect got, to go on with if what it makes of it is no good.
    dry: [Vec<f32>; 2],
}

impl Guarded {
    pub fn new(inner: Box<dyn PluginInstance>) -> (Box<dyn PluginInstance>, Arc<PluginHealth>) {
        let health = Arc::new(PluginHealth::default());
        let guarded = Self { inner, health: Arc::clone(&health), dry: [vec![0.0; BLOCK], vec![0.0; BLOCK]] };
        (Box::new(guarded), health)
    }

    fn is_stopped(&self) -> bool {
        self.health.stopped.load(Ordering::Relaxed) != 0
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32], host: &DspfHostInfo, work: impl FnOnce(&mut dyn PluginInstance, &mut [f32], &mut [f32])) {
        if self.is_stopped() {
            // The buffers hold what came in: silence for an instrument, the sound for an effect.
            return;
        }
        let frames = left.len().min(right.len());
        for (dry, wet) in self.dry.iter_mut().zip([&*left, &*right]) {
            if dry.len() < frames {
                dry.resize(frames, 0.0);
            }
            dry[..frames].copy_from_slice(&wet[..frames]);
        }

        let started = Instant::now();
        self.health.busy.store(true, Ordering::Relaxed);
        let inner = &mut *self.inner;
        let done = catch_unwind(AssertUnwindSafe(|| work(inner, &mut *left, &mut *right)));
        self.health.busy.store(false, Ordering::Relaxed);
        self.health.blocks.fetch_add(1, Ordering::Relaxed);

        let time = frames as f32 / host.sample_rate.max(1.0);
        if time > 0.0 {
            let now = started.elapsed().as_secs_f32() / time;
            let before = self.health.load();
            // Up at once, down slowly, so a spike can be read.
            let shown = if now > before { now } else { before + (now - before) * 0.05 };
            self.health.load.store(shown.to_bits(), Ordering::Relaxed);
        }

        let panicked = done.is_err();
        // `is_nan` compares false here, so it is caught as well.
        let fine = |side: &[f32]| side.iter().all(|x| x.abs() <= TOO_LOUD);
        if !panicked && fine(&left[..frames]) && fine(&right[..frames]) {
            return;
        }
        left[..frames].copy_from_slice(&self.dry[0][..frames]);
        right[..frames].copy_from_slice(&self.dry[1][..frames]);
        let strikes = self.health.strikes.fetch_add(1, Ordering::Relaxed) + 1;
        if panicked {
            self.health.stopped.store(2, Ordering::Relaxed);
        } else if strikes >= STRIKES {
            self.health.stopped.store(1, Ordering::Relaxed);
        }
    }
}

impl PluginInstance for Guarded {
    fn reset(&mut self, sample_rate: f32) {
        self.inner.reset(sample_rate);
    }
    fn params(&self) -> &[ParamInfo] {
        self.inner.params()
    }
    fn get_param(&self, id: u32) -> f32 {
        self.inner.get_param(id)
    }
    fn set_param(&mut self, id: u32, value: f32) {
        self.inner.set_param(id, value);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[DspfEvent], host: &DspfHostInfo) {
        self.run(left, right, host, |p, l, r| p.process(l, r, events, host));
    }
    fn process_keyed(&mut self, left: &mut [f32], right: &mut [f32], key: (&[f32], &[f32]), events: &[DspfEvent], host: &DspfHostInfo) {
        self.run(left, right, host, |p, l, r| p.process_keyed(l, r, key, events, host));
    }
    fn latency(&self) -> u32 {
        // Switched off, the sound goes straight through.
        if self.is_stopped() { 0 } else { self.inner.latency() }
    }
    fn meters(&self) -> [f32; 4] {
        self.inner.meters()
    }
    fn midi_control(&mut self, controller: u8, value: f32) {
        self.inner.midi_control(controller, value);
    }
    fn resume_note(&mut self, note: u8, velocity: f32, elapsed_secs: f64, region: Option<(f64, f64)>) -> bool {
        self.inner.resume_note(note, velocity, elapsed_secs, region)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `0` into every sample, or panics.
    struct Fake(Option<f32>);

    impl PluginInstance for Fake {
        fn reset(&mut self, _: f32) {}
        fn params(&self) -> &[ParamInfo] {
            &[]
        }
        fn get_param(&self, _: u32) -> f32 {
            0.0
        }
        fn set_param(&mut self, _: u32, _: f32) {}
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &[DspfEvent], _: &DspfHostInfo) {
            let x = self.0.expect("broken on purpose");
            l.fill(x);
            r.fill(x);
        }
        fn latency(&self) -> u32 {
            64
        }
    }

    const HOST: DspfHostInfo = DspfHostInfo { sample_rate: 48_000.0, bpm: 120.0, is_playing: true };

    /// The output for an input of 0.25, after `blocks` blocks.
    fn play(plugin: &mut dyn PluginInstance, blocks: usize) -> f32 {
        let mut last = 0.0;
        for _ in 0..blocks {
            let (mut l, mut r) = ([0.25; 128], [0.25; 128]);
            plugin.process(&mut l, &mut r, &[], &HOST);
            assert!(l.iter().chain(&r).all(|x| *x == l[0]));
            last = l[0];
        }
        last
    }

    #[test]
    fn a_healthy_plugin_is_left_alone() {
        let (mut p, health) = Guarded::new(Box::new(Fake(Some(0.5))));
        assert_eq!(play(&mut *p, 50), 0.5);
        assert_eq!((health.stopped(), p.latency()), (None, 64));
        assert_eq!(health.progress(), (50, false));
        assert!(health.load() > 0.0);
    }

    #[test]
    fn bad_sound_never_gets_out_and_the_plugin_is_switched_off() {
        for bad in [f32::NAN, f32::INFINITY, -1.0e9] {
            let (mut p, health) = Guarded::new(Box::new(Fake(Some(bad))));
            assert_eq!(play(&mut *p, 1), 0.25, "the sound goes on as it came in");
            assert_eq!(health.stopped(), None, "one bad block is forgiven");
            assert_eq!(play(&mut *p, STRIKES as usize), 0.25);
            assert_eq!((health.stopped(), p.latency()), (Some(Fault::BadSound), 0));
        }
    }

    #[test]
    fn a_panic_is_caught_and_the_plugin_is_not_run_again() {
        let (mut p, health) = Guarded::new(Box::new(Fake(None)));
        assert_eq!(play(&mut *p, 3), 0.25);
        assert_eq!(health.stopped(), Some(Fault::Panicked));
        assert_eq!(health.progress().0, 1);
    }

    #[test]
    fn a_block_longer_than_the_buffers_works() {
        let (mut p, _) = Guarded::new(Box::new(Fake(Some(f32::NAN))));
        let (mut l, mut r) = (vec![0.25; BLOCK * 2], vec![0.25; BLOCK * 2]);
        p.process(&mut l, &mut r, &[], &HOST);
        assert!(l.iter().chain(&r).all(|x| *x == 0.25));
    }
}
