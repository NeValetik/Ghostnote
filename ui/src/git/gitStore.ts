import { useSyncExternalStore } from "react";

/**
 * Simulated Git state for the Source Control window.
 * Nothing here touches a repository yet; it exists so the interface can be built and tried out.
 * The real thing is described in docs/GIT_NATIVE.md.
 */

export type GitFileStatus = "M" | "A" | "D" | "U";

export interface GitFile {
  path: string;
  status: GitFileStatus;
  staged: boolean;
}

export interface GitCommit {
  hash: string;
  message: string;
  author: string;
  /** Milliseconds since the epoch. */
  date: number;
  branch: string;
}

export interface GitState {
  branch: string;
  branches: string[];
  files: GitFile[];
  commits: GitCommit[];
}

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const now = Date.now();

let state: GitState = {
  branch: "main",
  branches: ["main", "verse-ideas", "half-time-chorus"],
  files: [
    { path: "channels/bass.json", status: "M", staged: false },
    { path: "patterns/chorus.json", status: "M", staged: false },
    { path: "mixer.json", status: "M", staged: false },
    { path: "patterns/bridge.json", status: "U", staged: false },
    { path: "samples/808_kick_punch.wav", status: "U", staged: false },
    { path: "channels/lead-old.json", status: "D", staged: false },
  ],
  commits: [
    { hash: "a41c9e2", message: "mix: tame the bass around 80 Hz", author: "You", date: now - 2 * HOUR, branch: "main" },
    { hash: "7be03d1", message: "feat: add chorus pattern", author: "You", date: now - 1 * DAY, branch: "main" },
    { hash: "c92f4a8", message: "feat: lead synth melody", author: "You", date: now - 2 * DAY, branch: "main" },
    { hash: "5d1e7b3", message: "chore: pin plugins in ghostnote.lock", author: "You", date: now - 4 * DAY, branch: "main" },
    { hash: "08fa6c5", message: "feat: closed hat groove", author: "You", date: now - 6 * DAY, branch: "main" },
    { hash: "e3b8210", message: "init: starter beat", author: "You", date: now - 9 * DAY, branch: "main" },
  ],
};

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

export const gitActions = {
  stage(path: string) {
    set({ ...state, files: state.files.map((f) => (f.path === path ? { ...f, staged: true } : f)) });
  },
  unstage(path: string) {
    set({ ...state, files: state.files.map((f) => (f.path === path ? { ...f, staged: false } : f)) });
  },
  stageAll() {
    set({ ...state, files: state.files.map((f) => ({ ...f, staged: true })) });
  },
  unstageAll() {
    set({ ...state, files: state.files.map((f) => ({ ...f, staged: false })) });
  },
  discard(path: string) {
    set({ ...state, files: state.files.filter((f) => f.path !== path) });
  },
  discardAll() {
    set({ ...state, files: state.files.filter((f) => f.staged) });
  },
  commit(message: string): boolean {
    const msg = message.trim();
    if (!msg || !state.files.some((f) => f.staged)) return false;
    set({
      ...state,
      files: state.files.filter((f) => !f.staged),
      commits: [
        { hash: randomHash(), message: msg, author: "You", date: Date.now(), branch: state.branch },
        ...state.commits,
      ],
    });
    return true;
  },
  switchBranch(name: string) {
    if (state.branches.includes(name)) set({ ...state, branch: name });
  },
  createBranch(name: string): boolean {
    const clean = name.trim().replace(/\s+/g, "-");
    if (!clean || state.branches.includes(clean)) return false;
    set({ ...state, branches: [...state.branches, clean], branch: clean });
    return true;
  },
  refresh() {
    set({ ...state });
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
