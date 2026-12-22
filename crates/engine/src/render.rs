//! Offline rendering of the arrangement, for song export.
//!
//! Mixing matches the live engine (`audio.rs`): channel pan law and volume, mixer inserts,
//! master volume and the soft limiter.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::Path;

use dspf_api::{DspfEvent, DspfHostInfo};
use dspf_host::PluginInstance;

use crate::audio::soft_limit;
use crate::bus::{Block, Buses, Effect, Strip, chain_latency, inserts_latency};
use crate::delay::DelayLine;
use crate::model::{AutomationClip, AutomationShape, AutomationTarget, MIXER_INSERTS, Project};
use crate::routing::Routing;
use crate::stretch::StretchMode;
use crate::tempo::{BeatGrid, TempoMap, nearest};

/// Steps (16th notes) per bar on the playlist.
pub const STEPS_PER_BAR: u32 = 16;
const BLOCK: usize = 512;
/// How long to keep rendering after the song for reverb and release tails, at most.
const MAX_TAIL_SECONDS: f32 = 8.0;
const SILENCE: f32 = 1.0e-4;

/// A fresh plugin instance for one channel, set up like the live one.
pub struct RenderChannel {
    pub channel_id: u32,
    pub plugin: Box<dyn PluginInstance>,
}

/// One active effect instance for offline rendering on a mixer insert or Master bus.
pub struct RenderFxSlot {
    /// The slot it came from (0-based), so automation can find it even when empty slots are skipped.
    pub slot: usize,
    pub plugin: Box<dyn PluginInstance>,
    /// Wet/dry: 1 is the effect alone, 0 the untouched signal.
    pub mix: f32,
    dry: DelayLine,
}

impl RenderFxSlot {
    pub fn new(slot: usize, plugin: Box<dyn PluginInstance>, mix: f32) -> Self {
        Self { slot, plugin, mix, dry: DelayLine::default() }
    }
}

impl Effect for RenderFxSlot {
    fn slot(&self, _place: usize) -> usize {
        self.slot
    }
    fn is_on(&self) -> bool {
        true
    }
    fn latency(&self) -> usize {
        self.plugin.latency() as usize
    }
    fn run(&mut self, block: &mut Block, (dry_l, dry_r): (&mut [f32], &mut [f32]), host: &DspfHostInfo) {
        process_with_mix(&mut *self.plugin, self.mix, block, dry_l, dry_r, &mut self.dry, host);
    }
}

/// Runs an effect on a bus and blends the result with what went in. At 0 the effect still runs,
/// so reverb and delay tails are alive when the knob comes back up. `dry_*` are scratch buffers
/// at least as long as the block; `dry_line` holds the untouched signal back for as long as the
/// effect takes.
pub(crate) fn process_with_mix(
    plugin: &mut dyn PluginInstance,
    mix: f32,
    block: &mut Block,
    dry_left: &mut [f32],
    dry_right: &mut [f32],
    dry_line: &mut DelayLine,
    host: &DspfHostInfo,
) {
    let latency = plugin.latency() as usize;
    let (left, right) = (&mut *block.left, &mut *block.right);
    let mut run = |left: &mut [f32], right: &mut [f32]| match block.key {
        Some(key) => plugin.process_keyed(left, right, key, &[], host),
        None => plugin.process(left, right, &[], host),
    };
    let frames = left.len().min(right.len());
    if mix >= 0.999 && latency == 0 {
        run(left, right);
        return;
    }
    dry_left[..frames].copy_from_slice(&left[..frames]);
    dry_right[..frames].copy_from_slice(&right[..frames]);
    // Kept going at 100 % too, so turning the knob down doesn't bring back old sound.
    dry_line.process(&mut dry_left[..frames], &mut dry_right[..frames], latency);
    run(left, right);
    if mix >= 0.999 {
        return;
    }
    let m = mix.clamp(0.0, 1.0);
    for i in 0..frames {
        left[i] = dry_left[i] + (left[i] - dry_left[i]) * m;
        right[i] = dry_right[i] + (right[i] - dry_right[i]) * m;
    }
}

pub struct RenderedAudio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    /// For a sound on the playlist: the part of the file this note plays.
    pub region: Option<Region>,
    /// For a sample that follows the tempo in a song where it changes: the tempo it is stretched
    /// to here.
    pub tempo: Option<f32>,
    /// Song position in steps.
    pub step: f64,
    pub on: bool,
    pub note: u8,
    pub velocity: f32,
}

/// Part of an audio file, in steps from the start of the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub from: f64,
    pub len: f64,
    pub fade: Option<ClipFade>,
}

/// The fades of the clip a region belongs to, in steps, and where in the clip the region is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipFade {
    pub fade_in: f64,
    pub fade_out: f64,
    pub before: f64,
    pub after: f64,
}


impl NoteEvent {
    /// The part of the file this note plays: where it starts and how long it is, in seconds.
    pub(crate) fn region_secs(&self, map: &TempoMap) -> Option<(f64, f64)> {
        let r = self.region?;
        let from = match self.tempo {
            Some(bpm) => r.from * 15.0 / bpm as f64,
            // It sounds as it was recorded: at whatever tempos the song had since its start.
            None => map.between(self.step - r.from, self.step),
        };
        Some((from, map.between(self.step, self.step + r.len)))
    }

    /// What a sampler is told just before the note, besides its region.
    pub(crate) fn note_params(&self, map: &TempoMap) -> impl Iterator<Item = (u32, f32)> + use<> {
        let fades = self.region.and_then(|r| r.fade.map(|f| (f, r.len))).map(|(f, len)| {
            let (start, stop) = (self.step - f.before, self.step + len + f.after);
            [
                (dspf_host::PARAM_FADE_IN, map.between(start, start + f.fade_in)),
                (dspf_host::PARAM_FADE_OUT, map.between(stop - f.fade_out, stop)),
                (dspf_host::PARAM_CLIP_BEFORE, map.between(start, self.step)),
                (dspf_host::PARAM_CLIP_AFTER, map.between(self.step + len, stop)),
            ]
            .map(|(id, secs)| (id, secs as f32))
        });
        fades.into_iter().flatten().chain(self.tempo.map(|bpm| (dspf_host::PARAM_SOUND_TEMPO, bpm)))
    }

