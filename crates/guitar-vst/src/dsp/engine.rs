//! The whole instrument: six strings per performance, one or two performances (double
//! tracking), then body or pickups, amp and effects.

use super::amp::{Amp, AmpKind, AmpSettings, Compressor};
use super::body::Body;
use super::fretting::{self, StringUse};
use super::fx::{Chorus, Delay, Reverb};
use super::model::{BodyKind, MODELS, Model};
use super::string::{Material, Pluck, Waveguide};
use super::util::{Biquad, FlushTiny, OnePole, Rng, db, lerp, lerp_log, midi_hz, pole, sine, soft};
use crate::params::{DELAY_TIMES, P, Values};

/// Parameters, pitch and note states are looked at this often.
const CHUNK: usize = 32;
const NO_NOTE: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    On { note: u8, velocity: f32 },
    Off { note: u8 },
    AllOff,
}

/// A note event `at` samples into the block.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub at: usize,
    pub note: Note,
}

/// Positions of the controllers a MIDI keyboard has.
#[derive(Clone, Copy, Default)]
pub struct Controllers {
    /// In semitones.
    pub bend: f32,
    pub wheel: f32,
    pub pedal: bool,
}

/// What a string is doing, for drawing it.
#[derive(Clone, Copy, Default)]
pub struct StringView {
    pub level: f32,
    /// Fret being played, `None` when the string is not sounding a note.
    pub fret: Option<i32>,
    pub held: bool,
}

struct Settings {
    guitar: usize,
    tuning: usize,
    pickup: f32,
    tone: f32,
    body: f32,
    pick_position: f32,
    hardness: f32,
    scrape: f32,
    sustain: f32,
    age: f32,
    mute: f32,
    soft_mute: bool,
    release: f32,
    resonance: f32,
    solo: bool,
    glide: f32,
    strum: f32,
    stroke: usize,
    vibrato: f32,
    vibrato_hz: f32,
    tune: f32,
    double: bool,
    width: f32,
    amp: AmpSettings,
    amp_level: f32,
    compressor: f32,
    chorus: f32,
    delay_mix: f32,
    delay_beats: f32,
    delay_feedback: f32,
    reverb_mix: f32,
    reverb_size: f32,
    volume: f32,
}

impl Settings {
    fn read(v: &Values) -> Self {
        Self {
            guitar: v.choice(P::Guitar).min(MODELS.len() - 1),
            tuning: v.choice(P::Tuning),
            pickup: v.plain(P::Pickup),
            tone: v.plain(P::Tone),
            body: v.plain(P::Body),
            pick_position: v.plain(P::PickPosition) / 100.0,
            hardness: v.plain(P::PickHardness),
            scrape: v.plain(P::PickNoise),
            sustain: v.plain(P::Sustain),
            age: v.plain(P::StringAge),
            mute: v.plain(P::PalmMute),
            soft_mute: v.choice(P::SoftMute) == 1,
            release: v.plain(P::Release) / 1000.0,
            resonance: v.plain(P::Resonance),
            solo: v.choice(P::Mode) == 1,
            glide: v.plain(P::Glide) / 1000.0,
            strum: v.plain(P::Strum) / 1000.0,
            stroke: v.choice(P::StrumDirection),
            vibrato: v.plain(P::VibratoDepth),
            vibrato_hz: v.plain(P::VibratoRate),
            tune: v.plain(P::Tune) / 100.0,
            double: v.choice(P::DoubleTrack) == 1,
            width: v.plain(P::Width),
            amp: AmpSettings {
                kind: AmpKind::from_index(v.choice(P::Amp)),
                gain: v.plain(P::Gain),
                bass: v.plain(P::Bass),
                mid: v.plain(P::Mid),
                treble: v.plain(P::Treble),
                presence: v.plain(P::Presence),
                cab: v.choice(P::Cabinet),
            },
            amp_level: db(v.plain(P::AmpLevel)),
            compressor: v.plain(P::Compressor),
            chorus: v.plain(P::Chorus),
            delay_mix: v.plain(P::DelayMix),
            delay_beats: DELAY_TIMES[v.choice(P::DelayTime)].1,
            delay_feedback: v.plain(P::DelayFeedback) * 0.92,
            reverb_mix: v.plain(P::ReverbMix),
            reverb_size: v.plain(P::ReverbSize),
            volume: db(v.plain(P::Volume)),
        }
    }

