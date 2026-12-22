//! VST3 hosting on top of the `vst3` crate's COM bindings.

use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dspf_api::{DspfEvent, DspfEventKind, DspfHostInfo};
use dspf_host::{PITCH_BEND, ParamInfo, PluginInstance};
use libloading::Library;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, BusDirections_, BusInfo, Event, Event__type0,
    IAttributeList, IAttributeList_, IAttributeList_iid, IAttributeListTrait, IMessage,
    IMessage_iid, IMessageTrait, TChar, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentHandlerTrait,
    IComponentTrait, IConnectionPoint, IConnectionPointTrait, IEditController, IEditControllerTrait,
    IEventList, IEventListTrait, IMidiMapping, IMidiMappingTrait, IHostApplication, IHostApplicationTrait, IParamValueQueue,
    IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, MediaTypes_, NoteOffEvent,
    NoteOnEvent, ParamID, ParamValue, ParameterInfo, ProcessContext, ProcessData, ProcessModes_,
    ProcessSetup, SpeakerArr, SpeakerArrangement, String128, SymbolicSampleSizes_,
};
use vst3::Steinberg::{
    FIDString, FUnknown, IBStream, IBStreamTrait, IBStream_, IPluginBaseTrait, IPluginFactory,
    IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2, TUID,
    int32, int64, kInvalidArgument, kResultFalse, kResultOk, tresult,
};
use vst3::{Class, ComPtr, ComWrapper, Interface};

use crate::{MAX_BLOCK, MAX_EXPOSED_PARAMS, VstInfo, c_buf_to_string, utf16_to_string};

const AUDIO_MODULE_CLASS: &str = "Audio Module Class";
const MAX_EVENTS: usize = 512;
/// Loading a project sets every parameter within one block, and what doesn't fit is lost. A few more
/// for those that aren't exposed, such as the one that picks a preset.
const MAX_PARAM_QUEUES: usize = crate::MAX_EXPOSED_PARAMS + 8;

// ParameterInfo flags.
const PARAM_READ_ONLY: i32 = 1 << 1;
const PARAM_HIDDEN: i32 = 1 << 4;
const PARAM_PROGRAM_CHANGE: i32 = 1 << 15;
const PARAM_BYPASS: i32 = 1 << 16;

// ProcessContext state flags.
const CTX_PLAYING: u32 = 1 << 1;
const CTX_PROJECT_TIME_MUSIC_VALID: u32 = 1 << 9;
const CTX_TEMPO_VALID: u32 = 1 << 10;
const CTX_TIME_SIG_VALID: u32 = 1 << 13;

// --------------------------------------------------------------------------------------------
// Module loading: libraries stay loaded for the life of the app. Unloading plugin libraries
// while their statics or helper threads are still alive is a classic source of crashes.

struct Module {
    factory: ComPtr<IPluginFactory>,
}

// The factory is only used while holding the MODULES lock.
unsafe impl Send for Module {}

static MODULES: Mutex<Option<HashMap<PathBuf, Module>>> = Mutex::new(None);

/// Whether a `.vst3` path actually contains a loadable library for this platform. Leftover
/// bundle folders from uninstalled plugins are common and have none.
pub fn has_binary(path: &Path) -> bool {
    binary_path(path).is_file()
}

/// The library inside a `.vst3` bundle, or the path itself for single-file plugins.
pub(crate) fn binary_path(path: &Path) -> PathBuf {
    if !path.is_dir() {
        return path.to_path_buf();
    }
    #[cfg(target_os = "macos")]
    return crate::bundle::binary_path(path);
    #[cfg(not(target_os = "macos"))]
    {
        let (arch_dir, ext) = if cfg!(target_os = "windows") {
            (if cfg!(target_arch = "aarch64") { "arm64-win" } else { "x86_64-win" }, "vst3")
        } else {
            (if cfg!(target_arch = "aarch64") { "aarch64-linux" } else { "x86_64-linux" }, "so")
        };
        // Not `set_extension`, which would cut a name like "Synth 1.5" short.
        let mut name = path.file_stem().map(|s| s.to_os_string()).unwrap_or_default();
        name.push(".");
        name.push(ext);
        path.join("Contents").join(arch_dir).join(name)
    }
}

/// Runs the plugin's own start-up code. VST3 asks for this right after loading the library.
#[allow(unused_variables)]
fn enter_module(path: &Path, lib: &Library) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    unsafe {
        if let Ok(init) = lib.get::<unsafe extern "system" fn() -> bool>(b"InitDll\0") {
            init();
        }
    }
    #[cfg(target_os = "macos")]
    crate::bundle::enter(path, lib)?;
    #[cfg(target_os = "linux")]
    unsafe {
        use libloading::os::unix::{Library as UnixLibrary, RTLD_LAZY};
        // The plugin wants the library's handle, to find where it was installed. Opening it again
        // gives the same one; it is never closed, like the library itself.
        if let Ok(entry) = lib.get::<unsafe extern "C" fn(*mut c_void) -> bool>(b"ModuleEntry\0") {
            let same = UnixLibrary::open(Some(binary_path(path)), RTLD_LAZY).map_err(|e| e.to_string())?;
            if !entry(same.into_raw()) {
                return Err("The plugin failed to start".into());
            }
        }
    }
    Ok(())
}

fn with_factory<R>(path: &Path, f: impl FnOnce(&ComPtr<IPluginFactory>) -> R) -> Result<R, String> {
    let mut guard = MODULES.lock().map_err(|_| "Plugin module table is poisoned")?;
    let modules = guard.get_or_insert_with(HashMap::new);
    let key = path.to_path_buf();
    if !modules.contains_key(&key) {
        let bin = binary_path(path);
        if !bin.is_file() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return Err(format!(
                "{name} is incomplete: its plugin binary is missing ({}). Reinstall the plugin.",
                bin.strip_prefix(path).unwrap_or(&bin).display()
            ));
        }
        let lib = unsafe { Library::new(&bin) }
            .map_err(|e| format!("Could not load {}: {e}", bin.display()))?;
        // Leaked on purpose; see the note above `Module`.
        let lib: &'static Library = Box::leak(Box::new(lib));
        enter_module(path, lib)?;
        unsafe {
            let get_factory = lib
                .get::<unsafe extern "system" fn() -> *mut IPluginFactory>(b"GetPluginFactory\0")
                .map_err(|_| "Not a VST3 plugin (no GetPluginFactory)".to_string())?;
            let factory = ComPtr::from_raw(get_factory()).ok_or("The plugin has no factory")?;
            modules.insert(key.clone(), Module { factory });
        }
    }
    Ok(f(&modules[&key].factory))
}

