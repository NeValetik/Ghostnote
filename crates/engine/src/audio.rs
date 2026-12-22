//! Real-time CPAL audio engine and sample-accurate pattern sequencer.

use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use dspf_api::{DspfEvent, DspfEventKind, DspfHostInfo};
use dspf_host::PluginInstance;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::bus::{Block, Buses, Effect, Strip, chain_latency, inserts_latency};
use crate::delay::DelayLine;
use crate::loudness::{LUFS_FLOOR, LoudnessMeter};
use crate::model::{AutomationTarget, FX_SLOTS, MIXER_INSERTS, MixerInsert, Pattern};
use crate::record::{
    AudioInput, InputConfig, Mark, Monitor, MonitorFeed, Take, TakeWriter, clock, line_up, measure_clicks,
};
use crate::render::SongSchedule;
use crate::routing::Routing;

pub const SCOPE_LEN: usize = 128;
pub const SPECTRUM_BINS: usize = 64;
const FFT_SIZE: usize = 1024;
const FFT_HOP: usize = 512;
const MAX_CHANNEL_METERS: usize = 32;

/// Live lock-free telemetry read by the UI thread at 60 FPS.
pub struct AudioTelemetry {
    /// For [`heard_step`](Self::heard_step): the pattern step heard at zero on the recorder's clock,
    /// steps per second, and the loop's length.
    heard_origin_bits: AtomicU64,
    heard_rate_bits: AtomicU64,
    loop_steps: AtomicU32,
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
    /// Loudest recent sample of the open input, as `f32` bits.
    input_level: Arc<AtomicU32>,
    /// See [`RecordPhase`].
    record_phase: AtomicU32,
    /// Beats left of the count-in, as `f32` bits.
    count_in_bits: AtomicU32,
    /// Song position where the recording started, in steps, as `f32` bits.
    record_start_bits: AtomicU32,
    /// How far behind effects make the whole output, in samples.
    latency: AtomicU32,
    /// Live values of every effect, `bus * FX_SLOTS + slot`.
    fx_meters: Vec<[AtomicU32; 4]>,
    /// Share of the time there is for a block that rendering it takes, as `f32` bits.
    load_bits: AtomicU32,
    /// Blocks that took longer than there was time for: each can be heard as a click.
    late_blocks: AtomicU32,
    /// The length of the blocks the sound card asks for, in samples.
    block_frames: AtomicU32,
    /// Blocks rendered so far.
    blocks: AtomicU32,
}

/// What the transport is doing for a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordPhase {
    Off,
    CountIn,
    Recording,
}

