//! How the instrument behaves when it is played, through the same `Engine` the plugin runs.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use ghostnote_guitar::dsp::engine::{Controllers, Engine, Event, Note};
use ghostnote_guitar::dsp::model::{MODELS, TUNINGS};
use ghostnote_guitar::params::{COUNT, P, Values};
use ghostnote_guitar::presets::PRESETS;

/// Counts allocations made by the current thread while `COUNTING` is on.
struct Counter;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = ALLOCATIONS.try_with(|a| a.set(a.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count();
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOC: Counter = Counter;

const SR: f32 = 48_000.0;

/// A plain signal to measure: no amp, no effects.
fn dry(guitar: usize) -> Values {
    let v = Values::default();
    for (p, x) in [(P::Guitar, guitar as f32), (P::Amp, 0.0), (P::Cabinet, 0.0), (P::ReverbMix, 0.0), (P::Resonance, 0.0), (P::Strum, 0.0)] {
        v.set_plain(p, x);
    }
    v
}

fn on(at: f32, note: u8, velocity: f32) -> Event {
    Event { at: (at * SR) as usize, note: Note::On { note, velocity } }
}

fn off(at: f32, note: u8) -> Event {
    Event { at: (at * SR) as usize, note: Note::Off { note } }
}

/// Plays `events` (sorted, times in the whole take) in blocks of `block` samples.
fn play_with(e: &mut Engine, v: &Values, ctl: Controllers, events: &[Event], secs: f32, block: usize) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * SR) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for a in (0..n).step_by(block) {
        let b = (a + block).min(n);
        let now: Vec<Event> =
            events.iter().filter(|e| (a..b).contains(&e.at)).map(|e| Event { at: e.at - a, note: e.note }).collect();
        e.process(v, ctl, 120.0, &now, &mut l[a..b], &mut r[a..b]);
    }
    (l, r)
}

fn play(v: &Values, events: &[Event], secs: f32) -> Vec<f32> {
    play_with(&mut Engine::new(SR), v, Controllers::default(), events, secs, 512).0
}

fn rms(x: &[f32], from: f32, to: f32) -> f32 {
    let s = &x[(from * SR) as usize..(to * SR) as usize];
    (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
}

fn hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// Level of one frequency in `x`, over a Hann window.
fn tone(x: &[f32], f: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, s) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
        let (sin, cos) = (std::f64::consts::TAU * f as f64 * i as f64 / SR as f64).sin_cos();
        re += *s as f64 * w * cos;
        im += *s as f64 * w * sin;
    }
    (4.0 / x.len() as f64 * (re * re + im * im).sqrt()) as f32
}

/// How far the partial nearest to `f` is from it, in cents.
fn cents_off(x: &[f32], f: f32) -> f32 {
    let (mut lo, mut hi) = (f * 0.97, f * 1.03);
    for _ in 0..28 {
        let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if tone(x, a) < tone(x, b) { lo = a } else { hi = b }
    }
    1200.0 * (0.5 * (lo + hi) / f).log2()
}

fn secs(x: &[f32], from: f32, to: f32) -> &[f32] {
    &x[(from * SR) as usize..(to * SR) as usize]
}

#[test]
fn every_guitar_is_in_tune() {
    for (g, m) in MODELS.iter().enumerate().filter(|(_, m)| !m.doubled) {
        for up in [0u8, 7, 12, 19, 26, 33] {
            let note = m.open[0] + up;
            let x = play(&dry(g), &[on(0.0, note, 0.7)], 1.0);
            let c = cents_off(secs(&x, 0.4, 0.95), hz(note as f32));
            assert!(c.abs() < 2.0, "{} note {note} is {c:.1} cents off", m.name);
        }
    }
}

