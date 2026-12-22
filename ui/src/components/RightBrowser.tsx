import React, { useEffect, useMemo, useRef, useState } from "react";
import { getSetting } from "../settings/settings";
import {
  Search,
  RefreshCw,
  FolderPlus,
  Folder,
  FolderOpen,
  Plus,
  Play,
  ChevronRight,
  ArrowLeftRight,
  Download,
} from "lucide-react";
import {
  auditionLocalSample,
  auditionSynthPreview,
  type PreviewHandle,
  type WavePeaks,
} from "../bridge";
import { WaveThumb, drawPeaks, sizeCanvas, usePeaks, type WaveSource } from "./Waveform";
import type { BrowserNode, PluginDescriptor, Project } from "../types";
import { beginDrag } from "../dnd";
import { usePaneFocus } from "../paneFocus";
import { PluginIcon } from "./PluginIcon";
import { accent, accentHi } from "../settings/accent";
import { useSetting } from "../settings/settings";

interface RightBrowserProps {
  project: Project;
  plugins: PluginDescriptor[];
  discoveredVst: PluginDescriptor[];
  sampleTrees: BrowserNode[];
  selectedChannelId: number;
  dockSide: "left" | "right";
  onToggleDockSide?: () => void;
  onAddChannel: (pluginId: string, customName?: string) => void;
  onAddSampleChannel: (path: string, name?: string) => void;
  onSelectChannel: (id: number) => void;
  onSelectPattern: (idx: number) => void;
  onRescanPlugins: () => void;
  onAddSampleFolder: () => void;
  /** Opens the window that downloads free open-source plugins. Desktop app only. */
  onGetPlugins?: () => void;
  onSetHint: (text: string) => void;
}

type BrowserTab = "all" | "sounds" | "plugins" | "project";

function firstAudioNode(nodes: BrowserNode[]): BrowserNode | null {
  for (const node of nodes) {
    if (node.kind === "audio") return node;
    const nested = firstAudioNode(node.children);
    if (nested) return nested;
  }
  return null;
}

