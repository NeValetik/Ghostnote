//! Adding Ghostnote to the agents on this computer: Claude Code and Codex through their own command,
//! the others by adding one entry to their settings file (the old file is kept as `.bak`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use serde_json::{Map, Value, json};
use tauri::State;

use super::AppState;

const NAME: &str = "ghostnote";

enum How {
    /// The client's own command line, by program name.
    Command(&'static str),
    /// A JSON file with the servers under this key.
    File { path: PathBuf, key: &'static str },
}

struct Client {
    id: &'static str,
    label: &'static str,
    how: How,
    /// What to do so the client notices.
    then: &'static str,
}

#[derive(Debug, Serialize)]
pub struct AgentClient {
    id: &'static str,
    label: &'static str,
    installed: bool,
    connected: bool,
    /// The file that would be changed; none when a command is run instead.
    file: Option<String>,
    /// The command that would be run, or the entry that would be added.
    change: String,
    then: &'static str,
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// Where programs keep their settings.
fn settings_root(home: &Path) -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map_or_else(|| home.join("AppData/Roaming"), PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        home.join(".config")
    }
}

fn clients(home: &Path) -> Vec<Client> {
    let root = settings_root(home);
    let file = |path: PathBuf, key| How::File { path, key };
    vec![
        Client { id: "claude-code", label: "Claude Code", how: How::Command("claude"), then: "Start a new Claude Code session. /mcp shows the connection." },
        Client { id: "claude-desktop", label: "Claude Desktop", how: file(root.join("Claude/claude_desktop_config.json"), "mcpServers"), then: "Quit Claude Desktop and open it again." },
        Client { id: "cursor", label: "Cursor", how: file(home.join(".cursor/mcp.json"), "mcpServers"), then: "Switch the server on in Cursor under Settings > MCP." },
        Client { id: "vscode", label: "VS Code", how: file(root.join("Code/User/mcp.json"), "servers"), then: "Start the server from that file in VS Code." },
        Client { id: "codex", label: "Codex", how: How::Command("codex"), then: "Start a new Codex session." },
        Client { id: "gemini", label: "Gemini CLI", how: file(home.join(".gemini/settings.json"), "mcpServers"), then: "Start a new Gemini CLI session." },
    ]
}

/// Finds a command-line program. A window opened from the desktop does not get the shell's PATH, so
/// the usual places are searched too.
fn find_program(name: &str, home: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend([".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", "AppData/Roaming/npm"].map(|d| home.join(d)));
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    let names: Vec<String> = if cfg!(windows) { vec![format!("{name}.exe"), format!("{name}.cmd")] } else { vec![name.to_string()] };
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// What the client starts: this program, as an MCP server.
struct Launch {
    exe: String,
    args: Vec<String>,
}

impl Launch {
    fn new(plugins_dir: &Path) -> Result<Launch, String> {
        // An AppImage runs from a temporary mount; the file the user started is what stays.
        let exe = std::env::var_os("APPIMAGE").map(PathBuf::from).map_or_else(std::env::current_exe, Ok).map_err(|e| e.to_string())?;
        let plugins = std::path::absolute(plugins_dir).map_err(|e| e.to_string())?;
        Ok(Launch { exe: exe.to_string_lossy().into_owned(), args: vec!["mcp".into(), "--plugins".into(), plugins.to_string_lossy().into_owned()] })
    }

    fn entry(&self) -> Value {
        json!({ "command": self.exe, "args": self.args })
    }

    /// Arguments for the client's own command.
    fn add_args(&self, program: &str) -> Vec<String> {
        let start: &[&str] = if program == "claude" { &["mcp", "add", "--scope", "user", NAME, "--"] } else { &["mcp", "add", NAME, "--"] };
        start.iter().map(|s| s.to_string()).chain([self.exe.clone()]).chain(self.args.iter().cloned()).collect()
    }
}

fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:\\=".contains(c)) {
        word.into()
    } else if cfg!(windows) {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The text of the settings file with the entry in it. Everything else in the file stays.
fn merge(text: &str, key: &str, entry: &Value) -> Result<String, String> {
    let mut root: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|e| format!("The file is not plain JSON ({e}), so it was left alone. Add the entry by hand."))? };
    let servers = root
        .as_object_mut()
        .and_then(|o| o.entry(key).or_insert_with(|| Value::Object(Map::new())).as_object_mut())
        .ok_or("The file does not look like settings, so it was left alone. Add the entry by hand.")?;
    servers.insert(NAME.into(), entry.clone());
    serde_json::to_string_pretty(&root).map(|t| t + "\n").map_err(|e| e.to_string())
}

fn add_to_file(path: &Path, key: &str, entry: &Value) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    // Settings kept elsewhere and linked here stay linked.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = match fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    let text = merge(old.as_deref().unwrap_or_default(), key, entry)?;
    if old.as_deref() == Some(text.as_str()) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(err)?;
    }
    if old.is_some() {
        fs::copy(path, path.with_extension("json.bak")).map_err(err)?;
    }
    let part = path.with_extension("json.part");
    fs::write(&part, text).map_err(err)?;
    if let Ok(meta) = fs::metadata(path) {
        let _ = fs::set_permissions(&part, meta.permissions());
    }
    fs::rename(&part, path).map_err(err)
}

