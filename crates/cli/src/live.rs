//! Tools for the project that is open in the Ghostnote window.
//!
//! The app listens on this computer only, while the user lets agents in, and leaves its port and a
//! secret in a file only the user can read. A call is one line of JSON each way. Work such as loading
//! plugins happens in this process; the app is handed the finished project and makes it an undo step.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use engine::Project;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ops::{Headless, Loaded, RenderOptions, Result};
use crate::{compose, edit, ops};

/// What the names of these tools start with.
pub const PREFIX: &str = "ghostnote_app_";

const CLOSED: &str = "Ghostnote is not open, or it does not let agents in. Ask the user to open Ghostnote and switch on Settings > Agents > Allow agents.";

/// How to reach the running app.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
}

/// Where the running app leaves its [`Endpoint`].
pub fn endpoint_file() -> Option<PathBuf> {
    vst_host::folders::config_dir().map(|d| d.join("agents.json"))
}

static CLIENT: Mutex<String> = Mutex::new(String::new());

/// The name of the agent, for the app's list of what was done.
pub fn set_client(name: &str) {
    if let Ok(mut c) = CLIENT.lock() {
        *c = name.chars().take(60).collect();
    }
}

fn ask(op: &str, mut body: Value) -> Result<Value> {
    let endpoint: Endpoint = endpoint_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or(CLOSED)?;
    let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, endpoint.port).into(), Duration::from_secs(3)).map_err(|_| CLOSED)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    body["token"] = endpoint.token.into();
    body["op"] = op.into();
    body["client"] = CLIENT.lock().map(|c| c.clone()).unwrap_or_default().into();
    writeln!(stream, "{body}").map_err(|e| format!("Ghostnote did not take the request: {e}"))?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(|e| format!("Ghostnote did not answer: {e}"))?;
    let mut reply: Value = serde_json::from_str(&line).map_err(|_| "Ghostnote closed the connection")?;
    match reply["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(reply["ok"].take()),
    }
}

/// The open project, and the number that tells whether it has changed since.
fn open_project() -> Result<(Project, Value, Value)> {
    let mut reply = ask("project", json!({}))?;
    let project = serde_json::from_value(reply["project"].take()).map_err(|e| format!("the open project can't be read: {e}"))?;
    Ok((project, reply["revision"].take(), reply["file"].take()))
}

/// Changes the open project. If the user changes it at the same time, the work starts over from
/// what it is now.
fn change(label: &str, mut work: impl FnMut(&mut Project) -> Result<Value>) -> Result<Value> {
    for _ in 0..3 {
        let (mut project, revision, _) = open_project()?;
        let result = work(&mut project)?;
        let done = ask("apply", json!({ "project": project, "revision": revision, "label": label }))?;
        if done["applied"] == true {
            return Ok(result);
        }
    }
    Err("The user is changing the project right now. Nothing was changed; try again in a moment.".into())
}

pub fn run(name: &str, args: &Value, plugins_dir: &Path) -> Result<Value> {
    let result = call(name, args, plugins_dir);
    // Only for the list in the app. If that fails, the call itself still counts.
    let _ = ask("log", json!({ "tool": name.trim_start_matches(PREFIX), "error": result.as_ref().err() }));
    result
}

fn call(name: &str, args: &Value, plugins_dir: &Path) -> Result<Value> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
    match name.trim_start_matches(PREFIX) {
        "state" => {
            let (project, _, file) = open_project()?;
            let mut out = edit::describe(&project, text("pattern"))?;
            out["file"] = file;
            Ok(out)
        }
        "edit" => {
            let operations = args.get("operations").cloned().ok_or("`operations` is required (a list)")?;
            let label = text("summary").ok_or("`summary` is required: a few words for the undo history")?;
            change(label, |p| {
                let (done, warnings) = edit::apply(p, operations.clone(), plugins_dir)?;
                Ok(json!({ "done": done, "warnings": warnings }))
            })
        }
        "compose" => {
            let request: compose::Request = serde_json::from_value(args.clone()).map_err(|e| format!("the song description is not valid: {e}"))?;
            if !request.project.is_empty() || request.render_to.is_some() || request.overwrite {
                return Err("`project`, `overwrite` and `render_to` are for files (ghostnote_compose); this writes into the open window".into());
            }
            change("Composed a song", |p| {
                let built = compose::build(&request, &p.name, plugins_dir)?;
                let metronome = p.metronome;
                *p = built.project;
                p.metronome = metronome;
                Ok(json!({ "bars": built.bars, "channels": built.channels, "patterns": built.patterns, "warnings": built.warnings }))
            })
        }
        "listen" => {
            let (project, _, _) = open_project()?;
            let loaded = Loaded { project, dir: PathBuf::new(), document: None, warnings: Vec::new() };
            let mut h = Headless::new(plugins_dir);
            match text("render_to") {
                Some(out) => {
                    let out = PathBuf::from(out);
                    let opts = RenderOptions::for_file(&out, None, None, None)?;
                    let overwrite = args.get("overwrite").and_then(Value::as_bool).unwrap_or(false);
                    serde_json::to_value(ops::render(&loaded, &mut h, &out, opts, overwrite, &mut |_| {})?).map_err(|e| e.to_string())
                }
                None => {
                    let (loudness, warnings) = ops::loudness(&loaded, &mut h, 44_100, &mut |_| {})?;
                    Ok(json!({ "loudness": loudness, "warnings": warnings }))
                }
            }
        }
        "actions" => ask("actions", json!({})),
        "run" => ask("run", json!({ "id": text("id").ok_or("`id` is required (see ghostnote_app_actions)")? })),
        _ => Err(format!("unknown tool: {name}")),
    }
}

