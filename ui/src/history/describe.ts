import type { ArrangementClip, Channel, EffectSlot, MixerInsert, Pattern, Project, TimeChange } from "../types";

/** Says what changed between two states of the project, or `null` if nothing worth undoing did. */
export function describeChange(a: Project, b: Project): string | null {
  return (
    channelChange(a.channels, b.channels) ??
    patternChange(a, b) ??
    (same(a.arrangement.map(clipKey), b.arrangement.map(clipKey)) ? null : listChange("clip", a.arrangement, b.arrangement)) ??
    (same(a.automation ?? [], b.automation ?? []) ? null : listChange("automation clip", a.automation ?? [], b.automation ?? [])) ??
    (same(a.markers ?? [], b.markers ?? []) ? null : listChange("song marker", a.markers ?? [], b.markers ?? [])) ??
    (same(a.midi_controls ?? [], b.midi_controls ?? []) ? null : "MIDI controls") ??
    mixerChange(a, b) ??
    (same(a.time_changes ?? [], b.time_changes ?? []) ? null : timeChange(a.time_changes ?? [], b.time_changes ?? [])) ??
    (a.bpm !== b.bpm ? `Tempo ${Math.round(a.bpm)} → ${Math.round(b.bpm)} BPM` : null) ??
    (a.swing !== b.swing ? `Swing ${percent(b.swing)}` : null) ??
    (a.master_volume !== b.master_volume ? `Master volume ${percent(b.master_volume)}` : null) ??
    (same(a.muted_tracks, b.muted_tracks) ? null : "Muted playlist tracks") ??
    (a.name !== b.name ? `Renamed project to ${b.name}` : null) ??
    (same(strip(a), strip(b)) ? null : "Edited project")
  );
}

const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);
const percent = (v: number) => `${Math.round(v * 100)}%`;

/** The project without what isn't an edit: what is on screen, id counters, where samples are unpacked. */
function strip(p: Project): Partial<Project> {
  return {
    ...p,
    active_pattern: 0,
    next_channel_id: 0,
    next_note_id: 0,
    metronome: false,
    arrangement: [],
    channels: p.channels.map(withoutPath),
  };
}

/** A clip by its values: the playlist fills in ones that were left out, which changes nothing. */
const clipKey = (c: ArrangementClip) => [c.id, c.track, c.bar, c.pattern, c.length_bars, c.muted, c.offset_bars ?? 0, c.fade_in_bars ?? 0, c.fade_out_bars ?? 0];

const withoutPath = (c: Channel): Channel => ({ ...c, sample_path: null });

function channelChange(a: Channel[], b: Channel[]): string | null {
  if (a === b) return null;
  const added = b.filter((c) => !a.some((o) => o.id === c.id));
  const removed = a.filter((c) => !b.some((o) => o.id === c.id));
  const frozen = b.find((c) => c.frozen != null && c.frozen !== (a.find((o) => o.id === c.id)?.frozen ?? null));
  if (frozen) return `Froze ${frozen.name}`;
  const thawed = b.find((c) => c.frozen == null && a.find((o) => o.id === c.id)?.frozen != null);
  if (thawed) return `Unfroze ${thawed.name}`;
  if (added.length > 0) return added.length === 1 ? `Added ${added[0].name}` : `Added ${added.length} channels`;
  if (removed.length > 0) return removed.length === 1 ? `Removed ${removed[0].name}` : `Removed ${removed.length} channels`;
  const changed = b
    .map((c) => ({ c, o: a.find((x) => x.id === c.id)! }))
    .filter(({ c, o }) => c !== o && !same(withoutPath(c), withoutPath(o)));
  if (changed.length === 0) return a.every((c, i) => c.id === b[i].id) ? null : "Reordered channels";
  if (changed.length > 1) return `Changed ${changed.length} channels`;
  const { c, o } = changed[0];
  if (c.plugin_id !== o.plugin_id) return `Replaced ${o.name} with ${c.name}`;
  if (c.name !== o.name) return `Renamed ${o.name} to ${c.name}`;
  if (c.muted !== o.muted) return `${c.muted ? "Muted" : "Unmuted"} ${c.name}`;
  if (c.solo !== o.solo) return `${c.solo ? "Soloed" : "Unsoloed"} ${c.name}`;
  if (c.volume !== o.volume) return `${c.name} volume ${percent(c.volume)}`;
  if (c.pan !== o.pan) return `${c.name} pan`;
  if (c.mixer_track !== o.mixer_track) return `Routed ${c.name} to ${c.mixer_track ? `mixer track ${c.mixer_track}` : "master"}`;
  return `${c.name} sound`;
}

