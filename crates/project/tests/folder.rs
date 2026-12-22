use std::fs;
use std::path::Path;

use engine::{EffectSlot, InsertSend, Project};
use ghostnote_project::files::{FORMAT_VERSION, MANIFEST};
use ghostnote_project::{ProjectError, is_project_dir, load, save};

fn rich_project() -> Project {
    let mut p = Project::starter();
    p.name = "My Song".into();
    p.bpm = 123.5;
    p.swing = 0.12;
    // A third-party effect and a master effect, so the mixer and lock file have something to say.
    p.mixer[2].effects[1] = Some(EffectSlot {
        plugin_id: "ext.vst3.dexed".into(),
        name: "Dexed".into(),
        enabled: false,
        param_values: vec![(7, 0.25), (2, 0.5)],
        plugin_path: Some("/some/where/Dexed.vst3".into()),
        mix: 0.35,
        sidechain: None,
    });
    p.master_effects[0] = Some(EffectSlot {
        plugin_id: "org.depeche.limiter".into(),
        name: "Limiter".into(),
        enabled: true,
        param_values: vec![],
        plugin_path: None,
        mix: 1.0,
        sidechain: None,
    });
    p.channels[4].plugin_path = Some("/another/path/Bass.vst3".into());
    p
}

fn names(dir: &Path, sub: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir.join(sub)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn a_project_survives_a_trip_through_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut original = rich_project();
    save(&mut original, dir.path()).unwrap();
    let (loaded, report) = load(dir.path()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    assert_eq!(loaded.name, "My Song");
    assert_eq!(loaded.bpm, 123.5);
    assert_eq!(loaded.swing, 0.12);
    assert_eq!(loaded.master_volume, original.master_volume);
    assert_eq!(loaded.channels.len(), original.channels.len());
    for (a, b) in original.channels.iter().zip(&loaded.channels) {
        assert_eq!((a.id, &a.name, &a.plugin_id, a.color), (b.id, &b.name, &b.plugin_id, b.color));
        assert_eq!((a.volume, a.pan, a.muted, a.solo, a.mixer_track), (b.volume, b.pan, b.muted, b.solo, b.mixer_track));
        let mut want = a.param_values.clone();
        want.sort_by_key(|p| p.0);
        assert_eq!(want, b.param_values);
    }
    assert_eq!(loaded.patterns.len(), original.patterns.len());
    for (a, b) in original.patterns.iter().zip(&loaded.patterns) {
        assert_eq!((&a.name, a.num_steps), (&b.name, b.num_steps));
        for ta in &a.tracks {
            let tb = b.track(ta.channel_id).expect("track survives");
            let on = |t: &engine::ChannelPattern| t.steps.iter().enumerate().filter(|(_, s)| s.active).map(|(i, s)| (i, s.velocity, s.note)).collect::<Vec<_>>();
            assert_eq!(on(ta), on(tb), "pattern {} channel {}", a.name, ta.channel_id);
            let notes = |t: &engine::ChannelPattern| {
                let mut v: Vec<_> = t.notes.iter().map(|n| (n.id, n.pitch, n.start_step, n.duration_steps, n.velocity)).collect();
                v.sort_by(|x, y| x.0.cmp(&y.0));
                v
            };
            assert_eq!(notes(ta), notes(tb));
        }
    }
    assert_eq!(loaded.arrangement.len(), original.arrangement.len());
    for a in &original.arrangement {
        assert!(loaded.arrangement.contains(a), "clip {a:?}");
    }
    assert_eq!(loaded.mixer.len(), original.mixer.len());
    let fx = loaded.mixer[2].effects[1].as_ref().unwrap();
    assert_eq!((fx.plugin_id.as_str(), fx.enabled), ("ext.vst3.dexed", false));
    assert_eq!(loaded.master_effects[0].as_ref().unwrap().plugin_id, "org.depeche.limiter");
    assert_eq!(loaded.next_channel_id, original.next_channel_id);
    assert_eq!(loaded.next_note_id, original.next_note_id);
}

#[test]
fn no_path_on_this_machine_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    save(&mut p, dir.path()).unwrap();
    for sub in ["channels", "patterns"] {
        for f in names(dir.path(), sub) {
            let text = fs::read_to_string(dir.path().join(sub).join(&f)).unwrap();
            assert!(!text.contains("/some/where") && !text.contains("/another/path") && !text.contains("plugin_path"), "{f}");
        }
    }
    let mixer = fs::read_to_string(dir.path().join("mixer.json")).unwrap();
    assert!(!mixer.contains("/some/where"));
    let (loaded, _) = load(dir.path()).unwrap();
    assert!(loaded.channels.iter().all(|c| c.plugin_path.is_none()));
}

