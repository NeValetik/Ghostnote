//! Lets agents such as Claude Code work in the open project.
//!
//! An agent starts this program as `mcp` (see [`run_if_asked`]); that process speaks MCP with the
//! agent and does the slow work. It reaches the window through a socket served here, on this
//! computer only and with a secret from a file only the user can read. Nothing listens until the
//! user lets agents in. See `ghostnote_cli::live` for the other end.

use std::collections::VecDeque;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine::{Project, RecordPhase};
use ghostnote_cli::live::{Endpoint, endpoint_file};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};

use super::{AppState, update_channel_ids};

/// Calls remembered for the list in the window.
const KEEP: usize = 100;
/// A request holds a whole project at most.
const MAX_REQUEST: u64 = 64 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 16;

type Reply = Result<Value, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    #[default]
    Off,
    Read,
    Change,
}

impl Access {
    /// Whether an agent may do this now.
    fn check(self, op: &str) -> Result<(), String> {
        match (self, op) {
            (Access::Off, _) => Err("The user does not let agents in right now.".into()),
            (Access::Read, "apply" | "run") => {
                Err("The user lets agents look but not change anything. They can allow it in Ghostnote under Settings > Agents.".into())
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Call {
    id: u64,
    /// Milliseconds since the epoch.
    time: u64,
    client: String,
    tool: String,
    error: Option<String>,
}

#[derive(Default)]
pub struct Agents {
    access: Mutex<Access>,
    server: Mutex<Option<Server>>,
    calls: Mutex<VecDeque<Call>>,
    next: AtomicU64,
    /// Questions the window has not answered yet.
    waiting: Mutex<Vec<(u64, mpsc::Sender<Reply>)>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentsState {
    access: Access,
    /// Newest first.
    calls: Vec<Call>,
}

/* ================================================================= the socket */

type Handler = Arc<dyn Fn(&str, Value) -> Reply + Send + Sync>;

/// A listener on this computer that answers one line of JSON per connection. Stops when dropped.
struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
}

impl Server {
    fn start(token: String, handler: Handler) -> std::io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new().name("agents".into()).spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let Ok(stream) = stream else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if open.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                    open.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let (token, handler, mine) = (token.clone(), Arc::clone(&handler), Arc::clone(&open));
                let done = move || {
                    let _ = answer(stream, &token, &handler);
                    mine.fetch_sub(1, Ordering::AcqRel);
                };
                if std::thread::Builder::new().name("agent-call".into()).spawn(done).is_err() {
                    open.fetch_sub(1, Ordering::AcqRel);
                }
            }
        })?;
        Ok(Server { port, stop })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Wakes the listener so that it sees the flag.
        let _ = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.port).into(), Duration::from_millis(200));
    }
}

fn answer(stream: TcpStream, token: &str, handler: &Handler) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_REQUEST)).read_line(&mut line)?;
    // Anything without the secret gets no answer at all.
    let Ok(mut request) = serde_json::from_str::<Value>(&line) else { return Ok(()) };
    if !request["token"].as_str().is_some_and(|t| same(t, token)) {
        return Ok(());
    }
    let op = request["op"].as_str().unwrap_or_default().to_string();
    request["token"].take();
    let reply = match handler(&op, request) {
        Ok(ok) => json!({ "ok": ok }),
        Err(error) => json!({ "error": error }),
    };
    let mut out = &stream;
    writeln!(out, "{reply}")?;
    out.flush()
}

/// Compares without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes a file that only the user can read, all of it or nothing.
fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = file.with_extension("part");
    let _ = fs::remove_file(&part);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&part)?.write_all(text.as_bytes())?;
    fs::rename(&part, file)
}

/* ================================================================= letting agents in */

fn access_file() -> Option<PathBuf> {
    endpoint_file().map(|f| f.with_file_name("agent-access.json"))
}

/// At startup: as the user left it.
pub fn start(app: &AppHandle) {
    let saved = access_file().and_then(|f| fs::read(f).ok()).and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    if let Err(e) = switch(app, saved) {
        log::warn!("Agents can't connect: {e}");
    }
}

/// When the app closes.
pub fn stop(app: &AppHandle) {
    let _ = switch(app, Access::Off);
}

