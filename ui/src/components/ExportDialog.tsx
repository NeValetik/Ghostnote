import React, { useEffect, useMemo, useState } from "react";
import { songGrid, songTime } from "../tempo/songTime";
import { Download, X } from "lucide-react";
import { dawBridge } from "../bridge";
import type { ExportDone, ExportFormat, ExportOptions, Project } from "../types";
import { stemList } from "../stems";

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
  | { kind: "done"; path: string; seconds: number; files?: number; lufs?: number; peak_db?: number }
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
  const songSeconds = songTime(project).secs(songBars);
  const barCount = Math.round(songGrid(project).count(songBars) * 100) / 100;
  const [slowest, fastest] = songTime(project).range(songBars).map(Math.round);

  // Estimated file size: WAV is exact, MP3 follows the bitrate.
  const stems = useMemo(() => (format === "stems" ? stemList(project) : []), [format, project]);
  const wavMb = (songSeconds + 4) * saved.sampleRate * 2 * (saved.bits / 8) / 1e6;
  const sizeMb =
    format === "stems"
      ? wavMb * stems.length
      : format === "wav"
        ? (songSeconds * saved.sampleRate * 2 * (saved.bits / 8)) / 1e6
        : (songSeconds * saved.kbps * 1000) / 8 / 1e6;

  useEffect(
    () =>
      dawBridge.onExportEvents({
        progress: (p) => setPhase((ph) => (ph.kind === "rendering" ? { ...ph, progress: p } : ph)),
        done: (r: ExportDone) => {
          setPhase({ kind: "done", ...r });
          onSetHint(r.files ? `Exported ${r.files} stems to ${r.path}` : `Exported ${fmtTime(r.seconds)} to ${r.path}`);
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
      format === "mp3"
        ? { format, kbps: saved.kbps, sample_rate: saved.sampleRate }
        : { format, bits: saved.bits, sample_rate: saved.sampleRate };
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
          <span className="modal-title">{format === "stems" ? "Export stems" : "Export song"}</span>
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
                    {barCount} bars · {fmtTime(songSeconds)} at{" "}
                    {slowest === fastest ? slowest : `${slowest} to ${fastest}`} BPM
                  </span>
                </>
              ) : (
                <span className="export-warn">The composition is empty. Place patterns on the playlist first.</span>
              )}
            </div>

            <div className="export-row" data-field="format">
              <span className="export-label">Format</span>
              <div className="seg">
                <button className={format === "wav" ? "active" : ""} onClick={() => setFormat("wav")}>
                  WAV
                </button>
                <button className={format === "mp3" ? "active" : ""} onClick={() => setFormat("mp3")}>
                  MP3
                </button>
                <button className={format === "stems" ? "active" : ""} onClick={() => setFormat("stems")} title="One WAV per mixer track">
                  Stems
                </button>
              </div>
            </div>

            <div className="export-row" data-field="quality">
              <span className="export-label">Quality</span>
              {format !== "mp3" ? (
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

            <div className="export-row" data-field="sampleRate">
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

            {format === "stems" && songBars > 0 && (
              <div className="export-stems">
                <div className="export-stems-head">
                  {stems.length > 0
                    ? `${stems.length} WAV files, one per mixer track, all the same length. Master effects and the master fader are not applied.`
                    : "No instrument plays in the composition, so there is nothing to export."}
                </div>
                <ol className="export-stem-list">
                  {stems.map((s, i) => (
                    <li key={`${s.insert ?? "m"}`}>
                      <span className="export-stem-n">{String(i + 1).padStart(2, "0")}</span>
                      <span className="export-stem-name">{s.name}</span>
                      <span className="item-meta">{s.insert === null ? "direct to master" : `mixer ${s.insert}`}</span>
                    </li>
                  ))}
                </ol>
              </div>
            )}

            {phase.error && <div className="export-error">{phase.error}</div>}

            <div className="modal-foot">
              <span className="item-meta">{songBars > 0 ? `≈ ${sizeMb.toFixed(1)} MB` : ""}</span>
              <button className="btn-primary" disabled={songBars <= 0 || (format === "stems" && stems.length === 0)} onClick={start}>
                <Download size={13} />
                Export…
              </button>
            </div>
          </>
        )}

        {phase.kind === "rendering" && (
          <>
            <div className="export-summary">
              <span className="export-name">{format === "stems" ? "Rendering stems" : `Rendering ${fileName(phase.path)}`}</span>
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
              <span className="export-name export-ok">
                {phase.files ? `Exported ${phase.files} stems` : `Exported ${fileName(phase.path)}`}
              </span>
              <span className="item-meta">{fmtTime(phase.seconds)}</span>
            </div>
            <div className="export-path" title={phase.path}>
              {phase.path}
            </div>
            {phase.lufs !== undefined && (
              <div className="item-meta export-loud">
                Integrated {phase.lufs.toFixed(1).replace("-", "−")} LUFS
                {phase.peak_db !== undefined ? ` · peak ${phase.peak_db.toFixed(1).replace("-", "−")} dBFS` : ""}
              </div>
            )}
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
