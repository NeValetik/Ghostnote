//! Host runtime for loading, inspecting, and executing both built-in and
//! external dynamic (`.dll` / `.so` / `.dylib`) DSPF plugins.

use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dspf_api::{
    DSPF_ABI_VERSION, DSPF_ENTRY_SYMBOL, DspfEntryFn, DspfEvent, DspfHandle, DspfHostInfo,
    DspfParamInfoC, DspfPlugin, DspfPluginDescriptor, PluginMetadata,
};
use libloading::Library;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HostError {
    #[error("failed to load plugin library {path}: {source}")]
    LoadLibrary {
        path: PathBuf,
        source: libloading::Error,
    },
    #[error("plugin {path} missing symbol dspf_get_descriptor: {source}")]
    MissingEntry {
        path: PathBuf,
        source: libloading::Error,
    },
    #[error("plugin {path} returned null descriptor")]
    NullDescriptor { path: PathBuf },
    #[error("plugin {path} has unsupported ABI version {found} (expected {expected})")]
    AbiMismatch {
        path: PathBuf,
        found: u32,
        expected: u32,
    },
    #[error("plugin {id} failed to instantiate")]
    InstantiationFailed { id: String },
    #[error("plugin not found: {0}")]
    NotFound(String),
}

/// Owned parameter metadata safe to pass to UI and serialization.
#[derive(Debug, Clone)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub unit: String,
    pub min: f32,
    pub max: f32,
    pub default_value: f32,
}

impl ParamInfo {
    /// The names of a choice's values, in order; empty for a parameter that is a plain number.
    pub fn choices(&self) -> Vec<&str> {
        if self.unit.contains('|') { self.unit.split('|').collect() } else { Vec::new() }
    }
}

/// Sent to a sampler just before a note-on: play the file from this many seconds in...
pub const PARAM_REGION_START: u32 = 0xFFFF_0001;
/// ...and stop it after this many seconds. Both apply to that one note.
pub const PARAM_REGION_LEN: u32 = 0xFFFF_0002;
/// With a region, for a playlist clip that fades: the lengths of its fades in seconds...
pub const PARAM_FADE_IN: u32 = 0xFFFF_0003;
pub const PARAM_FADE_OUT: u32 = 0xFFFF_0004;
/// ...and how much of the clip comes before and after the region, when it repeats its sound.
pub const PARAM_CLIP_BEFORE: u32 = 0xFFFF_0005;
pub const PARAM_CLIP_AFTER: u32 = 0xFFFF_0006;
/// Before a note of a sampler that has its sound stretched to several tempos: which of them the
/// note plays, in beats per minute. Without it, a note plays the first one.
pub const PARAM_SOUND_TEMPO: u32 = 0xFFFF_0007;

/// Unified runtime interface over both built-in Rust plugins and external C-ABI plugins.
/// Controller numbers past the 128 of MIDI, the same as in VST3.
pub const AFTERTOUCH: u8 = 128;
pub const PITCH_BEND: u8 = 129;

/// How far the pitch wheel bends the built-in instruments, in semitones.
pub const BEND_RANGE: f32 = 2.0;

pub fn bend_semitones(value: f32) -> f32 {
    (value.clamp(0.0, 1.0) * 2.0 - 1.0) * BEND_RANGE
}

pub trait PluginInstance: Send {
    fn reset(&mut self, sample_rate: f32);
    fn params(&self) -> &[ParamInfo];
    fn get_param(&self, id: u32) -> f32;
    fn set_param(&mut self, id: u32, value: f32);
    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        host: &DspfHostInfo,
    );
    /// The same as `process` for an effect that listens to another signal (a sidechain). Plugins
    /// that can't do that ignore the key.
    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        _key: (&[f32], &[f32]),
        events: &[DspfEvent],
        host: &DspfHostInfo,
    ) {
        self.process(left, right, events, host);
    }
    /// How many samples later the output comes than the input.
    fn latency(&self) -> u32 {
        0
    }
    /// Live values for the plugin's window; see `DspfPlugin::meters`.
    fn meters(&self) -> [f32; 4] {
        [0.0; 4]
    }
    /// A wheel or knob of a MIDI keyboard moved: controllers 0-127, `AFTERTOUCH` or `PITCH_BEND`.
    /// `value` is 0..1; the pitch wheel rests at 0.5. Counts from the next `process` on.
    fn midi_control(&mut self, _controller: u8, _value: f32) {}
    /// Start `note` as if it had already been sounding for `elapsed_secs`, releasing whatever was
    /// playing before. Used when playback starts in the middle of a note. Returns false when the
    /// plugin can't start a note part-way (a synth, say), and then nothing is changed.
    /// `region` is the note's (start, length) within its recording in seconds, if it is cropped.
    fn resume_note(&mut self, _note: u8, _velocity: f32, _elapsed_secs: f64, _region: Option<(f64, f64)>) -> bool {
        false
    }
}

