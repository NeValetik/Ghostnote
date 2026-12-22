//! Real-time CPAL audio engine and sample-accurate pattern sequencer.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use dspf_api::{DspfEvent, DspfEventKind, DspfHostInfo};
use dspf_host::PluginInstance;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::delay::DelayLine;
use crate::loudness::{LUFS_FLOOR, LoudnessMeter};
use crate::render::SongSchedule;
use crate::model::{AutomationTarget, MixerInsert, Pattern, FX_SLOTS, MIXER_INSERTS};

pub const SCOPE_LEN: usize = 128;
pub const SPECTRUM_BINS: usize = 64;
const FFT_SIZE: usize = 1024;
const FFT_HOP: usize = 512;
const MAX_CHANNEL_METERS: usize = 32;

/// Live lock-free telemetry read by the UI thread at 60 FPS.
pub struct AudioTelemetry {
    playhead_step_bits: AtomicU32,
    is_playing: AtomicBool,
    song_mode: AtomicBool,
    peak_left_bits: AtomicU32,
    peak_right_bits: AtomicU32,
    sample_rate: AtomicU32,
    /// The output device in use. Only written when the stream is (re)opened.
    device_name: std::sync::Mutex<String>,
    scope_samples: [AtomicU32; SCOPE_LEN],
    scope_cursor: AtomicU32,
    channel_peaks: [AtomicU32; MAX_CHANNEL_METERS],
    insert_peaks: [AtomicU32; MIXER_INSERTS],
    /// Log-spaced 20 Hz..20 kHz FFT spectrum magnitudes normalized to `0.0..=1.0` (-72..0 dB).
    spectrum_bins: [AtomicU32; SPECTRUM_BINS],
    /// Bus tapped by the spectrum analyzer (`0` = Master, `1..=16` = Insert).
    spectrum_bus: AtomicU32,
    /// Master loudness in LUFS: momentary (400 ms), short-term (3 s) and integrated.
    loudness_bits: [AtomicU32; 3],
    loudness_reset: AtomicBool,
}

impl AudioTelemetry {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            playhead_step_bits: AtomicU32::new(0.0_f32.to_bits()),
            is_playing: AtomicBool::new(false),
            song_mode: AtomicBool::new(false),
            peak_left_bits: AtomicU32::new(0.0_f32.to_bits()),
            peak_right_bits: AtomicU32::new(0.0_f32.to_bits()),
            sample_rate: AtomicU32::new(sample_rate),
            device_name: std::sync::Mutex::new(String::new()),
            scope_samples: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            scope_cursor: AtomicU32::new(0),
            channel_peaks: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            insert_peaks: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            spectrum_bins: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            spectrum_bus: AtomicU32::new(0),
            loudness_bits: std::array::from_fn(|_| AtomicU32::new(LUFS_FLOOR.to_bits())),
            loudness_reset: AtomicBool::new(false),
        }
    }

    /// Master loudness: `(momentary, short_term, integrated)` in LUFS, [`LUFS_FLOOR`] when silent.
    pub fn loudness(&self) -> (f32, f32, f32) {
        let get = |i: usize| f32::from_bits(self.loudness_bits[i].load(Ordering::Relaxed));
        (get(0), get(1), get(2))
    }

    /// Starts the integrated measurement over (picked up by the audio thread).
    pub fn reset_loudness(&self) {
        self.loudness_reset.store(true, Ordering::Relaxed);
    }

    pub fn playhead_step(&self) -> f32 {
        f32::from_bits(self.playhead_step_bits.load(Ordering::Relaxed))
    }

    pub fn is_playing(&self) -> bool {
        self.is_playing.load(Ordering::Relaxed)
    }

    /// Playing the arrangement (playhead is a song position) rather than looping a pattern.
    pub fn song_mode(&self) -> bool {
        self.song_mode.load(Ordering::Relaxed)
    }

    pub fn peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak_left_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.peak_right_bits.load(Ordering::Relaxed)),
        )
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Relaxed)
    }

    /// Name of the output device audio is going to.
    pub fn device_name(&self) -> String {
        self.device_name.lock().map(|n| n.clone()).unwrap_or_default()
    }

    pub fn channel_peak(&self, channel_id: u32) -> f32 {
        let slot = (channel_id as usize) % MAX_CHANNEL_METERS;
        f32::from_bits(self.channel_peaks[slot].load(Ordering::Relaxed))
    }

    /// Peak of mixer insert `track` (1-based), after its fader and pan.
    pub fn insert_peak(&self, track: usize) -> f32 {
        if track == 0 || track > MIXER_INSERTS {
            return 0.0;
        }
        f32::from_bits(self.insert_peaks[track - 1].load(Ordering::Relaxed))
    }

    pub fn read_scope(&self, out: &mut [f32; SCOPE_LEN]) {
        let cursor = self.scope_cursor.load(Ordering::Relaxed) as usize;
        for (i, dst) in out.iter_mut().enumerate() {
            let idx = (cursor + i) % SCOPE_LEN;
            *dst = f32::from_bits(self.scope_samples[idx].load(Ordering::Relaxed));
        }
    }

    pub fn set_spectrum_bus(&self, bus: u32) {
        self.spectrum_bus
            .store(bus.min(MIXER_INSERTS as u32), Ordering::Relaxed);
    }

    pub fn read_spectrum(&self, out: &mut [f32; SPECTRUM_BINS]) {
        for (i, dst) in out.iter_mut().enumerate() {
            *dst = f32::from_bits(self.spectrum_bins[i].load(Ordering::Relaxed));
        }
    }
}

/// Initialization payload for adding a channel to the audio thread.
pub struct AudioChannelInit {
    pub channel_id: u32,
    pub plugin: Box<dyn PluginInstance>,
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    /// Mixer insert (1-based) or `None` for straight to master.
    pub mixer_track: Option<u32>,
}

/// Commands sent from the UI thread to the audio thread over a lock-free ring buffer.
pub enum EngineCommand {
    SetPlaying(bool),
    Stop,
    SetBpm(f32),
    SetSwing(f32),
    SetMasterVolume(f32),
    SetMetronome(bool),
    UpdatePattern(Pattern),
    AddChannel(AudioChannelInit),
    RemoveChannel(u32),
    ReplaceAllChannels(Vec<AudioChannelInit>),
    SetChannelMix {
        channel_id: u32,
        volume: f32,
        pan: f32,
        muted: bool,
        solo: bool,
    },
    SetChannelParam {
        channel_id: u32,
        param_id: u32,
        value: f32,
    },
    /// Route a channel to a mixer insert (1-based), or to master with `None`.
    SetChannelRoute {
        channel_id: u32,
        mixer_track: Option<u32>,
    },
    /// Set one mixer insert's fader/pan/mute/solo; `index` is 0-based.
    SetInsertMix {
        index: usize,
        insert: MixerInsert,
    },
    /// Load or clear an effect slot. `bus == 0` is Master; `1..=MIXER_INSERTS` are mixer inserts.
    SetFxSlot {
        bus: usize,
        slot: usize,
        plugin: Option<Box<dyn PluginInstance>>,
        enabled: bool,
        /// Wet/dry, 0..=1.
        mix: f32,
    },
    SetFxMix {
        bus: usize,
        slot: usize,
        mix: f32,
    },
    SetFxEnabled {
        bus: usize,
        slot: usize,
        enabled: bool,
    },
    SetFxParam {
        bus: usize,
        slot: usize,
        param_id: u32,
        value: f32,
    },
    MoveFxSlot {
        bus: usize,
        from: usize,
        to: usize,
    },
    ClearAllFx,
    PreviewNoteOn {
        channel_id: u32,
        note: u8,
        velocity: f32,
    },
    PreviewNoteOff {
        channel_id: u32,
        note: u8,
    },
    /// Play the arrangement (true) or loop the current pattern (false).
    SetSongMode(bool),
    /// The arrangement's notes, rebuilt whenever patterns or the playlist change.
    UpdateSong(Arc<SongSchedule>),
    /// Move the playhead, in steps (a song position in song mode).
    SetPosition(f64),
}

