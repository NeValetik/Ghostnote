import React, { useEffect, useMemo, useState } from "react";
import { Download, X } from "lucide-react";
import { dawBridge } from "../bridge";
import type { ExportFormat, ExportOptions, Project } from "../types";

interface ExportDialogProps {
  project: Project;
  initialFormat: ExportFormat;
  sampleRate: number;
  onClose: () => void;
  onSetHint: (text: string) => void;
}

type Phase =
  | { kind: "setup"; error?: string }
  | { kind: "rendering"; path: string; progress: number }
  | { kind: "done"; path: string; seconds: number }
  | { kind: "failed"; error: string };

const WAV_DEPTHS = [
  { bits: 16, label: "16-bit", hint: "CD quality" },
  { bits: 24, label: "24-bit", hint: "Studio master" },
  { bits: 32, label: "32-bit float", hint: "No clipping, largest" },
];
const MP3_RATES = [128, 192, 256, 320];
const SAMPLE_RATES = [44_100, 48_000];
const STORE_KEY = "depeche.export";

interface Saved {
  bits: number;
  kbps: number;
  sampleRate: number;
}

function loadSaved(fallbackRate: number): Saved {
  try {
    const s = JSON.parse(localStorage.getItem(STORE_KEY) ?? "{}");
    return {
      bits: WAV_DEPTHS.some((d) => d.bits === s.bits) ? s.bits : 24,
      kbps: MP3_RATES.includes(s.kbps) ? s.kbps : 320,
      sampleRate: SAMPLE_RATES.includes(s.sampleRate) ? s.sampleRate : fallbackRate,
    };
  } catch {
    return { bits: 24, kbps: 320, sampleRate: fallbackRate };
  }
}

const fmtTime = (sec: number) => {
  const m = Math.floor(sec / 60);
  const s = Math.round(sec % 60);
  return `${m}:${String(s).padStart(2, "0")}`;
};

