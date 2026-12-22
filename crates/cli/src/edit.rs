//! Changing a project that exists, one operation at a time: what an agent does to the song that is
//! open in the app. Channels and patterns are named the way the user sees them.

use std::collections::BTreeMap;
use std::path::Path;

use engine::render::song_length_steps;
use engine::{ArrangementClip, AutomationTarget, Channel, FX_SLOTS, Pattern, PianoNote, Project, Signature, SongMarker, TimeChange};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::compose::{self, ChannelSpec, EffectSpec, Hits, NoteSpec, PALETTE, Setting, key};
use crate::ops::{Headless, Result};

/// The most operations in one call.
const MAX_OPS: usize = 200;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    SetSong { name: Option<String>, bpm: Option<f32>, swing: Option<f32>, master_volume: Option<f32> },
    AddChannel(ChannelSpec),
    SetChannel {
        channel: String,
        name: Option<String>,
        volume: Option<f32>,
        pan: Option<f32>,
        muted: Option<bool>,
        solo: Option<bool>,
        preset: Option<String>,
        #[serde(default)]
        params: BTreeMap<String, Setting>,
    },
    RemoveChannel { channel: String },
    AddPattern { name: String, bars: Option<u32> },
    RenamePattern { pattern: String, name: String },
    RemovePattern { pattern: String },
    /// Writes notes and hits. A channel that is named gets exactly these, unless `add` is set.
    SetNotes {
        pattern: String,
        #[serde(default)]
        notes: Vec<NoteSpec>,
        #[serde(default)]
        hits: BTreeMap<String, Hits>,
        /// Channels to empty in this pattern, even if nothing is written to them.
        #[serde(default)]
        clear: Vec<String>,
        #[serde(default)]
        add: bool,
    },
    PlaceClip { pattern: String, bar: f64, bars: Option<f64>, track: Option<u32> },
    RemoveClip { id: u32 },
    ClearArrangement {},
    /// Changes the tempo or the time signature on the way, replacing the changes there were.
    SetTempoChanges { changes: Vec<TempoChangeSpec> },
    /// Names the parts of the song, replacing the markers there were.
    SetMarkers { markers: Vec<MarkerSpec> },
    /// On a channel's mixer track, or on the master when no channel is given.
    AddEffect {
        channel: Option<String>,
        plugin: String,
        mix: Option<f32>,
        preset: Option<String>,
        #[serde(default)]
        params: BTreeMap<String, Setting>,
    },
    /// `slot` counts from 1, as in the mixer.
    RemoveEffect { channel: Option<String>, slot: usize },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempoChangeSpec {
    bar: f64,
    bpm: Option<f32>,
    /// Like "3/4".
    signature: Option<String>,
}

fn signature(text: &str) -> Result<Signature> {
    text.split_once('/')
        .and_then(|(beats, unit)| Some(Signature { beats: beats.trim().parse().ok()?, unit: unit.trim().parse().ok()? }))
        .filter(|s| s.is_valid())
        .ok_or_else(|| format!("`{text}` is not a time signature: give 1 to 32 beats of a 2, 4, 8 or 16, like \"3/4\""))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkerSpec {
    bar: f64,
    name: String,
}

/// Does all of it or, if one operation is wrong, nothing. Returns what was done and any warnings.
pub fn apply(project: &mut Project, ops: Value, plugins_dir: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let Value::Array(list) = ops else { return Err("`operations` must be a list".into()) };
    if list.is_empty() || list.len() > MAX_OPS {
        return Err(format!("`operations` needs 1 to {MAX_OPS} entries"));
    }
    let mut next = project.clone();
    let mut done = Vec::new();
    let mut ctx = Ctx { h: Headless::new(plugins_dir), known: None, plugins_dir, warnings: Vec::new() };
    for (i, value) in list.into_iter().enumerate() {
        let at = format!("operation {}", i + 1);
        let op: Op = serde_json::from_value(value).map_err(|e| format!("{at}: {e}. Nothing was changed."))?;
        done.push(ctx.run(&mut next, op).map_err(|e| format!("{at}: {e}. Nothing was changed."))?);
    }
    next.normalize();
    *project = next;
    Ok((done, ctx.warnings))
}

struct Ctx<'a> {
    h: Headless,
    /// Every plugin here. Looking for VSTs is slow, so only once and only if one is needed.
    known: Option<Vec<compose::Found>>,
    plugins_dir: &'a Path,
    warnings: Vec<String>,
}