struct AudioChannel {
    channel_id: u32,
    plugin: Box<dyn PluginInstance>,
    volume: f32,
    pan: f32,
    muted: bool,
    solo: bool,
    mixer_track: Option<u32>,
    events: Vec<DspfEvent>,
    pending_preview: Vec<DspfEvent>,
    /// Next event in this channel's song schedule.
    song_cursor: usize,
}

struct MetronomeClick {
    active: bool,
    phase: f32,
    freq: f32,
    env: f32,
}

impl MetronomeClick {
    fn new() -> Self {
        Self {
            active: false,
            phase: 0.0,
            freq: 1000.0,
            env: 0.0,
        }
    }

    fn trigger(&mut self, accent: bool) {
        self.active = true;
        self.phase = 0.0;
        self.freq = if accent { 1500.0 } else { 1000.0 };
        self.env = if accent { 0.35 } else { 0.22 };
    }

    #[inline]
    fn next_sample(&mut self, sample_rate: f32) -> f32 {
        if !self.active {
            return 0.0;
        }
        self.phase = (self.phase + TAU * self.freq / sample_rate) % TAU;
        let out = self.phase.sin() * self.env;
        self.env *= (-1.0 / (sample_rate * 0.015)).exp();
        if self.env < 0.001 {
            self.active = false;
        }
        out
    }
}

struct FxSlotRuntime {
    plugin: Box<dyn PluginInstance>,
    enabled: bool,
    mix: f32,
    dry: DelayLine,
}

impl FxSlotRuntime {
    fn new(plugin: Box<dyn PluginInstance>, enabled: bool, mix: f32) -> Self {
        Self { plugin, enabled, mix: mix.clamp(0.0, 1.0), dry: DelayLine::default() }
    }

    fn latency(&self) -> usize {
        if self.enabled { self.plugin.latency() as usize } else { 0 }
    }
}

/// How late the output of a chain of effects is, in samples.
fn chain_latency(chain: &[Option<FxSlotRuntime>]) -> usize {
    chain.iter().flatten().map(FxSlotRuntime::latency).sum()
}

struct AudioState {
    sample_rate: f32,
    bpm: f32,
    swing: f32,
    master_volume: f32,
    metronome_enabled: bool,
    metronome: MetronomeClick,
    is_playing: bool,
    playhead_step: f64,
    pattern: Pattern,
    song_mode: bool,
    song: Arc<SongSchedule>,
    /// Playback is about to (re)start at the playhead: pick up notes that began before it.
    resume_notes: bool,
    channels: Vec<AudioChannel>,
    commands: Consumer<EngineCommand>,
    garbage: Producer<Box<dyn PluginInstance>>,
    telemetry: Arc<AudioTelemetry>,
    ch_left: Vec<f32>,
    ch_right: Vec<f32>,
    mix_left: Vec<f32>,
    mix_right: Vec<f32>,
    /// Scratch copy of a bus before an effect, for the wet/dry blend.
    dry_left: Vec<f32>,
    dry_right: Vec<f32>,
    inserts: [MixerInsert; MIXER_INSERTS],
    bus_left: Vec<Vec<f32>>,
    bus_right: Vec<Vec<f32>>,
    insert_fx: Vec<Vec<Option<FxSlotRuntime>>>,
    master_fx: Vec<Option<FxSlotRuntime>>,
    /// Holds back every mixer track until the slowest one is done.
    align: Vec<DelayLine>,
    /// The same for channels that go straight to the master.
    align_direct: DelayLine,
    fft_ring: [f32; FFT_SIZE],
    fft_pos: usize,
    fft_hop: usize,
    fft_re: [f32; FFT_SIZE],
    fft_im: [f32; FFT_SIZE],
    fft_smooth: [f32; SPECTRUM_BINS],
    loudness: LoudnessMeter,
}

impl AudioState {
    /// Hand a removed plugin back to the host; if the queue is full, drop it here.
    fn discard(&mut self, plugin: Box<dyn PluginInstance>) {
        if let Err(rtrb::PushError::Full(plugin)) = self.garbage.push(plugin) {
            drop(plugin);
        }
    }

    /// Points every channel's song cursor at the playhead.
    fn seek_song(&mut self) {
        let at = self.playhead_step;
        for ch in &mut self.channels {
            ch.song_cursor = self
                .song
                .events
                .get(&ch.channel_id)
                .map_or(0, |list| SongSchedule::first_at(list, at));
        }
    }

    fn release_all(&mut self) {
        for ch in &mut self.channels {
            ch.pending_preview.push(DspfEvent::all_notes_off(0));
        }
    }

