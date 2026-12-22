//! Effects for voices.

pub mod chains;
pub mod doubler;
pub mod dynamics;
pub mod harmony;
pub mod pitch;
pub mod scale;
pub mod shift;
pub mod strip;
pub mod tune;

pub use chains::{VOCAL_CHAINS, VocalChain};
pub use doubler::{DOUBLER_ID, DoublerFx};
pub use dynamics::{DEESSER_ID, DeEsserFx, GATE_ID, GateFx};
pub use harmony::{HARMONY_ID, HarmonyFx};
pub use strip::{STRIP_ID, VocalStripFx};
pub use tune::{TUNE_ID, TuneFx};

#[cfg(test)]
mod tests;
