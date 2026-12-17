//! The `.gnote` file in every project folder: something to double-click.
//!
//! A project is a folder (see `docs/GIT_NATIVE.md`), and a folder cannot be opened by an operating
//! system with a double-click. So every project also holds a small `<folder name>.gnote` file;
//! Ghostnote registers the extension, and opening the file opens the folder it sits in. The file
//! carries no project data: the manifest, channels and the rest stay where they are.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{ProjectError, Result, io_at};
use crate::files::MANIFEST;

/// File extension of the launcher, without the dot.
pub const LAUNCHER_EXT: &str = "gnote";

const CONTENT: &str = "\
# Ghostnote project. Double-click this file to open the project in Ghostnote.
# The project is the folder this file sits in (see ghostnote.toml); this file holds no music.
format = 1
";

/// True for a path that names a launcher (`Song.gnote`).
pub fn is_launcher(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(LAUNCHER_EXT))
}

/// Creates `<folder name>.gnote` unless the folder already holds a `.gnote` file, whatever its
/// name. An existing file is never touched, so a launcher someone renamed stays as it is.
/// Returns the file name when one was created.
pub fn ensure_launcher(dir: &Path) -> Result<Option<String>> {
    if let Ok(entries) = fs::read_dir(dir) {
        if entries.flatten().any(|e| is_launcher(&e.path()) && e.path().is_file()) {
            return Ok(None);
        }
    }
    let name = format!("{}.{LAUNCHER_EXT}", launcher_stem(dir));
    let path = dir.join(&name);
    fs::write(&path, CONTENT).map_err(io_at(&path))?;
    Ok(Some(name))
}

/// A file-system-safe name taken from the folder's name.
fn launcher_stem(dir: &Path) -> String {
    let raw = dir
        .canonicalize()
        .ok()
        .as_deref()
        .and_then(Path::file_name)
        .or_else(|| dir.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let clean: String = raw
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_end_matches('.').to_string();
    if clean.is_empty() { "project".into() } else { clean }
}

/// The project folder for whatever a person opened: the folder itself, a `.gnote` launcher inside
/// it, or its `ghostnote.toml`.
pub fn project_dir_for(path: &Path) -> Result<PathBuf> {
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else if path.is_file() && (is_launcher(path) || path.file_name().is_some_and(|n| n == MANIFEST)) {
        match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        }
    } else if path.exists() {
        return Err(ProjectError::Invalid(format!(
            "{} is not a Ghostnote project (open a project folder, a .gnote file or ghostnote.toml)",
            path.display()
        )));
    } else {
        return Err(ProjectError::Invalid(format!("{} does not exist", path.display())));
    };
    if dir.join(MANIFEST).is_file() {
        Ok(dir)
    } else {
        Err(ProjectError::NotAProject(dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_dir() -> tempfile::TempDir {
        let t = tempfile::Builder::new().prefix("My Song ").tempdir().unwrap();
        fs::write(t.path().join(MANIFEST), "[project]\nname = \"x\"\n").unwrap();
        t
    }

    #[test]
    fn a_launcher_named_after_the_folder_is_created_once() {
        let t = project_dir();
        let name = ensure_launcher(t.path()).unwrap().expect("created");
        assert!(name.starts_with("My Song ") && name.ends_with(".gnote"), "{name}");
        let text = fs::read_to_string(t.path().join(&name)).unwrap();
        assert!(text.contains("Double-click") && text.parse::<toml::Table>().is_ok(), "{text}");
        assert_eq!(ensure_launcher(t.path()).unwrap(), None, "the second call does nothing");
    }

    #[test]
    fn a_launcher_someone_renamed_is_left_alone() {
        let t = project_dir();
        fs::write(t.path().join("Our Album.gnote"), "mine").unwrap();
        assert_eq!(ensure_launcher(t.path()).unwrap(), None);
        assert_eq!(fs::read_to_string(t.path().join("Our Album.gnote")).unwrap(), "mine");
        let count = fs::read_dir(t.path()).unwrap().flatten().filter(|e| is_launcher(&e.path())).count();
        assert_eq!(count, 1);
    }

    #[test]
    fn unsafe_folder_names_become_safe_file_names() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("what?");
        fs::create_dir(&dir).unwrap();
        let name = ensure_launcher(&dir).unwrap().unwrap();
        assert_eq!(name, "what_.gnote");
    }

    #[test]
    fn any_of_the_three_paths_finds_the_project() {
        let t = project_dir();
        let launcher = t.path().join(ensure_launcher(t.path()).unwrap().unwrap());
        assert_eq!(project_dir_for(t.path()).unwrap(), t.path());
        assert_eq!(project_dir_for(&launcher).unwrap(), t.path());
        assert_eq!(project_dir_for(&t.path().join(MANIFEST)).unwrap(), t.path());
    }

    #[test]
    fn something_else_is_refused_with_a_clear_message() {
        let t = tempfile::tempdir().unwrap();
        let other = t.path().join("notes.txt");
        fs::write(&other, "hi").unwrap();
        assert!(project_dir_for(&other).unwrap_err().to_string().contains("not a Ghostnote project"));
        assert!(project_dir_for(&t.path().join("gone")).unwrap_err().to_string().contains("does not exist"));
        // A launcher whose folder has no manifest (someone deleted it) is not a project either.
        let lone = t.path().join("Lone.gnote");
        fs::write(&lone, CONTENT).unwrap();
        assert!(matches!(project_dir_for(&lone), Err(ProjectError::NotAProject(_))));
        assert!(matches!(project_dir_for(t.path()), Err(ProjectError::NotAProject(_))));
    }

    #[test]
    fn the_extension_check_ignores_case() {
        assert!(is_launcher(Path::new("A.GNOTE")) && is_launcher(Path::new("a.gnote")));
        assert!(!is_launcher(Path::new("a.gnote.bak")) && !is_launcher(Path::new("gnote")));
    }
}
