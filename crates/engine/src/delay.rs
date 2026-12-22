//! A stereo delay line, used to keep everything in time with effects that answer late.

/// The longest delay, in samples (0.68 s at 48 kHz).
pub const MAX_DELAY: usize = (1 << 15) - 1;

#[derive(Default)]
pub struct DelayLine {
    left: Vec<f32>,
    right: Vec<f32>,
    pos: usize,
    delay: usize,
    /// Samples until everything that went in has come out.
    busy: usize,
}

impl DelayLine {
    /// Allocates right away, so that the audio thread doesn't have to.
    pub fn ready() -> Self {
        Self { left: vec![0.0; MAX_DELAY + 1], right: vec![0.0; MAX_DELAY + 1], ..Self::default() }
    }

    /// Something is still on its way out.
    pub fn is_busy(&self) -> bool {
        self.busy > 0
    }

    /// Delays a block by `delay` samples, in place. A changed delay starts from silence.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], delay: usize) {
        let delay = delay.min(MAX_DELAY);
        if delay != self.delay {
            self.delay = delay;
            self.busy = 0;
            self.left.fill(0.0);
            self.right.fill(0.0);
        }
        if delay == 0 {
            return;
        }
        if self.left.is_empty() {
            *self = Self { delay, ..Self::ready() };
        }
        let mut heard = false;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            heard |= *l != 0.0 || *r != 0.0;
            self.left[self.pos] = *l;
            self.right[self.pos] = *r;
            let from = (self.pos + MAX_DELAY + 1 - delay) & MAX_DELAY;
            *l = self.left[from];
            *r = self.right[from];
            self.pos = (self.pos + 1) & MAX_DELAY;
        }
        self.busy = if heard { delay } else { self.busy.saturating_sub(left.len()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_by_whole_samples_across_blocks() {
        let mut line = DelayLine::default();
        let input: Vec<f32> = (1..=1_000).map(|i| i as f32).collect();
        let (mut l, mut r) = (input.clone(), input.clone());
        for (a, b) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            line.process(a, b, 100);
        }
        assert!(l[..100].iter().all(|x| *x == 0.0));
        assert_eq!(l[100..], input[..900]);
        assert_eq!(l, r);
        assert!(line.is_busy());
        line.process(&mut [0.0; 128], &mut [0.0; 128], 100);
        assert!(!line.is_busy());
    }

    #[test]
    fn no_delay_changes_nothing() {
        let mut line = DelayLine::default();
        let (mut l, mut r) = ([1.0, 2.0], [3.0, 4.0]);
        line.process(&mut l, &mut r, 0);
        assert_eq!((l, r), ([1.0, 2.0], [3.0, 4.0]));
    }
}
