//! How the instrument behaves when it is played, through the same `Engine` the plugin runs.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use ghostnote_orchestra::dsp::engine::{Controllers, Engine, Event, Note};
use ghostnote_orchestra::dsp::model::{Family, MODELS, Sound, index_of};
use ghostnote_orchestra::params::{ARTICULATION_NAMES, COUNT, P, Values};
use ghostnote_orchestra::presets::PRESETS;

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

/// An instrument to measure: no hall, no vibrato, and players who agree.
fn dry(name: &str) -> Values {
    let v = Values::default();
    let i = index_of(name);
    assert_eq!(MODELS[i].name, name);
    for (p, x) in [(P::Instrument, i as f32), (P::Vibrato, 0.0), (P::Looseness, 0.0), (P::ReverbMix, 0.0), (P::Seating, 0.0), (P::Noise, 0.0)] {
        v.set_plain(p, x);
    }
    v
}

fn articulation(v: &Values, name: &str) {
    v.set_plain(P::Articulation, ARTICULATION_NAMES.iter().position(|n| *n == name).expect("an articulation") as f32);
}

fn on(at: f32, note: u8, velocity: f32) -> Event {
    Event { at: (at * SR) as usize, note: Note::On { note, velocity } }
}

fn off(at: f32, note: u8) -> Event {
    Event { at: (at * SR) as usize, note: Note::Off { note } }
}

/// Plays `events` (sorted, times in the whole take) in blocks of 512 samples.
fn play_on(e: &mut Engine, v: &Values, ctl: Controllers, events: &[Event], secs: f32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for a in (0..n).step_by(512) {
        let b = (a + 512).min(n);
        let now: Vec<Event> =
            events.iter().filter(|e| (a..b).contains(&e.at)).map(|e| Event { at: e.at - a, note: e.note }).collect();
        e.process(v, ctl, 120.0, &now, &mut l[a..b], &mut r[a..b]);
    }
    l
}

fn play(v: &Values, events: &[Event], secs: f32) -> Vec<f32> {
    play_on(&mut Engine::new(SR), v, Controllers::default(), events, secs)
}

fn cut(x: &[f32], from: f32, to: f32) -> &[f32] {
    &x[(from * SR) as usize..(to * SR) as usize]
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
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
    (re.hypot(im) * 4.0 / x.len() as f64) as f32
}

/// Where the middle of the spectrum is, from the partials of `note`.
fn brightness(x: &[f32], note: u8) -> f32 {
    let f = hz(note as f32);
    let (mut sum, mut all) = (0.0, 0.0);
    for k in 1..=(12_000.0 / f) as usize {
        let a = tone(x, f * k as f32);
        sum += a * k as f32 * f;
        all += a;
    }
    sum / all
}

#[test]
fn every_instrument_plays_in_tune_over_its_range() {
    for m in &MODELS {
        let pitched = match &m.sound {
            Sound::Held(_) => true,
            Sound::Struck(s) => s.fixed.is_none(),
            Sound::Zones(_) => false,
        };
        if !pitched {
            continue;
        }
        let v = dry(m.name);
        for note in [m.range.0, (m.range.0 + m.range.1) / 2, m.range.1] {
            let x = play(&v, &[on(0.0, note, 0.8)], 1.3);
            // Struck sounds are gone soon, so those are measured from the start.
            let x = if m.is_held() { cut(&x, 0.3, 1.3) } else { cut(&x, 0.02, 0.52) };
            assert!(rms(x) > 1e-4, "{} is silent at {note}", m.name);
            // Low instruments have a weak fundamental, so the strongest of the first partials is measured.
            let k = (1..=4).max_by(|a, b| tone(x, hz(note as f32) * *a as f32).total_cmp(&tone(x, hz(note as f32) * *b as f32))).unwrap();
            let string = matches!(&m.sound, Sound::Struck(_));
            let k = if string { 1 } else { k };
            let at = |cents: f32| tone(x, hz(note as f32 + cents / 100.0) * k as f32);
            // A second of sound can't tell cents apart in the bass.
            let near = if note < 48 { 60.0 } else { 30.0 };
            assert!(at(0.0) > at(near) && at(0.0) > at(-near), "{} is out of tune at {note}", m.name);
        }
    }
}

