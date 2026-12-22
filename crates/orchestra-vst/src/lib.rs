//! Ghostnote Orchestra: a VST3 instrument that plays the instruments of a symphony orchestra.
//!
//! Nothing is sampled. A sound is a bank of partials ([`dsp::voice`]) shaped by what is known about
//! the instrument ([`dsp::model`]): how its spectrum opens up when it is played louder, the
//! resonances of its body, bell or mouth, its breath or bow noise, and how its bars, skins and strings
//! ring. Sections are several players who don't quite agree. `npm run build-orchestra` (from `ui/`)
//! builds it into `plugins/vst3`.

pub const NAME: &str = "Ghostnote Orchestra";
/// Identifies the plugin in every host's saved projects. Must never change.
pub const ID: [u32; 4] = [0x5C0A3E71, 0xB7D44F29, 0xA16E8D03, 0x2F95C48B];
/// What a saved state starts with. Must never change either.
pub const STATE_MAGIC: &[u8; 8] = b"GNORCHES";
/// Name of the Windows window class; every plugin needs its own.
pub const WINDOW_CLASS: &str = "GhostnoteOrchestraEditor";

pub mod dsp;
pub mod params;
pub mod plugin;
pub mod presets;
pub mod shared;
pub mod ui;
