//! macOS plugins are folders (`Dexed.vst3`, `Dexed.vst`) with the program file inside.

use std::path::{Path, PathBuf};

use libloading::Library;
use objc2_core_foundation::{CFBundle, CFRetained, CFURL};

fn open(path: &Path) -> Option<CFRetained<CFBundle>> {
    CFBundle::new(None, Some(&*CFURL::from_directory_path(path)?))
}

/// The program file of a bundle. It is usually called like the bundle; one that was renamed says
/// in its `Info.plist` what to look for.
pub fn binary_path(path: &Path) -> PathBuf {
    let named = path.join("Contents/MacOS").join(path.file_stem().unwrap_or_default());
    if named.is_file() {
        return named;
    }
    open(path).and_then(|b| b.executable_url()?.to_file_path()).unwrap_or(named)
}

/// Tells a VST3 plugin which bundle it was loaded from. It finds its pictures and fonts through that.
pub fn enter(path: &Path, lib: &Library) -> Result<(), String> {
    // A single file, not a bundle: there is nothing to tell.
    let Some(bundle) = path.is_dir().then(|| open(path)).flatten() else { return Ok(()) };
    unsafe {
        bundle.load_executable();
        if let Ok(entry) = lib.get::<unsafe extern "C" fn(*const CFBundle) -> bool>(b"bundleEntry\0") {
            if !entry(&*bundle) {
                return Err("The plugin failed to start".into());
            }
        }
    }
    // The plugin may keep the pointer, and stays loaded as long as the app runs.
    std::mem::forget(bundle);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renamed_bundle_is_still_found() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("My Synth (old).vst3");
        let programs = bundle.join("Contents/MacOS");
        std::fs::create_dir_all(&programs).unwrap();
        std::fs::write(programs.join("Synth"), b"").unwrap();
        assert!(!binary_path(&bundle).is_file());
        std::fs::write(
            bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Synth</string>
<key>CFBundlePackageType</key><string>BNDL</string>
</dict></plist>"#,
        )
        .unwrap();
        // Bundles are remembered by their path, so look at a copy.
        let copy = dir.path().join("Another name.vst3");
        std::fs::rename(&bundle, &copy).unwrap();
        assert!(binary_path(&copy).ends_with("Contents/MacOS/Synth"));
        assert!(binary_path(&copy).is_file());
    }
}