fn volume(v: f32) -> f32 {
    v.clamp(0.0, 1.5)
}

/// Finds something by its name, or by `#3` for the third.
fn find(names: impl Iterator<Item = String>, wanted: &str, what: &str) -> Result<usize> {
    let names: Vec<String> = names.collect();
    if let Some(n) = wanted.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) {
        return if (1..=names.len()).contains(&n) { Ok(n - 1) } else { Err(format!("there is no {what} number {n}")) };
    }
    let hits: Vec<usize> = (0..names.len()).filter(|&i| key(&names[i]) == key(wanted)).collect();
    match hits[..] {
        [one] => Ok(one),
        [] => Err(format!("no {what} named `{wanted}`; there are: {}", names.join(", "))),
        _ => Err(format!("{} {what}s are named `{wanted}`; use its number, such as `#{}`", hits.len(), hits[0] + 1)),
    }
}

fn channel(p: &Project, name: &str) -> Result<usize> {
    find(p.channels.iter().map(|c| c.name.clone()), name, "channel")
}

fn pattern(p: &Project, name: &str) -> Result<usize> {
    find(p.patterns.iter().map(|c| c.name.clone()), name, "pattern")
}

/// The insert (0-based) a channel plays through, giving it one if it has none.
fn insert_of(p: &mut Project, index: usize) -> Result<usize> {
    if p.channels[index].mixer_track.is_none() {
        p.channels[index].mixer_track = Some(p.free_mixer_track().ok_or("no free mixer track for its effects")?);
    }
    Ok(p.channels[index].mixer_track.unwrap_or(1) as usize - 1)
}

