//! The tools for the open project, against a stand-in for the app: one line of JSON each way, as in
//! `crates/tauri-app/src/agents.rs`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use engine::Project;
use ghostnote_cli::{live::Endpoint, mcp};
use serde_json::{Value, json};

#[derive(Default)]
struct App {
    song: Option<Project>,
    revision: u64,
    /// How many times the user gets in first.
    busy: u32,
    labels: Vec<String>,
    log: Vec<Value>,
}

fn call(tool: &str, args: Value) -> (bool, Value) {
    let line = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": format!("ghostnote_app_{tool}"), "arguments": args } }).to_string();
    let reply: Value = serde_json::from_str(&mcp::handle(&line, Path::new("no-plugins")).unwrap()).unwrap();
    let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default();
    (reply["result"]["isError"] == true, serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
}

#[test]
fn an_agent_works_in_the_open_project() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: this is the only test in this program, and nothing else runs yet.
    unsafe { std::env::set_var("GHOSTNOTE_CONFIG_DIR", dir.path()) };

    let (failed, said) = call("state", json!({}));
    assert!(failed && said.as_str().unwrap().contains("Allow agents"), "{said}");

    let app = Arc::new(Mutex::new(App { song: Some(Project::starter()), ..App::default() }));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = Endpoint { port: listener.local_addr().unwrap().port(), token: "t".into() };
    std::fs::write(dir.path().join("agents.json"), serde_json::to_string(&endpoint).unwrap()).unwrap();
    let served = Arc::clone(&app);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let mut ask: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(ask["token"], "t");
            let mut app = served.lock().unwrap();
            let ok = match ask["op"].as_str().unwrap() {
                "project" => json!({ "project": app.song, "revision": app.revision.to_string(), "file": null }),
                "apply" if app.busy > 0 => {
                    app.busy -= 1;
                    app.revision += 1;
                    json!({ "applied": false })
                }
                "apply" => {
                    assert_eq!(ask["revision"], app.revision.to_string());
                    app.song = serde_json::from_value(ask["project"].take()).unwrap();
                    app.revision += 1;
                    app.labels.push(ask["label"].as_str().unwrap().into());
                    json!({ "applied": true })
                }
                "log" => {
                    app.log.push(ask);
                    Value::Null
                }
                _ => json!([]),
            };
            writeln!(&stream, "{}", json!({ "ok": ok })).unwrap();
        }
    });

    let (failed, state) = call("state", json!({}));
    assert!(!failed && !state["channels"].as_array().unwrap().is_empty(), "{state}");

    // The user changes something meanwhile: it works from the newer project.
    app.lock().unwrap().busy = 1;
    let (failed, said) = call("edit", json!({ "summary": "Slower", "operations": [{ "op": "set_song", "bpm": 88 }] }));
    assert!(!failed, "{said}");
    assert_eq!(app.lock().unwrap().song.as_ref().unwrap().bpm, 88.0);
    // It gives up rather than overwrite.
    app.lock().unwrap().busy = 9;
    let (failed, said) = call("edit", json!({ "summary": "x", "operations": [{ "op": "set_song", "bpm": 99 }] }));
    assert!(failed && said.as_str().unwrap().contains("Nothing was changed"), "{said}");
    app.lock().unwrap().busy = 0;

    let (failed, said) = call("compose", json!({
        "bpm": 100,
        "channels": [{ "name": "Kick", "instrument": "kick" }],
        "patterns": [{ "name": "A", "hits": { "Kick": "x...x...x...x..." } }],
    }));
    assert!(!failed, "{said}");
    let (failed, said) = call("listen", json!({}));
    assert!(!failed && said["loudness"].is_object(), "{said}");

    let app = app.lock().unwrap();
    assert_eq!(app.song.as_ref().unwrap().channels.len(), 1);
    assert_eq!(app.labels, ["Slower", "Composed a song"]);
    assert_eq!(app.log.len(), 5);
    assert!(app.log[2]["error"].is_string() && app.log[0]["error"].is_null());
}
