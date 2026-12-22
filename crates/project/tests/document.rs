//! A project as a single `.gnote` file: saving, reopening and the built-in version history.

use std::fs;
use std::path::{Path, PathBuf};

use engine::Project;
use ghostnote_project::document::{Document, FileStatus, is_document};

fn new_doc(dir: &Path) -> (Document, Project, PathBuf) {
    let path = dir.join("Song.gnote");
    let mut project = Project::starter();
    project.name = "Song".into();
    let (doc, _) = Document::create(&path, &mut project, "init").unwrap();
    (doc, project, path)
}

fn commit_all(doc: &Document, message: &str) {
    doc.stage(None).unwrap();
    doc.commit(message).unwrap();
}

#[test]
fn the_whole_project_is_one_file() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    project.bpm = 97.0;
    doc.save(&mut project).unwrap();
    commit_all(&doc, "slower");
    let names: Vec<_> = fs::read_dir(t.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, ["Song.gnote"], "no sidecar files, journals or folders");
    assert!(is_document(&path));
}

#[test]
fn a_fresh_document_has_one_checkpoint_and_no_changes() {
    let t = tempfile::tempdir().unwrap();
    let (doc, _, _) = new_doc(t.path());
    let status = doc.status().unwrap();
    assert_eq!(status.branch, "main");
    assert!(status.has_commits && status.files.is_empty(), "{status:?}");
    assert_eq!(doc.log(10).unwrap().len(), 1);
}

#[test]
fn what_was_saved_is_what_reopens() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    project.bpm = 141.0;
    doc.save(&mut project).unwrap();
    project.bpm = 60.0;
    doc.sync(&mut project).unwrap();
    drop(doc);
    let (_, reopened, report) = Document::open(&path).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(reopened.bpm, 141.0, "sync must not touch the file, save must");
}

#[test]
fn midi_controls_are_saved() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("a.gnote");
    let mut p = Project::starter();
    let on = |channel| engine::AutomationTarget::ChannelVolume { channel };
    let control = |controller, target| engine::MidiControl { controller, channel: 2, target };
    p.midi_controls = vec![control(21, on(p.channels[1].id)), control(7, engine::AutomationTarget::MasterVolume)];
    let kept = p.midi_controls.clone();
    p.midi_controls.push(control(8, on(999)));
    p.normalize();
    assert_eq!(p.midi_controls, kept, "nothing is left of a removed channel");
    Document::create(&path, &mut p, "x").unwrap();
    let (_doc, back, _) = Document::open(&path).unwrap();
    assert_eq!(back.midi_controls, kept);
}

#[test]
fn song_markers_are_saved_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.gnote");
    let mut p = Project::starter();
    let at = |id, bar, name: &str| engine::SongMarker { id, bar, name: name.into() };
    p.markers = vec![at(1, 8.0, "Verse"), at(2, 0.0, "Intro")];
    Document::create(&path, &mut p, "x").unwrap();
    let (_doc, back, _) = Document::open(&path).unwrap();
    assert_eq!(back.markers, vec![at(2, 0.0, "Intro"), at(1, 8.0, "Verse")]);
}

#[test]
fn tempo_and_signature_changes_are_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.gnote");
    let mut p = Project::starter();
    let waltz = engine::Signature { beats: 3, unit: 4 };
    p.time_changes = vec![
        engine::TimeChange { id: 1, bar: 8.0, bpm: Some(90.5), signature: None },
        engine::TimeChange { id: 2, bar: 0.0, bpm: None, signature: Some(waltz) },
    ];
    Document::create(&path, &mut p, "x").unwrap();
    let (_doc, back, _) = Document::open(&path).unwrap();
    assert_eq!(back.time_changes.iter().map(|c| (c.bar, c.bpm, c.signature)).collect::<Vec<_>>(), [(0.0, None, Some(waltz)), (8.0, Some(90.5), None)]);
}

#[test]
fn samples_are_embedded_and_travel_with_the_file() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("kick.wav");
    fs::write(&source, b"pretend audio").unwrap();
    let path = t.path().join("Song.gnote");
    let mut project = Project::starter();
    project.channels[0].sample_path = Some(source.to_string_lossy().into_owned());
    let (doc, _) = Document::create(&path, &mut project, "init").unwrap();
    drop(doc);

    fs::remove_file(&source).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let moved = elsewhere.path().join("Renamed.gnote");
    fs::copy(&path, &moved).unwrap();
    let (_doc, reopened, report) = Document::open(&moved).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(fs::read(reopened.channels[0].sample_path.as_ref().unwrap()).unwrap(), b"pretend audio");
}

