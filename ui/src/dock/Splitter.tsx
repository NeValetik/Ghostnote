import React, { useLayoutEffect, useRef } from "react";

interface Props {
  /** Remembers the width under this name. */
  id: string;
  /** Which neighbour is resized: the element before or after the splitter. */
  pane: "before" | "after";
  size: number;
  min: number;
  max: number;
  label: string;
}

const key = (id: string) => `ghostnote.split.${id}`;

function savedSize(id: string): number | null {
  try {
    const n = Number(localStorage.getItem(key(id)));
    return Number.isFinite(n) && n > 0 ? n : null;
  } catch {
    return null;
  }
}

/** A border between two parts of one window that can be dragged. Double-click puts it back. */
export const Splitter: React.FC<Props> = ({ id, pane, size, min, max, label }) => {
  const ref = useRef<HTMLDivElement>(null);
  const clamp = (n: number) => Math.round(Math.max(min, Math.min(max, n)));
  const target = () => (pane === "before" ? ref.current?.previousElementSibling : ref.current?.nextElementSibling) as HTMLElement | null;
  const apply = (n: number, save = true) => {
    const el = target();
    if (!el) return;
    el.style.width = `${clamp(n)}px`;
    ref.current?.setAttribute("aria-valuenow", String(clamp(n)));
    if (!save) return;
    try {
      localStorage.setItem(key(id), String(clamp(n)));
    } catch {
      /* storage unavailable: the width holds until the window closes */
    }
  };
  useLayoutEffect(() => apply(savedSize(id) ?? size, false), []);

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    const el = target();
    if (e.button !== 0 || !el) return;
    e.preventDefault();
    const handle = e.currentTarget;
    const from = el.offsetWidth;
    const x = e.clientX;
    handle.classList.add("active");
    document.body.classList.add("split-dragging");
    const move = (ev: PointerEvent) => apply(from + (pane === "before" ? ev.clientX - x : x - ev.clientX));
    const end = () => {
      handle.classList.remove("active");
      document.body.classList.remove("split-dragging");
      window.removeEventListener("pointermove", move);
      ["pointerup", "pointercancel", "blur"].forEach((t) => window.removeEventListener(t, end));
    };
    window.addEventListener("pointermove", move);
    ["pointerup", "pointercancel", "blur"].forEach((t) => window.addEventListener(t, end));
  };

  return (
    <div
      ref={ref}
      className={`splitter splitter-${id.replace(".", "-")}`}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      onPointerDown={onPointerDown}
      onDoubleClick={() => apply(size)}
      onKeyDown={(e) => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        e.stopPropagation();
        const step = (e.key === "ArrowRight" ? 10 : -10) * (pane === "before" ? 1 : -1);
        apply((target()?.offsetWidth ?? size) + step);
      }}
    />
  );
};
