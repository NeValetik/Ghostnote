import { Bot } from "lucide-react";
import { defineDialog, openDialog, type DialogDef } from "../dialogs/dialogStore";
import { AgentsDialog } from "./AgentsDialog";
import { agentsApi, useAgents, type AgentClient } from "./agentsStore";

export { connectAgents } from "./agentsStore";

export const agentDialogs = (onUndo: () => void): DialogDef[] => [
  defineDialog<{ clients: AgentClient[] }>({
    id: "agents",
    title: "Agents",
    keywords: "claude code ai assistant mcp codex cursor gemini клод ии агент ассистент помощник нейросеть",
    fields: [
      { id: "access", label: "Allow agents", keywords: "permission access доступ разрешить" },
      { id: "connect", label: "Connect Claude Code or another agent", keywords: "mcp desktop cursor vscode codex gemini подключить клод" },
      { id: "activity", label: "What agents did", keywords: "log undo журнал отменить действия" },
    ],
    prepare: async () => {
      const [clients] = await Promise.all([agentsApi.clients(), agentsApi.refresh()]);
      return { clients };
    },
    render: ({ args, close }) => <AgentsDialog clients={args.clients} onUndo={onUndo} close={close} />,
  }),
];

/** In the status bar while agents are let in. */
export const AgentsStatus: React.FC = () => {
  const { access } = useAgents();
  if (access === "off") return null;
  return (
    <button className="status-item status-copy" title={access === "read" ? "Agents can look at this project" : "Agents can change this project"} onClick={() => void openDialog("agents")}>
      <Bot size={12} aria-hidden="true" /> AGENTS
    </button>
  );
};
