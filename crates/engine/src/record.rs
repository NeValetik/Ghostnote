//! Recording from an audio input: opening it, hearing yourself, writing the take and working out
//! where on the playlist it belongs.
//!
//! The input and the output run on their own clocks and with their own delays. Both report when
//! each block was heard by the microphone or by the singer, so the take is lined up from those
//! times ([`line_up`]) instead of from a guessed latency.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::tempo::TempoMap;

/// Longest take, in seconds. The sampler that plays it back holds ten minutes.
pub const MAX_TAKE_SECONDS: u32 = 590;

/// Seconds on a clock shared by every stream.
pub(crate) fn clock() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputDevice {
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
}

/// Microphones, line inputs and audio interfaces the system offers.
pub fn input_devices() -> Vec<InputDevice> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.name().ok());
    let Ok(devices) = host.input_devices() else { return Vec::new() };
    let mut out: Vec<InputDevice> = devices
        .filter_map(|d| {
            let name = d.name().ok()?;
            let config = d.default_input_config().ok()?;
            Some(InputDevice {
                is_default: Some(&name) == default.as_ref(),
                name,
                channels: config.channels(),
                sample_rate: config.sample_rate().0,
            })
        })
        .collect();
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// Which of the device's channels are recorded (counted from 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputSource {
    /// One voice from whichever channels carry a signal.
    #[default]
    Auto,
    Mono(u16),
    /// A channel and the one after it, as left and right.
    Stereo(u16),
}

/// Whether the singer hears themselves through Ghostnote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Monitor {
    #[default]
    Off,
    /// Straight to the output, as fast as possible.
    Direct,
    /// Through the effects of the mixer track.
    Effects,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputConfig {
    /// By name; `None` is the system's default input.
    pub device: Option<String>,
    pub source: InputSource,
    /// Volume of the recording, 1 = as it comes in.
    pub gain: f32,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self { device: None, source: InputSource::Auto, gain: 1.0 }
    }
}

/// When a certain frame of a stream was (or will be) heard, on [`clock`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mark {
    pub frame: u64,
    pub time: f64,
}

/// What the input callback and everyone else share.
struct Shared {
    gain: AtomicU32,
    recording: AtomicBool,
    monitoring: AtomicBool,
    failed: AtomicBool,
    /// Frames the device delivers at once.
    chunk: AtomicU32,
}

type Frame = [f32; 2];

/// An open input.
pub(crate) struct AudioInput {
    _stream: cpal::Stream,
    shared: Arc<Shared>,
    pub config: InputConfig,
    pub name: String,
    pub sample_rate: u32,
    /// Where recorded audio comes out, while no take is using it.
    take: Option<(Consumer<Frame>, Consumer<Mark>)>,
}

impl AudioInput {
    /// Opens the input. The level of what comes in is kept in `level` (as `f32` bits). The second
    /// value goes to the audio thread, for hearing yourself.
    pub fn open(config: InputConfig, level: Arc<AtomicU32>) -> Result<(Self, MonitorFeed), String> {
        let host = cpal::default_host();
        let device = match &config.device {
            Some(name) => host
                .input_devices()
                .map_err(|e| e.to_string())?
                .find(|d| d.name().is_ok_and(|n| &n == name))
                .ok_or_else(|| format!("\"{name}\" is not connected"))?,
            None => host.default_input_device().ok_or("No microphone was found. Connect one and try again.")?,
        };
        Self::open_device(&device, config, level)
    }