    fn drain_commands(&mut self) {
        let mut reseek = false;
        while let Ok(cmd) = self.commands.pop() {
            match cmd {
                EngineCommand::SetSongMode(on) => {
                    if on != self.song_mode {
                        self.song_mode = on;
                        self.telemetry.song_mode.store(on, Ordering::Relaxed);
                        self.playhead_step = 0.0;
                        self.release_all();
                        reseek = true;
                    }
                }
                EngineCommand::UpdateSong(song) => {
                    // The old schedule is freed here; it's small, and rebuilt only on edits.
                    self.song = song;
                    reseek = true;
                }
                EngineCommand::SetPosition(step) => {
                    let limit = if self.song_mode {
                        self.song.length_steps
                    } else {
                        self.pattern.effective_len_steps() as f64
                    };
                    self.playhead_step = if limit > 0.0 { step.max(0.0).rem_euclid(limit) } else { 0.0 };
                    self.telemetry
                        .playhead_step_bits
                        .store((self.playhead_step as f32).to_bits(), Ordering::Relaxed);
                    self.release_all();
                    self.resume_notes = true;
                    reseek = true;
                }
                EngineCommand::SetPlaying(playing) => {
                    if playing && !self.is_playing {
                        self.resume_notes = true;
                    }
                    if !playing && self.is_playing {
                        for ch in &mut self.channels {
                            ch.pending_preview.push(DspfEvent::all_notes_off(0));
                        }
                    }
                    self.is_playing = playing;
                    self.telemetry.is_playing.store(playing, Ordering::Relaxed);
                }
                EngineCommand::Stop => {
                    self.is_playing = false;
                    self.playhead_step = 0.0;
                    reseek = true;
                    self.telemetry.is_playing.store(false, Ordering::Relaxed);
                    self.telemetry
                        .playhead_step_bits
                        .store(0.0_f32.to_bits(), Ordering::Relaxed);
                    for ch in &mut self.channels {
                        ch.pending_preview.push(DspfEvent::all_notes_off(0));
                    }
                }
                EngineCommand::SetBpm(bpm) => self.bpm = bpm.clamp(40.0, 260.0),
                EngineCommand::SetSwing(swing) => self.swing = swing.clamp(0.0, 0.45),
                EngineCommand::SetMasterVolume(vol) => self.master_volume = vol.clamp(0.0, 1.5),
                EngineCommand::SetMetronome(enabled) => self.metronome_enabled = enabled,
                EngineCommand::UpdatePattern(pat) => {
                    let eff_steps = pat.effective_len_steps() as f64;
                    if !self.song_mode && self.playhead_step >= eff_steps {
                        self.playhead_step %= eff_steps;
                    }
                    self.pattern = pat;
                }
                EngineCommand::AddChannel(init) => {
                    reseek = true;
                    self.channels.push(AudioChannel {
                        channel_id: init.channel_id,
                        plugin: init.plugin,
                        volume: init.volume,
                        pan: init.pan,
                        muted: init.muted,
                        solo: init.solo,
                        mixer_track: init.mixer_track,
                        events: Vec::with_capacity(64),
                        pending_preview: Vec::with_capacity(16),
                        song_cursor: 0,
                    });
                }
                EngineCommand::RemoveChannel(id) => {
                    if let Some(pos) = self.channels.iter().position(|c| c.channel_id == id) {
                        let ch = self.channels.remove(pos);
                        self.discard(ch.plugin);
                    }
                }
                EngineCommand::ReplaceAllChannels(list) => {
                    reseek = true;
                    for ch in std::mem::take(&mut self.channels) {
                        self.discard(ch.plugin);
                    }
                    for init in list {
                        self.channels.push(AudioChannel {
                            channel_id: init.channel_id,
                            plugin: init.plugin,
                            volume: init.volume,
                            pan: init.pan,
                            muted: init.muted,
                            solo: init.solo,
                            mixer_track: init.mixer_track,
                            events: Vec::with_capacity(64),
                            pending_preview: Vec::with_capacity(16),
                            song_cursor: 0,
                        });
                    }
                }
                EngineCommand::SetChannelMix {
                    channel_id,
                    volume,
                    pan,
                    muted,
                    solo,
                } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel_id)
                    {
                        ch.volume = volume.clamp(0.0, 1.5);
                        ch.pan = pan.clamp(-1.0, 1.0);
                        ch.muted = muted;
                        ch.solo = solo;
                    }
                }
                EngineCommand::SetChannelParam {
                    channel_id,
                    param_id,
                    value,
                } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel_id)
                    {
                        ch.plugin.set_param(param_id, value);
                    }
                }
                EngineCommand::SetChannelRoute {
                    channel_id,
                    mixer_track,
                } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel_id)
                    {
                        ch.mixer_track =
                            mixer_track.filter(|t| *t >= 1 && (*t as usize) <= MIXER_INSERTS);
                    }
                }
                EngineCommand::SetInsertMix { index, insert } => {
                    if let Some(slot) = self.inserts.get_mut(index) {
                        slot.volume = insert.volume.clamp(0.0, 1.5);
                        slot.pan = insert.pan.clamp(-1.0, 1.0);
                        slot.muted = insert.muted;
                        slot.solo = insert.solo;
                    }
                }
                EngineCommand::SetFxSlot {
                    bus,
                    slot,
                    plugin,
                    enabled,
                    mix,
                } => {
                    if slot < FX_SLOTS {
                        let old = if bus == 0 {
                            self.master_fx
                                .get_mut(slot)
                                .and_then(|c| std::mem::replace(c, plugin.map(|p| FxSlotRuntime::new(p, enabled, mix))))
                        } else {
                            self.insert_fx
                                .get_mut(bus - 1)
                                .and_then(|v| v.get_mut(slot))
                                .and_then(|c| std::mem::replace(c, plugin.map(|p| FxSlotRuntime::new(p, enabled, mix))))
                        };
                        if let Some(old) = old {
                            self.discard(old.plugin);
                        }
                    }
                }
                EngineCommand::SetFxMix { bus, slot, mix } => {
                    let target = if bus == 0 {
                        self.master_fx.get_mut(slot)
                    } else {
                        self.insert_fx
                            .get_mut(bus - 1)
                            .and_then(|v| v.get_mut(slot))
                    };
                    if let Some(Some(fx)) = target {
                        fx.mix = mix.clamp(0.0, 1.0);
                    }
                }
                EngineCommand::SetFxEnabled { bus, slot, enabled } => {
                    let target = if bus == 0 {
                        self.master_fx.get_mut(slot)
                    } else {
                        self.insert_fx
                            .get_mut(bus - 1)
                            .and_then(|v| v.get_mut(slot))
                    };
                    if let Some(Some(fx)) = target {
                        fx.enabled = enabled;
                    }
                }
                EngineCommand::SetFxParam {
                    bus,
                    slot,
                    param_id,
                    value,
                } => {
                    let target = if bus == 0 {
                        self.master_fx.get_mut(slot)
                    } else {
                        self.insert_fx
                            .get_mut(bus - 1)
                            .and_then(|v| v.get_mut(slot))
                    };
                    if let Some(Some(fx)) = target {
                        fx.plugin.set_param(param_id, value);
                    }
                }
                EngineCommand::MoveFxSlot { bus, from, to } => {
                    if from < FX_SLOTS && to < FX_SLOTS && from != to {
                        let list = if bus == 0 {
                            Some(&mut self.master_fx)
                        } else {
                            self.insert_fx.get_mut(bus - 1)
                        };
                        if let Some(slots) = list {
                            slots.swap(from, to);
                        }
                    }
                }
                EngineCommand::ClearAllFx => {
                    for s in 0..self.master_fx.len() {
                        if let Some(old) = self.master_fx[s].take() {
                            self.discard(old.plugin);
                        }
                    }
                    for b in 0..self.insert_fx.len() {
                        for s in 0..self.insert_fx[b].len() {
                            if let Some(old) = self.insert_fx[b][s].take() {
                                self.discard(old.plugin);
                            }
                        }
                    }
                }
                EngineCommand::PreviewNoteOn {
                    channel_id,
                    note,
                    velocity,
                } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel_id)
                    {
                        ch.pending_preview
                            .push(DspfEvent::note_on(0, note, velocity));
                    }
                }
                EngineCommand::PreviewNoteOff { channel_id, note } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel_id)
                    {
                        ch.pending_preview.push(DspfEvent::note_off(0, note));
                    }
                }
            }
        }
        if reseek {
            self.seek_song();
        }
    }

    /// Starts the notes that are already under way at the playhead, such as an audio clip the
    /// user clicked into the middle of. Their note-ons are behind the song cursor.
    fn resume_held_notes(&mut self) {
        let at = self.playhead_step;
        let secs_per_step = 15.0 / self.bpm as f64;
        for ch in &mut self.channels {
            let Some(list) = self.song.events.get(&ch.channel_id) else { continue };
            let mut held: [Option<crate::render::NoteEvent>; 128] = [None; 128];
            for ev in list.iter().take_while(|e| e.step < at || (e.step == at && !e.on)) {
                held[(ev.note & 127) as usize] = ev.on.then_some(*ev);
            }
            for (note, started) in held.iter().enumerate() {
                let Some(ev) = *started else { continue };
                let region = ev.region.map(|r| (r.from * secs_per_step, r.len * secs_per_step));
                if ch.plugin.resume_note(note as u8, ev.velocity, (at - ev.step) * secs_per_step, region) {
                    // The plugin released its old voices itself; this would cut the new one.
                    ch.events.retain(|e| !(e.sample_offset == 0 && matches!(e.kind, DspfEventKind::AllNotesOff)));
                }
            }
        }
    }

    /// Moves every automated parameter to its value at the start of this block. Blocks are a few
    /// milliseconds long, which is fine for faders, pans and knobs.
    fn apply_automation(&mut self) {
        if self.song.lanes.is_empty() {
            return;
        }
        let song = Arc::clone(&self.song);
        let step = self.playhead_step;
        for lane in &song.lanes {
            let Some(v) = lane.value_at(step) else { continue };
            match lane.target {
                AutomationTarget::MasterVolume => self.master_volume = v.clamp(0.0, 1.5),
                AutomationTarget::ChannelVolume { channel } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel) {
                        ch.volume = v.clamp(0.0, 1.5);
                    }
                }
                AutomationTarget::ChannelPan { channel } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel) {
                        ch.pan = v.clamp(-1.0, 1.0);
                    }
                }
                AutomationTarget::ChannelParam { channel, param } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel) {
                        ch.plugin.set_param(param, v);
                    }
                }
                AutomationTarget::InsertVolume { insert } => {
                    if let Some(ins) = self.inserts.get_mut((insert as usize).wrapping_sub(1)) {
                        ins.volume = v.clamp(0.0, 1.5);
                    }
                }
                AutomationTarget::InsertPan { insert } => {
                    if let Some(ins) = self.inserts.get_mut((insert as usize).wrapping_sub(1)) {
                        ins.pan = v.clamp(-1.0, 1.0);
                    }
                }
                AutomationTarget::FxParam { bus, slot, param } => {
                    let fx = if bus == 0 {
                        self.master_fx.get_mut(slot as usize)
                    } else {
                        self.insert_fx.get_mut(bus as usize - 1).and_then(|b| b.get_mut(slot as usize))
                    };
                    if let Some(Some(fx)) = fx {
                        fx.plugin.set_param(param, v);
                    }
                }
            }
        }
    }

    /// Queues this block's notes from the arrangement, looping at the end of the song.
    fn schedule_song(&mut self, frames: usize, steps_per_sample: f64) {
        let song_len = self.song.length_steps;
        if song_len <= 0.0 || frames == 0 {
            return;
        }
        let block_start = self.playhead_step.min(song_len);
        let block_end = block_start + steps_per_sample * frames as f64;
        let wraps = block_end >= song_len;
        let first_end = block_end.min(song_len);
        let wrap_frame = (((song_len - block_start) / steps_per_sample) as usize).min(frames - 1);
        let last = frames - 1;
        let bpm = self.bpm as f64;
        // Adding up blocks leaves the playhead a hair off. Whatever is less than half a sample
        // away from the end belongs to the next block, so nothing plays early or twice.
        let hair = steps_per_sample * 0.5;

        let queue = |list: &[crate::render::NoteEvent],
                     cursor: &mut usize,
                     from: f64,
                     to: f64,
                     base_frame: usize,
                     out: &mut Vec<DspfEvent>| {
            while *cursor < list.len() && list[*cursor].step < to - hair {
                let ev = list[*cursor];
                *cursor += 1;
                if ev.step < from - hair {
                    continue;
                }
                let offset = (base_frame + ((ev.step - from) / steps_per_sample).round() as usize).min(last) as u32;
                ev.push_to(out, offset, bpm);
            }
        };

        for ch in &mut self.channels {
            if let Some(list) = self.song.events.get(&ch.channel_id) {
                queue(list, &mut ch.song_cursor, block_start, first_end, 0, &mut ch.events);
                if wraps {
                    ch.events.push(DspfEvent::all_notes_off(wrap_frame as u32));
                    ch.song_cursor = 0;
                    queue(list, &mut ch.song_cursor, 0.0, block_end - song_len, wrap_frame, &mut ch.events);
                }
            } else if wraps {
                ch.events.push(DspfEvent::all_notes_off(wrap_frame as u32));
            }
            ch.events.sort_by_key(|e| e.sample_offset);
        }

        if self.metronome_enabled {
            let first_beat = (block_start / 4.0).ceil() * 4.0;
            if first_beat < first_end {
                self.metronome.trigger((first_beat as u64) % 16 == 0);
            }
        }

        self.playhead_step = if wraps { (block_end - song_len).min(song_len) } else { block_end };
        self.telemetry
            .playhead_step_bits
            .store((self.playhead_step as f32).to_bits(), Ordering::Relaxed);
    }

    fn render_block(&mut self, frames: usize) {
        self.drain_commands();

        if self.mix_left.len() < frames {
            self.mix_left.resize(frames, 0.0);
            self.mix_right.resize(frames, 0.0);
            self.ch_left.resize(frames, 0.0);
            self.ch_right.resize(frames, 0.0);
            self.dry_left.resize(frames, 0.0);
            self.dry_right.resize(frames, 0.0);
            for bus in self.bus_left.iter_mut().chain(self.bus_right.iter_mut()) {
                bus.resize(frames, 0.0);
            }
        }

        self.mix_left[..frames].fill(0.0);
        self.mix_right[..frames].fill(0.0);

        for ch in &mut self.channels {
            ch.events.clear();
            ch.events.append(&mut ch.pending_preview);
        }

        let loop_steps_usize = self.pattern.effective_len_steps();
        let num_steps = loop_steps_usize as f64;
        let steps_per_sample = (self.bpm as f64 / 60.0) * 4.0 / self.sample_rate as f64;

        if self.is_playing && self.song_mode {
            if std::mem::take(&mut self.resume_notes) {
                self.resume_held_notes();
            }
            self.apply_automation();
            self.schedule_song(frames, steps_per_sample);
        } else if self.is_playing {
            let block_start = self.playhead_step;
            let block_len = steps_per_sample * frames as f64;
            let block_end = block_start + block_len;

            // Schedule events for each channel across [block_start, block_end)
            for ch in &mut self.channels {
                if let Some(track) = self.pattern.track(ch.channel_id) {
                    // 1. Step Sequencer cells
                    for (idx, cell) in track.steps.iter().enumerate() {
                        if !cell.active {
                            continue;
                        }
                        let swing_offset = if idx % 2 == 1 {
                            self.swing as f64 * 0.5
                        } else {
                            0.0
                        };
                        let on_pos = (idx as f64 + swing_offset) % num_steps;
                        let off_pos = (on_pos + 0.8) % num_steps;

                        if let Some(offset) =
                            event_sample_offset(on_pos, block_start, block_end, num_steps, steps_per_sample, frames)
                        {
                            ch.events
                                .push(DspfEvent::note_on(offset, cell.note, cell.velocity));
                        }
                        if let Some(offset) =
                            event_sample_offset(off_pos, block_start, block_end, num_steps, steps_per_sample, frames)
                        {
                            ch.events.push(DspfEvent::note_off(offset, cell.note));
                        }
                    }

                    // 2. Piano Roll notes
                    for note in &track.notes {
                        let start = (note.start_step as f64).rem_euclid(num_steps);
                        let end = (start + (note.duration_steps.max(0.1) as f64)).rem_euclid(num_steps);

                        if let Some(offset) =
                            event_sample_offset(start, block_start, block_end, num_steps, steps_per_sample, frames)
                        {
                            ch.events
                                .push(DspfEvent::note_on(offset, note.pitch, note.velocity));
                        }
                        if let Some(offset) =
                            event_sample_offset(end, block_start, block_end, num_steps, steps_per_sample, frames)
                        {
                            ch.events.push(DspfEvent::note_off(offset, note.pitch));
                        }
                    }
                }

                ch.events.sort_by_key(|e| e.sample_offset);
            }

            // Metronome on quarter notes (steps 0, 4, 8, 12, ...)
            if self.metronome_enabled {
                let mut beat_step = 0usize;
                while beat_step < loop_steps_usize {
                    if let Some(offset) = event_sample_offset(
                        beat_step as f64,
                        block_start,
                        block_end,
                        num_steps,
                        steps_per_sample,
                        frames,
                    ) {
                        let accent = beat_step % 16 == 0;
                        // Trigger metronome at exact offset by rendering below
                        // For simplicity, trigger at block start if offset < frames
                        let _ = offset;
                        self.metronome.trigger(accent);
                    }
                    beat_step += 4;
                }
            }

            self.playhead_step = block_end.rem_euclid(num_steps);
            self.telemetry
                .playhead_step_bits
                .store((self.playhead_step as f32).to_bits(), Ordering::Relaxed);
        }

        let any_solo = self.channels.iter().any(|c| c.solo);
        let mut bus_used = [false; MIXER_INSERTS];
        let host_info = DspfHostInfo {
            sample_rate: self.sample_rate,
            bpm: self.bpm,
            is_playing: self.is_playing,
        };

        for ch in &mut self.channels {
            let audible = if any_solo { ch.solo } else { !ch.muted };

            self.ch_left[..frames].fill(0.0);
            self.ch_right[..frames].fill(0.0);
            ch.plugin.process(
                &mut self.ch_left[..frames],
                &mut self.ch_right[..frames],
                &ch.events,
                &host_info,
            );

            if !audible {
                let slot = (ch.channel_id as usize) % MAX_CHANNEL_METERS;
                self.telemetry.channel_peaks[slot]
                    .store(0.0_f32.to_bits(), Ordering::Relaxed);
                continue;
            }

            // Equal-power-ish pan law
            let pan_l = ((1.0 - ch.pan) * 0.5).sqrt() * ch.volume;
            let pan_r = ((1.0 + ch.pan) * 0.5).sqrt() * ch.volume;

            // Channel output goes into its mixer insert, or straight to master.
            let bus = ch.mixer_track.map(|t| t as usize - 1);
            let (out_l, out_r) = match bus {
                Some(b) => {
                    if !bus_used[b] {
                        self.bus_left[b][..frames].fill(0.0);
                        self.bus_right[b][..frames].fill(0.0);
                        bus_used[b] = true;
                    }
                    (&mut self.bus_left[b], &mut self.bus_right[b])
                }
                None => (&mut self.mix_left, &mut self.mix_right),
            };

            let mut ch_peak = 0.0_f32;
            for i in 0..frames {
                let sl = self.ch_left[i] * pan_l;
                let sr = self.ch_right[i] * pan_r;
                out_l[i] += sl;
                out_r[i] += sr;
                ch_peak = ch_peak.max(sl.abs()).max(sr.abs());
            }
            let slot = (ch.channel_id as usize) % MAX_CHANNEL_METERS;
            self.telemetry.channel_peaks[slot]
                .store(ch_peak.to_bits(), Ordering::Relaxed);
        }

        // Every track waits for the one whose effects take longest.
        let slowest = self.insert_fx.iter().map(|c| chain_latency(c)).max().unwrap_or(0);
        self.align_direct.process(&mut self.mix_left[..frames], &mut self.mix_right[..frames], slowest);

        // Insert buses: stacked FX chain, fader, pan, mute/solo, then into master.
        let spectrum_bus = self.telemetry.spectrum_bus.load(Ordering::Relaxed) as usize;
        let mut spectrum_fed = false;
        let any_insert_solo = self.inserts.iter().any(|ins| ins.solo);
        for b in 0..MIXER_INSERTS {
            let ins = &self.inserts[b];
            let audible = if any_insert_solo { ins.solo } else { !ins.muted };
            let has_fx = self.insert_fx[b].iter().any(|s| s.as_ref().is_some_and(|f| f.enabled));
            if (!bus_used[b] && !has_fx && !self.align[b].is_busy()) || !audible {
                self.telemetry.insert_peaks[b].store(0.0_f32.to_bits(), Ordering::Relaxed);
                if spectrum_bus == b + 1 {
                    self.feed_spectrum_silence(frames);
                    spectrum_fed = true;
                }
                continue;
            }
            if !bus_used[b] {
                self.bus_left[b][..frames].fill(0.0);
                self.bus_right[b][..frames].fill(0.0);
            }
            // Process stacked effects 0..FX_SLOTS in series.
            let late = chain_latency(&self.insert_fx[b]);
            for slot in &mut self.insert_fx[b] {
                if let Some(fx) = slot {
                    if fx.enabled {
                        crate::render::process_with_mix(
                            &mut *fx.plugin,
                            fx.mix,
                            &mut self.bus_left[b][..frames],
                            &mut self.bus_right[b][..frames],
                            &mut self.dry_left,
                            &mut self.dry_right,
                            &mut fx.dry,
                            &host_info,
                        );
                    }
                }
            }
            self.align[b].process(&mut self.bus_left[b][..frames], &mut self.bus_right[b][..frames], slowest - late);
            let gain_l = ((1.0 - ins.pan) * 0.5).sqrt() * std::f32::consts::SQRT_2 * ins.volume;
            let gain_r = ((1.0 + ins.pan) * 0.5).sqrt() * std::f32::consts::SQRT_2 * ins.volume;
            let mut peak = 0.0_f32;
            for i in 0..frames {
                let l = self.bus_left[b][i] * gain_l;
                let r = self.bus_right[b][i] * gain_r;
                self.mix_left[i] += l;
                self.mix_right[i] += r;
                peak = peak.max(l.abs()).max(r.abs());
            }
            if spectrum_bus == b + 1 {
                self.feed_spectrum_bus(b, frames, gain_l, gain_r);
                spectrum_fed = true;
            }
            self.telemetry.insert_peaks[b].store(peak.to_bits(), Ordering::Relaxed);
        }

        // Master bus: process stacked mastering effects 0..FX_SLOTS in series.
        for slot in &mut self.master_fx {
            if let Some(fx) = slot {
                if fx.enabled {
                    crate::render::process_with_mix(
                        &mut *fx.plugin,
                        fx.mix,
                        &mut self.mix_left[..frames],
                        &mut self.mix_right[..frames],
                        &mut self.dry_left,
                        &mut self.dry_right,
                        &mut fx.dry,
                        &host_info,
                    );
                }
            }
        }
        if !spectrum_fed {
            self.feed_spectrum_master(frames);
        }

        // Mix metronome + master gain + soft clip + peak & scope telemetry
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;
        if self.telemetry.loudness_reset.swap(false, Ordering::Relaxed) {
            self.loudness.reset();
        }
        let mut cursor = self.telemetry.scope_cursor.load(Ordering::Relaxed) as usize;
        // Downsample by 8x so 128 points show ~23ms (~1-2 low-bass cycles) clearly
        for i in 0..frames {
            let click = self.metronome.next_sample(self.sample_rate);
            let l = soft_limit((self.mix_left[i] + click) * self.master_volume);
            let r = soft_limit((self.mix_right[i] + click) * self.master_volume);
            self.mix_left[i] = l;
            self.mix_right[i] = r;
            self.loudness.process(l, r);
            peak_l = peak_l.max(l.abs());
            peak_r = peak_r.max(r.abs());

            if i % 8 == 0 {
                let mono = (l + r) * 0.5;
                self.telemetry.scope_samples[cursor % SCOPE_LEN]
                    .store(mono.to_bits(), Ordering::Relaxed);
                cursor = (cursor + 1) % SCOPE_LEN;
            }
        }
        self.telemetry
            .scope_cursor
            .store(cursor as u32, Ordering::Relaxed);
        for (slot, value) in self
            .telemetry
            .loudness_bits
            .iter()
            .zip([self.loudness.momentary(), self.loudness.short_term(), self.loudness.integrated()])
        {
            slot.store(value.to_bits(), Ordering::Relaxed);
        }

        self.telemetry
            .peak_left_bits
            .store(peak_l.to_bits(), Ordering::Relaxed);
        self.telemetry
            .peak_right_bits
            .store(peak_r.to_bits(), Ordering::Relaxed);
    }

    fn feed_spectrum_silence(&mut self, frames: usize) {
        for _ in 0..frames {
            self.fft_ring[self.fft_pos] = 0.0;
            self.fft_pos = (self.fft_pos + 1) & (FFT_SIZE - 1);
            self.fft_hop += 1;
            if self.fft_hop >= FFT_HOP {
                self.fft_hop = 0;
                self.compute_spectrum();
            }
        }
    }

    fn feed_spectrum_bus(&mut self, bus: usize, frames: usize, gain_l: f32, gain_r: f32) {
        for i in 0..frames {
            let mono = 0.5 * (self.bus_left[bus][i] * gain_l + self.bus_right[bus][i] * gain_r);
            self.fft_ring[self.fft_pos] = mono;
            self.fft_pos = (self.fft_pos + 1) & (FFT_SIZE - 1);
            self.fft_hop += 1;
            if self.fft_hop >= FFT_HOP {
                self.fft_hop = 0;
                self.compute_spectrum();
            }
        }
    }

    fn feed_spectrum_master(&mut self, frames: usize) {
        let mv = self.master_volume;
        for i in 0..frames {
            let mono = 0.5 * (self.mix_left[i] + self.mix_right[i]) * mv;
            self.fft_ring[self.fft_pos] = mono;
            self.fft_pos = (self.fft_pos + 1) & (FFT_SIZE - 1);
            self.fft_hop += 1;
            if self.fft_hop >= FFT_HOP {
                self.fft_hop = 0;
                self.compute_spectrum();
            }
        }
    }

    fn compute_spectrum(&mut self) {
        let n = FFT_SIZE;
        let start = self.fft_pos;
        for i in 0..n {
            let w = 0.5 * (1.0 - (TAU * i as f32 / (n - 1) as f32).cos());
            self.fft_re[i] = self.fft_ring[(start + i) & (n - 1)] * w;
            self.fft_im[i] = 0.0;
        }
        fft_in_place(&mut self.fft_re, &mut self.fft_im);

        let sr = self.sample_rate.max(8000.0);
        let half = n / 2;
        let inv_n = 2.0 / (n as f32 * 0.5); // compensate for Hann window coherent gain
        let f_min = 20.0_f32;
        let f_max = (sr * 0.48).min(20000.0);
        let ratio = (f_max / f_min).ln();

        for b in 0..SPECTRUM_BINS {
            let t0 = b as f32 / SPECTRUM_BINS as f32;
            let t1 = (b + 1) as f32 / SPECTRUM_BINS as f32;
            let f0 = f_min * (ratio * t0).exp();
            let f1 = f_min * (ratio * t1).exp();
            let k0 = ((f0 * n as f32 / sr).floor() as usize).clamp(1, half - 1);
            let k1 = ((f1 * n as f32 / sr).ceil() as usize).clamp(k0, half - 1);

            let mut peak_sq = 0.0_f32;
            for k in k0..=k1 {
                let re = self.fft_re[k];
                let im = self.fft_im[k];
                let mag_sq = re * re + im * im;
                if mag_sq > peak_sq {
                    peak_sq = mag_sq;
                }
            }
            let mag = peak_sq.sqrt() * inv_n;
            let db = 20.0 * (mag + 1e-6).log10();
            let norm = ((db + 72.0) / 72.0).clamp(0.0, 1.0);
            let prev = self.fft_smooth[b];
            let next = if norm > prev {
                prev + (norm - prev) * 0.65
            } else {
                prev * 0.84 + norm * 0.16
            };
            self.fft_smooth[b] = next;
            self.telemetry.spectrum_bins[b].store(next.to_bits(), Ordering::Relaxed);
        }
    }
}

