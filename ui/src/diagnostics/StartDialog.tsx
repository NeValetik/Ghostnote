import React, { useState } from "react";
import { DialogShell } from "../dialogs/DialogShell";
import { diagnosticsApi, message, type StartStatus } from "./diagnosticsApi";

/** After a crash: how to go on. Closing it stays in safe mode, which is how Ghostnote started. */
export const StartDialog: React.FC<{ status: StartStatus; close: () => void }> = ({ status, close }) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const normally = async () => {
    setBusy(true);
    try {
      await diagnosticsApi.setSafeMode(false);
      close();
    } catch (e) {
      setError(message(e));
      setBusy(false);
    }
  };
  return (
    <DialogShell
      title={status.crashed ? "Ghostnote crashed last time" : "Ghostnote didn't close properly"}
      width={480}
      busy={busy}
      onClose={close}
      footer={
        <>
          <button className="gitreq-btn" disabled={busy} onClick={close}>
            Safe mode
          </button>
          <button className="gitreq-btn default" disabled={busy} onClick={() => void normally()}>
            Start normally
          </button>
        </>
      }
    >
      <div className="diag" data-field="start">
        {status.plugin ? (
          <p>
            It happened in the plugin <strong>{status.plugin}</strong>, so that one is blocked now. You can allow it again in Help &gt; Diagnostics.
          </p>
        ) : (
          <p>{status.crashed ? "It isn't known which plugin did it, if it was one." : "The computer may have been switched off, or a plugin stopped responding."}</p>
        )}
        <p>If it happens again, choose safe mode: projects open without their VST plugins, whose settings are kept.</p>
        {error && (
          <p className="gitreq-error" role="alert">
            {error}
          </p>
        )}
      </div>
    </DialogShell>
  );
};
