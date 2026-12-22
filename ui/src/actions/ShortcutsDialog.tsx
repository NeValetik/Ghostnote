import React, { useMemo, useState } from "react";
import { Pencil, RotateCcw, Search, X } from "lucide-react";
import { DialogShell } from "../dialogs/DialogShell";
import { defineDialog } from "../dialogs/dialogStore";
import { allCommands, type AppCommand } from "./commandStore";
import { chordOf, conflictsOf, formatShortcut, resetBinding, resetBindings, setBinding, shortcutsOf, useOwnBindings } from "./keybindings";
import { searchItems } from "./search";

/** Listens for the new keys of one command. */
const Recorder: React.FC<{ command: AppCommand; onDone: () => void }> = ({ command, onDone }) => {
  const [chord, setChord] = useState<string | null>(null);
  const clash = chord ? conflictsOf(command.id, [chord]) : [];
  return (
    <div
      className="keys-record"
      role="textbox"
      aria-label={`New shortcut for ${command.title}`}
      tabIndex={0}
      ref={(el) => el?.focus()}
      onBlur={onDone}
      onKeyDown={(e) => {
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") return onDone();
        if (e.key === "Enter" && chord) {
          setBinding(command.id, chord);
          return onDone();
        }
        const next = chordOf(e.nativeEvent);
        if (next) setChord(next);
      }}
    >
      {chord ? <kbd>{formatShortcut(chord)}</kbd> : <span>Press the keys</span>}
      <span className="keys-record-note">
        {clash.length > 0 ? `Also used by ${clash.map((c) => c.title).join(", ")}. ` : ""}
        {chord ? "Enter to keep, Esc to cancel" : "Esc to cancel"}
      </span>
    </div>
  );
};

const ShortcutsDialog: React.FC<{ onClose: () => void }> = ({ onClose }) => {
  const own = useOwnBindings();
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const commands = useMemo(() => allCommands().filter((c) => !c.hidden || c.shortcut), []);
  const shown = useMemo(() => {
    const items = commands.map((c) => ({ command: c, title: c.title, group: c.group, keywords: `${c.keywords ?? ""} ${c.id} ${shortcutsOf(c).map((s) => `${s} ${formatShortcut(s)}`).join(" ")}` }));
    const list = (query.trim() ? searchItems(items, query) : items).map((i) => i.command);
    return query.trim() ? list : [...list.filter((c) => shortcutsOf(c).length > 0), ...list.filter((c) => shortcutsOf(c).length === 0)];
  }, [commands, query, own]);

  return (
    <DialogShell
      title="Keyboard shortcuts"
      width={760}
      className="keys-dialog"
      onClose={onClose}
      hint="Double-click a row to change its keys. Z–M and Q–I play notes, [ and ] change the octave."
      footer={
        <button className="gitreq-btn" disabled={Object.keys(own).length === 0} onClick={resetBindings}>
          Reset all
        </button>
      }
    >
      <label className="set-search">
        <Search size={14} aria-hidden="true" />
        <input autoFocus value={query} data-field="search" placeholder="Search by command or keys" spellCheck={false} onChange={(e) => setQuery(e.target.value)} />
      </label>
      <div className="keys-table" role="table" aria-label="Keyboard shortcuts">
        <div className="keys-tr keys-th" role="row">
          <span role="columnheader">Command</span>
          <span role="columnheader">Keys</span>
          <span role="columnheader">Source</span>
          <span />
        </div>
        {shown.map((c) => {
          const keys = shortcutsOf(c);
          const clash = conflictsOf(c.id, keys);
          return (
            <div key={c.id} className="keys-tr" role="row" data-field={c.id} onDoubleClick={() => setEditing(c.id)}>
              <span role="cell">
                <span className="keys-group">{c.group}</span> {c.title}
              </span>
              {editing === c.id ? (
                <Recorder command={c} onDone={() => setEditing(null)} />
              ) : (
                <>
                  <span role="cell" className="keys-list">
                    {keys.map((k) => (
                      <kbd key={k}>{formatShortcut(k)}</kbd>
                    ))}
                    {clash.length > 0 && <span className="keys-clash">also {clash[0].title}</span>}
                  </span>
                  <span role="cell" className="keys-source">
                    {c.id in own ? "You" : keys.length > 0 ? "Default" : ""}
                  </span>
                  <span role="cell" className="keys-tools">
                    <button className="icon-btn" title="Change keys" aria-label={`Change keys for ${c.title}`} onClick={() => setEditing(c.id)}>
                      <Pencil size={12} />
                    </button>
                    {keys.length > 0 && (
                      <button className="icon-btn" title="Remove keys" aria-label={`Remove keys from ${c.title}`} onClick={() => setBinding(c.id, "")}>
                        <X size={12} />
                      </button>
                    )}
                    {c.id in own && (
                      <button className="icon-btn" title="Back to default" aria-label={`Default keys for ${c.title}`} onClick={() => resetBinding(c.id)}>
                        <RotateCcw size={12} />
                      </button>
                    )}
                  </span>
                </>
              )}
            </div>
          );
        })}
        {shown.length === 0 && <div className="cmd-empty">Nothing matches “{query}”</div>}
      </div>
    </DialogShell>
  );
};

export const shortcutDialogs = [
  defineDialog({
    id: "shortcuts",
    title: "Keyboard shortcuts",
    keywords: "keys hotkeys keybindings горячие клавиши сочетания",
    render: ({ close }) => <ShortcutsDialog onClose={close} />,
  }),
];