#[test]
fn every_tuning_is_in_tune_and_makes_room_for_low_chords() {
    for (tuning, name) in TUNINGS.iter().enumerate() {
        for g in [1, 6] {
            let v = dry(g);
            v.set_plain(P::Tuning, tuning as f32);
            let low = MODELS[g].tuned(tuning).open[0];
            assert_eq!(MODELS[g].open[0] - low, (tuning / 2 + tuning % 2 * 2) as u8, "{name}");
            let x = play(&v, &[on(0.0, low, 0.8)], 1.6);
            let off = cents_off(secs(&x, 0.3, 1.5), hz(low as f32));
            assert!(off.abs() < 6.0, "{} in {name}: {off} cents", MODELS[g].name);
        }
        // Root, fifth and octave from the lowest string each get a string of their own.
        let v = dry(1);
        v.set_plain(P::Tuning, tuning as f32);
        let low = MODELS[1].tuned(tuning).open[0];
        let mut e = Engine::new(SR);
        play_with(&mut e, &v, Controllers::default(), &[on(0.0, low, 0.8), on(0.0, low + 7, 0.8), on(0.0, low + 12, 0.8)], 0.3, 256);
        let frets: Vec<_> = e.strings().iter().map(|s| s.fret).collect();
        let second = if tuning % 2 == 1 { 0 } else { 2 };
        assert_eq!(frets[..4], [Some(0), Some(second), Some(second), None], "{name}");
    }
}

#[test]
fn stiff_strings_stretch_their_harmonics() {
    // Harmonic n of a stiff string is n * sqrt(1 + B n^2) times the fundamental.
    for (g, s, k) in [(0, 0, 4), (0, 0, 8), (0, 0, 12), (3, 1, 6), (3, 1, 10), (6, 0, 8), (6, 0, 14)] {
        let m = &MODELS[g];
        let x = play(&dry(g), &[on(0.0, m.open[s], 0.4)], 1.0);
        let (b, n) = (m.stiffness[s], k as f32);
        let expected = 1200.0 * ((1.0 + b * n * n) / (1.0 + b)).sqrt().log2();
        let got = cents_off(secs(&x, 0.1, 0.7), hz(m.open[s] as f32) * n);
        assert!((got - expected).abs() < 2.5, "{} harmonic {k} is {got:.1} cents sharp, expected {expected:.1}", m.name);
    }
}

#[test]
fn a_note_rings_while_held_and_stops_after_release() {
    for g in 0..MODELS.len() {
        let v = dry(g);
        v.set_plain(P::Release, 80.0);
        let note = MODELS[g].open[1] + 5;
        let held = play(&v, &[on(0.0, note, 0.8)], 1.2);
        let cut = play(&v, &[on(0.0, note, 0.8), off(0.4, note)], 1.2);
        let name = MODELS[g].name;
        assert!(rms(&held, 0.9, 1.1) > 1e-4, "{name} dies while held");
        assert!(rms(&cut, 0.9, 1.1) < rms(&held, 0.9, 1.1) * 0.01, "{name} keeps ringing after release");
    }
}

#[test]
fn a_note_ending_on_the_sample_the_next_begins_does_not_cut_it() {
    let v = dry(1);
    let x = play(&v, &[on(0.0, 45, 0.8), on(0.5, 45, 0.8), off(0.5, 45)], 1.2);
    assert!(rms(&x, 0.9, 1.1) > 1e-3);
}

#[test]
fn harder_picking_is_louder_and_brighter() {
    for g in [0, 3, 4, 6] {
        let note = MODELS[g].open[1];
        let level = |vel: f32| {
            let x = play(&dry(g), &[on(0.0, note, vel)], 0.4);
            // The slope of a signal grows with frequency, so its share of the level is brightness.
            let slope: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
            (rms(&x, 0.0, 0.3), rms(&slope, 0.0, 0.3) / rms(&x, 0.0, 0.3))
        };
        let ((soft, soft_top), (hard, hard_top)) = (level(0.25), level(1.0));
        assert!(hard > soft * 2.5, "{}: {hard} vs {soft}", MODELS[g].name);
        assert!(hard_top > soft_top, "{} does not get brighter", MODELS[g].name);
    }
}

#[test]
fn palm_muting_and_soft_note_muting_shorten_notes() {
    let v = dry(1);
    let open = play(&v, &[on(0.0, 40, 0.8)], 1.0);
    v.set_plain(P::PalmMute, 1.0);
    let muted = play(&v, &[on(0.0, 40, 0.8)], 1.0);
    assert!(rms(&muted, 0.5, 0.9) < 0.1 * rms(&open, 0.5, 0.9));

    v.set_plain(P::PalmMute, 0.0);
    v.set_plain(P::SoftMute, 1.0);
    let soft = play(&v, &[on(0.0, 40, 0.4)], 1.0);
    let loud = play(&v, &[on(0.0, 40, 0.9)], 1.0);
    assert!(rms(&soft, 0.5, 0.9) < 0.15 * rms(&loud, 0.5, 0.9));
}

