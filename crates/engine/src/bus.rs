//! The mixer itself: runs the inserts' effects and faders and adds everything up. Playback and
//! exports share it, so they can't sound different.
//!
//! Effects that look ahead come out late. Each insert waits until the slowest thing that feeds it
//! has arrived, and so do sidechain keys and the master, so every path stays in time.

use dspf_api::DspfHostInfo;

use crate::delay::{DelayLine, TapLine};
use crate::model::MIXER_INSERTS;
use crate::routing::{Flow, Output, Routing};

const N: usize = MIXER_INSERTS;

/// An effect in a chain, live or in an export.
pub(crate) trait Effect {
    /// The slot it sits in, given its place in the list.
    fn slot(&self, place: usize) -> usize;
    fn is_on(&self) -> bool;
    /// How many samples late it makes the signal; 0 when it's off.
    fn latency(&self) -> usize;
    fn run(&mut self, block: &mut Block, dry: (&mut [f32], &mut [f32]), host: &DspfHostInfo);
}

/// A block of sound for an effect to change, and the signal it listens to if that's another one.
pub(crate) struct Block<'a> {
    pub left: &'a mut [f32],
    pub right: &'a mut [f32],
    pub key: Option<(&'a [f32], &'a [f32])>,
}

pub(crate) fn chain_latency<E: Effect>(chain: &[E]) -> usize {
    chain.iter().map(Effect::latency).sum()
}

/// The latency of the effects before a slot.
fn latency_before<E: Effect>(chain: &[E], slot: usize) -> usize {
    chain.iter().enumerate().filter(|(i, e)| e.slot(*i) < slot).map(|(_, e)| e.latency()).sum()
}

/// When each insert's signal goes in and comes out, in samples after the song.
struct Timing {
    start: [usize; N],
    done: [usize; N],
    /// When everything has reached the master.
    total: usize,
}

impl Timing {
    fn new<E: Effect>(routing: &Routing, chains: &[Vec<E>]) -> Self {
        let mut t = Self { start: [0; N], done: [0; N], total: 0 };
        for &b in &routing.order {
            let chain = chains.get(b).map_or(&[][..], |c| c);
            for (slot, key) in routing.keys[b + 1].iter().enumerate() {
                if let Some(key) = key {
                    t.start[b] = t.start[b].max(t.done[*key].saturating_sub(latency_before(chain, slot)));
                }
            }
            t.done[b] = t.start[b] + chain_latency(chain);
            for to in routing.targets(b) {
                t.start[to] = t.start[to].max(t.done[b]);
            }
            t.total = t.total.max(t.done[b]);
        }
        t
    }
}

/// How late the inserts make the song, before the master's effects.
pub(crate) fn inserts_latency<E: Effect>(routing: &Routing, chains: &[Vec<E>]) -> usize {
    Timing::new(routing, chains).total
}

/// An insert's fader, pan and buttons.
#[derive(Clone, Copy)]
pub(crate) struct Strip {
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
}

pub(crate) struct Buses {
    left: Vec<Vec<f32>>,
    right: Vec<Vec<f32>>,
    /// Something was put into the insert in this block.
    used: [bool; N],
    /// The insert has nothing to give in this block.
    silent: [bool; N],
    /// Holds instruments back until the inserts feeding the same one are done.
    wait_in: Vec<DelayLine>,
    /// What came out of each insert's effects, for whoever needs it later.
    done: Vec<TapLine>,
    /// Holds back channels that go straight to the master.
    wait_direct: DelayLine,
    tap: [Vec<f32>; 2],
    key: [Vec<f32>; 2],
    dry: [Vec<f32>; 2],
    /// How loud each insert was in the last block, after its fader.
    pub peaks: [f32; N],
    /// The last block of the insert being watched, after its fader.
    pub watched: [Vec<f32>; 2],
}

