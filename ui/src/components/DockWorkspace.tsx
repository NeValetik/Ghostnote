import React, { createContext, useContext, useEffect, useRef, useState } from "react";
import {
  DockviewReact,
  type DockviewApi,
  type DockviewReadyEvent,
  type IDockviewHeaderActionsProps,
  type IDockviewPanelHeaderProps,
  type IDockviewPanelProps,
} from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { enableDockDrag } from "../dock/dockDrag";
import { ErrorBoundary } from "../diagnostics/ErrorBoundary";
import { getSetting, useSetting } from "../settings/settings";
import { AudioWaveform, FolderOpen, Gauge, GitBranch, Grid3x3, History, ListMusic, Maximize2, Minimize2, Pin, PictureInPicture2, SlidersHorizontal, SlidersVertical, X, type LucideIcon } from "lucide-react";

/**
 * FL Studio-style window manager. Every tool (browser, channel rack, playlist / piano roll, mixer,
 * device rack) is a window you can drag by its title tab to re-dock, split, stack as tabs, pull out
 * as a floating window, maximize, or resize by its edges. The layout is saved between sessions.
 */

export type DockPanelId = "browser" | "rack" | "editor" | "mixer" | "device" | "git" | "edits" | "meters";
export type OptionalPanelId = DockPanelId;

const PANEL_TITLES: Record<DockPanelId, string> = {
  browser: "Browser",
  rack: "Channel Rack",
  editor: "Playlist / Piano roll",
  mixer: "Mixer",
  device: "Device Rack",
  git: "Versions",
  edits: "Edits",
  meters: "Meters",
};

const CLOSABLE: Record<DockPanelId, boolean> = {
  browser: true,
  rack: true,
  editor: true,
  mixer: true,
  device: true,
  git: true,
  edits: true,
  meters: true,
};

const LAYOUT_KEY = "ghostnote.layout.v1";

export const DockPanelsContext = createContext<Partial<Record<DockPanelId, React.ReactNode>>>({});

const PanelBody: React.FC<IDockviewPanelProps> = ({ api }) => {
  const nodes = useContext(DockPanelsContext);
  const id = api.id as DockPanelId;
  return (
    <div className="dock-panel-body">
      <ErrorBoundary name={PANEL_TITLES[id] ?? "This panel"}>{nodes[id]}</ErrorBoundary>
    </div>
  );
};

const PANEL_ICONS: Record<DockPanelId, LucideIcon> = {
  browser: FolderOpen,
  rack: Grid3x3,
  editor: ListMusic,
  mixer: SlidersVertical,
  device: SlidersHorizontal,
  git: GitBranch,
  edits: History,
  meters: Gauge,
};

const PanelTab: React.FC<IDockviewPanelHeaderProps> = ({ api }) => {
  const id = api.id as DockPanelId;
  const Icon = PANEL_ICONS[id] ?? AudioWaveform;
  return (
    <div
      className="dock-tab"
      data-panel={id}
      title={`${api.title}: drag to move, double-click to fill the workspace`}
      onAuxClick={(e) => e.button === 1 && CLOSABLE[id] && api.close()}
    >
      <Icon className="dock-tab-icon" size={13} aria-hidden="true" />
      <span className="dock-tab-title">{api.title}</span>
      {CLOSABLE[id] && (
        <button className="dock-tab-close" title="Close" aria-label={`Close ${api.title}`} onClick={() => api.close()}>
          <X size={11} />
        </button>
      )}
    </div>
  );
};

/** Per-window buttons at the right end of the header: float / dock, maximize / restore, close. */
const HeaderActions: React.FC<IDockviewHeaderActionsProps> = ({ group, containerApi }) => {
  const [, bump] = useState(0);
  useEffect(() => {
    const subs = [
      group.api.onDidLocationChange(() => bump((n) => n + 1)),
      containerApi.onDidMaximizedGroupChange(() => bump((n) => n + 1)),
    ];
    return () => subs.forEach((s) => s.dispose());
  }, [group, containerApi]);

  const floating = group.api.location.type === "floating";
  const maximized = group.api.isMaximized();

  const toggleFloat = () => {
    if (group.api.isMaximized()) group.api.exitMaximized();
    if (floating) {
      // Back to the side this window normally lives on.
      const has = (id: DockPanelId) => group.panels.some((p) => p.id === id);
      const keep = containerApi.groups.filter((g) => g !== group && g.api.location.type === "grid" && g.api.width < containerApi.width / 2).map((g) => ({ g, width: g.api.width }));
      const low = has("mixer") || has("device") || has("meters");
      const position = low ? "bottom" : has("browser") ? (getSetting("layout.browserSide") as "left" | "right") : "right";
      const panel = group.activePanel;
      const size = low ? { height: Math.round(containerApi.height * 0.45) } : { width: has("browser") ? 232 : Math.round(containerApi.width * 0.35) };
      group.api.moveTo({ position });
      keep.forEach(({ g, width }) => g.api.setSize({ width }));
      panel?.api.setSize(size);
    } else {
      const w = Math.min(640, Math.round(containerApi.width * 0.6));
      const h = Math.min(420, Math.round(containerApi.height * 0.6));
      containerApi.addFloatingGroup(group, {
        width: w,
        height: h,
        x: Math.round((containerApi.width - w) / 2),
        y: Math.round((containerApi.height - h) / 3),
      });
    }
  };

  return (
    <div className="dock-actions">
      <button
        className="dock-action"
        title={floating ? "Dock window" : "Float window"}
        onClick={toggleFloat}
      >
        {floating ? <Pin size={12} /> : <PictureInPicture2 size={12} />}
      </button>
      <button
        className="dock-action"
        title={maximized ? "Restore window" : "Maximize window"}
        onClick={() => (maximized ? group.api.exitMaximized() : group.api.maximize())}
      >
        {maximized ? <Minimize2 size={12} /> : <Maximize2 size={12} />}
      </button>
    </div>
  );
};