#[test]
fn a_sample_no_channel_uses_is_no_longer_part_of_the_project() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("kick.wav");
    fs::write(&source, b"pretend audio").unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    project.channels[0].sample_path = Some(source.to_string_lossy().into_owned());
    doc.save(&mut project).unwrap();
    assert!(doc.status().unwrap().files.iter().any(|f| f.path == "samples/kick.wav"));
    project.channels[0].sample_path = None;
    doc.save(&mut project).unwrap();
    assert!(!doc.status().unwrap().files.iter().any(|f| f.path == "samples/kick.wav"));
}

#[test]
fn stage_unstage_and_commit() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    project.bpm = 100.0;
    doc.sync(&mut project).unwrap();
    let files = doc.status().unwrap().files;
    assert_eq!(files.len(), 1);
    assert_eq!((files[0].path.as_str(), files[0].status, files[0].staged), ("ghostnote.toml", FileStatus::Modified, false));

    doc.stage(Some("ghostnote.toml")).unwrap();
    assert!(doc.status().unwrap().files.iter().all(|f| f.staged));
    doc.unstage(Some("ghostnote.toml")).unwrap();
    assert!(doc.status().unwrap().files.iter().all(|f| !f.staged));
    assert!(doc.commit("nothing").unwrap_err().to_string().contains("nothing staged"));

    commit_all(&doc, "tempo");
    assert!(doc.status().unwrap().files.is_empty());
    let log = doc.log(10).unwrap();
    assert_eq!(log.iter().map(|c| c.message.as_str()).collect::<Vec<_>>(), ["tempo", "init"]);
    assert!(doc.commit("   ").unwrap_err().to_string().contains("message is empty"));
}

#[test]
fn only_staged_files_go_into_a_checkpoint() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    project.bpm = 100.0;
    project.channels[0].volume = 0.1;
    doc.sync(&mut project).unwrap();
    doc.stage(Some("ghostnote.toml")).unwrap();
    doc.commit("tempo only").unwrap();
    let files = doc.status().unwrap().files;
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].path.starts_with("channels/001-") && !files[0].staged);
}

#[test]
fn discard_brings_back_the_last_checkpoint() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    let bpm = project.bpm;
    project.bpm = 180.0;
    doc.save(&mut project).unwrap();
    let (back, _) = doc.discard(None).unwrap();
    assert_eq!(back.bpm, bpm);
    assert_eq!(Document::open(&path).unwrap().1.bpm, bpm);
}

#[test]
fn discarding_a_new_file_removes_it() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let mut extra = project.patterns[0].clone();
    extra.name = "Bridge".into();
    project.patterns.push(extra);
    doc.sync(&mut project).unwrap();
    let added = doc.status().unwrap().files.into_iter().find(|f| f.status == FileStatus::Untracked).unwrap();
    let (back, _) = doc.discard(Some(&added.path)).unwrap();
    assert!(!back.patterns.iter().any(|p| p.name == "Bridge"));
    assert!(doc.status().unwrap().files.is_empty());
}

#[test]
fn restoring_an_older_checkpoint_keeps_history() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let bpm = project.bpm;
    let first = doc.log(10).unwrap()[0].id.clone();
    project.bpm = 150.0;
    doc.save(&mut project).unwrap();
    commit_all(&doc, "faster");

    let (old, _) = doc.restore_version(&first).unwrap();
    assert_eq!(old.bpm, bpm);
    assert_eq!(doc.log(10).unwrap().len(), 2);
    let files = doc.status().unwrap().files;
    assert!(!files.is_empty() && files.iter().all(|f| f.staged), "{files:?}");
    doc.commit("back to the start").unwrap();
    assert_eq!(doc.log(10).unwrap().len(), 3);
}

#[test]
fn restoring_refuses_to_lose_work() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let first = doc.log(10).unwrap()[0].id.clone();
    project.bpm = 150.0;
    doc.save(&mut project).unwrap();
    assert!(doc.restore_version(&first).unwrap_err().to_string().contains("would be lost"));
    assert!(doc.restore_version("nope").unwrap_err().to_string().contains("no version"));
}

