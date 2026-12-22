//! VST2 and VST3 plugin hosting for Ghostnote.
//!
//! Loaded plugins implement [`dspf_host::PluginInstance`], so the engine treats them like any
//! other instrument: DSPF note events in, stereo audio out, parameters as normalized `0..=1`.
//!
//! Threading: create (and drop) plugins on the app's main thread. Many plugins, JUCE-based ones
//! in particular, expect their setup and teardown on the thread that runs the GUI message loop.
//! `process` may then be called from the audio thread.

use std::path::{Path, PathBuf};

use dspf_host::PluginInstance;

#[cfg(target_os = "macos")]
mod bundle;
pub mod editor;
pub mod folders;
pub mod vst2;
pub mod vst3;

pub use editor::{EditorWindow, set_key_forwarder};

/// Largest block passed to a plugin in one call; longer engine blocks are split.
pub const MAX_BLOCK: usize = 4096;

/// Most parameters exposed per plugin. Big synths have hundreds; the rest stay at their
/// defaults (or whatever the plugin's own editor sets).
pub const MAX_EXPOSED_PARAMS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VstFormat {
    Vst2,
    Vst3,
}

impl VstFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            VstFormat::Vst2 => "vst2",
            VstFormat::Vst3 => "vst3",
        }
    }
}

/// What a loaded plugin reports about itself.
#[derive(Debug, Clone)]
pub struct VstInfo {
    pub name: String,
    pub vendor: String,
    pub is_instrument: bool,
}

/// A plugin file found on disk (not loaded yet).
#[derive(Debug, Clone)]
pub struct VstFile {
    pub format: VstFormat,
    pub name: String,
    pub path: PathBuf,
}

/// Main-thread side of a loaded plugin: opens its editor and mirrors parameter changes into it.
/// Keep it only while the plugin is alive, and close any editor window before dropping the
/// plugin.
pub enum EditorHandle {
    Vst3(vst3::Vst3Editor),
    Vst2(vst2::Vst2Editor),
    None,
}

/// A loaded plugin's complete state (preset), to copy it into another instance.
#[derive(Debug, Clone)]
pub enum PluginState {
    Vst3(Vec<u8>),
    Vst2Chunk(Vec<u8>),
    Vst2Params(Vec<f32>),
}

impl PluginState {
    /// What kind of state it is, for keeping it in a file.
    pub fn kind(&self) -> &'static str {
        match self {
            PluginState::Vst3(_) => "vst3",
            PluginState::Vst2Chunk(_) => "vst2",
            PluginState::Vst2Params(_) => "vst2-params",
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            PluginState::Vst3(bytes) | PluginState::Vst2Chunk(bytes) => bytes.clone(),
            PluginState::Vst2Params(values) => values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        }
    }

    /// The opposite of [`kind`](Self::kind) and [`to_bytes`](Self::to_bytes).
    pub fn from_bytes(kind: &str, bytes: &[u8]) -> Option<Self> {
        match kind {
            "vst3" => Some(PluginState::Vst3(bytes.to_vec())),
            "vst2" => Some(PluginState::Vst2Chunk(bytes.to_vec())),
            "vst2-params" => {
                let values = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                Some(PluginState::Vst2Params(values.map(|v| if v.is_finite() { v } else { 0.0 }).collect()))
            }
            _ => None,
        }
    }

    /// Puts a freshly loaded plugin back to this state. `then` are the parameters the app knew of
    /// when it was taken and `now` the ones it has: those that were changed since are newer. Call
    /// it before setting any parameter, because those would be played on top. False, and nothing
    /// is changed, when the plugin doesn't take it.
    pub fn restore(&self, then: &[(u32, f32)], now: &[(u32, f32)], handle: &EditorHandle, plugin: &mut dyn PluginInstance) -> bool {
        if !handle.set_state(self) {
            return false;
        }
        for &(id, value) in now.iter().filter(|p| !then.contains(p)) {
            plugin.set_param(id, value);
        }
        true
    }
}

