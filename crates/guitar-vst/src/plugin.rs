//! The VST3 side: one object that is both the processor and the controller.

use std::cell::UnsafeCell;
use std::ffi::{c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper, uid};

use crate::dsp::engine::{Controllers, Engine, Event as NoteEvent, Note};
use crate::params::{COUNT, MOD_WHEEL, PARAMS, PITCH_BEND, PRESET, SUSTAIN_PEDAL};
use crate::presets::PRESETS;
use crate::shared::Shared;

pub const NAME: &str = "Ghostnote Guitar";
const VENDOR: &str = "Ghostnote";
const URL: &str = "https://github.com/TimurCravtov/Ghostnote";
/// Identifies the plugin in every host's saved projects. Must never change.
const CLASS_ID: TUID = uid(0x8E1B6A54, 0x3D0C4F7A, 0x9B52C1E6, 0x47A0D92F);

const MIDI_PARAMS: [(u32, &str, f64); 3] =
    [(PITCH_BEND, "Pitch Bend", 0.5), (MOD_WHEEL, "Mod Wheel", 0.0), (SUSTAIN_PEDAL, "Sustain Pedal", 0.0)];
const MAX_EVENTS: usize = 512;
const STATE_MAGIC: &[u8; 8] = b"GNGUITAR";
const STATE_VERSION: u32 = 1;

/// 0 when the settings are the player's own, else 1 + the position in [`PRESETS`].
fn preset_index(norm: f64) -> usize {
    (norm.clamp(0.0, 1.0) * PRESETS.len() as f64).round() as usize
}

fn copy_ascii(src: &str, dst: &mut [c_char]) {
    dst.fill(0);
    let room = dst.len() - 1;
    for (d, s) in dst[..room].iter_mut().zip(src.bytes()) {
        *d = s as c_char;
    }
}

fn copy_wide(src: &str, dst: &mut [TChar]) {
    dst.fill(0);
    let room = dst.len() - 1;
    for (d, s) in dst[..room].iter_mut().zip(src.encode_utf16()) {
        *d = s as TChar;
    }
}

/// The host's callback for parameter changes made in our window.
#[derive(Default)]
pub struct HandlerSlot(Mutex<Option<ComPtr<IComponentHandler>>>);

// SAFETY: set and used on the host's GUI thread only, as VST3 requires; the mutex is there so
// that even a host that breaks this rule can't tear the pointer.
unsafe impl Send for HandlerSlot {}
unsafe impl Sync for HandlerSlot {}

impl HandlerSlot {
    fn get(&self) -> Option<ComPtr<IComponentHandler>> {
        self.0.lock().ok()?.clone()
    }
}

/// How the window changes parameters: the value takes effect at once and the host is told, so it
/// can record automation and save the change.
#[derive(Clone)]
pub struct Edits {
    pub shared: Arc<Shared>,
    pub handler: Arc<HandlerSlot>,
}

impl Edits {
    pub fn begin(&self, id: usize) {
        if let Some(h) = self.handler.get() {
            unsafe { h.beginEdit(id as u32) };
        }
    }

    pub fn set(&self, id: usize, norm: f32) {
        self.shared.values.set(id, norm);
        if let Some(h) = self.handler.get() {
            unsafe { h.performEdit(id as u32, norm.clamp(0.0, 1.0) as f64) };
        }
    }

    pub fn end(&self, id: usize) {
        if let Some(h) = self.handler.get() {
            unsafe { h.endEdit(id as u32) };
        }
    }

    pub fn once(&self, id: usize, norm: f32) {
        self.begin(id);
        self.set(id, norm);
        self.end(id);
    }
}

struct Audio {
    sample_rate: f32,
    engine: Option<Box<Engine>>,
    events: Vec<NoteEvent>,
}

struct Guitar {
    shared: Arc<Shared>,
    handler: Arc<HandlerSlot>,
    /// Touched by `setActive`/`setupProcessing` and `process`, which hosts never overlap.
    audio: UnsafeCell<Audio>,
}

impl Class for Guitar {
    type Interfaces = (IComponent, IAudioProcessor, IEditController, IMidiMapping, IProcessContextRequirements);
}

