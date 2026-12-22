import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauri } from "../bridge";

export interface PluginProblem {
  /** `channel:3`, or `effect:2:1` for mixer track 2 (0 is the master), slot 1. */
  id: string;
  place: string;
  plugin: string;
  reason: string;
  restart: boolean;
}

export interface PluginCheck {
  path: string;
  name: string;
  /** `null` when it wasn't checked yet. */
  verdict: "ok" | "refused" | "crashed" | "hung" | null;
  allowed: boolean;
  blocked: boolean;
}

export interface Diagnostics {
  safe_mode: boolean;
  problems: PluginProblem[];
  checks: PluginCheck[];
  log: string;
}

export interface Performance {
  /** Share of the time there is for a block of sound; at 1 it breaks up. */
  load: number;
  /** Blocks that came too late. */
  late: number;
  block_frames: number;
  sample_rate: number;
  plugins: { id: string; place: string; plugin: string; load: number }[];
}

export interface StartStatus {
  unclean: boolean;
  crashed: boolean;
  /** The plugin that brought Ghostnote down, if that is known. It is blocked now. */
  plugin: string | null;
}

const DEMO: Diagnostics = { safe_mode: false, problems: [], checks: [], log: "The browser demo keeps no log." };
const DEMO_PERFORMANCE: Performance = { load: 0, late: 0, block_frames: 0, sample_rate: 48000, plugins: [] };

/** The browser demo has no plugins to look after. */
export const diagnosticsApi = {
  start: (): Promise<StartStatus> => (isTauri ? invoke("startup_status") : Promise.resolve({ unclean: false, crashed: false, plugin: null })),
  state: (): Promise<Diagnostics> => (isTauri ? invoke("diagnostics_state") : Promise.resolve(DEMO)),
  performance: (): Promise<Performance> => (isTauri ? invoke("performance") : Promise.resolve(DEMO_PERFORMANCE)),
  resetPerformance: () => invoke<void>("reset_performance"),
  setSafeMode: async (on: boolean) => {
    await invoke<void>("set_safe_mode", { on });
    update({ safeMode: on });
  },
  restart: (id: string) => invoke<void>("restart_plugin", { id }),
  allow: (path: string, allowed: boolean) => invoke<void>("plugin_allow", { path, allowed }),
  checkAll: () => invoke<void>("plugin_check_all"),
  openLogs: () => invoke<void>("open_logs"),
  /** Asks where to put the report. `null` if the user cancelled. */
  saveReport: () => invoke<string | null>("save_report"),
};

export const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/* ------------------------------------------------------------- what the status bar shows */

interface Status {
  problems: PluginProblem[];
  safeMode: boolean;
}

let status: Status = { problems: [], safeMode: false };
const listeners = new Set<() => void>();

function update(change: Partial<Status>) {
  status = { ...status, ...change };
  listeners.forEach((l) => l());
}

if (isTauri) {
  void listen<PluginProblem[]>("plugin-problems", (e) => update({ problems: e.payload }));
  void diagnosticsApi
    .state()
    .then((d) => update({ problems: d.problems, safeMode: d.safe_mode }))
    .catch(() => {});
}

export function useDiagnosticsStatus(): Status {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => status,
  );
}

/* ------------------------------------------------------------- errors of the interface */

let told = 0;

/** Puts an error into the log file. One that repeats endlessly doesn't fill it. */
export function logProblem(what: string, error?: unknown) {
  if (!isTauri || ++told > 200) return;
  const text = error instanceof Error ? (error.stack ?? error.message) : error === undefined ? "" : String(error);
  void invoke("log_problem", { message: `${what} ${text}`.trim() }).catch(() => {});
}

/** Errors that nothing in the interface handles go into the log. */
export function logUnhandledErrors() {
  window.addEventListener("error", (e) => logProblem(`${e.message} (${e.filename}:${e.lineno})`, e.error));
  window.addEventListener("unhandledrejection", (e) => logProblem("Unhandled:", e.reason));
}