const COMPONENTS = { panel: PanelBody };
const TAB_COMPONENTS = { tab: PanelTab };
const THEME = { name: "ghostnote", className: "dockview-theme-ghostnote", gap: 6 };

function addPanel(
  api: DockviewApi,
  id: DockPanelId,
  position?: Parameters<DockviewApi["addPanel"]>[0]["position"],
) {
  return api.addPanel({
    id,
    component: "panel",
    tabComponent: "tab",
    title: PANEL_TITLES[id],
    params: { closable: CLOSABLE[id] },
    minimumWidth: id === "browser" ? 170 : 220,
    minimumHeight: 110,
    position,
  });
}

/** Versions and the edit history open as tabs next to the browser when there is one. */
function addGitPanel(api: DockviewApi, id: "git" | "edits" = "git") {
  const browser = api.getPanel("browser");
  return addPanel(api, id, browser ? { referencePanel: browser, direction: "within" } : { direction: "left" });
}

/** Meters sit to the right of the mixer when there is one. */
function addMetersPanel(api: DockviewApi) {
  const mixer = api.getPanel("mixer");
  const anchor = mixer ?? api.getPanel("rack") ?? api.getPanel("editor");
  const panel = addPanel(api, "meters", anchor ? { referencePanel: anchor, direction: mixer ? "right" : "below" } : { direction: "below" });
  panel.api.setSize({ width: 460 });
  return panel;
}

function buildDefaultLayout(api: DockviewApi, visible: Record<OptionalPanelId, boolean>) {
  api.clear();
  const rack = addPanel(api, "rack");
  addPanel(api, "editor", { referencePanel: rack, direction: "right" });
  // (rack and editor are always part of the default layout)
  const mixer = visible.mixer ? addPanel(api, "mixer", { direction: "below" }) : null;
  const browser = visible.browser ? addPanel(api, "browser", { direction: getSetting("layout.browserSide") as "left" | "right" }) : null;
  if (visible.device) addPanel(api, "device", { direction: "below" });
  if (visible.git) addGitPanel(api);
  if (visible.edits) addGitPanel(api, "edits");
  if (visible.meters) addMetersPanel(api);

  const w = api.width;
  const h = api.height;
  if (browser) browser.api.setSize({ width: 232 });
  rack.api.setSize({ width: Math.round((w - (browser ? 232 : 0)) * 0.5) });
  if (mixer) mixer.api.setSize({ height: Math.round(h * 0.55) });
  rack.api.setActive();
}

interface DockWorkspaceProps {
  panels: Partial<Record<DockPanelId, React.ReactNode>>;
  visible: Record<OptionalPanelId, boolean>;
  onVisibleChange: (id: OptionalPanelId, visible: boolean) => void;
  editorExpanded: boolean;
  onEditorExpandedChange: (expanded: boolean) => void;
  /** Bump to throw the saved layout away and rebuild the default one. */
  resetToken: number;
}