impl Guitar {
    fn new() -> Self {
        Self {
            shared: Arc::new(Shared::new()),
            handler: Arc::default(),
            audio: UnsafeCell::new(Audio { sample_rate: 44_100.0, engine: None, events: Vec::with_capacity(MAX_EVENTS) }),
        }
    }

    /// Returns false for ids this plugin doesn't have.
    fn set_param(&self, id: u32, v: f64) -> bool {
        let v = v as f32;
        match id {
            PITCH_BEND => self.shared.bend.set(v),
            MOD_WHEEL => self.shared.wheel.set(v),
            SUSTAIN_PEDAL => self.shared.pedal.store(v >= 0.5, std::sync::atomic::Ordering::Relaxed),
            PRESET => {
                if let Some(p) = preset_index(v as f64).checked_sub(1) {
                    PRESETS[p].apply(&self.shared.values);
                }
            }
            id if (id as usize) < COUNT => self.shared.values.set(id as usize, v),
            _ => return false,
        }
        true
    }

    fn controllers(&self) -> Controllers {
        Controllers {
            bend: (self.shared.bend.get() - 0.5) * 4.0,
            wheel: self.shared.wheel.get(),
            pedal: self.shared.pedal.load(std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// `magic, version, count, (id, value)...`, little-endian. Ids that a later version adds are
    /// simply missing from an older state and get their defaults.
    fn save(&self) -> Vec<u8> {
        let mut out = STATE_MAGIC.to_vec();
        out.extend(STATE_VERSION.to_le_bytes());
        out.extend((COUNT as u32).to_le_bytes());
        for i in 0..COUNT {
            out.extend((i as u32).to_le_bytes());
            out.extend(self.shared.values.get(i).to_le_bytes());
        }
        out
    }

    fn restore(&self, data: &[u8]) -> bool {
        let Some(rest) = data.strip_prefix(STATE_MAGIC) else { return false };
        let word = |i: usize| rest.get(i * 4..i * 4 + 4).map(|b| [b[0], b[1], b[2], b[3]]);
        let Some(count) = word(1).map(u32::from_le_bytes) else { return false };
        for (i, p) in PARAMS.iter().enumerate() {
            self.shared.values.set(i, p.default_normalized());
        }
        for k in 0..count as usize {
            let (Some(id), Some(v)) = (word(2 + k * 2), word(3 + k * 2)) else { break };
            let id = u32::from_le_bytes(id) as usize;
            if id < COUNT {
                self.shared.values.set(id, f32::from_le_bytes(v));
            }
        }
        true
    }

    unsafe fn read_state(&self, stream: *mut IBStream) -> tresult {
        let Some(s) = (unsafe { ComRef::from_raw(stream) }) else { return kInvalidArgument };
        let mut data = Vec::new();
        let mut buf = [0u8; 1024];
        while data.len() < 1 << 20 {
            let mut got = 0;
            let res = unsafe { s.read(buf.as_mut_ptr() as *mut c_void, buf.len() as i32, &mut got) };
            if res != kResultOk || got <= 0 {
                break;
            }
            data.extend_from_slice(&buf[..got as usize]);
        }
        if self.restore(&data) { kResultOk } else { kResultFalse }
    }

    unsafe fn write_state(&self, stream: *mut IBStream) -> tresult {
        let Some(s) = (unsafe { ComRef::from_raw(stream) }) else { return kInvalidArgument };
        let mut data = self.save();
        let mut done = 0;
        while done < data.len() {
            let rest = &mut data[done..];
            let mut wrote = 0;
            let res = unsafe { s.write(rest.as_mut_ptr() as *mut c_void, rest.len() as i32, &mut wrote) };
            if res != kResultOk || wrote <= 0 {
                return kResultFalse;
            }
            done += wrote as usize;
        }
        kResultOk
    }

    /// SAFETY: `data` must be a valid `ProcessData` whose buffers hold `numSamples` samples.
    unsafe fn run(&self, data: &ProcessData) {
        if let Some(changes) = unsafe { ComRef::from_raw(data.inputParameterChanges) } {
            // A preset goes first, so that parameters sent along with it change the preset.
            for presets in [true, false] {
                for i in 0..unsafe { changes.getParameterCount() } {
                    let Some(q) = (unsafe { ComRef::from_raw(changes.getParameterData(i)) }) else { continue };
                    let id = unsafe { q.getParameterId() };
                    if (id == PRESET) != presets {
                        continue;
                    }
                    let (mut offset, mut value) = (0, 0.0);
                    let last = unsafe { q.getPointCount() } - 1;
                    if last >= 0 && unsafe { q.getPoint(last, &mut offset, &mut value) } == kResultOk {
                        self.set_param(id, value);
                    }
                }
            }
        }

        let frames = data.numSamples.max(0) as usize;
        if frames == 0 || data.numOutputs < 1 || data.outputs.is_null() {
            return;
        }
        let bus = unsafe { &mut *data.outputs };
        let buffers = unsafe { bus.__field0.channelBuffers32 };
        if bus.numChannels < 2 || buffers.is_null() {
            return;
        }
        let (left, right) = unsafe { (*buffers, *buffers.add(1)) };
        if left.is_null() || right.is_null() {
            return;
        }
        let (l, r) = unsafe { (std::slice::from_raw_parts_mut(left, frames), std::slice::from_raw_parts_mut(right, frames)) };
        bus.silenceFlags = 0;

        // SAFETY: see `audio`.
        let audio = unsafe { &mut *self.audio.get() };
        let Some(engine) = &mut audio.engine else {
            l.fill(0.0);
            r.fill(0.0);
            return;
        };
        let events = &mut audio.events;
        events.clear();
        while events.len() < MAX_EVENTS / 4 {
            let Some(note) = self.shared.from_window.pop() else { break };
            events.push(NoteEvent { at: 0, note });
        }
        if let Some(list) = unsafe { ComRef::from_raw(data.inputEvents) } {
            for i in 0..unsafe { list.getEventCount() } {
                if events.len() == MAX_EVENTS {
                    break;
                }
                let mut e: Event = unsafe { std::mem::zeroed() };
                if unsafe { list.getEvent(i, &mut e) } != kResultOk {
                    continue;
                }
                let note = match e.r#type as u32 {
                    t if t == Event_::EventTypes_::kNoteOnEvent as u32 => {
                        let on = unsafe { e.__field0.noteOn };
                        let note = on.pitch.clamp(0, 127) as u8;
                        if on.velocity > 0.0 { Note::On { note, velocity: on.velocity } } else { Note::Off { note } }
                    }
                    t if t == Event_::EventTypes_::kNoteOffEvent as u32 => {
                        Note::Off { note: unsafe { e.__field0.noteOff }.pitch.clamp(0, 127) as u8 }
                    }
                    _ => continue,
                };
                events.push(NoteEvent { at: (e.sampleOffset.max(0) as usize).min(frames - 1), note });
            }
        }
        events.sort_unstable_by_key(|e| e.at);

        let tempo = unsafe { data.processContext.as_ref() }
            .filter(|c| c.state & ProcessContext_::StatesAndFlags_::kTempoValid as u32 != 0)
            .map_or(120.0, |c| c.tempo as f32);
        engine.process(&self.shared.values, self.controllers(), tempo, events, l, r);

        self.shared.show_strings(&engine.strings());
        for (m, buf) in self.shared.meter.iter().zip([&*l, &*r]) {
            let peak = buf.iter().fold(0.0f32, |p, x| p.max(x.abs()));
            let fall = (-(frames as f32) / (0.25 * audio.sample_rate)).exp();
            m.set(peak.max(m.get() * fall));
        }
    }
}

impl IPluginBaseTrait for Guitar {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        if let Ok(mut h) = self.handler.0.lock() {
            *h = None;
        }
        kResultOk
    }
}

impl IComponentTrait for Guitar {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        // This object is its own controller.
        kResultFalse
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> int32 {
        let audio_out = media == MediaTypes_::kAudio as MediaType && dir == BusDirections_::kOutput as BusDirection;
        let notes_in = media == MediaTypes_::kEvent as MediaType && dir == BusDirections_::kInput as BusDirection;
        (audio_out || notes_in) as int32
    }