impl Ctx<'_> {
    fn known(&mut self) -> &[compose::Found] {
        if self.known.is_none() {
            self.known = Some(compose::candidates(&self.h));
        }
        self.known.as_deref().unwrap_or_default()
    }

    fn effect(&mut self, p: &mut Project, name: Option<&str>, spec: &EffectSpec) -> Result<String> {
        self.known();
        let known = self.known.as_deref().unwrap_or_default();
        let made = compose::effect_slot(&self.h, known, spec, "the effect", &mut self.warnings)?;
        let label = made.name.clone();
        let (slots, place) = match name {
            None => (&mut p.master_effects, "the master".to_string()),
            Some(n) => {
                let c = channel(p, n)?;
                let insert = insert_of(p, c)?;
                let place = p.channels[c].name.clone();
                (&mut p.mixer[insert].effects, place)
            }
        };
        let free = (0..FX_SLOTS).find(|&s| slots.get(s).is_none_or(Option::is_none)).ok_or_else(|| format!("{place} already has {FX_SLOTS} effects"))?;
        if slots.len() < FX_SLOTS {
            slots.resize(FX_SLOTS, None);
        }
        slots[free] = Some(made);
        Ok(format!("added {label} to {place}"))
    }

    fn run(&mut self, p: &mut Project, op: Op) -> Result<String> {
        match op {
            Op::SetSong { name, bpm, swing, master_volume } => {
                if let Some(bpm) = bpm {
                    if !(40.0..=260.0).contains(&bpm) {
                        return Err("`bpm` must be 40 to 260".into());
                    }
                    p.set_tempo(bpm, p.time_changes.clone());
                }
                if let Some(n) = name {
                    p.name = n;
                }
                p.swing = swing.map_or(p.swing, |s| s.clamp(0.0, 0.45));
                p.master_volume = master_volume.map_or(p.master_volume, volume);
                Ok(format!("song: {} BPM", p.bpm))
            }
            Op::AddChannel(spec) => {
                if spec.bus.is_some() || spec.humanize != 0.0 {
                    return Err("`bus` and `humanize` only work in ghostnote_app_compose".into());
                }
                if p.channels.iter().any(|c| key(&c.name) == key(&spec.name)) {
                    return Err(format!("there already is a channel named `{}`", spec.name));
                }
                let root = compose::samples_dir(self.plugins_dir);
                let (found, sample_path, sound) = compose::source(self.known(), &root, &spec, "the channel")?;
                let made = compose::set_up(&self.h, &found, spec.preset.as_deref(), &spec.params, true, "the channel")?;
                if let Some(e) = made.problem {
                    self.warnings.push(format!("{} could not be checked here: {e}", found.name));
                }
                let id = p.alloc_channel_id();
                let mixer_track = p.free_mixer_track();
                p.channels.push(Channel {
                    id,
                    name: spec.name.clone(),
                    plugin_id: found.id,
                    color: PALETTE[id as usize % PALETTE.len()],
                    volume: volume(spec.volume.unwrap_or(0.82)),
                    pan: spec.pan.unwrap_or(0.0).clamp(-1.0, 1.0),
                    muted: spec.muted,
                    solo: false,
                    param_values: made.values,
                    mixer_track,
                    sample_path,
                    stretch: None,
                    slices: Vec::new(),
                    frozen: None,
                    plugin_path: found.path.map(|f| f.to_string_lossy().into_owned()),
                });
                for pat in &mut p.patterns {
                    pat.ensure_track(id);
                }
                for fx in &spec.effects {
                    self.effect(p, Some(&spec.name), fx)?;
                }
                Ok(format!("added channel {} ({sound})", spec.name))
            }
            Op::SetChannel { channel: name, name: new, volume: v, pan, muted, solo, preset, params } => {
                let at = channel(p, &name)?;
                if preset.is_some() || !params.is_empty() {
                    let id = p.channels[at].plugin_id.clone();
                    let found = if id == plugins_builtin::SAMPLER_ID {
                        compose::Found { id, name: "Sampler".into(), path: None, effect: Some(false) }
                    } else {
                        compose::find_plugin(self.known(), &id, false)?
                    };
                    let made = compose::set_up(&self.h, &found, preset.as_deref(), &params, true, &name)?;
                    let changed: Vec<u32> = params.keys().map(|k| compose::find_param(&made.params, k, &name).map(|x| x.id)).collect::<Result<_>>()?;
                    for (id, value) in made.values {
                        if preset.is_some() || changed.contains(&id) {
                            p.channels[at].set_param_value(id, value);
                        }
                    }
                }
                let ch = &mut p.channels[at];
                ch.volume = v.map_or(ch.volume, volume);
                ch.pan = pan.map_or(ch.pan, |x| x.clamp(-1.0, 1.0));
                ch.muted = muted.unwrap_or(ch.muted);
                ch.solo = solo.unwrap_or(ch.solo);
                if let Some(n) = new {
                    ch.name = n;
                }
                Ok(format!("changed {}", ch.name))
            }
            Op::RemoveChannel { channel: name } => {
                let at = channel(p, &name)?;
                if p.channels.len() == 1 {
                    return Err("the last channel can't be removed".into());
                }
                let gone = p.channels.remove(at);
                for pat in &mut p.patterns {
                    pat.tracks.retain(|t| t.channel_id != gone.id);
                }
                p.automation.retain(|a| {
                    !matches!(a.target, AutomationTarget::ChannelVolume { channel } | AutomationTarget::ChannelPan { channel } | AutomationTarget::ChannelParam { channel, .. } if channel == gone.id)
                });
                Ok(format!("removed channel {}", gone.name))
            }
            Op::AddPattern { name, bars } => {
                let bars = bars.unwrap_or(1);
                if !(1..=compose::MAX_BARS_PER_PATTERN).contains(&bars) {
                    return Err(format!("`bars` must be 1 to {}", compose::MAX_BARS_PER_PATTERN));
                }
                if p.patterns.iter().any(|x| key(&x.name) == key(&name)) {
                    return Err(format!("there already is a pattern named `{name}`"));
                }
                let ids: Vec<u32> = p.channels.iter().map(|c| c.id).collect();
                p.patterns.push(Pattern::new(name.clone(), bars as usize * 16, &ids));
                Ok(format!("added pattern {name}"))
            }
            Op::RenamePattern { pattern: from, name } => {
                let at = pattern(p, &from)?;
                p.patterns[at].name = name.clone();
                Ok(format!("renamed {from} to {name}"))
            }
            Op::RemovePattern { pattern: name } => {
                let at = pattern(p, &name)?;
                p.delete_pattern(at).ok_or("the last pattern can't be removed")?;
                Ok(format!("removed pattern {name}"))
            }
            Op::SetNotes { pattern: name, notes, hits, clear, add } => {
                let at = pattern(p, &name)?;
                set_notes(p, at, &notes, &hits, &clear, add)
            }
            Op::PlaceClip { pattern: name, bar, bars, track } => {
                let at = pattern(p, &name)?;
                let len = bars.unwrap_or(p.patterns[at].effective_len_steps() as f64 / 16.0);
                if !(bar >= 0.0 && len > 0.0 && bar.is_finite() && len.is_finite()) {
                    return Err("`bar` must be 0 or more and `bars` above 0".into());
                }
                let free = |t: u32| !p.arrangement.iter().any(|c| c.track == t && c.bar < bar + len - 1e-6 && c.bar + c.length_bars > bar + 1e-6)
                    && !p.automation.iter().any(|c| c.track == t && c.bar < bar + len - 1e-6 && c.bar + c.length_bars > bar + 1e-6);
                let track = match track {
                    Some(t) if !free(t) => return Err(format!("track {t} is taken at bar {bar}; leave `track` out for the first free one")),
                    Some(t) => t,
                    None => (0..).find(|&t| free(t)).unwrap_or(0),
                };
                let id = p.arrangement.iter().map(|c| c.id).max().unwrap_or(0) + 1;
                p.arrangement.push(ArrangementClip {
                    id,
                    track,
                    bar,
                    pattern: at,
                    length_bars: len,
                    muted: false,
                    offset_bars: 0.0,
                    fade_in_bars: 0.0,
                    fade_out_bars: 0.0,
                });
                Ok(format!("placed {name} at bar {bar} on track {track} (clip {id})"))
            }
            Op::RemoveClip { id } => {
                let before = p.arrangement.len();
                p.arrangement.retain(|c| c.id != id);
                if p.arrangement.len() == before { Err(format!("there is no clip {id}")) } else { Ok(format!("removed clip {id}")) }
            }
            Op::ClearArrangement {} => {
                p.arrangement.clear();
                Ok("cleared the playlist".into())
            }
            Op::SetTempoChanges { changes } => {
                let mut list = Vec::new();
                for (id, c) in (1..).zip(changes) {
                    if !(c.bar >= 0.0 && c.bar.is_finite()) || (c.bpm.is_none() && c.signature.is_none()) {
                        return Err("each change needs a `bar` of 0 or more, and a `bpm`, a `signature` or both".into());
                    }
                    if c.bpm.is_some_and(|b| !(40.0..=260.0).contains(&b)) {
                        return Err("`bpm` must be 40 to 260".into());
                    }
                    if c.bpm.is_some() && c.bar == 0.0 {
                        return Err("the tempo at bar 0 is the song's own: use set_song".into());
                    }
                    let signature = c.signature.as_deref().map(signature).transpose()?;
                    list.push(TimeChange { id, bar: c.bar, bpm: c.bpm, signature });
                }
                p.set_tempo(p.bpm, list);
                Ok(format!("set {} changes of tempo or time signature", p.time_changes.len()))
            }
            Op::SetMarkers { markers } => {
                if markers.iter().any(|m| !(m.bar >= 0.0 && m.bar.is_finite()) || m.name.trim().is_empty()) {
                    return Err("each marker needs a `name` and a `bar` of 0 or more".into());
                }
                p.markers = (1..).zip(markers).map(|(id, m)| SongMarker { id, bar: m.bar, name: m.name }).collect();
                Ok(format!("set {} markers", p.markers.len()))
            }
            Op::AddEffect { channel: name, plugin, mix, preset, params } => self.effect(p, name.as_deref(), &EffectSpec { plugin, mix, preset, params }),
            Op::RemoveEffect { channel: name, slot } => {
                let slots = match &name {
                    None => &mut p.master_effects,
                    Some(n) => {
                        let at = channel(p, n)?;
                        let track = p.channels[at].mixer_track.ok_or("it has no mixer track, so no effects")?;
                        &mut p.mixer[track as usize - 1].effects
                    }
                };
                let gone = slot.checked_sub(1).and_then(|s| slots.get_mut(s)).and_then(Option::take);
                gone.map(|fx| format!("removed {}", fx.name)).ok_or_else(|| format!("slot {slot} is empty"))
            }
        }
    }
}