    /// The settings that change how strings ring, to notice when they need new filters.
    fn string_key(&self) -> [f32; 5] {
        [self.sustain, self.age, self.mute, self.release, self.resonance]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Not playing a note. It may still hum along with the other strings.
    Idle,
    Held,
    /// The key is up; ringing out for the release time.
    Released,
}

/// A note about to be picked.
#[derive(Clone, Copy)]
struct Pending {
    wait: u32,
    note: u8,
    velocity: f32,
    detune: f32,
    mute: f32,
}

/// One physical string: two directions of motion and the pick that sets it off.
struct Strand {
    across: Waveguide,
    along: Waveguide,
    pluck: Pluck,
    /// Semitones above the note (12-string courses).
    interval: f32,
    /// Samples after the course is hit until this strand is.
    lag: u32,
    due: u32,
}

struct Course {
    strands: [Strand; 2],
    count: usize,
    state: State,
    note: u8,
    velocity: f32,
    mute: f32,
    detune: f32,
    pitch: f32,
    target: f32,
    age: f32,
    pending: Option<Pending>,
    /// How late the current note was picked, so its end is just as late.
    late: u32,
    off_in: Option<u32>,
    pedalled: bool,
    keep: f32,
    choke: u32,
    level: f32,
    reshape: bool,
}

impl Course {
    fn new(sr: f32) -> Self {
        let strand = || Strand {
            across: Waveguide::new(sr),
            along: Waveguide::new(sr),
            pluck: Pluck::default(),
            interval: 0.0,
            lag: 0,
            due: u32::MAX,
        };
        Self {
            strands: [strand(), strand()],
            count: 1,
            state: State::Idle,
            note: NO_NOTE,
            velocity: 0.0,
            mute: 0.0,
            detune: 0.0,
            pitch: 60.0,
            target: 60.0,
            age: 0.0,
            pending: None,
            late: 0,
            off_in: None,
            pedalled: false,
            keep: 1.0,
            choke: 0,
            level: 0.0,
            reshape: true,
        }
    }

    fn silence(&mut self) {
        for s in &mut self.strands {
            s.across.clear();
            s.along.clear();
            s.pluck = Pluck::default();
            s.due = u32::MAX;
        }
        self.state = State::Idle;
        self.note = NO_NOTE;
        self.pending = None;
        self.off_in = None;
        self.pedalled = false;
        self.keep = 1.0;
        self.choke = 0;
        self.level = 0.0;
        self.reshape = true;
    }

    /// The note this string is on or about to be.
    fn next_note(&self) -> u8 {
        self.pending.map_or(self.note, |p| p.note)
    }

    fn sounding(&self) -> bool {
        self.state != State::Idle || self.pending.is_some()
    }

    fn release(&mut self) {
        if self.state == State::Held {
            self.state = State::Released;
            self.reshape = true;
        }
        self.pedalled = false;
    }
}

/// Everything a string needs to know while it runs one chunk.
struct Context<'a> {
    model: &'a Model,
    set: &'a Settings,
    ctl: Controllers,
    sr: f32,
    vibrato: f32,
}

/// Signals summed over all strings of a performance.
#[derive(Clone, Copy)]
struct Mix {
    /// Force on the bridge: what an acoustic body and the resonating strings hear.
    bridge: [f32; CHUNK],
    /// Magnetic pickups.
    pickup: [f32; CHUNK],
    /// The pick scraping over the strings.
    scrape: [f32; CHUNK],
    /// Bridge force of played strings only, which makes the idle ones hum.
    drive: [f32; CHUNK],
}

impl Course {
    fn open_note(ctx: &Context, index: usize) -> f32 {
        ctx.model.open[index] as f32
    }

