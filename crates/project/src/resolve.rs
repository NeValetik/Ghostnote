//! Works out, for every plugin a project asks for, whether it is installed, can be downloaded,
//! or has to be installed by hand. Nothing here touches the network; see [`crate::install`].

use std::path::Path;

use serde::Serialize;

use crate::error::Result;
use crate::files::{EXTERNAL_PLUGIN_PREFIX, LockedPlugin};
use crate::folder::{read_lockfile, read_manifest};
use crate::registry::{self, RegistryPlugin};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Already available on this machine.
    Installed,
    /// Ghostnote can fetch it, and the download is pinned by a SHA-256.
    Downloadable,
    /// Has to be installed by hand (paid or closed plugins, or no build for this system).
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PluginNeed {
    pub id: String,
    pub name: String,
    /// `"vst3"`, `"vst2"`, or `None` for built-in and DSPF plugins.
    pub kind: Option<String>,
    pub status: Status,
    /// `"registry"`, `"url"` or `"manual"`: where a download would come from.
    pub origin: String,
    /// Version Ghostnote would install.
    pub version: Option<String>,
    /// A web page about the plugin. Shown as text; never opened automatically.
    pub link: Option<String>,
    /// Why it cannot be downloaded, or what differs from the project's lock file.
    pub note: Option<String>,
}

/// What [`crate::install`] needs to fetch one plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub id: String,
    pub name: String,
    pub format: String,
    pub version: Option<String>,
    pub url: String,
    pub sha256: String,
    /// Path inside the archive, or `None` when the download is the plugin file itself.
    pub extract: Option<String>,
    /// File or folder name to create in `plugins/<format>/`.
    pub install_name: String,
}

/// Plugins in the manifest that `installed` does not report, plus the ones it does, in id order.
pub fn plan(dir: &Path, installed: &dyn Fn(&str) -> bool, platform: &str) -> Result<Vec<PluginNeed>> {
    let manifest = read_manifest(dir)?;
    let lock = read_lockfile(dir).unwrap_or_default();
    let known = registry::bundled();
    let mut out = Vec::new();
    for (id, req) in &manifest.plugins {
        let locked = lock.plugins.iter().find(|p| &p.id == id);
        let kind = req.kind.clone().or_else(|| kind_of(id));
        let name = req.name.clone().or_else(|| locked.and_then(|l| l.name.clone())).unwrap_or_else(|| id.clone());
        let link = req.source.clone().filter(|s| is_web_link(s));
        let mut need = PluginNeed {
            id: id.clone(),
            name,
            kind,
            status: Status::Installed,
            origin: "manual".into(),
            version: locked.and_then(|l| l.version.clone()),
            link,
            note: None,
        };
        if installed(id) {
            out.push(need);
            continue;
        }
        match find_download(id, locked, &known, platform) {
            Found::Download(d) => {
                need.status = Status::Downloadable;
                need.origin = if d.extract.is_some() && locked.is_some_and(|l| l.source == "url") { "url" } else { "registry" }.into();
                if let (Some(want), Some(have)) = (locked.and_then(|l| l.version.as_ref()), &d.version) {
                    if want != have {
                        need.note = Some(format!("The project was saved with {want}; Ghostnote will install {have}."));
                    }
                }
                need.version = d.version.clone();
                if need.link.is_none() {
                    need.link = known.iter().find(|p| &p.id() == id).map(|p| p.source.clone()).filter(|s| is_web_link(s));
                }
            }
            Found::NoBuild(why) => {
                need.status = Status::Manual;
                need.note = Some(why);
                if need.link.is_none() {
                    need.link = known.iter().find(|p| &p.id() == id).map(|p| p.source.clone()).filter(|s| is_web_link(s));
                }
            }
            Found::Unknown => {
                need.status = Status::Manual;
                need.note = Some(if id.starts_with(EXTERNAL_PLUGIN_PREFIX) {
                    "Not in the Ghostnote registry. Install it yourself, then reopen the project.".into()
                } else {
                    "This plugin is not installed. Put it in the plugins folder, then reopen the project.".into()
                });
            }
        }
        out.push(need);
    }
    Ok(out)
}

