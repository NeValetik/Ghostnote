mod common;

use std::fs;

use engine::Project;
use ghostnote_project::git::{self, FileStatus, GitError, Repo};
use ghostnote_project::{load, save};

fn setup() {
    common::isolate_git_config();
    common::require_git();
}

/// Saves a starter project into a fresh repository with one commit.
fn committed_project() -> (tempfile::TempDir, Project, Repo) {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    let repo = Repo::init(dir.path()).unwrap();
    repo.stage_all().unwrap();
    repo.commit("init: starter beat").unwrap();
    (dir, p, repo)
}

#[test]
fn git_is_installed_and_new_enough() {
    setup();
    let v = git::require().unwrap();
    assert!(v.meets_minimum());
    let c = git::check();
    assert!(c.installed && c.meets_minimum && c.version.is_some());
    assert!(!c.help.commands.is_empty());
}

#[test]
fn a_new_repository_starts_on_main_with_no_history() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    assert!(!Repo::is_repo(dir.path()));
    let repo = Repo::init(dir.path()).unwrap();
    assert!(Repo::is_repo(dir.path()));
    assert_eq!(repo.current_branch().as_deref(), Some("main"));
    assert_eq!(repo.branches().unwrap(), ["main"]);
    assert!(!repo.has_commits());
    assert!(repo.log(10).unwrap().is_empty());
    let st = repo.status().unwrap();
    assert_eq!(st.branch.as_deref(), Some("main"));
    assert!(!st.has_commits && st.files.is_empty());
}

#[test]
fn a_folder_inside_someone_elses_repository_is_not_a_repository() {
    setup();
    let outer = tempfile::tempdir().unwrap();
    Repo::init(outer.path()).unwrap();
    let inner = outer.path().join("my-song");
    fs::create_dir(&inner).unwrap();
    assert!(!Repo::is_repo(&inner));
    assert!(matches!(Repo::open(&inner), Err(GitError::NotARepo(_))));
}

#[test]
fn a_saved_project_shows_up_as_untracked_files_then_commits_cleanly() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    let repo = Repo::init(dir.path()).unwrap();

    let st = repo.status().unwrap();
    assert!(st.files.iter().all(|f| f.status == FileStatus::Untracked && !f.staged));
    let paths: Vec<&str> = st.files.iter().map(|f| f.path.as_str()).collect();
    for want in ["ghostnote.toml", "ghostnote.lock", "mixer.json", "arrangement.json", ".gitignore", ".gitattributes", "channels/001-kick.json", "patterns/01-pattern-1.json"] {
        assert!(paths.contains(&want), "{want} missing from {paths:?}");
    }

    // Nothing staged yet.
    assert!(matches!(repo.commit("nope"), Err(GitError::NothingStaged)));
    assert!(matches!(repo.commit("   "), Err(GitError::EmptyMessage)));

    repo.stage_all().unwrap();
    assert!(repo.status().unwrap().files.iter().all(|f| f.staged && f.status == FileStatus::Added));
    let hash = repo.commit("init: starter beat").unwrap();
    assert!(hash.len() >= 4);
    assert!(repo.status().unwrap().files.is_empty(), "a committed project is clean");
    let log = repo.log(10).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].message.as_str(), log[0].short.as_str()), ("init: starter beat", hash.as_str()));
    assert!(log[0].timestamp > 1_600_000_000);
}