fn switch(app: &AppHandle, access: Access) -> Result<(), String> {
    let agents = app.state::<Agents>();
    let mut server = agents.server.lock().map_err(|e| e.to_string())?;
    if access == Access::Off {
        if server.take().is_some()
            && let Some(file) = endpoint_file()
        {
            let _ = fs::remove_file(file);
        }
    } else if server.is_none() {
        let token = new_token()?;
        let handle = app.clone();
        let started = Server::start(token.clone(), Arc::new(move |op, body| handle_request(&handle, op, body))).map_err(|e| e.to_string())?;
        let file = endpoint_file().ok_or("this computer has no per-user settings folder")?;
        let text = serde_json::to_string(&Endpoint { port: started.port, token }).map_err(|e| e.to_string())?;
        write_private(&file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
        *server = Some(started);
    }
    *agents.access.lock().map_err(|e| e.to_string())? = access;
    Ok(())
}

fn state_of(agents: &Agents) -> AgentsState {
    AgentsState {
        access: agents.access.lock().map(|a| *a).unwrap_or_default(),
        calls: agents.calls.lock().map(|c| c.iter().cloned().collect()).unwrap_or_default(),
    }
}

#[tauri::command]
pub fn agents_state(agents: State<Agents>) -> AgentsState {
    state_of(&agents)
}

#[tauri::command]
pub fn agents_set_access(app: AppHandle, agents: State<Agents>, access: Access) -> Result<AgentsState, String> {
    switch(&app, access)?;
    if let Some(file) = access_file() {
        write_private(&file, &serde_json::to_string(&access).map_err(|e| e.to_string())?).map_err(|e| format!("Could not save it for the next start: {e}"))?;
    }
    Ok(state_of(&agents))
}

/// The window's answer to an `agent-request`.
#[tauri::command]
pub fn agents_reply(agents: State<Agents>, id: u64, ok: Option<Value>, error: Option<String>) {
    let Ok(mut waiting) = agents.waiting.lock() else { return };
    if let Some(at) = waiting.iter().position(|(w, _)| *w == id) {
        let _ = waiting.remove(at).1.send(error.map_or(Ok(ok.unwrap_or_default()), Err));
    }
}

/* ================================================================= what agents ask for */

fn handle_request(app: &AppHandle, op: &str, mut body: Value) -> Reply {
    let agents = app.state::<Agents>();
    agents.access.lock().map_err(|e| e.to_string())?.check(op)?;
    let client = client_name(body["client"].as_str().unwrap_or_default());
    match op {
        "project" => {
            let state = app.state::<AppState>();
            let daw = state.daw.lock().map_err(|e| e.to_string())?;
            let file = daw.document.as_ref().map(|d| d.path().to_string_lossy().into_owned());
            Ok(json!({ "project": daw.project, "revision": revision(&daw.project), "file": file }))
        }
        "apply" => {
            let project: Project = serde_json::from_value(body["project"].take()).map_err(|e| e.to_string())?;
            let seen = body["revision"].as_str().unwrap_or_default().to_string();
            let label: String = body["label"].as_str().unwrap_or("Change").chars().take(80).collect();
            let (send, receive) = mpsc::channel();
            let handle = app.clone();
            // Plugins have to be made on the main thread.
            app.run_on_main_thread(move || {
                let _ = send.send(apply(&handle, project, &seen, &format!("{client}: {label}")));
            })
            .map_err(|e| e.to_string())?;
            receive.recv_timeout(Duration::from_secs(50)).map_err(|_| "Ghostnote is busy; look at the state before trying again".to_string())?
        }
        "log" => {
            let call = Call {
                id: agents.next.fetch_add(1, Ordering::Relaxed),
                time: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64),
                client,
                tool: body["tool"].as_str().unwrap_or_default().chars().take(40).collect(),
                error: body["error"].as_str().map(|e| e.chars().take(300).collect()),
            };
            if let Ok(mut calls) = agents.calls.lock() {
                calls.push_front(call);
                calls.truncate(KEEP);
            }
            let _ = app.emit("agents", state_of(&agents));
            Ok(Value::Null)
        }
        "actions" | "run" => ask_window(app, &agents, op, body["id"].take()),
        _ => Err(format!("this version of Ghostnote does not know `{op}`; restart the agent")),
    }
}

fn client_name(raw: &str) -> String {
    match raw {
        "claude-code" => "Claude Code".into(),
        "claude-ai" => "Claude".into(),
        "" => "Agent".into(),
        other => other.chars().filter(|c| !c.is_control()).take(40).collect(),
    }
}