function patternChange(a: Project, b: Project): string | null {
  if (a.patterns === b.patterns) return null;
  if (b.patterns.length > a.patterns.length) return `Added ${b.patterns[b.patterns.length - 1].name}`;
  if (b.patterns.length < a.patterns.length) return "Deleted a pattern";
  const at = b.patterns.findIndex((p, i) => !same(p, a.patterns[i]));
  if (at < 0) return null;
  const [now, was] = [b.patterns[at], a.patterns[at]];
  if (now.name !== was.name) return `Renamed ${was.name} to ${now.name}`;
  if (now.num_steps !== was.num_steps) return `${now.name}: ${now.num_steps} steps`;
  return trackChange(was, now, b.channels);
}

function trackChange(was: Pattern, now: Pattern, channels: Channel[]): string | null {
  const changed = now.tracks.filter((t) => !same(t, was.tracks.find((o) => o.channel_id === t.channel_id)));
  if (changed.length !== 1) return `Edited ${now.name}`;
  const track = changed[0];
  const old = was.tracks.find((o) => o.channel_id === track.channel_id);
  const name = channels.find((c) => c.id === track.channel_id)?.name ?? "channel";
  if (same(track.notes, old?.notes ?? [])) return `${name} steps`;
  const diff = track.notes.length - (old?.notes.length ?? 0);
  if (diff === 0) return `Edited ${name} notes`;
  return `${diff > 0 ? "Added" : "Deleted"} ${count(Math.abs(diff), "note")} in ${name}`;
}

const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;

function timeChange(a: TimeChange[], b: TimeChange[]): string {
  const rest = (list: TimeChange[]) => list.filter((c) => c.bar > 0);
  if (same(rest(a), rest(b))) return "Time signature";
  const touched = [...a, ...b].filter((c) => ![a, b].every((list) => list.some((o) => same(o, c))));
  return listChange(touched.every((c) => c.bpm == null) ? "time signature change" : "tempo change", rest(a), rest(b));
}

function listChange(what: string, a: { id: number }[], b: { id: number }[]): string {
  const added = b.filter((c) => !a.some((o) => o.id === c.id)).length;
  const removed = a.filter((c) => !b.some((o) => o.id === c.id)).length;
  if (added > 0 && removed === 0) return `Added ${count(added, what)}`;
  if (removed > 0 && added === 0) return `Deleted ${count(removed, what)}`;
  return `Edited ${what}s`;
}

function effectChange(a: (EffectSlot | null)[], b: (EffectSlot | null)[], where: string): string | null {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const [was, now] = [a[i] ?? null, b[i] ?? null];
    if (same(was, now)) continue;
    if (!was && now) return `Added ${now.name} on ${where}`;
    if (was && !now) return `Removed ${was.name} from ${where}`;
    if (was && now && was.plugin_id !== now.plugin_id) return `Effects on ${where}`;
    if (was && now && was.enabled !== now.enabled) return `${now.enabled ? "Enabled" : "Bypassed"} ${now.name} on ${where}`;
    return `${now!.name} on ${where}`;
  }
  return null;
}

function mixerChange(a: Project, b: Project): string | null {
  const master = effectChange(a.master_effects ?? [], b.master_effects ?? [], "master");
  if (master || a.mixer === b.mixer) return master;
  const at = b.mixer.findIndex((ins, i) => !same(ins, a.mixer[i]));
  if (at < 0) return null;
  const [was, now]: (MixerInsert | undefined)[] = [a.mixer[at], b.mixer[at]];
  const where = `mixer track ${at + 1}`;
  if (!was || !now) return "Edited mixer";
  const fx = effectChange(was.effects ?? [], now.effects ?? [], where);
  if (fx) return fx;
  if (was.muted !== now.muted) return `${now.muted ? "Muted" : "Unmuted"} ${where}`;
  if (was.solo !== now.solo) return `${now.solo ? "Soloed" : "Unsoloed"} ${where}`;
  if (was.volume !== now.volume) return `Volume of ${where} ${percent(now.volume)}`;
  if (was.pan !== now.pan) return `Pan of ${where}`;
  return `Routing of ${where}`;
}
