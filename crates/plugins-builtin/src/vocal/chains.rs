//! Ready-made chains of effects for a voice, from the microphone to the mix.

use super::{DEESSER_ID, DOUBLER_ID, GATE_ID, HARMONY_ID, STRIP_ID, TUNE_ID};

const REVERB: &str = "org.depeche.fx.reverb";
const DELAY: &str = "org.depeche.fx.delay";

pub struct ChainEffect {
    pub plugin_id: &'static str,
    /// Parameters that differ from the effect's defaults.
    pub values: &'static [(u32, f32)],
}

pub struct VocalChain {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub effects: &'static [ChainEffect],
}

const fn fx(plugin_id: &'static str, values: &'static [(u32, f32)]) -> ChainEffect {
    ChainEffect { plugin_id, values }
}

/// The key of Ghostnote Tune and Ghostnote Harmony is left for the host to set from the song.
pub const VOCAL_CHAINS: &[VocalChain] = &[
    VocalChain {
        id: "clean",
        name: "Clean",
        about: "Clear and even, no pitch correction",
        effects: &[
            fx(GATE_ID, &[(0, -52.0), (1, 24.0)]),
            fx(STRIP_ID, &[]),
            fx(DEESSER_ID, &[]),
            fx(REVERB, &[(0, 45.0), (3, 12.0)]),
        ],
    },
    VocalChain {
        id: "natural",
        name: "In tune, natural",
        about: "Gentle correction that keeps slides and vibrato",
        effects: &[
            fx(GATE_ID, &[(0, -52.0), (1, 24.0)]),
            fx(TUNE_ID, &[(2, 90.0), (3, 85.0), (4, 50.0)]),
            fx(STRIP_ID, &[]),
            fx(DEESSER_ID, &[]),
            fx(REVERB, &[(0, 50.0), (3, 14.0)]),
        ],
    },
    VocalChain {
        id: "modern",
        name: "Hard tuned",
        about: "The robotic pop and trap sound, with echo",
        effects: &[
            fx(GATE_ID, &[(0, -50.0), (1, 30.0)]),
            fx(TUNE_ID, &[(2, 0.0), (3, 100.0), (4, 0.0)]),
            fx(STRIP_ID, &[(0, 110.0), (2, 3.5), (3, 4.0), (4, 60.0)]),
            fx(DEESSER_ID, &[(1, 60.0)]),
            fx(DELAY, &[(0, 280.0), (1, 25.0), (2, 4_000.0), (4, 12.0)]),
            fx(REVERB, &[(0, 60.0), (3, 13.0)]),
        ],
    },
    VocalChain {
        id: "rock",
        name: "Rock and metal",
        about: "Pressed, gritty and doubled, to stand up to loud guitars",
        effects: &[
            fx(GATE_ID, &[(0, -46.0), (1, 40.0)]),
            fx(TUNE_ID, &[(2, 70.0), (3, 80.0), (4, 30.0)]),
            fx(STRIP_ID, &[(0, 130.0), (1, -2.0), (2, 4.5), (3, 2.0), (4, 80.0), (5, 55.0)]),
            fx(DEESSER_ID, &[(1, 60.0)]),
            fx(DOUBLER_ID, &[(0, 9.0), (3, 30.0)]),
            fx(DELAY, &[(0, 350.0), (1, 22.0), (2, 3_200.0), (4, 10.0)]),
        ],
    },
    VocalChain {
        id: "choir",
        name: "Wide chorus",
        about: "Backing voices in the song's key around the singer",
        effects: &[
            fx(GATE_ID, &[(0, -50.0), (1, 30.0)]),
            fx(TUNE_ID, &[(2, 40.0), (4, 20.0)]),
            fx(HARMONY_ID, &[(3, 45.0), (5, 35.0)]),
            fx(STRIP_ID, &[(4, 50.0)]),
            fx(DEESSER_ID, &[(1, 60.0)]),
            fx(DOUBLER_ID, &[(3, 40.0)]),
            fx(REVERB, &[(0, 70.0), (3, 20.0)]),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use dspf_host::PluginRegistry;

    #[test]
    fn every_chain_loads_and_fits_the_mixer() {
        let mut registry = PluginRegistry::new();
        crate::register_builtins(&mut registry);
        for chain in VOCAL_CHAINS {
            assert!(chain.effects.len() <= 8, "{} is too long", chain.name);
            for e in chain.effects {
                let mut fx = registry.instantiate(e.plugin_id, 48_000.0).unwrap();
                for (id, v) in e.values {
                    fx.set_param(*id, *v);
                    assert_eq!(fx.get_param(*id), *v, "{} {} {id}", chain.name, e.plugin_id);
                }
            }
        }
    }
}