#[test]
fn branches_hold_different_versions() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    let bpm = project.bpm;
    assert_eq!(doc.create_branch("half time").unwrap(), "half-time");
    project.bpm = 61.0;
    doc.save(&mut project).unwrap();
    assert!(doc.switch_branch("main").unwrap_err().to_string().contains("would be lost"));
    commit_all(&doc, "half time chorus");

    let (main, _) = doc.switch_branch("main").unwrap();
    assert_eq!(main.bpm, bpm);
    assert_eq!(doc.log(10).unwrap().len(), 1);
    let (idea, _) = doc.switch_branch("half-time").unwrap();
    assert_eq!(idea.bpm, 61.0);
    drop(doc);

    let (reopened, project, _) = Document::open(&path).unwrap();
    assert_eq!(project.bpm, 61.0);
    assert_eq!(reopened.status().unwrap().branch, "half-time");
    assert_eq!(reopened.status().unwrap().branches, ["half-time", "main"]);
}

#[test]
fn branch_names_are_unique_and_must_exist_to_switch() {
    let t = tempfile::tempdir().unwrap();
    let (doc, _, _) = new_doc(t.path());
    assert!(doc.create_branch("main").unwrap_err().to_string().contains("already exists"));
    assert!(doc.create_branch("   ").is_err());
    assert!(doc.switch_branch("ghost").unwrap_err().to_string().contains("no branch named"));
}

#[test]
fn an_unchanged_sample_is_stored_once() {
    let t = tempfile::tempdir().unwrap();
    let source = t.path().join("big.wav");
    fs::write(&source, vec![7u8; 2_000_000]).unwrap();
    let path = t.path().join("Song.gnote");
    let mut project = Project::starter();
    project.channels[0].sample_path = Some(source.to_string_lossy().into_owned());
    let (doc, _) = Document::create(&path, &mut project, "init").unwrap();
    for i in 0..8 {
        project.bpm = 100.0 + i as f32;
        doc.save(&mut project).unwrap();
        commit_all(&doc, "tempo");
    }
    let size = fs::metadata(&path).unwrap().len();
    assert!(size < 3_000_000, "nine checkpoints of a 2 MB sample took {size} bytes");
}

#[test]
fn superseded_saves_do_not_pile_up() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    let count = || -> i64 {
        rusqlite::Connection::open(&path).unwrap().query_row("SELECT count(*) FROM objects", [], |r| r.get(0)).unwrap()
    };
    let before = count();
    for i in 0..30 {
        project.bpm = 100.0 + i as f32;
        doc.save(&mut project).unwrap();
    }
    assert!(count() <= before + 1);
}

#[test]
fn a_copy_keeps_its_history_and_is_independent() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    project.bpm = 100.0;
    doc.save(&mut project).unwrap();
    commit_all(&doc, "tempo");
    let copy = doc.copy_to(&t.path().join("Copy.gnote")).unwrap();
    assert_eq!(copy.log(10).unwrap().len(), 2);
    project.bpm = 77.0;
    copy.save(&mut project).unwrap();
    assert!(doc.status().unwrap().files.is_empty());
}

#[test]
fn things_that_are_not_projects_are_refused_and_left_alone() {
    let t = tempfile::tempdir().unwrap();
    let text = t.path().join("Old.gnote");
    fs::write(&text, "format = 1\n").unwrap();
    assert!(!is_document(&text));
    assert!(Document::open(&text).is_err());
    assert_eq!(fs::read_to_string(&text).unwrap(), "format = 1\n");

    let other = t.path().join("Other.gnote");
    rusqlite::Connection::open(&other).unwrap().execute_batch("CREATE TABLE cats (name TEXT);").unwrap();
    assert!(Document::open(&other).unwrap_err().to_string().contains("not a Ghostnote project"));

    let missing = t.path().join("Missing.gnote");
    assert!(Document::open(&missing).unwrap_err().to_string().contains("does not exist"));
    assert!(!missing.exists());
}

#[test]
fn a_crafted_path_cannot_write_outside_the_working_copy() {
    let t = tempfile::tempdir().unwrap();
    let (doc, _, path) = new_doc(t.path());
    drop(doc);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("UPDATE files SET path = '../escape.toml' WHERE area = 'saved' AND path = 'ghostnote.toml'", []).unwrap();
    drop(conn);
    assert!(Document::open(&path).unwrap_err().to_string().contains("unsafe path"));
}

