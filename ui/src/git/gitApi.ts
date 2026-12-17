import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Project } from "../types";

/** What the desktop app says about the system's Git. */
export interface GitCheck {
  installed: boolean;
  version: string | null;
  meets_minimum: boolean;
  minimum: string;
  lfs: boolean;
  os: "windows" | "macos" | "linux";
  download_url: string;
  commands: { label: string; command: string }[];
}

export interface GitStatePayload {
  project_dir: string | null;
  is_repo: boolean;
  has_commits: boolean;
  branch: string | null;
  branches: string[];
  files: { path: string; status: string; staged: boolean; from: string | null }[];
  commits: { hash: string; short: string; message: string; author: string; date: number; branch: string }[];
}

export interface GitActionResult {
  state: GitStatePayload;
  /** Set when files changed on disk under the open project, so it has to be reloaded. */
  project: Project | null;
}

export interface OpenedProject {
  project: Project;
  dir: string;
  is_repo: boolean;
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
export const gitApi = {
  check: () => invoke<GitCheck>("git_check"),
  openUrl: (url: string) => invoke<void>("open_external_url", { url }),

  newProjectFolder: () => invoke<OpenedProject | null>("project_new_folder_dialog"),
  openProjectFolder: () => invoke<OpenedProject | null>("project_open_folder_dialog"),
  /** Pick a `.gnote` file. */
  openProjectFile: () => invoke<OpenedProject | null>("project_open_file_dialog"),
  /** A project folder, `.gnote` file or `ghostnote.toml` the system handed over. */
  openPath: (path: string) => invoke<OpenedProject>("project_open_path", { path }),
  /** The project a double-click asked for, handed out once; null when there is none. */
  pendingOpen: () => invoke<string | null>("project_pending_open"),
  /** Fires when the system asks the running app to open a project (a second double-click). */
  onOpenRequest: (fn: () => void): Promise<UnlistenFn> => listen("open-project", () => fn()),
  saveAsProjectFolder: () => invoke<OpenedProject | null>("project_save_folder_dialog"),
  /** Writes the project into its folder; `null` means it has no folder yet. */
  save: () => invoke<string | null>("project_save"),
  initGit: () => invoke<GitStatePayload>("project_init_git"),

  pluginNeeds: () => invoke<PluginNeed[]>("project_plugin_needs"),
  installPlugins: (ids: string[]) => invoke<PluginInstallResult[]>("project_install_plugins", { ids }),
  resyncPlugins: () => invoke<void>("project_resync_plugins"),
  onPluginProgress: (fn: (p: PluginProgress) => void): Promise<UnlistenFn> =>
    listen<PluginProgress>("plugin-install-progress", (e) => fn(e.payload)),

  state: (sync: boolean) => invoke<GitStatePayload>("git_state", { sync }),
  stage: (path: string | null) => invoke<GitActionResult>("git_stage", { path }),
  unstage: (path: string | null) => invoke<GitActionResult>("git_unstage", { path }),
  discard: (path: string | null) => invoke<GitActionResult>("git_discard", { path }),
  commit: (message: string) => invoke<GitActionResult>("git_commit", { message }),
  switchBranch: (name: string) => invoke<GitActionResult>("git_switch_branch", { name }),
  createBranch: (name: string) => invoke<GitActionResult>("git_create_branch", { name }),
  restoreVersion: (hash: string) => invoke<GitActionResult>("git_restore_version", { hash }),
};
