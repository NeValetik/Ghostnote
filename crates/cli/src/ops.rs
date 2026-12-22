//! Headless operations on Ghostnote projects. Each returns plain data that serializes to JSON, so
//! the command line can print it and the MCP server can hand it to an agent unchanged.
//!
//! Everything a project can use renders here: built-in instruments and effects, samplers, DSPF
//! plugins from the plugins folder and VST2/VST3 plugins. What cannot be loaded is left out and
//! reported as a warning. VSTs are loaded, run and dropped on the calling thread, which should be
//! the program's main one (many plugins insist on it).

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use dspf_host::{PluginInstance, PluginRegistry};
use engine::{
    Channel, EffectSlot, ExportFormat, MIXER_INSERTS, Project, RenderChannel, RenderFxSlot, RenderedAudio,
    SongSchedule, StretchMode,
};
use ghostnote_project as gp;
use plugins_builtin::{SAMPLER_ID, SampleData, SamplerInstance, Sound, stretch::stretch};
use serde::Serialize;
use vst_host::{EditorHandle, VstFile, VstInfo};

pub type Result<T> = std::result::Result<T, String>;

const DEFAULT_RATE: u32 = 44_100;

/* ================================================================== loading */

/// A project read from disk.
pub struct Loaded {
    pub project: Project,
    /// The folder with the manifest and samples: the project folder itself, or the unpacked
    /// working copy of a `.gnote` file.
    pub dir: PathBuf,
    /// Set when the project came from a `.gnote` file.
    pub document: Option<gp::Document>,
    pub warnings: Vec<String>,
}

/// Opens a `.gnote` file, or a folder project from an older Ghostnote (the folder or its
/// `ghostnote.toml`).
pub fn load_project(path: &Path) -> Result<Loaded> {
    if path.is_file() && gp::document::has_extension(path) {
        let (doc, project, report) = gp::Document::open(path).map_err(|e| e.to_string())?;
        let dir = doc.work_dir().to_path_buf();
        return Ok(Loaded { project, dir, document: Some(doc), warnings: report.warnings });
    }
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else if path.is_file() && path.file_name().is_some_and(|n| n == gp::files::MANIFEST) {
        path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf()
    } else if path.exists() {
        return Err(format!("{}: not a Ghostnote project (give a .gnote file)", path.display()));
    } else {
        return Err(format!("{}: no such project (give a .gnote file)", path.display()));
    };
    let (project, report) = gp::load(&dir).map_err(|e| e.to_string())?;
    Ok(Loaded { project, dir, document: None, warnings: report.warnings })
}

/// Writes the project back where it came from.
pub fn save_project(l: &mut Loaded) -> Result<()> {
    match &l.document {
        Some(doc) => doc.save(&mut l.project).map(drop),
        None => gp::save(&mut l.project, &l.dir).map(drop),
    }
    .map_err(|e| e.to_string())
}

/* ================================================================== plugins */

/// Plugin lookup and instantiation without an audio device.
pub struct Headless {
    registry: PluginRegistry,
    plugins_dir: PathBuf,
    samples: HashMap<String, SampleData>,
    /// VSTs on this machine; looked up once, on first use, because it means reading many folders.
    vsts: OnceCell<Vec<VstFile>>,
    /// What the project's VSTs are set to beyond their parameters; see [`Headless::use_states`].
    states: Vec<gp::SavedState>,
}

/// A loaded VST. The handle comes first so that it is dropped before the plugin it belongs to.
pub struct LoadedVst {
    pub handle: EditorHandle,
    pub info: VstInfo,
    pub plugin: Box<dyn PluginInstance>,
}

impl Headless {
    /// `plugins_dir` is where DSPF plugins and VSTs live (`plugins/` by default).
    pub fn new(plugins_dir: &Path) -> Self {
        let mut registry = PluginRegistry::new();
        plugins_builtin::register_builtins(&mut registry);
        let _ = registry.scan_directory(plugins_dir);
        Headless { registry, plugins_dir: plugins_dir.to_path_buf(), samples: HashMap::new(), vsts: OnceCell::new(), states: Vec::new() }
    }

