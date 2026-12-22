import React from "react";
import { dawBridge } from "../bridge";
import { DialogShell } from "../dialogs/DialogShell";
import { Bar, percent } from "./Bar";
import { useExport } from "./exportJob";

/** Asked when the window is closed during an export. */
export const ExportQuitDialog: React.FC<{ close: () => void }> = ({ close }) => {
  const { running } = useExport();
  return (
    <DialogShell
      title="An export is still running"
      width={420}
      onClose={close}
      footer={
        <>
          <button className="gitreq-btn" onClick={() => void dawBridge.quitAnyway()}>
            Stop it and quit
          </button>
          <button className="gitreq-btn default" onClick={close} autoFocus>
            Keep exporting
          </button>
        </>
      }
    >
      <p className="export-note">
        {running ? `${running.name} is at ${percent(running.progress)}. ` : ""}If you quit now, it is not written.
      </p>
      {running && <Bar progress={running.progress} />}
    </DialogShell>
  );
};
