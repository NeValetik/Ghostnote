import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../bridge";
import type { Project } from "../types";

/** A copy of unsaved work from an earlier session. */
export interface RecoveryEntry {
  id: string;
  name: string;
  /** Milliseconds since the epoch. */
  saved_at: number;
  /** The `.gnote` file it belongs to, if it was ever saved. */
  file: string | null;
}

export interface RecoveredProject {
  project: Project;
  /** The file Save will write to. */
  file: string | null;
  warnings: string[];
}

/** The browser demo keeps no copies. */
export const recoveryApi = {
  list: (): Promise<RecoveryEntry[]> => (isTauri ? invoke("recovery_list") : Promise.resolve([])),
  restore: (id: string) => invoke<RecoveredProject>("recovery_restore", { id }),
  discard: (id: string) => invoke<void>("recovery_discard", { id }),
};
