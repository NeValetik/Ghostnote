//! Minimal clean-room VST 2.4 host.
//!
//! Steinberg's VST2 SDK can no longer be licensed, so the binary interface (the `AEffect`
//! struct, opcodes and MIDI event layout) is declared here from its public, long-stable layout,
//! the same way other open-source hosts do.

use std::ffi::{c_char, c_void};
use std::path::Path;
use std::sync::Arc;

use dspf_api::{DspfEvent, DspfEventKind, DspfHostInfo};
use dspf_host::{AFTERTOUCH, PITCH_BEND, ParamInfo, PluginInstance};
use libloading::Library;

use crate::{MAX_BLOCK, MAX_EXPOSED_PARAMS, VstInfo, c_buf_to_string};

const MAGIC: i32 = i32::from_be_bytes(*b"VstP");

// Plugin opcodes (host → plugin).
const EFF_OPEN: i32 = 0;
const EFF_CLOSE: i32 = 1;
const EFF_GET_PARAM_NAME: i32 = 8;
const EFF_GET_CHUNK: i32 = 23;
const EFF_SET_CHUNK: i32 = 24;
const EFF_EDIT_GET_RECT: i32 = 13;
const EFF_EDIT_OPEN: i32 = 14;
const EFF_EDIT_CLOSE: i32 = 15;
const EFF_EDIT_IDLE: i32 = 19;
const EFF_SET_SAMPLE_RATE: i32 = 10;
const EFF_SET_BLOCK_SIZE: i32 = 11;
const EFF_MAINS_CHANGED: i32 = 12;
const EFF_PROCESS_EVENTS: i32 = 25;
const EFF_GET_EFFECT_NAME: i32 = 45;
const EFF_GET_VENDOR_STRING: i32 = 47;
const EFF_GET_PRODUCT_STRING: i32 = 48;
const EFF_START_PROCESS: i32 = 71;
const EFF_STOP_PROCESS: i32 = 72;

// Host opcodes (plugin → host).
const AM_AUTOMATE: i32 = 0;
const AM_VERSION: i32 = 1;
const AM_CURRENT_ID: i32 = 2;
const AM_IDLE: i32 = 3;
const AM_WANT_MIDI: i32 = 6;
const AM_GET_TIME: i32 = 7;
const AM_IO_CHANGED: i32 = 13;
const AM_SIZE_WINDOW: i32 = 15;
const AM_GET_SAMPLE_RATE: i32 = 16;
const AM_GET_BLOCK_SIZE: i32 = 17;
const AM_GET_CURRENT_PROCESS_LEVEL: i32 = 23;
const AM_GET_VENDOR_STRING: i32 = 32;
const AM_GET_PRODUCT_STRING: i32 = 33;
const AM_GET_VENDOR_VERSION: i32 = 34;
const AM_CAN_DO: i32 = 37;
const AM_UPDATE_DISPLAY: i32 = 42;
const AM_BEGIN_EDIT: i32 = 43;
const AM_END_EDIT: i32 = 44;

const FLAG_HAS_EDITOR: i32 = 1;
const FLAG_CAN_REPLACING: i32 = 1 << 4;
const FLAG_PROGRAM_CHUNKS: i32 = 1 << 5;
const FLAG_IS_SYNTH: i32 = 1 << 8;

const MIDI_EVENT_TYPE: i32 = 1;
const MAX_EVENTS: usize = 512;

type Dispatcher =
    unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type ProcessFn = unsafe extern "C" fn(*mut AEffect, *mut *mut f32, *mut *mut f32, i32);
type SetParamFn = unsafe extern "C" fn(*mut AEffect, i32, f32);
type GetParamFn = unsafe extern "C" fn(*mut AEffect, i32) -> f32;
type HostCallback =
    unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type EntryFn = unsafe extern "C" fn(HostCallback) -> *mut AEffect;