impl AudioTelemetry {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            heard_origin_bits: AtomicU64::new(0.0_f64.to_bits()),
            heard_rate_bits: AtomicU64::new(0.0_f64.to_bits()),
            loop_steps: AtomicU32::new(16),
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
            input_level: Arc::new(AtomicU32::new(0)),
            record_phase: AtomicU32::new(0),
            count_in_bits: AtomicU32::new(0),
            record_start_bits: AtomicU32::new(0),
            latency: AtomicU32::new(0),
            fx_meters: (0..(MIXER_INSERTS + 1) * FX_SLOTS).map(|_| Default::default()).collect(),
            load_bits: AtomicU32::new(0),
            late_blocks: AtomicU32::new(0),
            block_frames: AtomicU32::new(0),
            blocks: AtomicU32::new(0),
        }
    }

    /// Notes how long a block took to render.
    fn block_done(&self, frames: usize, took: f32) {
        let time = frames as f32 / self.sample_rate().max(1) as f32;
        if time <= 0.0 {
            return;
        }
        let (now, before) = (took / time, self.load());
        // Up at once, down slowly, so a spike can be read.
        let shown = if now > before { now } else { before + (now - before) * 0.05 };
        self.load_bits.store(shown.to_bits(), Ordering::Relaxed);
        if now > 1.0 {
            self.late_blocks.fetch_add(1, Ordering::Relaxed);
        }
        self.block_frames.store(frames as u32, Ordering::Relaxed);
        self.blocks.fetch_add(1, Ordering::Relaxed);
    }

    /// How busy the audio thread is; at 1 the sound starts to break up.
    pub fn load(&self) -> f32 {
        f32::from_bits(self.load_bits.load(Ordering::Relaxed))
    }

    /// How many blocks came too late since the start, or since [`reset_late_blocks`](Self::reset_late_blocks).
    pub fn late_blocks(&self) -> u32 {
        self.late_blocks.load(Ordering::Relaxed)
    }

    pub fn reset_late_blocks(&self) {
        self.late_blocks.store(0, Ordering::Relaxed);
    }

    pub fn block_frames(&self) -> u32 {
        self.block_frames.load(Ordering::Relaxed)
    }

    /// Counts up while sound is being made.
    pub fn blocks(&self) -> u32 {
        self.blocks.load(Ordering::Relaxed)
    }

    /// Loudest recent sample of the open input; 1 and above is too loud for the device.
    pub fn input_level(&self) -> f32 {
        f32::from_bits(self.input_level.load(Ordering::Relaxed))
    }

    pub fn record_phase(&self) -> RecordPhase {
        match self.record_phase.load(Ordering::Relaxed) {
            1 => RecordPhase::CountIn,
            2 => RecordPhase::Recording,
            _ => RecordPhase::Off,
        }
    }

    /// Beats left before the recording starts.
    pub fn count_in(&self) -> f32 {
        f32::from_bits(self.count_in_bits.load(Ordering::Relaxed))
    }

    pub fn record_start_step(&self) -> f32 {
        f32::from_bits(self.record_start_bits.load(Ordering::Relaxed))
    }

    /// How much later everything is heard because of effects that need to look ahead, in samples.
    pub fn latency_samples(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }

    /// Live values of an effect (`bus` 0 is Master); what they mean is up to the effect.
    pub fn fx_meters(&self, bus: usize, slot: usize) -> [f32; 4] {
        match self.fx_meters.get(bus * FX_SLOTS + slot) {
            Some(m) if slot < FX_SLOTS => std::array::from_fn(|i| f32::from_bits(m[i].load(Ordering::Relaxed))),
            _ => [0.0; 4],
        }
    }

    fn store_meters(&self, bus: usize, slot: usize, values: [f32; 4]) {
        for (to, v) in self.fx_meters[bus * FX_SLOTS + slot].iter().zip(values) {
            to.store(v.to_bits(), Ordering::Relaxed);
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

    /// The step of the looping pattern that is heard right now, with the output's delay taken off,
    /// so that a note played along lands where the player heard it. The playhead when stopped.
    pub fn heard_step(&self) -> f64 {
        self.heard_step_at(clock())
    }

    fn heard_step_at(&self, now: f64) -> f64 {
        let get = |bits: &AtomicU64| f64::from_bits(bits.load(Ordering::Relaxed));
        let rate = get(&self.heard_rate_bits);
        if !self.is_playing() || rate <= 0.0 {
            return self.playhead_step() as f64;
        }
        (get(&self.heard_origin_bits) + now * rate).rem_euclid(self.loop_steps.load(Ordering::Relaxed).max(1) as f64)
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
    /// What goes where in the mixer: groups, sends and sidechains.
    SetRouting(Arc<Routing>),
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
    /// A wheel or knob of a MIDI keyboard, for the instrument itself; see `PluginInstance::midi_control`.
    MidiControl { channel_id: u32, controller: u8, value: f32 },
    /// Play the arrangement (true) or loop the current pattern (false).
    SetSongMode(bool),
    /// Loop the pattern over at least this many steps, so that notes can be recorded past its end.
    SetMinLoop(usize),
    /// The arrangement's notes, rebuilt whenever patterns or the playlist change.
    UpdateSong(Arc<SongSchedule>),
    /// Move the playhead, in steps (a song position in song mode).
    SetPosition(f64),
    /// Plays only this part of the song, over and over: from one step to another.
    SetSongLoop(Option<(f64, f64)>),
    /// Plays the count-in and then the song from `RecordStart::from`, until `StopRecording`.
    StartRecording(RecordStart),
    /// Stops playing and goes back to where the recording started.
    StopRecording,
    /// The open input, for hearing yourself.
    SetMonitorFeed(Option<Box<MonitorFeed>>),
    /// `insert` is 1-based.
    SetMonitor { mode: Monitor, insert: Option<u32> },
}

/// How the transport runs while recording.
pub struct RecordStart {
    /// Song position in steps; `None` carries on from wherever the song is playing.
    from: Option<f64>,
    count_in_beats: u32,
    beat_secs: f64,
    beats_per_bar: u32,
    /// Go back to the start after this many steps, again and again.
    loop_steps: Option<f64>,
    marks: Producer<Mark>,
}

struct RecordRun {
    /// Frames since the start of the count-in.
    frame: u64,
    count_in: u64,
    /// Frames in a beat of the count-in.
    beat: f64,
    beats_per_bar: u64,
    start: f64,
    loop_frames: Option<f64>,
    rounds: u64,
    marks: Producer<Mark>,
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

impl Effect for Option<FxSlotRuntime> {
    fn slot(&self, place: usize) -> usize {
        place
    }
    fn is_on(&self) -> bool {
        self.as_ref().is_some_and(|fx| fx.enabled)
    }
    fn latency(&self) -> usize {
        self.as_ref().map_or(0, FxSlotRuntime::latency)
    }
    fn run(&mut self, block: &mut Block, (dry_l, dry_r): (&mut [f32], &mut [f32]), host: &DspfHostInfo) {
        if let Some(fx) = self {
            crate::render::process_with_mix(&mut *fx.plugin, fx.mix, block, dry_l, dry_r, &mut fx.dry, host);
        }
    }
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
    min_loop: usize,
    song_mode: bool,
    song: Arc<SongSchedule>,
    /// The part of the song to repeat, in steps.
    song_loop: Option<(f64, f64)>,
    /// Playback is about to (re)start at the playhead: pick up notes that began before this step.
    resume_notes: Option<f64>,
    channels: Vec<AudioChannel>,
    commands: Consumer<EngineCommand>,
    garbage: Producer<Box<dyn PluginInstance>>,
    telemetry: Arc<AudioTelemetry>,
    ch_left: Vec<f32>,
    ch_right: Vec<f32>,
    mix_left: Vec<f32>,
    mix_right: Vec<f32>,
    strips: [Strip; MIXER_INSERTS],
    routing: Arc<Routing>,
    buses: Buses,
    insert_fx: Vec<Vec<Option<FxSlotRuntime>>>,
    master_fx: Vec<Option<FxSlotRuntime>>,
    /// The finished block, put together from the stretches [`AudioState::render`] was cut into.
    out_left: Vec<f32>,
    out_right: Vec<f32>,
    /// Clicks to come: frames from now, and whether it is the first beat of a bar.
    clicks: Vec<(u32, bool)>,
    record: Option<RecordRun>,
    monitor: Option<Box<MonitorFeed>>,
    monitor_mode: Monitor,
    monitor_insert: Option<usize>,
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
                // While recording, the song runs its course: the take has to line up with it.
                EngineCommand::SetSongMode(_) | EngineCommand::SetPosition(_) | EngineCommand::SetBpm(_)
                    if self.record.is_some() => {}
                EngineCommand::SetMinLoop(steps) => self.min_loop = steps,
                EngineCommand::SetSongLoop(range) => {
                    // Shorter than a step it would only buzz.
                    self.song_loop = range.map(|(from, to)| (from.max(0.0), to)).filter(|(from, to)| to - from >= 1.0);
                }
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
                        self.loop_len() as f64
                    };
                    self.playhead_step = if limit > 0.0 { step.max(0.0).rem_euclid(limit) } else { 0.0 };
                    self.telemetry
                        .playhead_step_bits
                        .store((self.playhead_step as f32).to_bits(), Ordering::Relaxed);
                    self.release_all();
                    self.resume_notes = Some(f64::INFINITY);
                    reseek = true;
                }
                EngineCommand::SetPlaying(playing) => {
                    if playing && !self.is_playing {
                        self.resume_notes = Some(f64::INFINITY);
                    }
                    if !playing && self.is_playing {
                        for ch in &mut self.channels {
                            ch.pending_preview.push(DspfEvent::all_notes_off(0));
                        }
                    }
                    if !playing {
                        self.end_recording();
                    }
                    self.is_playing = playing;
                    self.telemetry.is_playing.store(playing, Ordering::Relaxed);
                }
                EngineCommand::Stop => {
                    self.end_recording();
                    self.is_playing = false;
                    self.playhead_step = self.repeated().filter(|_| self.song_mode).map_or(0.0, |(from, _)| from);
                    self.resume_notes = Some(f64::INFINITY);
                    reseek = true;
                    self.telemetry.is_playing.store(false, Ordering::Relaxed);
                    self.telemetry
                        .playhead_step_bits
                        .store((self.playhead_step as f32).to_bits(), Ordering::Relaxed);
                    for ch in &mut self.channels {
                        ch.pending_preview.push(DspfEvent::all_notes_off(0));
                    }
                }
                EngineCommand::SetBpm(bpm) => self.bpm = bpm.clamp(40.0, 260.0),
                EngineCommand::SetSwing(swing) => self.swing = swing.clamp(0.0, 0.45),
                EngineCommand::SetMasterVolume(vol) => self.master_volume = vol.clamp(0.0, 1.5),
                EngineCommand::SetMetronome(enabled) => self.metronome_enabled = enabled,
                EngineCommand::UpdatePattern(pat) => {
                    let eff_steps = pat.effective_len_steps().max(self.min_loop) as f64;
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
                    if let Some(slot) = self.strips.get_mut(index) {
                        slot.volume = insert.volume.clamp(0.0, 1.5);
                        slot.pan = insert.pan.clamp(-1.0, 1.0);
                        slot.muted = insert.muted;
                        slot.solo = insert.solo;
                    }
                }
                // `AudioEngine::send` keeps a copy, so the old one isn't freed here.
                EngineCommand::SetRouting(routing) => self.routing = routing,
                EngineCommand::SetFxSlot {
                    bus,
                    slot,
                    plugin,
                    enabled,
                    mix,
                } => {
                    if slot < FX_SLOTS {
                        self.telemetry.store_meters(bus.min(MIXER_INSERTS), slot, [0.0; 4]);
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
                EngineCommand::MidiControl { channel_id, controller, value } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel_id) {
                        ch.plugin.midi_control(controller, value);
                    }
                }
                EngineCommand::PreviewNoteOff { channel_id, note } => {
                    if let Some(ch) = self.channels.iter_mut().find(|c| c.channel_id == channel_id)
                    {
                        ch.pending_preview.push(DspfEvent::note_off(0, note));
                    }
                }
                EngineCommand::StartRecording(start) => {
                    self.start_recording(start);
                    reseek = true;
                }
                EngineCommand::StopRecording => {
                    if let Some(run) = self.record.take() {
                        self.playhead_step = run.start;
                        self.end_recording();
                        self.is_playing = false;
                        self.telemetry.is_playing.store(false, Ordering::Relaxed);
                        self.telemetry.playhead_step_bits.store((run.start as f32).to_bits(), Ordering::Relaxed);
                        self.release_all();
                        reseek = true;
                    }
                }
                EngineCommand::SetMonitorFeed(feed) => {
                    self.monitor = feed;
                    self.listen_to_input();
                }
                EngineCommand::SetMonitor { mode, insert } => {
                    self.monitor_mode = mode;
                    self.monitor_insert = insert.map(|t| t as usize - 1).filter(|b| *b < MIXER_INSERTS);
                    self.listen_to_input();
                }
            }
        }
        if reseek {
            self.seek_song();
        }
    }

    fn listen_to_input(&mut self) {
        let on = self.monitor_mode != Monitor::Off;
        if let Some(feed) = &mut self.monitor {
            feed.listen(on);
        }
    }

    /// The tempo at the playhead.
    fn bpm_now(&self) -> f32 {
        if self.song_mode { self.song.tempo.bpm_at(self.playhead_step) } else { self.bpm }
    }

    fn start_recording(&mut self, start: RecordStart) {
        if !self.song_mode {
            self.song_mode = true;
            self.telemetry.song_mode.store(true, Ordering::Relaxed);
            self.playhead_step = 0.0;
        }
        if let Some(from) = start.from {
            self.playhead_step = from.max(0.0);
            self.resume_notes = Some(f64::INFINITY);
            self.release_all();
        }
        let rate = self.sample_rate as f64;
        let from = self.playhead_step;
        let beat = start.beat_secs * rate;
        self.record = Some(RecordRun {
            frame: 0,
            count_in: (start.count_in_beats as f64 * beat).round() as u64,
            beat,
            beats_per_bar: start.beats_per_bar.max(1) as u64,
            start: from,
            loop_frames: start.loop_steps.filter(|l| *l >= 1.0).map(|l| self.song.tempo.between(from, from + l) * rate),
            rounds: 0,
            marks: start.marks,
        });
        self.clicks.clear();
        self.is_playing = true;
        self.telemetry.is_playing.store(true, Ordering::Relaxed);
        let at = (self.playhead_step as f32).to_bits();
        self.telemetry.playhead_step_bits.store(at, Ordering::Relaxed);
        self.telemetry.record_start_bits.store(at, Ordering::Relaxed);
        let phase = if start.count_in_beats > 0 { 1 } else { 2 };
        self.telemetry.count_in_bits.store((start.count_in_beats as f32).to_bits(), Ordering::Relaxed);
        self.telemetry.record_phase.store(phase, Ordering::Relaxed);
    }

    fn end_recording(&mut self) {
        self.record = None;
        self.clicks.clear();
        self.telemetry.record_phase.store(0, Ordering::Relaxed);
        self.telemetry.count_in_bits.store(0, Ordering::Relaxed);
    }

    /// Effects that need to look ahead make everything late by this many samples.
    fn latency(&self) -> usize {
        inserts_latency(&self.routing, &self.insert_fx) + chain_latency(&self.master_fx)
    }

    fn loop_len(&self) -> usize {
        self.pattern.effective_len_steps().max(self.min_loop)
    }

    /// Renders `frames` into `out_left`/`out_right`. `heard_at` is when the first of them will be
    /// heard, on the recorder's clock.
    fn render(&mut self, frames: usize, heard_at: f64) {
        self.drain_commands();
        if self.out_left.len() < frames {
            self.out_left.resize(frames, 0.0);
            self.out_right.resize(frames, 0.0);
        }
        let latency = self.latency();
        self.telemetry.latency.store(latency as u32, Ordering::Relaxed);
        if let Some(run) = &mut self.record {
            let time = heard_at + latency as f64 / self.sample_rate as f64;
            let _ = run.marks.push(Mark { frame: run.frame, time });
        }
        let rate = self.bpm_now() as f64 / 60.0 * 4.0;
        let first_heard = heard_at + latency as f64 / self.sample_rate as f64;
        let origin = self.playhead_step - first_heard * rate;
        self.telemetry.heard_origin_bits.store(origin.to_bits(), Ordering::Relaxed);
        self.telemetry.heard_rate_bits.store(rate.to_bits(), Ordering::Relaxed);
        self.telemetry.loop_steps.store(self.loop_len() as u32, Ordering::Relaxed);
        let mut done = 0;
        while done < frames {
            let n = self.advance_recording(frames - done);
            self.render_block(n);
            self.out_left[done..done + n].copy_from_slice(&self.mix_left[..n]);
            self.out_right[done..done + n].copy_from_slice(&self.mix_right[..n]);
            done += n;
        }
    }

    /// Moves the recording on by up to `most` frames, and returns how many can be rendered in one
    /// go: the song starts, and a loop goes back, on the exact sample.
    fn advance_recording(&mut self, most: usize) -> usize {
        let Some(run) = &mut self.record else { return most };
        let beat = run.beat;
        if run.frame < run.count_in {
            let n = most.min((run.count_in - run.frame) as usize);
            // Clicks on the beats, counted back from where the song starts.
            let left = (run.count_in - run.frame) as f64 / beat;
            let next = (left + 0.5 / beat).floor();
            let offset = ((left - next) * beat).round().max(0.0) as u64;
            if next >= 1.0 && offset < n as u64 {
                let accent = next as u64 % run.beats_per_bar == 0;
                let wait = offset as u32;
                self.click(wait, accent);
            }
            self.telemetry.count_in_bits.store((left as f32).to_bits(), Ordering::Relaxed);
            if let Some(run) = &mut self.record {
                run.frame += n as u64;
            }
            return n;
        }
        if run.frame == run.count_in {
            self.telemetry.record_phase.store(2, Ordering::Relaxed);
            self.telemetry.count_in_bits.store(0, Ordering::Relaxed);
        }
        let sung = run.frame - run.count_in;
        let mut n = most;
        let mut back_to = None;
        if let Some(len) = run.loop_frames {
            if sung >= ((run.rounds + 1) as f64 * len).round() as u64 {
                run.rounds += 1;
                back_to = Some(run.start);
            }
            let end = ((run.rounds + 1) as f64 * len).round() as u64;
            n = n.min((end - sung).max(1) as usize);
        }
        run.frame += n as u64;
        if let Some(step) = back_to {
            self.playhead_step = step;
            self.release_all();
            self.resume_notes = Some(f64::INFINITY);
            self.seek_song();
        }
        n
    }

    /// The count-in is running: the song waits.
    fn counting_in(&self) -> bool {
        self.telemetry.record_phase.load(Ordering::Relaxed) == 1
    }

    /// Queues a metronome click, held back like the rest of the output.
    fn click(&mut self, offset: u32, accent: bool) {
        let wait = offset + self.latency() as u32;
        self.clicks.push((wait, accent));
    }

    /// Starts the notes that are already under way at the playhead, such as an audio clip the
    /// user clicked into the middle of. Their note-ons are behind the song cursor.
    /// Only those that began before the step `before` count.
    fn resume_held_notes(&mut self, before: f64) {
        let at = self.playhead_step;
        let map = &self.song.tempo;
        for ch in &mut self.channels {
            let Some(list) = self.song.events.get(&ch.channel_id) else { continue };
            let mut held: [Option<crate::render::NoteEvent>; 128] = [None; 128];
            for ev in list.iter().take_while(|e| e.step < at || (e.step == at && !e.on)) {
                if !ev.on || ev.step < before {
                    held[(ev.note & 127) as usize] = ev.on.then_some(*ev);
                }
            }
            for (note, started) in held.iter().enumerate() {
                let Some(ev) = *started else { continue };
                let region = ev.region_secs(map);
                for (id, value) in ev.note_params(map) {
                    ch.plugin.set_param(id, value);
                }
                if ch.plugin.resume_note(note as u8, ev.velocity, map.between(ev.step, at), region) {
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
                    if let Some(ins) = self.strips.get_mut((insert as usize).wrapping_sub(1)) {
                        ins.volume = v.clamp(0.0, 1.5);
                    }
                }
                AutomationTarget::InsertPan { insert } => {
                    if let Some(ins) = self.strips.get_mut((insert as usize).wrapping_sub(1)) {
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

    /// The part of the song that repeats, as far as there is a song.
    fn repeated(&self) -> Option<(f64, f64)> {
        let (from, to) = self.song_loop?;
        let to = to.min(self.song.length_steps);
        (to - from >= 1.0).then_some((from, to))
    }

    /// Queues this block's notes from the arrangement, going back at the end of the song or of the
    /// part that repeats.
    fn schedule_song(&mut self, frames: usize) {
        // Singing past the end of the song is fine.
        let (back_to, song_len) = match self.repeated() {
            _ if self.record.is_some() => (0.0, f64::INFINITY),
            // Started after the part, the song runs to its end first.
            Some((from, to)) if self.playhead_step < to => (from, to),
            Some((from, _)) => (from, self.song.length_steps),
            None => (0.0, self.song.length_steps),
        };
        if song_len <= 0.0 || frames == 0 {
            return;
        }
        let block_start = self.playhead_step.min(song_len);
        let map = &self.song.tempo;
        let rate = self.sample_rate as f64;
        let start_secs = map.secs(block_start);
        let block_end = map.step(start_secs + frames as f64 / rate);
        let wraps = block_end >= song_len;
        // The first pass goes to the end, the second one on from where it goes back to.
        let to_wrap = if wraps { map.secs(song_len) - start_secs } else { 0.0 };
        let past_wrap = if wraps { map.step(map.secs(back_to) + frames as f64 / rate - to_wrap).min(song_len) } else { 0.0 };
        let first_end = block_end.min(song_len);
        let wrap_frame = ((to_wrap * rate) as usize).min(frames - 1);
        let last = frames - 1;
        // Adding up blocks leaves the playhead a hair off. Whatever is less than half a sample
        // away from the end belongs to the next block, so nothing plays early or twice.
        let hair = 0.5 / rate;

        let queue = |list: &[crate::render::NoteEvent],
                     cursor: &mut usize,
                     from: f64,
                     to: f64,
                     base_frame: usize,
                     out: &mut Vec<DspfEvent>| {
            let (from, to) = (map.secs(from), map.secs(to));
            while *cursor < list.len() {
                let ev = list[*cursor];
                let at = map.secs(ev.step);
                if at >= to - hair {
                    break;
                }
                *cursor += 1;
                if at < from - hair {
                    continue;
                }
                let offset = (base_frame + ((at - from) * rate).round() as usize).min(last) as u32;
                ev.push_to(out, offset, map);
            }
        };

        for ch in &mut self.channels {
            if let Some(list) = self.song.events.get(&ch.channel_id) {
                queue(list, &mut ch.song_cursor, block_start, first_end, 0, &mut ch.events);
                if wraps {
                    ch.events.push(DspfEvent::all_notes_off(wrap_frame as u32));
                    ch.song_cursor = SongSchedule::first_at(list, back_to);
                    queue(list, &mut ch.song_cursor, back_to, past_wrap, wrap_frame, &mut ch.events);
                }
            } else if wraps {
                ch.events.push(DspfEvent::all_notes_off(wrap_frame as u32));
            }
            ch.events.sort_by_key(|e| e.sample_offset);
        }

        if self.metronome_enabled {
            // Blocks are far shorter than a beat.
            let (beat, bar) = self.song.beats.next_beat(map.step(start_secs - hair).max(0.0));
            let at = map.secs(beat);
            if at < map.secs(first_end) - hair {
                let offset = ((at - start_secs) * rate).round().max(0.0) as usize;
                self.click(offset.min(last) as u32, bar);
            }
        }

        if wraps && back_to > 0.0 {
            // Recordings that are under way there are heard from their middle.
            self.resume_notes = Some(back_to);
        }
        self.playhead_step = if wraps { past_wrap } else { block_end };
        self.telemetry
            .playhead_step_bits
            .store((self.playhead_step as f32).to_bits(), Ordering::Relaxed);
    }

    fn render_block(&mut self, frames: usize) {
        if self.mix_left.len() < frames {
            self.mix_left.resize(frames, 0.0);
            self.mix_right.resize(frames, 0.0);
            self.ch_left.resize(frames, 0.0);
            self.ch_right.resize(frames, 0.0);
        }

        self.mix_left[..frames].fill(0.0);
        self.mix_right[..frames].fill(0.0);

        for ch in &mut self.channels {
            ch.events.clear();
            ch.events.append(&mut ch.pending_preview);
        }

        let loop_steps_usize = self.loop_len();
        let num_steps = loop_steps_usize as f64;
        let steps_per_sample = (self.bpm as f64 / 60.0) * 4.0 / self.sample_rate as f64;

        if self.is_playing && self.counting_in() {
            // Only clicks.
        } else if self.is_playing && self.song_mode {
            if let Some(before) = self.resume_notes.take() {
                self.resume_held_notes(before);
            }
            self.apply_automation();
            self.schedule_song(frames);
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
                        self.click(offset, beat_step % 16 == 0);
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
        self.buses.begin(frames);
        let host_info = DspfHostInfo {
            sample_rate: self.sample_rate,
            bpm: self.bpm_now(),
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
                Some(b) => self.buses.insert(b, frames),
                None => (&mut self.mix_left[..frames], &mut self.mix_right[..frames]),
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

        // The singer, through the effects of the track being recorded. As loud as the take will
        // be when it plays back from a channel in the middle.
        const SINGER: f32 = 0.85 * std::f32::consts::FRAC_1_SQRT_2;
        if self.monitor_mode == Monitor::Effects {
            if let Some(feed) = &mut self.monitor {
                let (l, r) = match self.monitor_insert {
                    Some(b) => self.buses.insert(b, frames),
                    None => (&mut self.mix_left[..frames], &mut self.mix_right[..frames]),
                };
                feed.add_to(l, r, self.sample_rate, SINGER);
            }
        }

        // Inserts, groups, sends and the master's effects.
        let spectrum_bus = self.telemetry.spectrum_bus.load(Ordering::Relaxed) as usize;
        let watched = spectrum_bus.checked_sub(1).filter(|b| *b < MIXER_INSERTS);
        self.buses.mix(
            &self.routing,
            &self.strips,
            &mut self.insert_fx,
            &mut self.master_fx,
            (&mut self.mix_left[..frames], &mut self.mix_right[..frames]),
            watched,
            &host_info,
        );
        for (stored, peak) in self.telemetry.insert_peaks.iter().zip(&self.buses.peaks) {
            stored.store(peak.to_bits(), Ordering::Relaxed);
        }
        for (bus, chain) in std::iter::once(&self.master_fx).chain(&self.insert_fx).enumerate() {
            for (s, fx) in chain.iter().enumerate() {
                if let Some(fx) = fx.as_ref().filter(|fx| fx.enabled) {
                    self.telemetry.store_meters(bus, s, fx.plugin.meters());
                }
            }
        }
        if watched.is_some() {
            self.feed_spectrum_insert(frames);
        } else {
            self.feed_spectrum_master(frames);
        }

        if self.monitor_mode == Monitor::Direct {
            if let Some(feed) = &mut self.monitor {
                feed.add_to(&mut self.mix_left[..frames], &mut self.mix_right[..frames], self.sample_rate, SINGER);
            }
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
            if let Some(due) = self.clicks.iter().position(|c| c.0 as usize == i) {
                let (_, accent) = self.clicks.swap_remove(due);
                self.metronome.trigger(accent);
            }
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
        for click in &mut self.clicks {
            click.0 = click.0.saturating_sub(frames as u32);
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

    /// The insert whose spectrum is on screen, as the mixer last heard it.
    fn feed_spectrum_insert(&mut self, frames: usize) {
        for i in 0..frames {
            let [l, r] = &self.buses.watched;
            let mono = 0.5 * (l[i] + r[i]);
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
    input: Option<AudioInput>,
    recording: Option<ActiveTake>,
    /// Routings the audio thread may still be using.
    routings: Vec<Arc<Routing>>,
    /// The audio thread stopped taking commands.
    stalled: bool,
}

/// A take in progress.
struct ActiveTake {
    writer: TakeWriter,
    path: PathBuf,
    count_in_beats: u32,
    loop_steps: Option<f64>,
    offset_ms: f64,
    beat_secs: f64,
    output_rate: f64,
    /// Times the transport was found standing still.
    stalled: u32,
}

/// What to record.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordRequest {
    /// The file to write. It must not exist yet.
    pub path: PathBuf,
    /// Song position in steps; `None` carries on from wherever the song is playing.
    pub from: Option<f64>,
    pub count_in_beats: u32,
    /// Record the same stretch again and again, this many steps long.
    pub loop_steps: Option<f64>,
    /// Moves the take earlier by this much, for a delay the system doesn't know about.
    pub offset_ms: f64,
    /// The beats that are counted in: how long one is, and how many there are in a bar.
    pub beat_secs: f64,
    pub beats_per_bar: u32,
}

/// Name of the system's default output device.
fn default_output_name(host: &cpal::Host) -> Option<String> {
    host.default_output_device().and_then(|d| d.name().ok())
}

/// How much later than cpal says a block is heard, in seconds. On Windows, cpal counts the free part
/// of the output's queue (one 10 ms period) instead of all that is played first: the full 22 ms.
/// `takes_line_up_on_a_real_sound_card` measures it. What the sound card adds on top differs from
/// one to the next; the timing test in the recording settings finds that out.
const OUTPUT_QUEUE: f64 = if cfg!(windows) { 0.012 } else { 0.0 };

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
        // The device's rate replaces this once a stream opens.
        let sample_rate = cpal::default_host()
            .default_output_device()
            .and_then(|d| d.default_output_config().ok())
            .map_or(44100, |c| c.sample_rate().0);
        let mut engine = Self::start_silent(initial_pattern, bpm, master_volume, sample_rate);
        engine.open_output();
        engine
    }

    /// An engine without an output.
    fn start_silent(initial_pattern: Pattern, bpm: f32, master_volume: f32, sample_rate: u32) -> Self {
        let (producer, consumer) = RingBuffer::<EngineCommand>::new(512);
        let (garbage_tx, garbage_rx) = RingBuffer::<Box<dyn PluginInstance>>::new(256);
        let garbage_rx: PluginGarbage = Arc::new(std::sync::Mutex::new(garbage_rx));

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
            min_loop: 0,
            song_mode: false,
            song: Arc::new(SongSchedule::default()),
            song_loop: None,
            resume_notes: None,
            channels: Vec::new(),
            commands: consumer,
            garbage: garbage_tx,
            telemetry: Arc::clone(&telemetry),
            ch_left: vec![0.0; 2048],
            ch_right: vec![0.0; 2048],
            mix_left: vec![0.0; 2048],
            mix_right: vec![0.0; 2048],
            strips: [Strip { volume: 1.0, pan: 0.0, muted: false, solo: false }; MIXER_INSERTS],
            routing: Arc::new(Routing::default()),
            buses: Buses::new(2048, true),
            insert_fx: (0..MIXER_INSERTS)
                .map(|_| (0..FX_SLOTS).map(|_| None).collect())
                .collect(),
            master_fx: (0..FX_SLOTS).map(|_| None).collect(),
            out_left: vec![0.0; 2048],
            out_right: vec![0.0; 2048],
            clicks: Vec::with_capacity(16),
            record: None,
            monitor: None,
            monitor_mode: Monitor::Off,
            monitor_insert: None,
            fft_ring: [0.0; FFT_SIZE],
            fft_pos: 0,
            fft_hop: 0,
            fft_re: [0.0; FFT_SIZE],
            fft_im: [0.0; FFT_SIZE],
            fft_smooth: [0.0; SPECTRUM_BINS],
            loudness: LoudnessMeter::new(sample_rate as f32),
        };

        Self {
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
            input: None,
            recording: None,
            routings: Vec::new(),
            stalled: false,
        }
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
        // A take can't go on at another rate.
        st.end_recording();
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

    /* ------------------------------------------------------------------ recording */

    /// Opens the input, or changes its settings. Returns the device's name.
    pub fn open_input(&mut self, config: InputConfig) -> Result<String, String> {
        if let Some(input) = self.input.as_mut().filter(|i| !i.failed()) {
            if input.update(&config) {
                return Ok(input.name.clone());
            }
        }
        if self.recording.is_some() {
            return Err("Stop recording before changing the input".into());
        }
        self.close_input();
        let (input, feed) = AudioInput::open(config, Arc::clone(&self.telemetry.input_level))?;
        let name = input.name.clone();
        self.input = Some(input);
        self.send(EngineCommand::SetMonitorFeed(Some(Box::new(feed))));
        Ok(name)
    }

    /// Lets go of the input, unless a take is running.
    pub fn close_input(&mut self) {
        if self.recording.is_none() && self.input.take().is_some() {
            self.send(EngineCommand::SetMonitorFeed(None));
            self.telemetry.input_level.store(0, Ordering::Relaxed);
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// The take can't go on: the input is gone, or the take is as long as it can be. Call it
    /// every half a second or so.
    pub fn recording_must_end(&mut self) -> Option<&'static str> {
        let take = self.recording.as_mut()?;
        take.stalled = if self.telemetry.record_phase() == RecordPhase::Off { take.stalled + 1 } else { 0 };
        if take.stalled >= 3 {
            return Some("The audio output changed, so the recording stopped. The take is on the playlist.");
        }
        if self.input.as_ref().is_none_or(AudioInput::failed) {
            return Some("The microphone was disconnected. What was recorded up to then is on the playlist.");
        }
        take.writer.is_full().then_some("A take can be ten minutes long. It is on the playlist.")
    }

    /// Starts the count-in and the recording. The input has to be open.
    pub fn start_recording(&mut self, request: RecordRequest) -> Result<(), String> {
        if self.recording.is_some() {
            return Err("A recording is already running".into());
        }
        if self.stream.is_none() {
            return Err("There is no audio output, so the song can't play along".into());
        }
        let input = self.input.as_mut().ok_or("No microphone is open")?;
        let (marks, output_marks) = RingBuffer::new(4_096);
        let writer = input.start_take(&request.path, output_marks)?;
        self.recording = Some(ActiveTake {
            writer,
            path: request.path,
            count_in_beats: request.count_in_beats,
            loop_steps: request.loop_steps,
            offset_ms: request.offset_ms,
            beat_secs: request.beat_secs,
            output_rate: self.sample_rate as f64,
            stalled: 0,
        });
        self.send(EngineCommand::StartRecording(RecordStart {
            from: request.from,
            count_in_beats: request.count_in_beats,
            beat_secs: request.beat_secs,
            beats_per_bar: request.beats_per_bar,
            loop_steps: request.loop_steps,
            marks,
        }));
        Ok(())
    }

    /// Stops, and works out where the take belongs.
    pub fn finish_recording(&mut self) -> Result<Take, String> {
        let take = self.recording.take().ok_or("Nothing is being recorded")?;
        let input = self.input.as_mut().ok_or("No microphone is open")?;
        let rate = input.sample_rate;
        let written = input.finish_take(take.writer);
        self.send(EngineCommand::StopRecording);
        let written = written?;
        let at = line_up(&written.input_marks, &written.output_marks, rate as f64, take.output_rate).unwrap_or(0.0);
        let count_in = take.count_in_beats as f64 * take.beat_secs;
        Ok(Take {
            path: take.path,
            sample_rate: rate,
            seconds: written.frames as f64 / rate as f64,
            start_seconds: at / rate as f64 + count_in + take.offset_ms / 1_000.0,
            start_step: self.telemetry.record_start_step() as f64,
            loop_steps: take.loop_steps,
        })
    }

    /// Reads a finished timing test: a recording of the count-in's clicks as the microphone heard
    /// them from the speakers. Returns how late they came, in milliseconds.
    pub fn read_timing_test(audio: &[f32], take: &Take, count_in: u32, clicks: u32, bpm: f64) -> Option<f64> {
        let beat = 60.0 / bpm;
        let first = take.start_seconds - count_in as f64 * beat;
        let expected: Vec<f64> = (0..clicks).map(|i| first + i as f64 * beat).collect();
        measure_clicks(audio, take.sample_rate as f64, &expected)
    }

    /// Removed plugins waiting to be dropped by the host.
    pub fn garbage(&self) -> PluginGarbage {
        Arc::clone(&self.garbage)
    }

    pub fn send(&mut self, mut cmd: EngineCommand) {
        if let EngineCommand::SetInsertMix { insert, .. } = &mut cmd {
            // Only the fader, pan and buttons are used. The rest would be freed on the audio thread.
            (insert.effects, insert.sends, insert.name) = (Vec::new(), Vec::new(), None);
        }
        if let EngineCommand::SetRouting(routing) = &cmd {
            // The audio thread must not be the last to let go of one: that would free memory there.
            self.routings.retain(|r| Arc::strong_count(r) > 1);
            self.routings.push(Arc::clone(routing));
        }
        // Without an output nothing takes the commands out, and a full queue would lose channels.
        if self.stream.is_none() {
            if self.producer.is_full() {
                self.apply_commands();
            }
            if self.producer.push(cmd).is_err() {
                log::error!("A command to the audio engine was lost: nothing takes them");
            }
            return;
        }
        // A big project sends more at once than fits. This isn't the audio thread, so it can wait.
        let give_up = Instant::now() + if self.stalled { Duration::ZERO } else { Duration::from_secs(1) };
        loop {
            match self.producer.push(cmd) {
                Ok(()) => {
                    self.stalled = false;
                    return;
                }
                Err(rtrb::PushError::Full(back)) if Instant::now() < give_up => {
                    cmd = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(_) => {
                    if !std::mem::replace(&mut self.stalled, true) {
                        log::error!("The audio engine doesn't answer; commands to it are lost");
                    }
                    return;
                }
            }
        }
    }

    /// Does what the audio thread does with waiting commands, while there is no output.
    fn apply_commands(&self) {
        let mut state = self.state.lock().unwrap_or_else(|broken| broken.into_inner());
        state.drain_commands();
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

    /// Renders one block into `out_left`/`out_right`; `None` (play silence) while the state
    /// is being handed between streams.
    fn render<'a>(
        state: &'a std::sync::Mutex<AudioState>,
        frames: usize,
        info: &cpal::OutputCallbackInfo,
    ) -> Option<std::sync::MutexGuard<'a, AudioState>> {
        let at = info.timestamp();
        let ahead = at.playback.duration_since(&at.callback).unwrap_or_default().as_secs_f64();
        let heard_at = clock() + ahead.min(1.0) + OUTPUT_QUEUE;
        let mut st = match state.try_lock() {
            Ok(st) => st,
            Err(std::sync::TryLockError::Poisoned(broken)) => broken.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        let started = Instant::now();
        // A panic would end the audio thread, and with it all sound until a restart.
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| st.render(frames, heard_at)));
        st.telemetry.block_done(frames, started.elapsed().as_secs_f32());
        done.is_ok().then_some(st)
    }

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            let state = Arc::clone(state);
            device.build_output_stream(
                &config,
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    let frames = data.len() / channels.max(1);
                    match render(&state, frames, info) {
                        Some(st) => write_interleaved_f32(data, channels, &st.out_left[..frames], &st.out_right[..frames]),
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
                move |data: &mut [i16], info: &cpal::OutputCallbackInfo| {
                    let frames = data.len() / channels.max(1);
                    let Some(st) = render(&state, frames, info) else {
                        data.fill(0);
                        return;
                    };
                    for i in 0..frames {
                        let l = (st.out_left[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        let r = (st.out_right[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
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
                move |data: &mut [u16], info: &cpal::OutputCallbackInfo| {
                    let frames = data.len() / channels.max(1);
                    let Some(st) = render(&state, frames, info) else {
                        data.fill(u16::MAX / 2);
                        return;
                    };
                    for i in 0..frames {
                        let l = ((st.out_left[i].clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        let r = ((st.out_right[i].clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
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
        let ev = |step, on| NoteEvent { step, on, note: 60, velocity: 0.9, region: None, tempo: None };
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
            min_loop: 0,
            song_mode: true,
            song: Arc::new(song),
            song_loop: None,
            resume_notes: None,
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
            strips: [Strip { volume: 1.0, pan: 0.0, muted: false, solo: false }; MIXER_INSERTS],
            routing: Arc::new(Routing::default()),
            buses: Buses::new(2048, true),
            insert_fx: (0..MIXER_INSERTS).map(|_| (0..FX_SLOTS).map(|_| None).collect()).collect(),
            master_fx: (0..FX_SLOTS).map(|_| None).collect(),
            out_left: vec![0.0; 2048],
            out_right: vec![0.0; 2048],
            clicks: Vec::with_capacity(16),
            record: None,
            monitor: None,
            monitor_mode: Monitor::Off,
            monitor_insert: None,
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
        st.render(256, 0.0);
    }

    #[test]
    fn no_command_is_lost_without_a_sound_card() {
        let mut engine = AudioEngine::start_silent(Pattern::new("test".to_string(), 16, &[]), 120.0, 1.0, 48_000);
        // More than the queue holds.
        for channel_id in 1..=1_500 {
            engine.send(EngineCommand::AddChannel(AudioChannelInit {
                channel_id,
                plugin: Box::new(Probe(Arc::default())),
                volume: 1.0,
                pan: 0.0,
                muted: false,
                solo: false,
                mixer_track: None,
            }));
        }
        engine.apply_commands();
        assert_eq!(engine.state.lock().unwrap().channels.len(), 1_500);
    }

    #[test]
    fn late_blocks_are_counted() {
        let t = AudioTelemetry::new(48_000);
        t.block_done(480, 0.005);
        assert!((t.load() - 0.5).abs() < 0.01);
        assert_eq!((t.late_blocks(), t.block_frames(), t.blocks()), (0, 480, 1));
        t.block_done(480, 0.02);
        assert!(t.load() > 1.9);
        assert_eq!(t.late_blocks(), 1);
        t.reset_late_blocks();
        assert_eq!(t.late_blocks(), 0);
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

    /// 120 BPM: 6000 samples a step.
    fn play_steps(st: &mut AudioState, tx: &mut Producer<EngineCommand>, steps: f64) {
        for _ in 0..(steps * 6000.0 / 256.0).round() as usize {
            run(st, tx, vec![]);
        }
    }

    #[test]
    fn a_part_of_the_song_repeats() {
        let (mut st, mut tx, log) = engine();
        run(&mut st, &mut tx, vec![EngineCommand::SetSongLoop(Some((32.0, 48.0))), EngineCommand::SetPosition(32.0), EngineCommand::SetPlaying(true)]);
        play_steps(&mut st, &mut tx, 15.0);
        assert!((st.playhead_step - 47.0).abs() < 0.1, "{}", st.playhead_step);
        play_steps(&mut st, &mut tx, 2.0);
        assert!((st.playhead_step - 33.0).abs() < 0.1, "{}", st.playhead_step);
        play_steps(&mut st, &mut tx, 32.0);
        assert!((st.playhead_step - 33.0).abs() < 0.1, "{}", st.playhead_step);
        // The note from step 16 is under way at 32: heard from there each time round.
        let resumed = log.lock().unwrap().resumed.clone();
        assert_eq!(resumed.len(), 4);
        assert!(resumed.iter().all(|(_, secs)| (secs - 2.0).abs() < 0.02), "{resumed:?}");

        run(&mut st, &mut tx, vec![EngineCommand::Stop]);
        assert_eq!(st.playhead_step, 32.0);
        run(&mut st, &mut tx, vec![EngineCommand::SetSongLoop(None), EngineCommand::SetPlaying(true)]);
        play_steps(&mut st, &mut tx, 20.0);
        assert!((st.playhead_step - 52.0).abs() < 0.1, "{}", st.playhead_step);
    }

    #[test]
    fn a_note_inside_the_repeated_part_is_not_resumed_on_top() {
        let (mut st, mut tx, log) = engine();
        run(&mut st, &mut tx, vec![EngineCommand::SetSongLoop(Some((16.0, 24.0))), EngineCommand::SetPosition(16.0), EngineCommand::SetPlaying(true)]);
        play_steps(&mut st, &mut tx, 20.0);
        assert!(log.lock().unwrap().resumed.is_empty());
    }

    #[test]
    fn a_part_past_the_end_of_the_song_is_ignored() {
        let (mut st, mut tx, _) = engine();
        run(&mut st, &mut tx, vec![EngineCommand::SetSongLoop(Some((160.0, 176.0))), EngineCommand::SetPosition(120.0), EngineCommand::SetPlaying(true)]);
        play_steps(&mut st, &mut tx, 12.0);
        assert!((st.playhead_step - 4.0).abs() < 0.1, "{}", st.playhead_step);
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

#[cfg(test)]
mod record_tests {
    use super::*;
    use crate::render::{NoteEvent, RenderChannel, RenderFxSlot, render_song_with_fx};

    /// Plays a single full-scale sample at every note-on.
    struct Blip;
    impl PluginInstance for Blip {
        fn reset(&mut self, _: f32) {}
        fn params(&self) -> &[dspf_host::ParamInfo] {
            &[]
        }
        fn get_param(&self, _: u32) -> f32 {
            0.0
        }
        fn set_param(&mut self, _: u32, _: f32) {}
        fn process(&mut self, l: &mut [f32], r: &mut [f32], events: &[DspfEvent], _: &DspfHostInfo) {
            for e in events.iter().filter(|e| matches!(e.kind, DspfEventKind::NoteOn { .. })) {
                l[e.sample_offset as usize] += 0.5;
                r[e.sample_offset as usize] += 0.5;
            }
        }
    }

    /// An effect that answers late, as pitch correction does.
    struct Late(usize, DelayLine);
    impl PluginInstance for Late {
        fn reset(&mut self, _: f32) {}
        fn params(&self) -> &[dspf_host::ParamInfo] {
            &[]
        }
        fn get_param(&self, _: u32) -> f32 {
            0.0
        }
        fn set_param(&mut self, _: u32, _: f32) {}
        fn latency(&self) -> u32 {
            self.0 as u32
        }
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &[DspfEvent], _: &DspfHostInfo) {
            self.1.process(l, r, self.0);
        }
    }
    fn late(samples: usize) -> Box<dyn PluginInstance> {
        Box::new(Late(samples, DelayLine::default()))
    }

    const SR: f32 = 48_000.0;
    /// 120 BPM: a step is 6 000 samples.
    const STEP: usize = 6_000;

    /// Two channels that play on the first beat of every bar: one straight to the master, one
    /// through mixer track 1. No device.
    fn engine(bars: usize) -> (AudioEngine, Arc<std::sync::Mutex<AudioState>>) {
        let mut engine = AudioEngine::start_silent(Pattern::new("p", 16, &[1, 2]), 120.0, 1.0, SR as u32);
        let list: Vec<NoteEvent> = (0..bars)
            .flat_map(|b| {
                let at = |step, on| NoteEvent { step, on, note: 60, velocity: 1.0, region: None, tempo: None };
                [at(b as f64 * 16.0, true), at(b as f64 * 16.0 + 4.0, false)]
            })
            .collect();
        let mut song = SongSchedule { length_steps: bars as f64 * 16.0, ..Default::default() };
        song.events.insert(1, list.clone());
        song.events.insert(2, list);
        for (id, track) in [(1, None), (2, Some(1))] {
            engine.send(EngineCommand::AddChannel(AudioChannelInit {
                channel_id: id,
                plugin: Box::new(Blip),
                volume: 1.0,
                pan: 0.0,
                muted: false,
                solo: false,
                mixer_track: track,
            }));
        }
        engine.send(EngineCommand::UpdateSong(Arc::new(song)));
        engine.send(EngineCommand::SetSongMode(true));
        let state = Arc::clone(&engine.state);
        (engine, state)
    }

    fn play(state: &std::sync::Mutex<AudioState>, samples: usize) -> Vec<f32> {
        let mut st = state.lock().unwrap();
        let mut out = Vec::new();
        while out.len() < samples {
            st.render(480, 0.0);
            out.extend_from_slice(&st.out_left[..480]);
        }
        out
    }

    fn peaks(x: &[f32], over: f32) -> Vec<usize> {
        (0..x.len()).filter(|i| x[*i].abs() > over).collect()
    }

    fn start(from: Option<f64>, count_in_beats: u32, loop_steps: Option<f64>) -> (EngineCommand, Consumer<Mark>) {
        let (marks, rx) = RingBuffer::new(4_096);
        (EngineCommand::StartRecording(RecordStart { from, count_in_beats, beat_secs: 0.5, beats_per_bar: 4, loop_steps, marks }), rx)
    }

    /// Bars at 120, 60 and 240 BPM, which take 96 000, 192 000 and 48 000 samples.
    fn three_tempos() -> crate::model::Project {
        let at = |bar, bpm| crate::tempo::TimeChange { id: 1, bar, bpm: Some(bpm), signature: None };
        let mut p = crate::model::Project::blank();
        p.bpm = 120.0;
        p.time_changes = vec![at(1.0, 60.0), at(2.0, 240.0)];
        p
    }

    fn change_song(engine: &mut AudioEngine, state: &std::sync::Mutex<AudioState>, p: &crate::model::Project) {
        state.lock().unwrap().drain_commands();
        let mut song = (*state.lock().unwrap().song).clone();
        (song.tempo, song.beats) = (p.tempo_map(), crate::tempo::BeatGrid::new(p));
        engine.send(EngineCommand::UpdateSong(Arc::new(song)));
    }

    #[test]
    fn the_song_plays_at_every_tempo_it_has_and_starts_over() {
        let (mut engine, state) = engine(3);
        change_song(&mut engine, &state, &three_tempos());
        engine.send(EngineCommand::SetPlaying(true));
        let out = play(&state, 440_000);
        let found = peaks(&out, 0.4);
        // Steps are added up in blocks, so a note may be a sample off.
        let want = [0usize, 96_000, 288_000, 336_000, 432_000];
        assert_eq!(found.len(), want.len(), "{found:?}");
        assert!(found.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1), "{found:?}");
        // From the middle of a slow bar.
        engine.send(EngineCommand::SetPosition(24.0));
        assert!(peaks(&play(&state, 100_000), 0.4)[0].abs_diff(96_000) <= 1);
    }

    #[test]
    fn clicks_and_loops_follow_tempo_and_signature() {
        let (mut engine, state) = engine(0);
        let mut p = three_tempos();
        // 6/8: clicks on eighths, 12 000 samples each at 120 BPM.
        p.time_changes.push(crate::tempo::TimeChange { id: 9, bar: 0.0, bpm: None, signature: Some(crate::tempo::Signature { beats: 6, unit: 8 }) });
        change_song(&mut engine, &state, &p);
        engine.send(EngineCommand::SetMetronome(true));
        engine.send(start(Some(0.0), 0, None).0);
        let out = play(&state, 60_000);
        for beat in 0..5 {
            let at = beat * 12_000;
            assert!(!peaks(&out[at..at + 200], 0.01).is_empty(), "no click on beat {beat}");
            assert!(peaks(&out[at + 6_000..at + 11_990], 0.01).is_empty(), "a click after beat {beat}");
        }
        engine.send(EngineCommand::StopRecording);
        // A round over bars two and three is 240 000 samples long.
        engine.send(EngineCommand::SetMetronome(false));
        engine.send(start(Some(16.0), 0, Some(32.0)).0);
        play(&state, 240_000 + 480);
        let step = engine.telemetry().playhead_step();
        assert!((step - 16.04).abs() < 0.01, "at {step}");
    }

    #[test]
    fn a_played_note_gets_the_step_that_is_heard() {
        let (mut engine, state) = engine(1);
        engine.send(EngineCommand::SetSongMode(false));
        engine.send(EngineCommand::SetFxSlot { bus: 0, slot: 0, plugin: Some(late(STEP)), enabled: true, mix: 1.0 });
        engine.send(EngineCommand::SetPlaying(true));
        // 120 BPM: 8 steps a second. The first sample leaves at 10 s, and one step later the effect.
        state.lock().unwrap().render(480, 10.0);
        let near = |at: f64, step: f64| {
            let got = engine.telemetry().heard_step_at(at);
            assert!((got - step).abs() < 1e-6, "{got} instead of {step}");
        };
        near(10.125, 0.0);
        near(10.625, 4.0);
        near(12.125, 0.0);
        near(10.0, 15.0);
    }

    #[test]
    fn a_short_pattern_can_loop_over_more_bars() {
        let (mut engine, state) = engine(1);
        engine.send(EngineCommand::SetSongMode(false));
        engine.send(EngineCommand::SetMinLoop(32));
        engine.send(EngineCommand::SetPlaying(true));
        play(&state, STEP * 20);
        assert!((engine.telemetry().playhead_step() - 20.0).abs() < 0.1);
        engine.send(EngineCommand::SetMinLoop(0));
        play(&state, STEP);
        assert!((engine.telemetry().playhead_step() - 5.0).abs() < 0.2);
    }

    #[test]
    fn a_late_effect_doesnt_pull_the_song_apart() {
        let (mut engine, state) = engine(4);
        engine.send(EngineCommand::SetFxSlot { bus: 1, slot: 0, plugin: Some(late(1_000)), enabled: true, mix: 1.0 });
        engine.send(EngineCommand::SetFxSlot { bus: 0, slot: 0, plugin: Some(late(300)), enabled: true, mix: 0.5 });
        engine.send(EngineCommand::SetPlaying(true));
        let out = play(&state, STEP * 40);
        // Both channels arrive on the same sample, and the half-dry master effect doesn't smear.
        assert_eq!(peaks(&out, 0.01), vec![1_300, STEP * 16 + 1_300, STEP * 32 + 1_300]);
        assert!((out[1_300] - 0.5f32 * 2.0 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
        assert_eq!(engine.telemetry().latency_samples(), 1_300);
    }

    #[test]
    fn an_export_starts_on_the_first_sample_whatever_the_effects() {
        let mut project = crate::model::Project::blank();
        project.master_volume = 1.0;
        project.normalize();
        let id = project.alloc_channel_id();
        let mut channel = crate::model::Project::starter().channels.remove(0);
        (channel.id, channel.volume, channel.mixer_track) = (id, 1.0, Some(1));
        project.channels.push(channel);
        project.patterns[0].ensure_track(id).steps[0].active = true;
        project.arrangement.push(crate::model::ArrangementClip {
            id: 1,
            track: 0,
            bar: 0.0,
            pattern: 0,
            length_bars: 2.0,
            muted: false,
            offset_bars: 0.0,
            fade_in_bars: 0.0,
            fade_out_bars: 0.0,
        });
        let render = |fx: usize| {
            let mut channels = [RenderChannel { channel_id: id, plugin: Box::new(Blip) }];
            let mut inserts: Vec<Vec<RenderFxSlot>> = (0..MIXER_INSERTS).map(|_| Vec::new()).collect();
            if fx > 0 {
                inserts[0].push(RenderFxSlot::new(0, late(fx), 1.0));
            }
            render_song_with_fx(&project, &mut channels, &mut inserts, &mut [], SR, |_| true).unwrap()
        };
        let (plain, compensated) = (render(0), render(1_234));
        assert_eq!(peaks(&plain.left, 0.01), vec![0, STEP * 16]);
        assert_eq!(plain.left, compensated.left);
    }

    #[test]
    fn the_song_starts_exactly_after_the_count_in() {
        let (mut engine, state) = engine(4);
        let (cmd, mut marks) = start(Some(16.0), 4, None);
        engine.send(cmd);
        let out = play(&state, STEP * 4 * 8);
        let beat = STEP * 4;
        // Four clicks, the first one higher, then the note at bar 2.
        for b in 0..4 {
            assert!(out[b * beat..b * beat + 200].iter().any(|x| x.abs() > 0.1), "no click on beat {b}");
            assert!(out[b * beat + 9_600..(b + 1) * beat].iter().all(|x| x.abs() < 0.001));
        }
        assert_eq!(peaks(&out, 0.6)[0], beat * 4);
        assert_eq!(engine.telemetry().record_phase(), RecordPhase::Recording);
        assert_eq!(engine.telemetry().record_start_step(), 16.0);
        assert_eq!(marks.pop().unwrap().frame, 0);
        assert_eq!(marks.pop().unwrap().frame, 480);

        // Afterwards the playhead is back at the start, ready to listen.
        engine.send(EngineCommand::StopRecording);
        play(&state, 480);
        assert_eq!(engine.telemetry().playhead_step(), 16.0);
        assert!(!engine.telemetry().is_playing());
        assert_eq!(engine.telemetry().record_phase(), RecordPhase::Off);
    }

    #[test]
    fn a_loop_goes_back_on_the_exact_sample() {
        let (mut engine, state) = engine(4);
        engine.send(start(Some(0.0), 0, Some(16.0)).0);
        let out = play(&state, STEP * 16 * 3 + 480);
        assert_eq!(peaks(&out, 0.6), vec![0, STEP * 16, STEP * 32, STEP * 48]);
    }

    #[test]
    fn recording_goes_on_past_the_end_and_in_an_empty_song() {
        let (mut engine, state) = engine(1);
        engine.send(start(Some(0.0), 0, None).0);
        let out = play(&state, STEP * 40);
        assert_eq!(peaks(&out, 0.6), vec![0], "the song must not start over");
        assert!((engine.telemetry().playhead_step() - 40.0).abs() < 0.01);

        let (mut engine, state) = super::record_tests::engine(0);
        engine.send(start(None, 4, None).0);
        play(&state, STEP * 32);
        assert!((engine.telemetry().playhead_step() - 16.0).abs() < 0.01);
    }

    #[test]
    fn nothing_moves_the_song_while_recording() {
        let (mut engine, state) = engine(4);
        engine.send(start(Some(0.0), 0, None).0);
        play(&state, STEP * 4);
        engine.send(EngineCommand::SetPosition(50.0));
        engine.send(EngineCommand::SetBpm(200.0));
        engine.send(EngineCommand::SetSongMode(false));
        play(&state, STEP * 4);
        assert!((engine.telemetry().playhead_step() - 8.0).abs() < 0.01);
    }

    #[test]
    fn metronome_clicks_fall_on_the_beat_inside_a_block() {
        let (mut engine, state) = engine(2);
        engine.send(EngineCommand::SetMetronome(true));
        engine.send(EngineCommand::SetPosition(1.0));
        engine.send(EngineCommand::SetPlaying(true));
        let out = play(&state, STEP * 4);
        // Beat 2 is three steps away, and the first sample of a sine is zero.
        let first = peaks(&out, 0.001)[0];
        assert!((STEP * 3..STEP * 3 + 3).contains(&first), "clicked at {first}");
    }
    /// Plays clicks on a real output and records them back digitally, to check the alignment of
    /// takes on this computer. Name a quiet output to keep the room silent:
    /// `GHOSTNOTE_TEST_OUTPUT="Steam Streaming Speakers" cargo test -p engine --lib -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a sound card, and makes noise on it"]
    fn takes_line_up_on_a_real_sound_card() {
        const CLICKS: u32 = 8;
        const BPM: f64 = 240.0;
        let wanted = std::env::var("GHOSTNOTE_TEST_OUTPUT").unwrap_or_default();
        let name = output_device_names().into_iter().find(|n| n.contains(&wanted)).expect("no such output");
        let mut engine = AudioEngine::start_silent(Pattern::new("p", 16, &[]), BPM as f32, 1.0, SR as u32);
        engine.set_output_device(Some(name.clone())).unwrap();
        let path = std::env::temp_dir().join(format!("ghostnote-loopback-{}.wav", std::process::id()));
        // An output that was asleep swallows the first sounds.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let mut late = Vec::new();
        for _ in 0..4 {
            let device = cpal::default_host().output_devices().unwrap().find(|d| d.name().is_ok_and(|n| n == name)).unwrap();
            let level = Arc::clone(&engine.telemetry.input_level);
            let config = InputConfig { device: None, source: crate::record::InputSource::Auto, gain: 1.0 };
            let (input, feed) = AudioInput::open_device(&device, config, level).unwrap();
            engine.input = Some(input);
            engine.send(EngineCommand::SetMonitorFeed(Some(Box::new(feed))));
            engine
                .start_recording(RecordRequest {
                    path: path.clone(),
                    from: Some(0.0),
                    count_in_beats: CLICKS + 4,
                    loop_steps: None,
                    offset_ms: 0.0,
                    beat_secs: 60.0 / BPM,
                    beats_per_bar: 4,
                })
                .unwrap();
            std::thread::sleep(std::time::Duration::from_secs_f64((CLICKS as f64 + 0.7) * 60.0 / BPM));
            let take = engine.finish_recording().unwrap();
            let bytes = std::fs::read(&path).unwrap();
            // The first channel of the samples at the end of the file.
            let channels = bytes[22] as usize;
            let frames = (take.seconds * take.sample_rate as f64).round() as usize;
            let audio: Vec<f32> = bytes[bytes.len() - frames * channels * 4..]
                .chunks_exact(channels * 4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            let _ = std::fs::remove_file(&path);
            let ms = AudioEngine::read_timing_test(&audio, &take, CLICKS + 4, CLICKS, BPM);
            println!("{name}: {ms:?} ms late, {:.3} s recorded, starts at {:.4} s", take.seconds, take.start_seconds);
            late.push(ms.expect("the clicks were not heard"));
            engine.close_input();
        }
        let spread = late.iter().fold(f64::MIN, |a, b| a.max(*b)) - late.iter().fold(f64::MAX, |a, b| a.min(*b));
        assert!(spread < 3.0, "takes drift apart by {spread:.1} ms");
        assert!(late.iter().all(|ms| ms.abs() < 5.0), "takes are off by {late:?} ms");
    }
}

#[cfg(test)]
#[path = "mix_tests.rs"]
mod mix_tests;
