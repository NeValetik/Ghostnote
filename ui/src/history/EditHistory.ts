import type { Project } from "../types";
import { describeChange } from "./describe.ts";

export interface HistoryEntry {
  id: number;
  label: string;
  time: number;
  project: Project;
  /** Made by an agent, not by the user. */
  agent?: boolean;
}

export interface HistorySnapshot {
  entries: HistoryEntry[];
  /** The entry on screen; later ones can be redone. */
  index: number;
}

/** Changes closer together than this are one step, so a dragged knob is undone in one go. */
const SETTLE_MS = 350;

/**
 * Undo for the whole project. It watches the project the interface shows, so every edit is covered
 * wherever it was made, and goes back by handing an earlier state to `apply`.
 */
export class EditHistory {
  private state: HistorySnapshot = { entries: [], index: -1 };
  private pending: Project | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private startLabel: string | null = "Opened";
  private nextId = 1;
  private moving = false;
  private listeners = new Set<() => void>();
  private readonly apply: (project: Project) => Promise<Project>;
  private readonly limit: () => number;
  private readonly editing: () => boolean;

  constructor(apply: (project: Project) => Promise<Project>, limit: () => number, editing: () => boolean = () => false) {
    this.apply = apply;
    this.limit = limit;
    this.editing = editing;
  }

  snapshot = (): HistorySnapshot => this.state;

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  private set(entries: HistoryEntry[], index: number) {
    this.state = { entries, index };
    this.listeners.forEach((l) => l());
  }

  /** The next project seen is another one: what came before can't be undone into it. */
  restart(label = "Opened") {
    clearTimeout(this.timer);
    this.pending = null;
    this.startLabel = label;
  }

  /** Call with the project whenever it changes. */
  observe(project: Project) {
    if (this.startLabel !== null) {
      this.set([{ id: this.nextId++, label: this.startLabel, time: Date.now(), project }], 0);
      this.startLabel = null;
      return;
    }
    if (project === this.state.entries[this.state.index]?.project) {
      this.pending = null;
      clearTimeout(this.timer);
      return;
    }
    this.pending = project;
    clearTimeout(this.timer);
    this.settle();
  }

  /** Waits for the edit to end; holding a knob or note still is part of the same drag. */
  private settle() {
    this.timer = setTimeout(() => (this.editing() ? this.settle() : this.flush()), SETTLE_MS);
  }

  /** Turns a change that is still settling into a step. */
  flush() {
    clearTimeout(this.timer);
    const project = this.pending;
    this.pending = null;
    const current = this.state.entries[this.state.index];
    if (!project || !current) return;
    this.add(project, describeChange(current.project, project));
  }

  /** A change made by an agent, which is one step and brings its own name. */
  recordAgent(project: Project, label: string) {
    this.flush();
    if (this.startLabel !== null) return this.observe(project);
    this.add(project, label, true);
  }

  private add(project: Project, label: string | null, agent = false) {
    const current = this.state.entries[this.state.index];
    if (label === null) {
      // Not an edit (another pattern on screen, say): the step just looks like this now.
      const entries = [...this.state.entries];
      entries[this.state.index] = { ...current, project };
      this.set(entries, this.state.index);
      return;
    }
    const entries = [...this.state.entries.slice(0, this.state.index + 1), { id: this.nextId++, label, time: Date.now(), project, agent }];
    const extra = Math.max(0, entries.length - this.limit() - 1);
    this.set(entries.slice(extra), entries.length - extra - 1);
  }

  /** Goes to a step. Returns the project to show, or `null` if there is nowhere to go. */
  async goTo(index: number): Promise<Project | null> {
    this.flush();
    const target = this.state.entries[index];
    if (!target || index === this.state.index || this.moving) return null;
    this.moving = true;
    try {
      // The metronome is a switch, not an edit: leave it as it is.
      const metronome = this.state.entries[this.state.index].project.metronome;
      const project = await this.apply({ ...target.project, metronome });
      if (this.startLabel !== null) return null; // another project was opened meanwhile
      this.pending = null;
      clearTimeout(this.timer);
      const entries = [...this.state.entries];
      const at = entries.findIndex((e) => e.id === target.id);
      if (at < 0) return null;
      entries[at] = { ...target, project };
      this.set(entries, at);
      return project;
    } finally {
      this.moving = false;
    }
  }

  undo() {
    this.flush();
    return this.goTo(this.state.index - 1);
  }

  redo() {
    this.flush();
    return this.goTo(this.state.index + 1);
  }

  /** Undoes what agents did since the user's own last edit. */
  undoAgent() {
    this.flush();
    let index = this.state.index;
    while (this.state.entries[index]?.agent) index--;
    return this.goTo(index);
  }
}
