//! Runs the real `ghostnote` binary against a small project folder.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use engine::{ArrangementClip, Project};
use serde_json::{Value, json};

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ghostnote"));
    // A plugins folder that does not exist: only built-in instruments and effects are available.
    c.env("GHOSTNOTE_PLUGINS", "no-such-plugins-folder");
    // And no per-user plugin folders from whoever runs the tests.
    c.env("GHOSTNOTE_CONFIG_DIR", "no-such-config-folder");
    c
}

/// A saved project with a two-bar song: the starter's drums on the playlist.
fn song(dir: &Path) -> PathBuf {
    let mut p = Project::starter();
    p.name = "CLI Test".into();
    p.arrangement = vec![
        ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 1.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 },
        ArrangementClip { id: 2, track: 0, bar: 1.0, pattern: 0, length_bars: 1.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 },
    ];
    let folder = dir.join("song");
    ghostnote_project::save(&mut p, &folder).unwrap();
    folder
}

fn ok(out: &Output) -> String {
    assert!(out.status.success(), "failed: {}\n{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn json_of(out: &Output) -> Value {
    serde_json::from_str(&ok(out)).expect("valid JSON on stdout")
}

#[test]
fn info_describes_the_project_as_text_and_json() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let text = ok(&bin().arg("info").arg(&folder).output().unwrap());
    assert!(text.contains("CLI Test") && text.contains("org.depeche.kick"), "{text}");
    let v = json_of(&bin().args(["--json", "info"]).arg(&folder).output().unwrap());
    assert_eq!(v["name"], "CLI Test");
    assert_eq!(v["clips"], 2);
    assert!(v["bars"].as_f64().unwrap() >= 2.0, "{v}");
    assert!(v["channels"].as_array().unwrap().len() >= 4);
}

#[test]
fn the_manifest_path_and_a_missing_project_are_handled() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    ok(&bin().arg("info").arg(folder.join("ghostnote.toml")).output().unwrap());
    let out = bin().arg("info").arg(t.path().join("nope")).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no such project"));
}

#[test]
fn a_gnote_file_can_be_read_and_imported_into() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("Song.gnote");
    let mut p = Project::starter();
    p.name = "One File".into();
    p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 1.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
    drop(ghostnote_project::Document::create(&file, &mut p, "init").unwrap());
    assert!(ok(&bin().arg("info").arg(&file).output().unwrap()).contains("One File"));

    let mid = t.path().join("song.mid");
    ok(&bin().args(["midi", "export"]).arg(&file).arg("-o").arg(&mid).output().unwrap());
    ok(&bin().args(["midi", "import"]).arg(&file).arg(&mid).output().unwrap());
    let after = json_of(&bin().args(["--json", "info"]).arg(&file).output().unwrap());
    assert!(after["patterns"].as_array().unwrap().len() > p.patterns.len(), "the import was saved into the file: {after}");
}

#[test]
fn validate_passes_a_good_project_and_fails_one_with_a_missing_plugin() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let v = json_of(&bin().args(["--json", "validate"]).arg(&folder).output().unwrap());
    assert_eq!(v["ok"], true, "{v}");

    // A channel that points at a plugin nobody has.
    let ch = fs::read_dir(folder.join("channels"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| fs::read_to_string(p).unwrap().contains("org.depeche.kick"))
        .expect("the starter has a kick channel");
    let text = fs::read_to_string(&ch).unwrap().replace("org.depeche.kick", "org.example.vanished");
    fs::write(&ch, text).unwrap();
    let out = bin().args(["--json", "validate"]).arg(&folder).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v["issues"].to_string().contains("org.example.vanished"), "{v}");
}

#[test]
fn render_writes_a_wav_with_the_right_length_and_refuses_to_overwrite() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let wav = t.path().join("out.wav");
    let v = json_of(&bin().args(["--json", "render"]).arg(&folder).arg("-o").arg(&wav).args(["--sample-rate", "22050", "--bits", "16"]).output().unwrap());
    assert_eq!(v["sample_rate"], 22050);
    // Two bars of 4/4 at the starter's tempo, plus a release tail.
    let secs = v["seconds"].as_f64().unwrap();
    assert!(secs > 2.0 && secs < 12.0, "{secs}");
    let bytes = fs::read(&wav).unwrap();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    assert!(bytes.len() > 44 + 22050, "the file holds audio");
    assert!(v["loudness"]["peak_dbfs"].as_f64().is_some(), "the drums are audible: {v}");

    let again = bin().arg("render").arg(&folder).arg("-o").arg(&wav).output().unwrap();
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));
    ok(&bin().arg("render").arg(&folder).arg("-o").arg(&wav).args(["--sample-rate", "22050", "--force"]).output().unwrap());
}

