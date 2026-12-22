//! Writing music without the app: [`compose`] turns one JSON description of a song (sounds,
//! patterns of notes, how the patterns are arranged, mixer effects) into a `.gnote` project, and
//! can render it straight away. [`instruments`] lists what the description may name.
//!
//! The description is the whole song, so changing a song means sending it again with
//! `overwrite: true`; there is no edit-in-place to get out of step with.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use dspf_host::{ParamInfo, PluginInstance};
use engine::{
    ArrangementClip, AutomationClip, AutomationPoint, AutomationShape, AutomationTarget, Channel, ChannelPattern,
    EffectSlot, FX_SLOTS, PianoNote, Pattern, Project,
};
use ghostnote_project as gp;
use plugins_builtin::{SAMPLER_ID, sampler_params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ops::{self, Headless, LoadedVst, Result};

const RATE: f32 = 44_100.0;
pub(crate) const MAX_BARS_PER_PATTERN: u32 = 4;
use engine::MAX_PATTERNS;
const MAX_NOTES: usize = 40_000;
pub(crate) const PALETTE: [[u8; 3]; 8] = [
    [198, 93, 71],
    [204, 152, 68],
    [122, 162, 142],
    [112, 140, 190],
    [160, 120, 180],
    [190, 110, 140],
    [140, 170, 100],
    [100, 170, 180],
];

/* ================================================================= the description */

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Where to write the `.gnote` file. Not needed for the song open in the app.
    #[serde(default)]
    pub project: String,
    /// Replace the file if it exists.
    #[serde(default)]
    pub overwrite: bool,
    /// Also render the song to this `.wav` or `.mp3`.
    #[serde(default)]
    pub render_to: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub bpm: Option<f32>,
    #[serde(default)]
    pub swing: Option<f32>,
    #[serde(default)]
    pub master_volume: Option<f32>,
    pub channels: Vec<ChannelSpec>,
    pub patterns: Vec<PatternSpec>,
    /// Which pattern plays when. Left out, every pattern plays once, one after another.
    #[serde(default)]
    pub arrangement: Vec<ClipSpec>,
    #[serde(default)]
    pub master_effects: Vec<EffectSpec>,
    /// Mixer tracks shared by several channels, such as a whole drum kit.
    #[serde(default)]
    pub buses: Vec<BusSpec>,
    /// Volumes, pans and instrument parameters that move during the song.
    #[serde(default)]
    pub automation: Vec<AutomationSpec>,
}