// --------------------------------------------------------------------------------------------
// Host-side COM objects.

struct HostApplication;

impl Class for HostApplication {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApplication {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        let text: Vec<u16> = "Ghostnote".encode_utf16().collect();
        let dst = unsafe { &mut *name };
        dst.fill(0);
        dst[..text.len()].copy_from_slice(&text);
        kResultOk
    }

    /// Plugins whose editor and audio parts are separate objects talk through `IMessage`s
    /// that the host must create. Many plugins don't check for failure here, so refusing
    /// crashes them (typically as soon as their editor opens).
    unsafe fn createInstance(&self, cid: *mut TUID, iid: *mut TUID, obj: *mut *mut c_void) -> tresult {
        if obj.is_null() {
            return kInvalidArgument;
        }
        unsafe { *obj = std::ptr::null_mut() };
        if cid.is_null() || iid.is_null() {
            return kInvalidArgument;
        }
        let (cid, iid) = unsafe { (*cid, *iid) };
        let wants = |id: &TUID| cid == *id && iid == *id;
        if wants(&IMessage_iid) {
            if let Some(ptr) = ComWrapper::new(HostMessage::default()).to_com_ptr::<IMessage>() {
                unsafe { *obj = ptr.into_raw() as *mut c_void };
                return kResultOk;
            }
        } else if wants(&IAttributeList_iid) {
            if let Some(ptr) = ComWrapper::new(AttributeList::default()).to_com_ptr::<IAttributeList>() {
                unsafe { *obj = ptr.into_raw() as *mut c_void };
                return kResultOk;
            }
        }
        kResultFalse
    }
}

// --------------------------------------------------------------------------------------------
// Messages between a plugin's controller and processor

enum Attr {
    Int(i64),
    Float(f64),
    Str(Vec<u16>),
    Bin(Vec<u8>),
}

/// Typed key/value storage attached to a message.
#[derive(Default)]
struct AttributeList {
    values: Mutex<HashMap<Vec<u8>, Attr>>,
}

impl Class for AttributeList {
    type Interfaces = (IAttributeList,);
}

fn attr_key(id: IAttributeList_::AttrID) -> Option<Vec<u8>> {
    if id.is_null() {
        return None;
    }
    Some(unsafe { std::ffi::CStr::from_ptr(id) }.to_bytes().to_vec())
}

impl AttributeList {
    fn set(&self, id: IAttributeList_::AttrID, value: Attr) -> tresult {
        let (Some(key), Ok(mut map)) = (attr_key(id), self.values.lock()) else {
            return kInvalidArgument;
        };
        map.insert(key, value);
        kResultOk
    }

    fn with<R>(&self, id: IAttributeList_::AttrID, f: impl FnOnce(&Attr) -> Option<R>) -> Option<R> {
        let key = attr_key(id)?;
        let map = self.values.lock().ok()?;
        f(map.get(&key)?)
    }
}

impl IAttributeListTrait for AttributeList {
    unsafe fn setInt(&self, id: IAttributeList_::AttrID, value: int64) -> tresult {
        self.set(id, Attr::Int(value))
    }