const EDIT_HELP: &str = "Change the song open in Ghostnote. All operations are done together as one undo step, or none if one is wrong. \
Channels and patterns are given by name, or by number as \"#2\". Time in a pattern is in 16th notes (16 = a bar), on the playlist in bars. Operations: \
{op:\"set_song\",name?,bpm?,swing?,master_volume?}; \
{op:\"add_channel\",name,instrument|sample,volume?,pan?,preset?,params?,effects?:[{plugin,mix?,params?}]} (instruments and samples: ghostnote_instruments); \
{op:\"set_channel\",channel,name?,volume?,pan?,muted?,solo?,preset?,params?} (parameters: ghostnote_plugin); {op:\"remove_channel\",channel}; \
{op:\"add_pattern\",name,bars? 1-4}; {op:\"rename_pattern\",pattern,name}; {op:\"remove_pattern\",pattern}; \
{op:\"set_notes\",pattern,hits?:{\"Kick\":\"x...x...x...x...\"},notes?:[{channel,pitch:\"C4\" or a list,start,length?,velocity?,strum?}],clear?:[channels],add?} \
replaces what the channels it names had in that pattern, unless add is true; \
{op:\"place_clip\",pattern,bar,bars?,track?}; {op:\"remove_clip\",id}; {op:\"clear_arrangement\"}; \
{op:\"set_tempo_changes\",changes:[{bar,bpm?,signature? like \"3/4\"}]} changes the tempo or time signature on the way and replaces the old changes (a bar on the playlist is always 16 sixteenths, so a 3/4 bar is 0.75 of one); \
{op:\"set_markers\",markers:[{bar,name}]} names the parts of the song (Intro, Verse...) and replaces the old names; \
{op:\"add_effect\",channel? (none = master),plugin,mix?,params?}; {op:\"remove_effect\",channel?,slot}. Volumes: 1 is unchanged, pan -1 to 1.";

pub fn tools() -> Vec<Value> {
    let tool = |name: &str, title: &str, description: &str, props: Value, required: &[&str], read: bool| {
        json!({
            "name": format!("{PREFIX}{name}"),
            "title": title,
            "description": description,
            "inputSchema": { "type": "object", "properties": props, "required": required, "additionalProperties": name == "compose" },
            "annotations": { "readOnlyHint": read, "destructiveHint": false, "openWorldHint": false },
        })
    };
    vec![
        tool("state", "Look at the open song", "The song open in the Ghostnote window: tempo, channels, patterns with their notes, the playlist and effects. Call it first.",
            json!({ "pattern": { "type": "string", "description": "Only list this pattern's notes" } }), &[], true),
        tool("edit", "Change the open song", EDIT_HELP,
            json!({
                "summary": { "type": "string", "description": "A few words for the undo history, such as \"Added a hi-hat\"" },
                "operations": { "type": "array", "items": { "type": "object", "properties": { "op": { "type": "string" } }, "required": ["op"] } },
            }), &["summary", "operations"], false),
        tool("compose", "Write a whole song into the window", "Replaces everything in the open project with a new song (one undo step). Takes the same description as ghostnote_compose, without project, overwrite and render_to. To change a song that is there, use ghostnote_app_edit.",
            json!({ "bpm": { "type": "number" }, "channels": { "type": "array" }, "patterns": { "type": "array" }, "arrangement": { "type": "array" } }), &["channels", "patterns"], false),
        tool("listen", "Measure or render the open song", "Renders the playlist of the open song as it is now and reports its loudness and peaks. With render_to it also writes a .wav or .mp3.",
            json!({ "render_to": { "type": "string" }, "overwrite": { "type": "boolean" } }), &[], false),
        tool("actions", "List what the app can do", "Every command and window of the app, with ids for ghostnote_app_run: play, stop, undo, the mixer, settings, export and so on.", json!({}), &[], true),
        tool("run", "Do something in the app", "Runs a command or opens a window in Ghostnote by its id from ghostnote_app_actions, such as command:transport.play or dialog:export#quality.",
            json!({ "id": { "type": "string" } }), &["id"], false),
    ]
}