/** File → Export: format, quality and sample rate, then a progress bar while it renders. */
export const ExportDialog: React.FC<ExportDialogProps> = ({
  project,
  initialFormat,
  sampleRate,
  onClose,
  onSetHint,
}) => {
  const defaultRate = SAMPLE_RATES.includes(sampleRate) ? sampleRate : 48_000;
  const [format, setFormat] = useState<ExportFormat>(initialFormat);
  const [saved, setSaved] = useState<Saved>(() => loadSaved(defaultRate));
  const [phase, setPhase] = useState<Phase>({ kind: "setup" });

  useEffect(() => {
    try {
      localStorage.setItem(STORE_KEY, JSON.stringify(saved));
    } catch {
      /* storage unavailable (sandboxed page): settings just are not remembered */
    }
  }, [saved]);

  // Song length, as the engine computes it: the end of the last audible clip.
  const songBars = useMemo(
    () =>
      project.arrangement
        .filter((c) => !c.muted && !project.muted_tracks.includes(c.track))
        .reduce((m, c) => Math.max(m, c.bar + c.length_bars), 0),
    [project.arrangement, project.muted_tracks]
  );
  const songSeconds = (songBars * 4 * 60) / project.bpm;

  // Estimated file size: WAV is exact, MP3 follows the bitrate.
  const sizeMb =
    format === "wav"
      ? (songSeconds * saved.sampleRate * 2 * (saved.bits / 8)) / 1e6
      : (songSeconds * saved.kbps * 1000) / 8 / 1e6;

  useEffect(
    () =>
      dawBridge.onExportEvents({
        progress: (p) => setPhase((ph) => (ph.kind === "rendering" ? { ...ph, progress: p } : ph)),
        done: ({ path, seconds }) => {
          setPhase({ kind: "done", path, seconds });
          onSetHint(`Exported ${fmtTime(seconds)} to ${path}`);
        },
        failed: (error) => setPhase({ kind: "failed", error }),
      }),
    [onSetHint]
  );

  // Escape closes, except mid-render (cancel first).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && phase.kind !== "rendering") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [phase.kind, onClose]);

  const start = () => {
    const options: ExportOptions =
      format === "wav"
        ? { format, bits: saved.bits, sample_rate: saved.sampleRate }
        : { format, kbps: saved.kbps, sample_rate: saved.sampleRate };
    void dawBridge
      .exportSong(options)
      .then((path) => {
        if (path) setPhase((ph) => (ph.kind === "setup" ? { kind: "rendering", path, progress: 0 } : ph));
      })
      .catch((err) => setPhase({ kind: "setup", error: String(err) }));
  };

  const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

  return (
    <div className="modal-backdrop" onPointerDown={(e) => e.target === e.currentTarget && phase.kind !== "rendering" && onClose()}>
      <div className="modal export-dialog" role="dialog" aria-label="Export song">
        <div className="modal-head">
          <span className="modal-title">Export song</span>
          {phase.kind !== "rendering" && (
            <button className="icon-btn sm" onClick={onClose} title="Close (Esc)">
              <X size={13} />
            </button>
          )}
        </div>

        {phase.kind === "setup" && (
          <>
            <div className="export-summary">
              {songBars > 0 ? (
                <>
                  <span className="export-name">{project.name}</span>
                  <span className="item-meta">
                    {Number.isInteger(songBars) ? songBars : songBars.toFixed(2)} bars · {fmtTime(songSeconds)} at{" "}
                    {Math.round(project.bpm)} BPM
                  </span>
                </>
              ) : (
                <span className="export-warn">The arrangement is empty. Place patterns on the playlist first.</span>
              )}
            </div>

            <div className="export-row">
              <span className="export-label">Format</span>
              <div className="seg">
                <button className={format === "wav" ? "active" : ""} onClick={() => setFormat("wav")}>
                  WAV
                </button>
                <button className={format === "mp3" ? "active" : ""} onClick={() => setFormat("mp3")}>
                  MP3
                </button>
              </div>
            </div>

            <div className="export-row">
              <span className="export-label">Quality</span>
              {format === "wav" ? (
                <div className="export-choices">
                  {WAV_DEPTHS.map((d) => (
                    <button
                      key={d.bits}
                      className={`export-choice ${saved.bits === d.bits ? "active" : ""}`}
                      onClick={() => setSaved((s) => ({ ...s, bits: d.bits }))}
                    >
                      <span>{d.label}</span>
                      <span className="export-choice-hint">{d.hint}</span>
                    </button>
                  ))}
                </div>
              ) : (
                <div className="export-choices">
                  {MP3_RATES.map((k) => (
                    <button
                      key={k}
                      className={`export-choice ${saved.kbps === k ? "active" : ""}`}
                      onClick={() => setSaved((s) => ({ ...s, kbps: k }))}
                    >
                      <span>{k} kbps</span>
                      <span className="export-choice-hint">
                        {k === 320 ? "Best" : k === 256 ? "High" : k === 192 ? "Standard" : "Small"}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>

            <div className="export-row">
              <span className="export-label">Sample rate</span>
              <div className="seg">
                {SAMPLE_RATES.map((sr) => (
                  <button
                    key={sr}
                    className={saved.sampleRate === sr ? "active" : ""}
                    onClick={() => setSaved((s) => ({ ...s, sampleRate: sr }))}
                  >
                    {sr / 1000} kHz
                  </button>
                ))}
              </div>
            </div>

            {phase.error && <div className="export-error">{phase.error}</div>}

            <div className="modal-foot">
              <span className="item-meta">{songBars > 0 ? `≈ ${sizeMb.toFixed(1)} MB` : ""}</span>
              <button className="btn-primary" disabled={songBars <= 0} onClick={start}>
                <Download size={13} />
                Export…
              </button>
            </div>
          </>
        )}

        {phase.kind === "rendering" && (
          <>
            <div className="export-summary">
              <span className="export-name">Rendering {fileName(phase.path)}</span>
              <span className="item-meta">{Math.round(phase.progress * 100)}%</span>
            </div>
            <div className="export-progress">
              <div className="export-progress-fill" style={{ width: `${Math.max(2, phase.progress * 100)}%` }} />
            </div>
            <div className="modal-foot">
              <span className="item-meta">Plugins render offline, so this can be faster than real time.</span>
              <button className="btn-secondary" onClick={() => void dawBridge.cancelExport()}>
                Cancel
              </button>
            </div>
          </>
        )}

        {phase.kind === "done" && (
          <>
            <div className="export-summary">
              <span className="export-name export-ok">Exported {fileName(phase.path)}</span>
              <span className="item-meta">{fmtTime(phase.seconds)}</span>
            </div>
            <div className="export-path" title={phase.path}>
              {phase.path}
            </div>
            <div className="modal-foot">
              <span />
              <button className="btn-primary" onClick={onClose}>
                Done
              </button>
            </div>
          </>
        )}

        {phase.kind === "failed" && (
          <>
            <div className="export-error">{phase.error}</div>
            <div className="modal-foot">
              <span />
              <button className="btn-secondary" onClick={() => setPhase({ kind: "setup" })}>
                Back
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
};