    /// Filters for the current note and state.
    fn shape(&mut self, ctx: &Context, index: usize) {
        self.reshape = false;
        let (m, set) = (ctx.model, ctx.set);
        let open = Self::open_note(ctx, index);
        let idle = self.state == State::Idle;
        let note = if idle { open } else { self.target };
        let fret = (note - open).max(0.0);
        let mute = if idle { 0.0 } else { self.mute };
        // Old strings lose their top end first.
        let life = lerp_log(0.18, 2.4, set.sustain);
        let shorter = 2f32.powf(-fret / 26.0);
        let mut ring = m.ring * life * shorter;
        let mut sheen = m.sheen * life.powf(0.55) * lerp_log(1.7, 0.16, set.age);
        if mute > 0.0 {
            // The side of the hand resting on the bridge.
            ring = lerp_log(ring, 0.42f32.min(ring), mute);
            sheen = lerp_log(sheen, 0.07f32.min(sheen), mute);
        }
        if idle {
            ring *= 0.35;
            sheen *= 0.3;
        }
        let hold = if self.state == State::Released { set.release } else { f32::INFINITY };
        let stiffness = m.stiffness[index] * 2f32.powf(fret / 6.0);
        for s in &mut self.strands[..self.count] {
            let hz = midi_hz(note + s.interval);
            // Moving across the top drives the bridge harder, so it dies away sooner.
            s.across.shape(hz, &Material { ring: ring * 0.42, sheen, hold, stiffness });
            s.along.shape(hz, &Material { ring, sheen: sheen * 1.15, hold, stiffness });
        }
    }

    /// Pitch bend for the coming chunk, as a frequency ratio relative to the shaped note.
    fn bend(&self, ctx: &Context, strand: usize) -> f32 {
        let set = ctx.set;
        let mut semis = self.pitch - self.target + set.tune + ctx.ctl.bend + self.detune;
        if strand == 1 {
            // The second string of a pair is never quite in tune with the first.
            semis += 0.035;
        }
        // Hitting a string hard stretches it: it starts a little sharp.
        semis += 0.09 * self.velocity * self.velocity * (-self.age / 0.07).exp();
        let onset = ((self.age - 0.18) / 0.35).clamp(0.0, 1.0);
        let depth = set.vibrato + ctx.ctl.wheel * 45.0;
        semis += depth / 100.0 * onset * ctx.vibrato;
        2f32.powf(semis / 12.0)
    }

    fn tune(&mut self, ctx: &Context, samples: usize) {
        for i in 0..self.count {
            let bend = self.bend(ctx, i);
            let s = &mut self.strands[i];
            s.across.tune(bend * 1.0002, samples);
            s.along.tune(bend, samples);
        }
    }

    /// The pick lets go.
    fn pick(&mut self, p: Pending, ctx: &Context, index: usize, rng: &mut Rng) {
        let set = ctx.set;
        self.state = State::Held;
        self.note = p.note;
        self.velocity = p.velocity;
        self.mute = p.mute;
        self.detune = p.detune;
        self.target = p.note as f32;
        self.pitch = self.target;
        self.age = 0.0;
        self.shape(ctx, index);
        self.tune(ctx, 0);
        let open_hz = midi_hz(Self::open_note(ctx, index).min(self.target));
        let amp = 0.1 + 0.9 * p.velocity.powf(1.5);
        let edge = 800.0 * 22f32.powf(set.hardness) * (0.45 + 0.75 * p.velocity);
        let edge = lerp(edge, edge.min(2600.0), p.mute);
        let position = (set.pick_position * (1.0 + 0.12 * rng.bipolar())).clamp(0.02, 0.5);
        let scrape = set.scrape * (0.35 + 0.65 * p.velocity) * 0.5;
        for (i, s) in self.strands[..self.count].iter_mut().enumerate() {
            s.due = if i == 0 { 0 } else { s.lag };
            let hz = midi_hz(self.target + s.interval);
            let width = position * ctx.sr / open_hz * 2f32.powf(-s.interval / 12.0);
            let quiet = if s.interval > 0.0 { 0.62 } else { 1.0 };
            s.pluck.start(ctx.sr, ctx.sr / hz, width, amp * quiet, edge, scrape);
            self.choke = self.choke.max((ctx.sr / hz) as u32 + 1);
        }
    }

    /// Changes the note of a sounding string without picking it: hammer-on, pull-off or slide.
    fn slur(&mut self, note: u8, velocity: f32, ctx: &Context, index: usize) {
        self.state = State::Held;
        self.note = note;
        self.target = note as f32;
        self.off_in = None;
        self.shape(ctx, index);
        // The finger landing (or leaving) gives the string a small push of its own.
        for s in &mut self.strands[..self.count] {
            let period = ctx.sr / midi_hz(self.target + s.interval);
            s.pluck.start(ctx.sr, period, period * 0.3, 0.16 + 0.14 * velocity, 2400.0, 0.02);
            s.due = 0;
        }
    }