#[test]
fn saving_twice_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    let first = save(&mut p, dir.path()).unwrap();
    assert!(first.written.contains(&"ghostnote.toml".to_string()));
    let second = save(&mut p, dir.path()).unwrap();
    assert!(second.written.is_empty() && second.removed.is_empty(), "{second:?}");

    // And after a load, too: load then save is a no-op.
    let (mut loaded, _) = load(dir.path()).unwrap();
    let third = save(&mut loaded, dir.path()).unwrap();
    assert!(third.written.is_empty(), "load then save rewrote: {:?}", third.written);
}

#[test]
fn files_are_small_sorted_and_readable() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();

    assert_eq!(
        names(dir.path(), "channels"),
        ["001-kick.json", "002-snare.json", "003-closed-hat.json", "004-clap.json", "005-bass-synth.json", "006-lead-synth.json"]
    );
    assert_eq!(names(dir.path(), "patterns"), ["01-pattern-1.json", "02-pattern-2.json", "03-pattern-3.json", "04-pattern-4.json"]);

    // Only the hits that are on are written, with plain numbers.
    let kick = fs::read_to_string(dir.path().join("patterns/01-pattern-1.json")).unwrap();
    assert!(kick.ends_with('\n'));
    assert!(kick.contains("\"hits\"") && kick.contains("\"velocity\": 0.85") && !kick.contains("0.8500000"), "{kick}");
    // Empty patterns carry no tracks at all.
    let empty = fs::read_to_string(dir.path().join("patterns/02-pattern-2.json")).unwrap();
    assert!(!empty.contains("hits") && !empty.contains("notes"), "{empty}");

    let manifest = fs::read_to_string(dir.path().join(MANIFEST)).unwrap();
    assert!(manifest.contains(&format!("format = {FORMAT_VERSION}")));
    assert!(manifest.contains("tempo = 122.0") && manifest.contains("master_volume = 0.85"), "{manifest}");
    assert!(manifest.contains("[plugins.\"org.depeche.sub-synth\"]"), "{manifest}");
    assert!(!manifest.contains("0.8500000"));
}

#[test]
fn changing_one_pattern_touches_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();

    p.patterns[0].track_mut(2).unwrap().steps[4].active = false; // snare hit removed
    p.patterns[0].track_mut(2).unwrap().steps[5].active = true; //  ...and moved to step 6
    let report = save(&mut p, dir.path()).unwrap();
    assert_eq!(report.written, ["patterns/01-pattern-1.json"], "{report:?}");
}

#[test]
fn deleting_a_channel_removes_its_file_and_renaming_moves_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();

    p.channels.retain(|c| c.id != 4);
    let r = save(&mut p, dir.path()).unwrap();
    assert!(r.removed.contains(&"channels/004-clap.json".to_string()), "{r:?}");
    assert!(!dir.path().join("channels/004-clap.json").exists());

    p.channels[0].name = "Big Kick".into();
    let r = save(&mut p, dir.path()).unwrap();
    assert!(r.removed.contains(&"channels/001-kick.json".to_string()));
    assert!(r.written.contains(&"channels/001-big-kick.json".to_string()));

    let (loaded, _) = load(dir.path()).unwrap();
    assert_eq!(loaded.channels.len(), 5);
    assert_eq!(loaded.channels[0].name, "Big Kick");
}

#[test]
fn rack_order_is_kept_without_renaming_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    p.channels.reverse();
    let r = save(&mut p, dir.path()).unwrap();
    assert_eq!(r.written, ["ghostnote.toml"], "reordering must touch one file: {r:?}");
    let (loaded, _) = load(dir.path()).unwrap();
    let ids: Vec<u32> = loaded.channels.iter().map(|c| c.id).collect();
    assert_eq!(ids, [6, 5, 4, 3, 2, 1]);
}

