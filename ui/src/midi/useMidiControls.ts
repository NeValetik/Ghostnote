import { useEffect, useMemo, useRef, useState } from "react";
import { sameTarget, targetLabel, targetRange } from "../automation";
import { dawBridge, type MidiMove } from "../bridge";
import type { AutomationTarget, MidiControl, PluginDescriptor, Project } from "../types";

const AFTERTOUCH = 128;
const PITCH_BEND = 129;

/** "CC 21", with the MIDI channel when it isn't the first. */
export function controlName({ controller, channel }: { controller: number; channel: number }): string {
  const what = controller === PITCH_BEND ? "Pitch wheel" : controller === AFTERTOUCH ? "Aftertouch" : controller === 1 ? "Mod wheel" : `CC ${controller}`;
  return channel === 0 ? what : `${what}, channel ${channel + 1}`;
}

/** The value a control at `at` (0..1) gives a target. Switches and lists get whole numbers. */
export function valueAt(at: number, target: AutomationTarget, project: Project, plugins: PluginDescriptor[]): number {
  const [min, max] = targetRange(target, project, plugins);
  const value = min + (max - min) * at;
  const plugin =
    target.kind === "channel_param"
      ? project.channels.find((c) => c.id === target.channel)?.plugin_id
      : target.kind === "fx_param"
        ? (target.bus === 0 ? project.master_effects : project.mixer[target.bus - 1]?.effects)?.[target.slot]?.plugin_id
        : undefined;
  const param = "param" in target ? plugins.find((p) => p.id === plugin)?.params.find((p) => p.id === target.param) : undefined;
  return param?.unit.includes("|") ? Math.round(value) : value;
}

export interface MidiControls {
  list: MidiControl[];
  /** What the next knob that moves will control. */
  learning: AutomationTarget | null;
  learn: (target: AutomationTarget) => void;
  cancel: () => void;
  forget: (target: AutomationTarget) => void;
  /** The control that moves this, by name. */
  nameFor: (target: AutomationTarget) => string | undefined;
}

/** Knobs and faders of a MIDI controller that move things in the project. */
export function useMidiControls({ project, plugins, setProject, setHint, move }: {
  project: Project | null;
  plugins: PluginDescriptor[];
  setProject: (update: (p: Project | null) => Project | null) => void;
  setHint: (hint: string) => void;
  /** Sets values the way the controls on screen do. */
  move: (values: { target: AutomationTarget; value: number }[]) => void;
}): MidiControls {
  const [learning, setLearning] = useState<AutomationTarget | null>(null);
  const list = useMemo(() => project?.midi_controls ?? [], [project?.midi_controls]);

  const store = (next: MidiControl[]) => {
    setProject((p) => (p ? { ...p, midi_controls: next } : p));
    void dawBridge.setMidiControls(next).catch((err) => setHint(String(err)));
  };

  const cancel = () => {
    setLearning(null);
    setHint("");
  };

  const take = (e: MidiMove) => {
    if (!project || !learning || e.controller === AFTERTOUCH) return;
    setLearning(null);
    const others = list.filter((c) => !sameTarget(c.target, learning));
    const shared = others.find((c) => c.controller === e.controller && c.channel === e.channel);
    store([...others, { controller: e.controller, channel: e.channel, target: learning }]);
    const also = shared ? `, and still ${targetLabel(shared.target, project, plugins)}` : "";
    setHint(`${controlName(e)} now moves ${targetLabel(learning, project, plugins)}${also}`);
  };

  // A knob sends many messages a second. Only the last place it was in is worth drawing.
  const waiting = useRef(new Map<string, MidiMove>());
  const timer = useRef<number | undefined>(undefined);
  const flush = () => {
    timer.current = undefined;
    const moves = [...waiting.current.values()];
    waiting.current.clear();
    if (!project) return;
    const values = moves.flatMap((e) =>
      list
        .filter((c) => c.controller === e.controller && c.channel === e.channel)
        .map(({ target }) => ({ target, value: valueAt(e.value, target, project, plugins) })),
    );
    if (values.length > 0) move(values);
  };

  const latest = useRef({ take, flush, learning: false });
  latest.current = { take, flush, learning: learning != null };

  useEffect(() => {
    const stop = dawBridge.onMidiControl((e) => {
      if (latest.current.learning) return latest.current.take(e);
      waiting.current.set(`${e.channel}:${e.controller}`, e);
      timer.current ??= window.setTimeout(() => latest.current.flush(), 16);
    });
    return () => {
      stop();
      window.clearTimeout(timer.current);
      timer.current = undefined;
    };
  }, []);

  useEffect(() => {
    if (!learning) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      setLearning(null);
      setHint("Nothing learned");
    };
    window.addEventListener("keydown", esc, true);
    return () => window.removeEventListener("keydown", esc, true);
  }, [learning, setHint]);

  return {
    list,
    learning,
    learn: (target) => {
      if (!project) return;
      setLearning(target);
      setHint(`Move a knob or fader on your MIDI controller to give it ${targetLabel(target, project, plugins)}. Esc cancels`);
    },
    cancel,
    forget: (target) => store(list.filter((c) => !sameTarget(c.target, target))),
    nameFor: (target) => {
      const found = list.find((c) => sameTarget(c.target, target));
      return found && controlName(found);
    },
  };
}
