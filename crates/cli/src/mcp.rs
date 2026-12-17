//! A Model Context Protocol server over standard input and output, so an agent can inspect,
//! render and export Ghostnote projects. One JSON-RPC message per line (the MCP stdio transport).
//!
//! The tools are the same operations as the command line (see [`crate::ops`]). Tools that write
//! files refuse to overwrite unless the call says `overwrite: true`.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::ops;

const SUPPORTED: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Ghostnote is a DAW whose projects are folders (ghostnote.toml). Every tool takes \
`project`: the project folder. Use ghostnote_info to see what is in a project, ghostnote_validate to check it \
can be played, ghostnote_render / ghostnote_stems / ghostnote_loudness for audio, ghostnote_midi_export and \
ghostnote_midi_import for MIDI, and ghostnote_plugins / ghostnote_install_plugins for plugins the project \
needs. VST2/VST3 plugins are not rendered by this server yet; channels that use them are reported as warnings.";

/// Runs the server until the input closes.
pub fn serve(input: impl BufRead, mut output: impl Write, plugins_dir: &Path) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle(&line, plugins_dir) {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Answers one message. Notifications (no `id`) get no answer.
pub fn handle(line: &str, plugins_dir: &Path) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
    };
    if msg.is_array() {
        return Some(error(Value::Null, -32600, "batches are not supported"));
    }
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let Some(id) = id else {
        return None; // a notification such as notifications/initialized
    };
    if method.is_empty() {
        return Some(error(id, -32600, "invalid request: no method"));
    }
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = if SUPPORTED.contains(&asked) { asked } else { SUPPORTED[0] };
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "ghostnote", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => call(&params, plugins_dir),
        _ => return Some(error(id, -32601, &format!("method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
}

fn error(id: Value, code: i32, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

/* ------------------------------------------------------------------ tools */

fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn tools() -> Value {
    let project = json!({ "type": "string", "description": "Path to the project folder (or its ghostnote.toml, or a legacy .dsp file)." });
    let overwrite = json!({ "type": "boolean", "description": "Replace the output if it already exists. Default false." });
    let rate = json!({ "type": "integer", "minimum": 22050, "maximum": 192000, "description": "Sample rate in Hz. Default 44100." });
    let bits = json!({ "type": "integer", "enum": [16, 24, 32], "description": "WAV bit depth (32 is float). Default 24." });
    json!([
        {
            "name": "ghostnote_info",
            "description": "Summarize a project: tempo, channels and their plugins, patterns, arrangement length and automation.",
            "inputSchema": schema(json!({ "project": project }), &["project"]),
            "annotations": { "readOnlyHint": true, "idempotentHint": true }
        },
        {
            "name": "ghostnote_validate",
            "description": "Check that a project loads and that every plugin, sample and effect it uses can be played from here. Returns errors and warnings.",
            "inputSchema": schema(json!({ "project": project }), &["project"]),
            "annotations": { "readOnlyHint": true, "idempotentHint": true }
        },
        {
            "name": "ghostnote_render",
            "description": "Render the arrangement to an audio file. The format follows the extension: .wav or .mp3. Returns the length and the loudness (LUFS, peak).",
            "inputSchema": schema(json!({
                "project": project,
                "output": { "type": "string", "description": "Output file, ending in .wav or .mp3." },
                "sample_rate": rate,
                "bits": bits,
                "kbps": { "type": "integer", "enum": [128, 160, 192, 224, 256, 320], "description": "MP3 bitrate. Default 320." },
                "overwrite": overwrite
            }), &["project", "output"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false }
        },
        {
            "name": "ghostnote_stems",
            "description": "Export one WAV per mixer track, all the same length, into a folder.",
            "inputSchema": schema(json!({
                "project": project,
                "output_dir": { "type": "string", "description": "Folder for the stems; created if missing." },
                "sample_rate": rate,
                "bits": bits,
                "overwrite": overwrite
            }), &["project", "output_dir"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false }
        },
        {
            "name": "ghostnote_loudness",
            "description": "Render the arrangement in memory and measure its loudness (integrated, momentary and short-term LUFS, peak). Writes nothing.",
            "inputSchema": schema(json!({ "project": project, "sample_rate": rate }), &["project"]),
            "annotations": { "readOnlyHint": true, "idempotentHint": true }
        },
        {
            "name": "ghostnote_midi_export",
            "description": "Write the song, or one pattern, as a Standard MIDI file.",
            "inputSchema": schema(json!({
                "project": project,
                "output": { "type": "string", "description": "Output .mid file." },
                "pattern": { "type": "integer", "minimum": 1, "description": "Export only this pattern (1-based). Default: the whole song." },
                "overwrite": overwrite
            }), &["project", "output"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false }
        },
        {
            "name": "ghostnote_midi_import",
            "description": "Add a MIDI file to a project folder as a new pattern, with one instrument per track, and save the project. Changes the project on disk.",
            "inputSchema": schema(json!({
                "project": project,
                "midi_file": { "type": "string", "description": "The .mid file to import." },
                "save": { "type": "boolean", "description": "Write the changed project back to its folder. Default true; false only previews the result." }
            }), &["project", "midi_file"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false }
        },
        {
            "name": "ghostnote_plugins",
            "description": "List the plugins a project names that this computer lacks, and whether each can be downloaded or must be installed by hand.",
            "inputSchema": schema(json!({ "project": project }), &["project"]),
            "annotations": { "readOnlyHint": true, "idempotentHint": true }
        },
        {
            "name": "ghostnote_install_plugins",
            "description": "Download open-source plugins the project needs, by id (see ghostnote_plugins). Each download is checked against a pinned SHA-256 before anything is installed. Uses the network.",
            "inputSchema": schema(json!({
                "project": project,
                "ids": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Plugin ids such as ext.vst3.dexed." }
            }), &["project", "ids"]),
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true }
        }
    ])
}

fn call(params: &Value, plugins_dir: &Path) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    match run(name, &args, plugins_dir) {
        Ok(value) => {
            let text = serde_json::to_string_pretty(&value).unwrap_or_default();
            json!({ "content": [{ "type": "text", "text": text }], "structuredContent": value, "isError": false })
        }
        Err(message) => json!({ "content": [{ "type": "text", "text": message }], "isError": true }),
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| format!("`{key}` is required (a string)"))
}

fn number(args: &Value, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| format!("`{key}` must be a whole number")),
    }
}

fn flag(args: &Value, key: &str, default: bool) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_bool().ok_or_else(|| format!("`{key}` must be true or false")),
    }
}

fn to_json<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

fn run(name: &str, args: &Value, plugins_dir: &Path) -> Result<Value, String> {
    let project = PathBuf::from(text(args, "project")?);
    let mut quiet = |_: f32| {};
    match name {
        "ghostnote_info" => to_json(ops::info(&ops::load_project(&project)?)),
        "ghostnote_validate" => {
            let l = ops::load_project(&project)?;
            to_json(ops::validate(&l, &ops::Headless::new(plugins_dir)))
        }
        "ghostnote_render" => {
            let l = ops::load_project(&project)?;
            let out = PathBuf::from(text(args, "output")?);
            let opts = ops::RenderOptions::for_file(&out, number(args, "sample_rate")?.map(|n| n as u32), number(args, "bits")?.map(|n| n as u16), number(args, "kbps")?.map(|n| n as u16))?;
            let mut h = ops::Headless::new(plugins_dir);
            to_json(ops::render(&l, &mut h, &out, opts, flag(args, "overwrite", false)?, &mut quiet)?)
        }
        "ghostnote_stems" => {
            let l = ops::load_project(&project)?;
            let dir = PathBuf::from(text(args, "output_dir")?);
            let mut h = ops::Headless::new(plugins_dir);
            to_json(ops::stems(&l, &mut h, &dir, number(args, "sample_rate")?.unwrap_or(44_100) as u32, number(args, "bits")?.unwrap_or(24) as u16, flag(args, "overwrite", false)?, &mut quiet)?)
        }
        "ghostnote_loudness" => {
            let l = ops::load_project(&project)?;
            let mut h = ops::Headless::new(plugins_dir);
            let (report, warnings) = ops::loudness(&l, &mut h, number(args, "sample_rate")?.unwrap_or(44_100) as u32, &mut quiet)?;
            Ok(json!({ "loudness": report, "warnings": warnings }))
        }
        "ghostnote_midi_export" => {
            let l = ops::load_project(&project)?;
            let pattern = number(args, "pattern")?.map(|n| n as usize);
            to_json(ops::midi_export(&l, Path::new(text(args, "output")?), pattern, flag(args, "overwrite", false)?)?)
        }
        "ghostnote_midi_import" => {
            let mut l = ops::load_project(&project)?;
            let mut h = ops::Headless::new(plugins_dir);
            to_json(ops::midi_import(&mut l, &mut h, Path::new(text(args, "midi_file")?), flag(args, "save", true)?)?)
        }
        "ghostnote_plugins" => {
            let l = ops::load_project(&project)?;
            to_json(ops::plugin_needs(&l, &ops::Headless::new(plugins_dir))?)
        }
        "ghostnote_install_plugins" => {
            let l = ops::load_project(&project)?;
            let ids: Vec<String> = args
                .get("ids")
                .and_then(Value::as_array)
                .ok_or("`ids` is required (a list of plugin ids)")?
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            if ids.is_empty() {
                return Err("`ids` must name at least one plugin".into());
            }
            to_json(ops::plugin_install(&l, &ops::Headless::new(plugins_dir), &ids, &mut |_, _, _| {})?)
        }
        other => Err(format!("unknown tool: {other}")),
    }
}
