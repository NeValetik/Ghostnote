//! Safe Rust SDK for writing DSPF plugins (both built-in and external dynamic libraries).

use crate::ffi::{DspfCategory, DspfEvent, DspfHostInfo};

/// Safe metadata describing a plugin parameter.
///
/// A parameter that is a choice has whole-number values from 0 and names them in its unit,
/// separated by bars: `ParamSpec::new(0, "Listen", "Off|On", 0.0, 1.0, 0.0)`.
#[derive(Debug, Clone)]
pub struct ParamSpec {
    pub id: u32,
    pub name: &'static str,
    pub unit: &'static str,
    pub min: f32,
    pub max: f32,
    pub default_value: f32,
}

impl ParamSpec {
    pub const fn new(
        id: u32,
        name: &'static str,
        unit: &'static str,
        min: f32,
        max: f32,
        default_value: f32,
    ) -> Self {
        Self {
            id,
            name,
            unit,
            min,
            max,
            default_value,
        }
    }
}

/// Static plugin metadata.
#[derive(Debug, Clone)]
pub struct PluginMetadata {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub category: DspfCategory,
}

/// Safe trait implemented by all Rust DSPF plugins.
pub trait DspfPlugin: Send + 'static {
    /// Static metadata for this plugin.
    fn metadata() -> PluginMetadata
    where
        Self: Sized;

    /// Create a new instance initialized for `sample_rate`.
    fn create(sample_rate: f32) -> Self
    where
        Self: Sized;

    /// Reset internal DSP state (e.g., on transport stop or sample rate change).
    fn reset(&mut self, sample_rate: f32);

    /// List of parameters exposed by this plugin.
    fn params(&self) -> &[ParamSpec];

    /// Read a parameter value by its `id`.
    fn get_param(&self, id: u32) -> f32;

    /// Write a parameter value by its `id`.
    fn set_param(&mut self, id: u32, value: f32);

    /// How many samples later the output comes than the input. The host delays everything else to
    /// match, so the effect stays in time. It may change with a parameter.
    fn latency(&self) -> u32 {
        0
    }

    /// The pitch wheel moved: everything sounding is this many semitones off until it moves again.
    /// Plugins without a pitch ignore it. Only plugins built into the app get this.
    fn pitch_bend(&mut self, _semitones: f32) {}

    /// Up to four live values for the plugin's window: a detected pitch, a gain reduction. What
    /// they mean is up to the plugin.
    fn meters(&self) -> [f32; 4] {
        [0.0; 4]
    }

    /// Render or process a stereo audio block.
    ///
    /// - For `Instrument` plugins: buffers are zero-initialized; write generated audio into `left` and `right`.
    /// - For `Effect` plugins: buffers contain input audio; modify `left` and `right` in-place.
    fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        events: &[DspfEvent],
        host: &DspfHostInfo,
    );

    /// The same for an effect that listens to another signal, `key`, as a sidechained compressor
    /// does. Only built-in plugins get one: the C interface has no key input.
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
}

/// Convert a MIDI note number (0..=127) to frequency in Hz (A4 = 440 Hz).
#[inline]
pub fn midi_to_hz(note: u8) -> f32 {
    440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0)
}