#[repr(C)]
struct AEffect {
    magic: i32,
    dispatcher: Option<Dispatcher>,
    process: Option<ProcessFn>,
    set_parameter: Option<SetParamFn>,
    get_parameter: Option<GetParamFn>,
    num_programs: i32,
    num_params: i32,
    num_inputs: i32,
    num_outputs: i32,
    flags: i32,
    resvd1: isize,
    resvd2: isize,
    initial_delay: i32,
    real_qualities: i32,
    off_qualities: i32,
    io_ratio: f32,
    object: *mut c_void,
    user: *mut c_void,
    unique_id: i32,
    version: i32,
    process_replacing: Option<ProcessFn>,
    process_double_replacing: Option<unsafe extern "C" fn()>,
    future: [c_char; 56],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VstMidiEvent {
    kind: i32,
    byte_size: i32,
    delta_frames: i32,
    flags: i32,
    note_length: i32,
    note_offset: i32,
    midi_data: [u8; 4],
    detune: i8,
    note_off_velocity: u8,
    reserved1: u8,
    reserved2: u8,
}

/// `VstEvents` with a fixed-capacity pointer array (the C struct is variable-length).
#[repr(C)]
struct VstEvents {
    num_events: i32,
    reserved: isize,
    events: [*mut VstMidiEvent; MAX_EVENTS],
}

#[repr(C)]
#[derive(Default)]
struct VstTimeInfo {
    sample_pos: f64,
    sample_rate: f64,
    nano_seconds: f64,
    ppq_pos: f64,
    tempo: f64,
    bar_start_pos: f64,
    cycle_start_pos: f64,
    cycle_end_pos: f64,
    time_sig_numerator: i32,
    time_sig_denominator: i32,
    smpte_offset: i32,
    smpte_frame_rate: i32,
    samples_to_next_clock: i32,
    flags: i32,
}

const TIME_TRANSPORT_PLAYING: i32 = 1 << 1;
const TIME_TEMPO_VALID: i32 = 1 << 10;
const TIME_PPQ_POS_VALID: i32 = 1 << 9;
const TIME_SIG_VALID: i32 = 1 << 13;

/// Host-side data a plugin can reach through `AEffect::user` during callbacks.
struct HostData {
    sample_rate: f32,
    time: VstTimeInfo,
}

unsafe extern "C" fn host_callback(
    effect: *mut AEffect,
    opcode: i32,
    _index: i32,
    _value: isize,
    ptr: *mut c_void,
    _opt: f32,
) -> isize {
    // `user` is unset during the entry-point call, so callbacks must work without it.
    let host = unsafe {
        effect
            .as_ref()
            .and_then(|e| (e.user as *mut HostData).as_mut())
    };
    match opcode {
        AM_VERSION => 2400,
        AM_CURRENT_ID => effect_unique_id(effect),
        AM_IDLE | AM_AUTOMATE | AM_BEGIN_EDIT | AM_END_EDIT | AM_UPDATE_DISPLAY => 1,
        AM_WANT_MIDI => 1,
        AM_GET_TIME => match host {
            Some(h) => &mut h.time as *mut VstTimeInfo as isize,
            None => 0,
        },
        AM_GET_SAMPLE_RATE => host.map(|h| h.sample_rate as isize).unwrap_or(44_100),
        AM_GET_BLOCK_SIZE => MAX_BLOCK as isize,
        // 2 = realtime (audio thread), which is where processing happens.
        AM_GET_CURRENT_PROCESS_LEVEL => 2,
        AM_GET_VENDOR_STRING => write_c_str(ptr, "Ghostnote"),
        AM_GET_PRODUCT_STRING => write_c_str(ptr, "Ghostnote"),
        AM_GET_VENDOR_VERSION => 1,
        AM_CAN_DO => {
            if ptr.is_null() {
                return 0;
            }
            let what = unsafe { std::ffi::CStr::from_ptr(ptr as *const c_char) };
            match what.to_bytes() {
                b"sendVstEvents" | b"sendVstMidiEvent" | b"sendVstTimeInfo" | b"receiveVstEvents"
                | b"receiveVstMidiEvent" | b"supplyIdle" => 1,
                _ => 0,
            }
        }
        // Resizing and I/O changes aren't supported, but saying so is harmless.
        AM_IO_CHANGED | AM_SIZE_WINDOW => 0,
        _ => 0,
    }
}

fn effect_unique_id(effect: *mut AEffect) -> isize {
    unsafe { effect.as_ref().map(|e| e.unique_id as isize).unwrap_or(0) }
}

fn write_c_str(ptr: *mut c_void, text: &str) -> isize {
    if ptr.is_null() {
        return 0;
    }
    // Host strings are limited to 64 bytes including the terminator.
    let bytes = text.as_bytes();
    let n = bytes.len().min(63);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, n);
        *(ptr as *mut u8).add(n) = 0;
    }
    1
}

/// The library to load: the file itself, or the program inside a macOS bundle.
pub(crate) fn binary_path(path: &Path) -> std::path::PathBuf {
    #[cfg(target_os = "macos")]
    if path.is_dir() {
        return crate::bundle::binary_path(path);
    }
    path.to_path_buf()
}