    /// Queues this event for a plugin. A cropped note-on is preceded by its region.
    pub(crate) fn push_to(&self, out: &mut Vec<DspfEvent>, offset: u32, map: &TempoMap) {
        if !self.on {
            out.push(DspfEvent::note_off(offset, self.note));
            return;
        }
        if let Some((from, len)) = self.region_secs(map) {
            out.push(DspfEvent::param_change(offset, dspf_host::PARAM_REGION_START, from as f32));
            out.push(DspfEvent::param_change(offset, dspf_host::PARAM_REGION_LEN, len as f32));
        }
        for (id, value) in self.note_params(map) {
            out.push(DspfEvent::param_change(offset, id, value));
        }
        out.push(DspfEvent::note_on(offset, self.note, self.velocity));
    }
}

/// The track of a pattern that only plays one audio file from its start: a sound on the playlist.
pub(crate) fn audio_track<'a>(project: &Project, pattern: &'a crate::model::Pattern) -> Option<&'a crate::model::ChannelPattern> {
    let mut used = pattern.tracks.iter().filter(|t| !t.notes.is_empty() || t.steps.iter().any(|s| s.active));
    let track = used.next()?;
    if used.next().is_some() || track.steps.iter().any(|s| s.active) || track.notes.len() != 1 {
        return None;
    }
    let note = &track.notes[0];
    if note.start_step != 0.0 || note.pitch != 60 {
        return None;
    }
    let channel = project.channels.iter().find(|c| c.id == track.channel_id)?;
    (channel.plugin_id == "org.depeche.sampler").then_some(track)
}

/// Every note the arrangement plays, per channel, in time order. Built on the main thread and
/// shared by live song playback and export, so both play exactly the same notes.
#[derive(Debug, Clone, Default)]
pub struct SongSchedule {
    pub events: HashMap<u32, Vec<NoteEvent>>,
    /// End of the last audible clip, in steps.
    pub length_steps: f64,
    /// Automation curves, one lane per target.
    pub lanes: Vec<AutoLane>,
    pub tempo: TempoMap,
    pub beats: BeatGrid,
}

/// All automation clips that drive one target, in song order.
#[derive(Debug, Clone)]
pub struct AutoLane {
    pub target: AutomationTarget,
    segments: Vec<AutoSegment>,
}

#[derive(Debug, Clone)]
struct AutoSegment {
    start_step: f64,
    len_steps: f64,
    min: f32,
    max: f32,
    points: Vec<(f64, f32, AutomationShape)>,
}

impl AutoLane {
    /// The target's value at a song position, or `None` before the first clip (the fader's own
    /// value stays in charge there).
    pub fn value_at(&self, step: f64) -> Option<f32> {
        let seg = self.segments.iter().rev().find(|s| s.start_step <= step)?;
        let t = if seg.len_steps > 0.0 { ((step - seg.start_step) / seg.len_steps).clamp(0.0, 1.0) } else { 1.0 };
        let v = interpolate(&seg.points, t);
        Some(seg.min + (seg.max - seg.min) * v)
    }
}

fn interpolate(points: &[(f64, f32, AutomationShape)], t: f64) -> f32 {
    match points {
        [] => 0.0,
        [only] => only.1,
        _ => {
            if t <= points[0].0 {
                return points[0].1;
            }
            let i = points.partition_point(|p| p.0 <= t);
            if i >= points.len() {
                return points[points.len() - 1].1;
            }
            let (a, b) = (points[i - 1], points[i]);
            let span = b.0 - a.0;
            if span <= 0.0 {
                return b.1;
            }
            let u = ((t - a.0) / span) as f32;
            match a.2 {
                AutomationShape::Linear => a.1 + (b.1 - a.1) * u,
                AutomationShape::Step => a.1,
                AutomationShape::Smooth => a.1 + (b.1 - a.1) * (u * u * (3.0 - 2.0 * u)),
            }
        }
    }
}

fn build_lanes(clips: &[AutomationClip]) -> Vec<AutoLane> {
    let mut lanes: Vec<AutoLane> = Vec::new();
    for c in clips.iter().filter(|c| !c.muted && c.length_bars > 0.0 && !c.points.is_empty()) {
        let mut points: Vec<(f64, f32, AutomationShape)> =
            c.points.iter().map(|p| (p.t.clamp(0.0, 1.0), p.v.clamp(0.0, 1.0), p.shape)).collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let seg = AutoSegment {
            start_step: c.bar * STEPS_PER_BAR as f64,
            len_steps: c.length_bars * STEPS_PER_BAR as f64,
            min: c.min,
            max: c.max,
            points,
        };
        match lanes.iter_mut().find(|l| l.target == c.target) {
            Some(lane) => lane.segments.push(seg),
            None => lanes.push(AutoLane { target: c.target, segments: vec![seg] }),
        }
    }
    for lane in &mut lanes {
        lane.segments.sort_by(|a, b| a.start_step.total_cmp(&b.start_step));
    }
    lanes
}

impl SongSchedule {
    pub fn build(project: &Project) -> Self {
        Self {
            events: schedule(project),
            length_steps: song_length_steps(project),
            lanes: build_lanes(&project.automation),
            tempo: project.tempo_map(),
            beats: BeatGrid::new(project),
        }
    }

    /// Index of the first event at or after `step`, for seeking.
    pub fn first_at(events: &[NoteEvent], step: f64) -> usize {
        events.partition_point(|e| e.step < step)
    }
}

