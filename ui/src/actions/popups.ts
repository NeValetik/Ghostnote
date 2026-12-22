import { useEffect, useState } from "react";

/** Small menus that hang on a button, by id, so that the search can open them too. */
export type PopupId = "audio-output" | "midi-input" | "automation" | "song-marker" | "roll-chords" | "roll-arp" | "roll-strum" | "roll-humanize";

let wanted: PopupId | null = null;
const listeners = new Set<() => void>();

/** Opens a menu. One whose button is not on screen yet opens when it appears. */
export function openPopup(id: PopupId) {
  wanted = id;
  listeners.forEach((l) => l());
}

/** Like `useState(false)` for whether the menu is open. */
export function usePopup(id: PopupId) {
  const state = useState(false);
  const setOpen = state[1];
  useEffect(() => {
    const take = () => {
      if (wanted !== id) return;
      wanted = null;
      setOpen(true);
    };
    take();
    listeners.add(take);
    return () => {
      listeners.delete(take);
    };
  }, [id, setOpen]);
  return state;
}
