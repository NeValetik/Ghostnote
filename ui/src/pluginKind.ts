import type { PluginDescriptor } from "./types";

/**
 * Synths from the free-plugin registry, and Ghostnote's own. A VST is only labelled "Instrument" or "Effect" once it
 * has been loaded, so until then these names stand in. Keep in step with
 * `plugins/default-plugins.json` when a synth is added there.
 */
const KNOWN_SYNTHS = new Set([
  "dexed",
  "surge xt",
  "moniquemonosynth",
  "jc303",
  "string-machine-vst",
  "kars",
  "grm guitar",
  "ripplerx",
  "ghostnote guitar",
  "ghostnote orchestra",
]);

/** True for plugins that make sound from notes: they can be a channel. Effects cannot. */
export function isInstrumentPlugin(p: PluginDescriptor): boolean {
  const category = p.category.toLowerCase();
  if (category === "instrument") return true;
  if (category === "effect") return false;
  // Not loaded yet, so the host does not know: go by name.
  return KNOWN_SYNTHS.has(p.name.toLowerCase());
}
