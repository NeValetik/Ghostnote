/**
 * Right-click menu for anything that can be automated (faders, pans, knobs, effect parameters):
 * "Create automation clip", plus "Edit" when the parameter already has one, and learning a MIDI control.
 *
 * Controls call `useAutomationMenu().open(event, target)`. Without a provider (tests) it does nothing.
 */
import React, { createContext, useContext, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Activity, Pencil, SlidersVertical, X } from "lucide-react";
import type { AutomationClip, AutomationTarget } from "./types";
import { sameTarget, type TargetParts } from "./automation";
import type { MidiControls } from "./midi/useMidiControls";

interface MenuApi {
  open: (e: React.MouseEvent, target: AutomationTarget) => void;
}

const Ctx = createContext<MenuApi>({ open: () => {} });

export const useAutomationMenu = () => useContext(Ctx);

interface ProviderProps {
  clips: AutomationClip[];
  parts: (target: AutomationTarget) => TargetParts;
  onCreate: (target: AutomationTarget) => void;
  onEdit: (clipId: number) => void;
  midi: Pick<MidiControls, "learn" | "forget" | "nameFor">;
  children: React.ReactNode;
}

export const AutomationMenuProvider: React.FC<ProviderProps> = ({ clips, parts, onCreate, onEdit, midi, children }) => {
  const [menu, setMenu] = useState<{ x: number; y: number; target: AutomationTarget } | null>(null);
  const ref = useRef<HTMLDivElement>(null);

  const api = useMemo<MenuApi>(
    () => ({
      open: (e, target) => {
        e.preventDefault();
        e.stopPropagation();
        setMenu({ x: e.clientX, y: e.clientY, target });
      },
    }),
    [],
  );

  useEffect(() => {
    if (!menu) return;
    const away = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setMenu(null);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setMenu(null);
    const close = () => setMenu(null);
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", esc);
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", esc);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
    };
  }, [menu]);

  const existing = menu ? clips.find((c) => sameTarget(c.target, menu.target)) : undefined;
  const control = menu ? midi.nameFor(menu.target) : undefined;
  const info = menu ? parts(menu.target) : null;

  return (
    <Ctx.Provider value={api}>
      {children}
      {menu &&
        info &&
        createPortal(
          <div
            ref={ref}
            className="context-menu auto-context"
            role="menu"
            style={{
              position: "fixed",
              left: Math.min(menu.x, window.innerWidth - 230),
              top: Math.min(menu.y, window.innerHeight - 170),
              zIndex: 600,
            }}
            onContextMenu={(e) => e.preventDefault()}
          >
            <div className="auto-context-title">
              <span className="auto-context-scope">{info.scope}</span>
              <span className="auto-context-name">
                <span className="auto-context-owner">{info.owner}</span>
                <span className="auto-context-sep">›</span>
                <span className="auto-context-param">{info.param}</span>
              </span>
            </div>
            <button
              role="menuitem"
              className="context-item"
              onClick={() => {
                onCreate(menu.target);
                setMenu(null);
              }}
            >
              <Activity size={13} />
              <span>Create automation clip</span>
            </button>
            {existing && (
              <button
                role="menuitem"
                className="context-item"
                onClick={() => {
                  onEdit(existing.id);
                  setMenu(null);
                }}
              >
                <Pencil size={13} />
                <span>Edit automation clip</span>
              </button>
            )}
            <button
              role="menuitem"
              className="context-item"
              onClick={() => {
                midi.learn(menu.target);
                setMenu(null);
              }}
            >
              <SlidersVertical size={13} />
              <span>Learn MIDI control</span>
            </button>
            {control && (
              <button
                role="menuitem"
                className="context-item"
                onClick={() => {
                  midi.forget(menu.target);
                  setMenu(null);
                }}
              >
                <X size={13} />
                <span>Forget {control}</span>
              </button>
            )}
          </div>,
          document.body,
        )}
    </Ctx.Provider>
  );
};
