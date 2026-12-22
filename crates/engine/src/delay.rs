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

/// A delay line that is read at several distances, for a signal that goes to more than one place.
#[derive(Default)]
pub struct TapLine {
    left: Vec<f32>,
    right: Vec<f32>,
    pos: usize,
    longest: usize,
    /// Samples until everything that went in has come out of the longest tap.
    busy: usize,
}

impl TapLine {
    /// Allocates right away, so that the audio thread doesn't have to.
    pub fn ready() -> Self {
        Self { left: vec![0.0; MAX_DELAY + 1], right: vec![0.0; MAX_DELAY + 1], ..Self::default() }
    }

    /// Something is still on its way out.
    pub fn is_busy(&self) -> bool {
        self.busy > 0
    }

    /// Takes in a block. `longest` is the most any `read` will ask for; when it changes, the line
    /// starts from silence.
    pub fn write(&mut self, left: &[f32], right: &[f32], longest: usize) {
        let longest = longest.min(MAX_DELAY);
        if longest != self.longest {
            self.longest = longest;
            self.busy = 0;
            self.left.fill(0.0);
            self.right.fill(0.0);
        }
        if longest == 0 {
            return;
        }
        if self.left.is_empty() {
            *self = Self { longest, ..Self::ready() };
        }
        let mut heard = false;
        for (l, r) in left.iter().zip(right) {
            heard |= *l != 0.0 || *r != 0.0;
            self.left[self.pos] = *l;
            self.right[self.pos] = *r;
            self.pos = (self.pos + 1) & MAX_DELAY;
        }
        self.busy = if heard { longest } else { self.busy.saturating_sub(left.len()) };
    }

    /// The block written last, as it was `delay` samples earlier.
    pub fn read(&self, delay: usize, left: &mut [f32], right: &mut [f32]) {
        let back = left.len() + delay.min(self.longest);
        if self.left.is_empty() || back > MAX_DELAY + 1 {
            left.fill(0.0);
            right.fill(0.0);
            return;
        }
        let from = self.pos + MAX_DELAY + 1 - back;
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            *l = self.left[(from + i) & MAX_DELAY];
            *r = self.right[(from + i) & MAX_DELAY];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_line_reads_the_same_signal_at_several_distances() {
        let mut line = TapLine::default();
        let input: Vec<f32> = (1..=1_000).map(|i| i as f32).collect();
        let (mut near, mut far) = (Vec::new(), Vec::new());
        for block in input.chunks(64) {
            line.write(block, block, 100);
            for (delay, out) in [(7, &mut near), (100, &mut far)] {
                let (mut l, mut r) = (vec![0.0; block.len()], vec![0.0; block.len()]);
                line.read(delay, &mut l, &mut r);
                assert_eq!(l, r);
                out.extend(l);
            }
        }
        assert_eq!((near[6], &near[7..]), (0.0, &input[..993]));
        assert_eq!((far[99], &far[100..]), (0.0, &input[..900]));
        assert!(line.is_busy());
        line.write(&[0.0; 128], &[0.0; 128], 100);
        assert!(!line.is_busy());
    }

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
