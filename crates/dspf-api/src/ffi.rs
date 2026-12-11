//! Stable C-ABI definitions for the Depeche Studio Plugin Format (DSPF).
//!
//! External plugins compiled as dynamic libraries (`.dll`, `.so`, `.dylib`) must export:
//! ```c
//! const DspfPluginDescriptor* dspf_get_descriptor(void);
//! ```

use std::ffi::{c_char, c_void};

/// Current DSPF ABI version. Hosts reject plugins compiled against a different major ABI.
pub const DSPF_ABI_VERSION: u32 = 1;

/// Symbol name exported by every DSPF dynamic library.
pub const DSPF_ENTRY_SYMBOL: &[u8] = b"dspf_get_descriptor\0";

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspfCategory {
    Instrument = 0,
    Effect = 1,
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspfEventKind {
    NoteOn = 0,
    NoteOff = 1,
    AllNotesOff = 2,
    ParamChange = 3,
}

/// Sample-accurate event delivered to a plugin during a `process` block.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DspfEvent {
    /// Frame offset within the current audio buffer (`0..frames`).
    pub sample_offset: u32,
    pub kind: DspfEventKind,
    /// MIDI note number (0..=127) for NoteOn / NoteOff.
    pub note: u8,
    pub _pad: [u8; 3],
    /// Normalized velocity (0.0..=1.0) for NoteOn.
    pub velocity: f32,
    /// Parameter ID for ParamChange.
    pub param_id: u32,
    /// Parameter value for ParamChange.
    pub param_value: f32,
}

impl DspfEvent {
    pub fn note_on(sample_offset: u32, note: u8, velocity: f32) -> Self {
        Self {
            sample_offset,
            kind: DspfEventKind::NoteOn,
            note,
            _pad: [0; 3],
            velocity: velocity.clamp(0.0, 1.0),
            param_id: 0,
            param_value: 0.0,
        }
    }

    pub fn note_off(sample_offset: u32, note: u8) -> Self {
        Self {
            sample_offset,
            kind: DspfEventKind::NoteOff,
            note,
            _pad: [0; 3],
            velocity: 0.0,
            param_id: 0,
            param_value: 0.0,
        }
    }

    pub fn all_notes_off(sample_offset: u32) -> Self {
        Self {
            sample_offset,
            kind: DspfEventKind::AllNotesOff,
            note: 0,
            _pad: [0; 3],
            velocity: 0.0,
            param_id: 0,
            param_value: 0.0,
        }
    }

    pub fn param_change(sample_offset: u32, param_id: u32, param_value: f32) -> Self {
        Self {
            sample_offset,
            kind: DspfEventKind::ParamChange,
            note: 0,
            _pad: [0; 3],
            velocity: 0.0,
            param_id,
            param_value,
        }
    }
}

/// Host transport & audio context passed into `process`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DspfHostInfo {
    pub sample_rate: f32,
    pub bpm: f32,
    pub is_playing: bool,
}

/// Static description of an automatable plugin parameter.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DspfParamInfoC {
    pub id: u32,
    pub name: *const c_char,
    pub unit: *const c_char,
    pub min: f32,
    pub max: f32,
    pub default_value: f32,
}

/// Opaque handle to a plugin instance owned by the host.
pub type DspfHandle = *mut c_void;

/// Vtable + metadata returned by `dspf_get_descriptor`.
#[repr(C)]
pub struct DspfPluginDescriptor {
    pub abi_version: u32,
    pub id: *const c_char,
    pub name: *const c_char,
    pub vendor: *const c_char,
    pub version: *const c_char,
    pub category: DspfCategory,

    pub create: extern "C" fn(sample_rate: f32) -> DspfHandle,
    pub destroy: extern "C" fn(handle: DspfHandle),
    pub reset: extern "C" fn(handle: DspfHandle, sample_rate: f32),
    pub param_count: extern "C" fn(handle: DspfHandle) -> u32,
    pub param_info: extern "C" fn(handle: DspfHandle, index: u32, out: *mut DspfParamInfoC) -> bool,
    pub get_param: extern "C" fn(handle: DspfHandle, id: u32) -> f32,
    pub set_param: extern "C" fn(handle: DspfHandle, id: u32, value: f32),
    pub process: extern "C" fn(
        handle: DspfHandle,
        left: *mut f32,
        right: *mut f32,
        frames: u32,
        events: *const DspfEvent,
        event_count: u32,
        host: *const DspfHostInfo,
    ),
}

// Descriptor holds only static C strings and function pointers.
unsafe impl Sync for DspfPluginDescriptor {}
unsafe impl Send for DspfPluginDescriptor {}

/// Signature of the dynamic library entry point.
pub type DspfEntryFn = unsafe extern "C" fn() -> *const DspfPluginDescriptor;
