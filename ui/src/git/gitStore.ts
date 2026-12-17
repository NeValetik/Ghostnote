import { useSyncExternalStore } from "react";
import { isTauri } from "../bridge";
import type { Project } from "../types";
import { gitApi, type GitActionResult, type GitCheck, type GitStatePayload, type OpenedProject } from "./gitApi";

/**
 * Source Control state.
 *
 * In the desktop app this is the real thing: the open project lives in a folder, Git runs on it
 * through the Tauri commands, and `refresh()` writes the project to disk first so the list of
 * changes always matches what is on screen. In the browser demo there is no filesystem, so a small
 * simulation stands in. See docs/GIT_NATIVE.md.
 */

export type GitFileStatus = "M" | "A" | "D" | "U" | "R" | "C";

export interface GitFile {
  path: string;
  status: GitFileStatus;
  staged: boolean;
  /** For renames: the old path. */
  from?: string | null;
}

export interface GitCommit {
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

export interface GitState {
  /** `real` in the desktop app, `simulated` in the browser demo. */
  mode: "real" | "simulated";
  /** The open project's folder, when it has one. */
  projectDir: string | null;
  isRepo: boolean;
  hasCommits: boolean;
  branch: string;
  branches: string[];
  files: GitFile[];
  commits: GitCommit[];
  busy: boolean;
  error: string | null;
  /** What the app found when it looked for Git; `null` until it has looked (and in the browser demo). */
  check: GitCheck | null;
}

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const now = Date.now();

const SIMULATED: GitState = {
  mode: "simulated",
  projectDir: "my-song",
  isRepo: true,
  hasCommits: true,
  branch: "main",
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
    { hash: "5d1e7b3", message: "chore: pin plugins in ghostnote.lock", author: "You", date: now - 4 * DAY, branch: "main" },
    { hash: "08fa6c5", message: "feat: closed hat groove", author: "You", date: now - 6 * DAY, branch: "main" },
    { hash: "e3b8210", message: "init: starter beat", author: "You", date: now - 9 * DAY, branch: "main" },
  ],
  busy: false,
  error: null,
  check: null,
};

const REAL_INITIAL: GitState = {
  mode: "real",
  projectDir: null,
  isRepo: false,
  hasCommits: false,
  branch: "",
  branches: [],
  files: [],
  commits: [],
  busy: false,
  error: null,
  check: null,
};

let state: GitState = isTauri ? REAL_INITIAL : SIMULATED;
let onReload: ((project: Project) => void) | null = null;

const listeners = new Set<() => void>();

function set(next: GitState) {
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

function fromPayload(p: GitStatePayload, prev: GitState): GitState {
  return {
    ...prev,
    mode: "real",
    projectDir: p.project_dir,
    isRepo: p.is_repo,
    hasCommits: p.has_commits,
    branch: p.branch ?? (p.is_repo ? "HEAD" : ""),
    branches: p.branches,
    files: p.files.map((f) => ({ path: f.path, status: f.status as GitFileStatus, staged: f.staged, from: f.from })),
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
async function act(call: () => Promise<GitActionResult>): Promise<boolean> {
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

export const gitActions = {
  /** Called with the project that was read back from disk (after a discard, branch switch or restore). */
  setReloadHandler(fn: ((project: Project) => void) | null) {
    onReload = fn;
  },

  /** Looks for Git on this machine (desktop app only). */
  async checkInstalled(): Promise<GitCheck | null> {
    if (!isTauri) return null;
    try {
      const check = await gitApi.check();
      set({ ...state, check });
      return check;
    } catch (e) {
      set({ ...state, error: errText(e) });
      return null;
    }
  },

  /** Re-reads the state. With `sync`, the open project is written to its folder first. */
  async refresh(sync = true) {
    if (simulated()) return set({ ...state });
    if (state.busy) return;
    try {
      set(fromPayload(await gitApi.state(sync), state));
    } catch (e) {
      set({ ...state, error: errText(e) });
    }
  },

  /** After the interface opened, created or saved a project folder. */
  adopt(opened: OpenedProject) {
    set({ ...state, projectDir: opened.dir, isRepo: opened.is_repo, error: null });
    void gitActions.refresh(false);
  },

  async initRepo() {
    if (simulated() || state.busy) return;
    set({ ...state, busy: true });
    try {
      set({ ...fromPayload(await gitApi.initGit(), state), busy: false });
    } catch (e) {
      set({ ...state, busy: false, error: errText(e) });
    }
  },

  dismissError() {
    set({ ...state, error: null });
  },

  async stage(path: string) {
    if (!simulated()) return void (await act(() => gitApi.stage(path)));
    set({ ...state, files: state.files.map((f) => (f.path === path ? { ...f, staged: true } : f)) });
  },
  async unstage(path: string) {
    if (!simulated()) return void (await act(() => gitApi.unstage(path)));
    set({ ...state, files: state.files.map((f) => (f.path === path ? { ...f, staged: false } : f)) });
  },
  async stageAll() {
    if (!simulated()) return void (await act(() => gitApi.stage(null)));
    set({ ...state, files: state.files.map((f) => ({ ...f, staged: true })) });
  },
  async unstageAll() {
    if (!simulated()) return void (await act(() => gitApi.unstage(null)));
    set({ ...state, files: state.files.map((f) => ({ ...f, staged: false })) });
  },
  async discard(path: string) {
    if (!simulated()) return void (await act(() => gitApi.discard(path)));
    set({ ...state, files: state.files.filter((f) => f.path !== path) });
  },
  async discardAll() {
    if (!simulated()) return void (await act(() => gitApi.discard(null)));
    set({ ...state, files: state.files.filter((f) => f.staged) });
  },

  async commit(message: string): Promise<boolean> {
    const msg = message.trim();
    if (!msg || !state.files.some((f) => f.staged)) return false;
    if (!simulated()) return act(() => gitApi.commit(msg));
    set({
      ...state,
      files: state.files.filter((f) => !f.staged),
      commits: [{ hash: randomHash(), message: msg, author: "You", date: Date.now(), branch: state.branch }, ...state.commits],
    });
    return true;
  },

  async switchBranch(name: string) {
    if (!simulated()) return void (await act(() => gitApi.switchBranch(name)));
    if (state.branches.includes(name)) set({ ...state, branch: name });
  },
  async createBranch(name: string): Promise<boolean> {
    const clean = name.trim().replace(/\s+/g, "-");
    if (!clean) return false;
    if (!simulated()) return act(() => gitApi.createBranch(clean));
    if (state.branches.includes(clean)) return false;
    set({ ...state, branches: [...state.branches, clean], branch: clean });
    return true;
  },

  /** Makes the project match an older checkpoint. It shows up as changes you can commit. */
  async restore(hash: string) {
    if (!simulated()) return void (await act(() => gitApi.restoreVersion(hash)));
  },
};

export function useGit(): GitState {
  return useSyncExternalStore(subscribe, () => state);
}

export function relativeTime(ms: number): string {
  const diff = Math.max(0, Date.now() - ms);
  if (diff < MIN) return "just now";
  if (diff < HOUR) return `${Math.floor(diff / MIN)} min ago`;
  if (diff < DAY) return `${Math.floor(diff / HOUR)} h ago`;
  return `${Math.floor(diff / DAY)} d ago`;
}