#[test]
fn render_rejects_bad_options_and_empty_songs() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let bad = bin().arg("render").arg(&folder).arg("-o").arg(t.path().join("x.flac")).output().unwrap();
    assert!(String::from_utf8_lossy(&bad.stderr).contains(".wav or .mp3"));
    let bad = bin().arg("render").arg(&folder).arg("-o").arg(t.path().join("x.wav")).args(["--bits", "12"]).output().unwrap();
    assert!(String::from_utf8_lossy(&bad.stderr).contains("bit depth"));
    let bad = bin().arg("render").arg(&folder).arg("-o").arg(t.path().join("x.wav")).args(["--sample-rate", "100"]).output().unwrap();
    assert!(String::from_utf8_lossy(&bad.stderr).contains("sample rate"));

    // No clips on the playlist.
    let mut p = Project::starter();
    p.arrangement.clear();
    ghostnote_project::save(&mut p, &t.path().join("empty")).unwrap();
    let out = bin().arg("render").arg(t.path().join("empty")).arg("-o").arg(t.path().join("e.wav")).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("arrangement is empty"));
    assert!(!t.path().join("e.wav").exists());
}

#[test]
fn loudness_measures_without_writing_anything() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let v = json_of(&bin().args(["--json", "loudness"]).arg(&folder).args(["--sample-rate", "22050"]).output().unwrap());
    let l = &v["loudness"];
    assert!(l["momentary_max_lufs"].as_f64().unwrap() > -60.0, "{v}");
    assert!(l["peak_dbfs"].as_f64().unwrap() <= 0.5, "{v}");
}

#[test]
fn stems_write_one_wav_per_track_all_the_same_length() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let out_dir = t.path().join("stems");
    let v = json_of(&bin().args(["--json", "stems"]).arg(&folder).arg("-o").arg(&out_dir).args(["--sample-rate", "22050", "--bits", "16"]).output().unwrap());
    let stems = v["stems"].as_array().unwrap();
    assert!(!stems.is_empty(), "{v}");
    let lens: Vec<u64> = stems.iter().map(|s| fs::metadata(s["file"].as_str().unwrap()).unwrap().len()).collect();
    assert!(lens.iter().all(|&l| l == lens[0] && l > 44), "same length and not empty: {lens:?}");
    // A second run does not clobber them.
    let again = bin().arg("stems").arg(&folder).arg("-o").arg(&out_dir).args(["--sample-rate", "22050"]).output().unwrap();
    assert!(!again.status.success() && String::from_utf8_lossy(&again.stderr).contains("already exists"));
}

#[test]
fn midi_round_trips_through_export_and_import() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let mid = t.path().join("song.mid");
    let v = json_of(&bin().args(["--json", "midi", "export"]).arg(&folder).arg("-o").arg(&mid).output().unwrap());
    assert!(v["bytes"].as_u64().unwrap() > 20);
    assert_eq!(&fs::read(&mid).unwrap()[..4], b"MThd");

    // Into a fresh project: a dry run changes nothing, the real import adds a pattern.
    let mut blank = Project::starter();
    blank.name = "Target".into();
    let target = t.path().join("target");
    ghostnote_project::save(&mut blank, &target).unwrap();
    let before = fs::read_to_string(target.join("ghostnote.toml")).unwrap();
    let dry = json_of(&bin().args(["--json", "midi", "import"]).arg(&target).arg(&mid).arg("--dry-run").output().unwrap());
    assert_eq!(dry["saved"], false);
    assert_eq!(fs::read_to_string(target.join("ghostnote.toml")).unwrap(), before);

    let real = json_of(&bin().args(["--json", "midi", "import"]).arg(&target).arg(&mid).output().unwrap());
    assert_eq!(real["saved"], true);
    let after = json_of(&bin().args(["--json", "info"]).arg(&target).output().unwrap());
    assert!(after["patterns"].as_array().unwrap().len() > blank.patterns.len(), "{after}");
    assert!(after["clips"].as_u64().unwrap() >= 1);

    let missing = bin().args(["midi", "export"]).arg(&folder).arg("-o").arg(t.path().join("p.mid")).args(["--pattern", "99"]).output().unwrap();
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no pattern 99"));
}