/// Length of the song in steps: the end of the last clip that will be heard.
pub fn song_length_steps(project: &Project) -> f64 {
    audible_clips(project)
        .map(|c| (c.bar + c.length_bars) * STEPS_PER_BAR as f64)
        .fold(0.0, f64::max)
}

fn audible_clips(project: &Project) -> impl Iterator<Item = &crate::model::ArrangementClip> {
    project.arrangement.iter().filter(|c| {
        !c.muted
            && c.length_bars > 0.0
            && c.pattern < project.patterns.len()
            && !project.muted_tracks.contains(&c.track)
    })
}

/// Every note the song plays, per channel, sorted by time (note-offs first at equal times, so a
/// repeated note retriggers cleanly).
fn schedule(project: &Project) -> HashMap<u32, Vec<NoteEvent>> {
    let mut out: HashMap<u32, Vec<NoteEvent>> = HashMap::new();
    let swing = project.swing.clamp(0.0, 0.45) as f64;
    // When each channel's sounds play, to tell where two of them overlap.
    let mut sounding: HashMap<u32, Vec<(f64, f64)>> = HashMap::new();

    // Their recordings play instead.
    let map = project.tempo_map();
    let tempos = map.tempos();
    // The tempo a sample that follows the song is stretched to at a step.
    let follow = |channel: u32, step: f64| -> Option<f32> {
        let ch = project.channels.iter().find(|c| c.id == channel).filter(|_| !map.is_constant())?;
        ch.stretch.filter(|s| s.mode == StretchMode::FollowTempo)?;
        nearest(&tempos, map.bpm_at(step))
    };
    let frozen: Vec<u32> = project.channels.iter().filter(|c| project.is_frozen(c)).map(|c| c.id).collect();

    for clip in audible_clips(project) {
        let pattern = &project.patterns[clip.pattern];
        let len = pattern.effective_len_steps() as f64;
        let start = clip.bar.max(0.0) * STEPS_PER_BAR as f64;
        let end = start + clip.length_bars * STEPS_PER_BAR as f64;

        if let Some(track) = audio_track(project, pattern) {
            if frozen.contains(&track.channel_id) {
                continue;
            }
            let events = out.entry(track.channel_id).or_default();
            let (note, velocity) = (track.notes[0].pitch, track.notes[0].velocity);
            let spans = sounding.entry(track.channel_id).or_default();
            let steps = |bars: f64| bars.clamp(0.0, clip.length_bars) * STEPS_PER_BAR as f64;
            let (fade_in, fade_out) = (steps(clip.fade_in_bars), steps(clip.fade_out_bars));
            let mut base = start - clip.offset_bars.max(0.0) * STEPS_PER_BAR as f64;
            while base < end {
                let on = base.max(start);
                let off = (base + len).min(end);
                if off - on > 1e-6 {
                    let fade = (fade_in > 0.0 || fade_out > 0.0).then(|| ClipFade { fade_in, fade_out, before: on - start, after: end - off });
                    spans.push((on, off));
                    // What is stretched to the song has another length at every tempo.
                    let parts = if follow(track.channel_id, on).is_some() { map.split(on, off) } else { vec![(on, off)] };
                    for (from, to) in parts {
                        let fade = fade.map(|f| ClipFade { before: from - start, after: end - to, ..f });
                        let region = Some(Region { from: from - base, len: to - from, fade });
                        events.push(NoteEvent { step: from, on: true, note, velocity, region, tempo: follow(track.channel_id, from) });
                    }
                    events.push(NoteEvent { step: off, on: false, note, velocity: 0.0, region: None, tempo: None });
                }
                base += len;
            }
            continue;
        }

        let mut base = start;
        while base < end {
            for track in pattern.tracks.iter().filter(|t| !frozen.contains(&t.channel_id)) {
                let events = out.entry(track.channel_id).or_default();
                let mut add = |on: f64, off: f64, note: u8, velocity: f32| {
                    if on >= end {
                        return;
                    }
                    events.push(NoteEvent { step: on, on: true, note, velocity, region: None, tempo: follow(track.channel_id, on) });
                    events.push(NoteEvent { step: off.min(end), on: false, note, velocity: 0.0, region: None, tempo: None });
                };

                for (idx, cell) in track.steps.iter().enumerate() {
                    if !cell.active || idx as f64 >= len {
                        continue;
                    }
                    let swing_offset = if idx % 2 == 1 { swing * 0.5 } else { 0.0 };
                    let on = base + idx as f64 + swing_offset;
                    add(on, on + 0.8, cell.note, cell.velocity);
                }
                for note in &track.notes {
                    let on = base + (note.start_step as f64).rem_euclid(len);
                    add(on, on + note.duration_steps.max(0.1) as f64, note.pitch, note.velocity);
                }
            }
            base += len;
        }
    }

    // A note-off stops every note of its pitch, so it would cut the other half of a crossfade
    // between two parts of one recording. Sounds end by themselves, at the end of their region.
    for (channel, spans) in &sounding {
        if let Some(events) = out.get_mut(channel) {
            events.retain(|e| e.on || !spans.iter().any(|&(on, off)| on + 1e-6 < e.step && e.step < off - 1e-6));
        }
    }

    for events in out.values_mut() {
        events.sort_by(|a, b| a.step.total_cmp(&b.step).then(a.on.cmp(&b.on)));
    }
    out
}

/// Renders the arrangement without mixer FX (convenience wrapper for tests).
pub fn render_song(
    project: &Project,
    channels: &mut [RenderChannel],
    sample_rate: f32,
    progress: impl FnMut(f32) -> bool,
) -> Result<RenderedAudio, String> {
    let mut no_ins: Vec<Vec<RenderFxSlot>> = Vec::new();
    let mut no_master: Vec<RenderFxSlot> = Vec::new();
    render_song_with_fx(project, channels, &mut no_ins, &mut no_master, sample_rate, progress)
}

