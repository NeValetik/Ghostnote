//! The on-disk shape of a project folder.
//!
//! Everything here is written to be read by humans and diffed by Git:
//! a stable field order, sorted lists, no timestamps, no absolute paths, and numbers printed the
//! shortest way that round-trips. Saving a project that did not change produces identical bytes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Version of the folder layout. Bumped when a file changes in a way old versions cannot read.
pub const FORMAT_VERSION: u32 = 1;

pub const MANIFEST: &str = "ghostnote.toml";
pub const LOCKFILE: &str = "ghostnote.lock";
pub const ARRANGEMENT: &str = "arrangement.json";
pub const MIXER: &str = "mixer.json";
pub const CHANNELS_DIR: &str = "channels";
pub const PATTERNS_DIR: &str = "patterns";
pub const SAMPLES_DIR: &str = "samples";
/// What plugins keep to themselves; see [`crate::states`].
pub const STATE_DIR: &str = "state";
/// Local cache, never committed.
pub const CACHE_DIR: &str = ".ghostnote";

/// Prefix of plugin ids that refer to a third-party VST on this machine (`ext.vst3.dexed`).
pub const EXTERNAL_PLUGIN_PREFIX: &str = "ext.";

/* ---------------------------------------------------------------- manifest */

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub project: ProjectSection,
    /// Every plugin the project uses, by id. Sorted, because it is a `BTreeMap`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugins: BTreeMap<String, PluginRequirement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSection {
    pub name: String,
    pub format: u32,
    /// TOML floats are `f64`; the values are stored as the shortest decimal of the `f32`.
    pub tempo: f64,
    pub swing: f64,
    pub master_volume: f64,
    /// Channel ids in Channel Rack order. The one place the order lives, so reordering touches one line.
    #[serde(default)]
    pub channels: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginRequirement {
    /// `"vst3"` or `"vst2"` for third-party plugins; absent for built-in and DSPF plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A version requirement such as `^1.0`. Written by hand; Ghostnote keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Where to get the plugin when it is not installed: a URL or Git repository. Written by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/* ---------------------------------------------------------------- lock file */

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lockfile {
    #[serde(default, rename = "plugin", skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<LockedPlugin>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockedPlugin {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// `"manual"` (install it yourself), `"registry"`, `"url"` or `"git"`.
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    /// For `source = "url"`: the plugin's path inside the downloaded archive (a file or a
    /// `.vst3` folder). Without it the download is taken to be the plugin file itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract: Option<String>,
}

/* ---------------------------------------------------------------- channels */

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelFile {
    pub id: u32,
    pub name: String,
    /// Plugin id. Never a path on disk.
    pub plugin: String,
    pub color: [u8; 3],
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixer_track: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<SampleRef>,
    /// How the sample is stretched. Absent when it is played as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<engine::SampleStretch>,
    /// Where the sample is cut, in seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slices: Vec<f32>,
    /// The channel with the recording that plays instead. Absent unless it is frozen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<u32>,
    /// Plugin parameters, sorted by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub id: u32,
    pub value: f32,
}

/// A sample, by project-relative path (forward slashes) and content hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleRef {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/* ---------------------------------------------------------------- patterns */

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternFile {
    pub name: String,
    pub steps: usize,
    /// One entry per channel that has something in this pattern, sorted by channel id.
    #[serde(default)]
    pub tracks: Vec<TrackFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackFile {
    pub channel: u32,
    /// Only the steps that are switched on, so moving a hit from step 5 to 6 is a two-line diff.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hits: Vec<Hit>,
    /// Piano roll notes, sorted by start, then pitch, then id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<NoteFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub step: usize,
    pub velocity: f32,
    pub note: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteFile {
    pub id: u64,
    pub pitch: u8,
    pub start: f32,
    pub length: f32,
    pub velocity: f32,
}

/* ---------------------------------------------------------------- arrangement and mixer */

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrangementFile {
    /// Sorted by track, then start, then id.
    pub clips: Vec<ClipFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_tracks: Vec<u32>,
    /// Automation curves, sorted by track, then start, then id. Absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<engine::AutomationClip>,
    /// Named parts of the song, by start. Absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<engine::SongMarker>,
    /// Changes of tempo and time signature, by start. Absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub time_changes: Vec<engine::TimeChange>,
    /// What a MIDI controller moves, in the order it was learned. Absent when there is nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_controls: Vec<engine::MidiControl>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipFile {
    pub id: u32,
    pub track: u32,
    pub bar: f64,
    /// Index into the sorted list of pattern files (the `01-`, `02-` prefix, minus one).
    pub pattern: usize,
    pub length_bars: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset_bars: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in_bars: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out_bars: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixerFile {
    pub inserts: Vec<InsertFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub master_effects: Vec<EffectFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InsertFile {
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    /// Occupied effect slots only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectFile>,
    /// These three are left out unless used, so older files stay as they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The insert it goes into (1-based) instead of the master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<SendFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SendFile {
    /// The insert it goes to (1-based).
    pub target: u32,
    pub level: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectFile {
    pub slot: usize,
    pub plugin: String,
    pub name: String,
    pub enabled: bool,
    /// Wet/dry, 0..=1. Left out of the file at its default of 1, so older files stay as they were.
    #[serde(default = "full_mix", skip_serializing_if = "is_full_mix")]
    pub mix: f32,
    /// The insert (1-based) this effect listens to, if it isn't its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
}

fn full_mix() -> f32 {
    1.0
}

fn is_full_mix(m: &f32) -> bool {
    *m >= 1.0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/* ---------------------------------------------------------------- canonical output */

/// Pretty JSON with a trailing newline. Struct field order is fixed, so output is deterministic.
pub fn to_json<T: Serialize>(value: &T) -> String {
    let mut s = serde_json::to_string_pretty(value).expect("project files always serialize");
    s.push('\n');
    s
}

/// An `f32` as the `f64` whose shortest decimal is the same text (`0.85`, not `0.8500000238418579`).
pub fn clean_f64(x: f32) -> f64 {
    x.to_string().parse().unwrap_or(x as f64)
}

/// A readable, ASCII, file-name-safe version of a name.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_matches('-');
    let out: String = out.chars().take(32).collect();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "untitled".into() } else { out }
}

pub fn channel_file_name(id: u32, name: &str) -> String {
    format!("{CHANNELS_DIR}/{id:03}-{}.json", slug(name))
}

pub fn pattern_file_name(index: usize, name: &str) -> String {
    format!("{PATTERNS_DIR}/{:02}-{}.json", index + 1, slug(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_safe_and_readable() {
        assert_eq!(slug("Closed Hat"), "closed-hat");
        assert_eq!(slug("  --Kick!! #1 "), "kick-1");
        assert_eq!(slug("日本語"), "untitled");
        assert_eq!(slug(""), "untitled");
        assert!(slug(&"a".repeat(80)).len() <= 32);
    }

    #[test]
    fn file_names_sort_in_rack_and_pattern_order() {
        assert_eq!(channel_file_name(7, "Lead Synth"), "channels/007-lead-synth.json");
        assert_eq!(pattern_file_name(0, "Pattern 1"), "patterns/01-pattern-1.json");
        assert!(pattern_file_name(8, "x") < pattern_file_name(9, "a"));
    }

    #[test]
    fn floats_print_the_short_way() {
        assert_eq!(clean_f64(0.85), 0.85);
        assert_eq!(clean_f64(122.0), 122.0);
        let json = to_json(&Param { id: 1, value: 0.85 });
        assert!(json.contains("0.85") && !json.contains("0.8500000"), "{json}");
        assert!(json.ends_with("}\n"));
    }
}

#[cfg(test)]
mod crop_tests {
    use super::ClipFile;

    #[test]
    fn a_crop_survives_saving() {
        let json = r#"{"id":1,"track":0,"bar":2.0,"pattern":0,"length_bars":1.5,"offset_bars":0.75}"#;
        let clip: ClipFile = serde_json::from_str(json).unwrap();
        assert_eq!(clip.offset_bars, 0.75);
        assert!(serde_json::to_string(&clip).unwrap().contains(r#""offset_bars":0.75"#));
    }

    #[test]
    fn uncropped_clips_are_written_as_before() {
        let json = r#"{"id":1,"track":0,"bar":2.0,"pattern":0,"length_bars":1.5}"#;
        let clip: ClipFile = serde_json::from_str(json).unwrap();
        assert!(!serde_json::to_string(&clip).unwrap().contains("offset_bars"));
    }
}