/// Every plugin in the bundled registry, one entry each, for a window where the user picks free
/// plugins to install. Same shape as [`plan`], so the interface can show both the same way.
pub fn catalog(installed: &dyn Fn(&str) -> bool, platform: &str) -> Vec<PluginNeed> {
    let known = registry::bundled();
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for p in &known {
        let id = p.id();
        if seen.contains(&id) {
            continue;
        }
        seen.push(id.clone());
        let here = registry::find(&known, &id, platform);
        let shown = here.unwrap_or(p);
        let status = if installed(&id) {
            Status::Installed
        } else if here.is_some() {
            Status::Downloadable
        } else {
            Status::Manual
        };
        let note = if status == Status::Manual {
            Some(format!("No download for {platform} yet (available for {}). Install it yourself.", registry::platforms_of(&known, &id).join(", ")))
        } else {
            let parts: Vec<&str> = [shown.kind.as_str(), shown.license.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
            (!parts.is_empty()).then(|| parts.join(" · "))
        };
        out.push(PluginNeed {
            id,
            name: shown.name.clone(),
            kind: Some(shown.format.clone()),
            status,
            origin: "registry".into(),
            version: Some(shown.version.clone()),
            link: (!shown.source.is_empty()).then(|| shown.source.clone()),
            note,
        });
    }
    out
}

/// The registry's download for a plugin id on this platform, without any project.
pub fn registry_download(id: &str, platform: &str) -> Option<Download> {
    match find_download(id, None, &registry::bundled(), platform) {
        Found::Download(d) => Some(d),
        _ => None,
    }
}

/// The download for one plugin id, or `None` when it is not downloadable.
pub fn download_for(dir: &Path, id: &str, platform: &str) -> Result<Option<Download>> {
    let lock = read_lockfile(dir).unwrap_or_default();
    let known = registry::bundled();
    Ok(match find_download(id, lock.plugins.iter().find(|p| p.id == id), &known, platform) {
        Found::Download(d) => Some(d),
        _ => None,
    })
}

enum Found {
    Download(Download),
    /// The registry knows the plugin, but not for this system.
    NoBuild(String),
    Unknown,
}

fn find_download(id: &str, locked: Option<&LockedPlugin>, known: &[RegistryPlugin], platform: &str) -> Found {
    // A direct, hash-pinned download written in the lock file beats the registry.
    if let Some(l) = locked.filter(|l| l.source == "url") {
        if let (Some(url), Some(sha), Some(format)) = (&l.url, &l.sha256, kind_of(id)) {
            if download_url_is_allowed(url) && is_sha256(sha) && l.platforms.iter().all(|p| p == platform) {
                let extract = l.extract.clone();
                let extract_ok = extract.as_deref().is_none_or(safe_archive_path);
                let install_name = extract
                    .as_deref()
                    .and_then(|e| e.rsplit(['/', '\\']).next())
                    .map(str::to_owned)
                    .unwrap_or_else(|| file_name_of_url(url).unwrap_or_else(|| format!("{}.{format}", id.rsplit('.').next().unwrap_or("plugin"))));
                if extract_ok && is_plain_file_name(&install_name) {
                    return Found::Download(Download {
                        id: id.into(),
                        name: l.name.clone().unwrap_or_else(|| id.into()),
                        format,
                        version: l.version.clone(),
                        url: url.clone(),
                        sha256: sha.to_lowercase(),
                        extract,
                        install_name,
                    });
                }
            }
        }
    }
    if let Some(p) = registry::find(known, id, platform) {
        return Found::Download(Download {
            id: id.into(),
            name: p.name.clone(),
            format: p.format.clone(),
            version: Some(p.version.clone()),
            url: p.url.clone(),
            sha256: p.sha256.to_lowercase(),
            extract: Some(p.extract.clone()),
            install_name: p.install_name().to_owned(),
        });
    }
    let on = registry::platforms_of(known, id);
    if !on.is_empty() {
        return Found::NoBuild(format!("No download for {platform} yet (available for {}). Install it yourself.", on.join(", ")));
    }
    Found::Unknown
}

fn kind_of(id: &str) -> Option<String> {
    if id.starts_with("ext.vst3.") {
        Some("vst3".into())
    } else if id.starts_with("ext.vst2.") {
        Some("vst2".into())
    } else {
        None
    }
}

fn is_web_link(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Downloads must use https. Plain http is accepted only for this computer (used by tests).
pub fn download_url_is_allowed(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    ["http://127.0.0.1:", "http://127.0.0.1/", "http://localhost:", "http://localhost/"].iter().any(|p| url.starts_with(p))
}

/// A path inside an archive that cannot climb out of the folder it is unpacked into.
pub(crate) fn safe_archive_path(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with(['/', '\\'])
        && !p.contains(':')
        && p.split(['/', '\\']).all(|part| !part.is_empty() && part != ".." && part != ".")
}

pub(crate) fn is_plain_file_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\\', ':', '\0'])
}

fn file_name_of_url(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let name = path.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod catalog_tests {
    use super::*;

    #[test]
    fn every_registry_plugin_is_listed_once_and_marked() {
        let list = catalog(&|id| id == "ext.vst3.dexed", "win32-x64");
        let ids: Vec<_> = list.iter().map(|n| n.id.as_str()).collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(ids.len(), unique.len(), "one row per plugin");
        assert!(ids.len() >= 10);
        assert_eq!(list.iter().find(|n| n.id == "ext.vst3.dexed").unwrap().status, Status::Installed);
        let surge = list.iter().find(|n| n.id == "ext.vst3.surge-xt").unwrap();
        assert_eq!(surge.status, Status::Downloadable);
        assert!(surge.note.as_deref().unwrap().contains("GPL-3.0"));
        assert_eq!(surge.origin, "registry");
    }

    #[test]
    fn a_system_without_builds_gets_manual_rows_that_say_where_it_exists() {
        let list = catalog(&|_| false, "linux-x64");
        assert!(!list.is_empty());
        assert!(list.iter().all(|n| n.status == Status::Manual));
        assert!(list[0].note.as_deref().unwrap().contains("win32-x64"));
    }

    #[test]
    fn a_registry_download_is_pinned_and_needs_no_project() {
        let d = registry_download("ext.vst3.dexed", "win32-x64").expect("dexed");
        assert_eq!(d.sha256.len(), 64);
        assert!(d.url.starts_with("https://"));
        assert_eq!(d.install_name, "Dexed.vst3");
        assert!(registry_download("ext.vst3.dexed", "linux-x64").is_none());
        assert!(registry_download("ext.vst3.nonexistent", "win32-x64").is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_paths_cannot_escape() {
        assert!(safe_archive_path("Dexed.vst3"));
        assert!(safe_archive_path("pack/VST3/JC303.vst3"));
        for bad in ["", "../x", "a/../b", "/etc/passwd", "\\win", "C:/x", "a//b", "./x"] {
            assert!(!safe_archive_path(bad), "{bad:?} must be refused");
        }
        assert!(is_plain_file_name("Dexed.vst3"));
        assert!(!is_plain_file_name("../Dexed.vst3") && !is_plain_file_name("") && !is_plain_file_name(".."));
    }

    #[test]
    fn plain_http_is_for_this_computer_only() {
        assert!(download_url_is_allowed("https://example.com/a.zip"));
        assert!(download_url_is_allowed("http://127.0.0.1:8080/a.zip"));
        assert!(!download_url_is_allowed("http://example.com/a.zip"));
        assert!(!download_url_is_allowed("http://127.0.0.1.evil.com/a.zip"));
        assert!(!download_url_is_allowed("ftp://example.com/a.zip"));
        assert!(!download_url_is_allowed("file:///etc/passwd"));
    }

    #[test]
    fn url_file_names_ignore_queries() {
        assert_eq!(file_name_of_url("https://x.org/a/b.zip?token=1#top").as_deref(), Some("b.zip"));
        assert_eq!(file_name_of_url("https://x.org/").as_deref(), None);
    }
}
