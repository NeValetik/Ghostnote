#![allow(dead_code)]
//! Shared helpers. Git is a hard requirement of Ghostnote, so the tests insist on it too.

use ghostnote_project::git;

pub fn require_git() {
    match git::detect() {
        Ok(v) if v.meets_minimum() => {}
        Ok(v) => panic!("these tests need Git {}.{} or newer, found {}", git::MIN_GIT_VERSION.0, git::MIN_GIT_VERSION.1, v.raw),
        Err(e) => panic!("these tests need Git installed: {e}. Install it from https://git-scm.com/downloads"),
    }
}

/// Keeps a developer's own Git configuration (hooks, signing, templates) out of the tests.
pub fn isolate_git_config() {
    // SAFETY: set before any test thread spawns a git process, and only ever to the same values.
    unsafe {
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" });
    }
}