    unsafe fn getInt(&self, id: IAttributeList_::AttrID, value: *mut int64) -> tresult {
        match (value.is_null(), self.with(id, |a| if let Attr::Int(v) = a { Some(*v) } else { None })) {
            (false, Some(v)) => {
                unsafe { *value = v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setFloat(&self, id: IAttributeList_::AttrID, value: f64) -> tresult {
        self.set(id, Attr::Float(value))
    }

    unsafe fn getFloat(&self, id: IAttributeList_::AttrID, value: *mut f64) -> tresult {
        match (value.is_null(), self.with(id, |a| if let Attr::Float(v) = a { Some(*v) } else { None })) {
            (false, Some(v)) => {
                unsafe { *value = v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setString(&self, id: IAttributeList_::AttrID, string: *const TChar) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let mut text = Vec::new();
        let mut i = 0;
        while text.len() < 1 << 20 {
            let c = unsafe { *string.add(i) };
            if c == 0 {
                break;
            }
            text.push(c);
            i += 1;
        }
        self.set(id, Attr::Str(text))
    }

    unsafe fn getString(&self, id: IAttributeList_::AttrID, string: *mut TChar, size_in_bytes: u32) -> tresult {
        let cap = size_in_bytes as usize / 2;
        if string.is_null() || cap == 0 {
            return kInvalidArgument;
        }
        self.with(id, |a| {
            let Attr::Str(text) = a else { return None };
            let n = text.len().min(cap - 1);
            unsafe {
                std::ptr::copy_nonoverlapping(text.as_ptr(), string, n);
                *string.add(n) = 0;
            }
            Some(kResultOk)
        })
        .unwrap_or(kResultFalse)
    }

    unsafe fn setBinary(&self, id: IAttributeList_::AttrID, data: *const c_void, size_in_bytes: u32) -> tresult {
        let bytes = if data.is_null() || size_in_bytes == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(data as *const u8, size_in_bytes as usize) }.to_vec()
        };
        self.set(id, Attr::Bin(bytes))
    }

    unsafe fn getBinary(
        &self,
        id: IAttributeList_::AttrID,
        data: *mut *const c_void,
        size_in_bytes: *mut u32,
    ) -> tresult {
        if data.is_null() || size_in_bytes.is_null() {
            return kInvalidArgument;
        }
        // The pointer stays valid while the list lives and the value isn't replaced, as the
        // SDK's own implementation guarantees.
        self.with(id, |a| {
            let Attr::Bin(bytes) = a else { return None };
            unsafe {
                *data = bytes.as_ptr() as *const c_void;
                *size_in_bytes = bytes.len() as u32;
            }
            Some(kResultOk)
        })
        .unwrap_or(kResultFalse)
    }
}

struct HostMessage {
    id: Mutex<std::ffi::CString>,
    attributes: ComWrapper<AttributeList>,
}

impl Default for HostMessage {
    fn default() -> Self {
        Self {
            id: Mutex::new(std::ffi::CString::default()),
            attributes: ComWrapper::new(AttributeList::default()),
        }
    }
}

impl Class for HostMessage {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for HostMessage {
    unsafe fn getMessageID(&self) -> FIDString {
        // The CString's buffer doesn't move when the guard drops; it lives until the next
        // setMessageID, matching the SDK.
        match self.id.lock() {
            Ok(id) => id.as_ptr(),
            Err(_) => std::ptr::null(),
        }
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        let value = if id.is_null() {
            std::ffi::CString::default()
        } else {
            unsafe { std::ffi::CStr::from_ptr(id) }.to_owned()
        };
        if let Ok(mut slot) = self.id.lock() {
            *slot = value;
        }
    }

    /// Not reference-counted for the caller, as in the SDK.
    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        self.attributes
            .as_com_ref::<IAttributeList>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut())
    }
}

/// Parameter edits made in the plugin's own editor, waiting for the audio thread.
pub(crate) type EditQueue = Arc<Mutex<Vec<(ParamID, ParamValue)>>>;

/// Receives edits from the plugin's controller (its editor window) and queues them for the
/// processor, which only learns about parameter changes through `process`.
struct ComponentHandler {
    edits: EditQueue,
}

impl Class for ComponentHandler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        if let Ok(mut q) = self.edits.lock() {
            if let Some(slot) = q.iter_mut().find(|(pid, _)| *pid == id) {
                slot.1 = value;
            } else if q.len() < 1024 {
                q.push((id, value));
            }
        }
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, _flags: int32) -> tresult {
        kResultOk
    }
}

/// Interior mutability for COM objects whose methods take `&self`. Each object is only used
/// by the thread that currently owns the plugin, never concurrently.
struct Cell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for Cell<T> {}
unsafe impl<T: Send> Send for Cell<T> {}

impl<T> Cell<T> {
    fn new(v: T) -> Self {
        Self(UnsafeCell::new(v))
    }
    #[allow(clippy::mut_from_ref)]
    fn get(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }
}

struct EventList {
    events: Cell<Vec<Event>>,
}

impl Class for EventList {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EventList {
    unsafe fn getEventCount(&self) -> int32 {
        self.events.get().len() as int32
    }

    unsafe fn getEvent(&self, index: int32, e: *mut Event) -> tresult {
        match self.events.get().get(index as usize) {
            Some(ev) if !e.is_null() => {
                unsafe { *e = *ev };
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn addEvent(&self, e: *mut Event) -> tresult {
        let list = self.events.get();
        if e.is_null() || list.len() >= MAX_EVENTS {
            return kResultFalse;
        }
        list.push(unsafe { *e });
        kResultOk
    }
}

struct ParamQueue {
    data: Cell<(ParamID, Vec<(int32, ParamValue)>)>,
}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.data.get().0
    }

    unsafe fn getPointCount(&self) -> int32 {
        self.data.get().1.len() as int32
    }

    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        match self.data.get().1.get(index as usize) {
            Some(&(o, v)) if !offset.is_null() && !value.is_null() => {
                unsafe {
                    *offset = o;
                    *value = v;
                }
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn addPoint(&self, offset: int32, value: ParamValue, index: *mut int32) -> tresult {
        let points = &mut self.data.get().1;
        points.push((offset, value));
        if !index.is_null() {
            unsafe { *index = points.len() as int32 - 1 };
        }
        kResultOk
    }
}

struct ParameterChanges {
    pool: Vec<ComWrapper<ParamQueue>>,
    used: Cell<usize>,
}

impl ParameterChanges {
    fn new() -> Self {
        Self {
            pool: (0..MAX_PARAM_QUEUES)
                .map(|_| {
                    ComWrapper::new(ParamQueue {
                        data: Cell::new((0, Vec::with_capacity(8))),
                    })
                })
                .collect(),
            used: Cell::new(0),
        }
    }

    fn clear(&self) {
        *self.used.get() = 0;
    }

    /// Queue `value` for `id` at the start of the next block.
    fn push(&self, id: ParamID, value: ParamValue) {
        let used = self.used.get();
        for q in &self.pool[..*used] {
            let data = q.data.get();
            if data.0 == id {
                data.1.clear();
                data.1.push((0, value));
                return;
            }
        }
        if *used < self.pool.len() {
            let data = self.pool[*used].data.get();
            data.0 = id;
            data.1.clear();
            data.1.push((0, value));
            *used += 1;
        }
    }
}

impl Class for ParameterChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParameterChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        *self.used.get() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if (index as usize) < *self.used.get() {
            self.pool[index as usize]
                .as_com_ref::<IParamValueQueue>()
                .map(|r| r.as_ptr())
                .unwrap_or(std::ptr::null_mut())
        } else {
            std::ptr::null_mut()
        }
    }

    unsafe fn addParameterData(&self, id: *const ParamID, index: *mut int32) -> *mut IParamValueQueue {
        if id.is_null() {
            return std::ptr::null_mut();
        }
        let pid = unsafe { *id };
        let used = self.used.get();
        for (i, q) in self.pool[..*used].iter().enumerate() {
            let data = q.data.get();
            if data.0 == pid {
                if !index.is_null() {
                    unsafe { *index = i as int32 };
                }
                return q
                    .as_com_ref::<IParamValueQueue>()
                    .map(|r| r.as_ptr())
                    .unwrap_or(std::ptr::null_mut());
            }
        }
        if *used < self.pool.len() {
            let idx = *used;
            let data = self.pool[idx].data.get();
            data.0 = pid;
            data.1.clear();
            *used += 1;
            if !index.is_null() {
                unsafe { *index = idx as int32 };
            }
            return self.pool[idx]
                .as_com_ref::<IParamValueQueue>()
                .map(|r| r.as_ptr())
                .unwrap_or(std::ptr::null_mut());
        }
        std::ptr::null_mut()
    }
}

/// In-memory `IBStream`, used to hand the processor's state to the controller.
struct MemoryStream {
    data: Cell<(Vec<u8>, usize)>,
}

impl Class for MemoryStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemoryStream {
    unsafe fn read(&self, buffer: *mut c_void, num_bytes: int32, read: *mut int32) -> tresult {
        let (data, pos) = self.data.get();
        let n = (num_bytes.max(0) as usize).min(data.len().saturating_sub(*pos));
        if n > 0 && !buffer.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr().add(*pos), buffer as *mut u8, n) };
        }
        *pos += n;
        if !read.is_null() {
            unsafe { *read = n as int32 };
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, num_bytes: int32, written: *mut int32) -> tresult {
        let (data, pos) = self.data.get();
        let n = num_bytes.max(0) as usize;
        if buffer.is_null() {
            return kInvalidArgument;
        }
        let src = unsafe { std::slice::from_raw_parts(buffer as *const u8, n) };
        if *pos + n > data.len() {
            data.resize(*pos + n, 0);
        }
        data[*pos..*pos + n].copy_from_slice(src);
        *pos += n;
        if !written.is_null() {
            unsafe { *written = n as int32 };
        }
        kResultOk
    }

    unsafe fn seek(&self, offset: int64, mode: int32, result: *mut int64) -> tresult {
        let (data, pos) = self.data.get();
        let base = match mode {
            m if m == IBStream_::IStreamSeekMode_::kIBSeekSet as int32 => 0,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekCur as int32 => *pos as int64,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekEnd as int32 => data.len() as int64,
            _ => return kInvalidArgument,
        };
        let next = base + offset;
        if next < 0 {
            return kResultFalse;
        }
        *pos = next as usize;
        if !result.is_null() {
            unsafe { *result = next };
        }
        kResultOk
    }

    unsafe fn tell(&self, out: *mut int64) -> tresult {
        if out.is_null() {
            return kInvalidArgument;
        }
        unsafe { *out = self.data.get().1 as int64 };
        kResultOk
    }
}

/// The plugin's edit controller, kept on the main thread for its editor window.
pub struct Vst3Editor {
    pub(crate) controller: Option<ComPtr<IEditController>>,
    component: ComPtr<IComponent>,
    separate_controller: bool,
}

impl Vst3Editor {
    /// The plugin's full state (its preset, including edits made in its window). Hosts call
    /// this from the main thread while audio runs; that's how every DAW saves projects.
    pub fn get_state(&self) -> Option<Vec<u8>> {
        let stream = ComWrapper::new(MemoryStream {
            data: Cell::new((Vec::new(), 0)),
        });
        let s = stream.as_com_ref::<IBStream>()?;
        if unsafe { self.component.getState(s.as_ptr()) } != kResultOk {
            return None;
        }
        Some(std::mem::take(&mut stream.data.get().0))
    }

    /// Loads a state from [`get_state`](Self::get_state) into this plugin and its controller.
    pub fn set_state(&self, bytes: &[u8]) -> bool {
        let stream = ComWrapper::new(MemoryStream {
            data: Cell::new((bytes.to_vec(), 0)),
        });
        let Some(s) = stream.as_com_ref::<IBStream>() else { return false };
        if unsafe { self.component.setState(s.as_ptr()) } != kResultOk {
            return false;
        }
        if self.separate_controller {
            if let Some(ctrl) = &self.controller {
                stream.data.get().1 = 0;
                unsafe { ctrl.setComponentState(s.as_ptr()) };
            }
        }
        true
    }

    /// Mirror a parameter change made in the app into the plugin's editor.
    pub fn set_param(&self, id: u32, value: f32) {
        if let Some(ctrl) = &self.controller {
            unsafe {
                ctrl.setParamNormalized(id, value.clamp(0.0, 1.0) as f64);
            }
        }
    }

    /// The controller's current value of a parameter, 0 to 1.
    pub fn param_value(&self, id: u32) -> Option<f32> {
        Some(unsafe { self.controller.as_ref()?.getParamNormalized(id) } as f32)
    }

    /// A value as the plugin writes it, without the unit.
    pub fn param_text(&self, id: u32, value: f32) -> Option<String> {
        let mut out: String128 = [0; 128];
        let res = unsafe { self.controller.as_ref()?.getParamStringByValue(id, value as f64, &mut out) };
        (res == kResultOk).then(|| utf16_to_string(&out)).filter(|s| !s.is_empty())
    }

    /// Reads a value written the way the plugin writes it: one of the choices of a list, or
    /// whatever the plugin itself can parse.
    pub fn param_from_text(&self, id: u32, text: &str) -> Option<f32> {
        let choices = self.param_choices(id);
        if !choices.is_empty() {
            let i = choices.iter().position(|c| c.eq_ignore_ascii_case(text.trim()))?;
            return Some(i as f32 / (choices.len() - 1) as f32);
        }
        let mut wide: Vec<TChar> = text.trim().encode_utf16().map(|c| c as TChar).take(127).chain([0]).collect();
        let mut value = 0.0;
        let res = unsafe { self.controller.as_ref()?.getParamValueByString(id, wide.as_mut_ptr(), &mut value) };
        (res == kResultOk && value.is_finite()).then_some(value.clamp(0.0, 1.0) as f32)
    }

    /// The names a list parameter switches between; empty for a continuous one.
    pub fn param_choices(&self, id: u32) -> Vec<String> {
        self.find_param(|p| p.id == id).map(|p| self.step_names(&p)).unwrap_or_default()
    }

    /// The presets the plugin offers to hosts, with the parameter that selects them. Many plugins
    /// only list their presets in their own window; those have none here.
    pub fn presets(&self) -> Option<(u32, Vec<String>)> {
        let p = self.find_param(|p| p.flags & PARAM_PROGRAM_CHANGE != 0)?;
        let names = self.step_names(&p);
        (!names.is_empty()).then_some((p.id, names))
    }

    fn find_param(&self, wanted: impl Fn(&ParameterInfo) -> bool) -> Option<ParameterInfo> {
        let ctrl = self.controller.as_ref()?;
        (0..unsafe { ctrl.getParameterCount() }).find_map(|i| {
            let mut p: ParameterInfo = unsafe { std::mem::zeroed() };
            (unsafe { ctrl.getParameterInfo(i, &mut p) } == kResultOk && wanted(&p)).then_some(p)
        })
    }

    fn step_names(&self, p: &ParameterInfo) -> Vec<String> {
        // Past this it is a number with many steps, not a list to choose from.
        if !(1..=255).contains(&p.stepCount) {
            return Vec::new();
        }
        (0..=p.stepCount).map(|i| self.param_text(p.id, i as f32 / p.stepCount as f32).unwrap_or_default()).collect()
    }
}

// --------------------------------------------------------------------------------------------

struct Bus {
    channels: Vec<Vec<f32>>,
    ptrs: Vec<*mut f32>,
}

impl Bus {
    fn new(channel_count: usize) -> Self {
        let mut channels = vec![vec![0.0f32; MAX_BLOCK]; channel_count];
        let ptrs = channels.iter_mut().map(|c| c.as_mut_ptr()).collect();
        Self { channels, ptrs }
    }
}

pub struct Vst3Plugin {
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    controller: Option<ComPtr<IEditController>>,
    separate_controller: bool,
    connection: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    info: VstInfo,
    params: Vec<ParamInfo>,
    values: HashMap<u32, f32>,
    inputs: Vec<Bus>,
    outputs: Vec<Bus>,
    in_buffers: Vec<AudioBusBuffers>,
    out_buffers: Vec<AudioBusBuffers>,
    events: ComWrapper<EventList>,
    changes: ComWrapper<ParameterChanges>,
    out_changes: ComWrapper<ParameterChanges>,
    context: ProcessContext,
    held: [bool; 128],
    /// The parameter each MIDI controller moves, by the plugin's own choice.
    midi_map: Vec<Option<u32>>,
    processing: bool,
    /// Samples its output comes late, as of the last time it was switched on.
    latency: u32,
    gui_edits: EditQueue,
    _handler: ComWrapper<ComponentHandler>,
    _host: ComWrapper<HostApplication>,
}

// COM pointers are only used by the thread that currently owns the plugin.
unsafe impl Send for Vst3Plugin {}

fn fid<I: Interface>() -> *const std::ffi::c_char {
    I::IID.as_ptr() as *const std::ffi::c_char
}

impl Vst3Plugin {
    pub fn load(path: &Path, sample_rate: f32) -> Result<Self, String> {
        let host = ComWrapper::new(HostApplication);
        let host_unknown = host
            .as_com_ref::<IHostApplication>()
            .ok_or("host object")?
            .as_ptr() as *mut FUnknown;

        // Find the first audio processor class and create it.
        let (component, info) = with_factory(path, |factory| unsafe {
            let count = factory.countClasses();
            let factory2 = factory.cast::<IPluginFactory2>();
            for i in 0..count {
                let mut ci: PClassInfo = std::mem::zeroed();
                if factory.getClassInfo(i, &mut ci) != kResultOk {
                    continue;
                }
                if c_buf_to_string(&ci.category) != AUDIO_MODULE_CLASS {
                    continue;
                }
                let mut name = c_buf_to_string(&ci.name);
                let mut vendor = String::new();
                let mut sub = String::new();
                if let Some(f2) = &factory2 {
                    let mut c2: PClassInfo2 = std::mem::zeroed();
                    if f2.getClassInfo2(i, &mut c2) == kResultOk {
                        name = c_buf_to_string(&c2.name);
                        vendor = c_buf_to_string(&c2.vendor);
                        sub = c_buf_to_string(&c2.subCategories);
                    }
                }
                let mut obj: *mut c_void = std::ptr::null_mut();
                let res = factory.createInstance(
                    ci.cid.as_ptr(),
                    fid::<IComponent>(),
                    &mut obj,
                );
                if res != kResultOk {
                    return Err(format!("Could not create {name} (error {res})"));
                }
                let component = ComPtr::from_raw(obj as *mut IComponent).ok_or("null component")?;
                let is_instrument = sub.contains("Instrument") || !sub.contains("Fx");
                return Ok((component, VstInfo { name, vendor, is_instrument }));
            }
            Err("No audio processor found in this VST3 file".to_string())
        })??;

        unsafe {
            if component.initialize(host_unknown) != kResultOk {
                return Err(format!("{} failed to initialize", info.name));
            }
        }
        let processor = component
            .cast::<IAudioProcessor>()
            .ok_or_else(|| format!("{} has no audio processor", info.name))?;

        // Controller: either the component itself or a separate class.
        let gui_edits: EditQueue = Arc::new(Mutex::new(Vec::new()));
        let handler = ComWrapper::new(ComponentHandler {
            edits: Arc::clone(&gui_edits),
        });
        let (controller, separate) = match component.cast::<IEditController>() {
            Some(c) => (Some(c), false),
            None => unsafe {
                let mut cid: TUID = [0; 16];
                if component.getControllerClassId(&mut cid) == kResultOk && cid != [0; 16] {
                    let ctrl = with_factory(path, |factory| {
                        let mut obj: *mut c_void = std::ptr::null_mut();
                        let res = factory.createInstance(cid.as_ptr(), fid::<IEditController>(), &mut obj);
                        if res == kResultOk {
                            ComPtr::from_raw(obj as *mut IEditController)
                        } else {
                            None
                        }
                    })?;
                    match ctrl {
                        Some(c) if c.initialize(host_unknown) == kResultOk => (Some(c), true),
                        _ => (None, false),
                    }
                } else {
                    (None, false)
                }
            },
        };

        let mut connection = None;
        if let Some(ctrl) = &controller {
            unsafe {
                if let Some(h) = handler.as_com_ref::<IComponentHandler>() {
                    ctrl.setComponentHandler(h.as_ptr());
                }
                if separate {
                    if let (Some(a), Some(b)) =
                        (component.cast::<IConnectionPoint>(), ctrl.cast::<IConnectionPoint>())
                    {
                        a.connect(b.as_ptr());
                        b.connect(a.as_ptr());
                        connection = Some((a, b));
                    }
                    // Give the controller the processor's initial state.
                    let stream = ComWrapper::new(MemoryStream {
                        data: Cell::new((Vec::new(), 0)),
                    });
                    if let Some(s) = stream.as_com_ref::<IBStream>() {
                        if component.getState(s.as_ptr()) == kResultOk {
                            stream.data.get().1 = 0;
                            ctrl.setComponentState(s.as_ptr());
                        }
                    }
                }
            }
        }

        // Buses: stereo where possible; only the main buses are switched on.
        let audio = MediaTypes_::kAudio as i32;
        let event = MediaTypes_::kEvent as i32;
        let input = BusDirections_::kInput as i32;
        let output = BusDirections_::kOutput as i32;
        let (n_in, n_out) = unsafe {
            (
                component.getBusCount(audio, input).max(0),
                component.getBusCount(audio, output).max(0),
            )
        };
        if n_out == 0 {
            return Err(format!("{} has no audio output", info.name));
        }
        unsafe {
            let mut ins: Vec<SpeakerArrangement> = vec![SpeakerArr::kStereo; n_in as usize];
            let mut outs: Vec<SpeakerArrangement> = vec![SpeakerArr::kStereo; n_out as usize];
            processor.setBusArrangements(ins.as_mut_ptr(), n_in, outs.as_mut_ptr(), n_out);
            if component.getBusCount(event, input) > 0 {
                component.activateBus(event, input, 0, 1);
            }
            component.activateBus(audio, output, 0, 1);
            if n_in > 0 {
                component.activateBus(audio, input, 0, 1);
            }
        }
        let bus_channels = |dir: i32, index: i32| unsafe {
            let mut bi: BusInfo = std::mem::zeroed();
            if component.getBusInfo(audio, dir, index, &mut bi) == kResultOk {
                bi.channelCount.max(0) as usize
            } else {
                2
            }
        };
        let inputs: Vec<Bus> = (0..n_in).map(|i| Bus::new(bus_channels(input, i))).collect();
        let outputs: Vec<Bus> = (0..n_out).map(|i| Bus::new(bus_channels(output, i))).collect();

        unsafe {
            let mut setup = ProcessSetup {
                processMode: ProcessModes_::kRealtime as i32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
                maxSamplesPerBlock: MAX_BLOCK as i32,
                sampleRate: sample_rate as f64,
            };
            if processor.setupProcessing(&mut setup) != kResultOk {
                return Err(format!("{} rejected the audio setup", info.name));
            }
            if component.setActive(1) != kResultOk {
                return Err(format!("{} failed to activate", info.name));
            }
        }

        let (params, values) = match &controller {
            Some(ctrl) => read_params(ctrl),
            None => (Vec::new(), HashMap::new()),
        };
        let midi_map = controller.as_ref().map(read_midi_map).unwrap_or_default();

        let mut context: ProcessContext = unsafe { std::mem::zeroed() };
        context.sampleRate = sample_rate as f64;
        context.tempo = 120.0;
        context.timeSigNumerator = 4;
        context.timeSigDenominator = 4;
        context.state = CTX_TEMPO_VALID | CTX_TIME_SIG_VALID | CTX_PROJECT_TIME_MUSIC_VALID;

        let mut plugin = Self {
            component,
            processor,
            controller,
            separate_controller: separate,
            connection,
            info,
            params,
            values,
            in_buffers: Vec::new(),
            out_buffers: Vec::new(),
            inputs,
            outputs,
            events: ComWrapper::new(EventList {
                events: Cell::new(Vec::with_capacity(MAX_EVENTS)),
            }),
            changes: ComWrapper::new(ParameterChanges::new()),
            out_changes: ComWrapper::new(ParameterChanges::new()),
            context,
            held: [false; 128],
            midi_map,
            processing: false,
            latency: 0,
            gui_edits,
            _handler: handler,
            _host: host,
        };
        plugin.latency = unsafe { plugin.processor.getLatencySamples() };
        plugin.in_buffers = plugin.inputs.iter_mut().map(bus_buffers).collect();
        plugin.out_buffers = plugin.outputs.iter_mut().map(bus_buffers).collect();
        unsafe {
            plugin.processing = plugin.processor.setProcessing(1) == kResultOk;
        }
        Ok(plugin)
    }

    pub fn info(&self) -> &VstInfo {
        &self.info
    }

    /// Main-thread handle for opening the plugin's editor and syncing parameters to it.
    pub fn editor_handle(&self) -> Vst3Editor {
        Vst3Editor {
            controller: self.controller.clone(),
            component: self.component.clone(),
            separate_controller: self.separate_controller,
        }
    }

    fn note_event(offset: i32, on: bool, pitch: u8, velocity: f32) -> Event {
        let mut ev: Event = unsafe { std::mem::zeroed() };
        ev.busIndex = 0;
        ev.sampleOffset = offset;
        ev.flags = 1; // kIsLive
        if on {
            ev.r#type = vst3::Steinberg::Vst::Event_::EventTypes_::kNoteOnEvent as u16;
            ev.__field0 = Event__type0 {
                noteOn: NoteOnEvent {
                    channel: 0,
                    pitch: pitch as i16,
                    tuning: 0.0,
                    velocity,
                    length: 0,
                    noteId: -1,
                },
            };
        } else {
            ev.r#type = vst3::Steinberg::Vst::Event_::EventTypes_::kNoteOffEvent as u16;
            ev.__field0 = Event__type0 {
                noteOff: NoteOffEvent {
                    channel: 0,
                    pitch: pitch as i16,
                    velocity,
                    noteId: -1,
                    tuning: 0.0,
                },
            };
        }
        ev
    }

    fn run(&mut self, start: usize, frames: usize, left: &mut [f32], right: &mut [f32]) {
        for bus in self.inputs.iter_mut().chain(self.outputs.iter_mut()) {
            for ch in bus.channels.iter_mut() {
                ch[..frames].fill(0.0);
            }
        }
        if let Some(main_in) = self.inputs.first_mut() {
            match main_in.channels.len() {
                0 => {}
                1 => {
                    for i in 0..frames {
                        main_in.channels[0][i] = 0.5 * (left[start + i] + right[start + i]);
                    }
                }
                _ => {
                    main_in.channels[0][..frames].copy_from_slice(&left[start..start + frames]);
                    main_in.channels[1][..frames].copy_from_slice(&right[start..start + frames]);
                }
            }
        }

        let events_ptr = self
            .events
            .as_com_ref::<IEventList>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());
        let changes_ptr = self
            .changes
            .as_com_ref::<IParameterChanges>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());
        let out_changes_ptr = self
            .out_changes
            .as_com_ref::<IParameterChanges>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());

