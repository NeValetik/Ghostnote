//! What happens on a machine without Git, or with a Git that is too old.
//!
//! This file is its own test binary because it changes `PATH` for the whole process.

use ghostnote_project::git::{self, GitError, Repo};

#[test]
fn without_git_everything_says_so_and_offers_help() {
    let empty = tempfile::tempdir().unwrap();
    // SAFETY: this binary has a single test, so nothing else reads the environment concurrently.
    unsafe { std::env::set_var("PATH", empty.path()) };

    assert!(matches!(git::detect(), Err(GitError::NotInstalled)));
    assert!(matches!(git::require(), Err(GitError::NotInstalled)));
    assert!(!git::lfs_installed());

    let check = git::check();
    assert!(!check.installed && !check.meets_minimum && check.version.is_none());
    assert_eq!(check.minimum, "2.23");
    assert!(check.help.download_url.starts_with("https://git-scm.com/download/"));
    assert!(!check.help.commands.is_empty());

    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(Repo::init(dir.path()), Err(GitError::NotInstalled)));
    assert!(!Repo::is_repo(dir.path()));
    assert_eq!(GitError::NotInstalled.to_string(), "Git is not installed (or is not on your PATH)");

    #[cfg(unix)]
    too_old_git(empty.path());
}

#[cfg(unix)]
fn too_old_git(bin: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let fake = bin.join("git");
    std::fs::write(&fake, "#!/bin/sh\necho 'git version 2.20.1'\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let v = git::detect().unwrap();
    assert_eq!((v.major, v.minor), (2, 20));
    match git::require() {
        Err(GitError::TooOld { found }) => assert_eq!(found, "2.20.1"),
        other => panic!("{other:?}"),
    }
    let check = git::check();
    assert!(check.installed && !check.meets_minimum);
    assert_eq!(check.version.as_deref(), Some("2.20.1"));
}