/// Zero-allocation in-place radix-2 Cooley-Tukey FFT (`len` must be a power of two).
fn fft_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = -TAU / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0_f32;
            let mut w_im = 0.0_f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

#[inline]
pub(crate) fn soft_limit(x: f32) -> f32 {
    if x.abs() <= 0.9 {
        x
    } else {
        x.signum() * (0.9 + 0.1 * ((x.abs() - 0.9) * 10.0).tanh())
    }
}

/// Computes the sample offset within `[0, frames)` if `target_step` falls in `[block_start, block_end)`
/// (accounting for loop wrap-around at `num_steps`).
#[inline]
fn event_sample_offset(
    target_step: f64,
    block_start: f64,
    block_end: f64,
    num_steps: f64,
    steps_per_sample: f64,
    frames: usize,
) -> Option<u32> {
    if steps_per_sample <= 0.0 {
        return None;
    }
    // Check both current loop iteration and wrapped iteration
    for candidate in [target_step, target_step + num_steps] {
        if candidate >= block_start && candidate < block_end {
            let delta_steps = candidate - block_start;
            let offset = (delta_steps / steps_per_sample).floor() as usize;
            return Some(offset.min(frames.saturating_sub(1)) as u32);
        }
    }
    None
}

/// Handle to the running real-time audio engine owned by the UI application.
/// Plugins the audio thread no longer uses, handed back so the host can drop them on the
/// thread it chooses (plugin teardown often has to happen on the main/GUI thread).
pub type PluginGarbage = Arc<std::sync::Mutex<Consumer<Box<dyn PluginInstance>>>>;