impl Buses {
    /// With `ready`, allocates all that blocks of up to `block` samples need, for the audio thread.
    pub fn new(block: usize, ready: bool) -> Self {
        let buffer = || vec![0.0; block];
        let pair = || [buffer(), buffer()];
        let line = || if ready { DelayLine::ready() } else { DelayLine::default() };
        Self {
            left: vec![buffer(); N],
            right: vec![buffer(); N],
            used: [false; N],
            silent: [true; N],
            wait_in: (0..N).map(|_| line()).collect(),
            done: (0..N).map(|_| if ready { TapLine::ready() } else { TapLine::default() }).collect(),
            wait_direct: line(),
            tap: pair(),
            key: pair(),
            dry: pair(),
            peaks: [0.0; N],
            watched: pair(),
        }
    }

    /// Call before a block. Only allocates when the block is longer than any before.
    pub fn begin(&mut self, frames: usize) {
        self.used = [false; N];
        if self.dry[0].len() < frames {
            let pairs = [&mut self.tap, &mut self.key, &mut self.dry, &mut self.watched];
            let buffers = pairs.into_iter().flatten().chain(&mut self.left).chain(&mut self.right);
            buffers.for_each(|b| b.resize(frames, 0.0));
        }
    }

    /// Where to add sound that goes into an insert.
    pub fn insert(&mut self, b: usize, frames: usize) -> (&mut [f32], &mut [f32]) {
        let (l, r) = (&mut self.left[b][..frames], &mut self.right[b][..frames]);
        if !std::mem::replace(&mut self.used[b], true) {
            l.fill(0.0);
            r.fill(0.0);
        }
        (l, r)
    }

    /// Copies what came out of an insert's effects `delay` samples ago.
    fn read(&self, b: usize, delay: usize, left: &mut [f32], right: &mut [f32]) {
        if self.silent[b] {
            left.fill(0.0);
            right.fill(0.0);
        } else if delay == 0 {
            left.copy_from_slice(&self.left[b][..left.len()]);
            right.copy_from_slice(&self.right[b][..right.len()]);
        } else {
            self.done[b].read(delay, left, right);
        }
    }

    /// The sidechain signal of an effect, `delay` samples late, in `self.key`.
    fn fetch_key(&mut self, source: usize, delay: usize, frames: usize) {
        let [mut l, mut r] = std::mem::take(&mut self.key);
        self.read(source, delay, &mut l[..frames], &mut r[..frames]);
        self.key = [l, r];
    }