fn set_notes(p: &mut Project, at: usize, notes: &[NoteSpec], hits: &BTreeMap<String, Hits>, clear: &[String], add: bool) -> Result<String> {
    let total = p.patterns[at].num_steps as f32;
    let id = |p: &Project, name: &str| channel(p, name).map(|i| p.channels[i].id);
    let mut empty: Vec<u32> = clear.iter().map(|n| id(p, n)).collect::<Result<_>>()?;
    if !add {
        for name in notes.iter().map(|n| &n.channel).chain(hits.keys()) {
            empty.push(id(p, name)?);
        }
    }
    for ch in empty {
        let track = p.patterns[at].ensure_track(ch);
        track.notes.clear();
        track.steps.iter_mut().for_each(|s| s.active = false);
    }
    let mut count = 0;
    let put = |p: &mut Project, ch: u32, pitch: u8, start: f32, len: f32, velocity: f32| {
        let id = p.alloc_note_id();
        p.patterns[at].ensure_track(ch).notes.push(PianoNote { id, pitch, start_step: start, duration_steps: len, velocity });
    };
    for (i, n) in notes.iter().enumerate() {
        let ch = id(p, &n.channel)?;
        let len = n.length.unwrap_or(1.0);
        if !(len > 0.0 && n.start >= 0.0) {
            return Err(format!("note {}: `start` must be 0 or more and `length` above 0", i + 1));
        }
        for (k, pitch) in compose::pitches(&n.pitch).map_err(|e| format!("note {}: {e}", i + 1))?.into_iter().enumerate() {
            let start = n.start + k as f32 * n.strum.unwrap_or(0.0).max(0.0);
            if start >= total {
                return Err(format!("note {}: starts at step {start}, but the pattern is {total} steps long", i + 1));
            }
            put(p, ch, pitch, start, len.min(total - start).max(0.25), n.velocity.unwrap_or(0.8).clamp(0.05, 1.0));
            count += 1;
        }
    }
    for (name, h) in hits {
        let ch = id(p, name)?;
        for (start, velocity) in compose::hit_steps(h, total).map_err(|e| format!("hits of `{name}`: {e}"))? {
            // On the grid they go into the step buttons, where the user looks for drums.
            let cell = (start.fract() == 0.0).then_some(start as usize);
            match cell.and_then(|i| p.patterns[at].ensure_track(ch).steps.get_mut(i)) {
                Some(step) => (step.active, step.velocity, step.note) = (true, velocity, 60),
                None => put(p, ch, 60, start, 0.5, velocity),
            }
            count += 1;
        }
    }
    Ok(format!("wrote {count} notes in {}", p.patterns[at].name))
}

