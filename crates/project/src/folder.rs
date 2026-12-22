//! Saving and loading a project as a folder of small, diffable files.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use engine::{
    ArrangementClip, Channel, ChannelPattern, EffectSlot, FX_SLOTS, InsertSend, MIXER_INSERTS, MixerInsert,
    PianoNote, Pattern, Project, StepCell,
};
use sha2::{Digest, Sha256};

use crate::error::{ProjectError, Result, io_at};
use crate::files::*;
use crate::registry;

/// What a save did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SaveReport {
    /// Files whose content changed (relative paths, forward slashes).
    pub written: Vec<String>,
    /// Stale files that were deleted.
    pub removed: Vec<String>,
    /// Samples copied into `samples/`.
    pub copied_samples: Vec<String>,
    pub warnings: Vec<String>,
}

/// What a load noticed.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LoadReport {
    pub warnings: Vec<String>,
}

/// True when `dir` contains a `ghostnote.toml`.
pub fn is_project_dir(dir: &Path) -> bool {
    dir.join(MANIFEST).is_file()
}

/* ================================================================== save */

/// Writes `project` into `dir`, creating it if needed.
///
/// Only files whose content changed are touched, and files for channels and patterns that no longer
/// exist are removed, so version control sees exactly what changed. Samples outside the folder are copied into
/// `samples/`, and `project`'s sample paths are updated to point at the copies.
pub fn save(project: &mut Project, dir: &Path) -> Result<SaveReport> {
    let mut report = SaveReport::default();
    fs::create_dir_all(dir).map_err(io_at(dir))?;
    project.normalize();

    let samples = collect_samples(project, dir, &mut report)?;
    let mut out: BTreeMap<String, String> = BTreeMap::new();

    // Channels.
    for ch in &project.channels {
        let file = ChannelFile {
            id: ch.id,
            name: ch.name.clone(),
            plugin: ch.plugin_id.clone(),
            color: ch.color,
            volume: ch.volume,
            pan: ch.pan,
            muted: ch.muted,
            solo: ch.solo,
            mixer_track: ch.mixer_track,
            sample: samples.get(&ch.id).cloned(),
            stretch: ch.stretch,
            slices: ch.slices.clone(),
            frozen: ch.frozen,
            params: params_of(&ch.param_values),
        };
        out.insert(channel_file_name(ch.id, &ch.name), to_json(&file));
    }

    // Patterns.
    for (i, pat) in project.patterns.iter().enumerate() {
        out.insert(pattern_file_name(i, &pat.name), to_json(&pattern_to_file(pat)));
    }

    // Arrangement.
    let mut clips: Vec<ClipFile> = project
        .arrangement
        .iter()
        .map(|c| ClipFile {
            id: c.id,
            track: c.track,
            bar: c.bar,
            pattern: c.pattern,
            length_bars: c.length_bars,
            muted: c.muted,
            offset_bars: c.offset_bars,
            fade_in_bars: c.fade_in_bars,
            fade_out_bars: c.fade_out_bars,
        })
        .collect();
    clips.sort_by(|a, b| a.track.cmp(&b.track).then(a.bar.total_cmp(&b.bar)).then(a.id.cmp(&b.id)));
    let mut muted_tracks = project.muted_tracks.clone();
    muted_tracks.sort_unstable();
    muted_tracks.dedup();
    let mut automation = project.automation.clone();
    for a in &mut automation {
        a.points.sort_by(|p, q| p.t.total_cmp(&q.t));
    }
    automation.sort_by(|a, b| a.track.cmp(&b.track).then(a.bar.total_cmp(&b.bar)).then(a.id.cmp(&b.id)));
    let mut markers = project.markers.clone();
    markers.sort_by(|a, b| a.bar.total_cmp(&b.bar).then(a.id.cmp(&b.id)));
    let mut time_changes = project.time_changes.clone();
    engine::tempo::clean_changes(&mut time_changes);
    out.insert(ARRANGEMENT.into(), to_json(&ArrangementFile { clips, muted_tracks, automation, markers, time_changes, midi_controls: project.midi_controls.clone() }));

    // Mixer.
    let mixer = MixerFile {
        inserts: project
            .mixer
            .iter()
            .map(|ins| InsertFile {
                volume: ins.volume,
                pan: ins.pan,
                muted: ins.muted,
                solo: ins.solo,
                effects: effects_to_files(&ins.effects),
                name: ins.name.clone(),
                output: ins.output,
                sends: ins.sends.iter().map(|s| SendFile { target: s.target, level: s.level }).collect(),
            })
            .collect(),
        master_effects: effects_to_files(&project.master_effects),
    };
    out.insert(MIXER.into(), to_json(&mixer));

    // Manifest and lock file.
    let existing_manifest = read_manifest(dir).ok();
    let (manifest_plugins, locked_ids) = plugin_requirements(project, existing_manifest.as_ref());
    let manifest = Manifest {
        project: ProjectSection {
            name: project.name.clone(),
            format: FORMAT_VERSION,
            tempo: clean_f64(project.bpm),
            swing: clean_f64(project.swing),
            master_volume: clean_f64(project.master_volume),
            channels: project.channels.iter().map(|c| c.id).collect(),
        },
        plugins: manifest_plugins,
    };
    out.insert(MANIFEST.into(), toml_text(&manifest, MANIFEST_HEADER)?);
    let lock = build_lockfile(dir, &locked_ids);
    out.insert(LOCKFILE.into(), toml_text(&lock, LOCK_HEADER)?);

    // Write what changed.
    for (rel, text) in &out {
        let path = dir.join(rel);
        if fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_at(parent))?;
        }
        write_atomic(&path, text)?;
        report.written.push(rel.clone());
    }

    // Remove files for channels and patterns that are gone.
    for sub in [CHANNELS_DIR, PATTERNS_DIR] {
        let folder = dir.join(sub);
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = format!("{sub}/{name}");
            if name.ends_with(".json") && !out.contains_key(&rel) {
                fs::remove_file(entry.path()).map_err(io_at(entry.path()))?;
                report.removed.push(rel);
            }
        }
    }

    report.written.sort();
    report.removed.sort();
    Ok(report)
}

