//! Ghostnote Guitar: a VST3 instrument that plays electric, acoustic and bass guitars.
//!
//! Nothing is sampled. Each string is a physical model ([`dsp::string`]) picked at a point along
//! its length, heard through magnetic pickups or a wooden body, then a tube amp, a cabinet and
//! effects. `npm run build-guitar` (from `ui/`) builds it into `plugins/vst3`.

pub mod dsp;
pub mod params;
pub mod plugin;
pub mod presets;
pub mod shared;
pub mod ui;