fn note_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[pitch as usize % 12], pitch as i32 / 12 - 1)
}

fn round(v: f32) -> f64 {
    (v as f64 * 1000.0).round() / 1000.0
}

fn effects(slots: &[Option<engine::EffectSlot>]) -> Vec<Value> {
    slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| json!({ "slot": i + 1, "name": s.name, "plugin": s.plugin_id, "on": s.enabled, "mix": round(s.mix) }))).collect()
}

/// The project as an agent reads it. Notes are listed for `only`, or for every pattern.
pub fn describe(p: &Project, only: Option<&str>) -> Result<Value> {
    let only = only.map(|n| pattern(p, n)).transpose()?;
    let name_of = |id: u32| p.channels.iter().find(|c| c.id == id).map_or("?", |c| c.name.as_str());
    let patterns: Vec<Value> = p
        .patterns
        .iter()
        .enumerate()
        .filter(|(i, _)| only.is_none_or(|o| o == *i))
        .map(|(i, pat)| {
            let mut hits = serde_json::Map::new();
            let mut notes = Vec::new();
            for t in &pat.tracks {
                if t.steps.iter().any(|s| s.active) {
                    hits.insert(name_of(t.channel_id).into(), t.steps.iter().take(pat.num_steps).map(|s| if s.active { 'x' } else { '.' }).collect::<String>().into());
                }
                notes.extend(t.notes.iter().map(|n| json!({ "channel": name_of(t.channel_id), "pitch": note_name(n.pitch), "start": round(n.start_step), "length": round(n.duration_steps), "velocity": round(n.velocity) })));
            }
            json!({ "number": i + 1, "name": pat.name, "steps": pat.num_steps, "hits": hits, "notes": notes })
        })
        .collect();
    let mut channels = Vec::new();
    for c in &p.channels {
        let fx = c.mixer_track.and_then(|t| p.mixer.get(t as usize - 1)).map(|m| effects(&m.effects)).unwrap_or_default();
        channels.push(json!({
            "name": c.name, "plugin": c.plugin_id, "sample": c.sample_path, "volume": round(c.volume), "pan": round(c.pan),
            "muted": c.muted, "solo": c.solo, "mixer_track": c.mixer_track, "effects": fx,
            "frozen": p.is_frozen(c),
        }));
    }
    let clips: Vec<Value> = p
        .arrangement
        .iter()
        .map(|c| json!({ "id": c.id, "pattern": p.patterns.get(c.pattern).map(|x| &x.name), "track": c.track, "bar": c.bar, "bars": c.length_bars, "muted": c.muted }))
        .collect();
    Ok(json!({
        "name": p.name, "bpm": round(p.bpm), "swing": round(p.swing), "master_volume": round(p.master_volume),
        "song_bars": song_length_steps(p) / 16.0, "pattern_on_screen": p.active_pattern().name,
        "channels": channels, "patterns": patterns, "playlist": clips, "master_effects": effects(&p.master_effects),
        "tempo_changes": p.time_changes.iter().map(|c| json!({ "bar": c.bar, "bpm": c.bpm, "signature": c.signature.map(|s| format!("{}/{}", s.beats, s.unit)) })).collect::<Vec<_>>(),
        "markers": p.markers.iter().map(|m| json!({ "bar": m.bar, "name": m.name })).collect::<Vec<_>>(),
        "automation_clips": p.automation.len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &mut Project, ops: Value) -> Result<(Vec<String>, Vec<String>)> {
        apply(p, ops, Path::new("no-such-folder"))
    }

    #[test]
    fn builds_a_beat_and_describes_it() {
        let mut p = Project::blank();
        let pat = p.patterns[0].name.clone();
        run(&mut p, json!([
            { "op": "set_song", "bpm": 92 },
            { "op": "add_channel", "name": "Kick", "instrument": "kick" },
            { "op": "add_channel", "name": "Keys", "instrument": "pluck", "effects": [{ "plugin": "reverb" }] },
            { "op": "set_notes", "pattern": pat, "hits": { "Kick": "x...x...x...x..." }, "notes": [{ "channel": "keys", "pitch": ["C4", "E4"], "start": 4, "length": 2 }] },
            { "op": "place_clip", "pattern": "#1", "bar": 0, "bars": 4 },
            { "op": "place_clip", "pattern": "#1", "bar": 2 },
        ])).unwrap();
        run(&mut p, json!([{ "op": "set_markers", "markers": [{ "bar": 4, "name": "Verse" }, { "bar": 0, "name": "Intro" }] }])).unwrap();
        assert!(run(&mut p, json!([{ "op": "set_markers", "markers": [{ "bar": -1, "name": "x" }] }])).is_err());
        run(&mut p, json!([{ "op": "set_tempo_changes", "changes": [{ "bar": 4, "bpm": 70 }, { "bar": 0, "signature": "3/4" }] }])).unwrap();
        for wrong in [json!({ "bar": 2 }), json!({ "bar": 0, "bpm": 90 }), json!({ "bar": 2, "bpm": 900 }), json!({ "bar": 2, "signature": "3/5" })] {
            assert!(run(&mut p, json!([{ "op": "set_tempo_changes", "changes": [wrong] }])).is_err());
        }
        let d = describe(&p, None).unwrap();
        assert_eq!(d["markers"][0]["name"], "Intro");
        assert_eq!((&d["tempo_changes"][0]["signature"], &d["tempo_changes"][1]["bpm"]), (&json!("3/4"), &json!(70.0)));
        assert_eq!(d["bpm"], 92.0);
        assert_eq!(d["patterns"][0]["hits"]["Kick"], "x...x...x...x...");
        assert_eq!(d["patterns"][0]["notes"][1]["pitch"], "E4");
        assert_eq!(d["channels"][1]["effects"].as_array().unwrap().len(), 1);
        assert_eq!((d["playlist"][0]["track"].as_u64(), d["playlist"][1]["track"].as_u64()), (Some(0), Some(1)));
        // Writing again replaces, adding adds, and other channels stay.
        run(&mut p, json!([{ "op": "set_notes", "pattern": pat, "hits": { "Kick": [0] } }, { "op": "set_notes", "pattern": pat, "add": true, "hits": { "Kick": [8] } }])).unwrap();
        let d = describe(&p, Some(&pat)).unwrap();
        assert_eq!(d["patterns"][0]["hits"]["Kick"], "x.......x.......");
        assert_eq!(d["patterns"][0]["notes"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn one_mistake_changes_nothing() {
        let mut p = Project::starter();
        let before = p.clone();
        let e = run(&mut p, json!([{ "op": "set_song", "bpm": 90 }, { "op": "remove_channel", "channel": "Tuba" }])).unwrap_err();
        assert!(e.starts_with("operation 2: no channel named `Tuba`"), "{e}");
        assert!(run(&mut p, json!([{ "op": "set_song", "tempo": 90 }])).is_err());
        assert_eq!(serde_json::to_string(&p).unwrap(), serde_json::to_string(&before).unwrap());
    }

    #[test]
    fn a_removed_channel_leaves_nothing_behind() {
        let mut p = Project::starter();
        let (id, name) = (p.channels[0].id, p.channels[0].name.clone());
        run(&mut p, json!([{ "op": "remove_channel", "channel": name }])).unwrap();
        assert!(p.patterns.iter().all(|x| x.track(id).is_none()));
    }

    #[test]
    fn a_parameter_changes_and_the_others_stay() {
        let mut p = Project::blank();
        run(&mut p, json!([{ "op": "add_channel", "name": "K", "instrument": "kick" }])).unwrap();
        let before = p.channels[0].param_values.clone();
        let first = Headless::new(Path::new("x")).registry().list().iter().find(|d| d.metadata.id == p.channels[0].plugin_id).map(|d| d.metadata.name.clone());
        assert!(first.is_some() && before.len() > 1);
        run(&mut p, json!([{ "op": "set_channel", "channel": "K", "volume": 0.5 }])).unwrap();
        assert_eq!((p.channels[0].volume, &p.channels[0].param_values), (0.5, &before));
    }
}