#[test]
fn louder_is_brighter() {
    for name in ["Violins", "Solo Cello", "Flute", "Oboe", "Clarinet", "Trumpet", "French Horn", "Tuba", "Piano", "Marimba", "Choir Men"] {
        let m = &MODELS[index_of(name)];
        let note = m.range.0 + (m.range.1 - m.range.0) / 3;
        let take = |velocity| play(&dry(name), &[on(0.0, note, velocity)], 0.8);
        let (soft, loud) = (take(0.25), take(1.0));
        let (from, to) = if m.is_held() { (0.3, 0.8) } else { (0.005, 0.105) };
        let (soft, loud) = (cut(&soft, from, to), cut(&loud, from, to));
        assert!(rms(loud) > rms(soft) * 2.0, "{name}");
        assert!(brightness(loud, note) > brightness(soft, note) * 1.05, "{name}");
    }
}

#[test]
fn a_clarinet_lacks_the_second_partial_and_an_oboe_does_not() {
    let ratio = |name| {
        let x = play(&dry(name), &[on(0.0, 60, 0.7)], 1.0);
        let x = cut(&x, 0.4, 1.0);
        tone(x, hz(60.0) * 2.0) / tone(x, hz(60.0) * 3.0)
    };
    assert!(ratio("Clarinet") < 0.3);
    assert!(ratio("Oboe") > 0.5);
}

#[test]
fn held_notes_last_until_the_key_is_released_and_then_stop() {
    for m in MODELS.iter().filter(|m| m.is_held() || m.family == Family::Ensembles) {
        let note = (m.range.0 + m.range.1) / 2;
        let v = dry(m.name);
        let mut e = Engine::new(SR);
        let x = play_on(&mut e, &v, Controllers::default(), &[on(0.0, note, 0.8), off(3.0, note)], 9.0);
        assert!(rms(cut(&x, 2.5, 3.0)) > 0.5 * rms(cut(&x, 0.8, 1.3)), "{}", m.name);
        assert!(rms(cut(&x, 8.5, 9.0)) < 1e-4, "{}", m.name);
        assert_eq!(e.voices(), 0, "{}", m.name);
    }
}

#[test]
fn the_mod_wheel_makes_a_crescendo_and_the_pedal_holds() {
    let v = dry("Horns");
    let level = |wheel| {
        let ctl = Controllers { wheel, ..Default::default() };
        rms(cut(&play_on(&mut Engine::new(SR), &v, ctl, &[on(0.0, 55, 0.3)], 1.0), 0.5, 1.0))
    };
    assert!(level(1.0) > level(0.0) * 3.0);
    let mut e = Engine::new(SR);
    let down = Controllers { pedal: true, ..Default::default() };
    let x = play_on(&mut e, &v, down, &[on(0.0, 55, 0.8), off(0.5, 55)], 2.0);
    assert!(rms(cut(&x, 1.5, 2.0)) > 0.01);
    let x = play_on(&mut e, &v, Controllers::default(), &[], 2.0);
    assert!(rms(cut(&x, 1.5, 2.0)) < 1e-4);
}

#[test]
fn legato_slides_on_one_voice_and_goes_back() {
    let v = dry("Solo Violin");
    v.set_plain(P::Mode, 1.0);
    let mut e = Engine::new(SR);
    let none = Controllers::default();
    let x = play_on(&mut e, &v, none, &[on(0.0, 69, 0.8), on(0.6, 76, 0.8), off(1.4, 76)], 2.2);
    assert_eq!(e.voices(), 1);
    for (from, note) in [(0.2, 69.0), (0.9, 76.0), (1.7, 69.0)] {
        let part = cut(&x, from, from + 0.4);
        let other = if note == 69.0 { 76.0 } else { 69.0 };
        assert!(tone(part, hz(note)) > 5.0 * tone(part, hz(other)), "at {from}");
    }
    // No gap where the notes meet.
    assert!(rms(cut(&x, 0.6, 0.66)) > 0.4 * rms(cut(&x, 0.4, 0.6)));
}

