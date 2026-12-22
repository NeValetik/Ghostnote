//! State shared by the audio thread, the host and the plugin's window, without locks.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};

use crate::dsp::engine::Engine;
use crate::params::Values;

#[path = "queue.rs"]
mod queue;
pub use queue::*;

#[derive(Default)]
pub struct Shared {
    pub values: Values,
    /// Pitch bend as a normalized `0..=1` value; the bits of `0.5` are the rest position.
    pub bend: Float,
    pub wheel: Float,
    pub pedal: AtomicBool,
    pub meter: [Float; 2],
    pub from_window: NoteQueue,
    keys: [AtomicU64; 2],
    /// 1 + the articulation in use, 0 while nothing runs.
    articulation: AtomicUsize,
}

impl Shared {
    pub fn new() -> Self {
        let s = Self::default();
        s.bend.set(0.5);
        s
    }

    /// What the window shows of the sound.
    pub fn show(&self, engine: &Engine) {
        self.show_keys(engine.sounding());
        self.articulation.store(engine.articulation() + 1, Relaxed);
    }

    pub fn show_nothing(&self) {
        self.show_keys([0; 2]);
        self.articulation.store(0, Relaxed);
    }

    pub fn show_keys(&self, keys: [u64; 2]) {
        for (cell, k) in self.keys.iter().zip(keys) {
            cell.store(k, Relaxed);
        }
    }

    pub fn keys(&self) -> [u64; 2] {
        [self.keys[0].load(Relaxed), self.keys[1].load(Relaxed)]
    }

    pub fn articulation(&self) -> Option<usize> {
        self.articulation.load(Relaxed).checked_sub(1)
    }
}