#[test]
fn a_crafted_sample_path_cannot_read_files_from_this_computer() {
    let t = tempfile::tempdir().unwrap();
    let secret = t.path().join("secret.txt");
    fs::write(&secret, "private").unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    // Point a channel at the file by editing the stored channel, as a hostile file would.
    doc.sync(&mut project).unwrap();
    let channel = fs::read_dir(doc.work_dir().join("channels")).unwrap().next().unwrap().unwrap().path();
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&channel).unwrap()).unwrap();
    json["sample"] = serde_json::json!({ "path": secret.to_string_lossy() });
    fs::write(&channel, serde_json::to_vec(&json).unwrap()).unwrap();
    doc.stage(None).unwrap();
    drop(doc);

    let (_doc, opened, report) = Document::open(&path).unwrap();
    assert!(opened.channels.iter().all(|c| c.sample_path.is_none()));
    assert!(report.warnings.iter().any(|w| w.contains("outside the project")), "{:?}", report.warnings);
}

/// Two versions on main: the starter tempo, then 150 bpm. Returns (first, second).
fn two_versions(doc: &Document, project: &mut Project) -> (String, String) {
    let first = doc.log(10).unwrap()[0].id.clone();
    project.bpm = 150.0;
    doc.sync(project).unwrap();
    let second = doc.save_version("faster").unwrap().unwrap();
    (first, second)
}

#[test]
fn save_version_takes_everything_in_one_step() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    project.bpm = 150.0;
    project.channels[0].volume = 0.1;
    doc.sync(&mut project).unwrap();
    assert!(doc.save_version("faster, quieter kick").unwrap().is_some());
    assert!(doc.status().unwrap().files.is_empty());
    assert_eq!(Document::open(&path).unwrap().1.bpm, 150.0);
    assert_eq!(doc.save_version("again").unwrap(), None, "nothing changed");
    assert_eq!(doc.log(10).unwrap().len(), 2);
    assert!(doc.save_version("  ").unwrap_err().to_string().contains("give the version a name"));
}

#[test]
fn a_version_says_which_files_it_changed() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let (first, second) = two_versions(&doc, &mut project);
    let changed = doc.version_changes(&second).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!((changed[0].path.as_str(), changed[0].status), ("ghostnote.toml", FileStatus::Modified));
    assert!(doc.version_changes(&first).unwrap().iter().all(|f| f.status == FileStatus::Added));
}

#[test]
fn opening_an_old_version_does_not_move_the_branch() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    let bpm = project.bpm;
    let (first, second) = two_versions(&doc, &mut project);

    let (old, _) = doc.open_version(&first).unwrap();
    assert_eq!(old.bpm, bpm);
    let status = doc.status().unwrap();
    assert_eq!(status.viewing.as_deref(), Some(first.as_str()));
    assert!(status.files.is_empty(), "{status:?}");
    assert_eq!(doc.log(10).unwrap().len(), 2, "newer versions are still listed");
    drop(doc);

    let (doc, reopened, _) = Document::open(&path).unwrap();
    assert_eq!(reopened.bpm, bpm);
    assert_eq!(doc.status().unwrap().viewing, Some(first));

    let (latest, _) = doc.switch_branch("main").unwrap();
    assert_eq!(latest.bpm, 150.0);
    assert_eq!(doc.status().unwrap().viewing, None);
    assert_eq!(doc.log(10).unwrap()[0].id, second);
}

#[test]
fn opening_the_newest_version_is_just_the_branch() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let (first, second) = two_versions(&doc, &mut project);
    doc.open_version(&first).unwrap();
    doc.open_version(&second).unwrap();
    assert_eq!(doc.status().unwrap().viewing, None);
}

#[test]
fn opening_a_version_refuses_to_lose_work() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let (first, _) = two_versions(&doc, &mut project);
    project.bpm = 99.0;
    doc.sync(&mut project).unwrap();
    assert!(doc.open_version(&first).unwrap_err().to_string().contains("would be lost"));
}