const MANIFEST_HEADER: &str = "# Ghostnote project. Written by Ghostnote; safe to edit by hand.\n\n";
const LOCK_HEADER: &str = "# Plugins this project was made with. Written by Ghostnote.\n\n";

fn toml_text<T: serde::Serialize>(value: &T, header: &str) -> Result<String> {
    let body = toml::to_string(value).map_err(|e| ProjectError::Invalid(format!("cannot write TOML: {e}")))?;
    Ok(format!("{header}{body}"))
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension(match path.extension() {
        Some(ext) => format!("{}.tmp", ext.to_string_lossy()),
        None => "tmp".into(),
    });
    fs::write(&tmp, text).map_err(io_at(&tmp))?;
    fs::rename(&tmp, path).map_err(io_at(path))
}

fn params_of(values: &[(u32, f32)]) -> Vec<Param> {
    let mut v: Vec<Param> = values.iter().map(|&(id, value)| Param { id, value }).collect();
    v.sort_by_key(|p| p.id);
    v
}

fn effects_to_files(slots: &[Option<EffectSlot>]) -> Vec<EffectFile> {
    slots
        .iter()
        .enumerate()
        .filter_map(|(slot, fx)| {
            fx.as_ref().map(|fx| EffectFile {
                slot,
                plugin: fx.plugin_id.clone(),
                name: fx.name.clone(),
                enabled: fx.enabled,
                mix: fx.mix,
                sidechain: fx.sidechain,
                params: params_of(&fx.param_values),
            })
        })
        .collect()
}

fn pattern_to_file(pat: &Pattern) -> PatternFile {
    let mut tracks: Vec<TrackFile> = pat
        .tracks
        .iter()
        .filter_map(|t| {
            let hits: Vec<Hit> = t
                .steps
                .iter()
                .enumerate()
                .filter(|(_, s)| s.active)
                .map(|(step, s)| Hit { step, velocity: s.velocity, note: s.note })
                .collect();
            let mut notes: Vec<NoteFile> = t
                .notes
                .iter()
                .map(|n| NoteFile {
                    id: n.id,
                    pitch: n.pitch,
                    start: n.start_step,
                    length: n.duration_steps,
                    velocity: n.velocity,
                })
                .collect();
            notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)).then(a.id.cmp(&b.id)));
            (!hits.is_empty() || !notes.is_empty()).then_some(TrackFile { channel: t.channel_id, hits, notes })
        })
        .collect();
    tracks.sort_by_key(|t| t.channel);
    PatternFile { name: pat.name.clone(), steps: pat.num_steps, tracks }
}

