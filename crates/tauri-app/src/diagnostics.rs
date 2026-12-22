//! What is left to look at when something goes wrong: a log file, a note about a crash, and whether
//! the last run came to a proper end. All of it stays on this computer.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const LOG: &str = "ghostnote.log";
const OLD_LOG: &str = "ghostnote.old.log";
/// Written by the crash handler. Empty as long as nothing happens.
const CRASH: &str = "crash.txt";
/// There while Ghostnote runs. It names the plugin being loaded, if one is.
const SESSION: &str = "session";
/// A log is started over when it is longer than this...
const ROTATE: u64 = 1 << 20;
/// ...and one run writes no more than this, however much a loop complains.
const MOST: u64 = 8 << 20;

pub fn folder() -> Option<PathBuf> {
    vst_host::folders::config_dir().map(|d| d.join("logs"))
}

/* ================================================================= the log */

struct LogFile {
    file: Option<File>,
    written: u64,
}

impl Write for LogFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if cfg!(all(debug_assertions, not(test))) {
            let _ = io::stderr().write_all(buf);
        }
        if let Some(file) = self.file.as_mut().filter(|_| self.written < MOST) {
            self.written += buf.len() as u64;
            let _ = file.write_all(buf);
            if self.written >= MOST {
                let _ = file.write_all(b"The log is full; the rest of this run is left out.\n");
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn open_log(dir: &Path) -> Option<File> {
    fs::create_dir_all(dir).ok()?;
    let path = dir.join(LOG);
    if fs::metadata(&path).is_ok_and(|m| m.len() > ROTATE) {
        let _ = fs::rename(&path, dir.join(OLD_LOG));
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// Starts writing the log. Panics go into it too.
pub fn start_log() {
    let file = folder().and_then(|dir| open_log(&dir));
    let _ = env_logger::Builder::new()
        .filter_level(log::LevelFilter::Info)
        .parse_default_env()
        .write_style(env_logger::WriteStyle::Never)
        .target(env_logger::Target::Pipe(Box::new(LogFile { file, written: 0 })))
        .try_init();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        log::error!("Panic in {}: {info}\n{}", thread.name().unwrap_or("a thread"), std::backtrace::Backtrace::force_capture());
        before(info);
    }));
    log::info!("Ghostnote {} on {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
}

/// The last `lines` lines of the log.
pub fn log_tail(lines: usize) -> String {
    let text = folder().and_then(|d| fs::read(d.join(LOG)).ok()).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/* ================================================================= how the last run ended */

/// The last run didn't come to a proper end.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unclean {
    /// The plugin that was being loaded.
    pub loading: Option<PathBuf>,
    /// What the crash handler wrote.
    pub crash: Option<String>,
}

impl Unclean {
    /// The file the crash happened in, as the crash handler noted it.
    pub fn module(&self) -> Option<PathBuf> {
        self.crash.as_ref()?.lines().find_map(|l| l.strip_prefix("Module: ")).map(PathBuf::from)
    }

    /// Something is known to have gone wrong; otherwise the computer may just have been switched off.
    pub fn is_crash(&self) -> bool {
        self.loading.is_some() || self.crash.is_some()
    }
}

/// Notes in `dir` that Ghostnote runs, and tells how the last run ended if it wasn't well.
fn begin_in(dir: &Path) -> Option<Unclean> {
    let _ = fs::create_dir_all(dir);
    let session = fs::read_to_string(dir.join(SESSION)).ok();
    let crash = fs::read(dir.join(CRASH)).ok().map(|b| String::from_utf8_lossy(&b).trim().to_string()).filter(|c| !c.is_empty());
    if crash.is_some() {
        let _ = fs::rename(dir.join(CRASH), dir.join("last-crash.txt"));
    }
    let _ = fs::write(dir.join(SESSION), "");
    let loading = session.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from);
    session.map(|_| Unclean { loading, crash })
}

/// Call once, when it is certain that this is the only Ghostnote running.
pub fn begin() -> Option<Unclean> {
    let dir = folder()?;
    let last = begin_in(&dir);
    crash::watch(&dir.join(CRASH));
    if let Some(last) = &last {
        log::warn!("The last run didn't end properly: {last:?}");
    }
    // While developing, the app is stopped from outside all the time.
    last.filter(|l| l.is_crash() || !cfg!(debug_assertions))
}

/// Ghostnote ends as it should.
pub fn end() {
    let Some(dir) = folder() else { return };
    log::info!("Closed");
    let _ = fs::remove_file(dir.join(SESSION));
    if fs::metadata(dir.join(CRASH)).is_ok_and(|m| m.len() == 0) {
        let _ = fs::remove_file(dir.join(CRASH));
    }
}

static LOADING: Mutex<()> = Mutex::new(());

/// Runs `load`, with a note about the plugin on disk meanwhile: should it take Ghostnote down, the
/// next start knows which one it was.
pub fn while_loading<T>(plugin: &Path, load: impl FnOnce() -> T) -> T {
    let _one = LOADING.lock().unwrap_or_else(|e| e.into_inner());
    // Only when a session is running, so that tests and tools leave no trace.
    let note = folder().map(|d| d.join(SESSION)).filter(|p| !cfg!(test) && p.is_file());
    if let Some(note) = &note {
        let _ = fs::write(note, plugin.to_string_lossy().as_bytes());
    }
    let out = load();
    if let Some(note) = &note {
        let _ = fs::write(note, "");
    }
    out
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Leaves the user's name out of paths.
pub fn without_home(text: &str) -> String {
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    if home.len() < 4 { text.into() } else { text.replace(&home, "~").replace(&home.replace('\\', "/"), "~").replace(&home.replace('\\', "\\\\"), "~") }
}

/* ================================================================= crashes in native code */

#[cfg(not(windows))]
mod crash {
    /// Only on Windows so far. Elsewhere the session note alone tells that a run didn't end well.
    pub fn watch(_: &std::path::Path) {}
}

#[cfg(windows)]
mod crash {
    use std::fs::File;
    use std::io::Write;
    use std::path::Path;
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{HMODULE, MAX_PATH};
    use windows_sys::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    };

    static FILE: OnceLock<File> = OnceLock::new();

    pub fn watch(path: &Path) {
        // Opened now: when it is needed, there may be no memory to open anything with.
        let Ok(file) = File::create(path) else { return };
        if FILE.set(file).is_ok() {
            unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
        }
    }

    /// Text on the stack. The heap may be what is broken.
    struct Note {
        text: [u8; 2048],
        len: usize,
    }

    impl Write for Note {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let n = buf.len().min(self.text.len() - self.len);
            self.text[self.len..self.len + n].copy_from_slice(&buf[..n]);
            self.len += n;
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    unsafe extern "system" fn crashed(info: *const EXCEPTION_POINTERS) -> i32 {
        const GO_ON: i32 = 0;
        let Some(mut file) = FILE.get() else { return GO_ON };
        let record = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) };
        let Some(record) = record else { return GO_ON };
        let mut note = Note { text: [0; 2048], len: 0 };
        let address = record.ExceptionAddress;
        let _ = writeln!(note, "Exception: {:#010x}\nAddress: {address:p}", record.ExceptionCode as u32);
        let mut module: HMODULE = std::ptr::null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if unsafe { GetModuleHandleExW(flags, address as *const u16, &mut module) } != 0 {
            let mut name = [0u16; MAX_PATH as usize * 2];
            let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
            let _ = write!(note, "Module: ");
            for c in char::decode_utf16(name[..n].iter().copied()) {
                let _ = write!(note, "{}", c.unwrap_or('?'));
            }
            let _ = writeln!(note, "\nOffset: {:#x}", (address as usize).wrapping_sub(module as usize));
        }
        let _ = file.write_all(&note.text[..note.len]);
        let _ = file.sync_all();
        GO_ON
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_ended_well_leaves_nothing_to_tell() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(begin_in(dir.path()), None);
        fs::remove_file(dir.path().join(SESSION)).unwrap();
        assert_eq!(begin_in(dir.path()), None);
    }

    #[test]
    fn the_next_start_knows_what_was_loading_and_where_it_crashed() {
        let dir = tempfile::tempdir().unwrap();
        begin_in(dir.path());
        let plain = begin_in(dir.path()).expect("not closed");
        assert!(!plain.is_crash());

        fs::write(dir.path().join(SESSION), "C:\\VST3\\Bad.vst3").unwrap();
        fs::write(dir.path().join(CRASH), "Exception: 0xc0000005\nModule: C:\\VST3\\Bad.vst3\\Contents\\Bad.vst3\nOffset: 0x10\n").unwrap();
        let last = begin_in(dir.path()).unwrap();
        assert!(last.is_crash());
        assert_eq!(last.loading, Some(PathBuf::from("C:\\VST3\\Bad.vst3")));
        assert_eq!(last.module(), Some(PathBuf::from("C:\\VST3\\Bad.vst3\\Contents\\Bad.vst3")));
        assert!(!begin_in(dir.path()).unwrap().is_crash(), "told once");
    }

    #[test]
    fn a_long_log_is_started_over_and_a_flood_is_cut_off() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(LOG), vec![b'x'; ROTATE as usize + 1]).unwrap();
        let mut log = LogFile { file: open_log(dir.path()), written: 0 };
        assert!(dir.path().join(OLD_LOG).is_file());
        let line = vec![b'y'; 1 << 20];
        for _ in 0..12 {
            log.write_all(&line).unwrap();
        }
        assert!(fs::metadata(dir.path().join(LOG)).unwrap().len() < MOST + 1024);
    }
}
