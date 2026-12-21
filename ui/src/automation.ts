/** Automation clips: what can be automated, labels, ranges, and the curve maths shared by the UI and the demo engine. */
import type { AutomationClip, AutomationPoint, AutomationTarget, Channel, PluginDescriptor, Project } from "./types";
import { MIXER_INSERTS } from "./types";
import { playlistSize } from "./playlistSize";

export const STEPS_PER_BAR = 16;

export const sameTarget = (a: AutomationTarget, b: AutomationTarget) => JSON.stringify(a) === JSON.stringify(b);

const channelOf = (project: Project, id: number): Channel | undefined => project.channels.find((c) => c.id === id);

const paramOf = (project: Project, plugins: PluginDescriptor[], channel: number, param: number) => {
  const ch = channelOf(project, channel);
  return plugins.find((p) => p.id === ch?.plugin_id)?.params.find((p) => p.id === param);
};

/** The value range of a target; plugin parameters bring their own. */
export function targetRange(target: AutomationTarget, project: Project, plugins: PluginDescriptor[]): [number, number] {
  switch (target.kind) {
    case "master_volume":
    case "channel_volume":
    case "insert_volume":
      return [0, 1.5];
    case "channel_pan":
    case "insert_pan":
      return [-1, 1];
    case "channel_param": {
      const p = paramOf(project, plugins, target.channel, target.param);
      return p ? [p.min, p.max] : [0, 1];
    }
    case "fx_param": {
      const slot = target.bus === 0 ? project.master_effects?.[target.slot] : project.mixer[target.bus - 1]?.effects?.[target.slot];
      const info = plugins.find((p) => p.id === slot?.plugin_id)?.params.find((p) => p.id === target.param);
      return info ? [info.min, info.max] : [0, 1];
    }
  }
}

export interface TargetParts {
  /** What kind of thing it is: "Instrument", "Mixer 2", "Master", "Effect". */
  scope: string;
  /** Which one: the instrument, mixer track or effect by name. */
  owner: string;
  /** What changes: "Volume", "Pan", a plugin parameter. */
  param: string;
}

/** The name a mixer track shows: the instrument feeding it, or "Insert N" when nothing does. */
export function insertName(project: Project, track: number): string {
  const fed = project.channels.filter((c) => c.mixer_track === track);
  if (fed.length === 0) return `Insert ${track}`;
  return fed.length === 1 ? fed[0].name : `${fed[0].name} +${fed.length - 1}`;
}

/** Spelled out, so a clip says what it controls without opening anything. */
export function targetParts(target: AutomationTarget, project: Project, plugins: PluginDescriptor[]): TargetParts {
  const channel = (id: number) => channelOf(project, id)?.name ?? "Instrument";
  switch (target.kind) {
    case "master_volume":
      return { scope: "Master", owner: "Master output", param: "Volume" };
    case "channel_volume":
      return { scope: "Instrument", owner: channel(target.channel), param: "Volume" };
    case "channel_pan":
      return { scope: "Instrument", owner: channel(target.channel), param: "Pan" };
    case "channel_param":
      return {
        scope: "Instrument",
        owner: channel(target.channel),
        param: paramOf(project, plugins, target.channel, target.param)?.name ?? "Parameter",
      };
    case "insert_volume":
      return { scope: `Mixer ${target.insert}`, owner: insertName(project, target.insert), param: "Volume" };
    case "insert_pan":
      return { scope: `Mixer ${target.insert}`, owner: insertName(project, target.insert), param: "Pan" };
    case "fx_param": {
      const slot = target.bus === 0 ? project.master_effects?.[target.slot] : project.mixer[target.bus - 1]?.effects?.[target.slot];
      const info = plugins.find((p) => p.id === slot?.plugin_id)?.params.find((p) => p.id === target.param);
      const where = target.bus === 0 ? "Master" : `Mixer ${target.bus} (${insertName(project, target.bus)})`;
      return { scope: "Effect", owner: `${slot?.name ?? "Effect"} on ${where}`, param: info?.name ?? "Parameter" };
    }
  }
}

