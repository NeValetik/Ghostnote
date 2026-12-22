import React, { useEffect, useState } from "react";
import { Check, Copy, Undo2 } from "lucide-react";
import { DialogShell } from "../dialogs/DialogShell";
import { useEditHistory } from "../history";
import { agentsApi, useAgents, type AgentAccess, type AgentClient } from "./agentsStore";
import "./agents.css";

const LEVELS: { id: AgentAccess; label: string; text: string }[] = [
  { id: "off", label: "Off", text: "No program can reach Ghostnote." },
  { id: "read", label: "Look only", text: "Agents can read and measure the open project, but not change it." },
  { id: "change", label: "Can edit", text: "Agents can also change the open project. Every change is a step in Edit history that you can undo." },
];

const EXAMPLES = ["Add a hi-hat that makes this beat less stiff", "Write a bass line that follows the chords in this pattern", "Arrange my patterns into a two-minute song", "Why does my mix sound quiet?"];

const TOOLS: Record<string, string> = {
  state: "Looked at the project",
  edit: "Changed the project",
  compose: "Wrote a song",
  listen: "Listened to the song",
  actions: "Looked at the commands",
  run: "Used a command",
};

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const time = (t: number) => new Date(t).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

const CopyButton: React.FC<{ text: string; label: string }> = ({ text, label }) => {
  const [done, setDone] = useState(false);
  return (
    <button
      className="icon-btn"
      title={label}
      aria-label={label}
      onClick={() =>
        void navigator.clipboard.writeText(text).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        })
      }
    >
      {done ? <Check size={13} /> : <Copy size={13} />}
    </button>
  );
};

const ClientRow: React.FC<{ client: AgentClient; onConnected: (all: AgentClient[]) => void }> = ({ client, onConnected }) => {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const connect = async () => {
    setBusy(true);
    setProblem(null);
    try {
      onConnected(await agentsApi.connect(client.id));
    } catch (e) {
      setProblem(message(e));
    }
    setBusy(false);
  };
  return (
    <li>
      <div className="agents-client">
        <strong>{client.label}</strong>
        <span className="agents-note">{client.connected ? "Connected" : client.installed ? "" : "Not found on this computer"}</span>
        <button className="gitreq-btn" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Hide" : client.connected ? "Details" : "Connect…"}
        </button>
      </div>
      {open && (
        <div className="agents-change">
          <p>{client.file ? `Adds this to ${client.file}. The old file is kept beside it as .bak.` : "Runs this command:"}</p>
          <div className="agents-code">
            <pre>{client.change}</pre>
            <CopyButton text={client.change} label="Copy" />
          </div>
          {problem && <p role="alert" className="agents-problem">{problem}</p>}
          {client.connected ? (
            <p>{client.then}</p>
          ) : (
            <button className="gitreq-btn default" disabled={busy || !client.installed} onClick={() => void connect()}>
              {busy ? "Connecting…" : client.file ? "Add it" : "Run it"}
            </button>
          )}
        </div>
      )}
    </li>
  );
};

export const AgentsDialog: React.FC<{ clients: AgentClient[]; onUndo: () => void; close: () => void }> = ({ clients: first, onUndo, close }) => {
  const { access, calls } = useAgents();
  const { entries, index } = useEditHistory();
  const [clients, setClients] = useState(first);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => setClients(first), [first]);
  const choose = (level: AgentAccess) => {
    setProblem(null);
    agentsApi.setAccess(level).catch((e) => setProblem(message(e)));
  };

  return (
    <DialogShell title="Agents" width={600} onClose={close} footer={<button className="gitreq-btn" onClick={close}>Close</button>}>
      <p className="agents-lead">Let Claude Code, or another assistant that speaks MCP, work in the project you have open. You see each change as it happens.</p>

      <section data-field="access">
        <h3>Allow agents</h3>
        <div className="seg" role="group" aria-label="Allow agents">
          {LEVELS.map((l) => (
            <button key={l.id} className={access === l.id ? "active" : ""} aria-pressed={access === l.id} onClick={() => choose(l.id)}>
              {l.label}
            </button>
          ))}
        </div>
        <p>{LEVELS.find((l) => l.id === access)?.text} The connection stays on this computer; what an agent reads goes to the service it runs on.</p>
        {problem && <p role="alert" className="agents-problem">{problem}</p>}
      </section>

      <section data-field="connect">
        <h3>Connect an agent</h3>
        <ul className="agents-list">
          {clients.map((c) => (
            <ClientRow key={c.id} client={c} onConnected={setClients} />
          ))}
        </ul>
      </section>

      <section>
        <h3>Things to ask</h3>
        <ul className="agents-examples">
          {EXAMPLES.map((e) => (
            <li key={e}>
              <span>{e}</span>
              <CopyButton text={e} label="Copy" />
            </li>
          ))}
        </ul>
      </section>

      <section data-field="activity">
        <div className="agents-head">
          <h3>Activity</h3>
          <button className="gitreq-btn" disabled={!entries[index]?.agent} onClick={onUndo} title="Goes back to your own last edit">
            <Undo2 size={12} /> Undo agent changes
          </button>
        </div>
        {calls.length === 0 ? (
          <p>Nothing yet. What agents do is listed here.</p>
        ) : (
          <ul className="agents-calls">
            {calls.map((c) => (
              <li key={c.id}>
                <span className="agents-time">{time(c.time)}</span>
                <span>
                  {c.client}: {TOOLS[c.tool] ?? c.tool}
                  {c.error && <em>{c.error}</em>}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </DialogShell>
  );
};