    /// Takes the inserts and what is already in `mix` (the channels without an insert) through
    /// every effect, into `mix`. `watch` is an insert to keep a copy of.
    #[allow(clippy::too_many_arguments)]
    pub fn mix<E: Effect>(
        &mut self,
        routing: &Routing,
        strips: &[Strip; N],
        chains: &mut [Vec<E>],
        master: &mut [E],
        mix: (&mut [f32], &mut [f32]),
        watch: Option<usize>,
        host: &DspfHostInfo,
    ) {
        let (mix_l, mix_r) = mix;
        let frames = mix_l.len();
        let time = Timing::new(routing, chains);
        let flow = Flow::new(routing, |b| strips[b].muted, |b| strips[b].solo);
        // How much later than the inserts a key for the master's effects can be needed.
        let after = if routing.keys[0].iter().any(Option::is_some) { chain_latency(master) } else { 0 };
        self.peaks = [0.0; N];
        for side in &mut self.watched {
            side[..frames].fill(0.0);
        }

        self.wait_direct.process(mix_l, mix_r, time.total);
        for b in 0..N {
            if self.used[b] || self.wait_in[b].is_busy() {
                self.insert(b, frames);
                self.wait_in[b].process(&mut self.left[b][..frames], &mut self.right[b][..frames], time.start[b]);
            }
        }

        for &b in &routing.order {
            let has_fx = chains.get(b).is_some_and(|c| c.iter().any(Effect::is_on));
            let sounds = self.used[b] || has_fx || self.done[b].is_busy();
            self.silent[b] = !sounds || !flow.needs(routing, b);
            if self.silent[b] {
                continue;
            }
            self.insert(b, frames);
            if let Some(chain) = chains.get_mut(b) {
                let mut at = time.start[b];
                for (i, fx) in chain.iter_mut().enumerate().filter(|(_, fx)| fx.is_on()) {
                    let key = routing.keys[b + 1][fx.slot(i)];
                    if let Some(source) = key {
                        self.fetch_key(source, at.saturating_sub(time.done[source]), frames);
                    }
                    at += fx.latency();
                    let [key_l, key_r] = &self.key;
                    let mut block = Block {
                        left: &mut self.left[b][..frames],
                        right: &mut self.right[b][..frames],
                        key: key.map(|_| (&key_l[..frames], &key_r[..frames])),
                    };
                    let [dry_l, dry_r] = &mut self.dry;
                    fx.run(&mut block, (dry_l, dry_r), host);
                }
            }
            let longest = time.total + after - time.done[b];
            self.done[b].write(&self.left[b][..frames], &self.right[b][..frames], longest);
            if !flow.is_open(routing, b) {
                continue;
            }

            let strip = &strips[b];
            let gain_l = ((1.0 - strip.pan) * 0.5).sqrt() * std::f32::consts::SQRT_2 * strip.volume;
            let gain_r = ((1.0 + strip.pan) * 0.5).sqrt() * std::f32::consts::SQRT_2 * strip.volume;
            let [mut tap_l, mut tap_r] = std::mem::take(&mut self.tap);
            let (l, r) = (&mut tap_l[..frames], &mut tap_r[..frames]);

            let into = match routing.output[b] {
                Output::Insert(to) => Some(to),
                Output::Master | Output::Nowhere => None,
            };
            self.read(b, into.map_or(time.total, |to| time.start[to]) - time.done[b], l, r);
            let mut peak = 0.0_f32;
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                *l *= gain_l;
                *r *= gain_r;
                peak = peak.max(l.abs()).max(r.abs());
            }
            self.peaks[b] = peak;
            if watch == Some(b) {
                self.watched[0][..frames].copy_from_slice(l);
                self.watched[1][..frames].copy_from_slice(r);
            }
            if routing.output[b] != Output::Nowhere && flow.passes(b, into) {
                match into {
                    Some(to) => {
                        let (to_l, to_r) = self.insert(to, frames);
                        add(to_l, to_r, l, r, (1.0, 1.0));
                    }
                    None => add(mix_l, mix_r, l, r, (1.0, 1.0)),
                }
            }
            for to in (0..N).filter(|to| routing.sends[b] & (1 << to) != 0 && flow.passes(b, Some(*to))) {
                let level = routing.levels[b][to];
                if level > 0.0 {
                    self.read(b, time.start[to] - time.done[b], l, r);
                    let (to_l, to_r) = self.insert(to, frames);
                    add(to_l, to_r, l, r, (gain_l * level, gain_r * level));
                }
            }
            self.tap = [tap_l, tap_r];
        }

        let mut at = time.total;
        for (i, fx) in master.iter_mut().enumerate().filter(|(_, fx)| fx.is_on()) {
            let key = routing.keys[0][fx.slot(i)];
            if let Some(source) = key {
                self.fetch_key(source, at.saturating_sub(time.done[source]), frames);
            }
            at += fx.latency();
            let [key_l, key_r] = &self.key;
            let mut block = Block {
                left: &mut *mix_l,
                right: &mut *mix_r,
                key: key.map(|_| (&key_l[..frames], &key_r[..frames])),
            };
            let [dry_l, dry_r] = &mut self.dry;
            fx.run(&mut block, (dry_l, dry_r), host);
        }
    }
}

fn add(to_l: &mut [f32], to_r: &mut [f32], l: &[f32], r: &[f32], gain: (f32, f32)) {
    for (to, x) in to_l.iter_mut().zip(l) {
        *to += x * gain.0;
    }
    for (to, x) in to_r.iter_mut().zip(r) {
        *to += x * gain.1;
    }
}