/// A parameter's value: a number, or text the way the plugin writes it (`"Crunch"`, `"65 %"`).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Setting {
    Number(f32),
    Text(String),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusSpec {
    pub name: String,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub pan: Option<f32>,
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationSpec {
    /// The channel to move. Leave out `channel` and `bus` for the master volume.
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub bus: Option<String>,
    /// `volume` (the default), `pan`, or a parameter of the channel's instrument.
    #[serde(default)]
    pub param: Option<String>,
    /// Where it starts, in bars from the beginning.
    #[serde(default)]
    pub bar: f64,
    /// `[bars after the start, value]` pairs, in order.
    pub points: Vec<(f64, Setting)>,
    /// How it moves between points: `linear` (default), `smooth` or `step`.
    #[serde(default)]
    pub shape: AutomationShape,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelSpec {
    pub name: String,
    /// An instrument: its id or name (see `ghostnote_instruments`), such as `pluck` or `ext.vst3.kars`.
    #[serde(default)]
    pub instrument: Option<String>,
    /// An audio file to play as a one-shot or pitched sample: a path, or part of a name from the sample pack.
    #[serde(default)]
    pub sample: Option<String>,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub pan: Option<f32>,
    #[serde(default)]
    pub muted: bool,
    /// A preset of the plugin to start from, by name (see `ghostnote_plugin`).
    #[serde(default)]
    pub preset: Option<String>,
    /// Parameter overrides by name (or number), in the parameter's own unit. A VST's take a number
    /// from 0 to 1 or text.
    #[serde(default)]
    pub params: BTreeMap<String, Setting>,
    /// Effects on this channel's mixer track, in order.
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
    /// Plays through this bus (see [`Request::buses`]) instead of a mixer track of its own.
    #[serde(default)]
    pub bus: Option<String>,
    /// 0 (exact, the default) to 1: small differences in the timing and strength of every note.
    #[serde(default)]
    pub humanize: f32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSpec {
    pub plugin: String,
    /// How much of the effect is heard: 0 (none) to 1 (all of it, the default).
    #[serde(default)]
    pub mix: Option<f32>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub params: BTreeMap<String, Setting>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternSpec {
    pub name: String,
    /// Length in bars, 1 to 4. Default 1.
    #[serde(default)]
    pub bars: Option<u32>,
    #[serde(default)]
    pub notes: Vec<NoteSpec>,
    /// Drum-style hits per channel name: a string like `"x...x...x...x..."` (one character per 16th
    /// note; `x` hit, `X` accent, `o` ghost, `.` rest; repeats to fill the pattern) or a list of step numbers.
    #[serde(default)]
    pub hits: BTreeMap<String, Hits>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Hits {
    Text(String),
    Steps(Vec<f32>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteSpec {
    pub channel: String,
    /// A MIDI number, a name such as `E3` or `F#4` (C4 = 60), or a list of either for a chord.
    pub pitch: Pitch,
    /// Start in 16th notes from the pattern start (4 = one beat, 16 = one bar).
    pub start: f32,
    /// Length in 16th notes. Default 1.
    #[serde(default)]
    pub length: Option<f32>,
    /// 0.05 to 1. Default 0.8.
    #[serde(default)]
    pub velocity: Option<f32>,
    /// For a chord: delay between successive notes, in 16th notes (0.25 to 0.5 sounds like a strum).
    #[serde(default)]
    pub strum: Option<f32>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Pitch {
    Midi(u8),
    Name(String),
    Chord(Vec<PitchOne>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum PitchOne {
    Midi(u8),
    Name(String),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipSpec {
    /// A pattern name, or its number (1 is the first).
    #[serde(default)]
    pub pattern: Option<PatternRef>,
    /// Instead of a pattern: a `sample` channel, whose file plays here once as an audio clip.
    #[serde(default)]
    pub channel: Option<String>,
    /// For an audio clip: how many bars into the file it starts.
    #[serde(default)]
    pub offset: f64,
    /// Where it starts, in bars from the beginning (0 is the first bar).
    pub bar: f64,
    /// How many bars it plays, looping the pattern if longer. Default: the pattern's length, or
    /// the rest of the file.
    #[serde(default)]
    pub bars: Option<f64>,
    /// Playlist row, 0 is the top. Default 0.
    #[serde(default)]
    pub track: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum PatternRef {
    Name(String),
    Number(u32),
}

/* ================================================================= what came out */

#[derive(Debug, Serialize)]
pub struct Composed {
    pub project: String,
    pub bpm: f32,
    pub bars: f64,
    pub seconds: f32,
    pub channels: Vec<ChannelOut>,
    pub patterns: Vec<PatternOut>,
    pub clips: usize,
    /// Things worth knowing, such as channels this tool cannot render.
    pub warnings: Vec<String>,
    pub rendered: Option<ops::RenderSummary>,
}

#[derive(Debug, Serialize)]
pub struct ChannelOut {
    pub name: String,
    pub sound: String,
    /// False when the plugin could not be loaded here, so renders leave it out.
    pub renders_here: bool,
}

#[derive(Debug, Serialize)]
pub struct PatternOut {
    pub name: String,
    pub bars: u32,
    pub notes: usize,
}

/* ================================================================= finding sounds */

pub(crate) struct Found {
    pub id: String,
    pub name: String,
    pub path: Option<PathBuf>,
    /// `None` for VSTs, whose category is only known once loaded.
    pub effect: Option<bool>,
}

pub(crate) fn candidates(h: &Headless) -> Vec<Found> {
    let mut out: Vec<Found> = h
        .registry()
        .list()
        .iter()
        .map(|p| Found {
            id: p.metadata.id.clone(),
            name: p.metadata.name.clone(),
            path: None,
            effect: Some(p.metadata.category == dspf_api::DspfCategory::Effect),
        })
        .collect();
    let mut seen: HashSet<String> = out.iter().map(|f| f.id.clone()).collect();
    for f in h.vst_files() {
        let id = vst_host::plugin_id(f);
        if seen.insert(id.clone()) {
            out.push(Found { id, name: f.name.clone(), path: Some(f.path.clone()), effect: None });
        }
    }
    out
}

/// Finds one plugin from what the caller typed: the id, the name, the last part of the id
/// (`pluck`), or a part of the name, in that order of preference.
pub(crate) fn find_plugin(all: &[Found], query: &str, effect: bool) -> Result<Found> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Err("a sound is named by an empty string".into());
    }
    let role_ok = |f: &Found| f.effect.is_none_or(|e| e == effect);
    let dashed = q.replace(' ', "-");
    let stages: [Box<dyn Fn(&Found) -> bool>; 4] = [
        Box::new(|f| f.id.to_lowercase() == q),
        Box::new(|f| f.name.to_lowercase() == q),
        Box::new(move |f| {
            let id = f.id.to_lowercase();
            id.rsplit('.').next() == Some(dashed.as_str()) || id.ends_with(&format!(".{dashed}"))
        }),
        Box::new(|f| f.name.to_lowercase().contains(&q) || f.id.to_lowercase().contains(&q)),
    ];
    for stage in stages.iter() {
        let hits: Vec<&Found> = all.iter().filter(|f| stage(f)).collect();
        let fitting: Vec<&Found> = hits.iter().copied().filter(|f| role_ok(f)).collect();
        match (hits.len(), fitting.len()) {
            (0, _) => continue,
            (_, 1) => {
                let f = fitting[0];
                return Ok(Found { id: f.id.clone(), name: f.name.clone(), path: f.path.clone(), effect: f.effect });
            }
            (1, 0) => {
                let f = hits[0];
                let what = if f.effect == Some(true) { "an effect" } else { "an instrument" };
                let wanted = if effect { "an effect" } else { "an instrument" };
                return Err(format!("`{query}` is {what} ({}), but {wanted} is needed here", f.id));
            }
            _ => {
                let names: Vec<String> = hits.iter().take(8).map(|f| format!("{} ({})", f.name, f.id)).collect();
                return Err(format!("`{query}` matches several plugins: {}. Use the id.", names.join(", ")));
            }
        }
    }
    Err(format!("no plugin matches `{query}`. Call ghostnote_instruments to see what is installed."))
}

pub(crate) fn params_of(h: &Headless, f: &Found) -> Vec<ParamInfo> {
    if f.id == SAMPLER_ID {
        return sampler_params();
    }
    if f.path.is_some() {
        return Vec::new();
    }
    h.registry().instantiate(&f.id, RATE).map(|i: Box<dyn PluginInstance>| i.params().to_vec()).unwrap_or_default()
}

pub(crate) fn find_param<'a>(params: &'a [ParamInfo], key: &str, who: &str) -> Result<&'a ParamInfo> {
    let k = key.trim().to_lowercase();
    params.iter().find(|p| p.name.to_lowercase() == k || p.id.to_string() == k).ok_or_else(|| {
        let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
        if names.is_empty() {
            format!("{who}: this plugin's parameters cannot be set from here (`{key}`)")
        } else {
            format!("{who}: no parameter `{key}`. It has: {}", names.join(", "))
        }
    })
}

/// The number a plugin wants for what the caller wrote.
fn read_setting(p: &ParamInfo, v: &Setting, vst: Option<&LoadedVst>, who: &str) -> Result<f32> {
    if let (Setting::Text(t), None) = (v, vst) {
        let choices = p.choices();
        if let Some(i) = choices.iter().position(|c| c.eq_ignore_ascii_case(t.trim())) {
            return Ok(i as f32);
        }
        if !choices.is_empty() {
            return Err(format!("{who}: `{}` cannot be `{t}`. It is one of: {}", p.name, choices.join(", ")));
        }
    }
    match (v, vst) {
        (Setting::Number(n), None) => Ok(n.clamp(p.min, p.max)),
        // The leading number of `65 %` or `-3 dB`.
        (Setting::Text(t), None) => {
            let t = t.trim();
            let end = t.find(|c: char| !(c.is_ascii_digit() || "+-.".contains(c))).unwrap_or(t.len());
            let n: f32 = t[..end].parse().map_err(|_| format!("{who}: `{}` needs a number ({} to {} {}), not `{t}`", p.name, p.min, p.max, p.unit))?;
            Ok(n.clamp(p.min, p.max))
        }
        (Setting::Number(n), Some(_)) if (0.0..=1.0).contains(n) => Ok(*n),
        (Setting::Number(n), Some(vst)) => Err(format!(
            "{who}: a number for `{}` goes from 0 to 1. To use the plugin's own unit, write it as text: \"{n}\" ({})",
            p.name,
            describe(p, vst)
        )),
        (Setting::Text(t), Some(vst)) => {
            vst.handle.param_from_text(p.id, t).ok_or_else(|| format!("{who}: `{}` cannot be `{t}` ({})", p.name, describe(p, vst)))
        }
    }
}

/// What a VST parameter can be, in words.
fn describe(p: &ParamInfo, vst: &LoadedVst) -> String {
    let choices = vst.handle.param_choices(p.id);
    if !choices.is_empty() {
        return format!("one of: {}", choices.join(", "));
    }
    let text = |v| vst.handle.param_text(p.id, v).unwrap_or_else(|| format!("{v}"));
    format!("{} to {} {}", text(0.0), text(1.0), p.unit).trim_end().to_string()
}

/// A plugin as a song will use it.
pub(crate) struct Sound {
    pub params: Vec<ParamInfo>,
    pub values: Vec<(u32, f32)>,
    /// Kept so that automation can read values in the plugin's own words.
    pub vst: Option<LoadedVst>,
    /// Why it won't be heard in renders made here.
    pub problem: Option<String>,
}

/// Loads the plugin's parameters, then a preset, then the caller's overrides.
pub(crate) fn set_up(h: &Headless, found: &Found, preset: Option<&str>, over: &BTreeMap<String, Setting>, instrument: bool, who: &str) -> Result<Sound> {
    let mut sound = Sound { params: Vec::new(), values: Vec::new(), vst: None, problem: None };
    if found.path.is_none() {
        if preset.is_some() {
            return Err(format!("{who}: {} has no presets; set its params instead", found.name));
        }
        sound.params = params_of(h, found);
        sound.values = sound.params.iter().map(|p| (p.id, p.default_value)).collect();
    } else {
        let saved = found.path.as_ref().map(|p| p.to_string_lossy());
        match h.load_vst(&found.id, saved.as_deref(), RATE) {
            Ok(mut vst) => {
                if instrument && !vst.info.is_instrument {
                    return Err(format!("{who}: {} is an effect, but an instrument is needed here", found.name));
                }
                if let Some(name) = preset {
                    load_preset(&mut vst, name, &found.name, who)?;
                }
                sound.params = vst.plugin.params().to_vec();
                let now = |id| vst.handle.param_value(id).unwrap_or_else(|| vst.plugin.get_param(id));
                sound.values = sound.params.iter().map(|p| (p.id, now(p.id))).collect();
                sound.vst = Some(vst);
            }
            // The song can still be written: it will play where the plugin works.
            Err(e) if preset.is_none() && over.is_empty() => sound.problem = Some(e),
            Err(e) => return Err(format!("{who}: {e}")),
        }
    }
    for (key, v) in over {
        let p = find_param(&sound.params, key, who)?;
        let value = read_setting(p, v, sound.vst.as_ref(), who)?;
        if let Some(e) = sound.values.iter_mut().find(|(id, _)| *id == p.id) {
            e.1 = value;
        }
    }
    Ok(sound)
}

fn load_preset(vst: &mut LoadedVst, name: &str, plugin: &str, who: &str) -> Result<()> {
    let Some((id, names)) = vst.handle.presets() else {
        return Err(format!("{who}: {plugin} does not list its presets to other programs; set its params instead"));
    };
    let wanted = name.trim();
    let i = names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| format!("{who}: {plugin} has no preset `{name}`. It has: {}", names.join(", ")))?;
    let value = i as f32 / (names.len() - 1).max(1) as f32;
    // The half that makes sound picks it up while processing, the half with the values from the handle.
    vst.plugin.set_param(id, value);
    let host = dspf_api::DspfHostInfo { sample_rate: RATE, bpm: 120.0, is_playing: false };
    let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
    vst.plugin.process(&mut l, &mut r, &[], &host);
    vst.handle.set_param(id, value);
    vst_host::pump_messages();
    Ok(())
}

const AUDIO: [&str; 6] = ["wav", "mp3", "flac", "ogg", "aif", "aiff"];

/// The folder the sample pack lives in: `GHOSTNOTE_SAMPLES`, else `packs` next to the plugins folder.
pub fn samples_dir(plugins_dir: &Path) -> PathBuf {
    if let Some(d) = std::env::var_os("GHOSTNOTE_SAMPLES").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let base = match plugins_dir.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    base.join("packs")
}

fn list_samples(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() && depth < 5 {
                walk(&p, out, depth + 1);
            } else if p.extension().is_some_and(|x| AUDIO.contains(&x.to_string_lossy().to_lowercase().as_str())) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out, 0);
    out
}

pub(crate) fn find_sample(query: &str, root: &Path) -> Result<PathBuf> {
    let direct = PathBuf::from(query);
    if direct.is_file() {
        return Ok(fs::canonicalize(&direct).unwrap_or(direct));
    }
    let q = query.trim().to_lowercase().replace('\\', "/");
    let all = list_samples(root);
    let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_lowercase().replace('\\', "/");
    let by = |pred: &dyn Fn(&str) -> bool| -> Vec<&PathBuf> { all.iter().filter(|p| pred(&rel(p))).collect() };
    for hits in [by(&|r| r == q), by(&|r| r.ends_with(&q)), by(&|r| r.contains(&q))] {
        match hits.len() {
            0 => continue,
            1 => return Ok(fs::canonicalize(hits[0]).unwrap_or_else(|_| hits[0].clone())),
            _ => {
                let names: Vec<String> = hits.iter().take(6).map(|p| rel(p)).collect();
                return Err(format!("`{query}` matches several samples: {}", names.join(", ")));
            }
        }
    }
    Err(format!(
        "no sample `{query}` (looked in {}). Call ghostnote_instruments to list the samples, or give a full path.",
        root.display()
    ))
}

/* ================================================================= listing */

fn param_json(p: &ParamInfo) -> Value {
    let choices = p.choices();
    if !choices.is_empty() {
        let default = choices.get(p.default_value as usize);
        return json!({ "name": p.name, "choices": choices, "default": default });
    }
    json!({ "name": p.name, "unit": p.unit, "min": p.min, "max": p.max, "default": p.default_value })
}

/// Everything a song description may name: instruments, effects, VSTs on this machine, samples.
pub fn instruments(plugins_dir: &Path) -> Value {
    let h = Headless::new(plugins_dir);
    let (mut inst, mut fx) = (Vec::new(), Vec::new());
    for p in h.registry().list() {
        let params = params_of(&h, &Found { id: p.metadata.id.clone(), name: String::new(), path: None, effect: None });
        let entry = json!({
            "id": p.metadata.id,
            "name": p.metadata.name,
            "params": params.iter().map(param_json).collect::<Vec<_>>(),
        });
        if p.metadata.category == dspf_api::DspfCategory::Effect {
            fx.push(entry);
        } else {
            inst.push(entry);
        }
    }
    inst.push(json!({
        "id": SAMPLER_ID,
        "name": "Sampler",
        "note": "Used automatically by a channel's `sample`; do not name it as an instrument.",
        "params": sampler_params().iter().map(param_json).collect::<Vec<_>>(),
    }));
    let vst: Vec<Value> = h
        .vst_files()
        .iter()
        .map(|f| json!({ "id": vst_host::plugin_id(f), "name": f.name, "format": f.format.as_str() }))
        .collect();
    let root = samples_dir(plugins_dir);
    let samples: Vec<String> = list_samples(&root)
        .iter()
        .map(|p| p.strip_prefix(&root).unwrap_or(p).to_string_lossy().replace('\\', "/"))
        .collect();
    json!({
        "instruments": inst,
        "effects": fx,
        "vst_plugins": vst,
        "vst_note": "VST2/VST3 plugins (guitars, synths, amps) can be named as an instrument or effect. Call ghostnote_plugin with an id to see one's presets and parameters.",
        "sample_root": root.to_string_lossy(),
        "samples": samples,
    })
}

/// One plugin in detail: presets, and every parameter with the values it takes.
pub fn plugin(args: &Value, plugins_dir: &Path) -> Result<Value> {
    let query = args.get("plugin").and_then(Value::as_str).ok_or("`plugin` is required (an id or a name)")?;
    let h = Headless::new(plugins_dir);
    let known = candidates(&h);
    let found = find_plugin(&known, query, false).or_else(|e| find_plugin(&known, query, true).map_err(|_| e))?;
    if found.path.is_none() {
        let params: Vec<Value> = params_of(&h, &found).iter().map(param_json).collect();
        return Ok(json!({ "id": found.id, "name": found.name, "kind": if found.effect == Some(true) { "effect" } else { "instrument" }, "presets": [], "params": params }));
    }
    let vst = h.load_vst(&found.id, found.path.as_ref().map(|p| p.to_string_lossy()).as_deref(), RATE).map_err(|e| format!("{}: {e}", found.name))?;
    let text = |p: &ParamInfo, v: f32| vst.handle.param_text(p.id, v).unwrap_or_else(|| format!("{v:.3}"));
    let params: Vec<Value> = vst
        .plugin
        .params()
        .iter()
        .map(|p| {
            let choices = vst.handle.param_choices(p.id);
            let default = text(p, p.default_value);
            if choices.is_empty() {
                json!({ "name": p.name, "unit": p.unit, "from": text(p, 0.0), "to": text(p, 1.0), "default": default })
            } else {
                json!({ "name": p.name, "choices": choices, "default": default })
            }
        })
        .collect();
    Ok(json!({
        "id": found.id,
        "name": vst.info.name,
        "vendor": vst.info.vendor,
        "kind": if vst.info.is_instrument { "instrument" } else { "effect" },
        "presets": vst.handle.presets().map(|(_, names)| names).unwrap_or_default(),
        "params": params,
        "note": "Give a value as text in these units (\"Crunch\", \"65\"), or as a number from 0 to 1 across the whole range.",
    }))
}

/* ================================================================= parsing music */

/// `E3`, `F#4`, `Bb2`, `c-1`: C4 is 60.
pub fn parse_pitch(s: &str) -> Result<u8> {
    let t = s.trim();
    let mut chars = t.chars();
    let letter = chars.next().ok_or("an empty note name")?;
    let base: i32 = match letter.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return Err(format!("`{s}` is not a note name (use e.g. C4, F#3, Bb2, or a MIDI number)")),
    };
    let rest: String = chars.collect();
    let mut acc = 0;
    let mut digits = rest.as_str();
    while let Some(c) = digits.chars().next() {
        match c {
            '#' | '♯' => acc += 1,
            'b' | '♭' => acc -= 1,
            _ => break,
        }
        digits = &digits[c.len_utf8()..];
    }
    let octave: i32 = digits.parse().map_err(|_| format!("`{s}` has no octave number (use e.g. E3)"))?;
    let midi = (octave + 1) * 12 + base + acc;
    u8::try_from(midi).ok().filter(|m| *m <= 127).ok_or_else(|| format!("`{s}` is outside the MIDI range"))
}

pub(crate) fn pitches(p: &Pitch) -> Result<Vec<u8>> {
    let one = |m: &u8| if *m <= 127 { Ok(*m) } else { Err(format!("{m} is outside the MIDI range 0-127")) };
    match p {
        Pitch::Midi(m) => Ok(vec![one(m)?]),
        Pitch::Name(n) => Ok(vec![parse_pitch(n)?]),
        Pitch::Chord(list) => {
            if list.is_empty() {
                return Err("a chord has no notes".into());
            }
            list.iter()
                .map(|x| match x {
                    PitchOne::Midi(m) => one(m),
                    PitchOne::Name(n) => parse_pitch(n),
                })
                .collect()
        }
    }
}

/// Steps and velocities for a hit pattern. Text repeats to fill `total` steps.
pub(crate) fn hit_steps(h: &Hits, total: f32) -> Result<Vec<(f32, f32)>> {
    match h {
        Hits::Steps(list) => list
            .iter()
            .map(|&s| if s >= 0.0 && s < total { Ok((s, 0.85)) } else { Err(format!("hit at step {s} is outside the pattern (0 to {})", total - 1.0)) })
            .collect(),
        Hits::Text(t) => {
            let cells: Vec<Option<f32>> = t
                .chars()
                .filter(|c| !matches!(c, ' ' | '|'))
                .map(|c| match c {
                    'x' => Ok(Some(0.85)),
                    'X' => Ok(Some(1.0)),
                    'o' => Ok(Some(0.5)),
                    '.' | '-' | '_' => Ok(None),
                    other => Err(format!("`{other}` in a hit pattern (use x X o . only)")),
                })
                .collect::<Result<_>>()?;
            if cells.is_empty() {
                return Ok(Vec::new());
            }
            Ok((0..total as usize).filter_map(|i| cells[i % cells.len()].map(|v| (i as f32, v))).collect())
        }
    }
}

/* ================================================================= composing */

/// Two repeatable random numbers from -1 to 1 (0 is likeliest) for the notes a channel starts at `start`.
fn wobble(channel: u32, pattern: usize, start: f32) -> (f32, f32) {
    let mut x = (channel as u64 + 1) << 40 ^ (pattern as u64 + 1) << 32 ^ start.to_bits() as u64;
    let mut next = || {
        // SplitMix64.
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = x;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ z >> 31) as u32 as f32 / u32::MAX as f32
    };
    (next() + next() - 1.0, next() + next() - 1.0)
}

pub(crate) fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The pattern that holds a sample channel's whole file as one long note, the way the app stores
/// audio dropped on the playlist, and the file's length in bars.
pub(crate) fn audio_pattern(project: &mut Project, channel: u32) -> Result<(usize, f64)> {
    let ch = project.channels.iter().find(|c| c.id == channel).ok_or("no such channel")?;
    let name = ch.name.clone();
    let path = ch.sample_path.clone().ok_or_else(|| format!("channel `{name}` has no `sample`, so it can't be an audio clip"))?;
    let sample = plugins_builtin::decode_file(Path::new(&path))?;
    let steps = (sample.len() as f64 / sample.sample_rate.max(1.0) as f64 * project.bpm as f64 / 60.0 * 4.0).max(1.0);
    let ids: Vec<u32> = project.channels.iter().map(|c| c.id).collect();
    let mut pat = Pattern::new(name, ((steps / 16.0).ceil() as usize * 16).clamp(16, 64), &ids);
    let id = project.alloc_note_id();
    pat.ensure_track(channel).notes.push(PianoNote { id, pitch: 60, start_step: 0.0, duration_steps: steps as f32, velocity: 1.0 });
    project.patterns.push(pat);
    Ok((project.patterns.len() - 1, steps / 16.0))
}

/// What a channel plays: the plugin, the file for a sampler, and what to call it.
pub(crate) fn source(known: &[Found], samples_root: &Path, spec: &ChannelSpec, who: &str) -> Result<(Found, Option<String>, String)> {
    match (&spec.instrument, &spec.sample) {
    (Some(_), Some(_)) => Err(format!("{who}: give `instrument` or `sample`, not both")),
    (None, None) => Err(format!("{who}: needs an `instrument` or a `sample`")),
    (Some(i), None) => {
        let f = find_plugin(known, i, false).map_err(|e| format!("{who}: {e}"))?;
        let sound = f.name.clone();
        Ok((f, None, sound))
    }
    (None, Some(s)) => {
        let file = find_sample(s, samples_root).map_err(|e| format!("{who}: {e}"))?;
        let f = Found { id: SAMPLER_ID.into(), name: "Sampler".into(), path: None, effect: Some(false) };
        let sound = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok((f, Some(file.to_string_lossy().into_owned()), sound))
    }
    }
}

pub fn compose(args: &Value, plugins_dir: &Path) -> Result<Value> {
    let req: Request = serde_json::from_value(args.clone()).map_err(|e| format!("the song description is not valid: {e}"))?;
    let path = PathBuf::from(&req.project);
    if !gp::document::has_extension(&path) {
        return Err("`project` must be a .gnote file path".into());
    }
    if path.exists() && !req.overwrite {
        return Err(format!("{} already exists; pass overwrite: true to replace it", path.display()));
    }
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Song".into());
    let Built { mut project, bars: end_bar, channels: channels_out, patterns: patterns_out, mut warnings } = build(&req, &name, plugins_dir)?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let (_doc, report) = gp::Document::create(&path, &mut project, "Composed with the Ghostnote MCP server").map_err(|e| e.to_string())?;
    warnings.extend(report.warnings);

    let rendered = match &req.render_to {
        None => None,
        Some(out) => {
            let loaded = ops::load_project(&path)?;
            let out = PathBuf::from(out);
            let opts = ops::RenderOptions::for_file(&out, None, None, None)?;
            let mut hh = Headless::new(plugins_dir);
            Some(ops::render(&loaded, &mut hh, &out, opts, req.overwrite, &mut |_| {})?)
        }
    };
    if let Some(r) = &rendered {
        warnings.extend(r.warnings.iter().cloned());
    }

    let seconds = (end_bar * 4.0 * 60.0 / project.bpm as f64) as f32;
    serde_json::to_value(Composed {
        project: path.to_string_lossy().into_owned(),
        bpm: project.bpm,
        bars: end_bar,
        seconds,
        channels: channels_out,
        patterns: patterns_out,
        clips: project.arrangement.len(),
        warnings,
        rendered,
    })
    .map_err(|e| e.to_string())
}

/// A described song as a project, not written anywhere yet.
pub(crate) struct Built {
    pub project: Project,
    pub bars: f64,
    pub channels: Vec<ChannelOut>,
    pub patterns: Vec<PatternOut>,
    pub warnings: Vec<String>,
}

/// Makes the song. `name` is used when the description doesn't give one.
pub(crate) fn build(req: &Request, name: &str, plugins_dir: &Path) -> Result<Built> {
    if req.channels.is_empty() {
        return Err("`channels` needs at least one sound".into());
    }
    if req.patterns.is_empty() && !req.arrangement.iter().any(|c| c.channel.is_some()) {
        return Err("`patterns` needs at least one pattern".into());
    }
    if req.patterns.len() > MAX_PATTERNS {
        return Err(format!("at most {MAX_PATTERNS} patterns"));
    }

    let h = Headless::new(plugins_dir);
    // Scanning for VSTs is slow, so look once and search the result for every sound.
    let known = candidates(&h);
    let samples_root = samples_dir(plugins_dir);
    let mut project = Project::blank();
    project.name = req.name.clone().unwrap_or_else(|| name.to_string());
    if let Some(bpm) = req.bpm {
        if !(20.0..=300.0).contains(&bpm) {
            return Err("`bpm` must be between 20 and 300".into());
        }
        project.bpm = bpm;
    }
    if let Some(s) = req.swing {
        project.swing = s.clamp(0.0, 1.0);
    }
    if let Some(v) = req.master_volume {
        project.master_volume = v.clamp(0.0, 1.5);
    }
    let mut warnings = Vec::new();

    let mut buses: BTreeMap<String, Option<u32>> = BTreeMap::new();
    for b in &req.buses {
        if buses.insert(key(&b.name), None).is_some() {
            return Err(format!("bus `{}`: two buses share this name", b.name));
        }
    }

    // Channels, each on its own mixer track (or its bus's) while there are tracks to give.
    let mut sounds: Vec<Sound> = Vec::new();
    let mut by_name: BTreeMap<String, u32> = BTreeMap::new();
    let mut channels_out = Vec::new();
    for spec in &req.channels {
        let who = format!("channel `{}`", spec.name);
        if by_name.contains_key(&key(&spec.name)) {
            return Err(format!("{who}: two channels share this name"));
        }
        let (found, sample_path, sound) = source(&known, &samples_root, spec, &who)?;
        let instrument = set_up(&h, &found, spec.preset.as_deref(), &spec.params, true, &who)?;
        let id = project.alloc_channel_id();
        let renders_here = instrument.problem.is_none();
        if let Some(e) = &instrument.problem {
            warnings.push(format!("{who} uses the VST plugin {}, which is silent in renders made here: {e}", found.name));
        }
        let mixer_track = match &spec.bus {
            None => project.free_mixer_track(),
            Some(_) if !spec.effects.is_empty() => {
                return Err(format!("{who}: it plays through a bus, so put its effects on the bus"));
            }
            Some(name) => {
                let track = buses.get_mut(&key(name)).ok_or_else(|| format!("{who}: no bus named `{name}`"))?;
                if track.is_none() {
                    *track = Some(project.free_mixer_track().ok_or_else(|| format!("{who}: no free mixer track for bus `{name}` (16 tracks)"))?);
                }
                *track
            }
        };
        project.channels.push(Channel {
            id,
            name: spec.name.clone(),
            plugin_id: found.id.clone(),
            color: PALETTE[id as usize % PALETTE.len()],
            volume: spec.volume.unwrap_or(0.82).clamp(0.0, 1.5),
            pan: spec.pan.unwrap_or(0.0).clamp(-1.0, 1.0),
            muted: spec.muted,
            solo: false,
            param_values: instrument.values.clone(),
            mixer_track,
            sample_path,
            stretch: None,
            slices: Vec::new(),
            frozen: None,
            plugin_path: found.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
        });
        by_name.insert(key(&spec.name), id);
        channels_out.push(ChannelOut { name: spec.name.clone(), sound, renders_here });
        sounds.push(instrument);
    }

    // Effects: on the channel's mixer track, then on master.
    for (spec, ch) in req.channels.iter().zip(project.channels.clone()) {
        if spec.effects.is_empty() {
            continue;
        }
        let track = ch.mixer_track.ok_or_else(|| format!("channel `{}`: no free mixer track for its effects (16 tracks)", spec.name))?;
        for (slot, fx) in spec.effects.iter().enumerate() {
            let slots = &mut project.mixer[track as usize - 1].effects;
            if slot >= FX_SLOTS {
                return Err(format!("channel `{}`: at most {FX_SLOTS} effects", spec.name));
            }
            slots[slot] = Some(effect_slot(&h, &known, fx, &format!("channel `{}` effect", spec.name), &mut warnings)?);
        }
    }
    for b in &req.buses {
        let who = format!("bus `{}`", b.name);
        let Some(track) = buses[&key(&b.name)] else {
            return Err(format!("{who}: no channel plays through it (set `bus` on a channel)"));
        };
        if b.effects.len() > FX_SLOTS {
            return Err(format!("{who}: at most {FX_SLOTS} effects"));
        }
        let insert = track as usize - 1;
        project.mixer[insert].volume = b.volume.unwrap_or(1.0).clamp(0.0, 1.5);
        project.mixer[insert].pan = b.pan.unwrap_or(0.0).clamp(-1.0, 1.0);
        for (slot, fx) in b.effects.iter().enumerate() {
            project.mixer[insert].effects[slot] = Some(effect_slot(&h, &known, fx, &format!("{who} effect"), &mut warnings)?);
        }
    }
    if req.master_effects.len() > FX_SLOTS {
        return Err(format!("at most {FX_SLOTS} master effects"));
    }
    for (slot, fx) in req.master_effects.iter().enumerate() {
        project.master_effects[slot] = Some(effect_slot(&h, &known, fx, "master effect", &mut warnings)?);
    }

    // Patterns.
    let ids: Vec<u32> = project.channels.iter().map(|c| c.id).collect();
    let mut patterns_out = Vec::new();
    let mut bars_of = Vec::new();
    let mut pattern_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_notes = 0usize;
    let human: BTreeMap<u32, f32> = req.channels.iter().zip(&ids).map(|(c, id)| (*id, c.humanize.clamp(0.0, 1.0))).collect();
    project.patterns.clear();
    for spec in &req.patterns {
        let who = format!("pattern `{}`", spec.name);
        if pattern_index.contains_key(&key(&spec.name)) {
            return Err(format!("{who}: two patterns share this name"));
        }
        let bars = spec.bars.unwrap_or(1);
        if !(1..=MAX_BARS_PER_PATTERN).contains(&bars) {
            return Err(format!("{who}: `bars` must be 1 to {MAX_BARS_PER_PATTERN}; put longer parts on the arrangement instead"));
        }
        let total = bars as f32 * 16.0;
        let mut pat = Pattern::new(spec.name.clone(), (bars as usize * 16).min(64), &ids);
        let mut count = 0usize;
        let index = project.patterns.len();
        let add = |pat: &mut Pattern, project: &mut Project, ch: u32, pitch: u8, at: f32, start: f32, len: f32, vel: f32| {
            let id = project.alloc_note_id();
            // `at` is where the whole chord starts, so its notes move together.
            let amount = human.get(&ch).copied().unwrap_or(0.0);
            let (time, force) = if amount > 0.0 { wobble(ch, index, at) } else { (0.0, 0.0) };
            let start = (start + 0.15 * amount * time).clamp(0.0, total - 0.01);
            let vel = (vel * (1.0 + 0.15 * amount * force)).clamp(0.05, 1.0);
            pat.tracks
                .iter_mut()
                .find(|t: &&mut ChannelPattern| t.channel_id == ch)
                .expect("every channel has a track")
                .notes
                .push(PianoNote { id, pitch, start_step: start, duration_steps: len, velocity: vel });
        };
        for (i, n) in spec.notes.iter().enumerate() {
            let at = format!("{who}, note {}", i + 1);
            let ch = *by_name.get(&key(&n.channel)).ok_or_else(|| format!("{at}: no channel named `{}`", n.channel))?;
            let list = pitches(&n.pitch).map_err(|e| format!("{at}: {e}"))?;
            let len = n.length.unwrap_or(1.0);
            let vel = n.velocity.unwrap_or(0.8).clamp(0.05, 1.0);
            let strum = n.strum.unwrap_or(0.0).max(0.0);
            if !(len > 0.0) || !n.start.is_finite() || n.start < 0.0 {
                return Err(format!("{at}: `start` must be 0 or more and `length` above 0"));
            }
            for (k, p) in list.iter().enumerate() {
                let start = n.start + k as f32 * strum;
                if start >= total {
                    return Err(format!("{at}: starts at step {start}, after the pattern ends at {total}"));
                }
                add(&mut pat, &mut project, ch, *p, n.start, start, len.min(total - start).max(0.25), vel);
                count += 1;
            }
        }
        for (name, hits) in &spec.hits {
            let at = format!("{who}, hits of `{name}`");
            let ch = *by_name.get(&key(name)).ok_or_else(|| format!("{at}: no channel with that name"))?;
            for (start, vel) in hit_steps(hits, total).map_err(|e| format!("{at}: {e}"))? {
                add(&mut pat, &mut project, ch, 60, start, start, 0.5, vel);
                count += 1;
            }
        }
        total_notes += count;
        if total_notes > MAX_NOTES {
            return Err(format!("more than {MAX_NOTES} notes; shorten the song or reuse patterns on the arrangement"));
        }
        for t in &mut pat.tracks {
            t.notes.sort_by(|a, b| a.start_step.total_cmp(&b.start_step).then(a.pitch.cmp(&b.pitch)));
        }
        pattern_index.insert(key(&spec.name), project.patterns.len());
        project.patterns.push(pat);
        bars_of.push(bars);
        patterns_out.push(PatternOut { name: spec.name.clone(), bars, notes: count });
    }
    project.active_pattern = 0;

    // Arrangement.
    project.arrangement.clear();
    let mut next_id = 1u32;
    let mut end_bar = 0.0f64;
    // The pattern and length in bars of each file already used as an audio clip.
    let mut audio: BTreeMap<u32, (usize, f64)> = BTreeMap::new();
    let mut push_clip = |project: &mut Project, track: u32, bar: f64, pattern: usize, len: f64, offset_bars: f64| {
        project.arrangement.push(ArrangementClip { id: next_id, track, bar, pattern, length_bars: len, muted: false, offset_bars, fade_in_bars: 0.0, fade_out_bars: 0.0 });
        next_id += 1;
        end_bar = end_bar.max(bar + len);
    };
    if req.arrangement.is_empty() {
        let mut bar = 0.0;
        for (i, b) in bars_of.iter().enumerate() {
            push_clip(&mut project, 0, bar, i, *b as f64, 0.0);
            bar += *b as f64;
        }
    } else {
        for (i, c) in req.arrangement.iter().enumerate() {
            let at = format!("arrangement clip {}", i + 1);
            if !(c.bar >= 0.0) || c.bars.is_some_and(|b| !(b > 0.0)) {
                return Err(format!("{at}: `bar` must be 0 or more and `bars` above 0"));
            }
            let pattern = match (&c.pattern, &c.channel) {
                (Some(p), None) if c.offset == 0.0 => p,
                (Some(_), None) => return Err(format!("{at}: `offset` is for audio clips, which name a `channel`")),
                (None, Some(name)) => {
                    let ch = *by_name.get(&key(name)).ok_or_else(|| format!("{at}: no channel named `{name}`"))?;
                    let (pat, whole) = match audio.get(&ch) {
                        Some(known) => *known,
                        None => {
                            let made = audio_pattern(&mut project, ch).map_err(|e| format!("{at}: {e}"))?;
                            patterns_out.push(PatternOut { name: name.clone(), bars: made.1.ceil() as u32, notes: 1 });
                            audio.insert(ch, made);
                            made
                        }
                    };
                    if !(0.0..whole).contains(&c.offset) {
                        return Err(format!("{at}: `offset` must be inside the file, which is {whole:.2} bars long"));
                    }
                    let len = c.bars.unwrap_or(f64::MAX).min(whole - c.offset);
                    push_clip(&mut project, c.track.unwrap_or(0), c.bar, pat, len, c.offset);
                    continue;
                }
                _ => return Err(format!("{at}: give a `pattern`, or a `channel` that plays a sample")),
            };
            let pat = match pattern {
                PatternRef::Name(n) => *pattern_index.get(&key(n)).ok_or_else(|| format!("{at}: no pattern named `{n}`"))?,
                PatternRef::Number(n) if (1..=bars_of.len() as u32).contains(n) => *n as usize - 1,
                PatternRef::Number(n) => return Err(format!("{at}: there is no pattern number {n}")),
            };
            push_clip(&mut project, c.track.unwrap_or(0), c.bar, pat, c.bars.unwrap_or(bars_of[pat] as f64), 0.0);
        }
    }
    let row = project.arrangement.iter().map(|c| c.track + 1).max().unwrap_or(0);
    for (i, a) in req.automation.iter().enumerate() {
        let who = format!("automation {}", i + 1);
        let track = |b: &str| buses.get(&key(b)).copied().flatten().ok_or_else(|| format!("{who}: no bus named `{b}`"));
        let param = a.param.as_deref().unwrap_or("volume").trim();
        let (volume, pan) = (param.eq_ignore_ascii_case("volume"), param.eq_ignore_ascii_case("pan"));
        // What it moves; a parameter also brings the instrument that explains its values.
        let mut of_sound: Option<(&Sound, &ParamInfo)> = None;
        let target = match (&a.channel, &a.bus) {
            (Some(_), Some(_)) => return Err(format!("{who}: give `channel` or `bus`, not both")),
            (None, None) if volume => AutomationTarget::MasterVolume,
            (None, None) => return Err(format!("{who}: `{param}` needs a `channel`; only the volume can be moved on the master")),
            (None, Some(b)) if volume => AutomationTarget::InsertVolume { insert: track(b)? },
            (None, Some(b)) if pan => AutomationTarget::InsertPan { insert: track(b)? },
            (None, Some(_)) => return Err(format!("{who}: on a bus only `volume` and `pan` can move")),
            (Some(c), None) => {
                let channel = *by_name.get(&key(c)).ok_or_else(|| format!("{who}: no channel named `{c}`"))?;
                if volume {
                    AutomationTarget::ChannelVolume { channel }
                } else if pan {
                    AutomationTarget::ChannelPan { channel }
                } else {
                    let at = ids.iter().position(|id| *id == channel).unwrap_or(0);
                    let p = find_param(&sounds[at].params, param, &who)?;
                    of_sound = Some((&sounds[at], p));
                    AutomationTarget::ChannelParam { channel, param: p.id }
                }
            }
        };
        let (min, max) = target.fixed_range().or(of_sound.map(|(_, p)| (p.min, p.max))).unwrap_or((0.0, 1.0));
        let length = a.points.last().map_or(0.0, |p| p.0);
        let in_order = a.points.windows(2).all(|w| w[0].0 <= w[1].0) && a.points.first().is_some_and(|p| p.0 >= 0.0);
        if !(a.bar >= 0.0) || !(length > 0.0) || !in_order {
            return Err(format!("{who}: `points` are [bars after `bar`, value] pairs in order of time, the last one after 0"));
        }
        let mut points = Vec::new();
        for (t, v) in &a.points {
            let value = match (of_sound, v) {
                (Some((s, p)), v) => read_setting(p, v, s.vst.as_ref(), &who)?,
                (None, Setting::Number(n)) => n.clamp(min, max),
                (None, Setting::Text(t)) => return Err(format!("{who}: `{param}` needs numbers from {min} to {max}, not `{t}`")),
            };
            points.push(AutomationPoint { t: t / length, v: (value - min) / (max - min).max(1e-9), shape: a.shape });
        }
        project.automation.push(AutomationClip { id: i as u32 + 1, track: row + i as u32, bar: a.bar, length_bars: length, target, min, max, points, muted: false });
    }
    // The plugins were only needed for their values; a render loads its own.
    drop(sounds);
    project.normalize();
    Ok(Built { project, bars: end_bar, channels: channels_out, patterns: patterns_out, warnings })
}

pub(crate) fn effect_slot(h: &Headless, known: &[Found], fx: &EffectSpec, who: &str, warnings: &mut Vec<String>) -> Result<EffectSlot> {
    let found = find_plugin(known, &fx.plugin, true).map_err(|e| format!("{who}: {e}"))?;
    let effect = set_up(h, &found, fx.preset.as_deref(), &fx.params, false, &format!("{who} {}", found.name))?;
    if let Some(e) = &effect.problem {
        warnings.push(format!("{who} uses the VST plugin {}, which is skipped in renders made here: {e}", found.name));
    }
    Ok(EffectSlot {
        plugin_id: found.id.clone(),
        name: found.name.clone(),
        enabled: true,
        param_values: effect.values,
        plugin_path: found.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
        mix: fx.mix.unwrap_or(1.0).clamp(0.0, 1.0),
        sidechain: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names_follow_c4_is_60() {
        assert_eq!(parse_pitch("C4").unwrap(), 60);
        assert_eq!(parse_pitch("a4").unwrap(), 69);
        assert_eq!(parse_pitch("F#3").unwrap(), 54);
        assert_eq!(parse_pitch("Bb2").unwrap(), 46);
        assert_eq!(parse_pitch("E2").unwrap(), 40);
        assert_eq!(parse_pitch("C-1").unwrap(), 0);
        assert!(parse_pitch("H4").is_err());
        assert!(parse_pitch("C").is_err());
        assert!(parse_pitch("G10").is_err());
    }

    #[test]
    fn choices_are_set_by_name() {
        let h = Headless::new(Path::new("no-plugins"));
        let tune = Found { id: "org.depeche.fx.tune".into(), name: String::new(), path: None, effect: Some(true) };
        let params = params_of(&h, &tune);
        let key = find_param(&params, "key", "Tune").unwrap();
        let set = |v: &str| read_setting(key, &Setting::Text(v.into()), None, "Tune");
        assert_eq!(set("A").unwrap(), 9.0);
        assert_eq!(set(" f# ").unwrap(), 6.0);
        assert!(set("H").unwrap_err().contains("one of: C, C#"));
        assert_eq!(param_json(key)["choices"][9], "A");
        // Numbers keep working, as parameters and automation curves use them.
        assert_eq!(read_setting(key, &Setting::Number(9.0), None, "Tune").unwrap(), 9.0);
    }

    #[test]
    fn hit_text_repeats_and_reads_accents() {
        let h = Hits::Text("X.o.".into());
        let steps = hit_steps(&h, 8.0).unwrap();
        assert_eq!(steps, vec![(0.0, 1.0), (2.0, 0.5), (4.0, 1.0), (6.0, 0.5)]);
        assert!(hit_steps(&Hits::Text("x?".into()), 4.0).is_err());
        assert!(hit_steps(&Hits::Steps(vec![16.0]), 16.0).is_err());
    }
}
