import React from "react";
import { Download, FolderOpen, X } from "lucide-react";
import { defineDialog, openDialog } from "../dialogs/dialogStore";
import { cancelExport, dismissExport, fmtTime, showExport, useExport } from "./exportJob";
import { Bar, percent } from "./Bar";
import { ExportQuitDialog } from "./ExportQuitDialog";
import "./exporting.css";

/** In the status bar while an export runs. */
export const ExportStatus: React.FC = () => {
  const { running } = useExport();
  if (!running) return null;
  return (
    <button className="status-item status-copy export-status" title={`Exporting ${running.name}. Click to see or cancel it.`} onClick={() => void openDialog("export")}>
      <Download size={12} aria-hidden="true" /> EXPORT <Bar progress={running.progress} /> {percent(running.progress)}
    </button>
  );
};

const db = (v: number) => v.toFixed(1).replace("-", "−");

/** How the last export went. Without a status bar it shows the running one as well. */
export const ExportNotice: React.FC<{ statusBar: boolean }> = ({ statusBar }) => {
  const { running, result } = useExport();
  if (running && !statusBar) {
    return (
      <div className="about-notice export-notice">
        <span className="export-notice-text">Exporting {running.name}</span>
        <Bar progress={running.progress} />
        <button onClick={() => void openDialog("export")}>Details</button>
      </div>
    );
  }
  if (running || !result) return null;
  return (
    <div className={`about-notice export-notice ${result.kind}`} role={result.kind === "failed" ? "alert" : "status"}>
      {result.kind === "done" ? (
        <>
          <span className="export-notice-text" title={result.path}>
            <strong>{result.files ? `Exported ${result.files} stems` : `Exported ${result.name}`}</strong>
            <span>
              {fmtTime(result.seconds)}
              {result.lufs !== undefined && ` · ${db(result.lufs)} LUFS`}
              {result.peak_db !== undefined && ` · peak ${db(result.peak_db)} dBFS`}
            </span>
          </span>
          <button className="primary" onClick={showExport}>
            <FolderOpen size={13} aria-hidden="true" /> Show in folder
          </button>
        </>
      ) : (
        <span className="export-notice-text">
          <strong>The export failed</strong>
          <span>{result.error}</span>
        </span>
      )}
      <button onClick={dismissExport} title="Dismiss" aria-label="Dismiss">
        <X size={13} />
      </button>
    </div>
  );
};

/** What the export window shows while one runs. */
export const ExportProgress: React.FC<{ onClose: () => void }> = ({ onClose }) => {
  const { running } = useExport();
  if (!running) return null;
  return (
    <>
      <div className="export-summary">
        <span className="export-name">Exporting {running.name}</span>
        <span className="item-meta">{percent(running.progress)}</span>
      </div>
      <Bar progress={running.progress} />
      <p className="export-note">You can close this and keep working. The file gets the song as it was when the export started.</p>
      <div className="modal-foot">
        <button className="btn-secondary" onClick={cancelExport}>
          Cancel export
        </button>
        <button className="btn-primary" onClick={onClose}>
          Keep working
        </button>
      </div>
    </>
  );
};

export const exportDialogs = () => [
  defineDialog({
    id: "export-quit",
    title: "An export is still running",
    hidden: true,
    render: ({ close }) => <ExportQuitDialog close={close} />,
  }),
];