/// Which plugin ids the project uses, for the manifest, and which of them are third-party.
fn plugin_requirements(
    project: &Project,
    previous: Option<&Manifest>,
) -> (BTreeMap<String, PluginRequirement>, BTreeSet<String>) {
    let mut ids: BTreeMap<String, Option<String>> = BTreeMap::new();
    for ch in &project.channels {
        ids.entry(ch.plugin_id.clone()).or_default();
    }
    let slots = project.mixer.iter().flat_map(|m| m.effects.iter()).chain(project.master_effects.iter());
    for fx in slots.flatten() {
        let name = ids.entry(fx.plugin_id.clone()).or_default();
        if name.is_none() {
            *name = Some(fx.name.clone());
        }
    }
    let mut out = BTreeMap::new();
    let mut external = BTreeSet::new();
    for (id, name) in ids {
        // Keep what a person wrote by hand (version, source), refresh what Ghostnote knows.
        let mut req = previous.and_then(|m| m.plugins.get(&id)).cloned().unwrap_or_default();
        req.kind = if id.starts_with("ext.vst3.") {
            Some("vst3".into())
        } else if id.starts_with("ext.vst2.") {
            Some("vst2".into())
        } else {
            None
        };
        if req.name.is_none() {
            req.name = name;
        }
        if id.starts_with(EXTERNAL_PLUGIN_PREFIX) {
            external.insert(id.clone());
        }
        out.insert(id, req);
    }
    (out, external)
}

/// Keeps resolved entries that are still in use. A new third-party plugin gets a `registry` entry
/// when the bundled registry knows it (the registry pins the download and its hash), and a
/// `manual` entry otherwise.
fn build_lockfile(dir: &Path, used: &BTreeSet<String>) -> Lockfile {
    let known = registry::bundled();
    let platform = registry::current_platform();
    let previous = read_lockfile(dir).unwrap_or_default();
    let mut by_id: BTreeMap<String, LockedPlugin> = previous
        .plugins
        .into_iter()
        .filter(|p| used.contains(&p.id))
        .map(|p| (p.id.clone(), p))
        .collect();
    for id in used {
        let platforms = registry::platforms_of(&known, id);
        let build = registry::find(&known, id, &platform).or_else(|| known.iter().find(|p| &p.id() == id));
        let fresh = || match build {
            Some(b) => LockedPlugin {
                id: id.clone(),
                name: Some(b.name.clone()),
                version: Some(b.version.clone()),
                source: "registry".into(),
                url: None,
                sha256: None,
                platforms: platforms.clone(),
                extract: None,
            },
            None => LockedPlugin {
                id: id.clone(),
                name: None,
                version: None,
                source: "manual".into(),
                url: None,
                sha256: None,
                platforms: Vec::new(),
                extract: None,
            },
        };
        match by_id.get_mut(id) {
            // The automatic "manual" entry becomes a registry one once the registry learns the plugin.
            Some(entry) if entry.source == "manual" && entry.url.is_none() && build.is_some() => *entry = fresh(),
            Some(_) => {}
            None => {
                by_id.insert(id.clone(), fresh());
            }
        }
    }
    Lockfile { plugins: by_id.into_values().collect() }
}

/* ---- samples ---- */

/// Resolves every sampler channel's file, copies it into `samples/` when it lives elsewhere,
/// hashes it, and rewrites `channel.sample_path` to the file inside the project.
fn collect_samples(project: &mut Project, dir: &Path, report: &mut SaveReport) -> Result<BTreeMap<u32, SampleRef>> {
    let mut refs = BTreeMap::new();
    let samples_dir = dir.join(SAMPLES_DIR);
    for ch in &mut project.channels {
        let Some(raw) = ch.sample_path.clone().filter(|p| !p.is_empty()) else { continue };
        let Some(source) = resolve_existing(&raw, dir) else {
            report.warnings.push(format!("{}: sample file not found: {raw}", ch.name));
            refs.insert(ch.id, SampleRef { path: to_rel_string(&raw), sha256: None });
            continue;
        };
        let hash = sha256_file(&source)?;
        let inside = source.canonicalize().ok().zip(samples_dir.canonicalize().ok()).is_some_and(|(s, d)| s.starts_with(d));
        let target = if inside {
            source.clone()
        } else {
            fs::create_dir_all(&samples_dir).map_err(io_at(&samples_dir))?;
            let target = unique_sample_target(&samples_dir, &source, &hash)?;
            if !target.exists() {
                fs::copy(&source, &target).map_err(io_at(&target))?;
                report.copied_samples.push(rel_to(dir, &target));
            }
            target
        };
        let rel = rel_to(dir, &target);
        ch.sample_path = Some(target.to_string_lossy().into_owned());
        refs.insert(ch.id, SampleRef { path: rel, sha256: Some(hash) });
    }
    Ok(refs)
}

