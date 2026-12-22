import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Dices } from "lucide-react";
import { CHORDS, DEFAULT_TOOLS, type ArpOrder, type ChordId, type NoteTool } from "./noteTools";
import "./noteTools.css";

type Kind = NoteTool["kind"];

const TABS: { id: Kind; label: string }[] = [
  { id: "chords", label: "Chords" },
  { id: "arp", label: "Arpeggio" },
  { id: "strum", label: "Strum" },
  { id: "humanize", label: "Humanize" },
];
const RATES = [
  { value: 4, label: "1/4" },
  { value: 2, label: "1/8" },
  { value: 4 / 3, label: "1/8 T" },
  { value: 1, label: "1/16" },
  { value: 2 / 3, label: "1/16 T" },
  { value: 0.5, label: "1/32" },
];
const ORDERS: { value: ArpOrder; label: string }[] = [
  { value: "up", label: "Up" },
  { value: "down", label: "Down" },
  { value: "updown", label: "Up and down" },
  { value: "random", label: "Random" },
];

/** What was set last, for the next time the panel opens. */
let remembered = { ...DEFAULT_TOOLS };

const Slider: React.FC<{ label: string; value: number; min: number; max: number; step: number; text: string; onChange: (v: number) => void }> = ({ label, value, min, max, step, text, onChange }) => (
  <label className="nt-row">
    <span>{label}</span>
    <input type="range" min={min} max={max} step={step} value={value} onChange={(e) => onChange(Number(e.target.value))} />
    <output>{text}</output>
  </label>
);

interface Props {
  anchor: HTMLElement | null;
  kind: Kind;
  onKind: (kind: Kind) => void;
  /** How many notes it is for. */
  count: number;
  /** "3 notes selected" or "all 12 notes". */
  target: string;
  /** Whether a scale is highlighted in the roll. */
  hasScale: boolean;
  /** Shows what the tool would do. */
  onPreview: (tool: NoteTool) => void;
  onApply: (tool: NoteTool) => void;
  onClose: () => void;
}

/** Chords, arpeggio, strum and humanize for the notes of the piano roll. */
export const NoteToolsPanel: React.FC<Props> = ({ anchor, kind, onKind, count, target, hasScale, onPreview, onApply, onClose }) => {
  const [tools, setTools] = useState(remembered);
  const tool = tools[kind];
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: 0, top: 0 });
  const preview = useRef(onPreview);
  preview.current = onPreview;

  useEffect(() => preview.current(tool), [tool]);
  useLayoutEffect(() => {
    const [a, own] = [anchor?.getBoundingClientRect(), ref.current?.getBoundingClientRect()];
    if (!a || !own) return;
    // Below the whole window if there is room, so the notes stay in view.
    const pane = anchor?.closest(".pane")?.getBoundingClientRect();
    const below = pane && pane.bottom + 6 + own.height <= window.innerHeight - 8 ? pane.bottom + 6 : a.bottom + 6;
    setPos({ left: Math.max(8, Math.min(a.left, window.innerWidth - own.width - 8)), top: Math.max(8, Math.min(below, window.innerHeight - own.height - 8)) });
  }, [anchor, kind]);
  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      const at = e.target as Node;
      if (!ref.current?.contains(at) && !anchor?.contains(at)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      onClose();
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [anchor, onClose]);

  const change = (part: Partial<NoteTool>) => {
    remembered = { ...tools, [kind]: { ...tool, ...part } };
    setTools(remembered);
  };
  const percent = (v: number) => `${Math.round(v * 100)}%`;

  return createPortal(
    <div ref={ref} className="nt-panel" role="dialog" aria-label="Note tools" style={pos}>
      <div className="seg nt-tabs" role="group" aria-label="Tool">
        {TABS.map((t) => (
          <button key={t.id} className={kind === t.id ? "active" : ""} aria-pressed={kind === t.id} onClick={() => onKind(t.id)}>
            {t.label}
          </button>
        ))}
      </div>

      {tool.kind === "chords" && (
        <>
          <label className="nt-row">
            <span>Chord</span>
            <select value={tool.chord} onChange={(e) => change({ chord: e.target.value as ChordId })}>
              {CHORDS.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.label}
                </option>
              ))}
            </select>
          </label>
          <label className="nt-row">
            <span>Inversion</span>
            <select value={tool.inversion} onChange={(e) => change({ inversion: Number(e.target.value) })}>
              <option value={0}>None</option>
              <option value={1}>First</option>
              <option value={2}>Second</option>
            </select>
          </label>
          <p>{tool.chord.startsWith("scale") && !hasScale ? "No scale is chosen in the piano roll, so C major is used." : "Each note becomes the root of a chord."}</p>
        </>
      )}
      {tool.kind === "arp" && (
        <>
          <label className="nt-row">
            <span>Order</span>
            <select value={tool.order} onChange={(e) => change({ order: e.target.value as ArpOrder })}>
              {ORDERS.map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </select>
          </label>
          <label className="nt-row">
            <span>Speed</span>
            <select value={tool.rate} onChange={(e) => change({ rate: Number(e.target.value) })}>
              {RATES.map((r) => (
                <option key={r.label} value={r.value}>
                  {r.label}
                </option>
              ))}
            </select>
          </label>
          <Slider label="Octaves" value={tool.octaves} min={1} max={4} step={1} text={String(tool.octaves)} onChange={(octaves) => change({ octaves })} />
          <Slider label="Note length" value={tool.gate} min={0.1} max={1} step={0.05} text={percent(tool.gate)} onChange={(gate) => change({ gate })} />
          <p>Notes that start together are played one after another.</p>
        </>
      )}
      {tool.kind === "strum" && (
        <>
          <label className="nt-row">
            <span>Direction</span>
            <select value={tool.from} onChange={(e) => change({ from: e.target.value as "low" | "high" })}>
              <option value="low">Low to high</option>
              <option value="high">High to low</option>
            </select>
          </label>
          <Slider label="Delay" value={tool.amount} min={0.05} max={1} step={0.05} text={`${tool.amount.toFixed(2)} step`} onChange={(amount) => change({ amount })} />
          <p>Spreads the notes of a chord like a hand over strings.</p>
        </>
      )}
      {tool.kind === "humanize" && (
        <>
          <Slider label="Timing" value={tool.timing} min={0} max={0.5} step={0.01} text={`±${tool.timing.toFixed(2)} step`} onChange={(timing) => change({ timing })} />
          <Slider label="Velocity" value={tool.velocity} min={0} max={0.5} step={0.01} text={`±${percent(tool.velocity)}`} onChange={(velocity) => change({ velocity })} />
          <p>Small differences, as if played by hand.</p>
        </>
      )}

      <div className="nt-foot">
        <span>{count > 0 ? `For ${target}` : "Draw some notes first"}</span>
        {"seed" in tool && (tool.kind === "humanize" || tool.order === "random") && (
          <button className="icon-btn sm" title="Other random values" aria-label="Other random values" onClick={() => change({ seed: tool.seed + 1 })}>
            <Dices size={14} />
          </button>
        )}
        <button className="gitreq-btn" onClick={onClose}>
          Cancel
        </button>
        <button className="gitreq-btn default" disabled={count === 0} onClick={() => onApply(tool)}>
          Apply
        </button>
      </div>
    </div>,
    document.body,
  );
};
