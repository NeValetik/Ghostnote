//! State shared by the audio thread, the host and the plugin's window, without locks.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering::*};

use crate::dsp::engine::{Note, StringView};
use crate::params::Values;

#[derive(Default)]
pub struct Shared {
    pub values: Values,
    /// Pitch bend as a normalized `0..=1` value; the bits of `0.5` are the rest position.
    pub bend: Float,
    pub wheel: Float,
    pub pedal: AtomicBool,
    pub meter: [Float; 2],
    pub from_window: NoteQueue,
    strings: [StringCell; 6],
}

/// An `f32` that can be read and written from several threads.
#[derive(Default)]
pub struct Float(AtomicU32);

impl Float {
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }

    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

#[derive(Default)]
struct StringCell {
    level: Float,
    fret: AtomicI32,
    state: AtomicU32,
}

impl Shared {
    pub fn new() -> Self {
        let s = Self::default();
        s.bend.set(0.5);
        s
    }

    pub fn show_strings(&self, views: &[StringView; 6]) {
        for (cell, v) in self.strings.iter().zip(views) {
            cell.level.set(v.level);
            cell.fret.store(v.fret.unwrap_or(0), Relaxed);
            cell.state.store(v.fret.is_some() as u32 | (v.held as u32) << 1, Relaxed);
        }
    }

    pub fn strings(&self) -> [StringView; 6] {
        std::array::from_fn(|i| {
            let c = &self.strings[i];
            let state = c.state.load(Relaxed);
            StringView { level: c.level.get(), fret: (state & 1 != 0).then(|| c.fret.load(Relaxed)), held: state & 2 != 0 }
        })
    }
}

const QUEUE: usize = 64;

/// Notes played by clicking the fretboard: one writer (the window), one reader (audio).
pub struct NoteQueue {
    slots: [AtomicU32; QUEUE],
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl Default for NoteQueue {
    fn default() -> Self {
        Self { slots: std::array::from_fn(|_| AtomicU32::new(0)), head: AtomicUsize::new(0), tail: AtomicUsize::new(0) }
    }
}

impl NoteQueue {
    pub fn push(&self, n: Note) {
        let (head, tail) = (self.head.load(Relaxed), self.tail.load(Acquire));
        if head.wrapping_sub(tail) >= QUEUE {
            return;
        }
        let bits = match n {
            Note::On { note, velocity } => 1 << 16 | (note as u32) << 8 | (velocity.clamp(0.0, 1.0) * 127.0) as u32,
            Note::Off { note } => (note as u32) << 8,
            Note::AllOff => 2 << 16,
        };
        self.slots[head % QUEUE].store(bits, Relaxed);
        self.head.store(head.wrapping_add(1), Release);
    }

    pub fn pop(&self) -> Option<Note> {
        let (head, tail) = (self.head.load(Acquire), self.tail.load(Relaxed));
        if head == tail {
            return None;
        }
        let bits = self.slots[tail % QUEUE].load(Relaxed);
        self.tail.store(tail.wrapping_add(1), Release);
        let note = (bits >> 8 & 0x7f) as u8;
        Some(match bits >> 16 {
            1 => Note::On { note, velocity: (bits & 0x7f) as f32 / 127.0 },
            2 => Note::AllOff,
            _ => Note::Off { note },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_come_out_in_order_and_a_full_queue_drops_new_ones() {
        let q = NoteQueue::default();
        for i in 0..100u8 {
            q.push(Note::On { note: i, velocity: 1.0 });
        }
        for i in 0..QUEUE as u8 {
            assert_eq!(q.pop(), Some(Note::On { note: i, velocity: 1.0 }));
        }
        assert_eq!(q.pop(), None);
        q.push(Note::Off { note: 7 });
        assert_eq!(q.pop(), Some(Note::Off { note: 7 }));
    }
}