    unsafe fn getBusInfo(&self, media: MediaType, dir: BusDirection, index: int32, bus: *mut BusInfo) -> tresult {
        if index != 0 || bus.is_null() || unsafe { self.getBusCount(media, dir) } == 0 {
            return kInvalidArgument;
        }
        let bus = unsafe { &mut *bus };
        let audio = media == MediaTypes_::kAudio as MediaType;
        bus.mediaType = media;
        bus.direction = dir;
        bus.channelCount = if audio { 2 } else { 1 };
        copy_wide(if audio { "Output" } else { "Notes" }, &mut bus.name);
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as uint32;
        kResultOk
    }

    unsafe fn getRoutingInfo(&self, _in: *mut RoutingInfo, _out: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(&self, media: MediaType, dir: BusDirection, index: int32, _state: TBool) -> tresult {
        if index == 0 && unsafe { self.getBusCount(media, dir) } == 1 { kResultOk } else { kInvalidArgument }
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        // SAFETY: see `audio`.
        let audio = unsafe { &mut *self.audio.get() };
        // Built here so that `process` never allocates.
        audio.engine = (state != 0).then(|| Box::new(Engine::new(audio.sample_rate)));
        self.shared.show_strings(&Default::default());
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        unsafe { self.read_state(state) }
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        unsafe { self.write_state(state) }
    }
}

impl IAudioProcessorTrait for Guitar {
    unsafe fn setBusArrangements(
        &self,
        _inputs: *mut SpeakerArrangement,
        num_ins: int32,
        outputs: *mut SpeakerArrangement,
        num_outs: int32,
    ) -> tresult {
        let stereo = num_ins == 0 && num_outs == 1 && unsafe { outputs.as_ref() } == Some(&SpeakerArr::kStereo);
        if stereo { kResultTrue } else { kResultFalse }
    }