#[test]
fn strumming_spreads_a_chord_in_the_chosen_direction() {
    let chord = [40u8, 47, 52, 55, 59, 64];
    // Finds when each string is first heard by watching the engine's own view of the strings.
    let starts = |direction: f32| -> Vec<usize> {
        let v = dry(3);
        v.set_plain(P::Strum, 40.0);
        v.set_plain(P::StrumDirection, direction);
        let mut e = Engine::new(SR);
        let mut first = vec![usize::MAX; 6];
        let events: Vec<Event> = chord.iter().map(|&n| on(0.0, n, 0.8)).collect();
        for b in 0..900 {
            let (mut l, mut r) = ([0.0; 16], [0.0; 16]);
            let now = if b == 0 { &events[..] } else { &[] };
            e.process(&v, Controllers::default(), 120.0, now, &mut l, &mut r);
            for (f, s) in first.iter_mut().zip(e.strings()) {
                if s.fret.is_some() && *f == usize::MAX {
                    *f = b;
                }
            }
        }
        first
    };
    let down = starts(0.0);
    let up = starts(1.0);
    assert!(down.windows(2).all(|w| w[0] < w[1]), "down: {down:?}");
    assert!(up.windows(2).all(|w| w[0] > w[1]), "up: {up:?}");
    let last_ms = down[5] as f32 * 16.0 / SR * 1000.0;
    assert!((150.0..260.0).contains(&last_ms), "five gaps of 40 ms, got {last_ms}");
}

#[test]
fn solo_mode_slides_between_overlapping_notes_and_back() {
    let v = dry(1);
    v.set_plain(P::Mode, 1.0);
    let mut e = Engine::new(SR);
    let ev = [on(0.0, 57, 0.8), on(0.6, 60, 0.8), off(1.2, 60)];
    let (x, _) = play_with(&mut e, &v, Controllers::default(), &ev, 1.9, 256);
    assert!(cents_off(secs(&x, 0.2, 0.58), hz(57.0)).abs() < 5.0);
    assert!(cents_off(secs(&x, 0.8, 1.18), hz(60.0)).abs() < 5.0);
    assert!(cents_off(secs(&x, 1.45, 1.88), hz(57.0)).abs() < 5.0, "did not pull off to the held note");
    assert_eq!(e.strings().iter().filter(|s| s.held).count(), 1, "one string at a time");
}

#[test]
fn controllers_bend_and_hold_notes() {
    let v = dry(0);
    let up = Controllers { bend: 2.0, ..Default::default() };
    let (x, _) = play_with(&mut Engine::new(SR), &v, up, &[on(0.0, 57, 0.7)], 1.0, 512);
    assert!(cents_off(secs(&x, 0.4, 0.95), hz(59.0)).abs() < 3.0);

    let ev = [on(0.0, 57, 0.7), off(0.1, 57)];
    let mut e = Engine::new(SR);
    let (x, _) = play_with(&mut e, &v, Controllers { pedal: true, ..Default::default() }, &ev, 1.0, 512);
    assert!(rms(&x, 0.8, 1.0) > 1e-3, "the pedal did not hold the note");
    let (x, _) = play_with(&mut e, &v, Controllers::default(), &[], 1.5, 512);
    assert!(rms(&x, 1.2, 1.5) < 1e-4, "lifting the pedal did not release it");
}

#[test]
fn double_tracking_is_wide_and_single_electric_is_mono() {
    let v = dry(1);
    v.set_plain(P::Width, 1.0);
    let ev = [on(0.0, 40, 0.8), on(0.0, 47, 0.8)];
    let run = || play_with(&mut Engine::new(SR), &v, Controllers::default(), &ev, 0.8, 512);
    let (l, r) = run();
    assert_eq!(l, r);
    v.set_plain(P::DoubleTrack, 1.0);
    let (l, r) = run();
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let like = dot(&l, &r) / (dot(&l, &l) * dot(&r, &r)).sqrt();
    assert!(like.abs() < 0.7, "the two takes are nearly the same: {like}");
}