        let mut data = ProcessData {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: frames as i32,
            numInputs: self.in_buffers.len() as i32,
            numOutputs: self.out_buffers.len() as i32,
            inputs: if self.in_buffers.is_empty() {
                std::ptr::null_mut()
            } else {
                self.in_buffers.as_mut_ptr()
            },
            outputs: self.out_buffers.as_mut_ptr(),
            inputParameterChanges: changes_ptr,
            outputParameterChanges: out_changes_ptr,
            inputEvents: events_ptr,
            outputEvents: std::ptr::null_mut(),
            processContext: &mut self.context,
        };
        unsafe {
            self.processor.process(&mut data);
        }

        let main = &self.outputs[0];
        let (l, r) = match main.channels.len() {
            0 => return,
            1 => (&main.channels[0], &main.channels[0]),
            _ => (&main.channels[0], &main.channels[1]),
        };
        left[start..start + frames].copy_from_slice(&l[..frames]);
        right[start..start + frames].copy_from_slice(&r[..frames]);
    }
}

fn bus_buffers(bus: &mut Bus) -> AudioBusBuffers {
    AudioBusBuffers {
        numChannels: bus.ptrs.len() as i32,
        silenceFlags: 0,
        __field0: AudioBusBuffers__type0 {
            channelBuffers32: bus.ptrs.as_mut_ptr(),
        },
    }
}

