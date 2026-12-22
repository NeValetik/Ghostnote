//! Groups, sends and sidechains, played live and exported. Both must give the same samples.

use dspf_host::PluginRegistry;

use super::*;
use crate::model::{ArrangementClip, EffectSlot, InsertSend, Project};
use crate::render::{RenderChannel, RenderFxSlot, render_song_with_fx};
use crate::stems::{conform_length, stem_groups, stem_needs, stem_project};

const SR: f32 = 48_000.0;
const COMPRESSOR: &str = "org.depeche.fx.compressor";
/// What a channel in the middle and an insert in the middle make of a signal.
const PAN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// A steady level while a note is held.
struct Tone(f32, bool);
impl PluginInstance for Tone {
    fn reset(&mut self, _: f32) {}
    fn params(&self) -> &[dspf_host::ParamInfo] {
        &[]
    }
    fn get_param(&self, _: u32) -> f32 {
        0.0
    }
    fn set_param(&mut self, _: u32, _: f32) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], events: &[DspfEvent], _: &DspfHostInfo) {
        for i in 0..l.len() {
            for e in events.iter().filter(|e| e.sample_offset as usize == i) {
                match e.kind {
                    DspfEventKind::NoteOn => self.1 = true,
                    DspfEventKind::NoteOff | DspfEventKind::AllNotesOff => self.1 = false,
                    _ => {}
                }
            }
            let v = if self.1 { self.0 } else { 0.0 };
            (l[i], r[i]) = (v, v);
        }
    }
}

/// An effect that only answers late. The number of samples is its `param_values[0]`.
struct Late(usize, DelayLine);
impl PluginInstance for Late {
    fn reset(&mut self, _: f32) {}
    fn params(&self) -> &[dspf_host::ParamInfo] {
        &[]
    }
    fn get_param(&self, _: u32) -> f32 {
        0.0
    }
    fn set_param(&mut self, _: u32, _: f32) {}
    fn latency(&self) -> u32 {
        self.0 as u32
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &[DspfEvent], _: &DspfHostInfo) {
        self.1.process(l, r, self.0);
    }
}

fn plugin(fx: &EffectSlot) -> Box<dyn PluginInstance> {
    if fx.plugin_id == "late" {
        return Box::new(Late(fx.param_values[0].1 as usize, DelayLine::default()));
    }
    let mut registry = PluginRegistry::new();
    plugins_builtin::register_builtins(&mut registry);
    let mut plugin = registry.instantiate(&fx.plugin_id, SR).unwrap();
    for (id, value) in &fx.param_values {
        plugin.set_param(*id, *value);
    }
    plugin
}

fn effect(id: &str, params: &[(u32, f32)], sidechain: Option<u32>) -> Option<EffectSlot> {
    Some(EffectSlot {
        plugin_id: id.into(),
        name: id.into(),
        enabled: true,
        param_values: params.to_vec(),
        plugin_path: None,
        mix: 1.0,
        sidechain,
    })
}

fn late(samples: usize) -> Option<EffectSlot> {
    effect("late", &[(0, samples as f32)], None)
}

/// Turns down hard and fast as soon as the key is there; no makeup gain.
fn ducker(key: u32) -> Option<EffectSlot> {
    effect(COMPRESSOR, &[(0, -40.0), (1, 16.0), (2, 1.0), (3, 20.0), (4, 0.0)], Some(key))
}

/// One bar. Every channel holds a note from the given step to the end; channel n goes into insert n.
fn project(starts: &[usize]) -> Project {
    let mut p = Project::blank();
    p.master_volume = 1.0;
    p.bpm = 120.0;
    p.normalize();
    for (i, start) in starts.iter().enumerate() {
        let id = p.alloc_channel_id();
        let mut channel = Project::starter().channels.remove(0);
        (channel.id, channel.volume, channel.pan, channel.mixer_track) = (id, 1.0, 0.0, Some(i as u32 + 1));
        p.channels.push(channel);
        let note_id = p.alloc_note_id();
        p.patterns[0].ensure_track(id).notes.push(crate::model::PianoNote {
            id: note_id,
            pitch: 60,
            start_step: *start as f32,
            duration_steps: (16 - start) as f32,
            velocity: 1.0,
        });
    }
    p.arrangement.push(ArrangementClip {
        id: 1,
        track: 0,
        bar: 0.0,
        pattern: 0,
        length_bars: 1.0,
        muted: false,
        offset_bars: 0.0,
        fade_in_bars: 0.0,
        fade_out_bars: 0.0,
    });
    p
}