#[test]
fn third_party_plugins_are_recorded_in_manifest_and_lock() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    save(&mut p, dir.path()).unwrap();
    let manifest = fs::read_to_string(dir.path().join(MANIFEST)).unwrap();
    assert!(manifest.contains("[plugins.\"ext.vst3.dexed\"]") && manifest.contains("kind = \"vst3\""), "{manifest}");
    let lock = fs::read_to_string(dir.path().join("ghostnote.lock")).unwrap();
    assert!(lock.contains("[[plugin]]") && lock.contains("id = \"ext.vst3.dexed\"") && lock.contains("source = \"registry\""), "{lock}");
    assert!(lock.contains("version = \"1.1.1\"") && lock.contains("win32-x64"), "{lock}");
    // Built-in plugins need no lock entry.
    assert!(!lock.contains("org.depeche"), "{lock}");
}

#[test]
fn a_plugin_the_registry_does_not_know_is_marked_manual() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    p.mixer[2].effects[1].as_mut().unwrap().plugin_id = "ext.vst3.some-paid-synth".into();
    save(&mut p, dir.path()).unwrap();
    let lock = fs::read_to_string(dir.path().join("ghostnote.lock")).unwrap();
    assert!(lock.contains("some-paid-synth") && lock.contains("source = \"manual\""), "{lock}");
    assert!(!lock.contains("registry"), "{lock}");
}

#[test]
fn an_old_manual_entry_is_upgraded_when_the_registry_knows_the_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    save(&mut p, dir.path()).unwrap();
    let lock_path = dir.path().join("ghostnote.lock");
    fs::write(&lock_path, "[[plugin]]\nid = \"ext.vst3.dexed\"\nsource = \"manual\"\n").unwrap();
    save(&mut p, dir.path()).unwrap();
    let lock = fs::read_to_string(&lock_path).unwrap();
    assert!(lock.contains("source = \"registry\"") && !lock.contains("manual"), "{lock}");
}

#[test]
fn hand_written_manifest_and_lock_entries_survive_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    save(&mut p, dir.path()).unwrap();

    let manifest_path = dir.path().join(MANIFEST);
    let manifest = fs::read_to_string(&manifest_path).unwrap().replace("kind = \"vst3\"", "kind = \"vst3\"\nversion = \"^1.0\"\nsource = \"https://example.com/dexed\"");
    fs::write(&manifest_path, manifest).unwrap();
    let lock_path = dir.path().join("ghostnote.lock");
    fs::write(&lock_path, "[[plugin]]\nid = \"ext.vst3.dexed\"\nversion = \"1.0.2\"\nsource = \"registry\"\nsha256 = \"abc123\"\n\n[[plugin]]\nid = \"ext.vst3.unused\"\nsource = \"manual\"\n").unwrap();

    save(&mut p, dir.path()).unwrap();
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("version = \"^1.0\"") && manifest.contains("https://example.com/dexed"), "{manifest}");
    let lock = fs::read_to_string(&lock_path).unwrap();
    assert!(lock.contains("sha256 = \"abc123\"") && lock.contains("source = \"registry\""), "{lock}");
    assert!(!lock.contains("unused"), "an entry nothing uses is dropped: {lock}");
}

#[test]
fn samples_are_copied_into_the_project_and_hashed() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let wav = elsewhere.path().join("kick.wav");
    fs::write(&wav, b"RIFF....fake audio").unwrap();

    let mut p = Project::starter();
    p.channels[0].plugin_id = "org.depeche.sampler".into();
    p.channels[0].sample_path = Some(wav.to_string_lossy().into_owned());
    let r = save(&mut p, dir.path()).unwrap();
    assert_eq!(r.copied_samples, ["samples/kick.wav"], "{r:?}");
    assert!(dir.path().join("samples/kick.wav").is_file());
    // The in-memory project now points at the copy.
    // Compared as a path: the in-memory value uses the OS separator, the file on disk always uses `/`.
    assert!(std::path::Path::new(p.channels[0].sample_path.as_ref().unwrap()).ends_with("samples/kick.wav"));

    let channel = fs::read_to_string(dir.path().join("channels/001-kick.json")).unwrap();
    assert!(channel.contains("\"path\": \"samples/kick.wav\"") && channel.contains("sha256"), "{channel}");
    assert!(!channel.contains(&elsewhere.path().to_string_lossy().into_owned()));

    // Saving again copies nothing and changes nothing.
    let again = save(&mut p, dir.path()).unwrap();
    assert!(again.copied_samples.is_empty() && again.written.is_empty(), "{again:?}");

    let (loaded, report) = load(dir.path()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert!(Path::new(loaded.channels[0].sample_path.as_ref().unwrap()).is_file());

    // A changed sample is noticed, a missing one too.
    fs::write(dir.path().join("samples/kick.wav"), b"different").unwrap();
    let (_, report) = load(dir.path()).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("changed")), "{:?}", report.warnings);
    fs::remove_file(dir.path().join("samples/kick.wav")).unwrap();
    let (_, report) = load(dir.path()).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("missing")), "{:?}", report.warnings);
}