struct BuiltinInstance<P: DspfPlugin> {
    plugin: P,
    params: Vec<ParamInfo>,
}

impl<P: DspfPlugin> BuiltinInstance<P> {
    fn new(sample_rate: f32) -> Self {
        let plugin = P::create(sample_rate);
        let params = plugin
            .params()
            .iter()
            .map(|p| ParamInfo {
                id: p.id,
                name: p.name.to_string(),
                unit: p.unit.to_string(),
                min: p.min,
                max: p.max,
                default_value: p.default_value,
            })
            .collect();
        Self { plugin, params }
    }
}

impl<P: DspfPlugin> PluginInstance for BuiltinInstance<P> {
    fn reset(&mut self, sample_rate: f32) {
        self.plugin.reset(sample_rate);
    }

    fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    fn get_param(&self, id: u32) -> f32 {
        self.plugin.get_param(id)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.plugin.set_param(id, value);
    }

    fn latency(&self) -> u32 {
        self.plugin.latency()
    }

    fn meters(&self) -> [f32; 4] {
        self.plugin.meters()
    }

    fn midi_control(&mut self, controller: u8, value: f32) {
        if controller == PITCH_BEND {
            self.plugin.pitch_bend(bend_semitones(value));
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        host: &DspfHostInfo,
    ) {
        self.plugin.process(left, right, events, host);
    }

    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: (&[f32], &[f32]),
        events: &[DspfEvent],
        host: &DspfHostInfo,
    ) {
        self.plugin.process_keyed(left, right, key, events, host);
    }
}

struct DynamicInstance {
    // Keep the loaded shared library alive for the lifetime of this instance.
    _library: Arc<Library>,
    descriptor: &'static DspfPluginDescriptor,
    handle: DspfHandle,
    params: Vec<ParamInfo>,
}

// SAFETY: DSPF specifies that a plugin instance handle is exclusively owned by a
// single thread at a time (moved to the audio thread after creation).
unsafe impl Send for DynamicInstance {}

impl Drop for DynamicInstance {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            (self.descriptor.destroy)(self.handle);
            self.handle = std::ptr::null_mut();
        }
    }
}

impl PluginInstance for DynamicInstance {
    fn reset(&mut self, sample_rate: f32) {
        (self.descriptor.reset)(self.handle, sample_rate);
    }

    fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    fn get_param(&self, id: u32) -> f32 {
        (self.descriptor.get_param)(self.handle, id)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        (self.descriptor.set_param)(self.handle, id, value);
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        host: &DspfHostInfo,
    ) {
        let frames = left.len().min(right.len()) as u32;
        (self.descriptor.process)(
            self.handle,
            left.as_mut_ptr(),
            right.as_mut_ptr(),
            frames,
            events.as_ptr(),
            events.len() as u32,
            host as *const DspfHostInfo,
        );
    }
}

enum PluginFactory {
    Builtin(Box<dyn Fn(f32) -> Box<dyn PluginInstance> + Send + Sync>),
    Dynamic {
        library: Arc<Library>,
        descriptor: &'static DspfPluginDescriptor,
    },
}

/// Entry registered in the host's plugin catalog.
pub struct RegisteredPlugin {
    pub metadata: PluginMetadata,
    pub is_external: bool,
    pub path: Option<PathBuf>,
    factory: PluginFactory,
}

