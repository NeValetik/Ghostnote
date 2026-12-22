import { useEffect, useRef, useState } from "react";
import { dawBridge } from "./bridge";
import type { Channel, Project } from "./types";

/** The instrument a recording stands in for. */
export const frozenBehind = (channels: Channel[], id: number) => channels.find((c) => c.frozen === id);

/** Whether a recording plays in place of this instrument. */
export const isFrozen = (channels: Channel[], ch: Channel) => ch.frozen != null && channels.some((c) => c.id === ch.frozen);

/** Freezing instruments: turning them into audio while they rest, and back. */
export function useFreeze({ project, setProject, setHint, select }: {
  project: Project | null;
  setProject: (p: Project) => void;
  setHint: (hint: string) => void;
  /** Selects a channel, for when the selected one is gone. */
  select: (id: number) => void;
}) {
  /** The channel being frozen now. */
  const [busy, setBusy] = useState<number | null>(null);
  const name = useRef("");
  const hint = useRef(setHint);
  hint.current = setHint;

  useEffect(() => {
    if (busy == null) return;
    return dawBridge.onFreezeProgress((p) => hint.current(`Freezing ${name.current}… ${Math.round(p * 100)}%`));
  }, [busy]);

  const channels = project?.channels ?? [];

  const freeze = async (id: number) => {
    const ch = channels.find((c) => c.id === id);
    if (!ch || busy != null) return;
    name.current = ch.name;
    setBusy(id);
    setHint(`Freezing ${ch.name}…`);
    try {
      const done = await dawBridge.freezeChannel(id);
      if (done) setProject(done);
      setHint(done ? `${ch.name} is frozen: its recording plays in the song, and the instrument rests` : "Freezing cancelled");
    } catch (err) {
      setHint(String(err));
    } finally {
      setBusy(null);
    }
  };

  const unfreeze = async (id: number) => {
    const source = frozenBehind(channels, id) ?? channels.find((c) => c.id === id);
    if (!source) return;
    try {
      setProject(await dawBridge.unfreezeChannel(source.id));
      select(source.id);
      setHint(`${source.name} plays live again`);
    } catch (err) {
      setHint(String(err));
    }
  };

  return { busy, freeze, unfreeze, cancel: () => void dawBridge.cancelExport() };
}
