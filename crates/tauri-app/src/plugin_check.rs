//! Tries a VST out in a process of its own before Ghostnote loads it. A plugin that crashes or
//! hangs takes only that process down, and is blocked until the user allows it. Plugins that passed
//! are remembered until their file changes, so this costs time only once.
//!
//! It is no sandbox: one that passes and crashes later still ends Ghostnote. The next start then
//! knows which one it was (see `diagnostics`) and blocks it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use dspf_api::{DspfEvent, DspfHostInfo};
use dspf_host::PluginInstance;
use serde::{Deserialize, Serialize};
use vst_host::{EditorHandle, VstFormat, VstInfo};

const FLAG: &str = "--check-plugin";
/// Big samplers take their time to load.
const PATIENCE: Duration = Duration::from_secs(40);
/// How many are tried out at the same time.
const WORKERS: usize = 3;
/// The checking process says so when the plugin merely refused to load.
const REFUSED: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Ok,
    /// It couldn't be loaded, but did no harm. Trying again is fine.
    Refused,
    Crashed,
    Hung,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// Size and time of the file that was checked; another one has to be checked again.
    stamp: (u64, u64),
    verdict: Verdict,
    /// The user wants it loaded whatever the verdict is.
    #[serde(default)]
    allowed: bool,
}

/// What is known about the plugins, by path.
type Known = BTreeMap<PathBuf, Entry>;

/// `None` until it is read from disk.
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn file() -> Option<PathBuf> {
    vst_host::folders::config_dir().map(|d| d.join("plugin-checks.json"))
}

/// JSON objects need text for keys, and paths may be anything.
fn read(path: &Path) -> Known {
    let list: Vec<(PathBuf, Entry)> = fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    list.into_iter().collect()
}

fn write(path: &Path, known: &Known) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("part");
    fs::write(&part, serde_json::to_vec_pretty(&known.iter().collect::<Vec<_>>())?)?;
    fs::rename(&part, path)
}

fn with_known<T>(work: impl FnOnce(&mut Known) -> T) -> T {
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    work(known.get_or_insert_with(|| file().map(|f| read(&f)).unwrap_or_default()))
}

fn change(work: impl FnOnce(&mut Known)) {
    with_known(|known| {
        work(known);
        if let Some(Err(e)) = file().map(|f| write(&f, known)) {
            log::warn!("Could not remember the plugin checks: {e}");
        }
    });
}

/// The size and time of a plugin. A bundle is a folder: all in it counts.
fn stamp(path: &Path) -> (u64, u64) {
    fn add(path: &Path, depth: usize, out: &mut (u64, u64)) {
        let Ok(meta) = fs::metadata(path) else { return };
        if meta.is_file() {
            let time = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            *out = (out.0 + meta.len(), out.1.max(time));
        } else if depth < 3 {
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                add(&entry.path(), depth + 1, out);
            }
        }
    }
    let mut out = (0, 0);
    add(path, 0, &mut out);
    out
}

/// What is known about the plugin as it is now, if anything.
fn known(path: &Path) -> Option<Entry> {
    let entry = with_known(|k| k.get(path).cloned())?;
    (entry.stamp == stamp(path)).then_some(entry)
}

fn blocked(entry: &Entry) -> bool {
    !entry.allowed && matches!(entry.verdict, Verdict::Crashed | Verdict::Hung)
}

fn remember(path: &Path, verdict: Verdict) {
    log::info!("Plugin check: {} {verdict:?}", path.display());
    let entry = Entry { stamp: stamp(path), verdict, allowed: false };
    change(|k| drop(k.insert(path.to_path_buf(), entry)));
}

/* ================================================================= the checking process */

/// `--check-plugin <format> <path>` makes this process try a plugin out and end.
pub fn run_if_asked() {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 4 || args[1] != FLAG {
        return;
    }
    let format = if args[2] == "vst2" { VstFormat::Vst2 } else { VstFormat::Vst3 };
    quiet_crashes();
    let code = if try_out(format, Path::new(&args[3])).is_ok() { 0 } else { REFUSED };
    leave(code);
}

/// Loads it, plays a note, takes its settings and closes it again.
fn try_out(format: VstFormat, path: &Path) -> Result<(), String> {
    const FRAMES: usize = 512;
    let (mut plugin, _, editor) = vst_host::load(format, path, 48_000.0)?;
    vst_host::pump_messages();
    let host = DspfHostInfo { sample_rate: 48_000.0, bpm: 120.0, is_playing: true };
    for block in 0..40 {
        let (mut left, mut right) = ([0.0; FRAMES], [0.0; FRAMES]);
        let events = match block {
            2 => vec![DspfEvent::note_on(0, 60, 0.8)],
            20 => vec![DspfEvent::note_off(0, 60)],
            _ => Vec::new(),
        };
        plugin.process(&mut left, &mut right, &events, &host);
    }
    let _ = editor.get_state();
    vst_host::pump_messages();
    drop(editor);
    drop(plugin);
    vst_host::pump_messages();
    Ok(())
}

/// No "has stopped working" windows from the checking process.
fn quiet_crashes() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}

/// Ends at once: what plugins do while a process winds down says nothing about how they run.
fn leave(code: i32) -> ! {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code as u32);
    }
    std::process::exit(code)
}