#[test]
fn two_different_samples_with_the_same_name_do_not_overwrite_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    fs::write(a.path().join("hit.wav"), b"one").unwrap();
    fs::write(b.path().join("hit.wav"), b"two").unwrap();
    let mut p = Project::starter();
    p.channels[0].sample_path = Some(a.path().join("hit.wav").to_string_lossy().into_owned());
    p.channels[1].sample_path = Some(b.path().join("hit.wav").to_string_lossy().into_owned());
    let r = save(&mut p, dir.path()).unwrap();
    assert_eq!(r.copied_samples.len(), 2, "{r:?}");
    assert_eq!(fs::read(dir.path().join("samples/hit.wav")).unwrap(), b"one");
    assert!(names(dir.path(), "samples").len() == 2);
}

#[test]
fn a_missing_sample_is_reported_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    p.channels[0].sample_path = Some("/definitely/not/here.wav".into());
    let r = save(&mut p, dir.path()).unwrap();
    assert!(r.warnings.iter().any(|w| w.contains("not found")), "{r:?}");
}

#[test]
fn loading_something_that_is_not_a_project_fails_clearly() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!is_project_dir(dir.path()));
    assert!(matches!(load(dir.path()), Err(ProjectError::NotAProject(_))));
}

#[test]
fn a_newer_format_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    let path = dir.path().join(MANIFEST);
    let text = fs::read_to_string(&path).unwrap().replace(&format!("format = {FORMAT_VERSION}"), "format = 99");
    fs::write(&path, text).unwrap();
    match load(dir.path()) {
        Err(ProjectError::UnsupportedFormat { found: 99, supported }) => assert_eq!(supported, FORMAT_VERSION),
        other => panic!("{other:?}"),
    }
}

#[test]
fn damaged_files_name_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    fs::write(dir.path().join("channels/001-kick.json"), "{ not json").unwrap();
    let err = load(dir.path()).unwrap_err().to_string();
    assert!(err.contains("001-kick.json"), "{err}");
}

#[test]
fn a_channel_missing_from_the_manifest_list_is_still_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    save(&mut p, dir.path()).unwrap();
    let path = dir.path().join(MANIFEST);
    let text = fs::read_to_string(&path).unwrap();
    let text = text.lines().filter(|l| !l.trim_start().starts_with("channels")).collect::<Vec<_>>().join("\n");
    fs::write(&path, text).unwrap();
    // Remove the multi-line array body, too, if the serializer wrapped it.
    let text = fs::read_to_string(&path).unwrap();
    let cleaned: String = text.lines().filter(|l| !l.trim().ends_with(',') && l.trim() != "]").collect::<Vec<_>>().join("\n");
    fs::write(&path, cleaned).unwrap();
    let (loaded, _) = load(dir.path()).unwrap();
    assert_eq!(loaded.channels.len(), 6, "channels not in the list go last, by id");
    assert_eq!(loaded.channels[0].id, 1);
}