/** One line: "Instrument: Kick › Volume". */
export function targetLabel(target: AutomationTarget, project: Project, plugins: PluginDescriptor[]): string {
  const t = targetParts(target, project, plugins);
  return t.scope === "Master" ? `Master › ${t.param}` : `${t.scope}: ${t.owner} › ${t.param}`;
}

/** Where the control sits right now, so a new clip starts flat at the current value. */
export function currentValue(target: AutomationTarget, project: Project, plugins: PluginDescriptor[]): number {
  switch (target.kind) {
    case "master_volume":
      return project.master_volume;
    case "channel_volume":
      return channelOf(project, target.channel)?.volume ?? 1;
    case "channel_pan":
      return channelOf(project, target.channel)?.pan ?? 0;
    case "insert_volume":
      return project.mixer[target.insert - 1]?.volume ?? 1;
    case "insert_pan":
      return project.mixer[target.insert - 1]?.pan ?? 0;
    case "channel_param": {
      const saved = channelOf(project, target.channel)?.param_values.find(([id]) => id === target.param)?.[1];
      return saved ?? paramOf(project, plugins, target.channel, target.param)?.default_value ?? 0;
    }
    case "fx_param": {
      const slot = target.bus === 0 ? project.master_effects?.[target.slot] : project.mixer[target.bus - 1]?.effects?.[target.slot];
      const saved = slot?.param_values?.find(([id]) => id === target.param)?.[1];
      const info = plugins.find((p) => p.id === slot?.plugin_id)?.params.find((p) => p.id === target.param);
      return saved ?? info?.default_value ?? 0;
    }
  }
}

export interface TargetGroup {
  title: string;
  items: { label: string; target: AutomationTarget }[];
}

/** Everything that can be automated, grouped for the picker. */
export function listTargets(project: Project, plugins: PluginDescriptor[]): TargetGroup[] {
  const groups: TargetGroup[] = [{ title: "Master output", items: [{ label: "Volume", target: { kind: "master_volume" } }] }];
  for (const ch of project.channels) {
    const items: TargetGroup["items"] = [
      { label: "Volume", target: { kind: "channel_volume", channel: ch.id } },
      { label: "Pan", target: { kind: "channel_pan", channel: ch.id } },
    ];
    for (const p of plugins.find((pl) => pl.id === ch.plugin_id)?.params ?? []) {
      items.push({ label: p.name, target: { kind: "channel_param", channel: ch.id, param: p.id } });
    }
    groups.push({ title: `Instrument · ${ch.name}`, items });
  }
  project.mixer.slice(0, MIXER_INSERTS).forEach((ins, i) => {
    const items: TargetGroup["items"] = [
      { label: "Volume", target: { kind: "insert_volume", insert: i + 1 } },
      { label: "Pan", target: { kind: "insert_pan", insert: i + 1 } },
    ];
    (ins.effects ?? []).forEach((fx, slot) => {
      if (!fx) return;
      for (const p of plugins.find((pl) => pl.id === fx.plugin_id)?.params ?? []) {
        items.push({ label: `${fx.name} · ${p.name}`, target: { kind: "fx_param", bus: i + 1, slot, param: p.id } });
      }
    });
    groups.push({ title: `Mixer ${i + 1} · ${insertName(project, i + 1)}`, items });
  });
  return groups;
}

/** A flat clip at the control's current value. */
export function newAutomationClip(
  project: Project,
  plugins: PluginDescriptor[],
  target: AutomationTarget,
  track: number,
  bar: number,
  lengthBars = 4,
): AutomationClip {
  const [min, max] = targetRange(target, project, plugins);
  const norm = max > min ? Math.min(1, Math.max(0, (currentValue(target, project, plugins) - min) / (max - min))) : 0;
  const id = Math.max(0, ...(project.automation ?? []).map((c) => c.id)) + 1;
  return {
    id,
    track,
    bar,
    length_bars: lengthBars,
    target,
    min,
    max,
    points: [
      { t: 0, v: norm },
      { t: 1, v: norm },
    ],
    muted: false,
  };
}

