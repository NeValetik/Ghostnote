//! Audio engine, sequencer, and project model for Depeche Studio.

pub mod audio;
pub mod loudness;
pub mod model;
pub mod render;

pub use audio::{
    AudioChannelInit, AudioEngine, AudioTelemetry, EngineCommand, PluginGarbage, SCOPE_LEN,
    SPECTRUM_BINS, output_device_names,
};
pub use loudness::{LUFS_FLOOR, Loudness, LoudnessMeter, measure as measure_loudness};
pub use render::{
    ExportFormat, RenderChannel, RenderFxSlot, RenderedAudio, SongSchedule, render_song,
    render_song_with_fx, write_audio,
};
pub use model::{
    ArrangementClip, AutomationClip, AutomationPoint, AutomationShape, AutomationTarget, Channel, ChannelPattern, EffectSlot, MixerInsert, Pattern, PianoNote, Project,
    StepCell, FX_SLOTS, MIXER_INSERTS,
};
