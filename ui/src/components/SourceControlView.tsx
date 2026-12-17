import React, { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  GitBranch,
  Eye,
  FolderDown,
  GitCommitHorizontal,
  Minus,
  Plus,
  RefreshCw,
  RotateCcw,
  Undo2,
  X,
} from "lucide-react";
import { vcsActions, relativeTime, useVcs, type VcsCommit, type VcsFile, type VcsFileStatus } from "../vcs/vcsStore";
import { vcsApi, type VcsStatePayload } from "../vcs/vcsApi";

const STATUS_TITLE: Record<VcsFileStatus, string> = {
  M: "Modified",
  A: "Added",
  D: "Deleted",
  U: "New",
};

interface SourceControlViewProps {
  /** Desktop app: pick a `.gnote` file to open. */
  onOpenProject?: () => void;
  /** Desktop app: save the open project as a `.gnote` file. */
  onSaveAs?: () => void;
}

const FileRow: React.FC<{ file: VcsFile }> = ({ file }) => {
  const slash = file.path.lastIndexOf("/");
  const dir = slash >= 0 ? file.path.slice(0, slash) : "";
  const name = slash >= 0 ? file.path.slice(slash + 1) : file.path;
  return (
    <div className={`sc-file ${file.status === "D" ? "deleted" : ""}`} title={`${file.path} · ${STATUS_TITLE[file.status]}`}>
      <span className="sc-file-name">{name}</span>
      <span className="sc-file-dir">{dir}</span>
      <span className="sc-file-actions">
        {!file.staged && (
          <button title="Discard changes" onClick={() => vcsActions.discard(file.path)}>
            <Undo2 size={12} />
          </button>
        )}
        {file.staged ? (
          <button title="Unstage changes" onClick={() => vcsActions.unstage(file.path)}>
            <Minus size={13} />
          </button>
        ) : (
          <button title="Stage changes" onClick={() => vcsActions.stage(file.path)}>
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

/** One saved version: click it to see what it changed, open it, restore it or save a copy. */
const VersionRow: React.FC<{ commit: VcsCommit; current: boolean; real: boolean }> = ({ commit, current, real }) => {
  const [open, setOpen] = useState(false);
  const [files, setFiles] = useState<VcsStatePayload["files"] | null>(null);
  const [confirmRestore, setConfirmRestore] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const full = commit.fullHash ?? commit.hash;

  useEffect(() => {
    if (!open || !real || files) return;
    vcsApi.versionChanges(full).then(setFiles, (e) => setNote(String(e)));
  }, [open, real, files, full]);

  const saveCopy = async () => {
    setNote(null);
    try {
      const dir = await vcsApi.pickDirectory();
      if (dir) setNote(`Saved ${await vcsApi.exportVersion(full, dir)}`);
    } catch (e) {
      setNote(String(e));
    }
  };

  return (
    <div className={`sc-version ${open ? "open" : ""} ${current ? "current" : ""}`}>
      <button className="sc-commit-row" aria-expanded={open} title={`${commit.hash} · ${commit.author}`} onClick={() => setOpen((o) => !o)}>
        <span className="sc-dot">{current ? <Eye size={13} /> : <GitCommitHorizontal size={13} />}</span>
        <span className="sc-commit-text">
          <span className="sc-commit-msg">{commit.message}</span>
          <span className="sc-commit-meta">
            {commit.hash} · {commit.author} · {relativeTime(commit.date)}
          </span>
        </span>
        {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
      </button>
      {open && real && (
        <div className="sc-version-body">
          {files?.map((f) => (
            <div className="sc-version-file" key={f.path} title={f.path}>
              <span className={`sc-status s-${f.status}`}>{f.status}</span>
              <span>{f.path}</span>
            </div>
          ))}
          {files?.length === 0 && <div className="sc-version-file">No file changes</div>}
          <div className="sc-version-actions">
            {!current && (
              <button title="Look at the project as it was in this version" onClick={() => void vcsActions.openVersion(full)}>
                <Eye size={12} />
                Open
              </button>
            )}
            {confirmRestore ? (
              <>
                <button
                  className="sc-confirm"
                  title="Bring this version back as changes to commit. Nothing is deleted from history."
                  onClick={() => {
                    setConfirmRestore(false);
                    void vcsActions.restore(full);
                  }}
                >
                  Confirm restore
                </button>
                <button title="Cancel" onClick={() => setConfirmRestore(false)}>
                  <X size={12} />
                </button>
              </>
            ) : (
              <button title="Make this the newest version again" onClick={() => setConfirmRestore(true)}>
                <RotateCcw size={12} />
                Restore
              </button>
            )}
            <button title="Save this version as a .gnote file in a folder you choose" onClick={() => void saveCopy()}>
              <FolderDown size={12} />
              Save copy…
            </button>
          </div>
          {note && <div className="sc-version-note">{note}</div>}
        </div>
      )}
    </div>
  );
};

const ErrorBar: React.FC<{ message: string }> = ({ message }) => (
  <div className="sc-error" role="alert">
    <span>{message}</span>
    <button title="Dismiss" onClick={() => vcsActions.dismissError()}>
      <X size={12} />
    </button>
  </div>
);

export const SourceControlView: React.FC<SourceControlViewProps> = ({ onOpenProject, onSaveAs }) => {
  const vcs = useVcs();
  const [message, setMessage] = useState("");
  const [branchMenu, setBranchMenu] = useState(false);
  const [newBranch, setNewBranch] = useState("");
  const menuRef = useRef<HTMLDivElement>(null);

  const staged = vcs.files.filter((f) => f.staged);
  const changes = vcs.files.filter((f) => !f.staged);
  const canCommit = message.trim().length > 0 && staged.length > 0 && !vcs.viewing;
  // The version the project is at: the open older one, or the newest on the branch.
  const currentVersion = vcs.viewing ?? (vcs.commits[0] ? (vcs.commits[0].fullHash ?? vcs.commits[0].hash) : null);

  useEffect(() => {
    if (!branchMenu) return;
    const close = (e: PointerEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) setBranchMenu(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [branchMenu]);

  const commit = async () => {
    if (await vcsActions.commit(message)) setMessage("");
  };

  // Edits happen in memory, so keep the list of changes fresh while this window is open.
  useEffect(() => {
    if (vcs.mode !== "real" || !vcs.file) return;
    void vcsActions.refresh(true);
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") void vcsActions.refresh(true);
    }, 2500);
    return () => window.clearInterval(id);
  }, [vcs.mode, vcs.file]);

  // Desktop app, project not saved as a file yet: there is nowhere to keep history.
  if (vcs.mode === "real" && !vcs.file) {
    return (
      <div className="sc">
        <div className="sc-onboard">
          <p>Save this project as a .gnote file to track changes and restore earlier versions. The history is kept inside the file.</p>
          <button className="sc-commit-btn" onClick={onSaveAs}>
            Save Project As…
          </button>
          <button className="sc-open-btn" onClick={onOpenProject}>
            Open Project…
          </button>
        </div>
        {vcs.error && <ErrorBar message={vcs.error} />}
      </div>
    );
  }

  return (
    <div className="sc">
      <div className="sc-top">
        <div className="sc-branch-wrap" ref={menuRef}>
          <button className="sc-branch" onClick={() => setBranchMenu((v) => !v)} title="Switch branch">
            <GitBranch size={13} />
            <span>{vcs.branch}</span>
            <ChevronDown size={12} />
          </button>
          {branchMenu && (
            <div className="sc-menu">
              {vcs.branches.map((b) => (
                <button
                  key={b}
                  className={b === vcs.branch ? "active" : ""}
                  onClick={() => {
                    if (b !== vcs.branch || vcs.viewing) void vcsActions.switchBranch(b);
                    setBranchMenu(false);
                  }}
                >
                  <GitBranch size={12} />
                  <span>{b}</span>
                  {b === vcs.branch && <Check size={12} />}
                </button>
              ))}
              <div className="sc-menu-sep" />
              <form
                className="sc-menu-new"
                onSubmit={async (e) => {
                  e.preventDefault();
                  if (await vcsActions.createBranch(newBranch)) {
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
        <button className="sc-icon" title="Refresh" onClick={() => vcsActions.refresh()}>
          <RefreshCw size={13} className={vcs.busy ? "spin" : ""} />
        </button>
      </div>

      {vcs.viewing && (
        <div className="sc-viewing" role="status">
          <span>
            You're looking at an older version ({vcs.viewing.slice(0, 7)}). To change it and keep the changes, create a branch.
          </span>
          <div>
            <button disabled={vcs.busy} onClick={() => void vcsActions.switchBranch(vcs.branch)}>
              Back to latest
            </button>
            <button disabled={vcs.busy} onClick={() => setBranchMenu(true)} onPointerDown={(e) => e.nativeEvent.stopPropagation()}>
              New branch from here
            </button>
          </div>
        </div>
      )}

      <div className="sc-commit">
        <textarea
          value={message}
          rows={2}
          spellCheck={false}
          placeholder={vcs.viewing ? "Create a branch to commit from this version" : `Message (Ctrl+Enter to commit on "${vcs.branch}")`}
          disabled={!!vcs.viewing}
          onChange={(e) => setMessage(e.target.value)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") void commit();
          }}
        />
        <button className="sc-commit-btn" disabled={!canCommit || vcs.busy} onClick={() => void commit()}>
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
              <button title="Unstage all changes" onClick={() => vcsActions.unstageAll()}>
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
                <button title="Discard all changes" onClick={() => vcsActions.discardAll()}>
                  <Undo2 size={12} />
                </button>
                <button title="Stage all changes" onClick={() => vcsActions.stageAll()}>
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
              {vcs.hasCommits || vcs.mode === "simulated"
                ? "No changes. Your project matches this version."
                : "Nothing to commit yet."}
            </div>
          )}
        </Section>

        <Section title="Versions" count={vcs.commits.length}>
          <div className="sc-graph">
            {vcs.commits.map((c) => {
              const full = c.fullHash ?? c.hash;
              return <VersionRow key={full} commit={c} real={vcs.mode === "real"} current={full === currentVersion} />;
            })}
          </div>
        </Section>
      </div>

      {vcs.error && <ErrorBar message={vcs.error} />}
      <div className="sc-note" title={vcs.file ?? ""}>
        {vcs.mode === "simulated" ? "Browser demo: version history is simulated here. The desktop app keeps it in your .gnote file." : vcs.file}
      </div>
    </div>
  );
};