fn read_params(ctrl: &ComPtr<IEditController>) -> (Vec<ParamInfo>, HashMap<u32, f32>) {
    let mut params = Vec::new();
    let mut values = HashMap::new();
    unsafe {
        let count = ctrl.getParameterCount();
        for i in 0..count {
            let mut pi: ParameterInfo = std::mem::zeroed();
            if ctrl.getParameterInfo(i, &mut pi) != kResultOk {
                continue;
            }
            let value = ctrl.getParamNormalized(pi.id) as f32;
            values.insert(pi.id, value);
            let skip = PARAM_READ_ONLY | PARAM_HIDDEN | PARAM_PROGRAM_CHANGE | PARAM_BYPASS;
            if pi.flags & skip != 0 || params.len() >= MAX_EXPOSED_PARAMS {
                continue;
            }
            let mut name = utf16_to_string(&pi.title);
            if name.is_empty() {
                name = utf16_to_string(&pi.shortTitle);
            }
            params.push(ParamInfo {
                id: pi.id,
                name,
                unit: utf16_to_string(&pi.units),
                min: 0.0,
                max: 1.0,
                default_value: pi.defaultNormalizedValue as f32,
            });
        }
    }
    (params, values)
}

/// VST3 plugins don't get MIDI controllers: they say which parameter each of them moves.
fn read_midi_map(ctrl: &ComPtr<IEditController>) -> Vec<Option<u32>> {
    let Some(mapping) = ctrl.cast::<IMidiMapping>() else { return Vec::new() };
    (0..=PITCH_BEND as i16)
        .map(|controller| {
            let mut id = 0;
            let found = unsafe { mapping.getMidiControllerAssignment(0, 0, controller, &mut id) };
            (found == kResultOk).then_some(id)
        })
        .collect()
}

