import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauri } from "../bridge";
import type { Project } from "../types";
import { listActions, runAction } from "../actions/actions";
import { allCommands } from "../actions/commandStore";

export type AgentAccess = "off" | "read" | "change";

/** One thing an agent asked for. */
export interface AgentCall {
  id: number;
  /** Milliseconds since the epoch. */
  time: number;
  client: string;
  tool: string;
  error: string | null;
}

export interface AgentsState {
  access: AgentAccess;
  /** Newest first. */
  calls: AgentCall[];
}

/** A program that can be connected. */
export interface AgentClient {
  id: string;
  label: string;
  installed: boolean;
  connected: boolean;
  /** The settings file that would be changed; `null` when a command is run instead. */
  file: string | null;
  /** The command that would be run, or the entry that would be added. */
  change: string;
  /** What to do afterwards. */
  then: string;
}

let state: AgentsState = { access: "off", calls: [] };
const listeners = new Set<() => void>();
const set = (next: AgentsState) => {
  state = next;
  listeners.forEach((l) => l());
};

export function useAgents(): AgentsState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}

/** The browser demo has nothing to connect to: it only shows what the window looks like. */
const demoClients: AgentClient[] = [
  { id: "claude-code", label: "Claude Code", installed: true, connected: false, file: null, change: "claude mcp add --scope user ghostnote -- /Applications/Ghostnote.app/Contents/MacOS/ghostnote mcp", then: "Start a new Claude Code session. /mcp shows the connection." },
  { id: "claude-desktop", label: "Claude Desktop", installed: true, connected: false, file: "~/Library/Application Support/Claude/claude_desktop_config.json", change: '{\n  "mcpServers": {\n    "ghostnote": { "command": "ghostnote", "args": ["mcp"] }\n  }\n}', then: "Quit Claude Desktop and open it again." },
];

export const agentsApi = {
  /** Asks the app how things are now. */
  refresh: async () => {
    if (isTauri) set(await invoke<AgentsState>("agents_state"));
  },
  setAccess: async (access: AgentAccess) => set(isTauri ? await invoke<AgentsState>("agents_set_access", { access }) : { ...state, access }),
  clients: (): Promise<AgentClient[]> => (isTauri ? invoke("agent_clients") : Promise.resolve(demoClients)),
  connect: (id: string): Promise<AgentClient[]> =>
    isTauri ? invoke("agent_connect", { id }) : Promise.reject(new Error("Agents can only be connected in the desktop app")),
};

/** What an agent may list and run: everything but commands marked for the user alone. */
function answer(op: string, action: unknown): Promise<unknown> | unknown {
  const reserved = new Set(allCommands().filter((c) => c.userOnly).map((c) => `command:${c.id}`));
  if (op === "actions") return listActions().filter((a) => !reserved.has(a.id)).map(({ id, title, group, checked }) => ({ id, title, group, checked }));
  const id = String(action);
  if (reserved.has(id)) throw new Error("Only the user can do that");
  return runAction(id).then((ok) => {
    if (!ok) throw new Error(`"${id}" does not exist or could not open. Look at the list of actions.`);
    return { done: id };
  });
}

/** Starts listening to the app. `onProject` gets the project after an agent changed it. */
export function connectAgents(onProject: (project: Project, label: string) => void): () => void {
  if (!isTauri) return () => {};
  const offs = [
    listen<{ project: Project; label: string }>("agent-project", (e) => onProject(e.payload.project, e.payload.label)),
    listen<{ id: number; op: string; action: unknown }>("agent-request", ({ payload }) => {
      const { id, op, action } = payload;
      void Promise.resolve()
        .then(() => answer(op, action))
        .then(
          (ok) => invoke("agents_reply", { id, ok }),
          (e) => invoke("agents_reply", { id, error: e instanceof Error ? e.message : String(e) }),
        );
    }),
  ];
  return () => offs.forEach((off) => void off.then((stop) => stop()));
}

// The store follows the app by itself, not through a component, so a copy that is loaded later (as
// happens when the code is updated while the app runs) isn't left empty.
if (isTauri) {
  void listen<AgentsState>("agents", (e) => set(e.payload));
  void agentsApi.refresh().catch(() => {});
}