impl EditorHandle {
    /// The plugin's current state, including edits made in its own window.
    pub fn get_state(&self) -> Option<PluginState> {
        match self {
            EditorHandle::Vst3(ed) => ed.get_state().map(PluginState::Vst3),
            EditorHandle::Vst2(ed) => ed.get_state(),
            EditorHandle::None => None,
        }
    }

    /// Loads a state taken from another instance of the same plugin.
    pub fn set_state(&self, state: &PluginState) -> bool {
        match (self, state) {
            (EditorHandle::Vst3(ed), PluginState::Vst3(bytes)) => ed.set_state(bytes),
            (EditorHandle::Vst2(ed), s) => ed.set_state(s),
            _ => false,
        }
    }

    /// Mirror a parameter change made in the app into the plugin's editor.
    pub fn set_param(&self, id: u32, value: f32) {
        if let EditorHandle::Vst3(ed) = self {
            ed.set_param(id, value);
        }
        // VST2 editors read parameters from the plugin itself.
    }

    /// The current value of a parameter, 0 to 1, as the plugin's own window shows it.
    pub fn param_value(&self, id: u32) -> Option<f32> {
        match self {
            EditorHandle::Vst3(ed) => ed.param_value(id),
            _ => None,
        }
    }

    /// A 0 to 1 value the way the plugin writes it (`Crunch`, `65`). VST3 only.
    pub fn param_text(&self, id: u32, value: f32) -> Option<String> {
        match self {
            EditorHandle::Vst3(ed) => ed.param_text(id, value),
            _ => None,
        }
    }

    /// The opposite of [`param_text`](Self::param_text): `None` if the plugin can't read it.
    pub fn param_from_text(&self, id: u32, text: &str) -> Option<f32> {
        match self {
            EditorHandle::Vst3(ed) => ed.param_from_text(id, text),
            _ => None,
        }
    }

    /// The names a list parameter switches between; empty for a continuous one.
    pub fn param_choices(&self, id: u32) -> Vec<String> {
        match self {
            EditorHandle::Vst3(ed) => ed.param_choices(id),
            _ => Vec::new(),
        }
    }

    /// The presets the plugin offers to hosts, with the parameter that selects them.
    pub fn presets(&self) -> Option<(u32, Vec<String>)> {
        match self {
            EditorHandle::Vst3(ed) => ed.presets(),
            _ => None,
        }
    }

    /// Opens the plugin's editor in a native window owned by `owner` (a window handle). `tag`
    /// identifies the window to the key forwarder (see [`set_key_forwarder`]).
    pub fn open_editor(&self, title: &str, owner: isize, tag: u32) -> Result<EditorWindow, String> {
        editor::open(self, title, owner, tag)
    }
}

/// Loads the plugin at `path` and prepares it for processing at `sample_rate`.
pub fn load(
    format: VstFormat,
    path: &Path,
    sample_rate: f32,
) -> Result<(Box<dyn PluginInstance>, VstInfo, EditorHandle), String> {
    match format {
        VstFormat::Vst3 => {
            let plugin = vst3::Vst3Plugin::load(path, sample_rate)?;
            let info = plugin.info().clone();
            let editor = EditorHandle::Vst3(plugin.editor_handle());
            Ok((Box::new(plugin), info, editor))
        }
        VstFormat::Vst2 => {
            let plugin = vst2::Vst2Plugin::load(path, sample_rate)?;
            let info = plugin.info().clone();
            let editor = EditorHandle::Vst2(plugin.editor_handle());
            Ok((Box::new(plugin), info, editor))
        }
    }
}

