import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../bridge";
import { useSetting } from "../settings/settings";

/**
 * Copies unsaved edits every few seconds, as set in Settings. `saveFile` saves the open project file.
 * Returns when the last copy was made.
 */
export function useAutosave(saveFile: () => Promise<void>, onProblem: (e: unknown) => void): number | null {
  const enabled = useSetting("autosave.enabled");
  const seconds = useSetting("autosave.interval");
  const intoFile = useSetting("autosave.projectFile");
  const [last, setLast] = useState<number | null>(null);
  const latest = useRef({ saveFile, onProblem });
  latest.current = { saveFile, onProblem };

  useEffect(() => {
    if (!isTauri || (!enabled && !intoFile)) return;
    let busy = false;
    let failed = false;
    const tick = async () => {
      if (busy) return;
      busy = true;
      try {
        const at = enabled ? await invoke<number | null>("autosave") : null;
        if (at) setLast(at);
        if (intoFile) await latest.current.saveFile();
        failed = false;
      } catch (e) {
        // Said once, not every few seconds.
        if (!failed) latest.current.onProblem(`Autosave failed: ${e instanceof Error ? e.message : String(e)}`);
        failed = true;
      } finally {
        busy = false;
      }
    };
    const id = window.setInterval(() => void tick(), seconds * 1000);
    return () => window.clearInterval(id);
  }, [enabled, seconds, intoFile]);

  return last;
}