impl PluginInstance for Vst3Plugin {
    fn midi_control(&mut self, controller: u8, value: f32) {
        if let Some(id) = self.midi_map.get(controller as usize).copied().flatten() {
            self.changes.push(id, value.clamp(0.0, 1.0) as f64);
        }
    }

    fn reset(&mut self, sample_rate: f32) {
        unsafe {
            self.processor.setProcessing(0);
            self.component.setActive(0);
            let mut setup = ProcessSetup {
                processMode: ProcessModes_::kRealtime as i32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
                maxSamplesPerBlock: MAX_BLOCK as i32,
                sampleRate: sample_rate as f64,
            };
            self.processor.setupProcessing(&mut setup);
            self.component.setActive(1);
            self.processing = self.processor.setProcessing(1) == kResultOk;
            self.latency = self.processor.getLatencySamples();
        }
        self.context.sampleRate = sample_rate as f64;
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    fn get_param(&self, id: u32) -> f32 {
        self.values.get(&id).copied().unwrap_or(0.0)
    }

    fn set_param(&mut self, id: u32, value: f32) {
        let value = value.clamp(0.0, 1.0);
        if let Some(v) = self.values.get_mut(&id) {
            *v = value;
        } else {
            return;
        }
        self.changes.push(id, value as f64);
    }

    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        host: &DspfHostInfo,
    ) {
        let frames = left.len().min(right.len());
        let ctx = &mut self.context;
        ctx.tempo = host.bpm as f64;
        ctx.sampleRate = host.sample_rate as f64;
        if host.is_playing {
            ctx.state |= CTX_PLAYING;
        } else {
            ctx.state &= !CTX_PLAYING;
        }

        // Knobs turned in the plugin's own editor.
        if let Ok(mut q) = self.gui_edits.try_lock() {
            for (id, value) in q.drain(..) {
                if let Some(v) = self.values.get_mut(&id) {
                    *v = value as f32;
                }
                self.changes.push(id, value);
            }
        }

        let mut start = 0;
        while start < frames {
            let len = (frames - start).min(MAX_BLOCK);
            let end = start + len;
            {
                let list = self.events.events.get();
                list.clear();
                for ev in events {
                    let at = ev.sample_offset as usize;
                    if at < start || at >= end {
                        continue;
                    }
                    let offset = (at - start) as i32;
                    let note = ev.note & 127;
                    match ev.kind {
                        DspfEventKind::NoteOn => {
                            self.held[note as usize] = true;
                            list.push(Self::note_event(offset, true, note, ev.velocity.max(0.01)));
                        }
                        DspfEventKind::NoteOff => {
                            self.held[note as usize] = false;
                            list.push(Self::note_event(offset, false, note, 0.5));
                        }
                        DspfEventKind::AllNotesOff => {
                            for n in 0..128u8 {
                                if self.held[n as usize] && list.len() < MAX_EVENTS {
                                    self.held[n as usize] = false;
                                    list.push(Self::note_event(offset, false, n, 0.0));
                                }
                            }
                        }
                        DspfEventKind::ParamChange => {
                            if let Some(v) = self.values.get_mut(&ev.param_id) {
                                *v = ev.param_value.clamp(0.0, 1.0);
                                self.changes.push(ev.param_id, *v as f64);
                            }
                        }
                    }
                    if list.len() >= MAX_EVENTS {
                        break;
                    }
                }
            }

            self.run(start, len, left, right);
            self.changes.clear();
            self.out_changes.clear();
            if host.is_playing {
                self.context.projectTimeSamples += len as i64;
                self.context.projectTimeMusic = self.context.projectTimeSamples as f64
                    / host.sample_rate.max(1.0) as f64
                    * host.bpm as f64
                    / 60.0;
            }
            start = end;
        }
    }
}