fn resolve_existing(raw: &str, dir: &Path) -> Option<PathBuf> {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        return p.is_file().then_some(p);
    }
    let in_project = dir.join(&p);
    if in_project.is_file() {
        return Some(in_project);
    }
    p.is_file().then_some(p)
}

fn to_rel_string(raw: &str) -> String {
    raw.replace('\\', "/")
}

fn rel_to(dir: &Path, path: &Path) -> String {
    let base = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let full = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    full.strip_prefix(&base)
        .unwrap_or(&full)
        .to_string_lossy()
        .replace('\\', "/")
}

/// `samples/<name>`, or `samples/<name>-<hash8>.<ext>` when another file already has that name.
fn unique_sample_target(samples_dir: &Path, source: &Path, hash: &str) -> Result<PathBuf> {
    let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "sample".into());
    let plain = samples_dir.join(&name);
    if !plain.exists() || sha256_file(&plain)? == hash {
        return Ok(plain);
    }
    let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    Ok(samples_dir.join(format!("{stem}-{}{ext}", &hash[..8])))
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).map_err(io_at(path))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(io_at(path))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/* ================================================================== load */

/// Reads a project folder.
pub fn load(dir: &Path) -> Result<(Project, LoadReport)> {
    let mut report = LoadReport::default();
    if !is_project_dir(dir) {
        return Err(ProjectError::NotAProject(dir.to_path_buf()));
    }
    let manifest = read_manifest(dir)?;
    if manifest.project.format > FORMAT_VERSION {
        return Err(ProjectError::UnsupportedFormat { found: manifest.project.format, supported: FORMAT_VERSION });
    }

    // Channels, in rack order.
    let mut files: BTreeMap<u32, ChannelFile> = BTreeMap::new();
    for path in json_files(&dir.join(CHANNELS_DIR))? {
        let file: ChannelFile = read_json(&path)?;
        if files.insert(file.id, file).is_some() {
            report.warnings.push(format!("{}: duplicate channel id", path.display()));
        }
    }
    let mut ordered: Vec<ChannelFile> = Vec::new();
    for id in &manifest.project.channels {
        if let Some(f) = files.remove(id) {
            ordered.push(f);
        } else {
            report.warnings.push(format!("channel {id} is listed in {MANIFEST} but has no file"));
        }
    }
    ordered.extend(files.into_values()); // channels missing from the list go last, by id

    let channels: Vec<Channel> = ordered
        .into_iter()
        .map(|f| {
            let sample_path = f.sample.as_ref().map(|s| {
                let abs = dir.join(&s.path);
                if !abs.is_file() {
                    report.warnings.push(format!("{}: sample file is missing: {}", f.name, s.path));
                } else if let Some(want) = &s.sha256 {
                    if sha256_file(&abs).map(|got| &got != want).unwrap_or(false) {
                        report.warnings.push(format!("{}: sample {} changed since it was saved", f.name, s.path));
                    }
                }
                abs.to_string_lossy().into_owned()
            });
            Channel {
                id: f.id,
                name: f.name,
                plugin_id: f.plugin,
                color: f.color,
                volume: f.volume,
                pan: f.pan,
                muted: f.muted,
                solo: f.solo,
                param_values: f.params.iter().map(|p| (p.id, p.value)).collect(),
                mixer_track: f.mixer_track,
                sample_path,
                stretch: f.stretch,
                slices: f.slices,
                frozen: f.frozen,
                plugin_path: None, // resolved from the plugin id by the app
            }
        })
        .collect();

    // Patterns, in file-name order.
    let mut patterns = Vec::new();
    for path in json_files(&dir.join(PATTERNS_DIR))? {
        let file: PatternFile = read_json(&path)?;
        patterns.push(file_to_pattern(file, &channels));
    }
    if patterns.is_empty() {
        patterns.push(Pattern::new("Pattern 1", 16, &channels.iter().map(|c| c.id).collect::<Vec<_>>()));
    }

    let mut arrangement: Vec<ArrangementClip> = Vec::new();
    let mut muted_tracks = Vec::new();
    let mut automation = Vec::new();
    let mut markers = Vec::new();
    let mut time_changes = Vec::new();
    let mut midi_controls = Vec::new();
    if let Some(file) = read_optional_json::<ArrangementFile>(&dir.join(ARRANGEMENT))? {
        for c in file.clips {
            if c.pattern >= patterns.len() {
                report.warnings.push(format!("clip {} points at pattern {} which does not exist", c.id, c.pattern + 1));
            }
            arrangement.push(ArrangementClip {
                id: c.id,
                track: c.track,
                bar: c.bar,
                pattern: c.pattern,
                length_bars: c.length_bars,
                muted: c.muted, offset_bars: c.offset_bars,
                fade_in_bars: c.fade_in_bars,
                fade_out_bars: c.fade_out_bars,
            });
        }
        muted_tracks = file.muted_tracks;
        automation = file.automation;
        markers = file.markers;
        time_changes = file.time_changes;
        midi_controls = file.midi_controls;
    }

    let mut mixer: Vec<MixerInsert> = Vec::new();
    let mut master_effects: Vec<Option<EffectSlot>> = vec![None; FX_SLOTS];
    if let Some(file) = read_optional_json::<MixerFile>(&dir.join(MIXER))? {
        for ins in file.inserts {
            let mut effects: Vec<Option<EffectSlot>> = vec![None; FX_SLOTS];
            place_effects(&mut effects, ins.effects);
            mixer.push(MixerInsert {
                volume: ins.volume,
                pan: ins.pan,
                muted: ins.muted,
                solo: ins.solo,
                effects,
                name: ins.name,
                output: ins.output,
                sends: ins.sends.iter().map(|s| InsertSend { target: s.target, level: s.level }).collect(),
            });
        }
        place_effects(&mut master_effects, file.master_effects);
    }

    let next_channel_id = channels.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    let next_note_id = patterns
        .iter()
        .flat_map(|p| p.tracks.iter())
        .flat_map(|t| t.notes.iter())
        .map(|n| n.id)
        .max()
        .unwrap_or(0)
        + 1;

    let mut project = Project {
        name: manifest.project.name,
        bpm: manifest.project.tempo as f32,
        swing: manifest.project.swing as f32,
        master_volume: manifest.project.master_volume as f32,
        metronome: false,
        channels,
        patterns,
        active_pattern: 0,
        next_channel_id,
        next_note_id,
        mixer,
        master_effects,
        arrangement,
        muted_tracks,
        automation,
        markers,
        time_changes,
        midi_controls,
    };
    if project.mixer.len() > MIXER_INSERTS {
        project.mixer.truncate(MIXER_INSERTS);
    }
    project.normalize();
    Ok((project, report))
}

