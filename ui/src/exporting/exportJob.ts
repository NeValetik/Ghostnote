import { useSyncExternalStore } from "react";
import { dawBridge } from "../bridge";
import { closeDialog, openDialog } from "../dialogs/dialogStore";
import { getSetting } from "../settings/settings";
import type { ExportDone, ExportOptions } from "../types";
import { playExportSound } from "./exportSound";

/** The export that renders in the background, and how the last one went. */

export interface RunningExport {
  name: string;
  /** 0..1 */
  progress: number;
}

export type ExportResult = ({ kind: "done"; name: string } & ExportDone) | { kind: "failed"; error: string };

interface ExportState {
  running: RunningExport | null;
  /** Until it is dismissed or another export starts. */
  result: ExportResult | null;
}

let state: ExportState = { running: null, result: null };
/** How many exports ended, to notice one that was over before `exportSong` returned. */
let ended = 0;
let say: (hint: string) => void = () => {};
const listeners = new Set<() => void>();

function set(next: Partial<ExportState>) {
  state = { ...state, ...next };
  listeners.forEach((l) => l());
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

export const useExport = () => useSyncExternalStore(subscribe, () => state);
/** Only whether one runs, for what shouldn't redraw with every percent. */
export const useIsExporting = () => useSyncExternalStore(subscribe, () => state.running !== null);
export const useHasExported = () => useSyncExternalStore(subscribe, () => state.result?.kind === "done");

const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

export const fmtTime = (sec: number) => {
  const all = Math.round(sec);
  return `${Math.floor(all / 60)}:${String(all % 60).padStart(2, "0")}`;
};

/** Asks where to save and starts. False if the user picked no place. */
export async function startExport(options: ExportOptions): Promise<boolean> {
  const before = ended;
  const path = await dawBridge.exportSong(options);
  if (!path) return false;
  if (ended === before) {
    set({ running: { name: fileName(path), progress: state.running?.progress ?? 0 }, result: null });
    say(`Exporting ${fileName(path)} in the background. Changes from now on don't get into it.`);
  }
  return true;
}

export const cancelExport = () => void dawBridge.cancelExport().catch((e) => say(String(e)));
export const showExport = () => void dawBridge.showExport().catch((e) => say(String(e)));
export const dismissExport = () => set({ result: null });

/** Listens to the engine. `quiet` says when a sound would be in the way, such as in a recording. */
export function connectExports(setHint: (hint: string) => void, quiet: () => boolean): () => void {
  say = setHint;
  const end = (result: ExportResult | null) => {
    ended++;
    set({ running: null, result });
    closeDialog("export-quit");
    if (result && getSetting("export.sound") && !quiet()) playExportSound(result.kind);
  };
  return dawBridge.onExportEvents({
    // One without a name was started before the page was reloaded.
    progress: (progress) => set({ running: { name: state.running?.name ?? "the song", progress } }),
    done: (r) => {
      end({ kind: "done", name: fileName(r.path), ...r });
      say(r.files ? `Exported ${r.files} stems to ${r.path}` : `Exported ${fmtTime(r.seconds)} to ${r.path}`);
    },
    failed: (error) => {
      end({ kind: "failed", error });
      say(`The export failed: ${error}`);
    },
    cancelled: () => {
      end(null);
      say("Export cancelled");
    },
    keepsOpen: () => void openDialog("export-quit"),
  });
}