/// Waits for the checking process and reads its verdict.
fn judge(mut command: Command, patience: Duration) -> std::io::Result<Verdict> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let until = Instant::now() + patience;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(match status.code() {
                Some(0) => Verdict::Ok,
                Some(REFUSED) => Verdict::Refused,
                _ => Verdict::Crashed,
            });
        }
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(Verdict::Hung);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn check(format: VstFormat, path: &Path) {
    let verdict = std::env::current_exe().and_then(|exe| {
        let mut command = Command::new(exe);
        command.arg(FLAG).arg(format.as_str()).arg(path);
        judge(command, PATIENCE)
    });
    match verdict {
        Ok(verdict) => remember(path, verdict),
        // Without a second process there is nothing to go by; the plugin is loaded as before.
        Err(e) => log::warn!("Could not check {}: {e}", path.display()),
    }
}

/* ================================================================= for the app */

/// Checks those that aren't known yet, a few at a time. `progress` gets how many are done.
pub fn check_new(plugins: &[(VstFormat, PathBuf)], progress: &(dyn Fn(usize, usize) + Sync)) {
    // The program running the tests can't check plugins.
    if cfg!(test) {
        return;
    }
    let mut new: Vec<_> = plugins.iter().filter(|(_, path)| known(path).is_none()).collect();
    new.sort_by(|a, b| a.1.cmp(&b.1));
    new.dedup_by(|a, b| a.1 == b.1);
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(new.len()) {
            scope.spawn(|| {
                while let Some((format, path)) = new.get(next.fetch_add(1, Ordering::Relaxed)) {
                    check(*format, path);
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, new.len());
                }
            });
        }
    });
}

/// Loads a plugin, unless it is known to crash or hang. Call it on the main thread.
pub fn load(format: VstFormat, path: &Path, sample_rate: f32) -> Result<(Box<dyn PluginInstance>, VstInfo, EditorHandle), String> {
    check_new(&[(format, path.to_path_buf())], &|_, _| {});
    if let Some(entry) = known(path).filter(blocked) {
        let what = if entry.verdict == Verdict::Hung { "stopped responding" } else { "crashed" };
        return Err(format!("Blocked, because it {what}. You can allow it in Help > Diagnostics"));
    }
    crate::diagnostics::while_loading(path, || vst_host::load(format, path, sample_rate))
}

/// Blocks a plugin that took Ghostnote down.
pub fn blame(path: &Path) {
    remember(path, Verdict::Crashed);
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckDto {
    path: String,
    name: String,
    /// `None` when it wasn't checked yet.
    verdict: Option<Verdict>,
    allowed: bool,
    blocked: bool,
}

impl CheckDto {
    /// For a report.
    pub fn line(&self) -> String {
        let verdict = self.verdict.map_or("not checked yet".into(), |v| format!("{v:?}"));
        format!("{} ({}): {verdict}{}", self.name, self.path, if self.allowed { ", allowed" } else { "" })
    }
}

pub fn list(plugins: &[(VstFormat, String, PathBuf)]) -> Vec<CheckDto> {
    let row = |(_, name, path): &(VstFormat, String, PathBuf)| {
        let entry = known(path);
        CheckDto {
            path: path.to_string_lossy().into_owned(),
            name: name.clone(),
            verdict: entry.as_ref().map(|e| e.verdict),
            allowed: entry.as_ref().is_some_and(|e| e.allowed),
            blocked: entry.as_ref().is_some_and(blocked),
        }
    };
    plugins.iter().map(row).collect()
}

/// Loads a blocked plugin anyway from now on, or goes back to the verdict.
pub fn allow(path: &Path, allowed: bool) {
    change(|k| {
        if let Some(entry) = k.get_mut(path) {
            entry.allowed = allowed;
        }
    });
}

/// Forgets the verdicts, so that everything is checked again. What the user allowed stays.
pub fn forget() {
    change(|k| k.retain(|_, e| e.allowed));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut c = if cfg!(windows) { Command::new("cmd") } else { Command::new("sh") };
        c.args([if cfg!(windows) { "/C" } else { "-c" }, script]);
        c
    }

    #[test]
    fn the_verdict_comes_from_how_the_process_ends() {
        let patience = Duration::from_secs(20);
        assert_eq!(judge(shell("exit 0"), patience).unwrap(), Verdict::Ok);
        assert_eq!(judge(shell("exit 3"), patience).unwrap(), Verdict::Refused);
        assert_eq!(judge(shell("exit 77"), patience).unwrap(), Verdict::Crashed);
        assert!(judge(Command::new("no-such-program-here"), patience).is_err());
    }

    #[test]
    fn one_that_hangs_is_stopped() {
        let mut c = if cfg!(windows) { Command::new("ping") } else { Command::new("sleep") };
        c.args(if cfg!(windows) { &["-n", "30", "127.0.0.1"][..] } else { &["30"][..] });
        let started = Instant::now();
        assert_eq!(judge(c, Duration::from_millis(200)).unwrap(), Verdict::Hung);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn verdicts_are_kept_and_a_changed_file_has_another_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let plugin = dir.path().join("Синт.vst3");
        fs::create_dir_all(plugin.join("Contents")).unwrap();
        fs::write(plugin.join("Contents").join("a.dll"), "one").unwrap();
        let before = stamp(&plugin);
        fs::write(plugin.join("Contents").join("a.dll"), "longer").unwrap();
        assert_ne!(stamp(&plugin), before);

        let mut entry = Entry { stamp: before, verdict: Verdict::Crashed, allowed: false };
        assert!(blocked(&entry));
        entry.allowed = true;
        assert!(!blocked(&entry));
        let known = Known::from([(plugin, entry)]);
        let file = dir.path().join("sub").join("checks.json");
        write(&file, &known).unwrap();
        assert_eq!(read(&file), known);
        fs::write(&file, "broken").unwrap();
        assert!(read(&file).is_empty());
    }
}