    pub(crate) fn open_device(device: &cpal::Device, config: InputConfig, level: Arc<AtomicU32>) -> Result<(Self, MonitorFeed), String> {
        let name = device.name().unwrap_or_else(|_| "Input".into());
        let supported = match device.default_input_config() {
            Ok(c) => c,
            // An output can be listened to as well ("what you hear"); used for the timing test.
            Err(_) => device.default_output_config().map_err(|e| explain(&name, &e.to_string()))?,
        };
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let shared = Arc::new(Shared {
            gain: AtomicU32::new(config.gain.to_bits()),
            recording: AtomicBool::new(false),
            monitoring: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            chunk: AtomicU32::new(sample_rate / 100),
        });
        // Four seconds of room, in case the disk is slow.
        let (audio_tx, audio_rx) = RingBuffer::new(sample_rate as usize * 4);
        let (mark_tx, mark_rx) = RingBuffer::new(1_024);
        let (mon_tx, mon_rx) = RingBuffer::new(sample_rate as usize / 2);
        let callback = Capture {
            shared: Arc::clone(&shared),
            level,
            channels,
            picker: Picker::new(config.source, channels),
            audio: audio_tx,
            marks: mark_tx,
            monitor: mon_tx,
            frame: 0,
        };
        let stream_config: cpal::StreamConfig = supported.clone().into();
        use cpal::SampleFormat as F;
        let stream = match supported.sample_format() {
            F::F32 => build::<f32>(device, &stream_config, callback),
            F::I16 => build::<i16>(device, &stream_config, callback),
            F::U16 => build::<u16>(device, &stream_config, callback),
            F::I32 => build::<i32>(device, &stream_config, callback),
            F::I8 => build::<i8>(device, &stream_config, callback),
            F::U8 => build::<u8>(device, &stream_config, callback),
            F::F64 => build::<f64>(device, &stream_config, callback),
            other => return Err(format!("\"{name}\" sends audio in a format Ghostnote can't read ({other:?})")),
        }
        .map_err(|e| explain(&name, &e))?;
        stream.play().map_err(|e| explain(&name, &e.to_string()))?;
        let feed = MonitorFeed::new(mon_rx, Arc::clone(&shared), sample_rate);
        log::info!("Audio input: {name} at {sample_rate} Hz, {channels} channels");
        Ok((Self { _stream: stream, shared, config, name, sample_rate, take: Some((audio_rx, mark_rx)) }, feed))
    }

    /// Changes what can change without reopening. `false` if the input has to be reopened.
    pub fn update(&mut self, config: &InputConfig) -> bool {
        if self.config.device != config.device || self.config.source != config.source {
            return false;
        }
        self.shared.gain.store(config.gain.clamp(0.0, 16.0).to_bits(), Ordering::Relaxed);
        self.config.gain = config.gain;
        true
    }

    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

    pub fn is_stereo(&self) -> bool {
        matches!(self.config.source, InputSource::Stereo(_))
    }