#[test]
fn plugins_lists_what_is_missing_and_exits_non_zero() {
    let t = tempfile::tempdir().unwrap();
    let mut p = Project::starter();
    p.arrangement = vec![ArrangementClip { id: 1, track: 0, bar: 0.0, pattern: 0, length_bars: 1.0, muted: false, offset_bars: 0.0, fade_in_bars: 0.0, fade_out_bars: 0.0 }];
    p.mixer[2].effects[1] = Some(engine::EffectSlot {
        plugin_id: "ext.vst3.dexed".into(),
        name: "Dexed".into(),
        enabled: true,
        param_values: vec![],
        plugin_path: None,
        mix: 1.0,
        sidechain: None,
    });
    let folder = t.path().join("p");
    ghostnote_project::save(&mut p, &folder).unwrap();
    let out = bin().args(["--json", "plugins"]).arg(&folder).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "something is missing");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let dexed = v.as_array().unwrap().iter().find(|n| n["id"] == "ext.vst3.dexed").unwrap();
    assert!(dexed["status"] == "downloadable" || dexed["status"] == "manual", "{dexed}");
    // A VST effect is reported, not fatal, when rendering.
    let r = bin().args(["--json", "validate"]).arg(&folder).output().unwrap();
    assert!(String::from_utf8_lossy(&r.stdout).contains("VST"), "{}", String::from_utf8_lossy(&r.stdout));
}

/* ---- MCP ---- */

struct Mcp {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start() -> Mcp {
        Mcp::start_with_config(None)
    }
    /// With `config` as the per-user settings folder (where the extra plugin folders are listed).
    fn start_with_config(config: Option<&Path>) -> Mcp {
        let mut cmd = bin();
        // Never read the real user's settings in a test.
        cmd.env("GHOSTNOTE_CONFIG_DIR", config.unwrap_or(Path::new("no-such-config-folder")));
        let mut child = cmd.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Mcp { child, out, next: 1 }
    }
    fn send(&mut self, v: Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], id, "{v}");
        v
    }
    fn tool(&mut self, name: &str, args: Value) -> Value {
        self.request("tools/call", json!({ "name": name, "arguments": args }))["result"].clone()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[test]
fn the_mcp_server_speaks_the_protocol_and_runs_the_tools() {
    let t = tempfile::tempdir().unwrap();
    let folder = song(t.path());
    let mut m = Mcp::start();

    let init = m.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "ghostnote");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    // A notification gets no answer; the next request still lines up.
    m.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert_eq!(m.request("ping", json!({}))["result"], json!({}));

    let list = m.request("tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for want in ["ghostnote_info", "ghostnote_validate", "ghostnote_render", "ghostnote_stems", "ghostnote_loudness", "ghostnote_midi_export", "ghostnote_midi_import", "ghostnote_plugins", "ghostnote_install_plugins", "ghostnote_instruments", "ghostnote_compose"] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }
    for tool in list["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert!(tool["description"].as_str().unwrap().len() > 20);
    }

    let info = m.tool("ghostnote_info", json!({ "project": folder }));
    assert_eq!(info["isError"], false);
    assert_eq!(info["structuredContent"]["name"], "CLI Test");

    let wav = t.path().join("mcp.wav");
    let r = m.tool("ghostnote_render", json!({ "project": folder, "output": wav, "sample_rate": 22050 }));
    assert_eq!(r["isError"], false, "{r}");
    assert!(wav.is_file());
    // Not overwritten without asking.
    let again = m.tool("ghostnote_render", json!({ "project": folder, "output": wav, "sample_rate": 22050 }));
    assert_eq!(again["isError"], true);
    assert!(again["content"][0]["text"].as_str().unwrap().contains("already exists"));

    let bad = m.tool("ghostnote_info", json!({}));
    assert_eq!(bad["isError"], true);
    assert!(bad["content"][0]["text"].as_str().unwrap().contains("`project` is required"));
    assert_eq!(m.tool("ghostnote_nope", json!({ "project": folder }))["isError"], true);

    let unknown = m.request("resources/list", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
}

#[test]
fn the_mcp_server_survives_garbage_input() {
    let mut m = Mcp::start();
    let stdin = m.child.stdin.as_mut().unwrap();
    writeln!(stdin, "this is not json").unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    m.out.read_line(&mut line).unwrap();
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["error"]["code"], -32700);
    // Still alive and answering.
    assert_eq!(m.request("ping", json!({}))["result"], json!({}));
}

/* ---- writing songs ---- */

/// A 16-bit mono WAV of a short decaying tone, so a sample channel can be tested without the pack.
fn tone_wav(path: &Path) {
    let n = 2000;
    write_wav(path, 44_100, (0..n).map(|i| ((i as f32 * 0.2).sin() * (1.0 - i as f32 / n as f32) * 20000.0) as i16).collect());
}

fn write_wav(path: &Path, rate: u32, samples: Vec<i16>) {
    let n = samples.len() as u32;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    for v in samples {
        b.extend(v.to_le_bytes());
    }
    fs::write(path, b).unwrap();
}

fn guitar_song(dir: &Path) -> Value {
    json!({
        "project": dir.join("guitar.gnote"),
        "render_to": dir.join("guitar.wav"),
        "bpm": 100,
        "channels": [
            { "name": "Guitar", "instrument": "pluck", "params": { "Brightness": 70, "Drive": 20 },
              "effects": [{ "plugin": "reverb", "params": { "Mix": 20 } }] },
            { "name": "Bass", "instrument": "Ghostnote Pluck", "volume": 0.7 },
            { "name": "Kick", "instrument": "kick" },
            { "name": "Ping", "sample": dir.join("ping.wav") },
        ],
        "patterns": [
            { "name": "Riff", "bars": 2,
              "notes": [
                { "channel": "Guitar", "pitch": ["E3", "B3", "E4"], "start": 0, "length": 8, "strum": 0.4 },
                { "channel": "guitar", "pitch": "G3", "start": 8, "length": 4 },
                { "channel": "Bass", "pitch": 40, "start": 0, "length": 16 },
                { "channel": "Ping", "pitch": "C4", "start": 16, "length": 2 },
              ],
              "hits": { "Kick": "x...x...x...x..." } },
            { "name": "Tail", "notes": [{ "channel": "Guitar", "pitch": "E3", "start": 0, "length": 16 }] },
        ],
        "arrangement": [{ "pattern": "Riff", "bar": 0, "bars": 4 }, { "pattern": 2, "bar": 4 }],
        "master_effects": [{ "plugin": "limiter" }],
    })
}

#[test]
fn instruments_lists_the_guitar_and_the_effects_with_their_parameters() {
    let mut m = Mcp::start();
    let r = m.tool("ghostnote_instruments", json!({}));
    assert_eq!(r["isError"], false, "{r}");
    let v = &r["structuredContent"];
    let pluck = v["instruments"].as_array().unwrap().iter().find(|i| i["id"] == "org.depeche.pluck").expect("the plucked-string instrument");
    let names: Vec<&str> = pluck["params"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"Brightness") && names.contains(&"Drive"), "{names:?}");
    assert!(pluck["params"][0]["max"].as_f64().unwrap() > pluck["params"][0]["min"].as_f64().unwrap());
    assert!(v["effects"].as_array().unwrap().iter().any(|e| e["id"] == "org.depeche.fx.reverb"));
    assert!(v["instruments"].as_array().unwrap().iter().all(|i| !i["id"].as_str().unwrap().contains("fx.")));
}