/// Channel n plays at n tenths.
fn level(p: &Project, id: u32) -> f32 {
    (p.channels.iter().position(|c| c.id == id).unwrap() + 1) as f32 * 0.1
}

fn export_some(p: &Project, sound: &Project, ids: &[u32], inserts: Option<&[usize]>) -> Vec<f32> {
    let mut channels: Vec<_> = ids
        .iter()
        .map(|id| RenderChannel { channel_id: *id, plugin: Box::new(Tone(level(sound, *id), false)) })
        .collect();
    let chain = |slots: &[Option<EffectSlot>]| -> Vec<RenderFxSlot> {
        let slots = slots.iter().enumerate();
        slots.filter_map(|(s, fx)| fx.as_ref().map(|fx| RenderFxSlot::new(s, plugin(fx), fx.mix))).collect()
    };
    let wanted = |b: usize| inserts.is_none_or(|list| list.contains(&(b + 1)));
    let mut fx: Vec<_> =
        p.mixer.iter().enumerate().map(|(b, m)| if wanted(b) { chain(&m.effects) } else { Vec::new() }).collect();
    let mut master = if inserts.is_none() { chain(&p.master_effects) } else { Vec::new() };
    render_song_with_fx(p, &mut channels, &mut fx, &mut master, SR, |_| true).unwrap().left
}

fn export(p: &Project) -> Vec<f32> {
    let ids: Vec<u32> = p.channels.iter().map(|c| c.id).collect();
    export_some(p, p, &ids, None)
}

/// Plays most of the bar live, from the first sample of the song.
fn live(p: &Project) -> Vec<f32> {
    let mut engine = AudioEngine::start_silent(p.patterns[0].clone(), p.bpm, p.master_volume, SR as u32);
    for ch in &p.channels {
        engine.send(EngineCommand::AddChannel(AudioChannelInit {
            channel_id: ch.id,
            plugin: Box::new(Tone(level(p, ch.id), false)),
            volume: ch.volume,
            pan: ch.pan,
            muted: ch.muted,
            solo: ch.solo,
            mixer_track: ch.mixer_track,
        }));
    }
    let buses = std::iter::once(&p.master_effects).chain(p.mixer.iter().map(|m| &m.effects));
    for (bus, slots) in buses.enumerate() {
        for (slot, fx) in slots.iter().enumerate() {
            if let Some(fx) = fx {
                let plugin = Some(plugin(fx));
                engine.send(EngineCommand::SetFxSlot { bus, slot, plugin, enabled: fx.enabled, mix: fx.mix });
            }
        }
    }
    for (index, insert) in p.mixer.iter().enumerate() {
        engine.send(EngineCommand::SetInsertMix { index, insert: insert.clone() });
    }
    engine.send(EngineCommand::SetRouting(Arc::new(Routing::new(p))));
    engine.send(EngineCommand::UpdateSong(Arc::new(SongSchedule::build(p))));
    engine.send(EngineCommand::SetSongMode(true));
    engine.send(EngineCommand::SetPlaying(true));
    let mut st = engine.state.lock().unwrap();
    let mut out = Vec::new();
    while out.len() < 90_000 {
        st.render(512, 0.0);
        out.extend_from_slice(&st.out_left[..512]);
    }
    let latency = st.latency();
    out.drain(..latency);
    out
}

