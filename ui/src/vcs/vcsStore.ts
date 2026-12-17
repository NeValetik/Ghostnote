import { useSyncExternalStore } from "react";
import { isTauri } from "../bridge";
import type { Project } from "../types";
import { vcsApi, type OpenedProject, type VcsActionResult, type VcsStatePayload } from "./vcsApi";

/**
 * Source Control state.
 *
 * In the desktop app the history lives inside the project's `.gnote` file and is read and changed
 * through the Tauri commands. `refresh()` hands the backend the project as it is on screen, so the
 * list of changes is current without saving anything. In the browser demo there is no filesystem,
 * so a small simulation stands in. See docs/PROJECT_FORMAT.md.
 */

export type VcsFileStatus = "M" | "A" | "D" | "U";

export interface VcsFile {
  path: string;
  status: VcsFileStatus;
  staged: boolean;
}

export interface VcsCommit {
  /** What is shown: the short hash. */
  hash: string;
  /** The full hash, used to restore a version. */
  fullHash?: string;
  message: string;
  author: string;
  /** Milliseconds since the epoch. */
  date: number;
  branch: string;
}

export interface VcsState {
  /** `real` in the desktop app, `simulated` in the browser demo. */
  mode: "real" | "simulated";
  /** The open project's `.gnote` file, when it has one. */
  file: string | null;
  hasCommits: boolean;
  branch: string;
  /** Full hash of the older version that is open; null when at the newest version of `branch`. */
  viewing: string | null;
  branches: string[];
  files: VcsFile[];
  commits: VcsCommit[];
  busy: boolean;
  error: string | null;
}

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const now = Date.now();

const SIMULATED: VcsState = {
  mode: "simulated",
  file: "my-song.gnote",
  hasCommits: true,
  branch: "main",
  viewing: null,
  branches: ["main", "verse-ideas", "half-time-chorus"],
  files: [
    { path: "channels/005-bass-synth.json", status: "M", staged: false },
    { path: "patterns/03-chorus.json", status: "M", staged: false },
    { path: "mixer.json", status: "M", staged: false },
    { path: "patterns/05-bridge.json", status: "U", staged: false },
    { path: "samples/808_kick_punch.wav", status: "U", staged: false },
    { path: "channels/007-lead-old.json", status: "D", staged: false },
  ],
  commits: [
    { hash: "a41c9e2", message: "mix: tame the bass around 80 Hz", author: "You", date: now - 2 * HOUR, branch: "main" },
    { hash: "7be03d1", message: "feat: add chorus pattern", author: "You", date: now - 1 * DAY, branch: "main" },
    { hash: "c92f4a8", message: "feat: lead synth melody", author: "You", date: now - 2 * DAY, branch: "main" },
    { hash: "5d1e7b3", message: "chore: tidy up the drum kit", author: "You", date: now - 4 * DAY, branch: "main" },
    { hash: "08fa6c5", message: "feat: closed hat groove", author: "You", date: now - 6 * DAY, branch: "main" },
    { hash: "e3b8210", message: "init: starter beat", author: "You", date: now - 9 * DAY, branch: "main" },
  ],
  busy: false,
  error: null,
};

const REAL_INITIAL: VcsState = {
  mode: "real",
  file: null,
  hasCommits: false,
  branch: "",
  viewing: null,
  branches: [],
  files: [],
  commits: [],
  busy: false,
  error: null,
};

let state: VcsState = isTauri ? REAL_INITIAL : SIMULATED;
let onReload: ((project: Project) => void) | null = null;

const listeners = new Set<() => void>();

