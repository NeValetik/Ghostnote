import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Activity, ChevronRight, X } from "lucide-react";
import type { SongGrid } from "../tempo/songTime";
import type { AutomationClip, AutomationPoint, AutomationShape, PluginDescriptor, Project } from "../types";
import { curvePath, listTargets, targetLabel, targetRange, type TargetGroup, type TargetParts } from "../automation";


const SHAPES: [AutomationShape, string, string][] = [
  ["linear", "Linear", "A straight line to the next point"],
  ["step", "Step", "Hold the value, then jump at the next point"],
  ["smooth", "Smooth", "Ease in and out between the points"],
];

/** A tiny line preview of the curve inside its clip. A curve can have thousands of points, and
 *  zooming doesn't change it. */
const CurvePreview: React.FC<{ points: AutomationPoint[] }> = React.memo(({ points }) => {
  return (
    <svg className="auto-curve" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
      <path d={curvePath(points, 100, 100)} vectorEffect="non-scaling-stroke" />
    </svg>
  );
});
CurvePreview.displayName = "CurvePreview";

interface ClipProps {
  clip: AutomationClip;
  label: string;
  parts: TargetParts;
  barPx: number;
  totalBars: number;
  grid: SongGrid;
  selected: boolean;
  onSelect: () => void;
  onChange: (clip: AutomationClip) => void;
  onRemove: () => void;
}