pub struct AudioEngine {
    stream: Option<cpal::Stream>,
    /// The engine's state. The stream's callback renders it; when the output device changes the
    /// old stream is dropped and a new one takes it over, so channels and plugins survive.
    state: Arc<std::sync::Mutex<AudioState>>,
    /// Set by the stream's error callback (for example the device was unplugged).
    stream_failed: Arc<AtomicBool>,
    /// The device the user chose by name; `None` follows the system's default output.
    requested_device: Option<String>,
    /// The system default when the stream was opened, to notice when it changes.
    default_at_open: Option<String>,
    producer: Producer<EngineCommand>,
    garbage: PluginGarbage,
    telemetry: Arc<AudioTelemetry>,
    pub device_name: String,
    pub sample_rate: f32,
}

/// Name of the system's default output device.
fn default_output_name(host: &cpal::Host) -> Option<String> {
    host.default_output_device().and_then(|d| d.name().ok())
}

/// Output devices the system offers, by name.
pub fn output_device_names() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|devs| devs.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    names.dedup();
    names
}

impl AudioEngine {
    /// Start the real-time CPAL audio output on the system's default output device.
    /// Falls back cleanly to a silent handle if no output device is available.
    pub fn start(initial_pattern: Pattern, bpm: f32, master_volume: f32) -> Self {
        let (producer, consumer) = RingBuffer::<EngineCommand>::new(512);
        let (garbage_tx, garbage_rx) = RingBuffer::<Box<dyn PluginInstance>>::new(256);
        let garbage_rx: PluginGarbage = Arc::new(std::sync::Mutex::new(garbage_rx));

        // The device's rate replaces this once a stream opens.
        let sample_rate = cpal::default_host()
            .default_output_device()
            .and_then(|d| d.default_output_config().ok())
            .map_or(44100, |c| c.sample_rate().0);
        let telemetry = Arc::new(AudioTelemetry::new(sample_rate));

        let state = AudioState {
            sample_rate: sample_rate as f32,
            bpm,
            swing: 0.0,
            master_volume,
            metronome_enabled: false,
            metronome: MetronomeClick::new(),
            is_playing: false,
            playhead_step: 0.0,
            pattern: initial_pattern,
            song_mode: false,
            song: Arc::new(SongSchedule::default()),
            resume_notes: false,
            channels: Vec::new(),
            commands: consumer,
            garbage: garbage_tx,
            telemetry: Arc::clone(&telemetry),
            ch_left: vec![0.0; 2048],
            ch_right: vec![0.0; 2048],
            mix_left: vec![0.0; 2048],
            mix_right: vec![0.0; 2048],
            dry_left: vec![0.0; 2048],
            dry_right: vec![0.0; 2048],
            inserts: std::array::from_fn(|_| MixerInsert::default()),
            bus_left: vec![vec![0.0; 2048]; MIXER_INSERTS],
            bus_right: vec![vec![0.0; 2048]; MIXER_INSERTS],
            insert_fx: (0..MIXER_INSERTS)
                .map(|_| (0..FX_SLOTS).map(|_| None).collect())
                .collect(),
            master_fx: (0..FX_SLOTS).map(|_| None).collect(),
            align: (0..MIXER_INSERTS).map(|_| DelayLine::ready()).collect(),
            align_direct: DelayLine::ready(),
            fft_ring: [0.0; FFT_SIZE],
            fft_pos: 0,
            fft_hop: 0,
            fft_re: [0.0; FFT_SIZE],
            fft_im: [0.0; FFT_SIZE],
            fft_smooth: [0.0; SPECTRUM_BINS],
            loudness: LoudnessMeter::new(sample_rate as f32),
        };

        let mut engine = Self {
            stream: None,
            state: Arc::new(std::sync::Mutex::new(state)),
            stream_failed: Arc::new(AtomicBool::new(false)),
            requested_device: None,
            default_at_open: None,
            producer,
            garbage: garbage_rx,
            telemetry,
            device_name: "No Audio Device".into(),
            sample_rate: sample_rate as f32,
        };
        engine.open_output();
        engine
    }

