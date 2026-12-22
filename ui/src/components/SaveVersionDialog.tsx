import React, { useEffect, useState } from "react";
import { History, X } from "lucide-react";
import { vcsApi } from "../vcs/vcsApi";
import { vcsActions } from "../vcs/vcsStore";

const DIR_KEY = "ghostnote.versionDir";

function folderOf(file: string): string {
  const i = Math.max(file.lastIndexOf("/"), file.lastIndexOf("\\"));
  return i > 0 ? file.slice(0, i) : file;
}

interface Props {
  /** The open project's `.gnote` file; its folder is the first suggestion for the copy. */
  file: string;
  onSaved: (message: string) => void;
  onClose: () => void;
}

/** File > Save version: names the version and picks the directory for a copy of it. */
export const SaveVersionDialog: React.FC<Props> = ({ file, onSaved, onClose }) => {
  const [name, setName] = useState("");
  const [copy, setCopy] = useState(true);
  const [dir, setDir] = useState(() => localStorage.getItem(DIR_KEY) || folderOf(file));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // The dialog owns the keyboard: typing must not play notes or trigger shortcuts.
      e.stopPropagation();
      if (e.key === "Escape" && !busy) onClose();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [busy, onClose]);

  const choose = async () => {
    const picked = await vcsApi.pickDirectory();
    if (picked) setDir(picked);
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (busy || !name.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const r = await vcsActions.saveVersion(name.trim(), copy ? dir : null);
      if (copy) localStorage.setItem(DIR_KEY, dir);
      onSaved(r.copy ? `Version saved, with a copy at ${r.copy}` : "Version saved");
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setBusy(false);
    }
  };

  return (
    <div className="gitreq-backdrop">
      <form className="gitreq savever" role="dialog" aria-modal="true" aria-labelledby="savever-title" onSubmit={submit}>
        <div className="gitreq-titlebar">
          <span className="gitreq-titlebar-mark" aria-hidden="true" />
          <span>Save version</span>
        </div>
        <div className="gitreq-main">
          <span className="gitreq-ico" aria-hidden="true">
            <History size={28} />
          </span>
          <div className="gitreq-content">
            <h2 id="savever-title" className="gitreq-title">
              Save this version of the song
            </h2>
            <p className="gitreq-text">It is added to the project's history, where you can see it and open it again later.</p>
            <label className="savever-field" data-field="name">
              <span>Name</span>
              <input type="text" value={name} autoFocus placeholder="e.g. chorus with new bass" onChange={(e) => setName(e.target.value)} />
            </label>
            <label className="savever-check">
              <input type="checkbox" checked={copy} onChange={(e) => setCopy(e.target.checked)} />
              <span>Also save it as a .gnote file in this directory</span>
            </label>
            {copy && (
              <div className="savever-dir">
                <code>{dir}</code>
                <button type="button" className="gitreq-btn" onClick={() => void choose()} disabled={busy}>
                  Choose…
                </button>
              </div>
            )}
            {error && <div className="gitreq-error">{error}</div>}
          </div>
        </div>
        <div className="gitreq-foot">
          <span className="gitreq-hint" />
          <button type="button" className="gitreq-btn" onClick={onClose} disabled={busy}>
            <X size={12} /> Cancel
          </button>
          <button type="submit" className="gitreq-btn default" disabled={busy || !name.trim()}>
            Save version
          </button>
        </div>
      </form>
    </div>
  );
};