/// Whether the client already starts this very program.
fn is_connected(client: &Client, home: &Path, launch: &Launch) -> bool {
    let entry_in = |path: &Path, key: &str| -> Option<Value> { serde_json::from_slice::<Value>(&fs::read(path).ok()?).ok()?.get(key)?.get(NAME).cloned() };
    let matches = |v: Value| v["command"] == launch.exe.as_str() && v["args"] == json!(launch.args);
    match &client.how {
        How::File { path, key } => entry_in(path, key).is_some_and(matches),
        How::Command("claude") => entry_in(&home.join(".claude.json"), "mcpServers").is_some_and(matches),
        How::Command(_) => fs::read_to_string(home.join(".codex/config.toml")).is_ok_and(|t| t.contains(&format!("[mcp_servers.{NAME}]")) && t.contains(&launch.exe)),
    }
}

fn run(program: &Path, args: &[String]) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // no console window
    }
    let out = command.output().map_err(|e| format!("{}: {e}", program.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let said = [out.stderr, out.stdout].map(|b| String::from_utf8_lossy(&b).trim().to_string()).into_iter().find(|s| !s.is_empty());
    Err(said.unwrap_or_else(|| "The command failed".into()))
}

fn list(home: &Path, launch: &Launch) -> Vec<AgentClient> {
    clients(home)
        .into_iter()
        .map(|c| {
            let connected = is_connected(&c, home, launch);
            let (installed, file, change) = match &c.how {
                How::Command(program) => {
                    let words = launch.add_args(program);
                    let line = std::iter::once(program.to_string()).chain(words.iter().map(|w| quote(w))).collect::<Vec<_>>().join(" ");
                    (find_program(program, home).is_some(), None, line)
                }
                How::File { path, key } => {
                    let entry = json!({ *key: { NAME: launch.entry() } });
                    (path.parent().is_some_and(Path::is_dir), Some(path.display().to_string()), serde_json::to_string_pretty(&entry).unwrap_or_default())
                }
            };
            AgentClient { id: c.id, label: c.label, installed, connected, file, change, then: c.then }
        })
        .collect()
}

fn launch(state: &State<AppState>) -> Result<Launch, String> {
    Launch::new(&state.daw.lock().map_err(|e| e.to_string())?.plugins_dir)
}

/// The agents Ghostnote knows how to add itself to.
#[tauri::command]
pub fn agent_clients(state: State<AppState>) -> Result<Vec<AgentClient>, String> {
    Ok(list(&home().ok_or("this computer has no home folder")?, &launch(&state)?))
}

/// Adds Ghostnote to one of them. Only ever called by the button that shows the change.
#[tauri::command(async)]
pub fn agent_connect(state: State<AppState>, id: String) -> Result<Vec<AgentClient>, String> {
    let home = home().ok_or("this computer has no home folder")?;
    let launch = launch(&state)?;
    let client = clients(&home).into_iter().find(|c| c.id == id).ok_or("unknown agent")?;
    if !is_connected(&client, &home, &launch) {
        match &client.how {
            How::File { path, key } => add_to_file(path, key, &launch.entry())?,
            How::Command(name) => {
                let program = find_program(name, &home).ok_or_else(|| format!("{} is not installed", client.label))?;
                // An entry from another copy of Ghostnote would be in the way.
                let remove: &[&str] = if *name == "claude" { &["mcp", "remove", "--scope", "user", NAME] } else { &["mcp", "remove", NAME] };
                let _ = run(&program, &remove.iter().map(|s| s.to_string()).collect::<Vec<_>>());
                run(&program, &launch.add_args(name))?;
            }
        }
    }
    Ok(list(&home, &launch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        Launch { exe: "/Apps/Ghost note".into(), args: vec!["mcp".into(), "--plugins".into(), "/p".into()] }
    }

    #[test]
    fn a_settings_file_keeps_what_it_had() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(".cursor/mcp.json");
        let l = launch();
        let connected = |id: &str| list(home.path(), &l).into_iter().find(|c| c.id == id).unwrap().connected;
        assert!(!connected("cursor"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let old = r#"{"mcpServers":{"other":{"command":"x"}},"theme":"dark"}"#;
        fs::write(&file, old).unwrap();
        add_to_file(&file, "mcpServers", &l.entry()).unwrap();
        assert!(connected("cursor"));
        let now: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!((&now["theme"], &now["mcpServers"]["other"]["command"]), (&json!("dark"), &json!("x")));
        assert_eq!(fs::read_to_string(home.path().join(".cursor/mcp.json.bak")).unwrap(), old);
    }

    #[test]
    fn a_file_it_cannot_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mcp.json");
        for bad in ["{ // comment\n }", "[1]", r#"{"servers":3}"#] {
            fs::write(&file, bad).unwrap();
            assert!(add_to_file(&file, "servers", &launch().entry()).is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn commands_are_quoted_for_the_shell() {
        let home = tempfile::tempdir().unwrap();
        let all = list(home.path(), &launch());
        assert_eq!(all[0].change, "claude mcp add --scope user ghostnote -- '/Apps/Ghost note' mcp --plugins /p");
        assert!(all[4].change.starts_with("codex mcp add ghostnote -- "));
    }
}
