import React, { useEffect, useState } from "react";
import { FolderOpen, FolderPlus, X } from "lucide-react";
import { dawBridge } from "../bridge";
import type { PluginFolder, PluginFolders, RescanResult } from "../types";

interface Props {
  /** Called whenever the folders change, with the plugins found by the new search. */
  onScanned: (scan: RescanResult) => void;
  onClose: () => void;
}

/** Where plugins are searched for: the built-in folders, and the ones the user adds. */
export const PluginFoldersDialog: React.FC<Props> = ({ onScanned, onClose }) => {
  const [folders, setFolders] = useState<PluginFolder[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    dawBridge.pluginFolders().then(
      (f) => alive && setFolders(f),
      (e) => alive && setError(String(e)),
    );
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && !busy && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, onClose]);

  const apply = async (change: Promise<PluginFolders | null>) => {
    setBusy(true);
    setError(null);
    try {
      const res = await change;
      if (res) {
        setFolders(res.folders);
        onScanned(res.scan);
      }
    } catch (e) {
      setError(typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const added = (folders ?? []).filter((f) => !f.builtin);
  const builtin = (folders ?? []).filter((f) => f.builtin);

  const row = (f: PluginFolder) => (
    <li key={f.path} className="plugreq-row">
      <div className="plugreq-main">
        <span className="plugreq-name pf-path" title={f.path}>
          {f.path}
        </span>
        <span className="plugreq-meta">
          {!f.exists ? "Folder not found" : f.found === 1 ? "1 plugin" : `${f.found} plugins`}
        </span>
      </div>
      {f.builtin ? (
        <span className="plugreq-status">Always searched</span>
      ) : (
        <button
          className="gitreq-btn plugreq-install"
          onClick={() => void apply(dawBridge.removePluginFolder(f.path))}
          disabled={busy}
          title="Stop searching this folder"
        >
          <X size={12} />
          Remove
        </button>
      )}
    </li>
  );

  return (
    <div className="gitreq-backdrop">
      <div className="gitreq plugreq" role="dialog" aria-modal="true" aria-labelledby="pf-title">
        <div className="gitreq-titlebar">
          <span className="gitreq-titlebar-mark" aria-hidden="true" />
          Ghostnote
          <button className="plugreq-x" onClick={onClose} disabled={busy} aria-label="Close" title="Close">
            <X size={13} />
          </button>
        </div>

        <div className="gitreq-main">
          <span className="gitreq-ico" aria-hidden="true">
            <FolderOpen size={26} strokeWidth={1.75} />
          </span>
          <div className="gitreq-content">
            <h2 id="pf-title" className="gitreq-title">
              Plugin folders
            </h2>
            <p className="gitreq-text">
              Ghostnote looks for VST2 and VST3 plugins in these folders, including the folders inside them. Add the
              folder where your plugins are installed.
            </p>

            <div className="pf-heading">Your folders</div>
            <ul className="plugreq-list pf-list">
              {folders === null ? (
                <li className="plugreq-row">
                  <span className="plugreq-meta">Looking…</span>
                </li>
              ) : added.length === 0 ? (
                <li className="plugreq-row">
                  <span className="plugreq-meta">None yet. Use “Add folder…” below.</span>
                </li>
              ) : (
                added.map(row)
              )}
            </ul>

            {builtin.length > 0 && (
              <>
                <div className="pf-heading">Searched automatically</div>
                <ul className="plugreq-list pf-list pf-builtin">{builtin.map(row)}</ul>
              </>
            )}
            {error && <div className="gitreq-error">{error}</div>}
          </div>
        </div>

        <div className="gitreq-foot">
          <span className="gitreq-hint">{busy ? "Searching…" : "Changes are saved and searched straight away."}</span>
          <button className="gitreq-btn" onClick={onClose} disabled={busy}>
            Close
          </button>
          <button data-field="add" className="gitreq-btn default" onClick={() => void apply(dawBridge.addPluginFolder())} disabled={busy} autoFocus>
            <FolderPlus size={12} />
            Add folder…
          </button>
        </div>
      </div>
    </div>
  );
};