/// Cheap check for the VST2 entry point without loading the library.
pub fn looks_like_vst2(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => bytes.windows(14).any(|w| w == b"VSTPluginMain\0"),
        Err(_) => false,
    }
}

pub struct Vst2Plugin {
    effect: *mut AEffect,
    host: Box<HostData>,
    info: VstInfo,
    params: Vec<ParamInfo>,
    num_params: i32,
    inputs: Vec<Vec<f32>>,
    outputs: Vec<Vec<f32>>,
    in_ptrs: Vec<*mut f32>,
    out_ptrs: Vec<*mut f32>,
    midi: Box<[VstMidiEvent; MAX_EVENTS]>,
    events: Box<VstEvents>,
    held: [bool; 128],
    /// Wheels and knobs that moved since the last block.
    moved: Vec<[u8; 3]>,
    // Declared last so it's dropped after the plugin is closed.
    _lib: Arc<Library>,
}

// The raw pointers are only used by the thread that currently owns the plugin.
unsafe impl Send for Vst2Plugin {}

impl Vst2Plugin {
    pub fn load(path: &Path, sample_rate: f32) -> Result<Self, String> {
        let lib = unsafe { Library::new(binary_path(path)) }
            .map_err(|e| format!("Could not load {}: {e}", path.display()))?;
        let entry: EntryFn = unsafe {
            *lib.get::<EntryFn>(b"VSTPluginMain\0")
                .or_else(|_| lib.get::<EntryFn>(b"main\0"))
                .map_err(|_| "Not a VST2 plugin (no VSTPluginMain entry point)".to_string())?
        };

        let effect = unsafe { entry(host_callback) };
        let fx = unsafe { effect.as_mut() }.ok_or("The plugin failed to start")?;
        if fx.magic != MAGIC {
            return Err("Not a VST2 plugin (bad magic number)".into());
        }
        if fx.flags & FLAG_CAN_REPLACING == 0 || fx.process_replacing.is_none() {
            return Err("This VST2 plugin is too old (no processReplacing)".into());
        }

        let mut host = Box::new(HostData {
            sample_rate,
            time: VstTimeInfo {
                sample_rate: sample_rate as f64,
                tempo: 120.0,
                time_sig_numerator: 4,
                time_sig_denominator: 4,
                flags: TIME_TEMPO_VALID | TIME_SIG_VALID | TIME_PPQ_POS_VALID,
                ..Default::default()
            },
        });
        fx.user = &mut *host as *mut HostData as *mut c_void;

        let num_inputs = fx.num_inputs.max(0) as usize;
        let num_outputs = fx.num_outputs.max(0) as usize;
        let num_params = fx.num_params.max(0);
        let is_instrument = fx.flags & FLAG_IS_SYNTH != 0;

        let mut plugin = Self {
            effect,
            host,
            info: VstInfo {
                name: String::new(),
                vendor: String::new(),
                is_instrument,
            },
            params: Vec::new(),
            num_params,
            inputs: vec![vec![0.0; MAX_BLOCK]; num_inputs],
            outputs: vec![vec![0.0; MAX_BLOCK]; num_outputs],
            in_ptrs: Vec::new(),
            out_ptrs: Vec::new(),
            midi: Box::new(
                [VstMidiEvent {
                    kind: MIDI_EVENT_TYPE,
                    byte_size: std::mem::size_of::<VstMidiEvent>() as i32,
                    delta_frames: 0,
                    flags: 1, // realtime
                    note_length: 0,
                    note_offset: 0,
                    midi_data: [0; 4],
                    detune: 0,
                    note_off_velocity: 0,
                    reserved1: 0,
                    reserved2: 0,
                }; MAX_EVENTS],
            ),
            events: Box::new(VstEvents {
                num_events: 0,
                reserved: 0,
                events: [std::ptr::null_mut(); MAX_EVENTS],
            }),
            held: [false; 128],
            moved: Vec::with_capacity(MAX_EVENTS / 2),
            _lib: Arc::new(lib),
        };
        plugin.in_ptrs = plugin.inputs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        plugin.out_ptrs = plugin.outputs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        for i in 0..MAX_EVENTS {
            plugin.events.events[i] = &mut plugin.midi[i] as *mut VstMidiEvent;
        }

        plugin.dispatch(EFF_OPEN, 0, 0, std::ptr::null_mut(), 0.0);
        plugin.dispatch(EFF_SET_SAMPLE_RATE, 0, 0, std::ptr::null_mut(), sample_rate);
        plugin.dispatch(EFF_SET_BLOCK_SIZE, 0, MAX_BLOCK as isize, std::ptr::null_mut(), 0.0);

        let name = plugin.get_string(EFF_GET_EFFECT_NAME);
        let product = plugin.get_string(EFF_GET_PRODUCT_STRING);
        plugin.info.name = if !name.is_empty() {
            name
        } else if !product.is_empty() {
            product
        } else {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        plugin.info.vendor = plugin.get_string(EFF_GET_VENDOR_STRING);

        plugin.params = (0..num_params.min(MAX_EXPOSED_PARAMS as i32))
            .map(|i| {
                let mut buf = [0 as c_char; 256];
                plugin.dispatch(EFF_GET_PARAM_NAME, i, 0, buf.as_mut_ptr() as *mut c_void, 0.0);
                let mut name = c_buf_to_string(&buf);
                if name.is_empty() {
                    name = format!("Param {}", i + 1);
                }
                ParamInfo {
                    id: i as u32,
                    name,
                    unit: String::new(),
                    min: 0.0,
                    max: 1.0,
                    default_value: plugin.raw_get_param(i),
                }
            })
            .collect();

        plugin.dispatch(EFF_MAINS_CHANGED, 0, 1, std::ptr::null_mut(), 0.0);
        plugin.dispatch(EFF_START_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
        Ok(plugin)
    }

    pub fn info(&self) -> &VstInfo {
        &self.info
    }

    /// Main-thread handle for opening the plugin's editor.
    pub fn editor_handle(&self) -> Vst2Editor {
        Vst2Editor {
            effect: self.effect,
            has_editor: unsafe { (*self.effect).flags } & FLAG_HAS_EDITOR != 0,
        }
    }

    fn dispatch(&self, opcode: i32, index: i32, value: isize, ptr: *mut c_void, opt: f32) -> isize {
        unsafe {
            match (*self.effect).dispatcher {
                Some(d) => d(self.effect, opcode, index, value, ptr, opt),
                None => 0,
            }
        }
    }

    fn get_string(&self, opcode: i32) -> String {
        let mut buf = [0 as c_char; 256];
        self.dispatch(opcode, 0, 0, buf.as_mut_ptr() as *mut c_void, 0.0);
        c_buf_to_string(&buf)
    }

    fn raw_get_param(&self, index: i32) -> f32 {
        unsafe {
            match (*self.effect).get_parameter {
                Some(f) => f(self.effect, index),
                None => 0.0,
            }
        }
    }

    fn push_midi(&mut self, offset: u32, bytes: [u8; 3]) {
        let n = self.events.num_events as usize;
        if n >= MAX_EVENTS {
            return;
        }
        let ev = &mut self.midi[n];
        ev.delta_frames = offset as i32;
        ev.midi_data = [bytes[0], bytes[1], bytes[2], 0];
        self.events.num_events += 1;
    }

    fn run(&mut self, offset: usize, frames: usize, left: &mut [f32], right: &mut [f32]) {
        for buf in self.inputs.iter_mut() {
            buf[..frames].fill(0.0);
        }
        match self.inputs.len() {
            0 => {}
            1 => {
                for i in 0..frames {
                    self.inputs[0][i] = 0.5 * (left[offset + i] + right[offset + i]);
                }
            }
            _ => {
                self.inputs[0][..frames].copy_from_slice(&left[offset..offset + frames]);
                self.inputs[1][..frames].copy_from_slice(&right[offset..offset + frames]);
            }
        }
        for buf in self.outputs.iter_mut() {
            buf[..frames].fill(0.0);
        }
        unsafe {
            if let Some(process) = (*self.effect).process_replacing {
                process(
                    self.effect,
                    self.in_ptrs.as_mut_ptr(),
                    self.out_ptrs.as_mut_ptr(),
                    frames as i32,
                );
            }
        }
        match self.outputs.len() {
            0 => {}
            1 => {
                left[offset..offset + frames].copy_from_slice(&self.outputs[0][..frames]);
                right[offset..offset + frames].copy_from_slice(&self.outputs[0][..frames]);
            }
            _ => {
                left[offset..offset + frames].copy_from_slice(&self.outputs[0][..frames]);
                right[offset..offset + frames].copy_from_slice(&self.outputs[1][..frames]);
            }
        }
    }
}

impl PluginInstance for Vst2Plugin {
    fn midi_control(&mut self, controller: u8, value: f32) {
        let value = value.clamp(0.0, 1.0);
        let seven = (value * 127.0).round() as u8;
        let bytes = match controller {
            PITCH_BEND => {
                let v = ((value * 16_384.0).round() as u16).min(16_383);
                [0xE0, (v & 0x7f) as u8, (v >> 7) as u8]
            }
            AFTERTOUCH => [0xD0, seven, 0],
            c => [0xB0, c & 0x7f, seven],
        };
        // The latest place of a wheel is enough.
        let same = |m: &[u8; 3]| m[0] == bytes[0] && (bytes[0] != 0xB0 || m[1] == bytes[1]);
        if let Some(m) = self.moved.iter_mut().find(|m| same(m)) {
            *m = bytes;
        } else if self.moved.len() < self.moved.capacity() {
            self.moved.push(bytes);
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        self.host.sample_rate = sample_rate;
        self.host.time.sample_rate = sample_rate as f64;
        self.dispatch(EFF_STOP_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_MAINS_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_SET_SAMPLE_RATE, 0, 0, std::ptr::null_mut(), sample_rate);
        self.dispatch(EFF_MAINS_CHANGED, 0, 1, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_START_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
    }

    fn latency(&self) -> u32 {
        unsafe { (*self.effect).initial_delay }.max(0) as u32
    }

    fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    fn get_param(&self, id: u32) -> f32 {
        if (id as i32) < self.num_params {
            self.raw_get_param(id as i32)
        } else {
            0.0
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if (id as i32) >= self.num_params {
            return;
        }
        unsafe {
            if let Some(f) = (*self.effect).set_parameter {
                f(self.effect, id as i32, value.clamp(0.0, 1.0));
            }
        }
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        host: &DspfHostInfo,
    ) {
        let frames = left.len().min(right.len());
        let time = &mut self.host.time;
        time.tempo = host.bpm as f64;
        time.sample_rate = host.sample_rate as f64;
        if host.is_playing {
            time.flags |= TIME_TRANSPORT_PLAYING;
            time.sample_pos += frames as f64;
            time.ppq_pos = time.sample_pos / host.sample_rate as f64 * host.bpm as f64 / 60.0;
        } else {
            time.flags &= !TIME_TRANSPORT_PLAYING;
        }

        let mut start = 0;
        while start < frames {
            let len = (frames - start).min(MAX_BLOCK);
            let end = start + len;

            self.events.num_events = 0;
            for i in 0..self.moved.len() {
                self.push_midi(0, self.moved[i]);
            }
            self.moved.clear();
            for ev in events {
                let at = ev.sample_offset as usize;
                if at < start || at >= end {
                    continue;
                }
                let offset = (at - start) as u32;
                match ev.kind {
                    DspfEventKind::NoteOn => {
                        let vel = ((ev.velocity * 127.0).round() as u8).clamp(1, 127);
                        self.held[(ev.note & 127) as usize] = true;
                        self.push_midi(offset, [0x90, ev.note & 127, vel]);
                    }
                    DspfEventKind::NoteOff => {
                        self.held[(ev.note & 127) as usize] = false;
                        self.push_midi(offset, [0x80, ev.note & 127, 64]);
                    }
                    DspfEventKind::AllNotesOff => {
                        for note in 0..128u8 {
                            if self.held[note as usize] {
                                self.held[note as usize] = false;
                                self.push_midi(offset, [0x80, note, 0]);
                            }
                        }
                        // CC 123: all notes off, for voices we didn't start.
                        self.push_midi(offset, [0xB0, 123, 0]);
                    }
                    DspfEventKind::ParamChange => self.set_param(ev.param_id, ev.param_value),
                }
            }
            if self.events.num_events > 0 {
                let ptr = &mut *self.events as *mut VstEvents as *mut c_void;
                self.dispatch(EFF_PROCESS_EVENTS, 0, 0, ptr, 0.0);
            }

            self.run(start, len, left, right);
            start = end;
        }
    }
}

impl Drop for Vst2Plugin {
    fn drop(&mut self) {
        self.dispatch(EFF_STOP_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_MAINS_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_CLOSE, 0, 0, std::ptr::null_mut(), 0.0);
    }
}

/// The plugin's `AEffect`, used on the main thread for its editor. Only valid while the plugin
/// is alive: close the editor before the plugin is dropped.
pub struct Vst2Editor {
    effect: *mut AEffect,
    pub(crate) has_editor: bool,
}

unsafe impl Send for Vst2Editor {}
unsafe impl Sync for Vst2Editor {}

#[repr(C)]
struct ERect {
    top: i16,
    left: i16,
    bottom: i16,
    right: i16,
}

impl Vst2Editor {
    fn dispatch(&self, opcode: i32, value: isize, ptr: *mut c_void) -> isize {
        unsafe {
            match (*self.effect).dispatcher {
                Some(d) => d(self.effect, opcode, 0, value, ptr, 0.0),
                None => 0,
            }
        }
    }

    /// The plugin's state: its own chunk when it supports one, else every parameter value.
    pub fn get_state(&self) -> Option<crate::PluginState> {
        unsafe {
            let fx = &*self.effect;
            if fx.flags & FLAG_PROGRAM_CHUNKS != 0 {
                let mut ptr: *mut c_void = std::ptr::null_mut();
                let len = self.dispatch(EFF_GET_CHUNK, 0, &mut ptr as *mut *mut c_void as *mut c_void);
                if len > 0 && !ptr.is_null() {
                    let bytes = std::slice::from_raw_parts(ptr as *const u8, len as usize).to_vec();
                    return Some(crate::PluginState::Vst2Chunk(bytes));
                }
            }
            let get = fx.get_parameter?;
            let values = (0..fx.num_params.max(0)).map(|i| get(self.effect, i)).collect();
            Some(crate::PluginState::Vst2Params(values))
        }
    }

    pub fn set_state(&self, state: &crate::PluginState) -> bool {
        unsafe {
            match state {
                crate::PluginState::Vst2Chunk(bytes) => {
                    let Some(d) = (*self.effect).dispatcher else { return false };
                    d(self.effect, EFF_SET_CHUNK, 0, bytes.len() as isize, bytes.as_ptr() as *mut c_void, 0.0);
                    true
                }
                crate::PluginState::Vst2Params(values) => {
                    let Some(set) = (*self.effect).set_parameter else { return false };
                    let n = (*self.effect).num_params.max(0) as usize;
                    for (i, v) in values.iter().take(n).enumerate() {
                        set(self.effect, i as i32, *v);
                    }
                    true
                }
                crate::PluginState::Vst3(_) => false,
            }
        }
    }

    pub(crate) fn clone_handle(&self) -> Vst2Editor {
        Vst2Editor {
            effect: self.effect,
            has_editor: self.has_editor,
        }
    }

    pub(crate) fn open(&self, parent: *mut c_void) {
        self.dispatch(EFF_EDIT_OPEN, 0, parent);
    }

    pub(crate) fn close(&self) {
        self.dispatch(EFF_EDIT_CLOSE, 0, std::ptr::null_mut());
    }

    pub(crate) fn idle(&self) {
        self.dispatch(EFF_EDIT_IDLE, 0, std::ptr::null_mut());
    }

    /// Editor size in pixels, if the plugin reports one.
    pub(crate) fn size(&self) -> Option<(i32, i32)> {
        let mut rect: *mut ERect = std::ptr::null_mut();
        self.dispatch(EFF_EDIT_GET_RECT, 0, &mut rect as *mut *mut ERect as *mut c_void);
        let r = unsafe { rect.as_ref()? };
        let (w, h) = ((r.right - r.left) as i32, (r.bottom - r.top) as i32);
        (w > 0 && h > 0).then_some((w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts_match_the_abi() {
        assert_eq!(std::mem::size_of::<VstMidiEvent>(), 32);
        if cfg!(target_pointer_width = "64") {
            // magic + 4 fn ptrs + 5 ints + 2 intptrs + 3 ints + float + 2 ptrs + 2 ints
            // + 2 fn ptrs + 56 bytes, with x64 alignment.
            assert_eq!(std::mem::offset_of!(AEffect, dispatcher), 8);
            assert_eq!(std::mem::offset_of!(AEffect, num_programs), 40);
            assert_eq!(std::mem::offset_of!(AEffect, resvd1), 64);
            assert_eq!(std::mem::offset_of!(AEffect, object), 96);
            assert_eq!(std::mem::offset_of!(AEffect, unique_id), 112);
            assert_eq!(std::mem::offset_of!(AEffect, process_replacing), 120);
            assert_eq!(std::mem::offset_of!(VstEvents, events), 16);
        }
    }
}