#[test]
fn compose_writes_a_song_and_renders_sound_in_the_right_places() {
    let t = tempfile::tempdir().unwrap();
    tone_wav(&t.path().join("ping.wav"));
    let mut m = Mcp::start();
    let r = m.tool("ghostnote_compose", guitar_song(t.path()));
    assert_eq!(r["isError"], false, "{r}");
    let c = &r["structuredContent"];
    assert_eq!(c["bars"], 5.0);
    assert_eq!(c["clips"], 2);
    assert_eq!(c["channels"].as_array().unwrap().len(), 4);
    assert!(c["channels"].as_array().unwrap().iter().all(|ch| ch["renders_here"] == true));
    // 3 chord notes + 1 + 1 bass + 1 sample + 8 kick hits in the riff.
    assert_eq!(c["patterns"][0]["notes"], 14, "{c}");
    assert!(c["rendered"]["loudness"]["peak_dbfs"].as_f64().unwrap() > -60.0, "{c}");
    assert!(c["rendered"]["seconds"].as_f64().unwrap() > 11.0);

    // The file is a real project: the other tools read it.
    let project = t.path().join("guitar.gnote");
    let info = m.tool("ghostnote_info", json!({ "project": project }));
    assert_eq!(info["isError"], false, "{info}");
    assert_eq!(info["structuredContent"]["name"], "guitar");
    let valid = m.tool("ghostnote_validate", json!({ "project": project }));
    assert_eq!(valid["structuredContent"]["ok"], true, "{valid}");

    // The strummed guitar is audible in its own stem, and the pattern after the riff is not silent.
    let stems = t.path().join("stems");
    let s = m.tool("ghostnote_stems", json!({ "project": project, "output_dir": stems }));
    assert_eq!(s["isError"], false, "{s}");
    let guitar = fs::read_dir(&stems).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains("Guitar")).unwrap().path();
    let bytes = fs::read(guitar).unwrap();
    assert!(bytes.len() > 44 + 4 * 44100 * 4 * 3 / 2, "the stem is the whole song long");
}