#[test]
fn an_old_version_is_continued_on_a_branch() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let (first, second) = two_versions(&doc, &mut project);
    let (mut old, _) = doc.open_version(&first).unwrap();
    old.bpm = 70.0;
    doc.sync(&mut old).unwrap();
    assert!(doc.save_version("slow").unwrap_err().to_string().contains("create a branch"));
    doc.stage(None).unwrap();
    assert!(doc.commit("slow").unwrap_err().to_string().contains("create a branch"));
    assert!(doc.switch_branch("main").unwrap_err().to_string().contains("create a branch to keep"));

    doc.create_branch("slow-take").unwrap();
    doc.save_version("slow").unwrap().unwrap();
    let log = doc.log(10).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[1].id, first);
    doc.switch_branch("main").unwrap();
    assert_eq!(doc.log(10).unwrap()[0].id, second, "main did not move");
}

#[test]
fn restoring_from_an_open_old_version_goes_back_to_the_branch() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let (first, _) = two_versions(&doc, &mut project);
    doc.open_version(&first).unwrap();
    doc.restore_version(&first).unwrap();
    assert_eq!(doc.status().unwrap().viewing, None);
    doc.commit("back to the start").unwrap();
    assert_eq!(doc.log(10).unwrap().len(), 3);
}

#[test]
fn an_exported_version_is_a_project_of_its_own() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let bpm = project.bpm;
    let (first, _) = two_versions(&doc, &mut project);
    let out = t.path().join("versions");
    fs::create_dir(&out).unwrap();

    let file = doc.export_version(&first, &out).unwrap();
    assert_eq!(file.file_name().unwrap().to_string_lossy(), format!("Song - init ({}).gnote", &first[..7]));
    let (copy, opened, report) = Document::open(&file).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(opened.bpm, bpm);
    assert_eq!(copy.log(10).unwrap().len(), 1);
    assert!(copy.status().unwrap().files.is_empty());
    assert!(doc.export_version(&first, &out).unwrap_err().to_string().contains("already exists"));
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "no temporary files left behind");
}

#[test]
fn an_exported_version_carries_nothing_newer_and_no_other_branches() {
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, _) = new_doc(t.path());
    let first = doc.log(10).unwrap()[0].id.clone();

    doc.create_branch("private-idea").unwrap();
    let source = t.path().join("demo.wav");
    fs::write(&source, "UNRELEASED-VOCAL-TAKE".repeat(2000)).unwrap();
    project.channels[0].sample_path = Some(source.to_string_lossy().into_owned());
    doc.sync(&mut project).unwrap();
    doc.save_version("SECRET-COLLAB-NOTES").unwrap().unwrap();
    doc.switch_branch("main").unwrap();

    let out = t.path().join("out");
    fs::create_dir(&out).unwrap();
    let file = doc.export_version(&first, &out).unwrap();
    let bytes = fs::read(&file).unwrap();
    let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    assert!(!contains(b"UNRELEASED-VOCAL-TAKE"));
    assert!(!contains(b"SECRET-COLLAB-NOTES"));
    assert!(!contains(b"private-idea"));
    assert_eq!(Document::open(&file).unwrap().0.status().unwrap().branches, ["main"]);
}

#[test]
fn what_plugins_keep_to_themselves_is_saved_and_has_versions() {
    use ghostnote_project::{SavedState, StateOwner};
    let t = tempfile::tempdir().unwrap();
    let (doc, mut project, path) = new_doc(t.path());
    let state = |byte: u8| {
        vec![SavedState { owner: StateOwner::Channel(1), plugin: "ext.vst3.dexed".into(), kind: "vst3".into(), params: vec![(4, 0.5)], data: vec![byte; 64] }]
    };
    doc.set_states(&state(1)).unwrap();
    doc.save(&mut project).unwrap();
    commit_all(&doc, "one");
    let first = doc.log(1).unwrap()[0].id.clone();
    doc.set_states(&state(2)).unwrap();
    assert_eq!(Document::open(&path).unwrap().0.states(), state(1), "only saving touches the file");
    doc.save(&mut project).unwrap();
    commit_all(&doc, "two");
    assert_eq!(Document::open(&path).unwrap().0.states(), state(2));

    doc.open_version(&first).unwrap();
    assert_eq!(doc.states(), state(1), "an older version has the settings of its time");

    let copy = t.path().join("Copy.gnote");
    Document::create_with(&copy, &mut project, &state(3), "copy").unwrap();
    assert_eq!(Document::open(&copy).unwrap().0.states(), state(3));
}