#[test]
fn automation_clips_survive_a_trip_and_stay_deterministic() {
    use engine::{AutomationClip, AutomationPoint, AutomationShape, AutomationTarget};
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    let ch = p.channels[0].id;
    let point = |t, v| AutomationPoint { t, v, shape: AutomationShape::Linear };
    p.automation = vec![
        AutomationClip {
            id: 2,
            track: 6,
            bar: 8.0,
            length_bars: 2.0,
            target: AutomationTarget::ChannelParam { channel: ch, param: 1 },
            min: 120.0,
            max: 12000.0,
            // Deliberately out of order: saving sorts them.
            points: vec![point(1.0, 0.9), point(0.0, 0.1)],
            muted: false,
        },
        AutomationClip {
            id: 1,
            track: 5,
            bar: 0.0,
            length_bars: 4.0,
            target: AutomationTarget::ChannelVolume { channel: ch },
            min: 0.0,
            max: 1.5,
            points: vec![point(0.0, 0.0), point(1.0, 1.0)],
            muted: true,
        },
    ];
    save(&mut p, dir.path()).unwrap();

    let text = fs::read_to_string(dir.path().join("arrangement.json")).unwrap();
    let (loaded, report) = load(dir.path()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(loaded.automation.len(), 2);
    assert_eq!(loaded.automation[0].id, 1, "sorted by track");
    assert!(loaded.automation[0].muted);
    assert_eq!(loaded.automation[1].target, AutomationTarget::ChannelParam { channel: ch, param: 1 });
    assert_eq!(loaded.automation[1].points[0].t, 0.0, "points come back in order");

    // Saving again changes nothing.
    let again = save(&mut loaded.clone(), dir.path()).unwrap();
    assert!(again.written.is_empty(), "{again:?}");
}

#[test]
fn a_project_without_automation_writes_no_automation_key() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    p.automation.clear();
    save(&mut p, dir.path()).unwrap();
    let text = fs::read_to_string(dir.path().join("arrangement.json")).unwrap();
    assert!(!text.contains("automation"), "{text}");
}