/// Changes whenever the song does, but not when the user only looks at another pattern.
fn revision(project: &Project) -> String {
    let mut song = project.clone();
    song.active_pattern = 0;
    song.metronome = false;
    let mut h = DefaultHasher::new();
    song.to_json().unwrap_or_default().hash(&mut h);
    format!("{:016x}", h.finish())
}

fn apply(app: &AppHandle, mut project: Project, seen: &str, label: &str) -> Reply {
    let state = app.state::<AppState>();
    if state.telemetry.record_phase() != RecordPhase::Off {
        return Err("The user is recording. Try again when they have stopped.".into());
    }
    if project.patterns.is_empty() || project.channels.is_empty() {
        return Err("A project needs a channel and a pattern".into());
    }
    let mut daw = state.daw.lock().map_err(|e| e.to_string())?;
    if revision(&daw.project) != seen {
        return Ok(json!({ "applied": false }));
    }
    // Leave the user where they are.
    let at = daw.project.active_pattern;
    if project.patterns.get(at).is_some_and(|p| daw.project.patterns.get(at).is_some_and(|q| p.name == q.name)) {
        project.active_pattern = at;
    }
    project.metronome = daw.project.metronome;
    daw.apply_project(project);
    update_channel_ids(&state, &daw.project);
    let _ = app.emit("agent-project", json!({ "project": daw.project, "label": label }));
    Ok(json!({ "applied": true }))
}

/// Commands and dialogs live in the window, so it is the one to list and run them.
fn ask_window(app: &AppHandle, agents: &Agents, op: &str, action: Value) -> Reply {
    let id = agents.next.fetch_add(1, Ordering::Relaxed);
    let (send, receive) = mpsc::channel();
    agents.waiting.lock().map_err(|e| e.to_string())?.push((id, send));
    let asked = app.emit("agent-request", json!({ "id": id, "op": op, "action": action }));
    let reply = receive.recv_timeout(Duration::from_secs(10));
    if let Ok(mut waiting) = agents.waiting.lock() {
        waiting.retain(|(w, _)| *w != id);
    }
    asked.map_err(|e| e.to_string())?;
    reply.map_err(|_| "The Ghostnote window did not answer".to_string())?
}

/* ================================================================= the process agents start */

/// `mcp [--plugins <folder>]` turns this process into the MCP server agents talk to. True when it
/// did, and the program should end.
pub fn run_if_asked() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("mcp") {
        return false;
    }
    let _ = env_logger::try_init();
    let plugins = args.iter().position(|a| a == "--plugins").and_then(|i| args.get(i + 1)).map_or_else(super::resolve_plugins_dir, PathBuf::from);
    if let Err(e) = ghostnote_cli::output::claim().and_then(|()| ghostnote_cli::mcp::serve(std::io::stdin().lock(), ghostnote_cli::output::writer(), &plugins)) {
        eprintln!("ghostnote mcp: {e}");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(port: u16, text: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        writeln!(s, "{text}").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn only_those_with_the_secret_get_an_answer() {
        let server = Server::start("secret".into(), Arc::new(|op, _| if op == "hi" { Ok(json!(1)) } else { Err("no".into()) })).unwrap();
        assert_eq!(send(server.port, r#"{"token":"secret","op":"hi"}"#).trim(), r#"{"ok":1}"#);
        assert_eq!(send(server.port, r#"{"token":"secret","op":"x"}"#).trim(), r#"{"error":"no"}"#);
        assert_eq!(send(server.port, r#"{"token":"secreT","op":"hi"}"#), "");
        assert_eq!(send(server.port, "POST / HTTP/1.1"), "");
        let port = server.port;
        drop(server);
        std::thread::sleep(Duration::from_millis(100));
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }

    #[test]
    fn looking_is_not_changing() {
        assert!(Access::Off.check("project").is_err());
        assert!(Access::Read.check("project").is_ok() && Access::Read.check("actions").is_ok());
        assert!(Access::Read.check("apply").is_err() && Access::Read.check("run").is_err());
        assert!(Access::Change.check("apply").is_ok());
    }

    #[test]
    fn looking_at_another_pattern_is_the_same_song() {
        let mut p = Project::starter();
        let before = revision(&p);
        p.active_pattern = 1;
        assert_eq!(revision(&p), before);
        p.bpm += 1.0;
        assert_ne!(revision(&p), before);
    }

    #[cfg(unix)]
    #[test]
    fn the_secret_is_for_the_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a/agents.json");
        write_private(&file, "x").unwrap();
        write_private(&file, "y").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "y");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert!(a.len() == 64 && a != b);
    }
}