/// Catalog of all available built-in and external DSPF plugins.
pub struct PluginRegistry {
    plugins: Vec<RegisteredPlugin>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self {
            plugins: Vec::new(),
        }
    }

    /// Register a statically-linked built-in `DspfPlugin`.
    pub fn register_builtin<P: DspfPlugin>(&mut self) {
        let metadata = P::metadata();
        self.plugins.push(RegisteredPlugin {
            metadata,
            is_external: false,
            path: None,
            factory: PluginFactory::Builtin(Box::new(|sr| Box::new(BuiltinInstance::<P>::new(sr)))),
        });
    }

    /// Scan a directory for external DSPF dynamic libraries and load their descriptors.
    /// Returns the number of newly loaded plugins.
    pub fn scan_directory(&mut self, dir: &Path) -> Vec<Result<PluginMetadata, HostError>> {
        let mut results = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return results;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if is_plugin_library(&path) {
                results.push(self.load_dynamic(&path));
            }
        }
        results
    }

    /// Load a single external DSPF dynamic library from `path`.
    pub fn load_dynamic(&mut self, path: &Path) -> Result<PluginMetadata, HostError> {
        unsafe {
            let library = Arc::new(Library::new(path).map_err(|source| HostError::LoadLibrary {
                path: path.to_path_buf(),
                source,
            })?);

            let entry: libloading::Symbol<DspfEntryFn> =
                library
                    .get(DSPF_ENTRY_SYMBOL)
                    .map_err(|source| HostError::MissingEntry {
                        path: path.to_path_buf(),
                        source,
                    })?;

            let desc_ptr = entry();
            if desc_ptr.is_null() {
                return Err(HostError::NullDescriptor {
                    path: path.to_path_buf(),
                });
            }

            let descriptor: &'static DspfPluginDescriptor = &*desc_ptr;
            if descriptor.abi_version != DSPF_ABI_VERSION {
                return Err(HostError::AbiMismatch {
                    path: path.to_path_buf(),
                    found: descriptor.abi_version,
                    expected: DSPF_ABI_VERSION,
                });
            }

            let metadata = PluginMetadata {
                id: cstr_to_string(descriptor.id),
                name: cstr_to_string(descriptor.name),
                vendor: cstr_to_string(descriptor.vendor),
                version: cstr_to_string(descriptor.version),
                category: descriptor.category,
            };

            // Avoid duplicate plugin IDs if rescanned.
            if self.plugins.iter().any(|p| p.metadata.id == metadata.id) {
                return Ok(metadata);
            }

            self.plugins.push(RegisteredPlugin {
                metadata: metadata.clone(),
                is_external: true,
                path: Some(path.to_path_buf()),
                factory: PluginFactory::Dynamic {
                    library,
                    descriptor,
                },
            });

            Ok(metadata)
        }
    }

    pub fn list(&self) -> &[RegisteredPlugin] {
        &self.plugins
    }

    pub fn find(&self, id: &str) -> Option<&RegisteredPlugin> {
        self.plugins.iter().find(|p| p.metadata.id == id)
    }

    /// Instantiate a plugin by its ID.
    pub fn instantiate(
        &self,
        id: &str,
        sample_rate: f32,
    ) -> Result<Box<dyn PluginInstance>, HostError> {
        let entry = self
            .find(id)
            .ok_or_else(|| HostError::NotFound(id.to_string()))?;

        match &entry.factory {
            PluginFactory::Builtin(factory) => Ok(factory(sample_rate)),
            PluginFactory::Dynamic {
                library,
                descriptor,
            } => {
                let handle = (descriptor.create)(sample_rate);
                if handle.is_null() {
                    return Err(HostError::InstantiationFailed { id: id.to_string() });
                }

                let count = (descriptor.param_count)(handle);
                let mut params = Vec::with_capacity(count as usize);
                for idx in 0..count {
                    let mut raw = DspfParamInfoC {
                        id: 0,
                        name: std::ptr::null(),
                        unit: std::ptr::null(),
                        min: 0.0,
                        max: 1.0,
                        default_value: 0.0,
                    };
                    if (descriptor.param_info)(handle, idx, &mut raw) {
                        params.push(ParamInfo {
                            id: raw.id,
                            name: unsafe { cstr_to_string(raw.name) },
                            unit: unsafe { cstr_to_string(raw.unit) },
                            min: raw.min,
                            max: raw.max,
                            default_value: raw.default_value,
                        });
                    }
                }

                Ok(Box::new(DynamicInstance {
                    _library: Arc::clone(library),
                    descriptor,
                    handle,
                    params,
                }))
            }
        }
    }
}

fn is_plugin_library(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    #[cfg(target_os = "windows")]
    {
        ext.eq_ignore_ascii_case("dll") || ext.eq_ignore_ascii_case("dspf")
    }
    #[cfg(target_os = "linux")]
    {
        ext.eq_ignore_ascii_case("so") || ext.eq_ignore_ascii_case("dspf")
    }
    #[cfg(target_os = "macos")]
    {
        ext.eq_ignore_ascii_case("dylib") || ext.eq_ignore_ascii_case("dspf")
    }
}

unsafe fn cstr_to_string(ptr: *const std::ffi::c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
}
