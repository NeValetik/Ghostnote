import React, { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  GitBranch,
  GitCommitHorizontal,
  Minus,
  Plus,
  RefreshCw,
  Undo2,
} from "lucide-react";
import { gitActions, relativeTime, useGit, type GitFile, type GitFileStatus } from "../git/gitStore";

const STATUS_TITLE: Record<GitFileStatus, string> = {
  M: "Modified",
  A: "Added",
  D: "Deleted",
  U: "Untracked",
};

const FileRow: React.FC<{ file: GitFile }> = ({ file }) => {
  const slash = file.path.lastIndexOf("/");
  const dir = slash >= 0 ? file.path.slice(0, slash) : "";
  const name = slash >= 0 ? file.path.slice(slash + 1) : file.path;
  return (
    <div className={`sc-file ${file.status === "D" ? "deleted" : ""}`} title={`${file.path} · ${STATUS_TITLE[file.status]}`}>
      <span className="sc-file-name">{name}</span>
      <span className="sc-file-dir">{dir}</span>
      <span className="sc-file-actions">
        {!file.staged && (
          <button title="Discard changes" onClick={() => gitActions.discard(file.path)}>
            <Undo2 size={12} />
          </button>
        )}
        {file.staged ? (
          <button title="Unstage changes" onClick={() => gitActions.unstage(file.path)}>
            <Minus size={13} />
          </button>
        ) : (
          <button title="Stage changes" onClick={() => gitActions.stage(file.path)}>
            <Plus size={13} />
          </button>
        )}
      </span>
      <span className={`sc-status s-${file.status}`}>{file.status}</span>
    </div>
  );
};

const Section: React.FC<{
  title: string;
  count: number;
  actions?: React.ReactNode;
  defaultOpen?: boolean;
  children: React.ReactNode;
}> = ({ title, count, actions, defaultOpen = true, children }) => {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className="sc-section">
      <div className="sc-section-head" onClick={() => setOpen((o) => !o)}>
        {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
        <span className="sc-section-title">{title}</span>
        <span className="sc-actions" onClick={(e) => e.stopPropagation()}>
          {actions}
        </span>
        <span className="sc-count">{count}</span>
      </div>
      {open && children}
    </div>
  );
};

export const SourceControlView: React.FC = () => {
  const git = useGit();
  const [message, setMessage] = useState("");
  const [branchMenu, setBranchMenu] = useState(false);
  const [newBranch, setNewBranch] = useState("");
  const menuRef = useRef<HTMLDivElement>(null);

  const staged = git.files.filter((f) => f.staged);
  const changes = git.files.filter((f) => !f.staged);
  const canCommit = message.trim().length > 0 && staged.length > 0;

  useEffect(() => {
    if (!branchMenu) return;
    const close = (e: PointerEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) setBranchMenu(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [branchMenu]);

  const commit = () => {
    if (gitActions.commit(message)) setMessage("");
  };

  return (
    <div className="sc">
      <div className="sc-top">
        <div className="sc-branch-wrap" ref={menuRef}>
          <button className="sc-branch" onClick={() => setBranchMenu((v) => !v)} title="Switch branch">
            <GitBranch size={13} />
            <span>{git.branch}</span>
            <ChevronDown size={12} />
          </button>
          {branchMenu && (
            <div className="sc-menu">
              {git.branches.map((b) => (
                <button
                  key={b}
                  className={b === git.branch ? "active" : ""}
                  onClick={() => {
                    gitActions.switchBranch(b);
                    setBranchMenu(false);
                  }}
                >
                  <GitBranch size={12} />
                  <span>{b}</span>
                  {b === git.branch && <Check size={12} />}
                </button>
              ))}
              <div className="sc-menu-sep" />
              <form
                className="sc-menu-new"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (gitActions.createBranch(newBranch)) {
                    setNewBranch("");
                    setBranchMenu(false);
                  }
                }}
              >
                <input
                  value={newBranch}
                  placeholder="New branch name"
                  onChange={(e) => setNewBranch(e.target.value)}
                  onKeyDown={(e) => e.stopPropagation()}
                />
                <button type="submit" disabled={!newBranch.trim()}>
                  Create
                </button>
              </form>
            </div>
          )}
        </div>
        <button className="sc-icon" title="Refresh" onClick={() => gitActions.refresh()}>
          <RefreshCw size={13} />
        </button>
      </div>

      <div className="sc-commit">
        <textarea
          value={message}
          rows={2}
          spellCheck={false}
          placeholder={`Message (Ctrl+Enter to commit on "${git.branch}")`}
          onChange={(e) => setMessage(e.target.value)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") commit();
          }}
        />
        <button className="sc-commit-btn" disabled={!canCommit} onClick={commit}>
          <Check size={14} />
          Commit
        </button>
      </div>

      <div className="sc-scroll">
        {staged.length > 0 && (
          <Section
            title="Staged Changes"
            count={staged.length}
            actions={
              <button title="Unstage all changes" onClick={() => gitActions.unstageAll()}>
                <Minus size={13} />
              </button>
            }
          >
            {staged.map((f) => (
              <FileRow key={f.path} file={f} />
            ))}
          </Section>
        )}

        <Section
          title="Changes"
          count={changes.length}
          actions={
            changes.length > 0 && (
              <>
                <button title="Discard all changes" onClick={() => gitActions.discardAll()}>
                  <Undo2 size={12} />
                </button>
                <button title="Stage all changes" onClick={() => gitActions.stageAll()}>
                  <Plus size={13} />
                </button>
              </>
            )
          }
        >
          {changes.map((f) => (
            <FileRow key={f.path} file={f} />
          ))}
          {changes.length === 0 && staged.length === 0 && <div className="sc-empty">No changes. Your project matches the last commit.</div>}
        </Section>

        <Section title="Graph" count={git.commits.length}>
          <div className="sc-graph">
            {git.commits.map((c) => (
              <div className="sc-commit-row" key={c.hash} title={`${c.hash} · ${c.author} · ${c.branch}`}>
                <span className="sc-dot">
                  <GitCommitHorizontal size={13} />
                </span>
                <span className="sc-commit-text">
                  <span className="sc-commit-msg">{c.message}</span>
                  <span className="sc-commit-meta">
                    {c.hash} · {relativeTime(c.date)}
                  </span>
                </span>
              </div>
            ))}
          </div>
        </Section>
      </div>

      <div className="sc-note">Preview: Git is simulated for now. See docs/GIT_NATIVE.md.</div>
    </div>
  );
};