/// Exports, checks that playback gives the same, and returns the sound.
fn both(p: &Project) -> Vec<f32> {
    assert_eq!(crate::routing::check(p), Ok(()));
    let (export, live) = (export(p), live(p));
    if let Some(i) = (0..live.len().min(90_000)).find(|i| (export[*i] - live[*i]).abs() > 1e-6) {
        panic!("sample {i}: export {}, live {}", export[i], live[i]);
    }
    export
}

fn near(x: f32, want: f32) -> bool {
    (x - soft_limit(want)).abs() < 1e-4
}

const STEP: usize = 6_000;

#[test]
fn a_group_sums_into_the_master_through_its_own_fader() {
    let mut p = project(&[0, 4]);
    p.mixer[0].output = Some(5);
    p.mixer[1].output = Some(5);
    p.mixer[4].volume = 0.5;
    let out = both(&p);
    assert!(near(out[STEP], 0.1 * PAN * 0.5), "{}", out[STEP]);
    assert!(near(out[STEP * 6], (0.1 + 0.2) * PAN * 0.5), "{}", out[STEP * 6]);
    p.mixer[4].muted = true;
    assert!(both(&p).iter().all(|x| *x == 0.0), "a muted group silences what is in it");
}

#[test]
fn a_send_adds_its_level_after_the_fader() {
    let mut p = project(&[0]);
    p.mixer[0].volume = 0.8;
    p.mixer[0].sends = vec![InsertSend { target: 3, level: 0.25 }];
    let out = both(&p);
    assert!(near(out[STEP], 0.1 * PAN * 0.8 * 1.25), "{}", out[STEP]);
    p.mixer[0].sends[0].level = 0.0;
    assert!(near(both(&p)[STEP], 0.1 * PAN * 0.8));
}

#[test]
fn the_compressor_ducks_to_its_key_even_a_muted_one() {
    // The key (channel 2) comes in at step 8.
    let mut p = project(&[0, 8]);
    p.mixer[1].muted = true;
    let plain = both(&p);
    p.mixer[0].effects[0] = ducker(2);
    let ducked = both(&p);
    assert!((ducked[STEP * 6] - plain[STEP * 6]).abs() < 1e-5, "nothing on the key, nothing happens");
    assert!(ducked[STEP * 12] < plain[STEP * 12] * 0.3, "{} of {}", ducked[STEP * 12], plain[STEP * 12]);
    // Its own signal is as loud as before, so without the key it would have worked all along.
    p.mixer[0].effects[0].as_mut().unwrap().sidechain = None;
    assert!(both(&p)[STEP * 6] < plain[STEP * 6] * 0.5);
}

#[test]
fn the_master_can_duck_too() {
    let mut p = project(&[0, 8]);
    p.mixer[1].muted = true;
    p.master_effects[0] = late(300);
    p.master_effects[1] = ducker(2);
    p.mixer[0].effects[0] = late(700);
    let out = both(&p);
    assert!(near(out[STEP * 8 - 1], 0.1 * PAN), "{}", out[STEP * 8 - 1]);
    assert!(out[STEP * 12] < 0.1 * PAN * 0.3);
}

#[test]
fn late_effects_stay_in_time_along_every_path() {
    // Every channel starts at step 4: into a late track, the group it feeds, a late send return,
    // and straight to the master.
    let mut p = project(&[4, 4, 4, 4]);
    p.channels[3].mixer_track = None;
    p.mixer[0].effects[0] = late(1_000);
    p.mixer[0].output = Some(2);
    p.mixer[1].effects[0] = late(300);
    p.mixer[1].sends = vec![InsertSend { target: 9, level: 1.0 }];
    p.mixer[8].effects[0] = late(77);
    let out = both(&p);
    let full = ((0.1 + 0.2) * 2.0 + 0.3 + 0.4) * PAN;
    assert_eq!(out[STEP * 4 - 1], 0.0);
    assert!(near(out[STEP * 4], full), "all at once: {} of {}", out[STEP * 4], soft_limit(full));
}

