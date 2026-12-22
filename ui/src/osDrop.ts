/**
 * Files dragged in from the desktop (Explorer / Finder), desktop app only.
 *
 * Tauri's webview swallows OS file drops, so they arrive as a window event with the file paths and a
 * physical pixel position instead of as DOM events. One shared listener fans them out to whichever
 * component is under the pointer; each component hit-tests with `document.elementFromPoint`.
 */
import { useEffect, useRef } from "react";
import { isMac } from "./actions/keybindings";
import { isTauri } from "./bridge";
import { getSetting } from "./settings/settings";

export const AUDIO_EXTENSIONS = ["wav", "mp3", "ogg", "flac", "aif", "aiff", "m4a"];

export const isAudioPath = (p: string) => AUDIO_EXTENSIONS.includes((p.split(".").pop() ?? "").toLowerCase());
export const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;

export interface OsDropEvent {
  /** Audio files only. */
  paths: string[];
  /** Pointer position in CSS pixels, ready for `document.elementFromPoint`. */
  x: number;
  y: number;
}

export interface OsDropHandlers {
  onOver?: (e: OsDropEvent) => void;
  onLeave?: () => void;
  onDrop?: (e: OsDropEvent) => void;
}

const handlers = new Set<{ current: OsDropHandlers }>();
let unlisten: (() => void) | null = null;
let starting = false;
let lastPaths: string[] = [];

async function start() {
  if (unlisten || starting || !isTauri) return;
  starting = true;
  try {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    unlisten = await getCurrentWebview().onDragDropEvent((event) => {
      const p = event.payload;
      if (p.type === "leave") {
        lastPaths = [];
        handlers.forEach((h) => h.current.onLeave?.());
        return;
      }
      if (p.type === "enter" || p.type === "drop") lastPaths = p.paths.filter(isAudioPath);
      // On a Mac the pixel ratio doesn't include the zoom from Settings.
      const zoom = isMac ? getSetting("appearance.zoom") / 100 : 1;
      const scale = (window.devicePixelRatio || 1) * zoom;
      const e: OsDropEvent = { paths: lastPaths, x: p.position.x / scale, y: p.position.y / scale };
      if (e.paths.length === 0) return;
      if (p.type === "drop") {
        handlers.forEach((h) => h.current.onDrop?.(e));
        lastPaths = [];
      } else {
        handlers.forEach((h) => h.current.onOver?.(e));
      }
    });
  } finally {
    starting = false;
  }
}

/** Register handlers while the component is mounted. Does nothing in the browser demo. */
export function useOsFileDrop(h: OsDropHandlers) {
  const ref = useRef(h);
  ref.current = h;
  useEffect(() => {
    if (!isTauri) return;
    handlers.add(ref);
    void start();
    return () => {
      handlers.delete(ref);
      if (handlers.size === 0 && unlisten) {
        unlisten();
        unlisten = null;
      }
    };
  }, []);
}
