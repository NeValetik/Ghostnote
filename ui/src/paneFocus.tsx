import { createContext, useContext, useRef } from "react";
import { isDialogOpen } from "./dialogs/dialogStore";

/** The app's panels. The focused one gets an outline and receives Ctrl+A / Delete. */
export type PaneId = "rack" | "playlist" | "roll" | "mixer" | "browser" | "device";

interface PaneFocus {
  focused: PaneId | null;
  setFocused: (pane: PaneId) => void;
}

export const PaneFocusContext = createContext<PaneFocus>({
  focused: null,
  setFocused: () => {},
});

/**
 * Focus for one panel. Spread `paneProps` on the panel's root element; clicking anywhere in
 * it focuses the panel. `focusedRef` is for window key handlers, so they can stay registered.
 */
export function usePaneFocus(id: PaneId) {
  const { focused, setFocused } = useContext(PaneFocusContext);
  const isFocused = focused === id;
  const focusedRef = useRef(isFocused);
  focusedRef.current = isFocused;
  return {
    isFocused,
    focusedRef,
    paneProps: {
      onPointerDownCapture: () => setFocused(id),
      "data-focused": isFocused ? "" : undefined,
    },
  };
}

/** True when a key event is not for the panels: it is aimed at a text field or an open dialog. */
export function isTypingTarget(e: KeyboardEvent): boolean {
  if (isDialogOpen()) return true;
  const t = e.target as HTMLElement | null;
  return !!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable);
}