    /// Sends audio to the named device, or with `None` to whatever the system's default
    /// output is (following it when it changes).
    pub fn set_output_device(&mut self, name: Option<String>) -> Result<(), String> {
        if let Some(n) = &name {
            if !output_device_names().iter().any(|d| d == n) {
                return Err(format!("Audio output '{n}' was not found"));
            }
        }
        self.requested_device = name;
        self.open_output();
        Ok(())
    }

    /// The device chosen by name, if any (`None` means the system default).
    pub fn requested_output_device(&self) -> Option<&str> {
        self.requested_device.as_deref()
    }

    /// Call every second or so: reopens the output when the stream failed (the device went
    /// away) or, when following the system default, when the default changed. Returns true
    /// when the output was reopened.
    pub fn poll_output(&mut self) -> bool {
        let failed = self.stream_failed.swap(false, Ordering::Relaxed);
        let default_now = default_output_name(&cpal::default_host());
        let default_changed =
            self.requested_device.is_none() && default_now.is_some() && default_now != self.default_at_open;
        // With no stream, retry once a device exists, so plugging one in brings sound back.
        let retry = self.stream.is_none() && default_now.is_some();
        if failed || default_changed || retry {
            let before = (self.stream.is_some(), self.device_name.clone());
            self.open_output();
            return (self.stream.is_some(), self.device_name.clone()) != before || failed;
        }
        false
    }

