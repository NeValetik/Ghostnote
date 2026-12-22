import React, { useEffect, useMemo, useRef, useState } from "react";
import { Check, Search } from "lucide-react";
import { defineDialog } from "../dialogs/dialogStore";
import { formatShortcut } from "./keybindings";
import { listActions, runAction, type Action } from "./actions";
import { searchItems } from "./search";

const RECENT_KEY = "ghostnote.recentActions";
const MAX_SHOWN = 60;

function recentIds(): string[] {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(list) ? list.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function remember(id: string) {
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify([id, ...recentIds().filter((r) => r !== id)].slice(0, 6)));
  } catch {
    /* storage unavailable: nothing is remembered */
  }
}

/** Finds any command, window or setting by name and opens it, at the right field if it has one. */
const CommandSearch: React.FC<{ onClose: () => void }> = ({ onClose }) => {
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const actions = useMemo(listActions, []);
  const recent = useMemo(recentIds, []);

  const shown = useMemo(() => {
    // A leading ">" is a habit from VS Code; everything is in one list here.
    const text = query.replace(/^\s*>/, "");
    if (text.trim()) return searchItems(actions, text).slice(0, MAX_SHOWN);
    const first = recent.map((id) => actions.find((a) => a.id === id)).filter((a): a is Action => !!a);
    return [...first, ...actions.filter((a) => !first.includes(a) && !a.id.includes("#"))].slice(0, MAX_SHOWN);
  }, [actions, recent, query]);

  useEffect(() => {
    listRef.current?.children[at]?.scrollIntoView({ block: "nearest" });
  }, [at, shown]);

  const run = (action: Action | undefined) => {
    if (!action) return;
    remember(action.id);
    onClose();
    void runAction(action.id);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    e.stopPropagation();
    if (e.key === "Escape") onClose();
    else if (e.key === "Enter") run(shown[at]);
    else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (shown.length > 0) setAt((i) => (i + (e.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length);
    } else if (e.key === "Tab") e.preventDefault();
  };

  return (
    <div className="cmd-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="cmd" role="dialog" aria-modal="true" aria-label="Search" onKeyDown={onKeyDown}>
        <label className="cmd-input">
          <Search size={15} aria-hidden="true" />
          <input
            autoFocus
            value={query}
            placeholder="Search commands, windows and settings"
            spellCheck={false}
            role="combobox"
            aria-expanded="true"
            aria-controls="cmd-list"
            aria-activedescendant={shown[at] ? `cmd-${at}` : undefined}
            onChange={(e) => {
              setQuery(e.target.value);
              setAt(0);
            }}
          />
        </label>
        <div className="cmd-list" id="cmd-list" role="listbox" ref={listRef}>
          {shown.map((a, i) => (
            <button
              key={a.id}
              id={`cmd-${i}`}
              role="option"
              aria-selected={i === at}
              tabIndex={-1}
              className={i === at ? "active" : ""}
              onMouseMove={() => setAt(i)}
              onClick={() => run(a)}
            >
              <span className="cmd-group">{a.group}</span>
              <span className="cmd-title">{a.title}</span>
              {a.checked && <Check size={13} aria-label="On" />}
              {a.shortcut && <kbd>{formatShortcut(a.shortcut)}</kbd>}
            </button>
          ))}
          {shown.length === 0 && <div className="cmd-empty">Nothing matches “{query}”</div>}
        </div>
      </div>
    </div>
  );
};

export const searchDialogs = [
  defineDialog({ id: "search", title: "Search", hidden: true, render: ({ close }) => <CommandSearch onClose={close} /> }),
];