    /// Sets VSTs up as they were saved in the project unpacked in `dir`, in the renders to come.
    pub fn use_states(&mut self, dir: &Path) {
        self.states = gp::states::read(dir);
    }

    /// A VST of the project, set to what was saved.
    fn saved_vst(&self, owner: gp::StateOwner, id: &str, path: Option<&str>, params: &[(u32, f32)], sr: f32) -> Result<Box<dyn PluginInstance>> {
        let LoadedVst { handle, mut plugin, .. } = self.load_vst(id, path, sr)?;
        let saved = self.states.iter().find(|s| s.owner == owner && s.plugin == id);
        let restored = saved.is_some_and(|s| {
            vst_host::PluginState::from_bytes(&s.kind, &s.data).is_some_and(|state| state.restore(&s.params, params, &handle, &mut *plugin))
        });
        if !restored {
            params.iter().for_each(|&(id, v)| plugin.set_param(id, v));
        }
        vst_host::pump_messages();
        drop(handle);
        Ok(plugin)
    }

    pub fn registry(&self) -> &PluginRegistry {
        &self.registry
    }

    pub fn plugins_dir(&self) -> &Path {
        &self.plugins_dir
    }

    /// True when this machine can load the plugin (built in, DSPF, or a scanned VST).
    pub fn has_plugin(&self, id: &str) -> bool {
        id == SAMPLER_ID
            || self.registry.find(id).is_some()
            || self.vst_files().iter().any(|f| vst_host::plugin_id(f) == id)
    }

    /// Every VST found on this machine, not loaded.
    pub fn vst_files(&self) -> &[VstFile] {
        self.vsts.get_or_init(|| vst_host::scan_all(&self.plugins_dir))
    }

    /// Loads a VST by its id, from the place the project saw it last if it is still there.
    pub fn load_vst(&self, id: &str, saved_path: Option<&str>, sr: f32) -> Result<LoadedVst> {
        let format = match id {
            _ if id.starts_with("ext.vst3.") => vst_host::VstFormat::Vst3,
            _ if id.starts_with("ext.vst2.") => vst_host::VstFormat::Vst2,
            _ => return Err(format!("{id} is not a VST plugin")),
        };
        let path = match saved_path.map(Path::new).filter(|p| p.exists()) {
            Some(p) => p,
            None => {
                let file = self.vst_files().iter().find(|f| vst_host::plugin_id(f) == id);
                &file.ok_or("this VST plugin is not installed")?.path
            }
        };
        let (plugin, info, handle) = vst_host::load(format, path, sr).map_err(|e| format!("this VST plugin could not be loaded: {e}"))?;
        vst_host::pump_messages();
        Ok(LoadedVst { handle, info, plugin })
    }

    fn sample(&mut self, path: &str) -> Result<SampleData> {
        if let Some(d) = self.samples.get(path) {
            return Ok(d.clone());
        }
        let d = plugins_builtin::decode_file(Path::new(path))?;
        self.samples.insert(path.to_string(), d.clone());
        Ok(d)
    }

    fn instrument(&mut self, ch: &Channel, tempos: &[f32], sr: f32) -> Result<Box<dyn PluginInstance>> {
        if ch.plugin_id.starts_with("ext.") {
            return self.saved_vst(gp::StateOwner::Channel(ch.id), &ch.plugin_id, ch.plugin_path.as_deref(), &ch.param_values, sr);
        }
        let mut inst: Box<dyn PluginInstance> = if ch.plugin_id == SAMPLER_ID {
            let path = ch.sample_path.as_deref().ok_or("the sampler has no sample")?;
            let original = self.sample(path)?;
            let follows = ch.stretch.is_some_and(|s| s.mode == StretchMode::FollowTempo);
            let versions = tempos.iter().take(if follows { tempos.len() } else { 1 }).map(|&bpm| {
                let ratio = ch.stretch_ratio(bpm);
                (bpm, stretch(&original, ratio), ratio)
            });
            Box::new(SamplerInstance::new(Sound::with_tempos(versions.collect(), &ch.slices), sr))
        } else {
            self.registry.instantiate(&ch.plugin_id, sr).map_err(|e| e.to_string())?
        };
        for &(id, v) in &ch.param_values {
            inst.set_param(id, v);
        }
        Ok(inst)
    }

