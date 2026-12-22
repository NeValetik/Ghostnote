import React, { useEffect, useRef } from "react";
import { createPortal } from "react-dom";

export interface LaneMenuItem {
  label: string;
  danger?: boolean;
  run: () => void;
}

/** The right-click menu of what sits in the lanes above the playlist. */
export const LaneMenu: React.FC<{ x: number; y: number; items: LaneMenuItem[]; onClose: () => void }> = ({ x, y, items, onClose }) => {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onDown = (e: PointerEvent) => !ref.current?.contains(e.target as Node) && onClose();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [onClose]);
  return createPortal(
    <div
      ref={ref}
      className="pattern-menu"
      role="menu"
      style={{ left: Math.min(x, window.innerWidth - 160), top: Math.min(y, window.innerHeight - 30 - 27 * items.length) }}
    >
      {items.map((it) => (
        <button
          key={it.label}
          role="menuitem"
          className={it.danger ? "danger" : undefined}
          onClick={() => {
            onClose();
            it.run();
          }}
        >
          {it.label}
        </button>
      ))}
    </div>,
    document.body,
  );
};
