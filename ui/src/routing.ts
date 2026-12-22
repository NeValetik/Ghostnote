/** Where mixer tracks go. The engine has the last word (`crates/engine/src/routing.rs`); this only
 * keeps the lists from offering what it would refuse, and names tracks. Tracks are 1-based. */
import type { Channel, EffectSlot, MixerInsert, Project } from "./types";
import { MIXER_INSERTS } from "./types";

/** The loudest a send can be. */
export const MAX_SEND = 1.5;

export const COMPRESSOR_ID = "org.depeche.fx.compressor";

/** Effects that can listen to another mixer track. VST plugins can't yet. */
export const takesSidechain = (pluginId: string) => pluginId === COMPRESSOR_ID;

export const allTracks = Array.from({ length: MIXER_INSERTS }, (_, i) => i + 1);

/** A track's own name, or the instruments in it, or "Insert N". */
export function trackName(channels: Channel[], mixer: MixerInsert[], track: number): string {
  const own = mixer[track - 1]?.name;
  if (own) return own;
  const fed = channels.filter((c) => c.mixer_track === track);
  if (fed.length === 0) return `Insert ${track}`;
  return fed.length === 1 ? fed[0].name : `${fed[0].name} +${fed.length - 1}`;
}

/** The tracks that `track` goes into, through its output and its sends. */
const targets = (mixer: MixerInsert[], track: number): number[] => {
  const ins = mixer[track - 1];
  return [...(ins?.output ? [ins.output] : []), ...(ins?.sends ?? []).map((s) => s.target)];
};

/** The tracks whose effects listen to `track`. */
const listeners = (mixer: MixerInsert[], track: number): number[] =>
  allTracks.filter((t) => mixer[t - 1]?.effects?.some((fx) => fx?.sidechain === track));

/** Whether `from` could be connected to `to` without the signal going round in a circle. */
export function canConnect(mixer: MixerInsert[], from: number, to: number): boolean {
  const seen = new Set<number>();
  const look = [to];
  while (look.length > 0) {
    const t = look.pop()!;
    if (t === from) return false;
    if (seen.has(t)) continue;
    seen.add(t);
    look.push(...targets(mixer, t), ...listeners(mixer, t));
  }
  return true;
}

/** Another track goes into this one, or it has a name: it is a group or an effect return. */
export const isFed = (mixer: MixerInsert[], track: number) =>
  !!mixer[track - 1]?.name || allTracks.some((t) => targets(mixer, t).includes(track));

/** The lowest track nothing uses yet. */
export function freeTrack(channels: Channel[], mixer: MixerInsert[]): number | null {
  return allTracks.find((t) => !channels.some((c) => c.mixer_track === t) && !isFed(mixer, t)) ?? null;
}

/** Everything reached from `start` by following `next`, `start` included. */
function spread(start: number[], next: (t: number) => number[]): Set<number> {
  const seen = new Set<number>();
  const look = [...start];
  while (look.length > 0) {
    const t = look.pop()!;
    if (seen.has(t)) continue;
    seen.add(t);
    look.push(...next(t));
  }
  return seen;
}

/** The tracks that can be heard, given mutes, solos and closed sends. The same as the engine's `heard`. */
export function heardTracks(project: Project): Set<number> {
  const { mixer } = project;
  const solos = allTracks.filter((t) => mixer[t - 1]?.solo);
  const onward = spread(solos, (t) => targets(mixer, t));
  const toward = spread(solos, (t) => allTracks.filter((u) => targets(mixer, u).includes(t)));
  const passes = (from: number, to: number | null) => {
    if (mixer[from - 1]?.muted && !mixer[from - 1].solo) return false;
    return solos.length === 0 || onward.has(from) || (to !== null && toward.has(to));
  };
  const known = new Map<number, boolean>();
  const heard = (t: number): boolean => {
    const before = known.get(t);
    if (before !== undefined) return before;
    known.set(t, false);
    const ins = mixer[t - 1];
    const out = ins?.output ?? null;
    const yes =
      (passes(t, out) && (out === null || heard(out))) ||
      (ins?.sends ?? []).some((s) => s.level > 0 && passes(t, s.target) && heard(s.target));
    known.set(t, yes);
    return yes;
  };
  return new Set(allTracks.filter(heard));
}

/** The effects of a mixer track, or with 0 of the master. */
export const effectsOf = (project: Project, bus: number): (EffectSlot | null)[] =>
  (bus === 0 ? project.master_effects : project.mixer[bus - 1]?.effects) ?? [];
