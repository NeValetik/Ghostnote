import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Project } from "../types";

export interface VcsStatePayload {
  /** The open project's `.gnote` file, if it has one. */
  file: string | null;
  has_commits: boolean;
  branch: string | null;
  /** The older version that is open, if one is. */
  viewing: string | null;
  branches: string[];
  files: { path: string; status: string; staged: boolean }[];
  commits: { hash: string; short: string; message: string; author: string; date: number; branch: string }[];
}

export interface VcsActionResult {
  state: VcsStatePayload;
  /** Set when another version of the project was loaded, so it has to be shown. */
  project: Project | null;
}

export interface SavedVersion {
  state: VcsStatePayload;
  /** False when nothing had changed, so the newest version was already this one. */
  created: boolean;
  /** The `.gnote` file written to the chosen folder, if a folder was chosen. */
  copy: string | null;
}

export interface OpenedProject {
  project: Project;
  file: string;
  warnings: string[];
}

/** A plugin the open project asks for, and how to get it if this machine lacks it. */
export interface PluginNeed {
  id: string;
  name: string;
  /** `vst3`, `vst2`, or null for built-in and DSPF plugins. */
  kind: string | null;
  status: "installed" | "downloadable" | "manual";
  /** Where a download would come from: `registry`, `url` or `manual`. */
  origin: string;
  version: string | null;
  /** A page about the plugin. Shown as text, never opened automatically. */
  link: string | null;
  /** Why it cannot be downloaded, or what differs from the project's lock file. */
  note: string | null;
}

export interface PluginInstallResult {
  id: string;
  name: string;
  ok: boolean;
  path: string | null;
  error: string | null;
}

export interface PluginProgress {
  id: string;
  downloaded: number;
  total: number | null;
}

/** Calls into the desktop app. Only valid inside Tauri; the browser demo uses a simulation instead. */
export const vcsApi = {
  newProject: () => invoke<OpenedProject | null>("project_new_dialog"),
  openProject: () => invoke<OpenedProject | null>("project_open_dialog"),
  /** A `.gnote` file the system handed over. */
  openPath: (path: string) => invoke<OpenedProject>("project_open_path", { path }),
  /** The project a double-click asked for, handed out once; null when there is none. */
  pendingOpen: () => invoke<string | null>("project_pending_open"),
  /** Fires when the system asks the running app to open a project (a second double-click). */
  onOpenRequest: (fn: () => void): Promise<UnlistenFn> => listen("open-project", () => fn()),
  saveAs: () => invoke<OpenedProject | null>("project_save_as_dialog"),
  /** Turns a folder project from an older version into a `.gnote` file. */
  importFolder: () => invoke<OpenedProject | null>("project_import_folder_dialog"),
  /** Saves into the project's file; `null` means it has no file yet. */
  save: () => invoke<string | null>("project_save"),

  pluginNeeds: () => invoke<PluginNeed[]>("project_plugin_needs"),
  installPlugins: (ids: string[]) => invoke<PluginInstallResult[]>("project_install_plugins", { ids }),
  resyncPlugins: () => invoke<void>("project_resync_plugins"),
  /** Every free plugin Ghostnote can download, with what is already installed marked. */
  pluginCatalog: () => invoke<PluginNeed[]>("plugin_catalog"),
  installCatalogPlugins: (ids: string[]) => invoke<PluginInstallResult[]>("plugin_catalog_install", { ids }),
  onPluginProgress: (fn: (p: PluginProgress) => void): Promise<UnlistenFn> =>
    listen<PluginProgress>("plugin-install-progress", (e) => fn(e.payload)),

  state: (sync: boolean) => invoke<VcsStatePayload>("vcs_state", { sync }),
  stage: (path: string | null) => invoke<VcsActionResult>("vcs_stage", { path }),
  unstage: (path: string | null) => invoke<VcsActionResult>("vcs_unstage", { path }),
  discard: (path: string | null) => invoke<VcsActionResult>("vcs_discard", { path }),
  commit: (message: string) => invoke<VcsActionResult>("vcs_commit", { message }),
  switchBranch: (name: string) => invoke<VcsActionResult>("vcs_switch_branch", { name }),
  createBranch: (name: string) => invoke<VcsActionResult>("vcs_create_branch", { name }),
  restoreVersion: (hash: string) => invoke<VcsActionResult>("vcs_restore_version", { hash }),
  pickDirectory: () => invoke<string | null>("vcs_pick_directory"),
  saveVersion: (message: string, dir: string | null) => invoke<SavedVersion>("vcs_save_version", { message, dir }),
  openVersion: (hash: string) => invoke<VcsActionResult>("vcs_open_version", { hash }),
  versionChanges: (hash: string) => invoke<VcsStatePayload["files"]>("vcs_version_changes", { hash }),
  exportVersion: (hash: string, dir: string) => invoke<string>("vcs_export_version", { hash, dir }),
};
