import React, { useCallback, useEffect, useRef, useState } from "react";
import { ListMusic, Music, X } from "lucide-react";
import type { Channel } from "../types";

/**
 * Editor tabs for the main pane, like VS Code: the playlist is always the first tab, and each
 * channel's piano roll can be open in its own tab.
 *
 * A single click opens a *preview* tab (italic), which the next single click reuses. Double-
 * clicking, or editing in it, keeps it ("pins" it). Close with × or a middle click.
 */
export interface RollTab {
  channelId: number;
  preview: boolean;
}

export type ActiveEditor = "playlist" | number;

export function useEditorTabs(
  channels: Channel[],
  onActivateChannel: (id: number) => void,
  /** Called when the user opens an editor on purpose, so a closed editor window can come back. */
  onReveal?: () => void
) {
  const [tabs, setTabs] = useState<RollTab[]>([]);
  const [active, setActive] = useState<ActiveEditor>("playlist");
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const activeRef = useRef(active);
  activeRef.current = active;
  const activateRef = useRef(onActivateChannel);
  activateRef.current = onActivateChannel;
  const revealRef = useRef(onReveal);
  revealRef.current = onReveal;

  const update = (next: RollTab[]) => {
    tabsRef.current = next;
    setTabs(next);
  };

  /** Opens a channel's piano roll: as a preview, or pinned. */
  const openRoll = useCallback((channelId: number, pin = false, reveal = true) => {
    const cur = tabsRef.current;
    const existing = cur.find((t) => t.channelId === channelId);
    if (existing) {
      if (pin && existing.preview) update(cur.map((t) => (t.channelId === channelId ? { ...t, preview: false } : t)));
    } else if (pin) {
      update([...cur, { channelId, preview: false }]);
    } else {
      const previewIdx = cur.findIndex((t) => t.preview);
      update(
        previewIdx >= 0
          ? cur.map((t, i) => (i === previewIdx ? { channelId, preview: true } : t))
          : [...cur, { channelId, preview: true }]
      );
    }
    setActive(channelId);
    activateRef.current(channelId);
    if (reveal) revealRef.current?.();
  }, []);

  const pin = useCallback((channelId: number) => {
    const cur = tabsRef.current;
    if (cur.some((t) => t.channelId === channelId && t.preview)) {
      update(cur.map((t) => (t.channelId === channelId ? { ...t, preview: false } : t)));
    }
  }, []);

  const close = useCallback((channelId: number) => {
    const cur = tabsRef.current;
    const idx = cur.findIndex((t) => t.channelId === channelId);
    if (idx < 0) return;
    const next = cur.filter((t) => t.channelId !== channelId);
    update(next);
    if (activeRef.current === channelId) {
      // Like VS Code: the tab to the left takes over, else the one to the right.
      const neighbour = next[idx - 1] ?? next[idx];
      setActive(neighbour ? neighbour.channelId : "playlist");
      if (neighbour) activateRef.current(neighbour.channelId);
    }
  }, []);

  const showPlaylist = useCallback(() => {
    setActive("playlist");
    revealRef.current?.();
  }, []);

  const activate = useCallback((editor: ActiveEditor) => {
    setActive(editor);
    if (editor !== "playlist") activateRef.current(editor);
    revealRef.current?.();
  }, []);

  /**
   * The rack's selection changed. A preview tab follows it (so clicking through channels
   * browses their piano rolls), a pinned one stays.
   */
  const followSelection = useCallback(
    (channelId: number) => {
      const a = activeRef.current;
      if (a === "playlist" || a === channelId) return;
      const tab = tabsRef.current.find((t) => t.channelId === a);
      if (tab?.preview) openRoll(channelId, false, false);
    },
    [openRoll]
  );

  // Tabs of deleted channels close.
  useEffect(() => {
    const ids = new Set(channels.map((c) => c.id));
    const cur = tabsRef.current;
    if (cur.every((t) => ids.has(t.channelId))) return;
    update(cur.filter((t) => ids.has(t.channelId)));
    if (typeof activeRef.current === "number" && !ids.has(activeRef.current)) setActive("playlist");
  }, [channels]);

  return { tabs, active, openRoll, pin, close, showPlaylist, activate, followSelection };
}

interface EditorTabStripProps {
  tabs: RollTab[];
  active: ActiveEditor;
  channels: Channel[];
  onActivate: (editor: ActiveEditor) => void;
  onPin: (channelId: number) => void;
  onClose: (channelId: number) => void;
}

export const EditorTabStrip: React.FC<EditorTabStripProps> = ({
  tabs,
  active,
  channels,
  onActivate,
  onPin,
  onClose,
}) => {
  const stripRef = useRef<HTMLDivElement>(null);

  // Keep the active tab in view when there are many.
  useEffect(() => {
    stripRef.current?.querySelector(".editor-tab.active")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active, tabs.length]);

  return (
    <div
      className="editor-tabs"
      ref={stripRef}
      onWheel={(e) => {
        // Vertical wheel scrolls the strip sideways.
        if (e.deltaY !== 0) e.currentTarget.scrollLeft += e.deltaY;
      }}
    >
      <button
        className={`editor-tab ${active === "playlist" ? "active" : ""}`}
        onClick={() => onActivate("playlist")}
        title="Playlist (F5)"
      >
        <ListMusic size={12} />
        <span className="editor-tab-name">Playlist</span>
      </button>
      {tabs.map((t) => {
        const ch = channels.find((c) => c.id === t.channelId);
        if (!ch) return null;
        const [r, g, b] = ch.color ?? [154, 140, 236];
        return (
          <div
            key={t.channelId}
            role="tab"
            className={`editor-tab ${active === t.channelId ? "active" : ""} ${t.preview ? "preview" : ""}`}
            onClick={() => onActivate(t.channelId)}
            onDoubleClick={() => onPin(t.channelId)}
            onAuxClick={(e) => {
              if (e.button === 1) onClose(t.channelId);
            }}
            onMouseDown={(e) => {
              if (e.button === 1) e.preventDefault(); // no autoscroll on middle click
            }}
            title={`${ch.name} — piano roll${t.preview ? " (preview: double-click to keep)" : ""}`}
          >
            <Music size={12} style={{ color: `rgb(${r} ${g} ${b})` }} />
            <span className="editor-tab-name">{ch.name}</span>
            <button
              className="editor-tab-close"
              onClick={(e) => {
                e.stopPropagation();
                onClose(t.channelId);
              }}
              title="Close (middle-click)"
            >
              <X size={11} />
            </button>
          </div>
        );
      })}
    </div>
  );
};