function set(next: VcsState) {
  state = next;
  listeners.forEach((l) => l());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function randomHash(): string {
  return Array.from({ length: 7 }, () => Math.floor(Math.random() * 16).toString(16)).join("");
}

const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

function fromPayload(p: VcsStatePayload, prev: VcsState): VcsState {
  return {
    ...prev,
    mode: "real",
    file: p.file,
    hasCommits: p.has_commits,
    branch: p.branch ?? "",
    viewing: p.viewing,
    branches: p.branches,
    files: p.files.map((f) => ({ path: f.path, status: f.status as VcsFileStatus, staged: f.staged })),
    commits: p.commits.map((c) => ({
      hash: c.short,
      fullHash: c.hash,
      message: c.message,
      author: c.author,
      date: c.date,
      branch: c.branch,
    })),
    error: null,
  };
}

/** Runs one backend action, applies the state it returns, and reloads the project if files changed. */
async function act(call: () => Promise<VcsActionResult>): Promise<boolean> {
  if (state.busy) return false;
  set({ ...state, busy: true });
  try {
    const r = await call();
    set({ ...fromPayload(r.state, state), busy: false });
    if (r.project) onReload?.(r.project);
    return true;
  } catch (e) {
    set({ ...state, busy: false, error: errText(e) });
    return false;
  }
}

const simulated = () => state.mode === "simulated";

export const vcsActions = {
  /** Called with the project to show after a discard, branch switch or restore. */
  setReloadHandler(fn: ((project: Project) => void) | null) {
    onReload = fn;
  },

  /** Re-reads the state. With `sync`, the project as it is on screen is compared (nothing is saved). */
  async refresh(sync = true) {
    if (simulated()) return set({ ...state });
    if (state.busy) return;
    try {
      set(fromPayload(await vcsApi.state(sync), state));
    } catch (e) {
      set({ ...state, error: errText(e) });
    }
  },

  /** After the interface opened, created or saved a project file. */
  adopt(opened: OpenedProject) {
    set({ ...state, file: opened.file, error: null });
    void vcsActions.refresh(false);
  },

  dismissError() {
    set({ ...state, error: null });
  },

  /** Saves a version and, with `dir`, a copy of it there. Throws, so the dialog can show why not. */
  async saveVersion(message: string, dir: string | null): Promise<{ created: boolean; copy: string | null }> {
    try {
      const r = await vcsApi.saveVersion(message, dir);
      set(fromPayload(r.state, state));
      return { created: r.created, copy: r.copy };
    } catch (e) {
      void vcsActions.refresh(false);
      throw new Error(errText(e));
    }
  },

  /** Shows the project as it was in that version. */
  async openVersion(hash: string) {
    if (!simulated()) return void (await act(() => vcsApi.openVersion(hash)));
  },

  async stage(path: string) {
    if (!simulated()) return void (await act(() => vcsApi.stage(path)));
    set({ ...state, files: state.files.map((f) => (f.path === path ? { ...f, staged: true } : f)) });
  },
  async unstage(path: string) {
    if (!simulated()) return void (await act(() => vcsApi.unstage(path)));
    set({ ...state, files: state.files.map((f) => (f.path === path ? { ...f, staged: false } : f)) });
  },
  async stageAll() {
    if (!simulated()) return void (await act(() => vcsApi.stage(null)));
    set({ ...state, files: state.files.map((f) => ({ ...f, staged: true })) });
  },
  async unstageAll() {
    if (!simulated()) return void (await act(() => vcsApi.unstage(null)));
    set({ ...state, files: state.files.map((f) => ({ ...f, staged: false })) });
  },
  async discard(path: string) {
    if (!simulated()) return void (await act(() => vcsApi.discard(path)));
    set({ ...state, files: state.files.filter((f) => f.path !== path) });
  },
  async discardAll() {
    if (!simulated()) return void (await act(() => vcsApi.discard(null)));
    set({ ...state, files: state.files.filter((f) => f.staged) });
  },

  async commit(message: string): Promise<boolean> {
    const msg = message.trim();
    if (!msg || !state.files.some((f) => f.staged)) return false;
    if (!simulated()) return act(() => vcsApi.commit(msg));
    set({
      ...state,
      files: state.files.filter((f) => !f.staged),
      commits: [{ hash: randomHash(), message: msg, author: "You", date: Date.now(), branch: state.branch }, ...state.commits],
    });
    return true;
  },

  async switchBranch(name: string) {
    if (!simulated()) return void (await act(() => vcsApi.switchBranch(name)));
    if (state.branches.includes(name)) set({ ...state, branch: name, viewing: null });
  },
  async createBranch(name: string): Promise<boolean> {
    const clean = name.trim().replace(/\s+/g, "-");
    if (!clean) return false;
    if (!simulated()) return act(() => vcsApi.createBranch(clean));
    if (state.branches.includes(clean)) return false;
    set({ ...state, branches: [...state.branches, clean], branch: clean });
    return true;
  },

  /** Makes the project match an older checkpoint. It shows up as changes you can commit. */
  async restore(hash: string) {
    if (!simulated()) return void (await act(() => vcsApi.restoreVersion(hash)));
  },
};

export function useVcs(): VcsState {
  return useSyncExternalStore(subscribe, () => state);
}

export function relativeTime(ms: number): string {
  const diff = Math.max(0, Date.now() - ms);
  if (diff < MIN) return "just now";
  if (diff < HOUR) return `${Math.floor(diff / MIN)} min ago`;
  if (diff < DAY) return `${Math.floor(diff / HOUR)} h ago`;
  return `${Math.floor(diff / DAY)} d ago`;
}
