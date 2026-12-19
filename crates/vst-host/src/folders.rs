//! Extra folders to search for plugins, chosen by the user and kept in one small text file per
//! user (one path per line), so the app, the command-line tool and the MCP server all see the
//! same plugins.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "plugin-folders.txt";

/// The folder with Ghostnote's per-user settings. `GHOSTNOTE_CONFIG_DIR` overrides it.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = env::var_os("GHOSTNOTE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    #[cfg(target_os = "windows")]
    {
        env::var_os("APPDATA").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("Ghostnote"))
    }
    #[cfg(target_os = "macos")]
    {
        env::var_os("HOME").filter(|d| !d.is_empty()).map(|h| PathBuf::from(h).join("Library/Application Support/Ghostnote"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").filter(|d| !d.is_empty()).map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("ghostnote"))
    }
}

fn config_file() -> Option<PathBuf> {
    config_dir().map(|d| d.join(FILE))
}

/// The folders the user added. Empty when there are none or the file cannot be read.
pub fn saved_dirs() -> Vec<PathBuf> {
    config_file().map(|f| read_dirs(&f)).unwrap_or_default()
}

/// Saves the folder list, replacing the old one.
pub fn save_dirs(dirs: &[PathBuf]) -> io::Result<()> {
    let file = config_file().ok_or_else(|| io::Error::other("this computer has no per-user settings folder"))?;
    write_dirs(&file, dirs)
}

pub(crate) fn read_dirs(file: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(file) else { return Vec::new() };
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let p = PathBuf::from(line);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

pub(crate) fn write_dirs(file: &Path, dirs: &[PathBuf]) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = String::from("# Folders Ghostnote searches for VST2 and VST3 plugins, one per line.\n");
    for d in dirs {
        text.push_str(&d.to_string_lossy());
        text.push('\n');
    }
    // Write beside the file and rename, so a crash never leaves half a list.
    let tmp = file.with_extension("txt.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = env::temp_dir().join(format!("ghostnote-folders-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_list_round_trips_and_ignores_comments_blanks_and_repeats() {
        let d = scratch("rt");
        let file = d.join("nested").join(FILE);
        write_dirs(&file, &[PathBuf::from("D:/Plugins/VST"), PathBuf::from("/opt/my plugins")]).unwrap();
        assert_eq!(read_dirs(&file), vec![PathBuf::from("D:/Plugins/VST"), PathBuf::from("/opt/my plugins")]);

        fs::write(&file, "# note\n\n  D:/a  \nD:/a\nD:/b\n").unwrap();
        assert_eq!(read_dirs(&file), vec![PathBuf::from("D:/a"), PathBuf::from("D:/b")]);
        assert!(read_dirs(&d.join("missing.txt")).is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn scanning_an_added_folder_finds_plugins_in_subfolders() {
        let d = scratch("scan");
        let vendor = d.join("Some Vendor").join("synths");
        fs::create_dir_all(&vendor).unwrap();
        // A single-file .vst3 counts as a plugin; a folder without a binary does not.
        fs::write(vendor.join("Found Me.vst3"), b"x").unwrap();
        fs::create_dir_all(d.join("Leftover.vst3")).unwrap();

        let found = crate::scan_dir(&d);
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["Found Me"]);

        let nowhere = d.join("plugins-dir-that-does-not-exist");
        let all = crate::scan_all_in(&nowhere, &[d.clone()]);
        assert!(all.iter().any(|f| f.name == "Found Me"), "{all:?}");
        let _ = fs::remove_dir_all(&d);
    }
}