    fn run(&mut self, n: usize, index: usize, ctx: &Context, feed: &[f32; CHUNK], mix: &mut Mix, rng: &mut Rng) {
        let set = ctx.set;
        if self.state == State::Idle && self.pending.is_none() && set.resonance < 0.001 {
            return;
        }
        // Glide towards the note in solo mode.
        if self.pitch != self.target {
            let step = 12.0 * n as f32 / ctx.sr / set.glide.max(0.004);
            self.pitch += (self.target - self.pitch).clamp(-step, step);
        }
        if self.reshape {
            self.shape(ctx, index);
        }
        self.age += n as f32 / ctx.sr;
        self.tune(ctx, n);

        let m = ctx.model;
        let magnetic = !m.is_acoustic();
        let open_period = ctx.sr / midi_hz(Self::open_note(ctx, index));
        let to = |p: f32| p * open_period;
        let taps = [m.pickups[0], m.pickups[0] + m.coil_gap, m.pickups[1], m.pickups[1] + m.coil_gap].map(to);
        let blend = [(1.0 - set.pickup).sqrt(), set.pickup.sqrt()];
        let hum = if self.state == State::Idle { 0.02 * set.resonance } else { 0.0 };
        let idle = self.state == State::Idle;
        let ramp = 1.0 / (0.0012 * ctx.sr);
        let choke_len = (0.0022 * ctx.sr) as u32;
        let mut peak = 0.0f32;

        for i in 0..n {
            if let Some(mut p) = self.pending {
                if p.wait == 0 {
                    self.pending = None;
                    self.pick(p, ctx, index, rng);
                } else {
                    if p.wait <= choke_len {
                        // The pick touches the ringing string before it plucks it.
                        self.choke = self.choke.max(2);
                    }
                    p.wait -= 1;
                    self.pending = Some(p);
                }
            }
            if let Some(t) = self.off_in {
                if t == 0 {
                    self.off_in = None;
                    if self.pending.is_none() {
                        self.release();
                    }
                } else {
                    self.off_in = Some(t - 1);
                }
            }
            let want = if self.choke > 0 { 0.1 } else { 1.0 };
            self.choke = self.choke.saturating_sub(1);
            self.keep += (want - self.keep).clamp(-ramp, ramp);

            for s in &mut self.strands[..self.count] {
                let (mut push, mut scrape) = (0.0, 0.0);
                if s.due == 0 {
                    if s.pluck.active() {
                        (push, scrape) = s.pluck.next(rng);
                    } else {
                        s.due = u32::MAX;
                    }
                } else if s.due != u32::MAX {
                    s.due -= 1;
                }
                let a = s.across.tick(push * 0.8 + feed[i] * hum, self.keep);
                let b = s.along.tick(push * 0.5, self.keep);
                let force = a + 0.5 * b;
                peak = peak.max(force.abs());
                mix.bridge[i] += force;
                mix.scrape[i] += scrape;
                if !idle {
                    mix.drive[i] += force;
                }
                if magnetic {
                    // A pickup hears the wave pass, and pass again after the bridge turned it
                    // round, so it misses harmonics that stand still above it.
                    let limit = s.across.reach();
                    let mut v = 0.0;
                    for (k, gain) in blend.iter().enumerate() {
                        let (d0, d1) = (taps[k * 2].min(limit), taps[k * 2 + 1].min(limit));
                        let past = |w: &Waveguide| {
                            if m.coil_gap > 0.0 { 0.5 * (w.past(d0) + w.past(d1)) } else { w.past(d0) }
                        };
                        v += gain * (force - past(&s.across) - 0.5 * past(&s.along));
                    }
                    mix.pickup[i] += v;
                }
            }
        }
        self.level = peak.max(self.level * (-(n as f32) / (0.05 * ctx.sr)).exp());
        if self.state == State::Released && self.level < 2e-4 && self.pending.is_none() {
            self.state = State::Idle;
            self.note = NO_NOTE;
            self.reshape = true;
            if set.resonance < 0.001 {
                self.silence();
            }
        }
    }
}