/// Lets plugins finish what they posted to this thread's window message loop. For programs that
/// host plugins without running a loop, such as the command line; call it on the thread that
/// loads them.
pub fn pump_messages() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage};
        let mut msg: MSG = std::mem::zeroed();
        // Bounded, so a plugin that keeps posting to itself can't hold us here.
        for _ in 0..1000 {
            if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Finds `.vst3` bundles under `dir` (without loading them).
pub fn scan_vst3(dir: &Path, out: &mut Vec<VstFile>) {
    scan(dir, 0, 4, &mut |path| {
        let is_vst3 = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"));
        // Skip leftover bundles with no binary inside (e.g. after an uninstall).
        (is_vst3 && vst3::has_binary(path)).then_some(VstFormat::Vst3)
    }, out);
}

/// Finds VST2 libraries under `dir`. On Windows any `.dll` may be one, and on Linux any `.so`, so
/// files are checked for the VST2 entry point by name in the export table, without loading them.
/// macOS has bundles of their own kind for them.
pub fn scan_vst2(dir: &Path, out: &mut Vec<VstFile>) {
    scan(dir, 0, 3, &mut |path| {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let found = if cfg!(target_os = "macos") {
            ext == "vst" && vst2::binary_path(path).is_file()
        } else {
            let library = if cfg!(target_os = "windows") { "dll" } else { "so" };
            ext == library && path.is_file() && vst2::looks_like_vst2(path)
        };
        found.then_some(VstFormat::Vst2)
    }, out);
}

fn scan(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    matcher: &mut dyn FnMut(&Path) -> Option<VstFormat>,
    out: &mut Vec<VstFile>,
) {
    if depth > max_depth || out.len() >= 500 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if let Some(format) = matcher(&path) {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Plugin".into());
            out.push(VstFile { format, name, path });
            // A `.vst3` bundle is a folder; don't look inside it for more plugins.
            continue;
        }
        if path.is_dir() {
            scan(&path, depth + 1, max_depth, matcher, out);
        }
    }
}

/// Stable plugin id for a scanned file: `ext.<format>.<file name without extension>`, lowercase,
/// spaces as dashes. Projects store this id, never a path.
pub fn plugin_id(f: &VstFile) -> String {
    format!("ext.{}.{}", f.format.as_str(), f.name.to_lowercase().replace(' ', "-"))
}

/// Folders searched by default: the app's own `plugins/vst3` and `plugins/vst2`, then the
/// system plugin folders. Returned as (VST3 folders, VST2 folders).
fn system_dirs() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut vst3_dirs: Vec<PathBuf> = Vec::new();
    let mut vst2_dirs: Vec<PathBuf> = Vec::new();
    // Installers can also put plugins in the user's own folders, which need no administrator.
    let own = |var: &str| std::env::var_os(var).filter(|d| !d.is_empty()).map(PathBuf::from);

    #[cfg(target_os = "windows")]
    {
        vst3_dirs.extend(own("LOCALAPPDATA").map(|d| d.join(r"Programs\Common\VST3")));
        vst3_dirs.push(PathBuf::from(r"C:\Program Files\Common Files\VST3"));
        vst2_dirs.push(PathBuf::from(r"C:\Program Files\VstPlugins"));
        vst2_dirs.push(PathBuf::from(r"C:\Program Files\Steinberg\VstPlugins"));
        vst2_dirs.push(PathBuf::from(r"C:\Program Files\Common Files\VST2"));
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = own("HOME") {
            vst3_dirs.push(home.join("Library/Audio/Plug-Ins/VST3"));
            vst2_dirs.push(home.join("Library/Audio/Plug-Ins/VST"));
        }
        vst3_dirs.push(PathBuf::from("/Library/Audio/Plug-Ins/VST3"));
        vst2_dirs.push(PathBuf::from("/Library/Audio/Plug-Ins/VST"));
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(home) = own("HOME") {
            vst3_dirs.push(home.join(".vst3"));
            vst2_dirs.push(home.join(".vst"));
            vst2_dirs.push(home.join(".lxvst"));
        }
        vst3_dirs.push(PathBuf::from("/usr/lib/vst3"));
        vst3_dirs.push(PathBuf::from("/usr/local/lib/vst3"));
        vst2_dirs.push(PathBuf::from("/usr/lib/vst"));
        vst2_dirs.push(PathBuf::from("/usr/lib/lxvst"));
    }
    (vst3_dirs, vst2_dirs)
}