/** One automation clip on a playlist lane: drag to move (also between tracks), drag the right edge to resize. */
export const AutomationClipBox: React.FC<ClipProps> = ({ clip, label, parts, barPx, totalBars, grid, selected, onSelect, onChange, onRemove }) => {
  const begin = (e: React.PointerEvent, mode: "move" | "resize") => {
    e.stopPropagation();
    if (e.button === 2) {
      onRemove();
      return;
    }
    if (e.button !== 0) return;
    e.preventDefault();
    onSelect();
    const startX = e.clientX;
    const origin = { bar: clip.bar, len: clip.length_bars, track: clip.track };
    const move = (ev: PointerEvent) => {
      const by = (ev.clientX - startX) / barPx;
      // Clips keep their place in the bar while all bars are alike, and go to bar lines if not.
      const snap = (from: number) => (grid.plain ? from + Math.round(by) : grid.round(Math.max(0, from + by)));
      if (mode === "resize") {
        const len = Math.max(grid.part(origin.bar).len, Math.min(totalBars - origin.bar, snap(origin.bar + origin.len) - origin.bar));
        if (len !== clip.length_bars) onChange({ ...clip, length_bars: len });
        return;
      }
      const lane = document.elementFromPoint(ev.clientX, ev.clientY)?.closest("[data-track]") as HTMLElement | null;
      const track = lane ? Number(lane.dataset.track) : origin.track;
      const bar = Math.max(0, Math.min(totalBars - origin.len, snap(origin.bar)));
      if (bar !== clip.bar || track !== clip.track) onChange({ ...clip, bar, track });
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <div
      className={`pl-clip auto-clip ${clip.muted ? "clip-muted" : ""} ${selected ? "clip-selected" : ""}`}
      style={{ left: clip.bar * barPx, width: clip.length_bars * barPx }}
      onPointerDown={(e) => begin(e, "move")}
      title={`${label}: drag to move, drag the right edge to resize, right-click to delete, click to edit the curve`}
    >
      <CurvePreview points={clip.points} />
      <div className="auto-clip-text">
        <span className="auto-clip-param">{parts.param}</span>
        <span className="auto-clip-owner">
          {parts.scope === "Master" ? parts.owner : `${parts.scope} · ${parts.owner}`}
        </span>
      </div>
      <span className="pl-clip-resize" onPointerDown={(e) => begin(e, "resize")} />
    </div>
  );
};

interface EditorProps {
  clip: AutomationClip;
  label: string;
  parts: TargetParts;
  project: Project;
  plugins: PluginDescriptor[];
  onChange: (clip: AutomationClip) => void;
  onClose: () => void;
}

const fmt = (v: number) => (Math.abs(v) >= 100 ? v.toFixed(0) : Math.abs(v) >= 10 ? v.toFixed(1) : v.toFixed(2));

/** The curve editor: click to add a point, drag to move it, double-click or right-click a point to remove it. */
export const AutomationEditor: React.FC<EditorProps> = ({ clip, parts, onChange, onClose }) => {
  const svgRef = useRef<SVGSVGElement>(null);
  const [active, setActive] = useState<number | null>(null);
  /** The point whose outgoing segment the shape buttons change; `null` means the whole clip. */
  const [selected, setSelected] = useState<number | null>(null);
  const [hover, setHover] = useState<{ t: number; v: number } | null>(null);
  const clipRef = useRef(clip);
  clipRef.current = clip;

  const toPoint = (e: { clientX: number; clientY: number }) => {
    const r = svgRef.current!.getBoundingClientRect();
    return {
      t: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)),
      v: Math.min(1, Math.max(0, 1 - (e.clientY - r.top) / r.height)),
    };
  };

  const setPoints = (points: AutomationPoint[]) => onChange({ ...clipRef.current, points });

  const startDrag = (index: number, select = true) => {
    setActive(index);
    if (select) setSelected(index);
    const move = (ev: PointerEvent) => {
      const p = toPoint(ev);
      const pts = clipRef.current.points.map((q, i) => (i === index ? p : q));
      setPoints(pts);
    };
    const up = () => {
      setActive(null);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const onBackgroundDown = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const p = toPoint(e);
    // A new point carries on with the shape of the segment it lands in.
    const before = [...clipRef.current.points].filter((q) => q.t <= p.t).sort((a, b) => b.t - a.t)[0];
    const pts = [...clipRef.current.points, { ...p, shape: before?.shape }];
    clipRef.current = { ...clipRef.current, points: pts };
    setPoints(pts);
    startDrag(pts.length - 1, false);
  };

  const removePoint = (index: number) => {
    if (clip.points.length <= 1) return;
    setSelected(null);
    setPoints(clip.points.filter((_, i) => i !== index));
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const line = curvePath(clip.points, 1000, 100);
  const sel = selected != null && selected < clip.points.length ? selected : null;
  const shapeOf = (p: AutomationPoint): AutomationShape => p.shape ?? "linear";
  const shapeOn = (id: AutomationShape) => (sel != null ? shapeOf(clip.points[sel]) === id : clip.points.every((p) => shapeOf(p) === id));
  const applyShape = (id: AutomationShape) =>
    setPoints(clip.points.map((p, i) => (sel == null || i === sel ? { ...p, shape: id } : p)));
  const rank = sel == null ? 0 : [...clip.points].sort((a, b) => a.t - b.t).indexOf(clip.points[sel]) + 1;
  const toValue = (v: number) => clip.min + (clip.max - clip.min) * v;

  return (
    <div className="auto-editor">
      <div className="auto-editor-head">
        <Activity size={13} />
        {parts.scope !== "Master" && <span className="auto-scope">{parts.scope}</span>}
        <span className="auto-owner">{parts.owner}</span>
        <span className="auto-sep">›</span>
        <strong>{parts.param}</strong>
        <span className="auto-editor-range">
          {fmt(clip.min)} to {fmt(clip.max)}
        </span>
        <span className="auto-editor-hint">
          {hover ? `${fmt(toValue(hover.v))} at ${(hover.t * clip.length_bars + clip.bar + 1).toFixed(2)}` : "Click to add a point · double-click a point to remove"}
        </span>
        <div className="auto-shapes" role="group" aria-label="Curve shape">
          {SHAPES.map(([id, name, tip]) => (
            <button key={id} className={shapeOn(id) ? "on" : ""} title={tip} onClick={() => applyShape(id)}>
              {name}
            </button>
          ))}
        </div>
        <button
          className="auto-scope-chip"
          disabled={sel == null}
          onClick={() => setSelected(null)}
          title={sel == null ? "The shape buttons change every segment. Click a point to change just the segment after it." : "Click to change every segment again"}
        >
          {sel == null ? "Whole clip" : `Point ${rank}`}
        </button>
        <label className="auto-editor-mute">
          <input type="checkbox" checked={clip.muted} onChange={(e) => onChange({ ...clip, muted: e.target.checked })} />
          Mute
        </label>
        <button className="icon-btn sm" onClick={onClose} title="Close (Esc)" aria-label="Close the curve editor">
          <X size={13} />
        </button>
      </div>
      <div className="auto-editor-body">
        <svg
          ref={svgRef}
          className="auto-editor-svg"
          viewBox="0 0 1000 100"
          preserveAspectRatio="none"
          onPointerDown={onBackgroundDown}
          onPointerMove={(e) => setHover(toPoint(e))}
          onPointerLeave={() => setHover(null)}
        >
          {Array.from({ length: Math.max(1, Math.round(clip.length_bars)) + 1 }, (_, b) => (
            <line key={b} className="auto-grid" x1={(b / Math.max(1, clip.length_bars)) * 1000} x2={(b / Math.max(1, clip.length_bars)) * 1000} y1="0" y2="100" vectorEffect="non-scaling-stroke" />
          ))}
          <line className="auto-grid mid" x1="0" x2="1000" y1="50" y2="50" vectorEffect="non-scaling-stroke" />
          <path className="auto-fill" d={`${line} L1000 100 L0 100 Z`} />
          <path className="auto-line" d={line} vectorEffect="non-scaling-stroke" />
        </svg>
        {/* Handles are HTML so they stay round however the curve area is stretched. */}
        {clip.points.map((p, i) => (
          <span
            key={i}
            className={`auto-point ${active === i ? "active" : ""} ${sel === i ? "selected" : ""}`}
            style={{ left: `${p.t * 100}%`, top: `${(1 - p.v) * 100}%` }}
            onPointerDown={(e) => {
              e.stopPropagation();
              if (e.button === 2) return removePoint(i);
              if (e.button === 0) startDrag(i);
            }}
            onDoubleClick={() => removePoint(i)}
            onContextMenu={(e) => e.preventDefault()}
          />
        ))}
      </div>
    </div>
  );
};

interface PickerProps {
  /** The button the list hangs from. */
  anchor: HTMLElement | null;
  project: Project;
  plugins: PluginDescriptor[];
  onPick: (target: TargetGroup["items"][number]["target"]) => void;
  onClose: () => void;
}

/** Choose what a new automation clip controls: master, a channel (volume, pan, plugin knobs) or a mixer insert. */
export const AutomationPicker: React.FC<PickerProps> = ({ anchor, project, plugins, onPick, onClose }) => {
  const groups = listTargets(project, plugins);
  const [open, setOpen] = useState<string | null>(groups[1]?.title ?? groups[0].title);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const away = (e: PointerEvent) => {
      const t = e.target as Node;
      if (ref.current && !ref.current.contains(t) && !anchor?.contains(t)) onClose();
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", esc);
    };
  }, [onClose, anchor]);

  const rect = anchor?.getBoundingClientRect();
  const style: React.CSSProperties = rect
    ? { top: rect.bottom + 6, right: Math.max(8, window.innerWidth - rect.right) }
    : { top: 80, right: 20 };

  return createPortal(
    <div className="auto-picker" ref={ref} role="menu" style={style}>
      <div className="auto-picker-head">Automate…</div>
      <div className="auto-picker-list">
        {groups.map((g) => (
          <div key={g.title} className="auto-picker-group">
            <button className={`auto-picker-title ${open === g.title ? "open" : ""}`} onClick={() => setOpen(open === g.title ? null : g.title)}>
              <ChevronRight size={12} />
              {g.title}
            </button>
            {open === g.title &&
              g.items.map((it) => (
                <button key={it.label} className="auto-picker-item" role="menuitem" onClick={() => onPick(it.target)}>
                  {it.label}
                </button>
              ))}
          </div>
        ))}
      </div>
    </div>,
    document.body,
  );
};

export { targetLabel, targetRange };