/// One guitarist: six strings, the guitar and its amp.
struct Take {
    courses: Vec<Course>,
    body: Body,
    coil: Biquad,
    tone: [OnePole; 2],
    comp: Compressor,
    amps: [Amp; 2],
    feed: [f32; CHUNK],
    rng: Rng,
    second: bool,
}

impl Take {
    fn new(sr: f32, second: bool) -> Self {
        Self {
            courses: (0..6).map(|_| Course::new(sr)).collect(),
            body: Body::new(BodyKind::Solid, sr),
            coil: Biquad::default(),
            tone: [OnePole::default(); 2],
            comp: Compressor::new(sr),
            amps: [Amp::new(sr), Amp::new(sr)],
            feed: [0.0; CHUNK],
            rng: Rng::new(if second { 0x7f4a_7c15 } else { 0x9e37_79b9 }),
            second,
        }
    }

    fn set_model(&mut self, m: &Model, sr: f32) {
        self.body = Body::new(m.body, sr);
        self.feed = [0.0; CHUNK];
        for (i, c) in self.courses.iter_mut().enumerate() {
            c.silence();
            c.count = if m.doubled { 2 } else { 1 };
            // The lower four pairs of a 12-string are an octave apart, the top two in unison.
            c.strands[1].interval = if i < 4 { 12.0 } else { 0.0 };
            c.strands[1].lag = (0.0035 * sr) as u32 + i as u32 * 7;
        }
    }

    fn run(&mut self, n: usize, ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let set = ctx.set;
        let mut mix = Mix { bridge: [0.0; CHUNK], pickup: [0.0; CHUNK], scrape: [0.0; CHUNK], drive: [0.0; CHUNK] };
        for (i, c) in self.courses.iter_mut().enumerate().take(ctx.model.strings) {
            c.run(n, i, ctx, &self.feed, &mut mix, &mut self.rng);
        }
        self.feed = mix.drive;

        let level = ctx.model.level;
        if ctx.model.is_acoustic() {
            let wood = lerp(0.25, 1.5, set.body);
            let mic = set.pickup.sqrt() * 0.62;
            let contact = (1.0 - set.pickup).sqrt() * 0.8;
            for i in 0..n {
                let (wl, wr, air) = self.body.run(mix.bridge[i] + mix.scrape[i] * 0.5);
                let c = self.body.contact(mix.bridge[i]) * contact;
                l[i] = ((wl * wood + air) * mic + c) * level;
                r[i] = ((wr * wood + air) * mic + c) * level;
            }
        } else {
            // The tone control turns the pickup's resonant peak into a plain roll-off.
            let hz = lerp_log(550.0, ctx.model.pickup_hz, set.tone.powf(0.8));
            let q = lerp(0.75, ctx.model.pickup_q, set.tone * set.tone);
            self.coil.lowpass(hz, q, ctx.sr);
            let hollow = ctx.model.body == BodyKind::Hollow;
            for i in 0..n {
                let v = self.coil.run(mix.pickup[i] * 0.55 + mix.scrape[i] * 0.4) * level;
                // A string closer to the magnet moves more flux than one further away.
                let v = v + 0.06 * v * v;
                l[i] = v;
                r[i] = v;
                if hollow {
                    let (wl, wr, air) = self.body.run(mix.bridge[i]);
                    l[i] = v * 0.85 + (wl + air) * set.body * 0.45;
                    r[i] = v * 0.85 + (wr + air) * set.body * 0.45;
                }
            }
        }
        if ctx.model.is_acoustic() {
            let hz = lerp_log(1100.0, 19000.0, set.tone);
            for (t, buf) in self.tone.iter_mut().zip([&mut *l, &mut *r]) {
                t.a = pole(hz, ctx.sr);
                for x in buf[..n].iter_mut() {
                    *x = t.low(*x);
                }
            }
        }

        self.comp.run(&mut l[..n], &mut r[..n], set.compressor);
        for a in &mut self.amps {
            a.configure(&set.amp);
        }
        if set.amp.kind == AmpKind::Direct {
            self.amps[0].run(&mut l[..n]);
            self.amps[1].run(&mut r[..n]);
        } else {
            for i in 0..n {
                l[i] = 0.5 * (l[i] + r[i]);
            }
            self.amps[0].run(&mut l[..n]);
            r[..n].copy_from_slice(&l[..n]);
        }
    }
}