    /// Starts writing what comes in to `path`.
    pub fn start_take(&mut self, path: &Path, output: Consumer<Mark>) -> Result<TakeWriter, String> {
        let (mut audio, mut marks) = self.take.take().ok_or("A recording is already running")?;
        while audio.pop().is_ok() {}
        while marks.pop().is_ok() {}
        let channels = if self.is_stereo() { 2 } else { 1 };
        let file = match WavWriter::create(path, channels, self.sample_rate) {
            Ok(f) => f,
            Err(e) => {
                self.take = Some((audio, marks));
                return Err(format!("Could not create {}: {e}", path.display()));
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let full = Arc::new(AtomicBool::new(false));
        let limit = self.sample_rate as u64 * MAX_TAKE_SECONDS as u64;
        self.shared.recording.store(true, Ordering::Release);
        let thread = {
            let (stop, full) = (Arc::clone(&stop), Arc::clone(&full));
            std::thread::Builder::new()
                .name("ghostnote-recorder".into())
                .spawn(move || write_take(file, audio, marks, output, &stop, &full, limit))
                .map_err(|e| e.to_string())?
        };
        Ok(TakeWriter { path: path.to_path_buf(), stop, full, thread })
    }

    /// Ends the take and gives back what was recorded.
    pub fn finish_take(&mut self, writer: TakeWriter) -> Result<WrittenTake, String> {
        self.shared.recording.store(false, Ordering::Release);
        writer.stop.store(true, Ordering::Release);
        let done = writer.thread.join().map_err(|_| "The recorder stopped unexpectedly".to_string())?;
        self.take = Some((done.audio, done.input));
        done.result.map_err(|e| format!("Could not write {}: {e}", writer.path.display()))?;
        Ok(WrittenTake { frames: done.frames, input_marks: done.input_marks, output_marks: done.output_marks })
    }
}

/// A reason a person can act on.
fn explain(name: &str, error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("0x80070005") || lower.contains("denied") {
        return "Windows doesn't let Ghostnote use the microphone. Open Settings > Privacy & security > Microphone and turn on \"Let desktop apps access your microphone\".".into();
    }
    if lower.contains("0x8889000a") || lower.contains("in use") {
        return format!("Another program is using \"{name}\" by itself. Close it and try again.");
    }
    format!("Could not open \"{name}\": {error}")
}

fn build<T>(device: &cpal::Device, config: &cpal::StreamConfig, mut capture: Capture) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let shared = Arc::clone(&capture.shared);
    device
        .build_input_stream(
            config,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let at = info.timestamp();
                let age = at.callback.duration_since(&at.capture).unwrap_or_default().as_secs_f64();
                capture.take_in(data.iter().map(|s| f32::from_sample_(*s)), data.len(), clock() - age.min(1.0));
            },
            move |err| {
                log::error!("Audio input error: {err}");
                shared.failed.store(true, Ordering::Relaxed);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Picks the recorded channels out of a frame.
struct Picker {
    source: InputSource,
    /// Slowly falling peak of every channel, to find those with a signal.
    levels: Vec<f32>,
    weights: Vec<f32>,
}

impl Picker {
    fn new(source: InputSource, channels: usize) -> Self {
        Self { source, levels: vec![0.0; channels], weights: vec![1.0 / channels.max(1) as f32; channels] }
    }

    fn pick(&self, frame: &[f32]) -> Frame {
        let at = |c: u16| frame.get(c as usize).or(frame.last()).copied().unwrap_or(0.0);
        match self.source {
            InputSource::Mono(c) => [at(c); 2],
            InputSource::Stereo(c) => [at(c), at(c + 1)],
            InputSource::Auto => [frame.iter().zip(&self.weights).map(|(x, w)| x * w).sum(); 2],
        }
    }

    fn listen(&mut self, frame: &[f32]) {
        for (level, x) in self.levels.iter_mut().zip(frame) {
            *level = x.abs().max(*level * 0.999_98);
        }
    }

    /// Leaves out channels where nothing is plugged in. Not while recording: the volume of a take
    /// must not jump.
    fn settle(&mut self) {
        let loudest = self.levels.iter().copied().fold(0.0, f32::max);
        if loudest < 0.003 {
            return;
        }
        let on = |l: f32| l > loudest * 0.03;
        let n = self.levels.iter().filter(|l| on(**l)).count().max(1) as f32;
        for (w, l) in self.weights.iter_mut().zip(&self.levels) {
            *w = if on(*l) { 1.0 / n } else { 0.0 };
        }
    }
}

/// The input callback's side.
struct Capture {
    shared: Arc<Shared>,
    level: Arc<AtomicU32>,
    channels: usize,
    picker: Picker,
    audio: Producer<Frame>,
    marks: Producer<Mark>,
    monitor: Producer<Frame>,
    /// Frames recorded in this take.
    frame: u64,
}

impl Capture {
    fn take_in(&mut self, data: impl Iterator<Item = f32>, len: usize, time: f64) {
        let gain = f32::from_bits(self.shared.gain.load(Ordering::Relaxed));
        let recording = self.shared.recording.load(Ordering::Acquire);
        let monitoring = self.shared.monitoring.load(Ordering::Relaxed);
        let frames = len / self.channels.max(1);
        self.shared.chunk.store(frames as u32, Ordering::Relaxed);
        if recording {
            let _ = self.marks.push(Mark { frame: self.frame, time });
        } else {
            self.frame = 0;
            self.picker.settle();
        }
        let mut peak = 0.0f32;
        let mut frame = [0.0f32; 64];
        let used = self.channels.min(frame.len());
        for (i, x) in data.enumerate() {
            let c = i % self.channels;
            if c < used {
                frame[c] = x;
            }
            if c + 1 != self.channels {
                continue;
            }
            self.picker.listen(&frame[..used]);
            let raw = self.picker.pick(&frame[..used]);
            let out = [raw[0] * gain, raw[1] * gain];
            peak = peak.max(out[0].abs()).max(out[1].abs());
            // The converter is at its limit: show it, whatever the volume is set to.
            if raw[0].abs().max(raw[1].abs()) >= 0.999 {
                peak = peak.max(1.0);
            }
            if recording {
                self.frame += self.audio.push(out).is_ok() as u64;
            }
            if monitoring {
                let _ = self.monitor.push(out);
            }
        }
        let before = f32::from_bits(self.level.load(Ordering::Relaxed));
        self.level.store(peak.max(before * 0.88).to_bits(), Ordering::Relaxed);
    }
}

/* ================================================================== hearing yourself */

/// The audio thread's side of the input: hands it out at the output's rate.
pub struct MonitorFeed {
    rx: Consumer<Frame>,
    shared: Arc<Shared>,
    rate: f64,
    /// The four frames around the read position.
    near: [Frame; 4],
    pos: f64,
    running: bool,
    /// How much more is waiting than should be, smoothed.
    excess: f64,
}

impl MonitorFeed {
    fn new(rx: Consumer<Frame>, shared: Arc<Shared>, sample_rate: u32) -> Self {
        Self { rx, shared, rate: sample_rate as f64, near: [[0.0; 2]; 4], pos: 0.0, running: false, excess: 0.0 }
    }

    pub(crate) fn listen(&mut self, on: bool) {
        self.shared.monitoring.store(on, Ordering::Relaxed);
        if !on {
            self.running = false;
        }
    }

    /// Adds the input to a block. The two devices never run at quite the same speed; the input is
    /// played a hair faster or slower to keep the wait short and even.
    pub(crate) fn add_to(&mut self, left: &mut [f32], right: &mut [f32], out_rate: f32, gain: f32) {
        let step = self.rate / out_rate as f64;
        let needed = (left.len() as f64 * step).ceil() as usize + 2;
        let wanted = needed + self.shared.chunk.load(Ordering::Relaxed) as usize;
        let mut waiting = self.rx.slots();
        if waiting > wanted * 3 {
            for _ in 0..waiting - wanted {
                let _ = self.rx.pop();
            }
            waiting = wanted;
            self.excess = 0.0;
        }
        if !self.running {
            if waiting < wanted {
                return;
            }
            self.running = true;
            self.excess = 0.0;
        }
        self.excess += (waiting as f64 - wanted as f64 - self.excess) * 0.02;
        let step = step * (1.0 + (self.excess / wanted as f64 * 0.02).clamp(-0.004, 0.004));
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.pos += step;
            while self.pos >= 1.0 {
                let Ok(next) = self.rx.pop() else {
                    // Ran dry: wait for a fresh supply instead of crackling.
                    self.running = false;
                    self.pos = 0.0;
                    self.near = [[0.0; 2]; 4];
                    return;
                };
                self.near = [self.near[1], self.near[2], self.near[3], next];
                self.pos -= 1.0;
            }
            let u = self.pos as f32;
            let at = |c: usize| {
                let [a, b, d, e] = [self.near[0][c], self.near[1][c], self.near[2][c], self.near[3][c]];
                b + 0.5 * u * (d - a + u * (2.0 * a - 5.0 * b + 4.0 * d - e + u * (3.0 * (b - d) + e - a)))
            };
            *l += at(0) * gain;
            *r += at(1) * gain;
        }
    }
}

/* ================================================================== the file */

/// A take being written.
pub(crate) struct TakeWriter {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    full: Arc<AtomicBool>,
    thread: JoinHandle<Finished>,
}

impl TakeWriter {
    /// The longest possible take is reached, or the disk is.
    pub fn is_full(&self) -> bool {
        self.full.load(Ordering::Relaxed)
    }
}

struct Finished {
    audio: Consumer<Frame>,
    input: Consumer<Mark>,
    input_marks: Vec<Mark>,
    output_marks: Vec<Mark>,
    frames: u64,
    result: io::Result<()>,
}

pub(crate) struct WrittenTake {
    pub frames: u64,
    pub input_marks: Vec<Mark>,
    pub output_marks: Vec<Mark>,
}

fn write_take(
    mut file: WavWriter,
    mut audio: Consumer<Frame>,
    mut input: Consumer<Mark>,
    mut output: Consumer<Mark>,
    stop: &AtomicBool,
    full: &AtomicBool,
    limit: u64,
) -> Finished {
    let (mut input_marks, mut output_marks) = (Vec::new(), Vec::new());
    let mut result = Ok(());
    loop {
        // Looked at first: whatever arrived before the stop is still written below.
        let last = stop.load(Ordering::Acquire);
        while let Ok(m) = input.pop() {
            input_marks.push(m);
        }
        while let Ok(m) = output.pop() {
            output_marks.push(m);
        }
        while let Ok(frame) = audio.pop() {
            if result.is_ok() && file.frames < limit {
                result = file.push(frame);
            }
        }
        if result.is_err() || file.frames >= limit {
            full.store(true, Ordering::Relaxed);
        }
        if last {
            break;
        }
        // A crash or a power cut leaves a file that opens, short by a few seconds at most.
        if result.is_ok() && file.frames - file.saved >= file.sample_rate as u64 * 3 {
            result = file.save();
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    if result.is_ok() {
        result = file.save();
    }
    Finished { audio, input, input_marks, output_marks, frames: file.frames, result }
}

/// Writes 32-bit float WAV, which can't clip whatever the input volume.
struct WavWriter {
    out: BufWriter<File>,
    channels: u16,
    sample_rate: u32,
    frames: u64,
    saved: u64,
}

impl WavWriter {
    fn create(path: &Path, channels: u16, sample_rate: u32) -> io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut w = Self { out: BufWriter::new(File::create_new(path)?), channels, sample_rate, frames: 0, saved: 0 };
        w.header()?;
        Ok(w)
    }

    fn header(&mut self) -> io::Result<()> {
        let frame = self.channels as u32 * 4;
        let data = (self.frames * frame as u64).min(u32::MAX as u64 - 64) as u32;
        let o = &mut self.out;
        o.write_all(b"RIFF")?;
        o.write_all(&(36 + data).to_le_bytes())?;
        o.write_all(b"WAVEfmt ")?;
        o.write_all(&16u32.to_le_bytes())?;
        o.write_all(&3u16.to_le_bytes())?;
        o.write_all(&self.channels.to_le_bytes())?;
        o.write_all(&self.sample_rate.to_le_bytes())?;
        o.write_all(&(self.sample_rate * frame).to_le_bytes())?;
        o.write_all(&(frame as u16).to_le_bytes())?;
        o.write_all(&32u16.to_le_bytes())?;
        o.write_all(b"data")?;
        o.write_all(&data.to_le_bytes())
    }

    fn push(&mut self, frame: Frame) -> io::Result<()> {
        for x in &frame[..self.channels as usize] {
            self.out.write_all(&x.to_le_bytes())?;
        }
        self.frames += 1;
        Ok(())
    }

    /// Makes the file complete up to here.
    fn save(&mut self) -> io::Result<()> {
        self.out.seek(SeekFrom::Start(0))?;
        self.header()?;
        self.out.seek(SeekFrom::End(0))?;
        self.out.flush()?;
        self.saved = self.frames;
        Ok(())
    }
}

/* ================================================================== lining up */

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

/// Where in the recorded file the output's frame 0 was heard, in frames.
///
/// Every mark gives its own estimate of when a stream started. Single marks are off by some
/// milliseconds, their median isn't. If the devices' clocks drift apart, the middle of the take
/// is what ends up exactly in time.
pub(crate) fn line_up(input: &[Mark], output: &[Mark], input_rate: f64, output_rate: f64) -> Option<f64> {
    let start = |marks: &[Mark], rate: f64| median(marks.iter().map(|m| m.time - m.frame as f64 / rate).collect());
    Some((start(output, output_rate)? - start(input, input_rate)?) * input_rate)
}

/// A finished recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub path: PathBuf,
    pub sample_rate: u32,
    /// Length of the file in seconds.
    pub seconds: f64,
    /// Where in the file the recording's first step was heard, in seconds. What comes before it
    /// is the count-in. Negative if the file starts later than that.
    pub start_seconds: f64,
    /// Song position where the recording started, in steps.
    pub start_step: f64,
    /// Length of a pass when the same bars were recorded over and over, in steps.
    pub loop_steps: Option<f64>,
}

/// One stretch of a take that becomes a clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pass {
    /// Song position in steps.
    pub step: f64,
    pub length_steps: f64,
    /// Where it starts in the file, in steps at the tempos the song has before `step`.
    pub offset_steps: f64,
}

impl Take {
    /// The clips the take is made of, in the order they were sung. The last one is the keeper: a
    /// pass that was stopped before its middle is left out, unless it is the only one.
    pub fn passes(&self, tempo: &TempoMap) -> Vec<Pass> {
        let origin = tempo.secs(self.start_step);
        let total = self.seconds - self.start_seconds;
        if total <= 0.0 {
            return Vec::new();
        }
        // In seconds, like everything here up to where the clips are made.
        let len = self.loop_steps.filter(|l| *l > 0.0).map_or(f64::INFINITY, |l| tempo.between(self.start_step, self.start_step + l));
        let mut out = Vec::new();
        let mut done = 0.0;
        while total - done > 1.0e-6 {
            let length = (total - done).min(len);
            if out.is_empty() || length >= len * 0.5 {
                // Before the file starts there is nothing to play.
                let from = self.start_seconds + done;
                let late = (-from).max(0.0);
                if length > late {
                    let step = tempo.step(origin + late);
                    out.push(Pass {
                        step,
                        length_steps: tempo.step(origin + length) - step,
                        // Where the file would have to start to be heard like this.
                        offset_steps: step - tempo.step(origin - from),
                    });
                }
            }
            done += length;
        }
        out
    }
}

/* ================================================================== timing test */

/// Finds the metronome's clicks in a recording of the speakers: how many milliseconds later than
/// expected they came in, or `None` if they can't be heard clearly. `expected` are the clicks'
/// positions in the file in seconds.
pub(crate) fn measure_clicks(audio: &[f32], rate: f64, expected: &[f64]) -> Option<f64> {
    let (before, after) = ((0.06 * rate) as usize, (0.25 * rate) as usize);
    // The same tone the metronome plays, at both phases, so only its place in time matters.
    let len = (0.03 * rate) as usize;
    let tone = |freq: f64| -> Vec<(f32, f32)> {
        (0..len)
            .map(|i| {
                let t = i as f64 / rate;
                let p = std::f64::consts::TAU * freq * t;
                let e = (-t / 0.015).exp();
                ((p.sin() * e) as f32, (p.cos() * e) as f32)
            })
            .collect()
    };
    let tones = [tone(1_500.0), tone(1_000.0)];
    let mut found = Vec::new();
    for (i, at) in expected.iter().enumerate() {
        let at = (at * rate).round() as i64;
        let (from, to) = (at - before as i64, at + after as i64);
        if from < 0 || to as usize + len >= audio.len() {
            continue;
        }
        let tone = &tones[(i % 4 != 0) as usize];
        let match_at = |s: usize| -> f32 {
            let (mut a, mut b) = (0.0, 0.0);
            for (x, (sin, cos)) in audio[s..s + len].iter().zip(tone) {
                a += x * sin;
                b += x * cos;
            }
            a * a + b * b
        };
        let scores: Vec<f32> = (from as usize..to as usize).map(match_at).collect();
        let (best, top) = scores.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
        let typical = {
            let mut s = scores.clone();
            s.sort_by(f32::total_cmp);
            s[s.len() / 2]
        };
        if top > typical * 30.0 && top > 1.0e-7 {
            // The first strong match: a later one is the room answering.
            let first = scores.iter().position(|s| *s > top * 0.6).unwrap_or(best);
            let peak = (first..(first + len / 4).min(scores.len())).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(best);
            found.push((from as f64 + peak as f64 - at as f64) / rate * 1_000.0);
        }
    }
    if found.len() < 3 {
        return None;
    }
    let mid = median(found.clone())?;
    let agree = found.iter().filter(|d| (**d - mid).abs() < 4.0).count();
    (agree * 3 >= found.len() * 2).then_some(mid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(start: f64, rate: f64, block: u64, n: u64, jitter: f64) -> Vec<Mark> {
        (0..n)
            .map(|i| {
                let wobble = ((i * 7_919) % 1_000) as f64 / 1_000.0 - 0.5;
                Mark { frame: i * block, time: start + (i * block) as f64 / rate + wobble * jitter }
            })
            .collect()
    }

    #[test]
    fn takes_line_up_from_jittery_times() {
        // The microphone started at 10 s, the song was heard from 10.75 s.
        let input = marks(10.0, 44_100.0, 441, 3_000, 0.004);
        let output = marks(10.75, 48_000.0, 480, 2_800, 0.006);
        let at = line_up(&input, &output, 44_100.0, 48_000.0).unwrap() / 44_100.0;
        assert!((at - 0.75).abs() < 0.000_5, "lined up at {at}");
        assert_eq!(line_up(&input, &[], 44_100.0, 48_000.0), None);
    }

    fn take(seconds: f64, start_seconds: f64, loop_steps: Option<f64>) -> Take {
        Take { path: PathBuf::new(), sample_rate: 48_000, seconds, start_seconds, start_step: 32.0, loop_steps }
    }

    #[test]
    fn the_count_in_is_kept_but_hidden() {
        // 120 BPM: 8 steps per second. Two seconds of count-in, eight seconds of singing.
        let p = take(10.0, 2.0, None).passes(&TempoMap::constant(120.0));
        assert_eq!(p, vec![Pass { step: 32.0, length_steps: 64.0, offset_steps: 16.0 }]);
    }

    #[test]
    fn a_late_file_moves_the_clip_instead() {
        let p = take(4.0, -0.5, None).passes(&TempoMap::constant(120.0));
        assert_eq!(p, vec![Pass { step: 36.0, length_steps: 32.0, offset_steps: 0.0 }]);
    }

    #[test]
    fn a_take_through_two_tempos_ends_where_the_singer_did() {
        // Two bars at 120 BPM (8 steps a second), then 60 (4 steps a second). It starts at step
        // 16, so two of its ten seconds of singing are at the first tempo.
        let mut p = crate::model::Project::blank();
        p.bpm = 120.0;
        p.time_changes = vec![crate::tempo::TimeChange { id: 1, bar: 2.0, bpm: Some(60.0), signature: None }];
        let map = p.tempo_map();
        let sung = Take { start_step: 16.0, ..take(11.0, 1.0, None) };
        assert_eq!(sung.passes(&map), vec![Pass { step: 16.0, length_steps: 48.0, offset_steps: 8.0 }]);
        // Rounds of two bars take 2 + 4 seconds.
        let rounds = Take { start_step: 16.0, ..take(13.0, 1.0, Some(32.0)) }.passes(&map);
        assert_eq!(rounds.len(), 2);
        assert!(rounds.iter().all(|r| (r.step, r.length_steps) == (16.0, 32.0)));
        // The second one starts seven seconds into the file.
        assert!((map.between(16.0 - rounds[1].offset_steps, 16.0) - 7.0).abs() < 1e-9);
    }

    #[test]
    fn every_round_of_a_loop_is_a_pass() {
        // Rounds of 4 seconds: two whole ones and one that was stopped after a second.
        let p = take(11.0, 2.0, Some(32.0)).passes(&TempoMap::constant(120.0));
        assert_eq!(p.len(), 2);
        assert_eq!((p[1].step, p[1].offset_steps, p[1].length_steps), (32.0, 48.0, 32.0));
        // Stopped after three of four seconds: that counts.
        assert_eq!(take(13.0, 2.0, Some(32.0)).passes(&TempoMap::constant(120.0)).len(), 3);
        // The only one counts, however short.
        assert_eq!(take(3.0, 2.0, Some(32.0)).passes(&TempoMap::constant(120.0)).len(), 1);
    }

    #[test]
    fn auto_leaves_out_silent_channels() {
        let mut p = Picker::new(InputSource::Auto, 2);
        assert_eq!(p.pick(&[0.5, 0.0])[0], 0.25);
        for _ in 0..100 {
            p.listen(&[0.5, 0.000_1]);
        }
        p.settle();
        assert_eq!(p.pick(&[0.5, 0.0]), [0.5, 0.5]);
        for _ in 0..100 {
            p.listen(&[0.5, 0.4]);
        }
        p.settle();
        assert_eq!(p.pick(&[0.5, 0.3])[0], 0.4);
    }

    #[test]
    fn finds_clicks_in_a_noisy_room() {
        let rate = 44_100.0;
        let expected: Vec<f64> = (0..8).map(|i| 0.5 + i as f64 * 0.5).collect();
        let mut seed = 7u32;
        let mut audio: Vec<f32> = (0..(rate * 5.0) as usize)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((seed >> 8) as f32 / (1 << 24) as f32 - 0.5) * 0.01
            })
            .collect();
        for (i, at) in expected.iter().enumerate() {
            let f = if i % 4 == 0 { 1_500.0 } else { 1_000.0 };
            // Heard 23 ms late, and again off the wall.
            for (late, level) in [(0.023, 0.05), (0.031, 0.02)] {
                let s = ((at + late) * rate) as usize;
                for k in 0..2_000 {
                    let t = k as f64 / rate;
                    audio[s + k] += (level * (std::f64::consts::TAU * f * t).sin() * (-t / 0.015).exp()) as f32;
                }
            }
        }
        let ms = measure_clicks(&audio, rate, &expected).unwrap();
        assert!((ms - 23.0).abs() < 1.0, "measured {ms} ms");
        audio.iter_mut().for_each(|x| *x = 0.0);
        assert_eq!(measure_clicks(&audio, rate, &expected), None);
    }