#[test]
fn saving_an_unchanged_project_leaves_git_clean() {
    setup();
    let (dir, mut p, repo) = committed_project();
    save(&mut p, dir.path()).unwrap();
    assert!(repo.status().unwrap().files.is_empty(), "{:?}", repo.status().unwrap().files);

    // Even after a full load and save.
    let (mut loaded, _) = load(dir.path()).unwrap();
    save(&mut loaded, dir.path()).unwrap();
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn moving_a_snare_hit_is_a_one_file_diff() {
    setup();
    let (dir, mut p, repo) = committed_project();
    p.patterns[0].track_mut(2).unwrap().steps[4].active = false;
    p.patterns[0].track_mut(2).unwrap().steps[5].active = true;
    save(&mut p, dir.path()).unwrap();

    let st = repo.status().unwrap();
    assert_eq!(st.files.len(), 1, "{:?}", st.files);
    assert_eq!((st.files[0].path.as_str(), st.files[0].status, st.files[0].staged), ("patterns/01-pattern-1.json", FileStatus::Modified, false));

    // The textual diff mentions step 4 going away and step 5 appearing, and nothing else.
    let diff = std::process::Command::new("git").arg("-C").arg(dir.path()).args(["diff", "--unified=0"]).output().unwrap();
    let diff = String::from_utf8_lossy(&diff.stdout);
    let changed: Vec<&str> = diff.lines().filter(|l| (l.starts_with('+') || l.starts_with('-')) && !l.starts_with("+++") && !l.starts_with("---")).collect();
    assert!(changed.len() <= 4, "expected a tiny diff, got {changed:?}");
    assert!(changed.iter().any(|l| l.contains("\"step\": 4")) && changed.iter().any(|l| l.contains("\"step\": 5")), "{changed:?}");
}

#[test]
fn stage_unstage_discard() {
    setup();
    let (dir, mut p, repo) = committed_project();
    p.bpm = 140.0;
    p.channels[0].volume = 0.5;
    save(&mut p, dir.path()).unwrap();
    let before: Vec<String> = repo.status().unwrap().files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(before.len(), 2, "{before:?}");

    repo.stage("ghostnote.toml").unwrap();
    let st = repo.status().unwrap();
    assert!(st.files.iter().any(|f| f.path == "ghostnote.toml" && f.staged));
    assert!(st.files.iter().any(|f| f.path == "channels/001-kick.json" && !f.staged));

    repo.unstage("ghostnote.toml").unwrap();
    assert!(repo.status().unwrap().files.iter().all(|f| !f.staged));

    repo.discard("channels/001-kick.json").unwrap();
    let (loaded, _) = load(dir.path()).unwrap();
    assert_eq!(loaded.channels[0].volume, 0.95, "discard brings the file back");
    assert_eq!(loaded.bpm, 140.0, "...but only that file");

    repo.discard_all().unwrap();
    assert!(repo.status().unwrap().files.is_empty());
    assert_eq!(load(dir.path()).unwrap().0.bpm, 122.0);
}

#[test]
fn discarding_an_untracked_file_deletes_it_and_unstaging_works_before_the_first_commit() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    let repo = Repo::init(dir.path()).unwrap();
    repo.stage_all().unwrap();
    repo.unstage_all().unwrap();
    assert!(repo.status().unwrap().files.iter().all(|f| !f.staged && f.status == FileStatus::Untracked));
    repo.unstage("mixer.json").unwrap(); // not staged: harmless

    fs::write(dir.path().join("scratch.json"), "{}").unwrap();
    repo.discard("scratch.json").unwrap();
    assert!(!dir.path().join("scratch.json").exists());
}

#[test]
fn paths_outside_the_project_are_refused() {
    setup();
    let (_dir, _p, repo) = committed_project();
    assert!(matches!(repo.stage("../evil"), Err(GitError::Invalid(_))));
    assert!(matches!(repo.discard("/etc/passwd"), Err(GitError::Invalid(_))));
    assert!(matches!(repo.restore_version("--hard"), Err(GitError::Invalid(_))));
}

#[test]
fn the_ghostnote_cache_and_exports_stay_out_of_git() {
    setup();
    let (dir, _p, repo) = committed_project();
    fs::create_dir_all(dir.path().join(".ghostnote/peaks")).unwrap();
    fs::write(dir.path().join(".ghostnote/peaks/a.bin"), "x").unwrap();
    fs::create_dir_all(dir.path().join("exports")).unwrap();
    fs::write(dir.path().join("exports/mix.wav"), "x").unwrap();
    fs::create_dir_all(dir.path().join("plugins")).unwrap();
    fs::write(dir.path().join("plugins/Dexed.vst3"), "x").unwrap();
    fs::write(dir.path().join("song.autosave"), "x").unwrap();
    assert!(repo.status().unwrap().files.is_empty(), "{:?}", repo.status().unwrap().files);
}