pub struct Engine {
    sr: f32,
    takes: [Take; 2],
    guitar: usize,
    tuning: usize,
    /// The guitar as it is tuned now.
    model: Model,
    string_key: [f32; 5],
    chorus: Chorus,
    delay: Delay,
    reverb: Reverb,
    vibrato_phase: f32,
    volume: f32,
    /// Fret the left hand is around.
    hand: f32,
    upstroke: bool,
    pedal: bool,
    /// Keys down in solo mode, oldest first.
    keys: [u8; 16],
    key_count: usize,
    /// Samples since a note last sounded, to stop working when nothing is left to hear.
    quiet: usize,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 384_000.0);
        Self {
            sr,
            takes: [Take::new(sr, false), Take::new(sr, true)],
            guitar: usize::MAX,
            tuning: 0,
            model: MODELS[0],
            string_key: [f32::NAN; 5],
            chorus: Chorus::new(sr),
            delay: Delay::new(sr),
            reverb: Reverb::new(sr),
            vibrato_phase: 0.0,
            volume: 1.0,
            hand: 2.0,
            upstroke: false,
            pedal: false,
            keys: [0; 16],
            key_count: 0,
            quiet: 0,
        }
    }

    pub fn strings(&self) -> [StringView; 6] {
        let m = &self.model;
        std::array::from_fn(|i| {
            let c = &self.takes[0].courses[i];
            if i >= m.strings {
                return StringView::default();
            }
            StringView {
                level: c.level,
                fret: (c.state != State::Idle).then(|| fretting::fret(m, i, c.note)),
                held: c.state == State::Held,
            }
        })
    }

    /// Fills `l` and `r`. `events` must be sorted by time.
    pub fn process(&mut self, values: &Values, ctl: Controllers, bpm: f32, events: &[Event], l: &mut [f32], r: &mut [f32]) {
        let _flush = FlushTiny::new();
        let frames = l.len().min(r.len());
        let mut next = 0;
        let mut at = 0;
        while at < frames {
            let set = Settings::read(values);
            if (set.guitar, set.tuning) != (self.guitar, self.tuning) {
                (self.guitar, self.tuning) = (set.guitar, set.tuning);
                self.model = MODELS[set.guitar].tuned(set.tuning);
                for t in &mut self.takes {
                    t.set_model(&self.model, self.sr);
                }
                self.key_count = 0;
                self.hand = 2.0;
            }
            let key = set.string_key();
            if key != self.string_key {
                self.string_key = key;
                for c in self.takes.iter_mut().flat_map(|t| &mut t.courses) {
                    c.reshape = true;
                }
            }
            if self.pedal && !ctl.pedal {
                for c in self.takes.iter_mut().flat_map(|t| &mut t.courses) {
                    if c.pedalled {
                        c.release();
                    }
                }
            }
            self.pedal = ctl.pedal;

            let first = next;
            while next < events.len() && events[next].at <= at {
                next += 1;
            }
            if next > first {
                self.play(&events[first..next], &set, ctl);
            }
            let end = events.get(next).map_or(frames, |e| e.at.min(frames));
            let n = (end - at).min(CHUNK);
            self.chunk(n, &set, ctl, bpm, &mut l[at..at + n], &mut r[at..at + n]);
            at += n;
        }
    }

    /// Note events that fall on the same sample.
    fn play(&mut self, events: &[Event], set: &Settings, ctl: Controllers) {
        self.quiet = 0;
        for e in events {
            match e.note {
                Note::Off { note } => self.note_off(note, set, ctl),
                Note::AllOff => {
                    self.key_count = 0;
                    for c in self.takes.iter_mut().flat_map(|t| &mut t.courses) {
                        c.pending = None;
                        c.off_in = None;
                        c.release();
                    }
                }
                Note::On { .. } => {}
            }
        }
        let mut chord = [(0u8, 0.0f32); 12];
        let mut n = 0;
        for e in events {
            if let Note::On { note, velocity } = e.note {
                let note = note.min(127);
                if n < chord.len() && !chord[..n].iter().any(|c| c.0 == note) {
                    chord[n] = (note, velocity.clamp(0.02, 1.0));
                    n += 1;
                }
            }
        }
        if n == 0 {
            return;
        }
        chord[..n].sort_unstable_by_key(|c| c.0);
        if set.solo {
            // One note at a time: the highest of notes that start together.
            self.solo_on(chord[n - 1], set, ctl);
            return;
        }
        let strings = self.model.strings;
        if n > strings {
            // More notes than strings: keep the bass and the melody.
            chord[strings - 1] = chord[n - 1];
            n = strings;
        }
        self.strum(&chord[..n], set);
    }

    fn uses(&self) -> [StringUse; 6] {
        std::array::from_fn(|i| {
            let c = &self.takes[0].courses[i];
            StringUse {
                held: c.pending.is_some() || (c.state == State::Held && !c.pedalled && c.off_in.is_none()),
                ringing: c.sounding(),
                note: c.next_note(),
            }
        })
    }

    fn strum(&mut self, chord: &[(u8, f32)], set: &Settings) {
        let model = self.model;
        let mut notes = [0u8; 6];
        for (n, c) in notes.iter_mut().zip(chord) {
            *n = c.0;
        }
        let mut picks = [0usize; 6];
        fretting::choose(&model, &notes[..chord.len()], self.hand, &self.uses(), &mut picks);
        let (mut sum, mut fretted) = (0.0, 0);
        for (note, s) in notes[..chord.len()].iter().zip(picks) {
            let f = fretting::fret(&model, s, *note);
            if f > 0 {
                sum += f as f32;
                fretted += 1;
            }
        }
        if fretted > 0 {
            self.hand += 0.6 * (sum / fretted as f32 - self.hand);
        }

        let up = match set.stroke {
            0 => false,
            1 => true,
            _ if chord.len() > 1 => {
                self.upstroke = !self.upstroke;
                !self.upstroke
            }
            _ => false,
        };
        for t in &mut self.takes {
            if t.second && !set.double {
                continue;
            }
            // The second performance is a little early or late, like a real overdub.
            let late = if t.second { 0.009 + 0.004 * t.rng.bipolar() } else { 0.0 };
            for (k, &(note, velocity)) in chord.iter().enumerate() {
                let order = if up { chord.len() - 1 - k } else { k };
                let spread = order as f32 * set.strum * (1.0 + 0.15 * t.rng.bipolar());
                let wait = ((late + spread.max(0.0)) * self.sr) as u32;
                let c = &mut t.courses[picks[k]];
                // Room for the pick to touch a string that is still ringing.
                let touch = if c.level > 1e-3 { (0.0022 * self.sr) as u32 } else { 0 };
                let feel = 1.0 + 0.05 * t.rng.bipolar() - 0.02 * order as f32 - if up { 0.06 } else { 0.0 };
                let muted = set.soft_mute && velocity < 0.5;
                let velocity = if muted { velocity + 0.3 } else { velocity };
                c.off_in = None;
                c.pedalled = false;
                c.late = wait;
                c.pending = Some(Pending {
                    wait: wait.max(touch),
                    note,
                    velocity: (velocity * feel).clamp(0.02, 1.0),
                    detune: t.rng.bipolar() * if t.second { 0.05 } else { 0.012 },
                    mute: if muted { set.mute.max(0.85) } else { set.mute },
                });
            }
        }
    }

    fn solo_on(&mut self, key: (u8, f32), set: &Settings, ctl: Controllers) {
        let (note, velocity) = key;
        let model = self.model;
        if self.key_count == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.key_count -= 1;
        }
        self.keys[self.key_count] = note;
        self.key_count += 1;
        let current = (self.key_count > 1)
            .then(|| (0..model.strings).find(|&s| self.takes[0].courses[s].state == State::Held))
            .flatten();
        if let Some(s) = current {
            // Another key is still down: slur on the same string if it has the note.
            if (0..=model.frets as i32 + 2).contains(&fretting::fret(&model, s, note)) {
                self.slur(s, note, velocity, set, ctl);
                return;
            }
        }
        for c in self.takes.iter_mut().flat_map(|t| &mut t.courses) {
            c.release();
        }
        self.strum(&[key], set);
    }

    fn slur(&mut self, s: usize, note: u8, velocity: f32, set: &Settings, ctl: Controllers) {
        let ctx = Context { model: &self.model, set, ctl, sr: self.sr, vibrato: 0.0 };
        for t in &mut self.takes {
            let c = &mut t.courses[s];
            if c.state != State::Idle {
                c.slur(note, velocity, &ctx, s);
            } else if let Some(p) = &mut c.pending {
                p.note = note;
            }
        }
        let f = fretting::fret(ctx.model, s, note);
        if f > 0 {
            self.hand += 0.6 * (f as f32 - self.hand);
        }
    }

    fn note_off(&mut self, note: u8, set: &Settings, ctl: Controllers) {
        if set.solo {
            let was_last = self.key_count > 0 && self.keys[self.key_count - 1] == note;
            if let Some(i) = self.keys[..self.key_count].iter().rposition(|&k| k == note) {
                self.keys.copy_within(i + 1.., i);
                self.key_count -= 1;
            }
            if was_last && self.key_count > 0 {
                // Pull off to the key that is still down.
                let back = self.keys[self.key_count - 1];
                let model = self.model;
                let held = (0..model.strings).find(|&s| {
                    let c = &self.takes[0].courses[s];
                    c.state == State::Held && c.note == note
                });
                if let Some(s) = held {
                    if fretting::fret(&model, s, back) >= 0 {
                        self.slur(s, back, 0.5, set, ctl);
                        return;
                    }
                }
            }
        }
        for c in self.takes.iter_mut().flat_map(|t| &mut t.courses) {
            if c.next_note() == note && (c.pending.is_some() || c.state == State::Held) {
                if ctl.pedal {
                    c.pedalled = true;
                } else {
                    c.off_in = Some(c.late + 1);
                }
            }
        }
    }

    fn chunk(&mut self, n: usize, set: &Settings, ctl: Controllers, bpm: f32, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        let busy = self.takes.iter().any(|t| t.courses.iter().any(|c| c.sounding() || c.level > 1e-5));
        self.quiet = if busy { 0 } else { self.quiet.saturating_add(n) };
        // Long enough for the slowest echoes and the reverb to fade.
        if self.quiet > (self.sr * 30.0) as usize {
            return;
        }
        self.vibrato_phase = (self.vibrato_phase + set.vibrato_hz * n as f32 / self.sr).fract();
        let ctx = Context {
            model: &self.model,
            set,
            ctl,
            sr: self.sr,
            vibrato: sine(self.vibrato_phase),
        };
        let level = set.amp_level * 0.3;
        let (mut tl, mut tr) = ([0.0; CHUNK], [0.0; CHUNK]);
        if set.double {
            let angle = (1.0 - set.width) * std::f32::consts::FRAC_PI_4;
            let (near, far) = (angle.cos() * level, angle.sin() * level);
            for t in &mut self.takes {
                t.run(n, &ctx, &mut tl, &mut tr);
                let (gl, gr) = if t.second { (far, near) } else { (near, far) };
                for i in 0..n {
                    l[i] += tl[i] * gl;
                    r[i] += tr[i] * gr;
                }
            }
        } else {
            self.takes[0].run(n, &ctx, &mut tl, &mut tr);
            for i in 0..n {
                let (mid, side) = (0.5 * (tl[i] + tr[i]), 0.5 * (tl[i] - tr[i]) * set.width * 1.4);
                l[i] = (mid + side) * level;
                r[i] = (mid - side) * level;
            }
        }
        self.chorus.run(l, r, set.chorus);
        let beat = 60.0 / bpm.clamp(20.0, 400.0);
        self.delay.run(l, r, set.delay_mix * 0.8, beat * set.delay_beats, set.delay_feedback);
        self.reverb.run(l, r, set.reverb_mix * 0.7, set.reverb_size);
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            self.volume += 0.002 * (set.volume - self.volume);
            *l = ceiling(*l * self.volume);
            *r = ceiling(*r * self.volume);
        }
    }
}

/// Leaves normal levels alone and rounds off anything that would clip.
#[inline]
fn ceiling(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        return x;
    }
    (KNEE + (1.0 - KNEE) * soft((a - KNEE) / (1.0 - KNEE))).copysign(x)
}