    #[test]
    fn an_unfinished_file_is_already_readable() {
        let dir = std::env::temp_dir().join(format!("ghostnote-rec-{}", std::process::id()));
        let path = dir.join("take.wav");
        let _ = std::fs::remove_file(&path);
        let mut w = WavWriter::create(&path, 1, 48_000).unwrap();
        for i in 0..1_000 {
            w.push([i as f32 / 1_000.0; 2]).unwrap();
        }
        w.save().unwrap();
        w.push([0.0; 2]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 44 + 4_000);
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 4_000);
        assert_eq!(f32::from_le_bytes(bytes[44 + 4 * 500..][..4].try_into().unwrap()), 0.5);
        // A take never overwrites another one.
        assert!(WavWriter::create(&path, 1, 48_000).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn monitoring_keeps_up_with_a_clock_that_runs_apart() {
        let shared = Arc::new(Shared {
            gain: AtomicU32::new(0),
            recording: AtomicBool::new(false),
            monitoring: AtomicBool::new(true),
            failed: AtomicBool::new(false),
            chunk: AtomicU32::new(441),
        });
        let (mut tx, rx) = RingBuffer::new(22_050);
        let mut feed = MonitorFeed::new(rx, shared, 44_100);
        // The microphone's clock is 0.05 % fast. A minute of sine, in blocks of 10 ms.
        let (mut sent, mut silent, mut phase) = (0.0f64, 0, 0.0f32);
        let mut most = 0;
        for block in 0..6_000 {
            sent += 441.0 * 1.000_5;
            while sent >= 1.0 {
                phase += 0.05;
                tx.push([phase.sin(); 2]).unwrap();
                sent -= 1.0;
            }
            let (mut l, mut r) = ([0.0; 480], [0.0; 480]);
            feed.add_to(&mut l, &mut r, 48_000.0, 1.0);
            if block > 10 {
                silent += l.iter().all(|x| *x == 0.0) as u32;
                most = most.max(feed.rx.slots());
            }
        }
        assert_eq!(silent, 0, "dropouts");
        assert!(most < 441 * 3, "{most} frames piled up");
    }
}