impl Drop for Vst3Plugin {
    fn drop(&mut self) {
        unsafe {
            if self.processing {
                self.processor.setProcessing(0);
            }
            self.component.setActive(0);
            if let Some((a, b)) = self.connection.take() {
                a.disconnect(b.as_ptr());
                b.disconnect(a.as_ptr());
            }
            if let Some(ctrl) = &self.controller {
                ctrl.setComponentHandler(std::ptr::null_mut());
                if self.separate_controller {
                    ctrl.terminate();
                }
            }
            self.component.terminate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vst3::ComRef;

    #[test]
    fn a_dot_in_a_bundles_name_is_part_of_the_name() {
        let file = binary_path(&std::env::temp_dir().join("no-such-plugin"));
        assert!(file.ends_with("no-such-plugin"), "a single file is its own library");

        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Synth 1.5.vst3");
        std::fs::create_dir(&bundle).unwrap();
        let name = binary_path(&bundle).file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("Synth 1.5"), "{name}");
    }

    /// Needs a VST3 instrument that bends: `GHOSTNOTE_TEST_VST3=/path/to/Synth.vst3`.
    #[test]
    #[ignore]
    fn the_pitch_wheel_reaches_the_plugin() {
        let path = PathBuf::from(std::env::var_os("GHOSTNOTE_TEST_VST3").expect("GHOSTNOTE_TEST_VST3"));
        let host = DspfHostInfo { sample_rate: 44_100.0, bpm: 120.0, is_playing: true };
        // How long the strongest repeat of the sound is, in samples.
        let period = |wheel: f32| {
            let mut p = Vst3Plugin::load(&path, 44_100.0).unwrap();
            p.midi_control(PITCH_BEND, wheel);
            let (mut l, mut r) = (vec![0.0f32; 32_768], vec![0.0f32; 32_768]);
            p.process(&mut l, &mut r, &[DspfEvent::note_on(0, 57, 0.9)], &host);
            let x = &l[12_000..];
            assert!(x.iter().any(|s| s.abs() > 1.0e-3), "silent");
            let alike = |lag: usize| (0..12_000).map(|i| x[i] * x[i + lag]).sum::<f32>();
            (150..280).max_by(|a, b| alike(*a).total_cmp(&alike(*b))).unwrap() as f32
        };
        let (rest, up) = (period(0.5), period(1.0));
        assert!(rest / up > 1.05, "{rest} {up}");
    }

    #[test]
    fn every_exposed_parameter_can_change_in_one_block() {
        let changes = ParameterChanges::new();
        for id in 0..crate::MAX_EXPOSED_PARAMS as u32 {
            changes.push(id, 0.5);
        }
        changes.push(3, 0.25);
        assert_eq!(unsafe { changes.getParameterCount() }, crate::MAX_EXPOSED_PARAMS as i32);
    }

    #[test]
    fn host_creates_messages_with_working_attributes() {
        let host = ComWrapper::new(HostApplication);
        let mut obj: *mut c_void = std::ptr::null_mut();
        let (mut cid, mut iid) = (IMessage_iid, IMessage_iid);
        let res = unsafe { host.createInstance(&mut cid, &mut iid, &mut obj) };
        assert_eq!(res, kResultOk);
        let msg = unsafe { ComPtr::from_raw(obj as *mut IMessage) }.expect("message");

        unsafe {
            msg.setMessageID(c"hello".as_ptr());
            assert_eq!(std::ffi::CStr::from_ptr(msg.getMessageID()).to_bytes(), b"hello");

            let attrs = ComRef::from_raw(msg.getAttributes()).expect("attributes");
            assert_eq!(attrs.setInt(c"n".as_ptr(), 42), kResultOk);
            let mut n = 0;
            assert_eq!(attrs.getInt(c"n".as_ptr(), &mut n), kResultOk);
            assert_eq!(n, 42);

            let blob = [1u8, 2, 3];
            attrs.setBinary(c"b".as_ptr(), blob.as_ptr() as *const c_void, 3);
            let (mut ptr, mut len): (*const c_void, u32) = (std::ptr::null(), 0);
            assert_eq!(attrs.getBinary(c"b".as_ptr(), &mut ptr, &mut len), kResultOk);
            assert_eq!(std::slice::from_raw_parts(ptr as *const u8, len as usize), &blob);

            let text: Vec<u16> = "Serum".encode_utf16().chain([0]).collect();
            attrs.setString(c"s".as_ptr(), text.as_ptr());
            let mut out = [0u16; 8];
            assert_eq!(attrs.getString(c"s".as_ptr(), out.as_mut_ptr(), 16), kResultOk);
            assert_eq!(&out[..6], &text[..]);

            let mut missing = 0;
            assert_eq!(attrs.getInt(c"nope".as_ptr(), &mut missing), kResultFalse);
        }

        let (mut cid, mut iid) = (IMessage_iid, IAttributeList_iid);
        let mut obj: *mut c_void = std::ptr::null_mut();
        assert_eq!(unsafe { host.createInstance(&mut cid, &mut iid, &mut obj) }, kResultFalse);
        assert!(obj.is_null());
    }
}
