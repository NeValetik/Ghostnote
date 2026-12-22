import React, { useEffect, useRef } from "react";
import { X } from "lucide-react";

interface Props {
  title: string;
  onClose: () => void;
  /** CSS width in pixels. */
  width?: number;
  /** Buttons at the bottom right; use `.gitreq-btn` and `.gitreq-btn.default`. */
  footer?: React.ReactNode;
  /** A quiet line at the bottom left. */
  hint?: React.ReactNode;
  /** While true the dialog can't be dismissed. */
  busy?: boolean;
  className?: string;
  children: React.ReactNode;
}

/** The frame every new dialog uses: title, close button, Escape, click outside, focus. */
export const DialogShell: React.FC<Props> = ({ title, onClose, width = 480, footer, hint, busy = false, className = "", children }) => {
  const ref = useRef<HTMLDivElement>(null);
  const latest = useRef({ onClose, busy });
  latest.current = { onClose, busy };

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const root = ref.current;
    if (root && !root.contains(document.activeElement)) root.focus();
    return () => before?.focus?.();
  }, []);

  // When the focused control goes away, the focus falls out of the dialog. The next key brings it back.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const root = ref.current;
      if (document.activeElement !== document.body || !root) return;
      if ([...document.querySelectorAll(".dlg")].pop() !== root) return;
      root.focus();
      if (e.key === "Escape" && !latest.current.busy) latest.current.onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const onKeyDown = (e: React.KeyboardEvent) => {
    // The dialog owns the keyboard: typing must not play notes or trigger shortcuts.
    e.stopPropagation();
    if (e.key === "Escape" && !busy) onClose();
    if (e.key !== "Tab" || !ref.current) return;
    const items = [...ref.current.querySelectorAll<HTMLElement>("button, input, select, textarea, a[href]")].filter(
      (el) => !el.hasAttribute("disabled") && el.offsetParent !== null,
    );
    const [first, last] = [items[0], items[items.length - 1]];
    if (e.shiftKey && (document.activeElement === first || document.activeElement === ref.current)) {
      e.preventDefault();
      last?.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first?.focus();
    }
  };

  return (
    <div className="gitreq-backdrop" onMouseDown={(e) => e.target === e.currentTarget && !busy && onClose()}>
      <div
        ref={ref}
        className={`gitreq dlg ${className}`}
        style={{ width }}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
        onKeyDown={onKeyDown}
      >
        <div className="dlg-head">
          <h2>{title}</h2>
          <button className="icon-btn" onClick={onClose} disabled={busy} title="Close (Esc)" aria-label="Close">
            <X size={14} />
          </button>
        </div>
        <div className="dlg-body">{children}</div>
        {(footer || hint) && (
          <div className="gitreq-foot">
            <span className="gitreq-hint">{hint}</span>
            {footer}
          </div>
        )}
      </div>
    </div>
  );
};