    fn effect(&self, bus: usize, slot: usize, fx: &EffectSlot, sr: f32) -> Result<Box<dyn PluginInstance>> {
        if fx.plugin_id.starts_with("ext.") {
            return self.saved_vst(gp::StateOwner::Effect(bus, slot), &fx.plugin_id, fx.plugin_path.as_deref(), &fx.param_values, sr);
        }
        let mut inst = self.registry.instantiate(&fx.plugin_id, sr).map_err(|e| e.to_string())?;
        for &(id, v) in &fx.param_values {
            inst.set_param(id, v);
        }
        Ok(inst)
    }

    /// Fresh instances for one offline render. Anything that cannot load is left out and reported.
    pub fn graph(&mut self, project: &Project, sr: f32, only: Option<&[u32]>, fx: Fx) -> Graph {
        let mut g = Graph { channels: Vec::new(), insert_fx: Vec::new(), master_fx: Vec::new(), warnings: Vec::new() };
        let tempos = project.tempo_map().tempos();
        for ch in &project.channels {
            if only.is_some_and(|ids| !ids.contains(&ch.id)) {
                continue;
            }
            match self.instrument(ch, &tempos, sr) {
                Ok(plugin) => g.channels.push(RenderChannel { channel_id: ch.id, plugin }),
                Err(e) => g.warnings.push(format!("{} ({}): left out: {e}", ch.name, ch.plugin_id)),
            }
        }
        for (b, ins) in project.mixer.iter().enumerate().take(MIXER_INSERTS) {
            let mut chain = Vec::new();
            let wanted = match &fx {
                Fx::All => true,
                Fx::Inserts(list) => list.contains(&(b + 1)),
            };
            if wanted {
                for (slot, e) in ins.effects.iter().enumerate() {
                    if let Some(e) = e.as_ref().filter(|e| e.enabled) {
                        match self.effect(b + 1, slot, e, sr) {
                            Ok(plugin) => chain.push(RenderFxSlot::new(slot, plugin, e.mix)),
                            Err(err) => g.warnings.push(format!("insert {} effect {}: left out: {err}", b + 1, e.name)),
                        }
                    }
                }
            }
            g.insert_fx.push(chain);
        }
        if matches!(fx, Fx::All) {
            for (slot, e) in project.master_effects.iter().enumerate() {
                if let Some(e) = e.as_ref().filter(|e| e.enabled) {
                    match self.effect(0, slot, e, sr) {
                        Ok(plugin) => g.master_fx.push(RenderFxSlot::new(slot, plugin, e.mix)),
                        Err(err) => g.warnings.push(format!("master effect {}: left out: {err}", e.name)),
                    }
                }
            }
        }
        g
    }
}

/// Which mixer effect chains a render builds.
pub enum Fx {
    All,
    /// Only these mixer tracks (1-based); no master effects.
    Inserts(Vec<usize>),
}

pub struct Graph {
    pub channels: Vec<RenderChannel>,
    pub insert_fx: Vec<Vec<RenderFxSlot>>,
    pub master_fx: Vec<RenderFxSlot>,
    pub warnings: Vec<String>,
}

/* ================================================================== info + validate */