const smoothstep = (u: number) => u * u * (3 - 2 * u);

/** One segment's value, `u` (0..1) of the way from `a` to `b`, following the shape of `a`. */
function between(a: AutomationPoint, b: AutomationPoint, u: number): number {
  switch (a.shape) {
    case "step":
      return a.v;
    case "smooth":
      return a.v + (b.v - a.v) * smoothstep(u);
    default:
      return a.v + (b.v - a.v) * u;
  }
}

/** The curve's value at `t` (0..1): each point's shape up to the next point, holding the first and last values outside. */
export function evalPoints(points: AutomationPoint[], t: number): number {
  if (points.length === 0) return 0;
  const sorted = [...points].sort((a, b) => a.t - b.t);
  if (t <= sorted[0].t) return sorted[0].v;
  for (let i = 1; i < sorted.length; i++) {
    if (t < sorted[i].t) {
      const a = sorted[i - 1];
      const b = sorted[i];
      return between(a, b, (t - a.t) / (b.t - a.t));
    }
  }
  return sorted[sorted.length - 1].v;
}

/** An SVG path for the curve in a `width` x `height` box, with the real step and smooth shapes. */
export function curvePath(points: AutomationPoint[], width: number, height: number): string {
  if (points.length === 0) return "";
  const sorted = [...points].sort((a, b) => a.t - b.t);
  const x = (t: number) => (t * width).toFixed(2);
  const y = (v: number) => ((1 - v) * height).toFixed(2);
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  let d = `M0 ${y(first.v)} L${x(first.t)} ${y(first.v)}`;
  for (let i = 1; i < sorted.length; i++) {
    const a = sorted[i - 1];
    const b = sorted[i];
    if (a.shape === "step") {
      d += ` L${x(b.t)} ${y(a.v)} L${x(b.t)} ${y(b.v)}`;
    } else if (a.shape === "smooth") {
      for (let k = 1; k <= 16; k++) d += ` L${x(a.t + ((b.t - a.t) * k) / 16)} ${y(between(a, b, k / 16))}`;
    } else {
      d += ` L${x(b.t)} ${y(b.v)}`;
    }
  }
  return `${d} L${width} ${y(last.v)}`;
}

/** The automated value of a target at a song position (in bars), or `null` before its first clip. */
export function automatedValue(clips: AutomationClip[] | undefined, target: AutomationTarget, bar: number): number | null {
  let best: AutomationClip | null = null;
  for (const c of clips ?? []) {
    if (c.muted || c.length_bars <= 0 || c.points.length === 0 || !sameTarget(c.target, target)) continue;
    if (c.bar <= bar && (!best || c.bar > best.bar)) best = c;
  }
  if (!best) return null;
  const t = Math.min(1, Math.max(0, (bar - best.bar) / best.length_bars));
  return best.min + (best.max - best.min) * evalPoints(best.points, t);
}

/**
 * A new clip at the first free spot on the playlist, starting at `fromBar` and then trying every
 * four bars from the start. `null` when the playlist has no room left.
 */
export function placeAutomationClip(
  project: Project,
  plugins: PluginDescriptor[],
  target: AutomationTarget,
  fromBar: number,
  lengthBars = 4,
): AutomationClip | null {
  const taken = (track: number, bar: number) =>
    project.arrangement.some((c) => c.track === track && c.bar < bar + lengthBars && bar < c.bar + c.length_bars) ||
    (project.automation ?? []).some((c) => c.track === track && c.bar < bar + lengthBars && bar < c.bar + c.length_bars);
  const { bars, tracks } = playlistSize(project);
  const first = Math.max(0, Math.min(bars - lengthBars, Math.floor(fromBar)));
  const starts = [first, ...Array.from({ length: Math.floor(bars / lengthBars) }, (_, i) => i * lengthBars)];
  for (const bar of starts) {
    for (let track = 0; track < tracks; track++) {
      if (!taken(track, bar)) return newAutomationClip(project, plugins, target, track, bar, lengthBars);
    }
  }
  return null;
}
