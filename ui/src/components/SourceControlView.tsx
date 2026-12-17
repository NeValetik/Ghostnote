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
  RotateCcw,
  Undo2,
  X,
} from "lucide-react";
import { gitActions, relativeTime, useGit, type GitFile, type GitFileStatus } from "../git/gitStore";

const STATUS_TITLE: Record<GitFileStatus, string> = {
  M: "Modified",
  A: "Added",
  D: "Deleted",
  U: "Untracked",
  R: "Renamed",
  C: "Conflict",
};

interface SourceControlViewProps {
  /** Desktop app: pick a project folder to open. */
  onOpenFolder?: () => void;
  /** Desktop app: save the open project as a folder under Git. */
  onSaveAsFolder?: () => void;
}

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

const ErrorBar: React.FC<{ message: string }> = ({ message }) => (
  <div className="sc-error" role="alert">
    <span>{message}</span>
    <button title="Dismiss" onClick={() => gitActions.dismissError()}>
      <X size={12} />
    </button>
  </div>
);

export const SourceControlView: React.FC<SourceControlViewProps> = ({ onOpenFolder, onSaveAsFolder }) => {
  const git = useGit();
  const [message, setMessage] = useState("");
  const [confirmRestore, setConfirmRestore] = useState<string | null>(null);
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

  const commit = async () => {
    if (await gitActions.commit(message)) setMessage("");
  };

  // The project lives in memory until it is written to its folder, so keep the list of changes fresh
  // while this window is open.
  useEffect(() => {
    if (git.mode !== "real" || !git.isRepo) return;
    void gitActions.refresh(true);
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") void gitActions.refresh(true);
    }, 2500);
    return () => window.clearInterval(id);
  }, [git.mode, git.isRepo, git.projectDir]);

  // 1. Desktop app, project not in a folder yet.
  if (git.mode === "real" && !git.projectDir) {
    return (
      <div className="sc">
        <div className="sc-onboard">
          <p>This project is not in a folder yet. Save it as a project folder to track changes with Git and restore earlier versions.</p>
          <button className="sc-commit-btn" onClick={onSaveAsFolder}>
            Save as Project Folder…
          </button>
          <button className="sc-open-btn" onClick={onOpenFolder}>
            Open Project Folder…
          </button>
        </div>
        {git.error && <ErrorBar message={git.error} />}
      </div>
    );
  }

  // 2. A folder that is not a Git repository yet.
  if (git.mode === "real" && !git.isRepo) {
    return (
      <div className="sc">
        <div className="sc-onboard">
          <p>The folder you opened is not a Git repository yet.</p>
          <p className="sc-path" title={git.projectDir ?? ""}>
            {git.projectDir}
          </p>
          <button className="sc-commit-btn" disabled={git.busy} onClick={() => gitActions.initRepo()}>
            Initialize Repository
          </button>
        </div>
        {git.error && <ErrorBar message={git.error} />}
      </div>
    );
  }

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
                    if (b !== git.branch) void gitActions.switchBranch(b);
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
                onSubmit={async (e) => {
                  e.preventDefault();
                  if (await gitActions.createBranch(newBranch)) {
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
          <RefreshCw size={13} className={git.busy ? "spin" : ""} />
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
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") void commit();
          }}
        />
        <button className="sc-commit-btn" disabled={!canCommit || git.busy} onClick={() => void commit()}>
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
          {changes.length === 0 && staged.length === 0 && (
            <div className="sc-empty">
              {git.hasCommits || git.mode === "simulated"
                ? "No changes. Your project matches the last checkpoint."
                : "Nothing to commit yet."}
            </div>
          )}
        </Section>

        <Section title="Graph" count={git.commits.length}>
          <div className="sc-graph">
            {git.commits.map((c, i) => {
              const full = c.fullHash ?? c.hash;
              return (
                <div className="sc-commit-row" key={full} title={`${c.hash} · ${c.author} · ${c.branch}`}>
                  <span className="sc-dot">
                    <GitCommitHorizontal size={13} />
                  </span>
                  <span className="sc-commit-text">
                    <span className="sc-commit-msg">{c.message}</span>
                    <span className="sc-commit-meta">
                      {c.hash} · {c.author} · {relativeTime(c.date)}
                    </span>
                  </span>
                  {git.mode === "real" && i > 0 && (
                    <span className="sc-row-actions">
                      {confirmRestore === full ? (
                        <>
                          <button
                            className="sc-confirm"
                            title="Make the project match this checkpoint. Nothing is deleted from history."
                            onClick={() => {
                              setConfirmRestore(null);
                              void gitActions.restore(full);
                            }}
                          >
                            Restore
                          </button>
                          <button title="Cancel" onClick={() => setConfirmRestore(null)}>
                            <X size={12} />
                          </button>
                        </>
                      ) : (
                        <button title="Restore this version" onClick={() => setConfirmRestore(full)}>
                          <RotateCcw size={12} />
                        </button>
                      )}
                    </span>
                  )}
                </div>
              );
            })}
          </div>
        </Section>
      </div>

      {git.error && <ErrorBar message={git.error} />}
      {git.mode === "real" && git.check && !git.check.lfs && (
        <div className="sc-note">Git LFS is not installed, so audio files are stored as normal files.</div>
      )}
      <div className="sc-note" title={git.projectDir ?? ""}>
        {git.mode === "simulated" ? "Browser demo: Git is simulated here. The desktop app uses your real Git." : git.projectDir}
      </div>
    </div>
  );
};