#[test]
fn compose_will_not_replace_a_song_unless_asked_and_explains_mistakes() {
    let t = tempfile::tempdir().unwrap();
    tone_wav(&t.path().join("ping.wav"));
    let mut m = Mcp::start();
    let mut spec = guitar_song(t.path());
    spec.as_object_mut().unwrap().remove("render_to");
    assert_eq!(m.tool("ghostnote_compose", spec.clone())["isError"], false);

    let again = m.tool("ghostnote_compose", spec.clone());
    assert_eq!(again["isError"], true);
    assert!(again["content"][0]["text"].as_str().unwrap().contains("overwrite"));
    spec["overwrite"] = json!(true);
    assert_eq!(m.tool("ghostnote_compose", spec.clone())["isError"], false);

    let fail = |m: &mut Mcp, mutate: &dyn Fn(&mut Value), want: &str| {
        let mut s = spec.clone();
        mutate(&mut s);
        let r = m.tool("ghostnote_compose", s);
        assert_eq!(r["isError"], true, "expected an error containing {want:?}: {r}");
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(want), "{text:?} should contain {want:?}");
    };
    fail(&mut m, &|s| s["patterns"][0]["notes"][0]["channel"] = json!("Banjo"), "no channel named `Banjo`");
    fail(&mut m, &|s| s["patterns"][0]["notes"][0]["pitch"] = json!("H9"), "not a note name");
    fail(&mut m, &|s| s["patterns"][0]["notes"][2]["start"] = json!(40), "after the pattern ends");
    fail(&mut m, &|s| s["patterns"][0]["bars"] = json!(9), "1 to 4");
    fail(&mut m, &|s| s["channels"][0]["instrument"] = json!("theremin"), "no plugin matches");
    fail(&mut m, &|s| s["channels"][0]["instrument"] = json!("reverb"), "an effect");
    fail(&mut m, &|s| s["channels"][0]["params"] = json!({ "Twang": 3 }), "It has: Brightness");
    fail(&mut m, &|s| s["channels"][3]["sample"] = json!("no-such-sample"), "no sample");
    fail(&mut m, &|s| s["channels"][0]["sample"] = json!("x.wav"), "not both");
    fail(&mut m, &|s| s["arrangement"][0]["pattern"] = json!("Bridge"), "no pattern named");
    fail(&mut m, &|s| s["project"] = json!("song.txt"), ".gnote");
    fail(&mut m, &|s| s["tempo"] = json!(100), "tempo");
}

#[test]
fn pitches_and_chords_land_on_the_right_notes() {
    let t = tempfile::tempdir().unwrap();
    let mut m = Mcp::start();
    let spec = json!({
        "project": t.path().join("p.gnote"),
        "channels": [{ "name": "G", "instrument": "pluck" }],
        "patterns": [{ "name": "A", "notes": [
            { "channel": "G", "pitch": ["E2", "C4", 69], "start": 2, "length": 4, "strum": 1 },
        ] }],
    });
    assert_eq!(m.tool("ghostnote_compose", spec)["isError"], false);
    let out = t.path().join("p.mid");
    let r = m.tool("ghostnote_midi_export", json!({ "project": t.path().join("p.gnote"), "output": out }));
    assert_eq!(r["isError"], false, "{r}");
    let file = engine::midi::parse(&fs::read(out).unwrap()).unwrap();
    let mut notes: Vec<(u8, u64)> = file.tracks.iter().flat_map(|tr| tr.notes.iter().map(|n| (n.pitch, n.start_tick as u64))).collect();
    notes.sort();
    let ppq = file.ppq as u64;
    // Step 2 = half a beat; the strum puts each next note one 16th (a quarter beat) later.
    assert_eq!(notes, vec![(40, ppq / 2), (60, ppq / 2 + ppq / 4), (69, ppq / 2 + ppq / 2)]);
}

#[test]
fn an_effects_mix_fades_between_the_dry_signal_and_the_effect() {
    let t = tempfile::tempdir().unwrap();
    let mut m = Mcp::start();
    let render = |m: &mut Mcp, name: &str, effects: Value, master: Value| -> Vec<u8> {
        let wav = t.path().join(format!("{name}.wav"));
        let r = m.tool("ghostnote_compose", json!({
            "project": t.path().join(format!("{name}.gnote")),
            "render_to": wav,
            "channels": [{ "name": "G", "instrument": "pluck", "effects": effects }],
            "patterns": [{ "name": "A", "notes": [{ "channel": "G", "pitch": ["E3", "B3"], "start": 0, "length": 8, "strum": 0.5 }] }],
            "master_effects": master,
        }));
        assert_eq!(r["isError"], false, "{r}");
        fs::read(wav).unwrap()
    };
    let verb = |mix: Value| json!([{ "plugin": "reverb", "mix": mix, "params": { "Mix": 100, "Size": 90 } }]);
    let none = render(&mut m, "none", json!([]), json!([]));
    let off = render(&mut m, "off", verb(json!(0.0)), json!([]));
    let half = render(&mut m, "half", verb(json!(0.5)), json!([]));
    let full = render(&mut m, "full", verb(json!(1.0)), json!([]));
    assert_eq!(off, none, "mix 0 must be the untouched signal, byte for byte");
    assert_ne!(full, none, "mix 1 is the effect");
    assert_ne!(half, none);
    assert_ne!(half, full);
    // The same on the master bus.
    let master_off = render(&mut m, "moff", json!([]), json!([{ "plugin": "reverb", "mix": 0, "params": { "Mix": 100 } }]));
    assert_eq!(master_off, none);
    // A value outside 0..1 is pulled back, not an error.
    let over = render(&mut m, "over", verb(json!(7)), json!([]));
    assert_eq!(over, full);
}

