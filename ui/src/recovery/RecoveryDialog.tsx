import React, { useState } from "react";
import { DialogShell } from "../dialogs/DialogShell";
import { recoveryApi, type RecoveredProject, type RecoveryEntry } from "./recoveryApi";
import "./recovery.css";

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

interface Props {
  entries: RecoveryEntry[];
  onRestored: (result: RecoveredProject) => void;
  close: () => void;
}

export const RecoveryDialog: React.FC<Props> = ({ entries, onRestored, close }) => {
  const [left, setLeft] = useState(entries);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
    setBusy(false);
  };
  const restore = (id: string) =>
    attempt(async () => {
      const result = await recoveryApi.restore(id);
      close();
      onRestored(result);
    });
  const discard = (id: string) =>
    attempt(async () => {
      await recoveryApi.discard(id);
      setConfirming(null);
      setLeft((cur) => cur.filter((e) => e.id !== id));
    });

  return (
    <DialogShell
      title="Recover unsaved work"
      onClose={close}
      width={520}
      busy={busy}
      footer={
        <button className="gitreq-btn" onClick={close} disabled={busy}>
          {left.length > 0 ? "Not now" : "Close"}
        </button>
      }
    >
      <p className="recov-lead">
        {left.length > 0
          ? "Ghostnote closed with changes that were not saved. Restoring opens them in place of the current project, and nothing is written to your file until you save."
          : "There is no unsaved work to recover."}
      </p>
      <ul className="recov-list" data-field="copies">
        {left.map((e) => (
          <li key={e.id}>
            <span className="recov-text">
              <strong>{e.name}</strong>
              <span>{when(e.saved_at)}</span>
              <span className="recov-file" title={e.file ?? undefined}>
                {e.file ?? "Never saved to a file"}
              </span>
            </span>
            {confirming === e.id ? (
              <>
                <button className="gitreq-btn" onClick={() => void discard(e.id)} disabled={busy}>
                  Delete for good
                </button>
                <button className="gitreq-btn" onClick={() => setConfirming(null)} disabled={busy}>
                  Keep
                </button>
              </>
            ) : (
              <>
                <button className="gitreq-btn" onClick={() => setConfirming(e.id)} disabled={busy}>
                  Delete…
                </button>
                <button className="gitreq-btn default" onClick={() => void restore(e.id)} disabled={busy}>
                  Restore
                </button>
              </>
            )}
          </li>
        ))}
      </ul>
      {error && (
        <div className="gitreq-error" role="alert">
          {error}
        </div>
      )}
    </DialogShell>
  );
};