/// Every folder searched without the user asking, for showing them in a settings window.
pub fn default_dirs(plugins_dir: &Path) -> Vec<PathBuf> {
    let (v3, v2) = system_dirs();
    let mut out = vec![plugins_dir.join("vst3"), plugins_dir.join("vst2")];
    for d in v3.into_iter().chain(v2) {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// Plugins in one folder (and its subfolders), VST3 and VST2 alike.
pub fn scan_dir(dir: &Path) -> Vec<VstFile> {
    let mut files = Vec::new();
    scan_vst3(dir, &mut files);
    scan_vst2(dir, &mut files);
    files
}

/// VSTs in the app's own `plugins/vst3` and `plugins/vst2` folders first (the default synths
/// live there), then the folders the user added (see [`folders`]), then the system plugin
/// folders. The first file with a given id wins.
pub fn scan_all(plugins_dir: &Path) -> Vec<VstFile> {
    scan_all_in(plugins_dir, &folders::saved_dirs())
}

/// Like [`scan_all`], with the user's extra folders given instead of read from settings.
pub fn scan_all_in(plugins_dir: &Path, extra: &[PathBuf]) -> Vec<VstFile> {
    let (system3, system2) = system_dirs();
    let mut vst3_dirs = vec![plugins_dir.join("vst3")];
    let mut vst2_dirs = vec![plugins_dir.join("vst2")];
    vst3_dirs.extend(extra.iter().cloned());
    vst2_dirs.extend(extra.iter().cloned());
    vst3_dirs.extend(system3);
    vst2_dirs.extend(system2);

    let mut files = Vec::new();
    for dir in &vst3_dirs {
        scan_vst3(dir, &mut files);
    }
    for dir in &vst2_dirs {
        scan_vst2(dir, &mut files);
    }
    let mut seen = std::collections::HashSet::new();
    files.retain(|f| seen.insert(plugin_id(f)));
    files
}


/// Converts a fixed-size, NUL-terminated C string buffer to a `String`.
pub(crate) fn c_buf_to_string(buf: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

/// Converts a NUL-terminated UTF-16 buffer to a `String`.
pub(crate) fn utf16_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

#[cfg(test)]
mod state_tests {
    use super::*;

    #[test]
    fn states_survive_being_kept_as_bytes() {
        for state in [PluginState::Vst3(vec![1, 2, 3]), PluginState::Vst2Chunk(vec![]), PluginState::Vst2Params(vec![0.0, 0.25, 1.0])] {
            let back = PluginState::from_bytes(state.kind(), &state.to_bytes()).unwrap();
            assert_eq!((back.kind(), back.to_bytes()), (state.kind(), state.to_bytes()));
        }
        assert!(PluginState::from_bytes("clap", &[1]).is_none());
    }
}

#[cfg(test)]
mod id_tests {
    use super::*;

    #[test]
    fn the_users_own_plugin_folder_comes_before_the_shared_one() {
        let dirs = default_dirs(Path::new("plugins"));
        let at = |part: &str| dirs.iter().position(|d| d.ends_with(part));
        #[cfg(target_os = "macos")]
        {
            let home = PathBuf::from(std::env::var_os("HOME").unwrap());
            let own = dirs.iter().position(|d| *d == home.join("Library/Audio/Plug-Ins/VST3")).unwrap();
            assert!(own < dirs.iter().position(|d| d == Path::new("/Library/Audio/Plug-Ins/VST3")).unwrap());
        }
        assert_eq!(at("plugins/vst3"), Some(0));
    }

    #[test]
    fn plugin_ids_are_lowercase_with_dashes() {
        let f = VstFile { format: VstFormat::Vst3, name: "Surge XT Effects".into(), path: PathBuf::from("x") };
        assert_eq!(plugin_id(&f), "ext.vst3.surge-xt-effects");
        let g = VstFile { format: VstFormat::Vst2, name: "String-Machine".into(), path: PathBuf::from("y") };
        assert_eq!(plugin_id(&g), "ext.vst2.string-machine");
    }
}