#[test]
fn project_files_get_unix_line_endings_whatever_the_os_setting() {
    setup();
    let (dir, _p, _repo) = committed_project();
    let out = std::process::Command::new("git").arg("-C").arg(dir.path()).args(["check-attr", "eol", "ghostnote.toml", "patterns/01-pattern-1.json"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.matches("eol: lf").count(), 2, "{text}");
    let out = std::process::Command::new("git").arg("-C").arg(dir.path()).args(["check-attr", "filter", "samples/kick.wav"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("filter: lfs"));
}

#[test]
fn branches_are_song_variations() {
    setup();
    let (dir, mut p, repo) = committed_project();
    assert_eq!(repo.create_branch("  half time chorus ").unwrap(), "half-time-chorus");
    assert_eq!(repo.current_branch().as_deref(), Some("half-time-chorus"));
    assert_eq!(repo.branches().unwrap(), ["half-time-chorus", "main"]);
    assert!(matches!(repo.create_branch("main"), Err(GitError::Invalid(_))), "duplicate");
    assert!(matches!(repo.create_branch("bad..name"), Err(GitError::Invalid(_))));
    assert!(matches!(repo.create_branch(""), Err(GitError::Invalid(_))));
    assert!(matches!(repo.switch_branch("nope"), Err(GitError::Invalid(_))));

    // Make the chorus half-time on this branch.
    p.bpm = 61.0;
    save(&mut p, dir.path()).unwrap();
    repo.stage_all().unwrap();
    repo.commit("mix: half-time chorus").unwrap();
    assert_eq!(load(dir.path()).unwrap().0.bpm, 61.0);

    // Switching back brings the original back, on disk, and loads as the original.
    repo.switch_branch("main").unwrap();
    assert_eq!(load(dir.path()).unwrap().0.bpm, 122.0);
    repo.switch_branch("half-time-chorus").unwrap();
    assert_eq!(load(dir.path()).unwrap().0.bpm, 61.0);
    assert_eq!(repo.log(10).unwrap().len(), 2);
}

#[test]
fn creating_a_branch_before_the_first_commit_works() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let repo = Repo::init(dir.path()).unwrap();
    assert_eq!(repo.create_branch("ideas").unwrap(), "ideas");
    assert_eq!(repo.current_branch().as_deref(), Some("ideas"));
    assert_eq!(repo.status().unwrap().branch.as_deref(), Some("ideas"));
}

#[test]
fn restoring_a_version_rewinds_files_without_rewriting_history() {
    setup();
    let (dir, mut p, repo) = committed_project();
    let first = repo.log(1).unwrap()[0].hash.clone();

    // A second checkpoint changes the tempo and adds a channel.
    p.bpm = 99.0;
    let id = p.alloc_channel_id();
    let mut extra = p.channels[0].clone();
    extra.id = id;
    extra.name = "Extra".into();
    p.channels.push(extra);
    save(&mut p, dir.path()).unwrap();
    repo.stage_all().unwrap();
    repo.commit("feat: extra channel").unwrap();
    assert_eq!(load(dir.path()).unwrap().0.channels.len(), 7);

    repo.restore_version(&first).unwrap();
    let (restored, _) = load(dir.path()).unwrap();
    assert_eq!(restored.bpm, 122.0);
    assert_eq!(restored.channels.len(), 6, "a file added later is removed again");
    assert_eq!(repo.log(10).unwrap().len(), 2, "history is untouched");
    assert!(!repo.status().unwrap().files.is_empty(), "the restore is an uncommitted change you can checkpoint");

    repo.stage_all().unwrap();
    repo.commit("restore: back to the starter beat").unwrap();
    assert_eq!(repo.log(10).unwrap().len(), 3);
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn a_commit_works_without_a_configured_git_identity() {
    setup(); // isolate_git_config() hides the developer's name and email
    let (_dir, _p, repo) = committed_project();
    let log = repo.log(1).unwrap();
    assert_eq!(log[0].author, "Ghostnote user");
}

#[test]
fn a_configured_identity_is_respected() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    let repo = Repo::init(dir.path()).unwrap();
    for args in [["config", "user.name", "Ada Lovelace"], ["config", "user.email", "ada@example.com"]] {
        assert!(std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).status().unwrap().success());
    }
    repo.stage_all().unwrap();
    repo.commit("init").unwrap();
    assert_eq!(repo.log(1).unwrap()[0].author, "Ada Lovelace");
}

#[test]
fn opening_a_folder_that_is_not_a_repository_is_a_clear_error() {
    setup();
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(Repo::open(dir.path()), Err(GitError::NotARepo(_))));
}