#[test]
fn folders_the_user_added_are_searched_for_plugins() {
    let t = tempfile::tempdir().unwrap();
    let extras = t.path().join("My Plugins").join("Vendor");
    fs::create_dir_all(&extras).unwrap();
    fs::write(extras.join("Zed Synth.vst3"), b"not a real plugin").unwrap();
    let config = t.path().join("config");
    fs::create_dir_all(&config).unwrap();

    let ids = |m: &mut Mcp| -> Vec<String> {
        let r = m.tool("ghostnote_instruments", json!({}));
        r["structuredContent"]["vst_plugins"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap().to_string()).collect()
    };

    // Not listed yet: nobody has told Ghostnote about the folder.
    assert!(!ids(&mut Mcp::start_with_config(Some(&config))).contains(&"ext.vst3.zed-synth".to_string()));

    // Listed in the settings file (as the app writes it), the plugin is found, in a subfolder too.
    fs::write(config.join("plugin-folders.txt"), format!("# folders\n{}\n", t.path().join("My Plugins").display())).unwrap();
    let mut m = Mcp::start_with_config(Some(&config));
    assert!(ids(&mut m).contains(&"ext.vst3.zed-synth".to_string()));

    // And a song can name it; it is a VST, so the renderer says it cannot play it.
    let r = m.tool("ghostnote_compose", json!({
        "project": t.path().join("zed.gnote"),
        "channels": [{ "name": "Lead", "instrument": "zed synth" }],
        "patterns": [{ "name": "A", "notes": [{ "channel": "Lead", "pitch": "C4", "start": 0 }] }],
    }));
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(r["structuredContent"]["channels"][0]["renders_here"], false);
    assert!(r["structuredContent"]["warnings"][0].as_str().unwrap().contains("VST"));

    // Taking the folder out of the list stops the search.
    fs::write(config.join("plugin-folders.txt"), "").unwrap();
    assert!(!ids(&mut Mcp::start_with_config(Some(&config))).contains(&"ext.vst3.zed-synth".to_string()));
}

/// Loudness of the first and last quarter of a 24-bit stereo WAV this tool wrote.
fn ends(wav: &Path) -> (f32, f32) {
    let bytes = fs::read(wav).unwrap();
    let s: Vec<f32> = bytes[44..].chunks_exact(3).map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0).collect();
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    (rms(&s[..s.len() / 4]), rms(&s[s.len() * 3 / 4..]))
}

/// Two bars of eighth notes on one channel, with whatever else a test adds.
fn eighths(dir: &Path, name: &str, channel: Value, more: Value) -> (Value, PathBuf) {
    let wav = dir.join(format!("{name}.wav"));
    let mut ch = json!({ "name": "A", "instrument": "pluck" });
    ch.as_object_mut().unwrap().extend(channel.as_object().unwrap().clone());
    let mut song = json!({
        "project": dir.join(format!("{name}.gnote")),
        "render_to": wav,
        "channels": [ch],
        "patterns": [{ "name": "P", "bars": 2, "notes": (0..16).map(|i| json!({ "channel": "A", "pitch": "E3", "start": i * 2, "length": 1.5 })).collect::<Vec<_>>() }],
    });
    song.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    (song, wav)
}

#[test]
fn humanize_moves_notes_the_same_way_every_time() {
    let t = tempfile::tempdir().unwrap();
    let mut m = Mcp::start();
    let mut render = |name: &str, channel: Value| {
        let (song, wav) = eighths(t.path(), name, channel, json!({}));
        let r = m.tool("ghostnote_compose", song);
        assert_eq!(r["isError"], false, "{r}");
        fs::read(wav).unwrap()
    };
    let exact = render("exact", json!({}));
    assert_eq!(render("zero", json!({ "humanize": 0 })), exact, "0 leaves the notes alone");
    let human = render("human", json!({ "humanize": 0.5 }));
    assert_ne!(human, exact);
    assert_eq!(render("again", json!({ "humanize": 0.5 })), human);
}

