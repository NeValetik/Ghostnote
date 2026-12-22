//! What plugins keep to themselves. A VST has settings no parameter stands for (a loaded bank, a
//! wavetable, an amp model, whatever its own window changes), and gives them to the host as one block
//! of bytes. Each is kept beside the channels as `state/channel-003.json` or
//! `state/effect-02-1.json` (mixer track 2, slot 1; track 0 is the master).
//!
//! Versions of Ghostnote that don't know these files ignore them.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};

use crate::error::{Result, io_at};
use crate::files::{Param, STATE_DIR, to_json};

/// Whose settings they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StateOwner {
    /// A channel, by id.
    Channel(u32),
    /// An effect: the mixer track (0 is the master), and the slot.
    Effect(usize, usize),
}

impl StateOwner {
    fn file_name(self) -> String {
        match self {
            Self::Channel(id) => format!("channel-{id:03}.json"),
            Self::Effect(bus, slot) => format!("effect-{bus:02}-{slot}.json"),
        }
    }

    fn from_file_name(name: &str) -> Option<Self> {
        let name = name.strip_suffix(".json")?;
        if let Some(id) = name.strip_prefix("channel-") {
            return id.parse().ok().map(Self::Channel);
        }
        let (bus, slot) = name.strip_prefix("effect-")?.split_once('-')?;
        Some(Self::Effect(bus.parse().ok()?, slot.parse().ok()?))
    }
}

/// A plugin's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedState {
    pub owner: StateOwner,
    pub plugin: String,
    /// What `data` is, for the host: `vst3`, `vst2` or `vst2-params`.
    pub kind: String,
    /// The parameters Ghostnote knew of at that moment. Ones that differ now are newer than `data`.
    pub params: Vec<(u32, f32)>,
    pub data: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    plugin: String,
    kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    params: Vec<Param>,
    /// Base64.
    data: String,
}

/// Makes `states` the ones kept in the project folder `dir`. Files that stay the same aren't touched.
pub fn write(dir: &Path, states: &[SavedState]) -> Result<()> {
    let folder = dir.join(STATE_DIR);
    if states.is_empty() && !folder.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(&folder).map_err(io_at(&folder))?;
    let mut kept = BTreeSet::new();
    for state in states {
        let name = state.owner.file_name();
        let path = folder.join(&name);
        let mut params: Vec<Param> = state.params.iter().map(|&(id, value)| Param { id, value }).collect();
        params.sort_by_key(|p| p.id);
        let text = to_json(&StateFile { plugin: state.plugin.clone(), kind: state.kind.clone(), params, data: BASE64.encode(&state.data) });
        if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            let part = path.with_extension("part");
            fs::write(&part, text).map_err(io_at(&part))?;
            fs::rename(&part, &path).map_err(io_at(&path))?;
        }
        kept.insert(name);
    }
    for entry in fs::read_dir(&folder).map_err(io_at(&folder))?.flatten() {
        if !kept.contains(entry.file_name().to_string_lossy().as_ref()) {
            fs::remove_file(entry.path()).map_err(io_at(entry.path()))?;
        }
    }
    Ok(())
}

/// The settings kept in the project folder `dir`. One that can't be read is left out: the plugin
/// then starts from the parameters alone.
pub fn read(dir: &Path) -> Vec<SavedState> {
    let Ok(entries) = fs::read_dir(dir.join(STATE_DIR)) else { return Vec::new() };
    let mut out: Vec<SavedState> = entries
        .flatten()
        .filter_map(|entry| {
            let owner = StateOwner::from_file_name(&entry.file_name().to_string_lossy())?;
            let file: StateFile = serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()?;
            let data = BASE64.decode(file.data).ok()?;
            Some(SavedState { owner, plugin: file.plugin, kind: file.kind, params: file.params.iter().map(|p| (p.id, p.value)).collect(), data })
        })
        .collect();
    out.sort_by_key(|s| s.owner);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(owner: StateOwner, data: &[u8]) -> SavedState {
        SavedState { owner, plugin: "ext.vst3.dexed".into(), kind: "vst3".into(), params: vec![(1, 0.25), (7, 1.0)], data: data.to_vec() }
    }

    #[test]
    fn they_come_back_as_they_were_and_old_ones_go() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).is_empty());
        write(dir.path(), &[]).unwrap();
        assert!(!dir.path().join(STATE_DIR).exists(), "projects without VSTs stay as they are");

        let all = [state(StateOwner::Channel(3), &[0, 255, 7]), state(StateOwner::Channel(1200), &[]), state(StateOwner::Effect(0, 7), &[1; 500])];
        write(dir.path(), &all).unwrap();
        assert_eq!(read(dir.path()), all);

        write(dir.path(), &all[..1]).unwrap();
        assert_eq!(read(dir.path()), all[..1]);
    }

    #[test]
    fn a_damaged_one_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[state(StateOwner::Channel(1), &[1]), state(StateOwner::Channel(2), &[2])]).unwrap();
        fs::write(dir.path().join(STATE_DIR).join("channel-001.json"), "{ not json").unwrap();
        fs::write(dir.path().join(STATE_DIR).join("notes.txt"), "?").unwrap();
        assert_eq!(read(dir.path()), [state(StateOwner::Channel(2), &[2])]);
    }
}