    unsafe fn getBusArrangement(&self, dir: BusDirection, index: int32, arr: *mut SpeakerArrangement) -> tresult {
        if dir != BusDirections_::kOutput as BusDirection || index != 0 || arr.is_null() {
            return kInvalidArgument;
        }
        unsafe { *arr = SpeakerArr::kStereo };
        kResultOk
    }

    unsafe fn canProcessSampleSize(&self, size: int32) -> tresult {
        if size == SymbolicSampleSizes_::kSample32 as int32 { kResultOk } else { kResultFalse }
    }

    unsafe fn getLatencySamples(&self) -> uint32 {
        0
    }

    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        let Some(setup) = (unsafe { setup.as_ref() }) else { return kInvalidArgument };
        if setup.symbolicSampleSize != SymbolicSampleSizes_::kSample32 as int32 {
            return kResultFalse;
        }
        // SAFETY: see `audio`.
        unsafe { &mut *self.audio.get() }.sample_rate = setup.sampleRate as f32;
        kResultOk
    }

    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let Some(data) = (unsafe { data.as_ref() }) else { return kInvalidArgument };
        // A panic must not unwind into (and take down) the host.
        match catch_unwind(AssertUnwindSafe(|| unsafe { self.run(data) })) {
            Ok(()) => kResultOk,
            Err(_) => kInternalError,
        }
    }

    unsafe fn getTailSamples(&self) -> uint32 {
        // SAFETY: see `audio`.
        (unsafe { &*self.audio.get() }.sample_rate * 8.0) as uint32
    }
}

impl IProcessContextRequirementsTrait for Guitar {
    unsafe fn getProcessContextRequirements(&self) -> uint32 {
        IProcessContextRequirements_::Flags_::kNeedTempo as uint32
    }
}

