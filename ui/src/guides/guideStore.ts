import { useSyncExternalStore } from "react";
import { guideById } from "./guides";

export interface GuideProgress {
  /** The step to go on from. */
  step: number;
  done: boolean;
}

interface GuideState {
  active: { id: string; step: number } | null;
  progress: Record<string, GuideProgress>;
}

const KEY = "ghostnote.guides.v1";

function load(): Record<string, GuideProgress> {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, Partial<GuideProgress> | null>;
    const out: Record<string, GuideProgress> = {};
    for (const [id, p] of Object.entries(raw)) {
      const steps = guideById(id)?.steps.length;
      if (!steps || !p || !Number.isInteger(p.step)) continue;
      out[id] = { step: Math.max(0, Math.min(steps - 1, p.step as number)), done: p.done === true };
    }
    return out;
  } catch {
    return {};
  }
}

let state: GuideState = { active: null, progress: load() };
const listeners = new Set<() => void>();

function set(next: GuideState) {
  state = next;
  try {
    localStorage.setItem(KEY, JSON.stringify(state.progress));
  } catch {
    /* storage unavailable: progress is kept until the app closes */
  }
  listeners.forEach((l) => l());
}

function goTo(id: string, step: number) {
  const done = state.progress[id]?.done ?? false;
  set({ active: { id, step }, progress: { ...state.progress, [id]: { step, done } } });
}

/** Starts a guide where the user left it; a finished one starts over. */
export function startGuide(id: string) {
  if (!guideById(id)) return;
  const p = state.progress[id];
  goTo(id, p && !p.done ? p.step : 0);
}

/** Goes on, and finishes the guide after its last step. */
export function nextStep() {
  const { active } = state;
  if (!active) return;
  if (active.step + 1 < (guideById(active.id)?.steps.length ?? 0)) goTo(active.id, active.step + 1);
  else set({ active: null, progress: { ...state.progress, [active.id]: { step: 0, done: true } } });
}

export function previousStep() {
  if (state.active && state.active.step > 0) goTo(state.active.id, state.active.step - 1);
}

/** Closes the guide; the step is remembered. */
export function leaveGuide() {
  if (state.active) set({ ...state, active: null });
}

export function useGuides(): GuideState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}

const WELCOMED_KEY = "ghostnote.welcomed";

/** True once ever: the first time it is asked, unless a guide was already begun. */
export function firstVisit(): boolean {
  try {
    if (localStorage.getItem(WELCOMED_KEY)) return false;
    localStorage.setItem(WELCOMED_KEY, "1");
    return localStorage.getItem(KEY) === null;
  } catch {
    // Without storage it can't be remembered, and a window at every start would be worse than none.
    return false;
  }
}