/// Renders the arrangement including stacked insert & master effects. `progress` gets 0..1 and returns `false` to cancel.
pub fn render_song_with_fx(
    project: &Project,
    channels: &mut [RenderChannel],
    insert_fx: &mut [Vec<RenderFxSlot>],
    master_fx: &mut [RenderFxSlot],
    sample_rate: f32,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<RenderedAudio, String> {
    let song = SongSchedule::build(project);
    let song_steps = song.length_steps;
    if song_steps <= 0.0 {
        return Err("The arrangement is empty: place some patterns on the playlist first".into());
    }

    let map = song.tempo;
    let rate = sample_rate as f64;
    let song_samples = (map.secs(song_steps) * rate - 1e-6).ceil() as usize;
    let max_samples = song_samples + (MAX_TAIL_SECONDS * sample_rate) as usize;
    let routing = Routing::new(project);
    let mut buses = Buses::new(BLOCK, false);

    let notes = song.events;
    let mut cursors: HashMap<u32, usize> = HashMap::new();

    let settings: HashMap<u32, &crate::model::Channel> =
        project.channels.iter().map(|c| (c.id, c)).collect();
    let any_solo = project.channels.iter().any(|c| c.solo);

    for ch in channels.iter_mut() {
        ch.plugin.reset(sample_rate);
    }
    for bus in insert_fx.iter_mut() {
        for fx in bus.iter_mut() {
            fx.plugin.reset(sample_rate);
        }
    }
    for fx in master_fx.iter_mut() {
        fx.plugin.reset(sample_rate);
    }


    // Effects that look ahead make everything come out late. The file starts when the song does.
    let skip = inserts_latency(&routing, insert_fx) + chain_latency(master_fx);

    // Faders and pans as automation moves them while rendering.
    let mut chan_mix: HashMap<u32, (f32, f32)> = project.channels.iter().map(|c| (c.id, (c.volume, c.pan))).collect();
    let mut strips: [Strip; MIXER_INSERTS] = std::array::from_fn(|b| match project.mixer.get(b) {
        Some(m) => Strip { volume: m.volume, pan: m.pan, muted: m.muted, solo: m.solo },
        None => Strip { volume: 1.0, pan: 0.0, muted: true, solo: false },
    });
    let mut master_volume = project.master_volume;
    let lanes = song.lanes;

    let mut left = Vec::with_capacity(max_samples);
    let mut right = Vec::with_capacity(max_samples);
    let (mut ch_l, mut ch_r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let (mut mix_l, mut mix_r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut events: Vec<DspfEvent> = Vec::new();
    let mut last_loud = 0usize;
    let mut pos = 0usize;
    let mut released = false;

    while pos < max_samples + skip {
        let frames = BLOCK.min(max_samples + skip - pos);
        let block_start = map.step(pos as f64 / rate);
        let block_end = map.step((pos + frames) as f64 / rate);
        let host = DspfHostInfo { sample_rate, bpm: map.bpm_at(block_start), is_playing: true };

        for lane in &lanes {
            let Some(v) = lane.value_at(block_start) else { continue };
            match lane.target {
                AutomationTarget::MasterVolume => master_volume = v.clamp(0.0, 1.5),
                AutomationTarget::ChannelVolume { channel } => {
                    if let Some(m) = chan_mix.get_mut(&channel) {
                        m.0 = v.clamp(0.0, 1.5);
                    }
                }
                AutomationTarget::ChannelPan { channel } => {
                    if let Some(m) = chan_mix.get_mut(&channel) {
                        m.1 = v.clamp(-1.0, 1.0);
                    }
                }
                AutomationTarget::ChannelParam { channel, param } => {
                    if let Some(c) = channels.iter_mut().find(|c| c.channel_id == channel) {
                        c.plugin.set_param(param, v);
                    }
                }
                AutomationTarget::InsertVolume { insert } => {
                    if let Some(m) = strips.get_mut((insert as usize).wrapping_sub(1)) {
                        m.volume = v.clamp(0.0, 1.5);
                    }
                }
                AutomationTarget::InsertPan { insert } => {
                    if let Some(m) = strips.get_mut((insert as usize).wrapping_sub(1)) {
                        m.pan = v.clamp(-1.0, 1.0);
                    }
                }
                AutomationTarget::FxParam { bus, slot, param } => {
                    let chain = if bus == 0 { Some(&mut *master_fx) } else { insert_fx.get_mut(bus as usize - 1).map(|b| &mut **b) };
                    if let Some(fx) = chain.and_then(|c| c.iter_mut().find(|f| f.slot == slot as usize)) {
                        fx.plugin.set_param(param, v);
                    }
                }
            }
        }

        mix_l[..frames].fill(0.0);
        mix_r[..frames].fill(0.0);
        buses.begin(frames);

        for ch in channels.iter_mut() {
            events.clear();
            if let Some(list) = notes.get(&ch.channel_id) {
                let cursor = cursors.entry(ch.channel_id).or_insert(0);
                while *cursor < list.len() && list[*cursor].step < block_end {
                    let ev = list[*cursor];
                    // A hair more, so that rounding doesn't put it a sample early.
                    let offset = (map.secs(ev.step) * rate + 1e-6 - pos as f64).max(0.0) as usize;
                    let offset = offset.min(frames - 1) as u32;
                    ev.push_to(&mut events, offset, &map);
                    *cursor += 1;
                }
            }
            // Make sure nothing hangs into the tail.
            if !released && pos + frames >= song_samples {
                let at = song_samples.saturating_sub(pos).min(frames - 1) as u32;
                events.push(DspfEvent::all_notes_off(at));
            }
            events.sort_by_key(|e| e.sample_offset);

            ch_l[..frames].fill(0.0);
            ch_r[..frames].fill(0.0);
            ch.plugin.process(&mut ch_l[..frames], &mut ch_r[..frames], &events, &host);

            let Some(set) = settings.get(&ch.channel_id) else { continue };
            let audible = if any_solo { set.solo } else { !set.muted };
            if !audible {
                continue;
            }
            let (volume, pan) = chan_mix.get(&ch.channel_id).copied().unwrap_or((set.volume, set.pan));
            let pan_l = ((1.0 - pan) * 0.5).sqrt() * volume;
            let pan_r = ((1.0 + pan) * 0.5).sqrt() * volume;
            let (out_l, out_r) = match set.mixer_track.map(|t| t as usize - 1) {
                Some(b) if b < MIXER_INSERTS => buses.insert(b, frames),
                _ => (&mut mix_l[..frames], &mut mix_r[..frames]),
            };
            for i in 0..frames {
                out_l[i] += ch_l[i] * pan_l;
                out_r[i] += ch_r[i] * pan_r;
            }
        }
        if pos + frames >= song_samples {
            released = true;
        }

        buses.mix(&routing, &strips, insert_fx, master_fx, (&mut mix_l[..frames], &mut mix_r[..frames]), None, &host);

        for i in skip.saturating_sub(pos).min(frames)..frames {
            let l = soft_limit(mix_l[i] * master_volume);
            let r = soft_limit(mix_r[i] * master_volume);
            if l.abs() > SILENCE || r.abs() > SILENCE {
                last_loud = left.len();
            }
            left.push(l);
            right.push(r);
        }
        pos += frames;

        // Past the song: stop once the tail has been quiet for half a second.
        let written = left.len();
        if written > song_samples && written - last_loud.max(song_samples) > (sample_rate * 0.5) as usize {
            break;
        }
        if !progress((pos.min(song_samples) as f32 / song_samples as f32).min(0.99)) {
            return Err("Export cancelled".into());
        }
    }

    // Trim the silent end (but never cut the song itself) and fade the last few ms.
    let keep = (last_loud + (sample_rate * 0.05) as usize).max(song_samples).min(left.len());
    left.truncate(keep);
    right.truncate(keep);
    let fade = ((sample_rate * 0.01) as usize).min(keep);
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        left[keep - 1 - i] *= g;
        right[keep - 1 - i] *= g;
    }

    progress(1.0);
    Ok(RenderedAudio {
        left,
        right,
        sample_rate: sample_rate.round() as u32,
    })
}

/// File formats for song export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// PCM WAV; 16 or 24 bits integer, or 32 for 32-bit float.
    Wav { bits: u16 },
    /// Constant-bitrate MP3 (kbps: 128, 160, 192, 224, 256 or 320).
    Mp3 { kbps: u16 },
}

/// Writes the rendered song to `path` in `format`.
pub fn write_audio(path: &Path, audio: &RenderedAudio, format: ExportFormat) -> Result<(), String> {
    match format {
        ExportFormat::Wav { bits } => write_wav(path, audio, bits).map_err(|e| e.to_string()),
        ExportFormat::Mp3 { kbps } => write_mp3(path, audio, kbps),
    }
}

/// Writes stereo audio as a WAV file: 16/24-bit PCM, or 32-bit float.
pub fn write_wav(path: &Path, audio: &RenderedAudio, bits: u16) -> io::Result<()> {
    let (bits, float) = match bits {
        16 => (16u16, false),
        32 => (32, true),
        _ => (24, false),
    };
    let bytes = (bits / 8) as u32;
    let frames = audio.left.len().min(audio.right.len());
    let data_len = frames as u32 * 2 * bytes;
    let mut out = io::BufWriter::new(std::fs::File::create(path)?);
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + data_len).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?; // fmt chunk size
    out.write_all(&(if float { 3u16 } else { 1u16 }).to_le_bytes())?; // IEEE float or PCM
    out.write_all(&2u16.to_le_bytes())?; // stereo
    out.write_all(&audio.sample_rate.to_le_bytes())?;
    out.write_all(&(audio.sample_rate * 2 * bytes).to_le_bytes())?; // byte rate
    out.write_all(&((2 * bytes) as u16).to_le_bytes())?; // block align
    out.write_all(&bits.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&data_len.to_le_bytes())?;
    for i in 0..frames {
        for s in [audio.left[i], audio.right[i]] {
            let s = s.clamp(-1.0, 1.0);
            match (bits, float) {
                (32, true) => out.write_all(&s.to_le_bytes())?,
                (16, _) => out.write_all(&((s * 32_767.0).round() as i16).to_le_bytes())?,
                _ => out.write_all(&((s * 8_388_607.0).round() as i32).to_le_bytes()[..3])?,
            }
        }
    }
    out.flush()
}