#[test]
fn automation_fades_a_channel_a_bus_and_the_master() {
    let t = tempfile::tempdir().unwrap();
    let mut m = Mcp::start();
    let cases = [
        ("channel", json!({}), json!({ "automation": [{ "channel": "A", "points": [[0, 0.05], [2, 1.0]] }] })),
        ("master", json!({}), json!({ "automation": [{ "points": [[0, 0.05], [2, 1.0]] }] })),
        ("bus", json!({ "bus": "Band" }), json!({ "buses": [{ "name": "Band" }], "automation": [{ "bus": "Band", "points": [[0, 0.05], [2, 1.0]] }] })),
    ];
    for (name, channel, more) in cases {
        let (song, wav) = eighths(t.path(), name, channel, more);
        let r = m.tool("ghostnote_compose", song);
        assert_eq!(r["isError"], false, "{name}: {r}");
        let (start, end) = ends(&wav);
        assert!(end > start * 3.0, "{name}: {start} to {end}");
        let info = m.tool("ghostnote_info", json!({ "project": t.path().join(format!("{name}.gnote")) }));
        assert_eq!(info["structuredContent"]["automation_clips"], 1);
    }
    // A parameter of the instrument, in its own unit.
    let mut tone = |name: &str, more: Value| {
        let (song, wav) = eighths(t.path(), name, json!({ "params": { "Tone": 8000 } }), more);
        let r = m.tool("ghostnote_compose", song);
        assert_eq!(r["isError"], false, "{r}");
        fs::read(wav).unwrap()
    };
    let still = tone("still", json!({}));
    let to = |hz: f32| json!({ "automation": [{ "channel": "A", "param": "Tone", "points": [[0, 8000], [2, hz]], "shape": "smooth" }] });
    assert!(tone("darker", to(500.0)) != still, "the tone did not move");
    for (more, says) in [
        (json!({ "automation": [{ "channel": "Nobody", "points": [[0, 0], [1, 1]] }] }), "no channel named"),
        (json!({ "automation": [{ "channel": "A", "param": "Wobble", "points": [[0, 0], [1, 1]] }] }), "no parameter `Wobble`"),
        (json!({ "automation": [{ "channel": "A", "points": [[2, 0], [1, 1]] }] }), "in order"),
        (json!({ "automation": [{ "param": "pan", "points": [[0, 0], [1, 1]] }] }), "needs a `channel`"),
    ] {
        let (song, _) = eighths(t.path(), "bad", json!({}), more);
        let r = m.tool("ghostnote_compose", song);
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"].as_str().unwrap().contains(says), "{r}");
    }
}

#[test]
fn a_recording_is_placed_as_an_audio_clip_whole_or_from_an_offset() {
    let t = tempfile::tempdir().unwrap();
    let mut m = Mcp::start();
    // Three bars at 120 bpm, longer than a pattern's notes can be: silence, a tone, silence.
    let file = t.path().join("voice.wav");
    write_wav(&file, 8000, (0..48_000).map(|i| if (16_000..32_000).contains(&i) { ((i as f32 * 0.35).sin() * 12_000.0) as i16 } else { 0 }).collect());
    let mut song = |name: &str, clips: Value| {
        let wav = t.path().join(format!("{name}.wav.out.wav"));
        let r = m.tool("ghostnote_compose", json!({
            "project": t.path().join(format!("{name}.gnote")), "render_to": wav, "bpm": 120,
            "channels": [{ "name": "Voice", "sample": file }, { "name": "Pluck", "instrument": "pluck" }], "patterns": [], "arrangement": clips,
        }));
        (r, wav)
    };
    // Level of each bar, as heard or not.
    let heard = |wav: &Path, bars: usize| -> Vec<bool> {
        let bytes = fs::read(wav).unwrap();
        let s: Vec<f32> = bytes[44..].chunks_exact(6).map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0).collect();
        (0..bars).map(|b| s[b * 88_200 + 4410..(b + 1) * 88_200 - 4410].iter().map(|v| v.abs()).fold(0.0, f32::max) > 0.05).collect()
    };
    let (r, wav) = song("whole", json!([{ "channel": "Voice", "bar": 1 }]));
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(r["structuredContent"]["bars"], 4.0, "one empty bar and the whole file");
    assert_eq!(heard(&wav, 4), [false, false, true, false]);
    let (r, wav) = song("parts", json!([{ "channel": "voice", "bar": 0, "offset": 1, "bars": 1 }, { "channel": "Voice", "bar": 2, "offset": 1.5 }]));
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(heard(&wav, 3), [true, false, true]);
    for (clip, says) in [
        (json!({ "channel": "Voice", "bar": 0, "offset": 3 }), "inside the file"),
        (json!({ "channel": "Pluck", "bar": 0 }), "no `sample`"),
        (json!({ "channel": "Nobody", "bar": 0 }), "no channel named"),
        (json!({ "channel": "Voice", "pattern": "P", "bar": 0 }), "give a `pattern`"),
    ] {
        let (r, _) = song("wrong", json!([clip]));
        assert_eq!(r["isError"], true);
        assert!(r.to_string().contains(says), "{r}");
    }
}

