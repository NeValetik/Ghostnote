import React, { useEffect, useRef } from "react";
import { GitBranch, Redo2, Undo2 } from "lucide-react";
import { runCommand } from "../actions/commandStore";
import { editHistory, useEditHistory } from "./index";
import type { Project } from "../types";

const time = (t: number) => new Date(t).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });

/** Every edit since the project was opened. Click one to go back, or forward, to it. */
export const EditHistoryView: React.FC<{ onProject: (p: Project) => void; onProblem: (e: unknown) => void }> = ({ onProject, onProblem }) => {
  const { entries, index } = useEditHistory();
  const currentRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    currentRef.current?.scrollIntoView({ block: "nearest" });
  }, [index, entries.length]);

  const go = (i: number) => void editHistory.goTo(i).then((p) => p && onProject(p), onProblem);

  return (
    <div className="edits edit-history">
      <div className="edits-bar">
        <button className="icon-btn" disabled={index <= 0} onClick={() => runCommand("edit.undo")} title="Undo">
          <Undo2 size={13} /> Undo
        </button>
        <button className="icon-btn" disabled={index >= entries.length - 1} onClick={() => runCommand("edit.redo")} title="Redo">
          <Redo2 size={13} /> Redo
        </button>
        <span className="edits-space" />
        <button className="icon-btn" onClick={() => runCommand("view.git")} title="Versions saved inside the project file">
          <GitBranch size={13} /> Versions
        </button>
      </div>
      <div className="edits-list">
        {entries
          .map((e, i) => (
            <button
              key={e.id}
              ref={i === index ? currentRef : undefined}
              className={`edits-row ${i === index ? "current" : ""} ${i > index ? "undone" : ""}`}
              aria-current={i === index}
              onClick={() => go(i)}
            >
              <span className="edits-label">{e.label}</span>
              <span className="edits-time">{time(e.time)}</span>
            </button>
          ))
          .reverse()}
      </div>
    </div>
  );
};