/// Writes stereo audio as a constant-bitrate MP3 (LAME).
pub fn write_mp3(path: &Path, audio: &RenderedAudio, kbps: u16) -> Result<(), String> {
    use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushNoGap, Quality};

    let bitrate = match kbps {
        0..=143 => Bitrate::Kbps128,
        144..=175 => Bitrate::Kbps160,
        176..=207 => Bitrate::Kbps192,
        208..=239 => Bitrate::Kbps224,
        240..=287 => Bitrate::Kbps256,
        _ => Bitrate::Kbps320,
    };
    let err = |e: &dyn std::fmt::Display| format!("MP3 encoder: {e}");
    let mut builder = Builder::new().ok_or("MP3 encoder: could not start LAME")?;
    builder.set_num_channels(2).map_err(|e| err(&e))?;
    builder.set_sample_rate(audio.sample_rate).map_err(|e| err(&e))?;
    builder.set_brate(bitrate).map_err(|e| err(&e))?;
    builder.set_quality(Quality::Best).map_err(|e| err(&e))?;
    let mut encoder = builder.build().map_err(|e| err(&e))?;

    let frames = audio.left.len().min(audio.right.len());
    let mut out = Vec::with_capacity(frames / 4);
    const CHUNK: usize = 8192;
    let mut start = 0;
    while start < frames {
        let end = (start + CHUNK).min(frames);
        let input = DualPcm {
            left: &audio.left[start..end],
            right: &audio.right[start..end],
        };
        out.reserve(mp3lame_encoder::max_required_buffer_size(end - start));
        encoder.encode_to_vec(input, &mut out).map_err(|e| err(&e))?;
        start = end;
    }
    out.reserve(7200);
    encoder.flush_to_vec::<FlushNoGap>(&mut out).map_err(|e| err(&e))?;
    std::fs::write(path, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ArrangementClip;
    use dspf_host::ParamInfo;

    /// Outputs a constant 0.5 while any note is held.
    struct Gate {
        held: usize,
    }

    impl PluginInstance for Gate {
        fn reset(&mut self, _sample_rate: f32) {
            self.held = 0;
        }
        fn params(&self) -> &[ParamInfo] {
            &[]
        }
        fn get_param(&self, _id: u32) -> f32 {
            0.0
        }
        fn set_param(&mut self, _id: u32, _value: f32) {}
        fn process(&mut self, left: &mut [f32], right: &mut [f32], events: &[DspfEvent], _host: &DspfHostInfo) {
            let mut ev = events.iter().peekable();
            for i in 0..left.len() {
                while let Some(e) = ev.peek() {
                    if e.sample_offset as usize > i {
                        break;
                    }
                    match e.kind {
                        dspf_api::DspfEventKind::NoteOn => self.held += 1,
                        dspf_api::DspfEventKind::NoteOff => self.held = self.held.saturating_sub(1),
                        dspf_api::DspfEventKind::AllNotesOff => self.held = 0,
                        _ => {}
                    }
                    ev.next();
                }
                let v = if self.held > 0 { 0.5 } else { 0.0 };
                left[i] = v;
                right[i] = v;
            }
        }
    }

    #[test]
    fn renders_only_the_arranged_bars() {
        let mut project = Project::starter();
        project.arrangement = vec![ArrangementClip {
            id: 1,
            track: 0,
            bar: 1.0,
            pattern: 0,
            length_bars: 1.0,
            muted: false, offset_bars: 0.0,
            fade_in_bars: 0.0,
            fade_out_bars: 0.0,
        }];
        assert_eq!(song_length_steps(&project), 32.0);

        let sr = 48_000.0;
        let kick = project.channels[0].id;
        let mut channels = vec![RenderChannel { channel_id: kick, plugin: Box::new(Gate { held: 0 }) }];
        let audio = render_song(&project, &mut channels, sr, |_| true).expect("render");

        let bar = (60.0 / project.bpm * 4.0 * sr) as usize;
        // Bar 1 is empty; the kick's first hit lands at the start of bar 2.
        assert!(audio.left[..bar - 10].iter().all(|s| *s == 0.0));
        assert!(audio.left[bar + 100..bar + 200].iter().any(|s| *s != 0.0));
        // Nothing past the song except the fade-out tail.
        assert!(audio.left.len() <= 2 * bar + (sr * 0.06) as usize);
    }

    fn auto_clip(id: u32, bar: f64, len: f64, target: AutomationTarget, points: &[(f64, f32)]) -> AutomationClip {
        AutomationClip {
            id,
            track: 5,
            bar,
            length_bars: len,
            target,
            min: 0.0,
            max: 1.0,
            points: points.iter().map(|&(t, v)| crate::model::AutomationPoint { t, v, shape: AutomationShape::Linear }).collect(),
            muted: false,
        }
    }

    #[test]
    fn a_lane_interpolates_holds_and_waits_for_its_first_clip() {
        let target = AutomationTarget::MasterVolume;
        // Bar 1..3 ramps 0 -> 1; a second clip from bar 5 jumps to a flat 0.5.
        let lanes = build_lanes(&[
            auto_clip(2, 5.0, 1.0, target, &[(0.0, 0.5)]),
            auto_clip(1, 1.0, 2.0, target, &[(1.0, 1.0), (0.0, 0.0)]),
        ]);
        assert_eq!(lanes.len(), 1, "same target, one lane");
        let at = |bar: f64| lanes[0].value_at(bar * STEPS_PER_BAR as f64);
        assert_eq!(at(0.5), None, "before the first clip the fader keeps its own value");
        assert_eq!(at(1.0), Some(0.0));
        assert!((at(2.0).unwrap() - 0.5).abs() < 1e-6, "halfway up the ramp");
        assert_eq!(at(3.0), Some(1.0));
        assert_eq!(at(4.0), Some(1.0), "the last value is held after the clip ends");
        assert_eq!(at(5.5), Some(0.5), "a later clip takes over");
    }

    #[test]
    fn step_and_smooth_segments_shape_the_curve() {
        let target = AutomationTarget::MasterVolume;
        let mut clip = auto_clip(1, 0.0, 4.0, target, &[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);
        // First segment holds, second eases.
        clip.points[0].shape = AutomationShape::Step;
        clip.points[1].shape = AutomationShape::Smooth;
        let lanes = build_lanes(&[clip]);
        let at = |bar: f64| lanes[0].value_at(bar * STEPS_PER_BAR as f64).unwrap();
        assert_eq!(at(0.0), 0.0);
        assert_eq!(at(1.9), 0.0, "a step holds its value right up to the next point");
        assert_eq!(at(2.0), 1.0, "and jumps there");
        assert!((at(3.0) - 0.5).abs() < 1e-6, "smoothstep is exactly halfway at the midpoint");
        assert!(at(2.5) > 0.8, "and stays near the start value early on: {}", at(2.5));
        assert!(at(3.5) < 0.2);
        assert_eq!(at(4.0), 0.0);
    }

    #[test]
    fn stems_render_one_track_each_and_line_up() {
        use crate::stems::{conform_length, stem_groups, stem_length_samples, stem_project};
        let mut project = Project::starter();
        project.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 2.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
        project.master_volume = 0.5;
        project.channels[0].mixer_track = Some(1);
        project.channels[1].mixer_track = Some(2);
        let groups = stem_groups(&project);
        assert!(groups.len() >= 2, "{groups:?}");
        let sr = 48_000u32;
        let want = stem_length_samples(&project, sr);
        let mut peaks = Vec::new();
        for g in &groups {
            let sp = stem_project(&project, g);
            let mut channels: Vec<RenderChannel> = g
                .channel_ids
                .iter()
                .map(|&id| RenderChannel { channel_id: id, plugin: Box::new(Gate { held: 0 }) })
                .collect();
            let mut audio = render_song(&sp, &mut channels, sr as f32, |_| true).expect("render");
            conform_length(&mut audio, want);
            assert_eq!((audio.left.len(), audio.right.len()), (want, want), "every stem is the same length");
            peaks.push(audio.left.iter().fold(0.0f32, |m, s| m.max(s.abs())));
        }
        assert!(peaks.iter().all(|&p| p > 0.05), "each stem carries its own sound: {peaks:?}");
        // The master fader (0.5) is not applied to a stem: the loudest stem is well above half.
        assert!(peaks.iter().cloned().fold(0.0f32, f32::max) > 0.2);
    }

    #[test]
    fn muted_or_empty_automation_clips_are_ignored() {
        let target = AutomationTarget::ChannelVolume { channel: 1 };
        let mut muted = auto_clip(1, 0.0, 1.0, target, &[(0.0, 1.0)]);
        muted.muted = true;
        let empty = auto_clip(2, 0.0, 1.0, target, &[]);
        assert!(build_lanes(&[muted, empty]).is_empty());
    }

    #[test]
    fn range_maps_normalised_points_to_the_parameter() {
        let mut clip = auto_clip(1, 0.0, 1.0, AutomationTarget::ChannelPan { channel: 1 }, &[(0.0, 0.0), (1.0, 1.0)]);
        clip.min = -1.0;
        clip.max = 1.0;
        let lanes = build_lanes(&[clip]);
        assert_eq!(lanes[0].value_at(0.0), Some(-1.0));
        assert!((lanes[0].value_at(8.0).unwrap()).abs() < 1e-6);
        assert_eq!(lanes[0].value_at(16.0), Some(1.0));
    }

    #[test]
    fn export_follows_volume_automation() {
        let mut project = Project::starter();
        project.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 4.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
        let kick = project.channels[0].id;
        project.channels[0].volume = 1.0;
        project.master_volume = 1.0;
        // Master fades from silence to full over the four bars.
        project.automation = vec![auto_clip(1, 0.0, 4.0, AutomationTarget::MasterVolume, &[(0.0, 0.0), (1.0, 1.0)])];
        project.automation[0].max = 1.0;

        let sr = 48_000.0;
        let mut channels = vec![RenderChannel { channel_id: kick, plugin: Box::new(Gate { held: 0 }) }];
        let audio = render_song(&project, &mut channels, sr, |_| true).expect("render");

        let bar = (60.0 / project.bpm * 4.0 * sr) as usize;
        let peak = |from: usize, to: usize| audio.left[from..to].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let early = peak(0, bar / 2);
        let late = peak(3 * bar, 4 * bar);
        assert!(late > early * 3.0, "early {early}, late {late}");
        assert!(late > 0.1);
    }

    #[test]
    fn muted_tracks_and_empty_arrangements_render_nothing() {
        let mut project = Project::starter();
        project.muted_tracks = vec![0, 1];
        assert_eq!(song_length_steps(&project), 0.0);
        let err = render_song(&project, &mut [], 48_000.0, |_| true).err().expect("empty");
        assert!(err.contains("empty"));
    }

    #[test]
    fn wav_header_is_valid() {
        let audio = RenderedAudio {
            left: vec![0.0, 0.5, -0.5],
            right: vec![0.0, 0.25, -1.0],
            sample_rate: 44_100,
        };
        let dir = std::env::temp_dir().join(format!("depeche-wav-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.wav");
        for (bits, size) in [(16u16, 2usize), (24, 3), (32, 4)] {
            write_audio(&path, &audio, ExportFormat::Wav { bits }).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(&bytes[8..16], b"WAVEfmt ");
            assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 44_100);
            assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), bits);
            assert_eq!(bytes.len(), 44 + 3 * 2 * size);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mp3_encodes_a_tone() {
        let sr = 44_100u32;
        let tone: Vec<f32> = (0..sr).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin() * 0.5).collect();
        let audio = RenderedAudio { left: tone.clone(), right: tone, sample_rate: sr };
        let dir = std::env::temp_dir().join(format!("depeche-mp3-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.mp3");
        write_audio(&path, &audio, ExportFormat::Mp3 { kbps: 192 }).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // One second at 192 kbps is about 24 KB; frames start with an MPEG sync word.
        assert!(bytes.len() > 20_000 && bytes.len() < 30_000, "{}", bytes.len());
        assert_eq!(bytes[0], 0xFF);
        assert_eq!(bytes[1] & 0xE0, 0xE0);
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod crop_tests {
    use super::*;
    use crate::model::{ArrangementClip, PianoNote, Project};

    /// One four-bar sound, not placed yet, and its channel.
    fn sound_project() -> (Project, u32) {
        let mut p = Project::starter();
        let id = p.channels[0].id;
        p.channels[0].plugin_id = "org.depeche.sampler".into();
        let ids: Vec<u32> = p.channels.iter().map(|c| c.id).collect();
        let mut pat = crate::model::Pattern::new("song".to_string(), 64, &ids);
        for t in &mut pat.tracks {
            t.notes.clear();
            t.steps.iter_mut().for_each(|s| s.active = false);
        }
        pat.ensure_track(id).notes.push(PianoNote { id: 1, pitch: 60, start_step: 0.0, duration_steps: 64.0, velocity: 0.9 });
        p.patterns = vec![pat];
        (p, id)
    }

    /// The sound placed at bar `bar` with the given crop.
    fn notes(bar: f64, offset_bars: f64, length_bars: f64) -> Vec<(f64, bool, Option<Region>)> {
        let (mut p, id) = sound_project();
        p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar, pattern: 0, length_bars, muted: false, offset_bars, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
        schedule(&p).remove(&id).unwrap().iter().map(|e| (e.step, e.on, e.region)).collect()
    }

    fn region(from: f64, len: f64) -> Option<Region> {
        Some(Region { from, len, fade: None })
    }

    #[test]
    fn uncropped() {
        assert_eq!(notes(0.0, 0.0, 4.0), vec![(0.0, true, region(0.0, 64.0)), (64.0, false, None)]);
    }

    #[test]
    fn cropped_from_the_right() {
        assert_eq!(notes(0.0, 0.0, 1.5), vec![(0.0, true, region(0.0, 24.0)), (24.0, false, None)]);
    }

    #[test]
    fn cropped_from_the_left() {
        assert_eq!(notes(1.0, 1.0, 3.0), vec![(16.0, true, region(16.0, 48.0)), (64.0, false, None)]);
    }

    #[test]
    fn cropped_from_both_ends() {
        assert_eq!(notes(0.5, 0.5, 2.0), vec![(8.0, true, region(8.0, 32.0)), (40.0, false, None)]);
    }

    /// Two parts of one recording, the second starting a bar before the first ends.
    #[test]
    fn a_crossfade_keeps_both_parts_sounding() {
        let (mut p, id) = sound_project();
        let clip = |id, bar, offset_bars, fade_in_bars, fade_out_bars| ArrangementClip {
            id, track: 0, bar, pattern: 0, length_bars: 2.0, muted: false, offset_bars, fade_in_bars, fade_out_bars,
        };
        p.arrangement = vec![clip(1, 0.0, 0.0, 0.0, 1.0), clip(2, 1.0, 2.0, 1.0, 0.0)];
        let events: Vec<_> = schedule(&p).remove(&id).unwrap().iter().map(|e| (e.step, e.on)).collect();
        assert_eq!(events, vec![(0.0, true), (16.0, true), (48.0, false)]);
    }

    /// Exported with the real sampler: noise crossfaded into other noise stays as loud, a faded
    /// clip starts from nothing, and a clip without fades is what it always was.
    #[test]
    fn a_crossfade_is_even_in_an_export() {
        use plugins_builtin::sampler::{SampleData, SamplerInstance};
        let (mut p, id) = sound_project();
        p.bpm = 240.0; // a bar a second
        let sr = 48_000usize;
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..sr * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f32 / 65_536.0 - 0.5
            })
            .collect();
        let sample = SampleData { left: std::sync::Arc::new(noise.clone()), right: std::sync::Arc::new(noise), sample_rate: sr as f32 };
        let mut render = |arrangement: Vec<ArrangementClip>| {
            p.arrangement = arrangement;
            let mut channels = vec![RenderChannel { channel_id: id, plugin: Box::new(SamplerInstance::new(sample.clone(), sr as f32)) }];
            render_song(&p, &mut channels, sr as f32, |_| true).expect("render").left
        };
        let clip = |id, bar, length_bars, offset_bars, fade_in_bars, fade_out_bars| ArrangementClip {
            id, track: 0, bar, pattern: 0, length_bars, muted: false, offset_bars, fade_in_bars, fade_out_bars,
        };
        let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        let crossed = render(vec![clip(1, 0.0, 1.5, 0.0, 0.0, 0.5), clip(2, 1.0, 1.5, 2.0, 0.5, 0.0)]);
        let level = rms(&crossed[sr / 2..sr]);
        for tenth in 10..15 {
            let part = rms(&crossed[sr / 10 * tenth..sr / 10 * (tenth + 1)]);
            assert!((part / level - 1.0).abs() < 0.06, "{tenth}: {part} against {level}");
        }
        let plain = render(vec![clip(1, 0.0, 2.0, 0.0, 0.0, 0.0)]);
        let faded = render(vec![clip(1, 0.0, 2.0, 0.0, 1.0, 0.0)]);
        assert!(rms(&faded[..sr / 50]) < 0.05 * rms(&plain[..sr / 50]));
        assert_eq!(faded[sr + 100..sr + 200], plain[sr + 100..sr + 200]);
    }

    #[test]
    fn fades_count_from_the_clip_even_when_the_sound_repeats() {
        let (mut p, id) = sound_project();
        p.arrangement = vec![ArrangementClip {
            id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 5.0, muted: false, offset_bars: 0.0, fade_in_bars: 1.0, fade_out_bars: 9.0,
        }];
        let fades: Vec<_> = schedule(&p).remove(&id).unwrap().iter().filter_map(|e| e.region?.fade).collect();
        let fade = |before, after| ClipFade { fade_in: 16.0, fade_out: 80.0, before, after };
        assert_eq!(fades, vec![fade(0.0, 16.0), fade(64.0, 0.0)]);
    }

    #[test]
    fn stretched_past_the_end_loops_from_the_start() {
        assert_eq!(
            notes(0.0, 3.0, 2.0),
            vec![(0.0, true, region(48.0, 16.0)), (16.0, false, None), (16.0, true, region(0.0, 16.0)), (32.0, false, None)]
        );
    }
}