#[test]
fn renders_the_same_every_time_whatever_the_block_size() {
    let v = Values::default();
    PRESETS[3].apply(&v);
    let ev = [on(0.0, 40, 0.9), on(0.0, 47, 0.9), off(0.3, 40), off(0.3, 47), on(0.31, 43, 0.5)];
    let a = play_with(&mut Engine::new(SR), &v, Controllers::default(), &ev, 0.8, 512);
    let b = play_with(&mut Engine::new(SR), &v, Controllers::default(), &ev, 0.8, 512);
    assert_eq!(a, b);
    // Block sizes shift where pitch is updated, so allow a tiny difference in level only.
    let c = play_with(&mut Engine::new(SR), &v, Controllers::default(), &ev, 0.8, 480);
    let (x, y) = (rms(&a.0, 0.0, 0.8), rms(&c.0, 0.0, 0.8));
    assert!((x / y - 1.0).abs() < 0.03, "{x} vs {y}");
}

#[test]
fn presets_are_about_as_loud_as_each_other_and_never_clip() {
    std::thread::scope(|s| {
        for p in &PRESETS {
            s.spawn(move || {
                let v = Values::default();
                p.apply(&v);
                let base = MODELS[v.choice(P::Guitar)].open[0];
                let chord: &[u8] = if p.group == "Bass" { &[12] } else { &[0, 7, 12, 16, 19, 24] };
                let ev: Vec<Event> = chord.iter().map(|n| on(0.0, base + n, 0.85)).collect();
                let (l, r) = play_with(&mut Engine::new(SR), &v, Controllers::default(), &ev, 1.0, 512);
                let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(peak < 0.8, "{} peaks at {peak}", p.name);
                let level = 20.0 * rms(&l, 0.0, 0.6).log10();
                assert!((-32.0..-12.0).contains(&level), "{} is at {level:.1} dB", p.name);
            });
        }
    });
}

#[test]
fn survives_anything_without_allocating() {
    // Random settings, notes and sample rates; the audio thread may never allocate or blow up.
    std::thread::scope(|s| {
        for seed in 1..=8u32 {
            s.spawn(move || {
                let mut x = seed.wrapping_mul(0x9e37_79b9);
                let mut next = move || {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x
                };
                let sr = [22_050.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0][seed as usize % 5];
                let v = Values::default();
                let mut e = Engine::new(sr);
                let (mut l, mut r) = (vec![0.0f32; 700], vec![0.0f32; 700]);
                let mut events = Vec::with_capacity(32);
                for round in 0..500 {
                    if round % 5 == 0 {
                        for i in 0..COUNT {
                            if next() % 4 == 0 {
                                v.set(i, (next() % 1001) as f32 / 1000.0);
                            }
                        }
                    }
                    let n = 1 + next() as usize % l.len();
                    events.clear();
                    for _ in 0..next() % 8 {
                        let note = (next() % 128) as u8;
                        let kind = match next() % 9 {
                            0 => Note::AllOff,
                            1..=3 => Note::Off { note },
                            _ => Note::On { note, velocity: (next() % 128) as f32 / 127.0 },
                        };
                        events.push(Event { at: next() as usize % n, note: kind });
                    }
                    events.sort_by_key(|e| e.at);
                    let ctl = Controllers {
                        bend: (next() % 5) as f32 - 2.0,
                        wheel: (next() % 2) as f32,
                        pedal: next() % 3 == 0,
                    };
                    COUNTING.set(true);
                    e.process(&v, ctl, 30.0 + (next() % 300) as f32, &events, &mut l[..n], &mut r[..n]);
                    COUNTING.set(false);
                    let ok = l[..n].iter().chain(&r[..n]).all(|x| x.is_finite() && x.abs() <= 1.0);
                    assert!(ok, "seed {seed} round {round}: bad output");
                }
                assert_eq!(ALLOCATIONS.get(), 0, "seed {seed}: allocated while processing");
            });
        }
    });
}