#[test]
fn low_keys_switch_the_articulation_until_the_knob_moves() {
    let v = dry("Violins");
    let mut e = Engine::new(SR);
    let none = Controllers::default();
    let quiet = play_on(&mut e, &v, none, &[on(0.0, 5, 0.8), off(0.05, 5)], 0.2);
    assert_eq!(rms(&quiet), 0.0);
    assert_eq!(ARTICULATION_NAMES[e.articulation()], "Pizzicato");
    let x = play_on(&mut e, &v, none, &[on(0.0, 69, 0.8)], 3.0);
    assert!(rms(cut(&x, 2.5, 3.0)) < 0.05 * rms(cut(&x, 0.0, 0.3)), "a plucked note dies away");
    articulation(&v, "Tremolo");
    play_on(&mut e, &v, none, &[], 0.1);
    assert_eq!(ARTICULATION_NAMES[e.articulation()], "Tremolo");
}

#[test]
fn a_roll_goes_on_while_the_key_is_down() {
    for name in ["Timpani", "Snare Drum", "Suspended Cymbal", "Marimba"] {
        let v = dry(name);
        v.set_plain(P::Noise, 100.0);
        let note = if name == "Timpani" { 45 } else { 60 };
        articulation(&v, "Tremolo");
        let mut e = Engine::new(SR);
        let x = play_on(&mut e, &v, Controllers::default(), &[on(0.0, note, 0.8), off(3.0, note)], 4.0);
        assert!(rms(cut(&x, 2.0, 3.0)) > 0.3 * rms(cut(&x, 0.0, 1.0)), "{name}");
        play_on(&mut e, &v, Controllers::default(), &[], 25.0);
        assert_eq!(e.voices(), 0, "{name}");
    }
}

#[test]
fn a_big_loud_chord_does_not_clip_or_run_out_of_voices() {
    let v = Values::default();
    v.set_plain(P::Instrument, index_of("Tutti") as f32);
    v.set_plain(P::Volume, 12.0);
    let chord: Vec<Event> = (0..24).map(|i| on(0.0, 36 + i * 2, 1.0)).collect();
    let x = play(&v, &chord, 1.5);
    assert!(x.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    assert!(rms(cut(&x, 1.0, 1.5)) > 0.05);
}

/// Any setting, at any sample rate, with any notes: sound stays sound and nothing is allocated.
#[test]
fn nothing_breaks_it_and_nothing_allocates() {
    let mut seed = 7u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    for (round, sr) in [44_100.0, 48_000.0, 96_000.0, 22_050.0].into_iter().cycle().take(60).enumerate() {
        let mut e = Engine::new(sr);
        let v = Values::default();
        let (mut l, mut r) = ([0.0f32; 700], [0.0f32; 700]);
        for _ in 0..40 {
            for i in 0..COUNT {
                if random() < 0.15 {
                    v.set(i, random());
                }
            }
            let mut events: Vec<Event> = (0..6)
                .map(|_| {
                    let note = (random() * 127.0) as u8;
                    let what = random();
                    let note = if what < 0.7 {
                        Note::On { note, velocity: random() }
                    } else if what < 0.98 {
                        Note::Off { note }
                    } else {
                        Note::AllOff
                    };
                    Event { at: (random() * 699.0) as usize, note }
                })
                .collect();
            events.sort_by_key(|e| e.at);
            let ctl = Controllers { bend: random() * 4.0 - 2.0, wheel: random(), pedal: random() < 0.3 };
            let n = 1 + (random() * 699.0) as usize;
            events.retain(|e| e.at < n);
            ALLOCATIONS.with(|a| a.set(0));
            COUNTING.with(|c| c.set(true));
            e.process(&v, ctl, 120.0, &events, &mut l[..n], &mut r[..n]);
            COUNTING.with(|c| c.set(false));
            assert_eq!(ALLOCATIONS.with(Cell::get), 0, "round {round}");
            assert!(l[..n].iter().chain(&r[..n]).all(|x| x.is_finite() && x.abs() <= 1.0), "round {round}");
        }
    }
}

#[test]
fn every_preset_can_be_heard() {
    for p in &PRESETS {
        let v = Values::default();
        p.apply(&v);
        let m = &MODELS[v.choice(P::Instrument)];
        let note = (m.range.0 + m.range.1) / 2;
        let x = play(&v, &[on(0.0, note, 0.9), off(2.2, note)], 2.5);
        assert!(rms(cut(&x, 0.0, 2.2)) > 0.003, "{}: {}", p.name, rms(cut(&x, 0.0, 2.2)));
    }
}
