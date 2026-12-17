import React, { useState } from "react";
import { AlertTriangle, Check, Copy, RefreshCw } from "lucide-react";
import { gitApi, type GitCheck } from "../git/gitApi";

interface Props {
  check: GitCheck;
  onRecheck: () => Promise<void>;
}

/**
 * Shown over everything when Git is missing or too old. Ghostnote saves projects as folders and
 * keeps their history with Git, so the app asks for it up front instead of failing later.
 * There is no way to dismiss it: it goes away once Git is found.
 */
export const GitRequiredDialog: React.FC<Props> = ({ check, onRecheck }) => {
  const [checking, setChecking] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const tooOld = check.installed && !check.meets_minimum;

  const recheck = async () => {
    setChecking(true);
    await onRecheck();
    // Keep the spinner visible long enough to read as "I looked".
    setTimeout(() => setChecking(false), 400);
  };

  const copy = async (command: string) => {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(command);
      setTimeout(() => setCopied((c) => (c === command ? null : c)), 1500);
    } catch {
      /* the command is selectable text, too */
    }
  };

  const download = async () => {
    setError(null);
    try {
      await gitApi.openUrl(check.download_url);
    } catch (e) {
      setError(typeof e === "string" ? e : "Could not open your browser. Visit git-scm.com/downloads.");
    }
  };

  return (
    <div className="gitreq-backdrop">
      <div className="gitreq" role="alertdialog" aria-modal="true" aria-labelledby="gitreq-title" aria-describedby="gitreq-body">
        <div className="gitreq-titlebar">
          <span className="gitreq-titlebar-mark" aria-hidden="true" />
          Ghostnote
        </div>

        <div className="gitreq-main">
          <span className="gitreq-ico" aria-hidden="true">
            <AlertTriangle size={26} strokeWidth={1.75} />
          </span>
          <div className="gitreq-content">
            <h2 id="gitreq-title" className="gitreq-title">
              {tooOld ? "Git needs an update" : "Git is required"}
            </h2>
            <p id="gitreq-body" className="gitreq-text">
              {tooOld
                ? `Found Git ${check.version}, but Ghostnote needs ${check.minimum} or newer.`
                : "Ghostnote saves projects as folders and keeps their history with Git."}{" "}
              Install Git {check.minimum} or newer; Ghostnote will notice on its own.
            </p>

            <div className="gitreq-or">Terminal</div>
            <ul className="gitreq-cmds">
              {check.commands.map((c) => (
                <li key={c.command}>
                  <span className="gitreq-cmd-label">{c.label}</span>
                  <code>{c.command}</code>
                  <button className="gitreq-copy" onClick={() => copy(c.command)} title="Copy" aria-label={`Copy ${c.command}`}>
                    {copied === c.command ? <Check size={13} /> : <Copy size={13} />}
                  </button>
                </li>
              ))}
            </ul>
            {error && <div className="gitreq-error">{error}</div>}
          </div>
        </div>

        <div className="gitreq-foot">
          <span className="gitreq-hint">You may need to restart Ghostnote after installing.</span>
          <button className="gitreq-btn" onClick={recheck} disabled={checking}>
            {checking && <RefreshCw size={12} className="spin" />}
            Check Again
          </button>
          <button className="gitreq-btn default" onClick={download} autoFocus>
            Download Git…
          </button>
        </div>
      </div>
    </div>
  );
};