export const DockWorkspace: React.FC<DockWorkspaceProps> = ({
  panels,
  visible,
  onVisibleChange,
  editorExpanded,
  onEditorExpandedChange,
  resetToken,
}) => {
  const apiRef = useRef<DockviewApi | null>(null);
  const [ready, setReady] = useState(false);
  const latest = useRef({ visible, onVisibleChange, onEditorExpandedChange });
  latest.current = { visible, onVisibleChange, onEditorExpandedChange };

  const onReady = (e: DockviewReadyEvent) => {
    const api = e.api;
    apiRef.current = api;
    let restored = false;
    try {
      const saved = localStorage.getItem(LAYOUT_KEY);
      if (saved) {
        api.fromJSON(JSON.parse(saved));
        // Windows the user closed are simply absent; they come back from the View menu.
        restored = api.panels.length > 0;
      }
    } catch {
      restored = false;
    }
    if (!restored) buildDefaultLayout(api, latest.current.visible);

    let saveTimer: number | undefined;
    api.onDidLayoutChange(() => {
      window.clearTimeout(saveTimer);
      saveTimer = window.setTimeout(() => {
        try {
          localStorage.setItem(LAYOUT_KEY, JSON.stringify(api.toJSON()));
        } catch {
          /* storage full or unavailable: layout just isn't remembered */
        }
      }, 300);
    });
    api.onDidRemovePanel((p) => {
      latest.current.onVisibleChange(p.id as OptionalPanelId, false);
      if (p.id === "editor") latest.current.onEditorExpandedChange(false);
    });
    api.onDidMaximizedGroupChange((ev) => {
      if (ev.group.panels.some((p) => p.id === "editor")) {
        latest.current.onEditorExpandedChange(ev.isMaximized);
      }
    });
    setReady(true);
  };

  // Menu toggles / View menu: open or close the optional windows.
  useEffect(() => {
    const api = apiRef.current;
    if (!ready || !api) return;
    (["rack", "editor", "browser", "mixer", "device", "git", "edits", "meters"] as const).forEach((id) => {
      const existing = api.getPanel(id);
      if (visible[id] && !existing) {
        const anchor = api.getPanel("rack") ?? api.getPanel("editor");
        if (id === "rack") {
          const editor = api.getPanel("editor");
          addPanel(api, id, editor ? { referencePanel: editor, direction: "left" } : { direction: "left" }).api.setActive();
        } else if (id === "editor") {
          const rack = api.getPanel("rack");
          addPanel(api, id, rack ? { referencePanel: rack, direction: "right" } : { direction: "right" }).api.setActive();
        } else if (id === "browser") addPanel(api, id, { direction: getSetting("layout.browserSide") as "left" | "right" }).api.setSize({ width: 232 });
        else if (id === "git" || id === "edits") addGitPanel(api, id).api.setActive();
        else if (id === "meters") addMetersPanel(api).api.setActive();
        else addPanel(api, id, anchor ? { referencePanel: anchor, direction: "below" } : { direction: "below" });
      } else if (!visible[id] && existing) {
        api.removePanel(existing);
      }
    });
  }, [ready, visible.rack, visible.editor, visible.browser, visible.mixer, visible.device, visible.git, visible.edits, visible.meters]);

  // Maximize / restore the editor from its own expand button or Esc.
  useEffect(() => {
    const api = apiRef.current;
    const editor = api?.getPanel("editor");
    if (!ready || !api || !editor) return;
    if (editorExpanded && !editor.group.api.isMaximized()) editor.group.api.maximize();
    else if (!editorExpanded && editor.group.api.isMaximized()) editor.group.api.exitMaximized();
  }, [ready, editorExpanded]);

  // Dockview's own dragging doesn't work in the desktop app; see dock/dockDrag.ts.
  const hostRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (ready && apiRef.current && hostRef.current) return enableDockDrag(apiRef.current, hostRef.current);
  }, [ready]);

  // Settings > Layout: move the browser, with its tabs, to the chosen side.
  const browserSide = useSetting("layout.browserSide") as "left" | "right";
  const sideRef = useRef(browserSide);
  useEffect(() => {
    const api = apiRef.current;
    if (!ready || !api || sideRef.current === browserSide) return;
    sideRef.current = browserSide;
    const group = api.getPanel("browser")?.group;
    if (!group || api.groups.length < 2) return;
    if (api.hasMaximizedGroup()) api.exitMaximizedGroup();
    const width = group.api.width;
    group.api.moveTo({ position: browserSide });
    api.getPanel("browser")?.api.setSize({ width });
  }, [ready, browserSide]);

  const firstReset = useRef(resetToken);
  useEffect(() => {
    const api = apiRef.current;
    if (!ready || !api || resetToken === firstReset.current) return;
    firstReset.current = resetToken;
    try {
      localStorage.removeItem(LAYOUT_KEY);
    } catch {
      /* storage unavailable */
    }
    const v = latest.current.visible;
    buildDefaultLayout(api, { ...v, rack: true, editor: true, browser: true, mixer: true });
    (["rack", "editor", "browser", "mixer"] as const).forEach((id) => latest.current.onVisibleChange(id, true));
  }, [ready, resetToken]);

  return (
    <DockPanelsContext.Provider value={panels}>
      <div className="dock-frame" ref={hostRef}>
      <DockviewReact
        className="dock-root"
        disableDnd
        disableTabsOverflowList
        components={COMPONENTS}
        tabComponents={TAB_COMPONENTS}
        defaultTabComponent={PanelTab}
        rightHeaderActionsComponent={HeaderActions}
        theme={THEME}
        floatingGroupBounds="boundedWithinViewport"
        onReady={onReady}
      />
      </div>
    </DockPanelsContext.Provider>
  );
};