export const RightBrowser: React.FC<RightBrowserProps> = ({
  project,
  plugins,
  discoveredVst,
  sampleTrees,
  selectedChannelId,
  dockSide,
  onToggleDockSide,
  onAddChannel,
  onAddSampleChannel,
  onSelectChannel,
  onSelectPattern,
  onRescanPlugins,
  onAddSampleFolder,
  onGetPlugins,
  onSetHint,
}) => {
  const pane = usePaneFocus("browser");
  const [tab, setTab] = useState<BrowserTab>("all");
  const [query, setQuery] = useState("");
  const [activeItem, setActiveItem] = useState<{
    name: string;
    kind: string;
    path?: string;
    midi?: number;
  }>(() => {
    const first = firstAudioNode(sampleTrees);
    return first
      ? { name: first.name, kind: "audio", path: first.path }
      : { name: "Select a sound", kind: "kick", midi: 48 };
  });

  useEffect(() => {
    if (activeItem.path) return;
    const first = firstAudioNode(sampleTrees);
    if (first) setActiveItem({ name: first.name, kind: "audio", path: first.path });
  }, [sampleTrees, activeItem.path]);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({
    "packs-builtin": true,
    "plugins-builtin": true,
    "plugins-vst": true,
    "proj-channels": true,
  });

  const waveCanvasRef = useRef<HTMLCanvasElement>(null);
  const q = query.trim().toLowerCase();

  /** `open`: whether it shows as open now; folders deeper down start closed. */
  const toggleExpand = (key: string, open = expanded[key] ?? true) => {
    setExpanded((prev) => ({ ...prev, [key]: !open }));
  };

  // Big preview: real waveform that draws in on selection, with a cursor while it plays.
  const previewSource: WaveSource = activeItem.path
    ? { kind: "file", path: activeItem.path }
    : { kind: "synth", name: activeItem.name, midi: activeItem.midi ?? 60 };
  const previewPeaks = usePeaks(previewSource);
  const peaksRef = useRef<WavePeaks | null>(null);
  const revealStartRef = useRef(0);
  const playRef = useRef<PreviewHandle | null>(null);
  const loopRef = useRef(0);
  const accentId = useSetting("appearance.accent");

  const drawPreviewFrame = (): boolean => {
    const canvas = waveCanvasRef.current;
    if (!canvas) return true;
    const w = canvas.clientWidth || 216;
    const h = canvas.clientHeight || 52;
    const ctx = sizeCanvas(canvas, w, h);
    if (!ctx) return true;

    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = "rgba(255,255,255,0.08)";
    ctx.fillRect(0, Math.floor(h / 2), w, 1);

    const p = Math.min(1, (performance.now() - revealStartRef.current) / 380);
    const reveal = 1 - Math.pow(1 - p, 3);

    let playPos = -1;
    const handle = playRef.current;
    if (handle) {
      playPos = (handle.context.currentTime - handle.startedAt) / Math.max(0.01, handle.duration);
      if (playPos >= 1) {
        playRef.current = null;
        playPos = -1;
      }
    }

    const peaks = peaksRef.current;
    if (peaks) {
      drawPeaks(ctx, w, h, peaks, {
        color: accent(0.6),
        playedColor: accentHi(),
        reveal,
        playPos: playPos >= 0 ? Math.max(0, playPos) : -1,
      });
    }
    return p >= 1 && !playRef.current;
  };

  const startPreviewLoop = () => {
    if (loopRef.current) return;
    const frame = () => {
      loopRef.current = drawPreviewFrame() ? 0 : requestAnimationFrame(frame);
    };
    loopRef.current = requestAnimationFrame(frame);
  };

  useEffect(() => {
    peaksRef.current = previewPeaks;
    revealStartRef.current = performance.now();
    startPreviewLoop();
    // startPreviewLoop only touches refs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [previewPeaks, accentId]);

  useEffect(() => () => cancelAnimationFrame(loopRef.current), []);

  const showPlayback = (handle: PreviewHandle) => {
    playRef.current = handle;
    startPreviewLoop();
  };

  const playFile = (path: string) => {
    auditionLocalSample(path)
      .then(showPlayback)
      .catch((err) => onSetHint(`Preview error: ${String(err)}`));
  };

  const playSynth = (name: string, midi: number) => {
    showPlayback(auditionSynthPreview(name, midi));
  };

  const filteredPlugins = useMemo(
    () =>
      plugins.filter(
        (p) =>
          !q ||
          p.name.toLowerCase().includes(q) ||
          p.vendor.toLowerCase().includes(q) ||
          p.format.toLowerCase().includes(q)
      ),
    [plugins, q]
  );

  const filteredVst = useMemo(
    () =>
      discoveredVst.filter(
        (p) => !q || p.name.toLowerCase().includes(q) || p.format.toLowerCase().includes(q)
      ),
    [discoveredVst, q]
  );

  const triggerActivePreview = () => {
    if (activeItem.path) playFile(activeItem.path);
    else playSynth(activeItem.name, activeItem.midi ?? 60);
  };

  const renderSampleNode = (node: BrowserNode, depth = 0): React.ReactNode => {
    if (node.kind === "audio") {
      if (q && !node.name.toLowerCase().includes(q)) return null;
      const isSelected = activeItem.path === node.path;
      return (
        <div
          key={node.path}
          className={`browser-item ${isSelected ? "selected" : ""}`}
          style={{ paddingLeft: 14 + depth * 12 }}
          onPointerDown={(e) => beginDrag(e, { kind: "sample", path: node.path, name: node.name })}
          onClick={() => {
            setActiveItem({ name: node.name, kind: "audio", path: node.path });
            if (getSetting("browser.preview")) playFile(node.path);
            onSetHint(`${node.name} — drag to the rack or double-click to add a sampler`);
          }}
          onDoubleClick={() => onAddSampleChannel(node.path)}
        >
          <WaveThumb source={{ kind: "file", path: node.path }} />
          <span className="item-label">{node.name}</span>
        </div>
      );
    }

    const childNodes = node.children
      .map((c) => renderSampleNode(c, depth + 1))
      .filter(Boolean);
    if (q && childNodes.length === 0 && !node.name.toLowerCase().includes(q)) {
      return null;
    }

    const isOpen = q ? true : (expanded[node.path] ?? depth < 1);
    return (
      <div key={node.path}>
        <div
          className="browser-folder"
          style={{ paddingLeft: 8 + depth * 12 }}
          onClick={() => toggleExpand(node.path, isOpen)}
        >
          <ChevronRight size={11} className={`chev ${isOpen ? "open" : ""}`} />
          {isOpen ? <FolderOpen size={12} className="folder-icon" /> : <Folder size={12} className="folder-icon" />}
          <span className="item-label">{node.name}</span>
        </div>
        {isOpen && childNodes}
      </div>
    );
  };

  return (
    <aside className={`browser dock-${dockSide}`} {...pane.paneProps}>
      <div className="browser-head">
        <div className="browser-search">
          <Search size={12} />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search"
            spellCheck={false}
          />
        </div>
        <button className="icon-btn sm" onClick={onAddSampleFolder} title="Add sample folder">
          <FolderPlus size={13} />
        </button>
        <button className="icon-btn sm" onClick={onRescanPlugins} title="Rescan plugins">
          <RefreshCw size={12} />
        </button>
        {onToggleDockSide && (
          <button
            className="icon-btn sm"
            onClick={onToggleDockSide}
            title={`Move to the ${dockSide === "left" ? "right" : "left"}`}
          >
            <ArrowLeftRight size={12} />
          </button>
        )}
      </div>

      <div className="browser-tabs">
        <div className="seg">
          {(
            [
              ["all", "All"],
              ["sounds", "Sounds"],
              ["plugins", "Plugins"],
              ["project", "Project"],
            ] as [BrowserTab, string][]
          ).map(([key, label]) => (
            <button key={key} className={tab === key ? "active" : ""} onClick={() => setTab(key)}>
              {label}
            </button>
          ))}
        </div>
      </div>

      <div className="browser-tree">
        {(tab === "all" || tab === "sounds") && (
          <section className="browser-section">
            <div
              className="browser-section-head"
              onClick={() => toggleExpand("packs-builtin")}
            >
              <ChevronRight size={11} className={`chev ${expanded["packs-builtin"] ? "open" : ""}`} />
              <span>Packs</span>
            </div>
            {expanded["packs-builtin"] && (
              <div className="browser-section-body">
                {sampleTrees.map((tree) => renderSampleNode(tree, 0))}
              </div>
            )}
          </section>
        )}

        {(tab === "all" || tab === "plugins") && (
          <>
            <section className="browser-section">
              <div
                className="browser-section-head"
                onClick={() => toggleExpand("plugins-builtin")}
              >
                <ChevronRight size={11} className={`chev ${expanded["plugins-builtin"] ? "open" : ""}`} />
                <span>Instruments</span>
                <span className="sec-count">{filteredPlugins.length}</span>
              </div>
              {expanded["plugins-builtin"] && (
                <div className="browser-section-body">
                  {filteredPlugins.map((plug) => (
                    <div
                      key={plug.id}
                      className="browser-item"
                      onPointerDown={(e) => beginDrag(e, { kind: "plugin", pluginId: plug.id, name: plug.name })}
                      onClick={() => {
                        setActiveItem({ name: plug.name, kind: "synth", midi: 60 });
                        if (getSetting("browser.preview")) playSynth(plug.name, 60);
                        onSetHint(`${plug.name} — double-click to add`);
                      }}
                      onDoubleClick={() => onAddChannel(plug.id)}
                    >
                      <span className="item-label">{plug.name}</span>
                      <span className="item-meta">
                        {plug.format === "builtin" ? "" : plug.format.toUpperCase()}
                      </span>
                      <button
                        className="item-add-btn"
                        title="Add Channel"
                        onClick={(e) => {
                          e.stopPropagation();
                          onAddChannel(plug.id);
                        }}
                      >
                        <Plus size={11} />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </section>

            <section className="browser-section">
              <div
                className="browser-section-head"
                onClick={() => toggleExpand("plugins-vst")}
              >
                <ChevronRight size={11} className={`chev ${expanded["plugins-vst"] ? "open" : ""}`} />
                <span>VST Plugins</span>
                <span className="sec-count">{filteredVst.length}</span>
              </div>
              {expanded["plugins-vst"] && (
                <div className="browser-section-body">
                  {filteredVst.length === 0 ? (
                    <div className="browser-empty">
                      {onGetPlugins ? (
                        "No VST plugins found yet."
                      ) : (
                        <>
                          No VST plugins found. Run <code>npm run fetch-plugins</code> in <code>ui/</code> for free synths.
                        </>
                      )}
                    </div>
                  ) : (
                    filteredVst.map((vst) => (
                      <div
                        key={vst.id}
                        className="browser-item"
                        title={vst.path ?? vst.name}
                        onPointerDown={(e) => beginDrag(e, { kind: "plugin", pluginId: vst.id, name: vst.name })}
                        onClick={() =>
                          onSetHint(`${vst.name} (${vst.format.toUpperCase()}) — double-click or drag to the rack to add`)
                        }
                        onDoubleClick={() => onAddChannel(vst.id, vst.name)}
                      >
                        <PluginIcon name={vst.name} size={16} />
                        <span className="item-label">{vst.name}</span>
                        <span className="item-meta">{vst.format.toUpperCase()}</span>
                      </div>
                    ))
                  )}
                  {onGetPlugins && (
                    <button type="button" className="browser-getplugins" onClick={onGetPlugins}>
                      <Download size={13} /> Get free plugins…
                    </button>
                  )}
                </div>
              )}
            </section>
          </>
        )}

        {(tab === "all" || tab === "project") && (
          <section className="browser-section">
            <div
              className="browser-section-head"
              onClick={() => toggleExpand("proj-channels")}
            >
              <ChevronRight size={11} className={`chev ${expanded["proj-channels"] ? "open" : ""}`} />
              <span>Project</span>
            </div>
            {expanded["proj-channels"] && (
              <div className="browser-section-body">
                {project.channels.map((ch) => (
                  <div
                    key={ch.id}
                    className={`browser-item ${ch.id === selectedChannelId ? "selected" : ""}`}
                    onClick={() => onSelectChannel(ch.id)}
                  >
                    <span className="item-label">{ch.name}</span>
                  </div>
                ))}
                <div className="browser-subhead">Patterns</div>
                {project.patterns.map((pat, idx) => (
                  <div
                    key={pat.name + idx}
                    className={`browser-item ${idx === project.active_pattern ? "selected" : ""}`}
                    onPointerDown={(e) => beginDrag(e, { kind: "pattern", index: idx, name: pat.name })}
                    onClick={() => onSelectPattern(idx)}
                  >
                    <span className="item-label">{pat.name}</span>
                    <span className="item-meta">{pat.num_steps}</span>
                  </div>
                ))}
              </div>
            )}
          </section>
        )}
      </div>

      {/* Preview */}
      <div className="browser-wave">
        <canvas ref={waveCanvasRef} className="browser-wave-canvas" onClick={triggerActivePreview} />
        <div className="browser-wave-footer">
          <button className="wave-play-btn" onClick={triggerActivePreview} title="Preview">
            <Play size={8} fill="currentColor" />
          </button>
          <span className="wave-meta-name" key={activeItem.name}>
            {activeItem.name}
          </span>
          <span className="wave-meta-sr">44.1 kHz</span>
        </div>
      </div>
    </aside>
  );
};