#[test]
fn channels_on_a_bus_share_its_mixer_track_and_effects() {
    let t = tempfile::tempdir().unwrap();
    let mut m = Mcp::start();
    let song = |effects: Value, kick_fx: Value| {
        json!({
            "project": t.path().join("kit.gnote"),
            "overwrite": true,
            "channels": [
                { "name": "Kick", "instrument": "kick", "bus": "Drums", "effects": kick_fx },
                { "name": "Lead", "instrument": "pluck" },
                { "name": "Snare", "instrument": "snare", "bus": "drums" },
            ],
            "buses": [{ "name": "Drums", "volume": 0.7, "effects": effects }],
            "patterns": [{ "name": "P", "hits": { "Kick": "x...", "Snare": "....x...", "Lead": "x" } }],
        })
    };
    let r = m.tool("ghostnote_compose", song(json!([{ "plugin": "compressor" }]), json!([])));
    assert_eq!(r["isError"], false, "{r}");
    let info = m.tool("ghostnote_info", json!({ "project": t.path().join("kit.gnote") }));
    let track = |i: usize| info["structuredContent"]["channels"][i]["mixer_track"].as_u64().unwrap();
    assert_eq!(track(0), track(2));
    assert_ne!(track(0), track(1));
    let clash = m.tool("ghostnote_compose", song(json!([]), json!([{ "plugin": "reverb" }])));
    assert!(clash["content"][0]["text"].as_str().unwrap().contains("on the bus"), "{clash}");
}

/// Runs against the real Ghostnote Guitar, so build that first: `npm run build-guitar` in `ui/`,
/// then `cargo test -p ghostnote-cli -- --ignored`.
#[test]
#[ignore = "needs plugins/vst3/Ghostnote Guitar.vst3 (npm run build-guitar)"]
fn a_vst_is_described_set_up_and_rendered() {
    let t = tempfile::tempdir().unwrap();
    let mut cmd = bin();
    cmd.env("GHOSTNOTE_PLUGINS", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
    let mut child = cmd.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    let mut m = Mcp { child, out, next: 1 };

    let r = m.tool("ghostnote_plugin", json!({ "plugin": "ghostnote guitar" }));
    assert_eq!(r["isError"], false, "{r}");
    let about = &r["structuredContent"];
    assert_eq!(about["kind"], "instrument");
    assert!(about["presets"].as_array().unwrap().contains(&json!("Crunch Rhythm")));
    let amp = about["params"].as_array().unwrap().iter().find(|p| p["name"] == "Amp").unwrap();
    assert_eq!(amp["choices"], json!(["Direct", "Clean", "Crunch", "Lead"]));

    let guitar = |over: Value| {
        let mut ch = json!({ "instrument": "Ghostnote Guitar" });
        ch.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        ch
    };
    let mut level = |name: &str, over: Value, more: Value| {
        let (song, wav) = eighths(t.path(), name, guitar(over), more);
        let r = m.tool("ghostnote_compose", song);
        assert_eq!(r["isError"], false, "{name}: {r}");
        assert_eq!(r["structuredContent"]["warnings"], json!([]));
        assert_eq!(r["structuredContent"]["channels"][0]["renders_here"], true);
        (fs::read(&wav).unwrap(), ends(&wav))
    };
    let (crunch, (loud, _)) = level("crunch", json!({ "preset": "Crunch Rhythm" }), json!({}));
    assert!(loud > 0.005, "the VST is silent: {loud}");
    assert_ne!(level("clean", json!({ "preset": "Clean Chime" }), json!({})).0, crunch, "the preset makes no difference");
    // Text and the same value as a number are one and the same; text in the plugin's own unit works too.
    let word = level("word", json!({ "params": { "Amp": "Lead" } }), json!({})).0;
    assert_eq!(level("number", json!({ "params": { "Amp": 1.0 } }), json!({})).0, word);
    let (_, (quiet, _)) = level("quiet", json!({ "preset": "Crunch Rhythm", "params": { "Volume": "-30" } }), json!({}));
    assert!(quiet < loud * 0.1, "{quiet} vs {loud}");
    // The plugin's parameters can move, written its way.
    let (_, (start, end)) = level("swell", json!({}), json!({ "automation": [{ "channel": "A", "param": "Amp Level", "points": [[0, "-24"], [2, "0"]] }] }));
    assert!(end > start * 3.0, "{start} to {end}");

    for (over, says) in [
        (json!({ "preset": "Kazoo" }), "no preset `Kazoo`"),
        (json!({ "params": { "Amp Gain": 65 } }), "write it as text"),
        (json!({ "params": { "Amp": "Loud" } }), "one of: Direct"),
    ] {
        let (song, _) = eighths(t.path(), "bad", guitar(over), json!({}));
        let r = m.tool("ghostnote_compose", song);
        assert!(r["content"][0]["text"].as_str().unwrap().contains(says), "{r}");
    }
}
