//! The `.gitignore` and `.gitattributes` Ghostnote writes into every project.

use std::fs;
use std::path::Path;

use crate::error::{Result, io_at};

pub const GITIGNORE: &str = "\
# Ghostnote
.ghostnote/
exports/
*.autosave
*.tmp

# Plugin binaries are resolved from ghostnote.lock, never committed
/plugins/

# OS and editor noise
.DS_Store
Thumbs.db
*.swp
";

pub const GITATTRIBUTES: &str = "\
# Ghostnote
# Project files are text with Unix line endings on every OS, so saving never shows up as a diff.
*.json text eol=lf
*.toml text eol=lf
*.lock text eol=lf
*.gnote text eol=lf

# Audio goes to Git LFS. Without git-lfs installed, Git simply stores these as normal files.
*.wav filter=lfs diff=lfs merge=lfs -text
*.flac filter=lfs diff=lfs merge=lfs -text
*.aiff filter=lfs diff=lfs merge=lfs -text
*.aif filter=lfs diff=lfs merge=lfs -text
*.mp3 filter=lfs diff=lfs merge=lfs -text
";

/// Writes `.gitignore` and `.gitattributes` if they are missing. An existing `.gitignore` is never
/// replaced; if it does not already ignore `.ghostnote/` the essential lines are appended.
/// An existing `.gitattributes` is left exactly as it is.
/// Returns the names of the files that were created or changed.
pub fn ensure_defaults(dir: &Path) -> Result<Vec<&'static str>> {
    let mut changed = Vec::new();

    let ignore = dir.join(".gitignore");
    match fs::read_to_string(&ignore) {
        Ok(existing) => {
            if !ignores_cache_dir(&existing) {
                let mut text = existing;
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str("\n# Ghostnote\n.ghostnote/\nexports/\n/plugins/\n");
                fs::write(&ignore, text).map_err(io_at(&ignore))?;
                changed.push(".gitignore");
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::write(&ignore, GITIGNORE).map_err(io_at(&ignore))?;
            changed.push(".gitignore");
        }
        Err(e) => return Err(io_at(&ignore)(e)),
    }

    let attrs = dir.join(".gitattributes");
    if !attrs.exists() {
        fs::write(&attrs, GITATTRIBUTES).map_err(io_at(&attrs))?;
        changed.push(".gitattributes");
    }
    Ok(changed)
}

fn ignores_cache_dir(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .any(|l| matches!(l, ".ghostnote" | ".ghostnote/" | "/.ghostnote" | "/.ghostnote/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_both_files_in_an_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        let changed = ensure_defaults(dir.path()).unwrap();
        assert_eq!(changed, [".gitignore", ".gitattributes"]);
        let ignore = fs::read_to_string(dir.path().join(".gitignore")).unwrap();
        assert!(ignore.contains(".ghostnote/") && ignore.contains("/plugins/"));
        let attrs = fs::read_to_string(dir.path().join(".gitattributes")).unwrap();
        assert!(attrs.contains("*.wav filter=lfs") && attrs.contains("eol=lf"));
        // Second call changes nothing.
        assert!(ensure_defaults(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn never_replaces_the_users_own_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "mine\n.ghostnote/\n").unwrap();
        fs::write(dir.path().join(".gitattributes"), "*.txt text\n").unwrap();
        assert!(ensure_defaults(dir.path()).unwrap().is_empty());
        assert_eq!(fs::read_to_string(dir.path().join(".gitignore")).unwrap(), "mine\n.ghostnote/\n");
        assert_eq!(fs::read_to_string(dir.path().join(".gitattributes")).unwrap(), "*.txt text\n");
    }

    #[test]
    fn appends_the_cache_dir_to_an_existing_ignore_that_lacks_it() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "mine").unwrap();
        assert!(ensure_defaults(dir.path()).unwrap().contains(&".gitignore"));
        let text = fs::read_to_string(dir.path().join(".gitignore")).unwrap();
        assert!(text.starts_with("mine\n") && text.contains("\n.ghostnote/\n"), "{text}");
    }
}
