import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import "./PatternMenu.css";

interface MenuProps {
  x: number;
  y: number;
  canDelete: boolean;
  onRename: () => void;
  onDelete: () => void;
  onClose: () => void;
}

/** Right-click menu of a pattern or sound in the composition's list. */
export const PatternMenu: React.FC<MenuProps> = ({ x, y, canDelete, onRename, onDelete, onClose }) => {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setPos({
      x: Math.min(x, window.innerWidth - el.offsetWidth - 4),
      y: Math.min(y, window.innerHeight - el.offsetHeight - 4),
    });
  }, [x, y]);

  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      onClose();
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);

  return createPortal(
    <div ref={ref} className="pattern-menu" role="menu" style={{ left: pos.x, top: pos.y }} onContextMenu={(e) => e.preventDefault()}>
      <button role="menuitem" onClick={onRename}>
        Rename <kbd>F2</kbd>
      </button>
      <button role="menuitem" className="danger" disabled={!canDelete} onClick={onDelete} title={canDelete ? undefined : "A project needs at least one pattern"}>
        Delete <kbd>Del</kbd>
      </button>
    </div>,
    document.body
  );
};

/** The name of a list item while it is being renamed. Enter or clicking away saves, Escape doesn't. */
export const RenameField: React.FC<{ name: string; onDone: (name: string | null) => void }> = ({ name, onDone }) => {
  const [value, setValue] = useState(name);
  const finished = useRef(false);
  const finish = (result: string | null) => {
    if (finished.current) return;
    finished.current = true;
    onDone(result);
  };
  return (
    <input
      className="picker-rename"
      value={value}
      autoFocus
      spellCheck={false}
      aria-label="Name"
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => setValue(e.target.value)}
      onBlur={() => finish(value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(value);
        else if (e.key === "Escape") finish(null);
      }}
    />
  );
};

export const ConfirmDelete: React.FC<{ name: string; clips: number; onDelete: () => void; onCancel: () => void }> = ({
  name,
  clips,
  onDelete,
  onCancel,
}) => {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      e.stopPropagation();
      if (e.key === "Escape") onCancel();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onCancel]);

  return createPortal(
    <div className="gitreq-backdrop">
      <div className="gitreq" role="alertdialog" aria-modal="true" aria-label={`Delete ${name}`}>
        <div className="gitreq-titlebar">
          <span className="gitreq-titlebar-mark" aria-hidden="true" />
          <span>Delete</span>
        </div>
        <div className="gitreq-main">
          <div className="gitreq-content">
            <h2 className="gitreq-title">Delete “{name}”?</h2>
            <p className="gitreq-text">
              It's on the composition {clips === 1 ? "once" : `${clips} times`}. {clips === 1 ? "That clip" : "Those clips"} will be removed too.
            </p>
          </div>
        </div>
        <div className="gitreq-foot">
          <span className="gitreq-hint" />
          <button type="button" className="gitreq-btn" onClick={onCancel}>
            Cancel
          </button>
          <button type="button" className="gitreq-btn default" autoFocus onClick={onDelete}>
            Delete
          </button>
        </div>
      </div>
    </div>,
    document.body
  );
};
