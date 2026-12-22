import React, { useEffect, useState } from "react";
import { TriangleAlert } from "lucide-react";
import { defineDialog, openDialog, type DialogDef } from "../dialogs/dialogStore";
import type { Telemetry } from "../types";
import { DiagnosticsDialog } from "./DiagnosticsDialog";
import { StartDialog } from "./StartDialog";
import { diagnosticsApi, useDiagnosticsStatus, type Diagnostics, type StartStatus } from "./diagnosticsApi";
import "./diagnostics.css";

export { ErrorBoundary, wasReloaded } from "./ErrorBoundary";

export const diagnosticsDialogs: DialogDef[] = [
  defineDialog<{ first: Diagnostics }>({
    id: "diagnostics",
    title: "Diagnostics",
    keywords: "debug problem help crash log диагностика отладка проблемы сбой помощь",
    fields: [
      { id: "performance", label: "Performance: load of the audio engine and each plugin", keywords: "cpu dsp dropouts crackle slow производительность нагрузка процессор треск заикания тормозит" },
      { id: "problems", label: "Plugin problems", keywords: "vst failed silent restart проблемы плагинов не загрузился молчит перезапустить" },
      { id: "safeMode", label: "Safe mode", keywords: "without vst crash безопасный режим без плагинов вылетает" },
      { id: "checks", label: "Plugin check: blocked and allowed plugins", keywords: "blocklist scan vst allow проверка плагинов заблокированные разрешить черный список" },
      { id: "report", label: "Report and log", keywords: "bug report collect diagnostics file отчет об ошибке журнал лог собрать диагностику" },
    ],
    prepare: async () => ({ first: await diagnosticsApi.state() }),
    render: ({ args, close }) => <DiagnosticsDialog first={args.first} close={close} />,
  }),
  defineDialog<{ status: StartStatus }>({
    id: "after-crash",
    title: "Start after a crash",
    hidden: true,
    prepare: async () => {
      const status = await diagnosticsApi.start();
      return status.unclean ? { status } : null;
    },
    render: ({ args, close }) => <StartDialog status={args.status} close={close} />,
  }),
];

/** In the status bar, only when there is something to say. */
export const DiagnosticsStatus: React.FC<{ telemetryRef: React.RefObject<Telemetry> }> = ({ telemetryRef }) => {
  const { problems, safeMode } = useDiagnosticsStatus();
  const [late, setLate] = useState(false);

  // Lit for a few seconds after the sound broke up.
  useEffect(() => {
    let before = telemetryRef.current?.late_blocks ?? 0;
    let quiet = 0;
    const id = window.setInterval(() => {
      const now = telemetryRef.current?.late_blocks ?? 0;
      quiet = now > before ? 0 : quiet + 1;
      if (now > before) setLate(true);
      else if (quiet > 8) setLate(false);
      before = now;
    }, 500);
    return () => window.clearInterval(id);
  }, [telemetryRef]);

  return (
    <>
      {safeMode && (
        <button className="status-item status-copy" title="VST plugins are off. Click to turn them on again." onClick={() => void openDialog("diagnostics", { field: "safeMode" })}>
          SAFE MODE
        </button>
      )}
      {problems.length > 0 && !safeMode && (
        <button className="status-item status-copy diag-warn" title={problems.map((p) => `${p.place}: ${p.reason}`).join("\n")} onClick={() => void openDialog("diagnostics", { field: "problems" })}>
          <TriangleAlert size={12} aria-hidden="true" /> {problems.length === 1 ? "PLUGIN PROBLEM" : `${problems.length} PLUGIN PROBLEMS`}
        </button>
      )}
      {late && (
        <button className="status-item status-copy diag-warn" title="The computer can't keep up, so the sound breaks up. Click to see what takes the most." onClick={() => void openDialog("diagnostics", { field: "performance" })}>
          OVERLOAD
        </button>
      )}
    </>
  );
};
