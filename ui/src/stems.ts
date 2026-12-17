/** Which stems an export will write: the same grouping the engine uses (one per mixer track). */
import type { Project } from "./types";
import { MIXER_INSERTS } from "./types";

export interface Stem {
  /** Mixer track (1-based), or `null` for instruments routed straight to master. */
  insert: number | null;
  name: string;
  channels: number;
}

/** The arrangement's steps per bar; a channel "plays" if any pattern on the playlist has notes for it. */
function playingChannels(project: Project): Set<number> {
  const used = new Set<number>();
  for (const clip of project.arrangement) {
    if (clip.muted || clip.length_bars <= 0 || project.muted_tracks.includes(clip.track)) continue;
    const pattern = project.patterns[clip.pattern];
    if (!pattern) continue;
    for (const t of pattern.tracks) {
      if (t.steps.some((s) => s.active) || t.notes.length > 0) used.add(t.channel_id);
    }
  }
  return used;
}

export function stemList(project: Project): Stem[] {
  const playing = playingChannels(project);
  const anySolo = project.channels.some((c) => c.solo);
  const anyInsertSolo = project.mixer.some((m) => m.solo);
  const groups = new Map<number | null, string[]>();
  for (const ch of project.channels) {
    const audible = anySolo ? ch.solo : !ch.muted;
    if (!audible || !playing.has(ch.id)) continue;
    const track = ch.mixer_track != null && ch.mixer_track >= 1 && ch.mixer_track <= MIXER_INSERTS ? ch.mixer_track : null;
    if (track !== null) {
      const ins = project.mixer[track - 1];
      if (ins && (anyInsertSolo ? !ins.solo : ins.muted)) continue;
    }
    groups.set(track, [...(groups.get(track) ?? []), ch.name]);
  }
  return [...groups.entries()]
    .sort(([a], [b]) => (a ?? 0) - (b ?? 0))
    .map(([insert, names]) => ({
      insert,
      channels: names.length,
      name: insert === null ? "Master (direct)" : names.length === 1 ? names[0] : `${names[0]} +${names.length - 1}`,
    }));
}
