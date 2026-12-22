import React, { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { DialogShell } from "../dialogs/DialogShell";
import { isTauri } from "../bridge";
import { diagnosticsApi, message, useDiagnosticsStatus, type Diagnostics, type Performance, type PluginCheck } from "./diagnosticsApi";

const percent = (x: number) => `${(x * 100).toFixed(x < 0.1 ? 1 : 0)} %`;

const Load: React.FC<{ value: number }> = ({ value }) => (
  <span className={`diag-load ${value > 0.8 ? "high" : ""}`}>
    <i style={{ width: `${Math.min(100, value * 100)}%` }} />
  </span>
);

const VERDICTS: Record<string, string> = { ok: "Works", refused: "Didn't load", crashed: "Crashed", hung: "Stopped responding" };
const verdict = (c: PluginCheck) => (c.verdict ? VERDICTS[c.verdict] : "Not checked yet") + (c.allowed ? ", allowed" : c.blocked ? ", blocked" : "");

export const DiagnosticsDialog: React.FC<{ first: Diagnostics; close: () => void }> = ({ first, close }) => {
  const { problems } = useDiagnosticsStatus();
  const [data, setData] = useState(first);
  const [perf, setPerf] = useState<Performance | null>(null);
  const [busy, setBusy] = useState(false);
  const [checked, setChecked] = useState<[number, number] | null>(null);
  const [note, setNote] = useState<{ text: string; error: boolean } | null>(null);
  const log = useRef<HTMLPreElement>(null);

  useEffect(() => {
    let alive = true;
    const tick = () => void diagnosticsApi.performance().then((p) => alive && setPerf(p)).catch(() => {});
    tick();
    const id = window.setInterval(tick, 500);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, []);

  useEffect(() => {
    if (!isTauri) return;
    const off = listen<[number, number]>("plugin-check", (e) => setChecked(e.payload));
    return () => void off.then((stop) => stop());
  }, []);

  useEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [data.log]);

  const attempt = useCallback(async (work: () => Promise<string | void | null>) => {
    setBusy(true);
    setNote(null);
    try {
      const said = await work();
      if (said) setNote({ text: said, error: false });
      setData(await diagnosticsApi.state());
    } catch (e) {
      setNote({ text: message(e), error: true });
    }
    setBusy(false);
    setChecked(null);
  }, []);

  const off = busy || !isTauri;
  return (
    <DialogShell
      title="Diagnostics"
      width={640}
      onClose={close}
      footer={
        <button className="gitreq-btn" onClick={close}>
          Close
        </button>
      }
    >
      <div className="diag">
        {note && (
          <p className={note.error ? "gitreq-error" : "diag-note"} role={note.error ? "alert" : "status"}>
            {note.text}
          </p>
        )}

        <section data-field="performance">
          <header>
            <h3>Performance</h3>
            <button className="gitreq-btn" disabled={off} onClick={() => void attempt(() => diagnosticsApi.resetPerformance())}>
              Reset
            </button>
          </header>
          <div className="diag-row">
            <span className="diag-name">Audio engine</span>
            <Load value={perf?.load ?? 0} />
            <span className="diag-num">{percent(perf?.load ?? 0)}</span>
          </div>
          <p>
            {perf?.late ?? 0} dropouts{perf?.block_frames ? `, ${perf.block_frames} samples at ${perf.sample_rate} Hz, ${((perf.block_frames / perf.sample_rate) * 1000).toFixed(1)} ms for each block` : ""}. At 100 % the sound breaks up: freeze channels or take out effects at the top of this list.
          </p>
          <div className="diag-scroll">
            {perf?.plugins.map((p) => (
              <div className="diag-row" key={p.id}>
                <span className="diag-name" title={p.plugin}>
                  {p.place}
                </span>
                <Load value={p.load} />
                <span className="diag-num">{percent(p.load)}</span>
              </div>
            ))}
          </div>
        </section>

        <section data-field="problems">
          <h3>Plugin problems</h3>
          {problems.length === 0 && <p>All plugins of this project work.</p>}
          {problems.map((p) => (
            <div className="diag-row" key={p.id}>
              <span className="diag-text">
                <strong>{p.place}</strong>
                <span>{p.reason}</span>
              </span>
              {p.restart && (
                <button className="gitreq-btn" disabled={off} onClick={() => void attempt(() => diagnosticsApi.restart(p.id))}>
                  Load again
                </button>
              )}
            </div>
          ))}
        </section>

        <section data-field="safeMode">
          <header>
            <h3>Safe mode</h3>
            <button className="gitreq-btn" aria-pressed={data.safe_mode} disabled={off} onClick={() => void attempt(() => diagnosticsApi.setSafeMode(!data.safe_mode))}>
              {data.safe_mode ? "Turn off" : "Turn on"}
            </button>
          </header>
          <p>{data.safe_mode ? "On: VST plugins are silent, and their settings are kept in the project." : "Off. Safe mode opens projects without their VST plugins, for when one of them makes Ghostnote crash."}</p>
        </section>

        <section data-field="checks">
          <header>
            <h3>Plugin check</h3>
            <button className="gitreq-btn" disabled={off} onClick={() => void attempt(() => diagnosticsApi.checkAll())}>
              {checked ? `Checking ${checked[0]} of ${checked[1]}…` : "Check all"}
            </button>
          </header>
          <p>Each VST is tried out in a separate process before it is loaded for the first time. One that crashes or hangs there is blocked.</p>
          <div className="diag-scroll">
            {data.checks.map((c) => (
              <div className="diag-row" key={c.path}>
                <span className="diag-name" title={c.path}>
                  {c.name}
                </span>
                <span className="diag-verdict">{verdict(c)}</span>
                {(c.blocked || c.allowed) && (
                  <button
                    className="gitreq-btn"
                    disabled={off}
                    onClick={() => void attempt(() => diagnosticsApi.allow(c.path, !c.allowed).then(() => (c.allowed ? "" : `${c.name} is loaded from now on, whatever happens`)))}
                  >
                    {c.allowed ? "Block" : "Allow"}
                  </button>
                )}
              </div>
            ))}
          </div>
        </section>

        <section data-field="report">
          <header>
            <h3>Report and log</h3>
            <span className="diag-buttons">
              <button className="gitreq-btn" disabled={off} onClick={() => void attempt(() => diagnosticsApi.openLogs())}>
                Open log folder
              </button>
              <button className="gitreq-btn default" disabled={off} onClick={() => void attempt(() => diagnosticsApi.saveReport().then((f) => f && `Saved to ${f}`))}>
                Save report…
              </button>
            </span>
          </header>
          <p>A text file to attach to a bug report: version, sound device, plugins, the last crash and the log. Nothing is sent anywhere.</p>
          <pre className="diag-log" ref={log} tabIndex={0} aria-label="Log">
            {data.log}
          </pre>
        </section>
      </div>
    </DialogShell>
  );
};
