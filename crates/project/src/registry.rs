//! The plugin registry that ships with Ghostnote: open-source plugins with a pinned download
//! address and SHA-256 per platform. It is the same file `npm run fetch-plugins` reads
//! (`plugins/default-plugins.json`), so there is one list to maintain.

use serde::Deserialize;

use crate::error::{ProjectError, Result};

const BUNDLED: &str = include_str!("../../../plugins/default-plugins.json");

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RegistryPlugin {
    pub name: String,
    #[serde(default)]
    pub kind: String,
    /// `"vst3"` or `"vst2"`.
    pub format: String,
    /// Node-style platform name: `win32-x64`, `linux-x64`, `darwin-arm64`, ...
    pub platform: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    /// Path of the plugin inside the downloaded archive (a file, or a `.vst3` folder).
    pub extract: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Deserialize)]
struct RegistryFile {
    plugins: Vec<RegistryPlugin>,
}

impl RegistryPlugin {
    /// The id a scanned copy of this plugin gets: `ext.<format>.<file name without extension>`,
    /// lowercase with spaces as dashes. Must match how the app names scanned VST files.
    pub fn id(&self) -> String {
        let file = self.extract.rsplit(['/', '\\']).next().unwrap_or(&self.extract);
        let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
        format!("ext.{}.{}", self.format, stem.to_lowercase().replace(' ', "-"))
    }

    /// File or folder name the plugin gets inside `plugins/<format>/`.
    pub fn install_name(&self) -> &str {
        self.extract.rsplit(['/', '\\']).next().unwrap_or(&self.extract)
    }
}

/// The platform this build runs on, spelled like the registry spells it.
pub fn current_platform() -> String {
    let os = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{os}-{arch}")
}

/// Every entry in the bundled registry, for every platform.
pub fn bundled() -> Vec<RegistryPlugin> {
    parse(BUNDLED).expect("plugins/default-plugins.json is valid (checked by a test)")
}

pub fn parse(json: &str) -> Result<Vec<RegistryPlugin>> {
    serde_json::from_str::<RegistryFile>(json)
        .map(|f| f.plugins)
        .map_err(|e| ProjectError::Invalid(format!("plugin registry: {e}")))
}

/// The build of `id` for `platform`, if the registry has one.
pub fn find<'a>(entries: &'a [RegistryPlugin], id: &str, platform: &str) -> Option<&'a RegistryPlugin> {
    entries.iter().find(|p| p.platform == platform && p.id() == id)
}

/// Platforms the registry has a build of `id` for, sorted.
pub fn platforms_of(entries: &[RegistryPlugin], id: &str) -> Vec<String> {
    let mut v: Vec<String> = entries.iter().filter(|p| p.id() == id).map(|p| p.platform.clone()).collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_file_parses_and_every_entry_is_pinned() {
        let all = bundled();
        assert!(all.len() >= 5);
        for p in &all {
            assert_eq!(p.sha256.len(), 64, "{}: sha256 must be 64 hex digits", p.name);
            assert!(p.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", p.name);
            assert!(p.url.starts_with("https://"), "{}: downloads must use https", p.name);
            assert!(p.format == "vst3" || p.format == "vst2", "{}", p.name);
            assert!(!p.extract.starts_with('/') && !p.extract.contains(".."), "{}", p.name);
        }
    }

    #[test]
    fn ids_follow_the_file_name_the_way_the_app_names_scanned_plugins() {
        let all = bundled();
        let ids: Vec<String> = all.iter().map(|p| p.id()).collect();
        assert!(ids.contains(&"ext.vst3.dexed".to_string()));
        assert!(ids.contains(&"ext.vst3.surge-xt".to_string()));
        // Named after the file, not the marketing name ("Monique").
        assert!(ids.contains(&"ext.vst3.moniquemonosynth".to_string()));
        assert!(ids.contains(&"ext.vst2.string-machine-vst".to_string()));
    }

    #[test]
    fn ids_are_unique_per_platform() {
        let all = bundled();
        let mut seen = std::collections::HashSet::new();
        for p in &all {
            assert!(seen.insert((p.id(), p.platform.clone())), "duplicate {} on {}", p.id(), p.platform);
        }
    }

    #[test]
    fn find_respects_the_platform() {
        let all = bundled();
        assert!(find(&all, "ext.vst3.dexed", "win32-x64").is_some());
        assert!(find(&all, "ext.vst3.dexed", "plan9-mips").is_none());
        assert!(find(&all, "ext.vst3.not-a-plugin", "win32-x64").is_none());
        assert_eq!(platforms_of(&all, "ext.vst3.dexed"), vec!["win32-x64".to_string()]);
    }

    #[test]
    fn install_name_drops_archive_folders() {
        let all = bundled();
        let monique = find(&all, "ext.vst3.moniquemonosynth", "win32-x64").unwrap();
        assert_eq!(monique.install_name(), "MoniqueMonosynth.vst3");
    }

    #[test]
    fn the_current_platform_has_the_node_spelling() {
        let p = current_platform();
        assert!(p.contains('-'));
        assert!(!p.contains("windows") && !p.contains("x86_64"));
    }

    #[test]
    fn a_broken_registry_is_an_error_not_a_panic() {
        assert!(parse("{ not json").is_err());
        assert!(parse(r#"{"plugins":[{"name":"x"}]}"#).is_err());
    }
}