fn place_effects(slots: &mut [Option<EffectSlot>], files: Vec<EffectFile>) {
    for fx in files {
        if let Some(slot) = slots.get_mut(fx.slot) {
            *slot = Some(EffectSlot {
                plugin_id: fx.plugin,
                name: fx.name,
                enabled: fx.enabled,
                param_values: fx.params.iter().map(|p| (p.id, p.value)).collect(),
                plugin_path: None,
                mix: fx.mix.clamp(0.0, 1.0),
                sidechain: fx.sidechain,
            });
        }
    }
}

fn file_to_pattern(file: PatternFile, channels: &[Channel]) -> Pattern {
    let ids: Vec<u32> = channels.iter().map(|c| c.id).collect();
    let mut pat = Pattern::new(file.name, file.steps.clamp(4, 64), &ids);
    for t in file.tracks {
        let track: &mut ChannelPattern = pat.ensure_track(t.channel);
        for h in t.hits {
            if let Some(cell) = track.steps.get_mut(h.step) {
                *cell = StepCell { active: true, velocity: h.velocity, note: h.note };
            }
        }
        track.notes = t
            .notes
            .into_iter()
            .map(|n| PianoNote { id: n.id, pitch: n.pitch, start_step: n.start, duration_steps: n.length, velocity: n.velocity })
            .collect();
    }
    pat
}

/* ---- small readers ---- */

pub(crate) fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST);
    let text = fs::read_to_string(&path).map_err(io_at(&path))?;
    toml::from_str(&text).map_err(|e| ProjectError::Toml { path, message: e.message().to_string() })
}

pub(crate) fn read_lockfile(dir: &Path) -> Option<Lockfile> {
    let text = fs::read_to_string(dir.join(LOCKFILE)).ok()?;
    toml::from_str(&text).ok()
}

fn json_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let Ok(entries) = fs::read_dir(dir) else { return Ok(Vec::new()) };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    Ok(files)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).map_err(io_at(path))?;
    serde_json::from_str(&text).map_err(|source| ProjectError::Json { path: path.to_path_buf(), source })
}

fn read_optional_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if path.is_file() { read_json(path).map(Some) } else { Ok(None) }
}