    /// (Re)opens the output stream on the requested device, or the default one.
    fn open_output(&mut self) {
        // Stop the old stream first: its callback holds the state lock while it renders.
        self.stream = None;
        self.stream_failed.store(false, Ordering::Relaxed);

        let host = cpal::default_host();
        self.default_at_open = default_output_name(&host);
        let device = match &self.requested_device {
            Some(name) => host
                .output_devices()
                .ok()
                .and_then(|mut devs| devs.find(|d| d.name().ok().as_deref() == Some(name.as_str())))
                .or_else(|| {
                    log::warn!("Audio output '{name}' is gone; using the system default");
                    host.default_output_device()
                }),
            None => host.default_output_device(),
        };
        let Some(device) = device else {
            log::warn!("No audio output device found; running silent.");
            self.set_device_name("No Audio Device".into());
            return;
        };
        let name = device.name().unwrap_or_else(|_| "Default Output".into());

        match build_output_stream(&device, &self.state, &self.stream_failed) {
            Ok((stream, sample_rate)) => {
                self.apply_sample_rate(sample_rate);
                self.stream = Some(stream);
                log::info!("Audio output: {name} at {sample_rate} Hz");
                self.set_device_name(name);
            }
            Err(err) => {
                log::error!("Could not open audio output '{name}': {err}");
                self.set_device_name(format!("{name} (unavailable)"));
            }
        }
    }

    fn set_device_name(&mut self, name: String) {
        if let Ok(mut n) = self.telemetry.device_name.lock() {
            *n = name.clone();
        }
        self.device_name = name;
    }

    /// A device can run at a different rate: plugins are reset to it.
    fn apply_sample_rate(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate as f32;
        self.telemetry.sample_rate.store(sample_rate, Ordering::Relaxed);
        let Ok(mut st) = self.state.lock() else { return };
        if st.sample_rate as u32 == sample_rate {
            return;
        }
        st.sample_rate = sample_rate as f32;
        st.loudness = LoudnessMeter::new(sample_rate as f32);
        for ch in &mut st.channels {
            ch.plugin.reset(sample_rate as f32);
        }
        for bus in &mut st.insert_fx {
            for slot in bus.iter_mut().flatten() {
                slot.plugin.reset(sample_rate as f32);
            }
        }
        for slot in st.master_fx.iter_mut().flatten() {
            slot.plugin.reset(sample_rate as f32);
        }
    }

    /// Removed plugins waiting to be dropped by the host.
    pub fn garbage(&self) -> PluginGarbage {
        Arc::clone(&self.garbage)
    }

    pub fn send(&mut self, cmd: EngineCommand) {
        if self.producer.push(cmd).is_err() {
            log::warn!("Audio command ring buffer full; dropped command");
        }
    }

    pub fn telemetry(&self) -> &AudioTelemetry {
        &self.telemetry
    }

    pub fn telemetry_arc(&self) -> Arc<AudioTelemetry> {
        Arc::clone(&self.telemetry)
    }
}