#[test]
fn curve_shapes_are_saved_only_when_they_are_not_linear() {
    use engine::{AutomationClip, AutomationPoint, AutomationShape, AutomationTarget};
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    let point = |t, v, shape| AutomationPoint { t, v, shape };
    p.automation = vec![AutomationClip {
        id: 1,
        track: 5,
        bar: 0.0,
        length_bars: 4.0,
        target: AutomationTarget::MasterVolume,
        min: 0.0,
        max: 1.5,
        points: vec![
            point(0.0, 0.0, AutomationShape::Step),
            point(0.5, 1.0, AutomationShape::Smooth),
            point(1.0, 0.0, AutomationShape::Linear),
        ],
        muted: false,
    }];
    save(&mut p, dir.path()).unwrap();
    let text = fs::read_to_string(dir.path().join("arrangement.json")).unwrap();
    assert_eq!(text.matches("\"shape\"").count(), 2, "linear is the default and is not written: {text}");
    assert!(text.contains("\"step\"") && text.contains("\"smooth\""), "{text}");

    let (loaded, report) = load(dir.path()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let shapes: Vec<_> = loaded.automation[0].points.iter().map(|p| p.shape).collect();
    assert_eq!(shapes, [AutomationShape::Step, AutomationShape::Smooth, AutomationShape::Linear]);
}

#[test]
fn old_automation_files_without_shapes_load_as_linear() {
    use engine::AutomationShape;
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    p.automation = vec![];
    save(&mut p, dir.path()).unwrap();
    let path = dir.path().join("arrangement.json");
    let mut json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    json["automation"] = serde_json::json!([{
        "id": 1, "track": 0, "bar": 0.0, "length_bars": 2.0,
        "target": { "kind": "master_volume" }, "min": 0.0, "max": 1.5,
        "points": [{ "t": 0.0, "v": 0.2 }, { "t": 1.0, "v": 0.8 }], "muted": false
    }]);
    fs::write(&path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
    let (loaded, _) = load(dir.path()).unwrap();
    assert!(loaded.automation[0].points.iter().all(|p| p.shape == AutomationShape::Linear));
}

/* ---- plugin resolution ---- */

mod resolve {
    use super::*;
    use ghostnote_project::resolve::{Status, download_for, plan};

    fn saved_with(plugin: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let mut p = rich_project();
        p.mixer[2].effects[1].as_mut().unwrap().plugin_id = plugin.into();
        save(&mut p, dir.path()).unwrap();
        dir
    }

    fn builtin_only(id: &str) -> bool {
        id.starts_with("org.depeche.")
    }

    #[test]
    fn a_registry_plugin_that_is_missing_can_be_downloaded() {
        let dir = saved_with("ext.vst3.dexed");
        let needs = plan(dir.path(), &builtin_only, "win32-x64").unwrap();
        let dexed = needs.iter().find(|n| n.id == "ext.vst3.dexed").unwrap();
        assert_eq!(dexed.status, Status::Downloadable);
        assert_eq!(dexed.origin, "registry");
        assert_eq!(dexed.version.as_deref(), Some("1.1.1"));
        assert!(dexed.link.as_deref().unwrap_or("").starts_with("https://"), "{dexed:?}");
        // Built-in plugins are never missing.
        assert!(needs.iter().filter(|n| n.id.starts_with("org.depeche.")).all(|n| n.status == Status::Installed));
        let d = download_for(dir.path(), "ext.vst3.dexed", "win32-x64").unwrap().unwrap();
        assert_eq!((d.format.as_str(), d.install_name.as_str()), ("vst3", "Dexed.vst3"));
        assert_eq!(d.sha256.len(), 64);
    }

    #[test]
    fn an_installed_plugin_needs_nothing() {
        let dir = saved_with("ext.vst3.dexed");
        let needs = plan(dir.path(), &|id: &str| id == "ext.vst3.dexed" || builtin_only(id), "win32-x64").unwrap();
        assert!(needs.iter().all(|n| n.status == Status::Installed), "{needs:?}");
    }

    #[test]
    fn a_system_without_a_build_is_told_to_install_by_hand() {
        let dir = saved_with("ext.vst3.dexed");
        let needs = plan(dir.path(), &builtin_only, "linux-x64").unwrap();
        let dexed = needs.iter().find(|n| n.id == "ext.vst3.dexed").unwrap();
        assert_eq!(dexed.status, Status::Manual);
        let note = dexed.note.as_deref().unwrap();
        assert!(note.contains("linux-x64") && note.contains("win32-x64"), "{note}");
        assert!(download_for(dir.path(), "ext.vst3.dexed", "linux-x64").unwrap().is_none());
    }

    #[test]
    fn an_unknown_plugin_is_manual_and_keeps_a_link_from_the_manifest() {
        let dir = saved_with("ext.vst3.some-paid-synth");
        let manifest_path = dir.path().join("ghostnote.toml");
        let text = fs::read_to_string(&manifest_path).unwrap().replace(
            "[plugins.\"ext.vst3.some-paid-synth\"]",
            "[plugins.\"ext.vst3.some-paid-synth\"]\nsource = \"https://example.com/paid-synth\"",
        );
        fs::write(&manifest_path, text).unwrap();
        let needs = plan(dir.path(), &builtin_only, "win32-x64").unwrap();
        let n = needs.iter().find(|n| n.id == "ext.vst3.some-paid-synth").unwrap();
        assert_eq!(n.status, Status::Manual);
        assert_eq!(n.link.as_deref(), Some("https://example.com/paid-synth"));
        assert!(n.note.as_deref().unwrap().contains("Install it yourself"), "{n:?}");
        // A source without a hash is a link, never a download.
        assert!(download_for(dir.path(), "ext.vst3.some-paid-synth", "win32-x64").unwrap().is_none());
    }

    #[test]
    fn a_hash_pinned_url_in_the_lock_file_is_downloadable() {
        let dir = saved_with("ext.vst3.fm-bell");
        let sha = "ab".repeat(32);
        fs::write(
            dir.path().join("ghostnote.lock"),
            format!("[[plugin]]\nid = \"ext.vst3.fm-bell\"\nname = \"FM Bell\"\nversion = \"0.3\"\nsource = \"url\"\nurl = \"https://example.com/fm-bell.zip\"\nsha256 = \"{sha}\"\nextract = \"fm-bell/FMBell.vst3\"\n"),
        )
        .unwrap();
        let needs = plan(dir.path(), &builtin_only, "win32-x64").unwrap();
        let n = needs.iter().find(|n| n.id == "ext.vst3.fm-bell").unwrap();
        assert_eq!((n.status, n.origin.as_str()), (Status::Downloadable, "url"));
        let d = download_for(dir.path(), "ext.vst3.fm-bell", "linux-x64").unwrap().unwrap();
        assert_eq!((d.install_name.as_str(), d.extract.as_deref()), ("FMBell.vst3", Some("fm-bell/FMBell.vst3")));
    }

    #[test]
    fn lock_entries_with_unsafe_paths_hashes_or_urls_are_not_downloadable() {
        let sha = "cd".repeat(32);
        for (url, hash, extract) in [
            ("http://example.com/x.zip", sha.as_str(), "X.vst3"),   // plain http to the internet
            ("https://example.com/x.zip", "not-a-hash", "X.vst3"),  // no valid pin
            ("https://example.com/x.zip", sha.as_str(), "../X.vst3"), // climbs out of the plugins folder
            ("file:///etc/passwd", sha.as_str(), "X.vst3"),
        ] {
            let dir = saved_with("ext.vst3.evil");
            fs::write(
                dir.path().join("ghostnote.lock"),
                format!("[[plugin]]\nid = \"ext.vst3.evil\"\nsource = \"url\"\nurl = \"{url}\"\nsha256 = \"{hash}\"\nextract = \"{extract}\"\n"),
            )
            .unwrap();
            assert!(download_for(dir.path(), "ext.vst3.evil", "win32-x64").unwrap().is_none(), "{url} {hash} {extract}");
        }
    }

    #[test]
    fn a_different_locked_version_is_pointed_out() {
        let dir = saved_with("ext.vst3.dexed");
        let path = dir.path().join("ghostnote.lock");
        let text = fs::read_to_string(&path).unwrap().replace("version = \"1.1.1\"", "version = \"1.0.2\"");
        fs::write(&path, text).unwrap();
        let needs = plan(dir.path(), &builtin_only, "win32-x64").unwrap();
        let n = needs.iter().find(|n| n.id == "ext.vst3.dexed").unwrap();
        assert!(n.note.as_deref().unwrap().contains("1.0.2") && n.note.as_deref().unwrap().contains("1.1.1"), "{n:?}");
    }
}

#[test]
fn a_stretched_and_sliced_sample_survives_saving() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    let stretch = engine::SampleStretch { mode: engine::StretchMode::FollowTempo, source_bpm: 92.5, ratio: 1.0 };
    p.channels[0].stretch = Some(stretch);
    p.channels[0].slices = vec![0.0, 0.25, 1.125];
    p.channels[0].frozen = Some(p.channels[1].id);
    save(&mut p, dir.path()).unwrap();
    let (back, _) = load(dir.path()).unwrap();
    assert_eq!((back.channels[0].stretch, &back.channels[0].slices), (Some(stretch), &p.channels[0].slices));
    assert!(back.channels[1].stretch.is_none() && back.channels[1].slices.is_empty());
    assert_eq!((back.channels[0].frozen, back.channels[1].frozen), (Some(p.channels[1].id), None));
}

#[test]
fn groups_sends_and_sidechains_are_kept_and_only_written_when_used() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = rich_project();
    p.normalize();
    save(&mut p, dir.path()).unwrap();
    let text = fs::read_to_string(dir.path().join("mixer.json")).unwrap();
    for field in ["output", "sends", "sidechain"] {
        assert!(!text.contains(field), "{field} in a file that doesn't use it");
    }

    p.mixer[0].output = Some(16);
    p.mixer[15].name = Some("Drums".into());
    p.mixer[1].sends = vec![InsertSend { target: 9, level: 0.3 }];
    p.mixer[4].effects[2] = Some(EffectSlot {
        plugin_id: "org.depeche.fx.compressor".into(),
        name: "Compressor".into(),
        enabled: true,
        param_values: vec![],
        plugin_path: None,
        mix: 1.0,
        sidechain: Some(1),
    });
    save(&mut p, dir.path()).unwrap();
    let (loaded, _) = load(dir.path()).unwrap();
    assert_eq!((loaded.mixer[0].output, loaded.mixer[15].name.as_deref()), (Some(16), Some("Drums")));
    assert_eq!(loaded.mixer[1].sends, p.mixer[1].sends);
    assert_eq!(loaded.mixer[4].effects[2].as_ref().unwrap().sidechain, Some(1));
}