#[derive(Debug, Serialize)]
pub struct ChannelInfo {
    pub id: u32,
    pub name: String,
    pub plugin: String,
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    pub mixer_track: Option<u32>,
    pub sample: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PatternInfo {
    pub index: usize,
    pub name: String,
    pub steps: usize,
    pub notes: usize,
}

#[derive(Debug, Serialize)]
pub struct Info {
    pub name: String,
    pub folder: Option<String>,
    pub bpm: f32,
    pub swing: f32,
    pub channels: Vec<ChannelInfo>,
    pub patterns: Vec<PatternInfo>,
    pub clips: usize,
    pub automation_clips: usize,
    /// Length of the arrangement in bars (4/4), 0 when the playlist is empty.
    pub bars: f64,
    pub seconds: f64,
    pub warnings: Vec<String>,
}

pub fn info(l: &Loaded) -> Info {
    let p = &l.project;
    let steps = engine::render::song_length_steps(p);
    Info {
        name: p.name.clone(),
        folder: match &l.document {
            Some(_) => None,
            None => Some(l.dir.display().to_string()),
        },
        bpm: p.bpm,
        swing: p.swing,
        channels: p
            .channels
            .iter()
            .map(|c| ChannelInfo {
                id: c.id,
                name: c.name.clone(),
                plugin: c.plugin_id.clone(),
                volume: c.volume,
                pan: c.pan,
                muted: c.muted,
                solo: c.solo,
                mixer_track: c.mixer_track,
                sample: c.sample_path.clone(),
            })
            .collect(),
        patterns: p
            .patterns
            .iter()
            .enumerate()
            .map(|(index, pat)| PatternInfo {
                index: index + 1,
                name: pat.name.clone(),
                steps: pat.num_steps,
                notes: pat.tracks.iter().map(|t| t.notes.len() + t.steps.iter().filter(|s| s.active).count()).sum(),
            })
            .collect(),
        clips: p.arrangement.len(),
        automation_clips: p.automation.len(),
        bars: steps / 16.0,
        seconds: p.tempo_map().secs(steps),
        warnings: l.warnings.clone(),
    }
}

#[derive(Debug, Serialize)]
pub struct Issue {
    /// `"error"` stops a render, `"warning"` does not.
    pub level: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Validation {
    pub ok: bool,
    pub issues: Vec<Issue>,
}

/// Checks that the project loads and that everything it names can be played from here.
pub fn validate(l: &Loaded, h: &Headless) -> Validation {
    let mut issues: Vec<Issue> = l.warnings.iter().map(|w| Issue { level: "warning", message: w.clone() }).collect();
    let mut add = |level: &'static str, message: String| issues.push(Issue { level, message });
    for ch in &l.project.channels {
        if ch.plugin_id == SAMPLER_ID {
            match ch.sample_path.as_deref() {
                None => add("error", format!("{}: sampler without a sample", ch.name)),
                Some(p) if !Path::new(p).is_file() => add("error", format!("{}: sample file is missing: {p}", ch.name)),
                _ => {}
            }
        } else if ch.plugin_id.starts_with("ext.") {
            if !h.has_plugin(&ch.plugin_id) {
                add("warning", format!("{}: VST plugin {} is not installed", ch.name, ch.plugin_id));
            }
        } else if !h.has_plugin(&ch.plugin_id) {
            add("error", format!("{}: plugin {} is not available", ch.name, ch.plugin_id));
        }
    }
    let slots = l.project.mixer.iter().flat_map(|m| m.effects.iter()).chain(l.project.master_effects.iter());
    for fx in slots.flatten() {
        if fx.plugin_id.starts_with("ext.") {
            if !h.has_plugin(&fx.plugin_id) {
                add("warning", format!("effect {}: VST plugin {} is not installed", fx.name, fx.plugin_id));
            }
        } else if !h.has_plugin(&fx.plugin_id) {
            add("error", format!("effect {}: plugin {} is not available", fx.name, fx.plugin_id));
        }
    }
    if SongSchedule::build(&l.project).length_steps <= 0.0 {
        add("warning", "the arrangement is empty: place patterns on the playlist to render a song".into());
    }
    Validation { ok: !issues.iter().any(|i| i.level == "error"), issues }
}

/* ================================================================== rendering */

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    pub sample_rate: u32,
    pub format: ExportFormat,
}

impl RenderOptions {
    /// Picks WAV or MP3 from the file extension.
    pub fn for_file(path: &Path, sample_rate: Option<u32>, bits: Option<u16>, kbps: Option<u16>) -> Result<Self> {
        let sr = sample_rate.unwrap_or(DEFAULT_RATE);
        if !(22_050..=192_000).contains(&sr) {
            return Err("sample rate must be between 22050 and 192000".into());
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let format = match ext.as_str() {
            "wav" => {
                let bits = bits.unwrap_or(24);
                if ![16, 24, 32].contains(&bits) {
                    return Err("bit depth must be 16, 24 or 32 (float)".into());
                }
                ExportFormat::Wav { bits }
            }
            "mp3" => {
                let kbps = kbps.unwrap_or(320);
                if ![128, 160, 192, 224, 256, 320].contains(&kbps) {
                    return Err("MP3 bitrate must be 128, 160, 192, 224, 256 or 320".into());
                }
                ExportFormat::Mp3 { kbps }
            }
            _ => return Err(format!("{}: the output must end in .wav or .mp3", path.display())),
        };
        Ok(RenderOptions { sample_rate: sr, format })
    }
}

#[derive(Debug, Serialize)]
pub struct LoudnessReport {
    /// Gated programme loudness in LUFS; `null` for silence.
    pub integrated_lufs: Option<f32>,
    pub momentary_max_lufs: f32,
    pub short_term_max_lufs: f32,
    pub peak_dbfs: Option<f32>,
}

fn report(audio: &RenderedAudio) -> LoudnessReport {
    let l = engine::measure_loudness(&audio.left, &audio.right, audio.sample_rate);
    LoudnessReport {
        integrated_lufs: l.integrated,
        momentary_max_lufs: l.momentary_max,
        short_term_max_lufs: l.short_term_max,
        peak_dbfs: l.sample_peak_db.is_finite().then_some(l.sample_peak_db),
    }
}

fn need_song(project: &Project) -> Result<()> {
    if SongSchedule::build(project).length_steps <= 0.0 {
        return Err("the arrangement is empty: place patterns on the playlist first".into());
    }
    Ok(())
}

fn refuse_overwrite(path: &Path, overwrite: bool) -> Result<()> {
    if path.exists() && !overwrite {
        return Err(format!("{} already exists (use --force to replace it)", path.display()));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    Ok(())
}

fn render_audio(l: &Loaded, h: &mut Headless, sr: u32, progress: &mut dyn FnMut(f32)) -> Result<(RenderedAudio, Vec<String>)> {
    need_song(&l.project)?;
    h.use_states(&l.dir);
    let Graph { mut channels, mut insert_fx, mut master_fx, warnings } = h.graph(&l.project, sr as f32, None, Fx::All);
    let audio = engine::render_song_with_fx(&l.project, &mut channels, &mut insert_fx, &mut master_fx, sr as f32, |p| {
        progress(p);
        true
    })?;
    Ok((audio, warnings))
}

#[derive(Debug, Serialize)]
pub struct RenderSummary {
    pub file: String,
    pub seconds: f32,
    pub sample_rate: u32,
    pub loudness: LoudnessReport,
    pub warnings: Vec<String>,
}

/// Renders the arrangement to a WAV or MP3 file.
pub fn render(l: &Loaded, h: &mut Headless, out: &Path, opts: RenderOptions, overwrite: bool, progress: &mut dyn FnMut(f32)) -> Result<RenderSummary> {
    refuse_overwrite(out, overwrite)?;
    let (audio, warnings) = render_audio(l, h, opts.sample_rate, progress)?;
    engine::write_audio(out, &audio, opts.format)?;
    Ok(RenderSummary {
        file: out.display().to_string(),
        seconds: audio.left.len() as f32 / audio.sample_rate as f32,
        sample_rate: opts.sample_rate,
        loudness: report(&audio),
        warnings,
    })
}

/// Loudness of the rendered song, without writing a file.
pub fn loudness(l: &Loaded, h: &mut Headless, sample_rate: u32, progress: &mut dyn FnMut(f32)) -> Result<(LoudnessReport, Vec<String>)> {
    let (audio, warnings) = render_audio(l, h, sample_rate, progress)?;
    Ok((report(&audio), warnings))
}

#[derive(Debug, Serialize)]
pub struct StemFile {
    pub name: String,
    pub file: String,
}

#[derive(Debug, Serialize)]
pub struct StemsSummary {
    pub folder: String,
    pub sample_rate: u32,
    pub seconds: f32,
    pub stems: Vec<StemFile>,
    pub warnings: Vec<String>,
}

/// One WAV per mixer track, all the same length.
pub fn stems(l: &Loaded, h: &mut Headless, out_dir: &Path, sample_rate: u32, bits: u16, overwrite: bool, progress: &mut dyn FnMut(f32)) -> Result<StemsSummary> {
    need_song(&l.project)?;
    if !(22_050..=192_000).contains(&sample_rate) || ![16, 24, 32].contains(&bits) {
        return Err("sample rate must be 22050-192000 and bits 16, 24 or 32".into());
    }
    let groups = engine::stem_groups(&l.project);
    if groups.is_empty() {
        return Err("nothing plays in the arrangement, so there are no stems".into());
    }
    h.use_states(&l.dir);
    let length = engine::stem_length_samples(&l.project, sample_rate);
    fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let total = groups.len();
    let (mut files, mut warnings, mut seconds) = (Vec::new(), Vec::new(), 0.0f32);
    for (i, group) in groups.iter().enumerate() {
        let file = out_dir.join(format!("{}.wav", engine::stem_file_stem(i, group)));
        refuse_overwrite(&file, overwrite)?;
        let stem = engine::stem_project(&l.project, group);
        let needs = engine::stem_needs(&l.project, group);
        let fx = Fx::Inserts(needs.inserts);
        let Graph { mut channels, mut insert_fx, mut master_fx, warnings: w } = h.graph(&stem, sample_rate as f32, Some(&needs.channel_ids), fx);
        warnings.extend(w);
        let mut audio = engine::render_song_with_fx(&stem, &mut channels, &mut insert_fx, &mut master_fx, sample_rate as f32, |p| {
            progress((i as f32 + p) / total as f32);
            true
        })?;
        engine::conform_length(&mut audio, length);
        seconds = audio.left.len() as f32 / audio.sample_rate as f32;
        engine::write_audio(&file, &audio, ExportFormat::Wav { bits })?;
        files.push(StemFile { name: group.name.clone(), file: file.display().to_string() });
    }
    Ok(StemsSummary { folder: out_dir.display().to_string(), sample_rate, seconds, stems: files, warnings })
}

/* ================================================================== MIDI */

#[derive(Debug, Serialize)]
pub struct MidiExportSummary {
    pub file: String,
    pub bytes: usize,
}

/// Writes the whole song, or one pattern (1-based), as a Standard MIDI File.
pub fn midi_export(l: &Loaded, out: &Path, pattern: Option<usize>, overwrite: bool) -> Result<MidiExportSummary> {
    refuse_overwrite(out, overwrite)?;
    let bytes = match pattern {
        Some(n) => {
            if n == 0 || n > l.project.patterns.len() {
                return Err(format!("the project has {} patterns; there is no pattern {n}", l.project.patterns.len()));
            }
            engine::midi::write_pattern(&l.project, n - 1)?
        }
        None => engine::midi::write_song(&l.project)?,
    };
    fs::write(out, &bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(MidiExportSummary { file: out.display().to_string(), bytes: bytes.len() })
}

#[derive(Debug, Serialize)]
pub struct MidiImportSummary {
    pub pattern: usize,
    pub channels: Vec<String>,
    pub bpm: Option<f32>,
    pub saved: bool,
    pub warnings: Vec<String>,
}

const PALETTE: [[u8; 3]; 8] = [
    [224, 106, 78],
    [232, 166, 62],
    [104, 184, 146],
    [186, 124, 158],
    [98, 168, 212],
    [158, 188, 84],
    [214, 134, 82],
    [148, 142, 198],
];

/// Adds a MIDI file to the project as a new pattern (one instrument per track) and, with
/// `save`, writes the project folder back.
pub fn midi_import(l: &mut Loaded, h: &mut Headless, midi: &Path, save: bool) -> Result<MidiImportSummary> {
    let bytes = fs::read(midi).map_err(|e| format!("{}: {e}", midi.display()))?;
    let file = engine::midi::parse(&bytes)?;
    let name = midi.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "MIDI".into());
    let plan = engine::midi::plan_import(&file, &name);
    if plan.channels.is_empty() {
        return Err(plan.warnings.first().cloned().unwrap_or_else(|| "the file has no notes".into()));
    }
    let mut ids = Vec::new();
    let mut names = Vec::new();
    for planned in &plan.channels {
        let inst = h
            .registry
            .instantiate(&planned.plugin_id, DEFAULT_RATE as f32)
            .map_err(|e| format!("{}: {e}", planned.plugin_id))?;
        let param_values: Vec<(u32, f32)> = inst.params().iter().map(|p| (p.id, p.default_value)).collect();
        let id = l.project.alloc_channel_id();
        l.project.channels.push(Channel {
            id,
            name: planned.name.clone(),
            plugin_id: planned.plugin_id.clone(),
            color: PALETTE[id as usize % PALETTE.len()],
            volume: 0.82,
            pan: 0.0,
            muted: false,
            solo: false,
            param_values,
            mixer_track: l.project.free_mixer_track(),
            sample_path: None,
            stretch: None,
            slices: Vec::new(),
            frozen: None,
            plugin_path: None,
        });
        if let Some(ch) = l.project.channels.last_mut() {
            planned.params.iter().for_each(|(p, v)| ch.set_param_value(*p, *v));
        }
        for pat in &mut l.project.patterns {
            pat.ensure_track(id);
        }
        ids.push(id);
        names.push(planned.name.clone());
    }
    let index = engine::midi::apply_import(&mut l.project, &plan, &ids)?;
    l.project.active_pattern = index;
    if save {
        save_project(l)?;
    }
    Ok(MidiImportSummary { pattern: index + 1, channels: names, bpm: plan.bpm, saved: save, warnings: plan.warnings })
}

/* ================================================================== plugins */

/// What the project needs that this machine lacks, and how to get each plugin.
pub fn plugin_needs(l: &Loaded, h: &Headless) -> Result<Vec<gp::resolve::PluginNeed>> {
    let dir = &l.dir;
    let installed: std::collections::HashSet<String> =
        h.vst_files().iter().map(vst_host::plugin_id).collect();
    gp::resolve::plan(dir, &|id| h.has_builtin_or(id, &installed), &gp::registry::current_platform()).map_err(|e| e.to_string())
}

impl Headless {
    fn has_builtin_or(&self, id: &str, scanned: &std::collections::HashSet<String>) -> bool {
        id == SAMPLER_ID || self.registry.find(id).is_some() || scanned.contains(id)
    }
}

#[derive(Debug, Serialize)]
pub struct InstallOutcome {
    pub id: String,
    pub name: String,
    pub ok: bool,
    pub path: Option<String>,
    pub error: Option<String>,
}

/// Downloads the named plugins (every download is checked against a pinned SHA-256).
pub fn plugin_install(l: &Loaded, h: &Headless, ids: &[String], progress: &mut dyn FnMut(&str, u64, Option<u64>)) -> Result<Vec<InstallOutcome>> {
    let dir = &l.dir;
    let platform = gp::registry::current_platform();
    let mut out = Vec::new();
    for id in ids {
        let outcome = match gp::resolve::download_for(dir, id, &platform) {
            Ok(Some(d)) => {
                let name = d.name.clone();
                let r = gp::install::install(&d, h.plugins_dir(), |p| progress(id, p.downloaded, p.total));
                match r {
                    Ok(path) => InstallOutcome { id: id.clone(), name, ok: true, path: Some(path.display().to_string()), error: None },
                    Err(e) => InstallOutcome { id: id.clone(), name, ok: false, path: None, error: Some(e.to_string()) },
                }
            }
            Ok(None) => InstallOutcome { id: id.clone(), name: id.clone(), ok: false, path: None, error: Some("not downloadable; install it yourself".into()) },
            Err(e) => InstallOutcome { id: id.clone(), name: id.clone(), ok: false, path: None, error: Some(e.to_string()) },
        };
        out.push(outcome);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{ArrangementClip, SampleStretch, StretchMode};

    /// Where the sound rises out of silence, in seconds.
    fn hits(audio: &RenderedAudio) -> Vec<f32> {
        let (mut out, mut quiet) = (Vec::new(), usize::MAX / 2);
        for (i, x) in audio.left.iter().enumerate() {
            if x.abs() < 0.02 {
                quiet += 1;
                continue;
            }
            if quiet > audio.sample_rate as usize / 10 {
                out.push(i as f32 / audio.sample_rate as f32);
            }
            quiet = 0;
        }
        out
    }

    #[test]
    fn a_stretched_sample_is_in_time_at_any_tempo_and_when_sliced() {
        const SR: u32 = 44_100;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("loop.wav");
        // Four beats at 60 BPM: a short 200 Hz blip on each.
        let data: Vec<f32> = (0..4 * SR as usize)
            .map(|i| {
                let t = (i % SR as usize) as f32 / SR as f32;
                (std::f32::consts::TAU * 200.0 * t).cos() * 0.8 * (-t * 40.0).exp()
            })
            .collect();
        engine::write_audio(&file, &RenderedAudio { left: data.clone(), right: data, sample_rate: SR }, ExportFormat::Wav { bits: 24 }).unwrap();

        let mut p = Project::starter();
        p.channels.truncate(1);
        let ch = &mut p.channels[0];
        let id = ch.id;
        ch.plugin_id = SAMPLER_ID.into();
        ch.param_values.clear();
        ch.sample_path = Some(file.to_string_lossy().into_owned());
        ch.stretch = Some(SampleStretch { mode: StretchMode::FollowTempo, source_bpm: 60.0, ratio: 1.0 });
        let mut pattern = engine::Pattern::new("Loop", 16, &[id]);
        pattern.ensure_track(id).notes.push(engine::PianoNote { id: 1, pitch: 60, start_step: 0.0, duration_steps: 16.0, velocity: 1.0 });
        p.patterns = vec![pattern];
        p.active_pattern = 0;
        p.swing = 0.0;
        p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 1.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];

        let mut h = Headless::new(dir.path());
        let mut check = |p: &Project, first: usize| {
            let l = Loaded { project: p.clone(), dir: dir.path().to_path_buf(), document: None, warnings: Vec::new() };
            let (audio, warnings) = render_audio(&l, &mut h, SR, &mut |_| {}).unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            let found = hits(&audio);
            let map = p.tempo_map();
            assert_eq!(found.len(), 4 - first, "{} BPM: {found:?}", p.bpm);
            for (i, at) in found.iter().enumerate() {
                let want = map.secs(i as f64 * 4.0) as f32;
                assert!((at - want).abs() < 0.015, "{} BPM: a hit at {at} instead of {want}", p.bpm);
            }
        };
        for bpm in [60.0, 90.0, 75.0] {
            p.bpm = bpm;
            check(&p, 0);
        }
        // A clip that starts one beat into the sound.
        p.arrangement[0].offset_bars = 0.25;
        p.arrangement[0].length_bars = 0.75;
        check(&p, 1);

        p.arrangement[0].offset_bars = 0.0;
        p.arrangement[0].length_bars = 1.0;
        p.patterns[0].ensure_track(id).notes.clear();
        assert_eq!(p.write_slices(id, vec![0.0, 1.0, 2.0, 3.0], 4.0), Some(id));
        check(&p, 0);
        p.bpm = 100.0;
        check(&p, 0);

        // The tempo changes in the middle of the sound.
        let at = |bar, bpm| engine::TimeChange { id: 1, bar, bpm: Some(bpm), signature: None };
        p.time_changes = vec![at(0.25, 60.0), at(0.625, 140.0)];
        check(&p, 0);
        p.channels[0].slices.clear();
        p.patterns[0].ensure_track(id).notes = vec![engine::PianoNote { id: 1, pitch: 60, start_step: 0.0, duration_steps: 16.0, velocity: 1.0 }];
        check(&p, 0);
    }
}