impl IMidiMappingTrait for Guitar {
    unsafe fn getMidiControllerAssignment(
        &self,
        bus: int32,
        _channel: int16,
        controller: CtrlNumber,
        id: *mut ParamID,
    ) -> tresult {
        if bus != 0 || id.is_null() {
            return kResultFalse;
        }
        let found = match controller as u32 {
            c if c == ControllerNumbers_::kPitchBend as u32 => PITCH_BEND,
            c if c == ControllerNumbers_::kCtrlModWheel as u32 => MOD_WHEEL,
            c if c == ControllerNumbers_::kCtrlSustainOnOff as u32 => SUSTAIN_PEDAL,
            _ => return kResultFalse,
        };
        unsafe { *id = found };
        kResultTrue
    }
}

impl IEditControllerTrait for Guitar {
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        unsafe { self.read_state(state) }
    }

    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        // Everything is in the component's state.
        kResultOk
    }

    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getParameterCount(&self) -> int32 {
        (COUNT + MIDI_PARAMS.len() + 1) as int32
    }

    unsafe fn getParameterInfo(&self, index: int32, info: *mut ParameterInfo) -> tresult {
        if info.is_null() || index < 0 {
            return kInvalidArgument;
        }
        let info = unsafe { &mut *info };
        *info = unsafe { std::mem::zeroed() };
        let index = index as usize;
        info.unitId = kRootUnitId;
        if let Some(p) = PARAMS.get(index) {
            info.id = index as u32;
            copy_wide(p.name, &mut info.title);
            copy_wide(p.label, &mut info.shortTitle);
            copy_wide(p.unit, &mut info.units);
            info.stepCount = p.steps();
            info.defaultNormalizedValue = p.default_normalized() as f64;
            info.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as int32;
            if p.steps() > 0 {
                info.flags |= ParameterInfo_::ParameterFlags_::kIsList as int32;
            }
            kResultOk
        } else if let Some((id, name, default)) = MIDI_PARAMS.get(index - COUNT) {
            info.id = *id;
            copy_wide(name, &mut info.title);
            copy_wide(name, &mut info.shortTitle);
            info.defaultNormalizedValue = *default;
            info.flags = ParameterInfo_::ParameterFlags_::kIsHidden as int32;
            kResultOk
        } else if index == COUNT + MIDI_PARAMS.len() {
            info.id = PRESET;
            copy_wide("Preset", &mut info.title);
            copy_wide("Preset", &mut info.shortTitle);
            info.stepCount = PRESETS.len() as int32;
            info.flags = (ParameterInfo_::ParameterFlags_::kIsProgramChange | ParameterInfo_::ParameterFlags_::kIsList) as int32;
            kResultOk
        } else {
            kInvalidArgument
        }
    }

    unsafe fn getParamStringByValue(&self, id: ParamID, value: ParamValue, string: *mut String128) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let text = match PARAMS.get(id as usize) {
            Some(p) => p.number(value as f32),
            None if id == PRESET => {
                preset_index(value).checked_sub(1).map_or("Custom", |i| PRESETS[i].name).to_string()
            }
            None => format!("{value:.2}"),
        };
        copy_wide(&text, unsafe { &mut *string });
        kResultOk
    }

    unsafe fn getParamValueByString(&self, id: ParamID, string: *mut TChar, value: *mut ParamValue) -> tresult {
        let Some(p) = PARAMS.get(id as usize) else { return kInvalidArgument };
        if string.is_null() || value.is_null() {
            return kInvalidArgument;
        }
        let len = (0..128).take_while(|&i| unsafe { *string.add(i) } != 0).count();
        let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(string as *const u16, len) });
        match p.parse(&text) {
            Some(v) => {
                unsafe { *value = v as f64 };
                kResultOk
            }
            None => kResultFalse,
        }
    }

    unsafe fn normalizedParamToPlain(&self, id: ParamID, value: ParamValue) -> ParamValue {
        PARAMS.get(id as usize).map_or(value, |p| p.plain(value as f32) as f64)
    }

    unsafe fn plainParamToNormalized(&self, id: ParamID, plain: ParamValue) -> ParamValue {
        PARAMS.get(id as usize).map_or(plain, |p| p.normalized(plain as f32) as f64)
    }

    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        match id {
            PRESET => {
                let now = PRESETS.iter().position(|p| p.matches(&self.shared.values)).map_or(0, |i| i + 1);
                now as f64 / PRESETS.len() as f64
            }
            PITCH_BEND => self.shared.bend.get() as f64,
            MOD_WHEEL => self.shared.wheel.get() as f64,
            SUSTAIN_PEDAL => self.shared.pedal.load(std::sync::atomic::Ordering::Relaxed) as u8 as f64,
            id if (id as usize) < COUNT => self.shared.values.get(id as usize) as f64,
            _ => 0.0,
        }
    }

    unsafe fn setParamNormalized(&self, id: ParamID, value: ParamValue) -> tresult {
        if !self.set_param(id, value) {
            return kInvalidArgument;
        }
        if id == PRESET {
            if let Some(h) = self.handler.get() {
                unsafe { h.restartComponent(RestartFlags_::kParamValuesChanged as int32) };
            }
        }
        kResultOk
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        if let Ok(mut slot) = self.handler.0.lock() {
            *slot = unsafe { ComRef::from_raw(handler) }.map(|h| h.to_com_ptr());
        }
        kResultOk
    }

    unsafe fn createView(&self, name: FIDString) -> *mut IPlugView {
        let wanted = !name.is_null() && unsafe { std::ffi::CStr::from_ptr(name) }.to_bytes() == b"editor";
        #[cfg(windows)]
        if wanted {
            let edits = Edits { shared: Arc::clone(&self.shared), handler: Arc::clone(&self.handler) };
            if let Some(view) = crate::ui::window::EditorView::new(edits) {
                if let Some(ptr) = ComWrapper::new(view).to_com_ptr::<IPlugView>() {
                    return ptr.into_raw();
                }
            }
        }
        // Elsewhere hosts show their own list of parameters.
        let _ = wanted;
        std::ptr::null_mut()
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory2,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let Some(info) = (unsafe { info.as_mut() }) else { return kInvalidArgument };
        copy_ascii(VENDOR, &mut info.vendor);
        copy_ascii(URL, &mut info.url);
        copy_ascii("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> int32 {
        1
    }

    unsafe fn getClassInfo(&self, index: int32, info: *mut PClassInfo) -> tresult {
        let Some(info) = (unsafe { info.as_mut() }).filter(|_| index == 0) else { return kInvalidArgument };
        info.cid = CLASS_ID;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_ascii("Audio Module Class", &mut info.category);
        copy_ascii(NAME, &mut info.name);
        kResultOk
    }

    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, obj: *mut *mut c_void) -> tresult {
        if cid.is_null() || iid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        unsafe { *obj = std::ptr::null_mut() };
        if unsafe { *(cid as *const TUID) } != CLASS_ID {
            return kInvalidArgument;
        }
        let Some(unknown) = ComWrapper::new(Guitar::new()).to_com_ptr::<FUnknown>() else { return kInternalError };
        let ptr = unknown.as_ptr();
        // The host's reference is the one this adds; ours goes away with `unknown`.
        unsafe { ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj) }
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: int32, info: *mut PClassInfo2) -> tresult {
        let Some(info) = (unsafe { info.as_mut() }).filter(|_| index == 0) else { return kInvalidArgument };
        info.cid = CLASS_ID;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_ascii("Audio Module Class", &mut info.category);
        copy_ascii(NAME, &mut info.name);
        info.classFlags = 0;
        copy_ascii("Instrument|Synth", &mut info.subCategories);
        copy_ascii(VENDOR, &mut info.vendor);
        copy_ascii(env!("CARGO_PKG_VERSION"), &mut info.version);
        copy_ascii("VST 3.7", &mut info.sdkVersion);
        kResultOk
    }
}

#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
extern "system" fn InitDll() -> bool {
    true
}

#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
extern "system" fn ExitDll() -> bool {
    crate::ui::window::unregister();
    true
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
extern "system" fn bundleEntry(_bundle: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
extern "system" fn bundleExit() -> bool {
    true
}

#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
extern "system" fn ModuleEntry(_library: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
extern "system" fn ModuleExit() -> bool {
    true
}

#[unsafe(no_mangle)]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory)
        .to_com_ptr::<IPluginFactory>()
        .map_or(std::ptr::null_mut(), |f| f.into_raw())
}
