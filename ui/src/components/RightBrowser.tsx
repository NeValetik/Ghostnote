import React, { useEffect, useMemo, useRef, useState } from "react";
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

interface RightBrowserProps {
  project: Project;
  plugins: PluginDescriptor[];
  discoveredVst: PluginDescriptor[];
  sampleTrees: BrowserNode[];
  selectedChannelId: number;
  dockSide: "left" | "right";
  onToggleDockSide: () => void;
  onAddChannel: (pluginId: string, customName?: string) => void;
  onAddSampleChannel: (path: string, name?: string) => void;
  onSelectChannel: (id: number) => void;
  onSelectPattern: (idx: number) => void;
  onRescanPlugins: () => void;
  onAddSampleFolder: () => void;
  onSetHint: (text: string) => void;
}

type BrowserTab = "all" | "sounds" | "plugins" | "project";

interface PresetSound {
  name: string;
  category: string;
  pluginId: string;
  previewNote: number;
}

const BUILTIN_SOUND_KIT: PresetSound[] = [
  { name: "808 Kick Punch", category: "Kicks", pluginId: "org.depeche.kick", previewNote: 48 },
  { name: "Attack Kick 01", category: "Kicks", pluginId: "org.depeche.kick", previewNote: 52 },
  { name: "Sub Kick Deep", category: "Kicks", pluginId: "org.depeche.kick", previewNote: 43 },
  { name: "Studio Snare 01", category: "Drums", pluginId: "org.depeche.snare", previewNote: 60 },
  { name: "Crisp Metal Hat", category: "Drums", pluginId: "org.depeche.hihat", previewNote: 60 },
  { name: "Wide Studio Clap", category: "Drums", pluginId: "org.depeche.clap", previewNote: 60 },
  { name: "Depeche Sub Bass", category: "Synths", pluginId: "org.depeche.sub-synth", previewNote: 45 },
  { name: "Poly Synth Lead", category: "Synths", pluginId: "org.depeche.sub-synth", previewNote: 69 },
];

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
  }>({
    name: "808 Kick Punch",
    kind: "kick",
    midi: 48,
  });
  const [expanded, setExpanded] = useState<Record<string, boolean>>({
    "packs-builtin": true,
    "plugins-builtin": true,
    "plugins-vst": true,
    "proj-channels": true,
  });

  const waveCanvasRef = useRef<HTMLCanvasElement>(null);
  const q = query.trim().toLowerCase();

  const toggleExpand = (key: string) => {
    setExpanded((prev) => ({ ...prev, [key]: !(prev[key] ?? true) }));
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
        color: "rgba(154,140,236,0.6)",
        playedColor: "#b2a8f2",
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
  }, [previewPeaks]);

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

  const filteredBuiltinSounds = useMemo(
    () =>
      BUILTIN_SOUND_KIT.filter(
        (s) => !q || s.name.toLowerCase().includes(q) || s.category.toLowerCase().includes(q)
      ),
    [q]
  );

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
            playFile(node.path);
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

    const isOpen = expanded[node.path] ?? depth < 2;
    return (
      <div key={node.path}>
        <div
          className="browser-folder"
          style={{ paddingLeft: 8 + depth * 12 }}
          onClick={() => toggleExpand(node.path)}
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
        <button
          className="icon-btn sm"
          onClick={onToggleDockSide}
          title={`Move to the ${dockSide === "left" ? "right" : "left"}`}
        >
          <ArrowLeftRight size={12} />
        </button>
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
                {filteredBuiltinSounds.map((sound) => {
                  const isSel = activeItem.name === sound.name && !activeItem.path;
                  return (
                    <div
                      key={sound.name}
                      className={`browser-item ${isSel ? "selected" : ""}`}
                      onPointerDown={(e) =>
                        beginDrag(e, { kind: "plugin", pluginId: sound.pluginId, name: sound.name })
                      }
                      onClick={() => {
                        setActiveItem({ name: sound.name, kind: sound.category, midi: sound.previewNote });
                        playSynth(sound.name, sound.previewNote);
                        onSetHint(`${sound.name} — double-click to add`);
                      }}
                      onDoubleClick={() => onAddChannel(sound.pluginId, sound.name)}
                    >
                      <WaveThumb
                        source={{ kind: "synth", name: sound.name, midi: sound.previewNote }}
                      />
                      <span className="item-label">{sound.name}</span>
                      <button
                        className="item-add-btn"
                        title="Add to Channel Rack"
                        onClick={(e) => {
                          e.stopPropagation();
                          onAddChannel(sound.pluginId, sound.name);
                        }}
                      >
                        <Plus size={11} />
                      </button>
                    </div>
                  );
                })}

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
                        playSynth(plug.name, 60);
                        onSetHint(`${plug.name} — double-click to add`);
                      }}
                      onDoubleClick={() => onAddChannel(plug.id)}
                    >
                      <span className="item-marker plugin" />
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
                      No VST plugins found. Run <code>npm run fetch-plugins</code> in <code>ui/</code> for free synths.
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
                        <PluginIcon name={vst.name} format={vst.format} size={16} />
                        <span className="item-label">{vst.name}</span>
                        <span className="item-meta">{vst.format.toUpperCase()}</span>
                      </div>
                    ))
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