/// Builds and starts an output stream on `device` that renders the shared engine state.
fn build_output_stream(
    device: &cpal::Device,
    state: &Arc<std::sync::Mutex<AudioState>>,
    failed: &Arc<AtomicBool>,
) -> Result<(cpal::Stream, u32), String> {
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let config: cpal::StreamConfig = supported.clone().into();
    let failed = Arc::clone(failed);
    let err_fn = move |err: cpal::StreamError| {
        log::error!("Audio stream error: {err}");
        failed.store(true, Ordering::Relaxed);
    };

    /// Renders one block into `mix_left`/`mix_right`; `None` (play silence) while the state
    /// is being handed between streams.
    fn render(state: &std::sync::Mutex<AudioState>, frames: usize) -> Option<std::sync::MutexGuard<'_, AudioState>> {
        let mut st = state.try_lock().ok()?;
        st.render_block(frames);
        Some(st)
    }

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            let state = Arc::clone(state);
            device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let frames = data.len() / channels.max(1);
                    match render(&state, frames) {
                        Some(st) => write_interleaved_f32(data, channels, &st.mix_left[..frames], &st.mix_right[..frames]),
                        None => data.fill(0.0),
                    }
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let state = Arc::clone(state);
            device.build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    let frames = data.len() / channels.max(1);
                    let Some(st) = render(&state, frames) else {
                        data.fill(0);
                        return;
                    };
                    for i in 0..frames {
                        let l = (st.mix_left[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        let r = (st.mix_right[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        if channels == 1 {
                            data[i] = ((l as i32 + r as i32) / 2) as i16;
                        } else {
                            let base = i * channels;
                            data[base] = l;
                            data[base + 1] = r;
                            for c in 2..channels {
                                data[base + c] = 0;
                            }
                        }
                    }
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let state = Arc::clone(state);
            device.build_output_stream(
                &config,
                move |data: &mut [u16], _| {
                    let frames = data.len() / channels.max(1);
                    let Some(st) = render(&state, frames) else {
                        data.fill(u16::MAX / 2);
                        return;
                    };
                    for i in 0..frames {
                        let l = ((st.mix_left[i].clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        let r = ((st.mix_right[i].clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        if channels == 1 {
                            data[i] = ((l as u32 + r as u32) / 2) as u16;
                        } else {
                            let base = i * channels;
                            data[base] = l;
                            data[base + 1] = r;
                            for c in 2..channels {
                                data[base + c] = u16::MAX / 2;
                            }
                        }
                    }
                },
                err_fn,
                None,
            )
        }
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, sample_rate))
}

fn write_interleaved_f32(out: &mut [f32], channels: usize, left: &[f32], right: &[f32]) {
    let frames = left.len().min(right.len());
    if channels == 1 {
        for i in 0..frames {
            out[i] = (left[i] + right[i]) * 0.5;
        }
    } else {
        for i in 0..frames {
            let base = i * channels;
            out[base] = left[i];
            out[base + 1] = right[i];
            for c in 2..channels {
                out[base + c] = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod resume_tests {
    use super::*;
    use crate::render::NoteEvent;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Log {
        resumed: Vec<(u8, f64)>,
        all_notes_off: usize,
    }

    struct Probe(Arc<Mutex<Log>>);

    impl PluginInstance for Probe {
        fn reset(&mut self, _: f32) {}
        fn params(&self) -> &[dspf_host::ParamInfo] {
            &[]
        }
        fn get_param(&self, _: u32) -> f32 {
            0.0
        }
        fn set_param(&mut self, _: u32, _: f32) {}
        fn process(&mut self, _: &mut [f32], _: &mut [f32], events: &[DspfEvent], _: &DspfHostInfo) {
            let offs = events.iter().filter(|e| matches!(e.kind, DspfEventKind::AllNotesOff)).count();
            self.0.lock().unwrap().all_notes_off += offs;
        }
        fn resume_note(&mut self, note: u8, _: f32, elapsed_secs: f64, _: Option<(f64, f64)>) -> bool {
            self.0.lock().unwrap().resumed.push((note, elapsed_secs));
            true
        }
    }

    /// An engine with no device and one clip: a note from step 16 to step 80, at 120 BPM.
    fn engine() -> (AudioState, Producer<EngineCommand>, Arc<Mutex<Log>>) {
        let (tx, rx) = RingBuffer::new(64);
        let (garbage, _) = RingBuffer::new(8);
        let log = Arc::new(Mutex::new(Log::default()));
        let ev = |step, on| NoteEvent { step, on, note: 60, velocity: 0.9, region: None };
        let mut song = SongSchedule { length_steps: 128.0, ..Default::default() };
        song.events.insert(1, vec![ev(16.0, true), ev(80.0, false)]);
        let state = AudioState {
            sample_rate: 48_000.0,
            bpm: 120.0,
            swing: 0.0,
            master_volume: 1.0,
            metronome_enabled: false,
            metronome: MetronomeClick::new(),
            is_playing: false,
            playhead_step: 0.0,
            pattern: Pattern::new("test".to_string(), 16, &[1]),
            song_mode: true,
            song: Arc::new(song),
            resume_notes: false,
            channels: vec![AudioChannel {
                channel_id: 1,
                plugin: Box::new(Probe(Arc::clone(&log))),
                volume: 1.0,
                pan: 0.0,
                muted: false,
                solo: false,
                mixer_track: None,
                events: Vec::new(),
                pending_preview: Vec::new(),
                song_cursor: 0,
            }],
            commands: rx,
            garbage,
            telemetry: Arc::new(AudioTelemetry::new(48_000)),
            ch_left: vec![0.0; 2048],
            ch_right: vec![0.0; 2048],
            mix_left: vec![0.0; 2048],
            mix_right: vec![0.0; 2048],
            dry_left: vec![0.0; 2048],
            dry_right: vec![0.0; 2048],
            inserts: std::array::from_fn(|_| MixerInsert::default()),
            bus_left: vec![vec![0.0; 2048]; MIXER_INSERTS],
            bus_right: vec![vec![0.0; 2048]; MIXER_INSERTS],
            insert_fx: (0..MIXER_INSERTS).map(|_| (0..FX_SLOTS).map(|_| None).collect()).collect(),
            master_fx: (0..FX_SLOTS).map(|_| None).collect(),
            align: (0..MIXER_INSERTS).map(|_| DelayLine::ready()).collect(),
            align_direct: DelayLine::ready(),
            fft_ring: [0.0; FFT_SIZE],
            fft_pos: 0,
            fft_hop: 0,
            fft_re: [0.0; FFT_SIZE],
            fft_im: [0.0; FFT_SIZE],
            fft_smooth: [0.0; SPECTRUM_BINS],
            loudness: LoudnessMeter::new(48_000.0),
        };
        (state, tx, log)
    }

    fn run(st: &mut AudioState, tx: &mut Producer<EngineCommand>, cmds: Vec<EngineCommand>) {
        for c in cmds {
            assert!(tx.push(c).is_ok());
        }
        for ch in &mut st.channels {
            ch.events.clear();
        }
        st.render_block(256);
    }

    #[test]
    fn clicking_into_a_clip_then_playing_starts_it_part_way() {
        let (mut st, mut tx, log) = engine();
        run(&mut st, &mut tx, vec![EngineCommand::SetPosition(48.0)]);
        assert!(log.lock().unwrap().resumed.is_empty(), "nothing sounds while stopped");
        run(&mut st, &mut tx, vec![EngineCommand::SetPlaying(true)]);
        assert_eq!(log.lock().unwrap().resumed, vec![(60, 4.0)]);
    }

    #[test]
    fn seeking_while_playing_resumes_and_is_not_cut_off() {
        let (mut st, mut tx, log) = engine();
        run(&mut st, &mut tx, vec![EngineCommand::SetPlaying(true)]);
        run(&mut st, &mut tx, vec![EngineCommand::SetPosition(40.0)]);
        let log = log.lock().unwrap();
        assert_eq!(log.resumed, vec![(60, 3.0)]);
        assert_eq!(log.all_notes_off, 0);
    }

    #[test]
    fn pause_and_play_again_carries_on() {
        let (mut st, mut tx, log) = engine();
        run(&mut st, &mut tx, vec![EngineCommand::SetPosition(48.0), EngineCommand::SetPlaying(true)]);
        run(&mut st, &mut tx, vec![EngineCommand::SetPlaying(false)]);
        run(&mut st, &mut tx, vec![EngineCommand::SetPlaying(true)]);
        let log = log.lock().unwrap();
        assert_eq!(log.resumed.len(), 2);
        assert!(log.resumed[1].1 > 4.0);
    }

    #[test]
    fn resumes_once_not_on_every_block() {
        let (mut st, mut tx, log) = engine();
        run(&mut st, &mut tx, vec![EngineCommand::SetPosition(48.0), EngineCommand::SetPlaying(true)]);
        run(&mut st, &mut tx, vec![]);
        run(&mut st, &mut tx, vec![]);
        assert_eq!(log.lock().unwrap().resumed.len(), 1);
    }

    #[test]
    fn nothing_to_resume_before_or_after_the_note() {
        for step in [4.0, 16.0, 80.0, 100.0] {
            let (mut st, mut tx, log) = engine();
            run(&mut st, &mut tx, vec![EngineCommand::SetPosition(step), EngineCommand::SetPlaying(true)]);
            assert!(log.lock().unwrap().resumed.is_empty(), "resumed at step {step}");
        }
    }
}
