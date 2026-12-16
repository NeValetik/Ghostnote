/**
 * Small pointer-based drag and drop.
 *
 * HTML5 drag and drop is unreliable inside Tauri's Windows webview (the window's
 * native file-drop handling swallows it), so drags are tracked with pointer events.
 *
 * Sources call `beginDrag` from `onPointerDown`. A drag only starts after the pointer
 * moves a few pixels, so plain clicks keep working. Targets register with
 * `useDropTarget`; while something they accept is being dragged, `body` carries
 * `dnd-active dnd-kind-<kind>`, so targets can hint that they take it.
 */
import { useEffect, useRef } from "react";

export type DragPayload =
  | { kind: "plugin"; pluginId: string; name: string }
  | { kind: "sample"; path: string; name: string }
  | { kind: "pattern"; index: number; name: string }
  | { kind: "fx-slot"; bus: number; slot: number; name: string };

export type DragKind = DragPayload["kind"];

export interface DropInfo {
  payload: DragPayload;
  clientX: number;
  clientY: number;
}

interface TargetHandlers {
  accepts: DragKind[];
  onOver?: (info: DropInfo) => void;
  onLeave?: () => void;
  onDrop: (info: DropInfo) => void;
}

const targets = new Map<HTMLElement, TargetHandlers>();
const START_DISTANCE = 5;

const ICONS: Record<DragKind, string> = {
  // Small inline glyphs so the ghost doesn't need React.
  plugin:
    '<svg viewBox="0 0 16 16" width="12" height="12"><path d="M6 12.5a2 2 0 1 1-2-2 2 2 0 0 1 2 2Zm0 0V3l7-1.5v9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><circle cx="11" cy="10.5" r="2" fill="none" stroke="currentColor" stroke-width="1.5"/></svg>',
  sample:
    '<svg viewBox="0 0 16 16" width="12" height="12"><path d="M1.5 8h1.5M4.5 5v6M7 2.5v11M9.5 5.5v5M12 4v8M14.5 8h-1" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>',
  pattern:
    '<svg viewBox="0 0 16 16" width="12" height="12"><rect x="2" y="3" width="4" height="3" rx="1" fill="currentColor"/><rect x="7" y="7" width="7" height="3" rx="1" fill="currentColor"/><rect x="3" y="11" width="5" height="3" rx="1" fill="currentColor" opacity=".6"/></svg>',
  "fx-slot":
    '<svg viewBox="0 0 16 16" width="12" height="12"><circle cx="6" cy="4" r="1.25" fill="currentColor"/><circle cx="10" cy="4" r="1.25" fill="currentColor"/><circle cx="6" cy="8" r="1.25" fill="currentColor"/><circle cx="10" cy="8" r="1.25" fill="currentColor"/><circle cx="6" cy="12" r="1.25" fill="currentColor"/><circle cx="10" cy="12" r="1.25" fill="currentColor"/></svg>',
};

const findTarget = (x: number, y: number, kind: DragKind) => {
  let el = document.elementFromPoint(x, y) as HTMLElement | null;
  while (el) {
    const t = targets.get(el);
    if (t && t.accepts.includes(kind)) return { el, handlers: t };
    el = el.parentElement;
  }
  return null;
};

/** Start tracking a possible drag from a pointerdown on a source element. */
export function beginDrag(e: React.PointerEvent, payload: DragPayload) {
  if (e.button !== 0) return;
  const startX = e.clientX;
  const startY = e.clientY;
  let ghost: HTMLDivElement | null = null;
  let over: { el: HTMLElement; handlers: TargetHandlers } | null = null;
  let x = startX;
  let y = startY;

  const startGhost = () => {
    ghost = document.createElement("div");
    ghost.className = `dnd-ghost dnd-ghost-${payload.kind}`;
    ghost.innerHTML = `<span class="dnd-ghost-icon">${ICONS[payload.kind]}</span><span class="dnd-ghost-label"></span>`;
    (ghost.querySelector(".dnd-ghost-label") as HTMLElement).textContent = payload.name;
    document.body.appendChild(ghost);
    document.body.classList.add("dnd-active", `dnd-kind-${payload.kind}`);
    window.getSelection()?.removeAllRanges();
  };

  const place = () => {
    if (ghost) ghost.style.transform = `translate3d(${x + 12}px, ${y + 10}px, 0)`;
  };

  const setOver = (next: typeof over) => {
    if (over && over.el !== next?.el) {
      over.el.classList.remove("dnd-over");
      over.handlers.onLeave?.();
    }
    if (next && next.el !== over?.el) next.el.classList.add("dnd-over");
    over = next;
    ghost?.classList.toggle("can-drop", !!over);
  };

  const onMove = (ev: PointerEvent) => {
    x = ev.clientX;
    y = ev.clientY;
    if (!ghost) {
      if (Math.hypot(x - startX, y - startY) < START_DISTANCE) return;
      startGhost();
    }
    place();
    const next = findTarget(x, y, payload.kind);
    setOver(next);
    next?.handlers.onOver?.({ payload, clientX: x, clientY: y });
  };

  const finish = (dropped: boolean) => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", onCancel);
    window.removeEventListener("keydown", onKey, true);
    if (!ghost) return;

    const target = over;
    setOver(null);
    document.body.classList.remove("dnd-active", `dnd-kind-${payload.kind}`);
    if (dropped && target) target.handlers.onDrop({ payload, clientX: x, clientY: y });

    // The click that follows a real drag shouldn't also select or play the source.
    const swallow = (ev: MouseEvent) => {
      ev.stopPropagation();
      ev.preventDefault();
    };
    window.addEventListener("click", swallow, { capture: true, once: true });
    window.setTimeout(() => window.removeEventListener("click", swallow, true), 0);

    // Dropped: shrink into place. Cancelled: drift back toward where it came from.
    const g = ghost;
    g.classList.add(dropped && target ? "dropped" : "cancelled");
    if (!(dropped && target)) g.style.transform = `translate3d(${startX + 12}px, ${startY + 10}px, 0)`;
    window.setTimeout(() => g.remove(), 220);
    ghost = null;
  };

  const onUp = () => finish(true);
  const onCancel = () => finish(false);
  const onKey = (ev: KeyboardEvent) => {
    if (ev.key === "Escape" && ghost) {
      ev.stopPropagation();
      finish(false);
    }
  };

  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
  window.addEventListener("pointercancel", onCancel);
  window.addEventListener("keydown", onKey, true);
}

/** Register an element as a drop target for the given payload kinds. */
export function useDropTarget<T extends HTMLElement>(handlers: TargetHandlers) {
  const ref = useRef<T>(null);
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const proxy: TargetHandlers = {
      get accepts() {
        return handlersRef.current.accepts;
      },
      onOver: (info) => handlersRef.current.onOver?.(info),
      onLeave: () => handlersRef.current.onLeave?.(),
      onDrop: (info) => handlersRef.current.onDrop(info),
    };
    targets.set(el, proxy);
    el.dataset.drop = handlersRef.current.accepts.join(" ");
    return () => {
      targets.delete(el);
    };
  }, []);

  return ref;
}