#[test]
fn a_key_arrives_together_with_the_sound_it_ducks() {
    // The key is late by 2 000 samples, the ducked track by 500 before its compressor.
    let mut p = project(&[0, 8]);
    p.mixer[1].muted = true;
    p.mixer[1].effects[0] = late(2_000);
    p.mixer[0].effects[0] = late(500);
    p.mixer[0].effects[1] = ducker(2);
    let out = both(&p);
    let start = out[STEP * 8 - 1];
    assert!(near(start, 0.1 * PAN));
    let first = (STEP * 8 - 100..STEP * 9).find(|i| out[*i] < start * 0.999).unwrap();
    assert!((STEP * 8..STEP * 8 + 20).contains(&first), "ducks from sample {first}");
}

#[test]
fn soloing_a_member_is_heard_through_its_group_and_still_ducks() {
    let mut p = project(&[0, 0, 8]);
    p.mixer[0].output = Some(6);
    p.mixer[1].output = Some(6);
    p.mixer[0].solo = true;
    assert!(near(both(&p)[STEP], 0.1 * PAN));
    // The key comes out of a group of its own.
    p.mixer[2].output = Some(7);
    p.mixer[0].effects[0] = ducker(7);
    let out = both(&p);
    assert!(near(out[STEP], 0.1 * PAN));
    assert!(out[STEP * 12] < 0.1 * PAN * 0.3);
}

#[test]
fn an_old_project_opens_and_sounds_the_same() {
    let mut p = project(&[0, 3, 7]);
    p.channels[2].mixer_track = None;
    p.mixer[0].effects[0] = late(640);
    (p.mixer[0].volume, p.mixer[0].pan, p.mixer[1].pan) = (0.7, -0.4, 0.3);
    let json = p.to_json().unwrap();
    for field in ["output", "sends", "sidechain"] {
        assert!(!json.contains(&format!("\"{field}\"")), "{field} is only saved when used");
    }
    let opened = Project::from_json(&json).unwrap();
    assert_eq!(Routing::new(&opened), Routing::default());
    let out = both(&opened);
    // Fader and pan as they always were.
    let gain = |volume: f32, pan: f32| ((1.0 - pan) * 0.5).sqrt() * std::f32::consts::SQRT_2 * volume;
    let mixed = PAN * (0.1 * gain(0.7, -0.4) + 0.2 * gain(1.0, 0.3) + 0.3);
    assert!(near(out[STEP * 10], mixed), "{}", out[STEP * 10]);
}

#[test]
fn stems_go_through_groups_and_hear_their_keys_and_add_up_to_the_mix() {
    let mut p = project(&[0, 8, 2]);
    p.mixer[0].effects[0] = ducker(2);
    p.mixer[0].output = Some(6);
    p.mixer[1].output = Some(6);
    p.mixer[5].volume = 0.5;
    p.mixer[2].sends = vec![InsertSend { target: 7, level: 0.5 }];
    p.mixer[6].effects[0] = late(123);
    let mix = both(&p);
    let groups = stem_groups(&p);
    assert_eq!(groups.len(), 3);
    let mut sum = vec![0.0; 90_000];
    for g in &groups {
        let needs = stem_needs(&p, g);
        let stem = export_some(&stem_project(&p, g), &p, &needs.channel_ids, Some(&needs.inserts));
        let mut audio = crate::render::RenderedAudio { right: stem.clone(), left: stem, sample_rate: SR as u32 };
        conform_length(&mut audio, sum.len());
        sum.iter_mut().zip(&audio.left).for_each(|(s, x)| *s += x);
        if g.insert == Some(1) {
            assert_eq!((needs.channel_ids.len(), needs.inserts), (2, vec![1, 6, 2]));
            assert!(audio.left[STEP * 12] < audio.left[STEP] * 0.3, "the stem is ducked");
        }
    }
    for i in [STEP, STEP * 6, STEP * 12] {
        assert!((sum[i] - mix[i]).abs() < 0.005, "step {}: {} and {}", i / STEP, sum[i], mix[i]);
    }
}
