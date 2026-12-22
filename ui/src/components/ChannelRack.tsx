import React, { useEffect, useRef, useState } from "react";
import { Plus, Music, ChevronLeft, ChevronRight, Copy, Download, Snowflake } from "lucide-react";
import { MIXER_INSERTS, patternLoopSteps, SAMPLER_ID } from "../types";
import type { Channel, MixerInsert, Pattern, PluginDescriptor, Signature, Telemetry } from "../types";
import { Knob, KNOB_NEUTRAL } from "./Knob";
import { useDropTarget, type DragPayload } from "../dnd";
import { isTypingTarget, usePaneFocus } from "../paneFocus";
import { PluginIcon } from "./PluginIcon";
import { fileName, useOsFileDrop } from "../osDrop";
import { isInstrumentPlugin } from "../pluginKind";
import { freeTrack } from "../routing";
import { formatShortcut } from "../actions/keybindings";
import { openDialog } from "../dialogs/dialogStore";
import { barSteps, beatGroup } from "../tempo/songTime";
import { frozenBehind, isFrozen, type useFreeze } from "../useFreeze";

interface ChannelRackProps {
  channels: Channel[];
  pattern: Pattern;
  patternIndex: number;
  patternCount: number;
  /** What the pattern is played in: its length is one or two bars of it. */
  signature: Signature;
  swing: number;
  plugins: PluginDescriptor[];
  /** Installed VST plugins, for their names and icons on VST channels. */
  vstPlugins: PluginDescriptor[];
  /** Opens the "Get free plugins" window (desktop app only). */
  onGetPlugins?: () => void;
  selectedChannelId: number;
  telemetryRef: React.MutableRefObject<Telemetry>;
  onSelectChannel: (id: number) => void;
  /** Opens the channel's piano roll and keeps its tab (double-click). */
  onOpenPianoRoll: (id: number) => void;
  /** Opens the channel's piano roll in a preview tab (single click). */
  onPreviewPianoRoll: (id: number) => void;
  onToggleStep: (channelId: number, stepIdx: number, active: boolean) => void;
  onSetChannelMix: (
    channelId: number,
    volume: number,
    pan: number,
    muted: boolean,
    solo: boolean
  ) => void;
  mixer: MixerInsert[];
  onSetChannelRoute: (channelId: number, mixerTrack: number | null) => void;
  onAddChannel: (pluginId: string, customName?: string) => void;
  onOpenPluginEditor: (channelId: number) => void;
  onAddSampleChannel: (path: string, name?: string) => void;
  onReplaceChannelSample?: (channelId: number, path: string, name?: string) => void;
  onReplaceChannelPlugin?: (channelId: number, pluginId: string, name?: string) => void;
  onRemoveChannel: (channelId: number) => void;
  onRemoveChannels: (channelIds: number[]) => void;
  freezing: ReturnType<typeof useFreeze>;
  /** Duplicates channels; resolves to the new channels' ids. */
  onDuplicateChannels: (channelIds: number[]) => Promise<number[]>;
  onFillSteps: (channelId: number, everyN: number) => void;
  onClearChannelSteps: (channelId: number) => void;
  onSetPatternSteps: (numSteps: number) => void;
  onSelectPattern: (idx: number) => void;
  onClonePattern: () => void;
  onSwingChange: (swing: number) => void;
  onAuditionChannel: (channelId: number) => void;
  onSetHint: (text: string) => void;
}

const clampTrack = (t: number) => Math.max(1, Math.min(MIXER_INSERTS, Math.round(t)));

/**
 * Mixer track a channel feeds. Click to type a number (empty = unroute), drag up/down or
 * scroll to step through tracks, Delete/Backspace while hovered to unroute.
 */
const TrackNumber: React.FC<{
  value: number | null;
  channelName: string;
  onChange: (track: number | null) => void;
  onSetHint: (text: string) => void;
}> = ({ value, channelName, onChange, onSetHint }) => {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [dragging, setDragging] = useState(false);
  const elRef = useRef<HTMLSpanElement>(null);
  const valueRef = useRef(value);
  valueRef.current = value;
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  // Native non-passive wheel so the rack doesn't scroll while stepping tracks.
  useEffect(() => {
    const el = elRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const cur = valueRef.current ?? 0;
      const next = clampTrack(cur + (e.deltaY < 0 ? 1 : -1));
      if (next !== cur) onChangeRef.current(next);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [editing]);

  const startEdit = () => {
    setDraft(value == null ? "" : String(value));
    setEditing(true);
  };

  const commit = () => {
    setEditing(false);
    const txt = draft.trim();
    if (txt === "" || txt === "-" || txt === "0") {
      if (value != null) onChange(null);
      return;
    }
    const n = Number(txt);
    if (!Number.isFinite(n)) return;
    const t = clampTrack(n);
    if (t !== value) onChange(t);
  };

  const onPointerDown = (e: React.PointerEvent<HTMLSpanElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const startY = e.clientY;
    const start = value ?? 0;
    let moved = false;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      const dy = startY - ev.clientY;
      if (!moved && Math.abs(dy) < 4) return;
      if (!moved) setDragging(true);
      moved = true;
      const next = clampTrack(start + Math.trunc(dy / 7));
      if (next !== valueRef.current) onChangeRef.current(next);
    };
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      setDragging(false);
      if (!moved) startEdit();
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };

  if (editing) {
    return (
      <input
        className="rack-track-num editing"
        autoFocus
        value={draft}
        inputMode="numeric"
        maxLength={2}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => setDraft(e.target.value.replace(/[^0-9-]/g, ""))}
        onBlur={commit}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") setEditing(false);
        }}
        onPointerDown={(e) => e.stopPropagation()}
      />
    );
  }

  const label = value == null ? "Not routed — goes straight to master" : `Mixer track ${value}`;
  return (
    <span
      ref={elRef}
      tabIndex={0}
      className={`rack-track-num ${value == null ? "unrouted" : ""} ${dragging ? "dragging" : ""}`}
      title={`${label}\nClick to type · drag or scroll to change · Delete to unroute`}
      onPointerDown={onPointerDown}
      onPointerEnter={() => onSetHint(`${channelName}: ${label} — click to type, drag or scroll to change, Delete to unroute`)}
      onKeyDown={(e) => {
        if (e.key === "Delete" || e.key === "Backspace") {
          e.preventDefault();
          e.stopPropagation();
          if (value != null) onChange(null);
        } else if (e.key === "Enter") {
          e.preventDefault();
          startEdit();
        } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
          e.preventDefault();
          e.stopPropagation();
          const next = clampTrack((value ?? 0) + (e.key === "ArrowUp" ? 1 : -1));
          if (next !== value) onChange(next);
        }
      }}
    >
      <span className="rack-track-val" key={value ?? "none"}>
        {value ?? "–"}
      </span>
    </span>
  );
};

export const ChannelRack: React.FC<ChannelRackProps> = ({
  channels,
  pattern,
  patternIndex,
  patternCount,
  swing,
  signature,
  plugins,
  vstPlugins,
  selectedChannelId,
  telemetryRef,
  onSelectChannel,
  onOpenPianoRoll,
  onPreviewPianoRoll,
  onToggleStep,
  onSetChannelMix,
  mixer,
  onSetChannelRoute,
  onAddChannel,
  onOpenPluginEditor,
  onAddSampleChannel,
  onReplaceChannelSample,
  onReplaceChannelPlugin,
  onGetPlugins,
  onRemoveChannel,
  onRemoveChannels,
  freezing,
  onDuplicateChannels,
  onFillSteps,
  onClearChannelSteps,
  onSetPatternSteps,
  onSelectPattern,
  onClonePattern,
  onSwingChange,
  onAuditionChannel,
  onSetHint,
}) => {
  const [addOpen, setAddOpen] = useState(false);
  // One bar or two, and the length it has if that is another.
  const bar = barSteps(signature);
  const lengths = [...new Set([bar, bar * 2, pattern.num_steps])].filter((n) => n >= 4 && n <= 64).sort((a, b) => a - b);
  // Channels marked with Ctrl+A or Ctrl+click, for deleting several at once.
  const [marked, setMarked] = useState<Set<number>>(new Set());
  const pane = usePaneFocus("rack");
  const markedRef = useRef(marked);
  markedRef.current = marked;
  const channelsRef = useRef(channels);
  channelsRef.current = channels;
  // Channels copied with Ctrl+C, pasted (duplicated) with Ctrl+V.
  const clipboardRef = useRef<number[]>([]);

  /** The highlighted channels, or the selected one when none are highlighted. */
  const targets = () => (markedRef.current.size > 0 ? [...markedRef.current] : [selectedChannelId]);
  const plural = (n: number) => `${n} channel${n === 1 ? "" : "s"}`;

  const copyChannels = (ids: number[]) => {
    clipboardRef.current = ids;
    onSetHint(`Copied ${plural(ids.length)} · Ctrl+V pastes`);
  };

  const duplicate = (ids: number[]) => {
    const alive = ids.filter((id) => channelsRef.current.some((c) => c.id === id));
    if (alive.length === 0) {
      onSetHint("Nothing to paste: copy channels with Ctrl+C first");
      return;
    }
    void onDuplicateChannels(alive).then((created) => {
      // Highlight the copies, ready to move, copy again or delete.
      setMarked(new Set(created));
      onSetHint(`Pasted ${plural(created.length)}`);
    });
  };

  // Forget marks for channels that no longer exist.
  useEffect(() => {
    setMarked((prev) => {
      const next = new Set([...prev].filter((id) => channels.some((c) => c.id === id)));
      return next.size === prev.size ? prev : next;
    });
  }, [channels]);

  // While focused: Ctrl+A marks every channel, Delete / Ctrl+Delete removes the marked ones
  // (Ctrl+Delete removes the selected channel when none are marked), Escape clears marks.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTypingTarget(e) || !pane.focusedRef.current) return;
      const ctrl = e.ctrlKey || e.metaKey;
      if (ctrl && e.code === "KeyA") {
        e.preventDefault();
        const all = channelsRef.current.map((c) => c.id);
        setMarked(new Set(all));
        onSetHint(`${plural(all.length)} selected · Ctrl+C copies · Delete removes`);
        return;
      }
      if (ctrl && e.code === "KeyC") {
        e.preventDefault();
        copyChannels(targets());
        return;
      }
      if (ctrl && e.code === "KeyV") {
        e.preventDefault();
        duplicate(clipboardRef.current);
        return;
      }
      if (ctrl && e.code === "KeyD") {
        e.preventDefault();
        duplicate(targets());
        return;
      }
      if (e.key === "Escape") {
        setMarked(new Set());
        return;
      }
      if (e.key === "Delete" || e.key === "Backspace") {
        const ids = markedRef.current.size > 0 ? [...markedRef.current] : ctrl ? [selectedChannelId] : [];
        if (ids.length === 0) return;
        e.preventDefault();
        setMarked(new Set());
        onRemoveChannels(ids);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pane.focusedRef, selectedChannelId, onRemoveChannels, onDuplicateChannels, onSetHint]);
  const [dropPreview, setDropPreview] = useState<DragPayload | null>(null);
  const [dropTargetChannelId, setDropTargetChannelId] = useState<number | null>(null);
  const rowChannelAt = (x: number, y: number): number | null => {
    const rowEl = document.elementFromPoint(x, y)?.closest("[data-channel-id]") as HTMLElement | null;
    if (!rowEl) return null;
    const id = Number(rowEl.dataset.channelId);
    return Number.isFinite(id) ? id : null;
  };
  const dropRef = useDropTarget<HTMLElement>({
    accepts: ["plugin", "sample"],
    onOver: ({ payload, clientX, clientY }) => {
      setDropPreview((prev) => (prev === payload ? prev : payload));
      const targetId = rowChannelAt(clientX, clientY);
      setDropTargetChannelId((prev) => (prev === targetId ? prev : targetId));
    },
    onLeave: () => {
      setDropPreview(null);
      setDropTargetChannelId(null);
    },
    onDrop: ({ payload, clientX, clientY }) => {
      const targetId = rowChannelAt(clientX, clientY);
      setDropPreview(null);
      setDropTargetChannelId(null);
      if (targetId !== null) {
        if (payload.kind === "sample" && onReplaceChannelSample) {
          onReplaceChannelSample(targetId, payload.path, payload.name);
          return;
        }
        if (payload.kind === "plugin" && onReplaceChannelPlugin) {
          onReplaceChannelPlugin(targetId, payload.pluginId, payload.name);
          return;
        }
      }
      if (payload.kind === "plugin") onAddChannel(payload.pluginId, payload.name);
      else if (payload.kind === "sample") onAddSampleChannel(payload.path);
    },
  });
  // Audio files dragged in from the desktop: onto a channel replaces its sample, elsewhere in the rack adds samplers.
  const insideRack = (x: number, y: number) => {
    const el = document.elementFromPoint(x, y);
    return !!el && !!el.closest(".channel-rack-window");
  };
  useOsFileDrop({
    onOver: ({ x, y }) => setDropTargetChannelId(insideRack(x, y) ? rowChannelAt(x, y) : null),
    onLeave: () => setDropTargetChannelId(null),
    onDrop: ({ paths, x, y }) => {
      setDropTargetChannelId(null);
      if (!insideRack(x, y)) return;
      const targetId = rowChannelAt(x, y);
      paths.forEach((path, i) => {
        if (i === 0 && targetId !== null && onReplaceChannelSample) onReplaceChannelSample(targetId, path, fileName(path));
        else onAddSampleChannel(path);
      });
    },
  });
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; channelId: number } | null>(null);
  const paintModeRef = useRef<{ channelId: number; targetState: boolean } | null>(null);
  const rowsRef = useRef<HTMLDivElement>(null);
  const meterRefs = useRef<Map<number, HTMLDivElement>>(new Map());

  // Playhead column sweep + per-channel meters, driven directly on the DOM.
  useEffect(() => {
    let raf = 0;
    let lastStep = -2;
    const smoothPeaks = new Map<number, number>();

    const tick = () => {
      const t = telemetryRef.current;
      const curStep = t.is_playing ? Math.floor(t.playhead_step) % pattern.num_steps : -1;

      const rows = rowsRef.current;
      if (rows && curStep !== lastStep) {
        rows.querySelectorAll(".step-btn.ph").forEach((el) => el.classList.remove("ph"));
        if (curStep >= 0) {
          rows
            .querySelectorAll(`.step-btn[data-step="${curStep}"]`)
            .forEach((el) => el.classList.add("ph"));
        }
        lastStep = curStep;
      }

      for (const [chId, rawPeak] of t.channel_peaks) {
        const prev = smoothPeaks.get(chId) ?? 0;
        const next = Math.max(rawPeak, prev * 0.86);
        smoothPeaks.set(chId, next);
        const el = meterRefs.current.get(chId);
        if (el) el.style.width = `${Math.min(100, next * 100).toFixed(1)}%`;
      }

      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef, pattern.num_steps]);

  useEffect(() => {
    const up = () => {
      paintModeRef.current = null;
    };
    const close = () => {
      setCtxMenu(null);
      setAddOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("pointerup", up);
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerup", up);
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  const anySolo = channels.some((c) => c.solo);
  // "Replace with" offers installed plugins that can be a channel, so no effects.
  const replaceable = vstPlugins.filter(isInstrumentPlugin);
  const ctxRun = (fn: () => void) => () => {
    fn();
    setCtxMenu(null);
  };

  return (
    <section className="pane channel-rack-window" ref={dropRef} {...pane.paneProps}>
      <div className="pane-head">
        <div className="pane-title-group">
          <span className="pane-title">Rack</span>
          <div className="pattern-switch">
            <button
              className="icon-btn sm"
              disabled={patternIndex <= 0}
              onClick={() => onSelectPattern(Math.max(0, patternIndex - 1))}
              title="Previous pattern"
            >
              <ChevronLeft size={13} />
            </button>
            <span className="pattern-name" key={pattern.name + patternIndex} title={pattern.name}>
              {pattern.name}
            </span>
            <button
              className="icon-btn sm"
              disabled={patternIndex >= patternCount - 1}
              onClick={() => onSelectPattern(Math.min(patternCount - 1, patternIndex + 1))}
              title="Next pattern"
            >
              <ChevronRight size={13} />
            </button>
            <button className="icon-btn sm" onClick={onClonePattern} title="Clone pattern">
              <Copy size={12} />
            </button>
          </div>
        </div>

        <div className="pane-controls">
          <span className="mini-lbl">SWING</span>
          <Knob
            value={swing}
            min={0}
            max={0.45}
            defaultValue={0}
            size={20}
            accent={KNOB_NEUTRAL}
            onChange={onSwingChange}
            onHint={(h) => onSetHint(h || `Swing ${Math.round((swing / 0.45) * 100)}%`)}
          />
          <div className="seg">
            {lengths.map((n) => (
              <button
                key={n}
                className={pattern.num_steps === n ? "active" : ""}
                onClick={() => onSetPatternSteps(n)}
              >
                {n}
              </button>
            ))}
          </div>
          <button
            className="icon-btn sm"
            onClick={() => onOpenPianoRoll(selectedChannelId)}
            title="Open in piano roll"
          >
            <Music size={13} />
          </button>
        </div>
      </div>

      <div className="rack-scroll">
        <div className="rack-rows" ref={rowsRef}>
          {channels.map((ch, idx) => {
            const track = pattern.tracks.find((t) => t.channel_id === ch.id);
            const steps = track?.steps ?? [];
            const notes = track?.notes ?? [];
            const hasActiveSteps = steps.some((s) => s.active);
            const showMiniPiano = notes.length > 0 && !hasActiveSteps;
            const isSelected = ch.id === selectedChannelId;
            const audible = anySolo ? ch.solo : !ch.muted;
            const frozen = isFrozen(channels, ch);

            return (
              <div
                key={ch.id}
                data-channel-id={ch.id}
                className={`rack-row ${isSelected ? "selected" : ""} ${marked.has(ch.id) ? "marked" : ""} ${!audible ? "muted-row" : ""} ${frozen ? "frozen-row" : ""} ${dropTargetChannelId === ch.id ? "drop-replace" : ""}`}
                style={{ animationDelay: `${Math.min(idx, 12) * 25}ms` }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setCtxMenu({ x: e.clientX, y: e.clientY, channelId: ch.id });
                }}
              >
                <button
                  className={`mute-led ${audible ? "on" : "off"}`}
                  title={ch.muted ? "Unmute" : "Mute"}
                  onClick={() => onSetChannelMix(ch.id, ch.volume, ch.pan, !ch.muted, ch.solo)}
                />

                <Knob
                  value={ch.pan}
                  min={-1}
                  max={1}
                  defaultValue={0}
                  size={20}
                  bipolar
                  accent={KNOB_NEUTRAL}
                  automation={{ kind: "channel_pan", channel: ch.id }}
                  onChange={(pan) => onSetChannelMix(ch.id, ch.volume, pan, ch.muted, ch.solo)}
                  onHint={(h) => onSetHint(h || `${ch.name} pan`)}
                />
                <Knob
                  value={ch.volume}
                  min={0}
                  max={1.25}
                  defaultValue={0.82}
                  size={20}
                  accent={KNOB_NEUTRAL}
                  automation={{ kind: "channel_volume", channel: ch.id }}
                  onChange={(vol) => onSetChannelMix(ch.id, vol, ch.pan, ch.muted, ch.solo)}
                  onHint={(h) => onSetHint(h || `${ch.name} volume`)}
                />

                <TrackNumber
                  value={ch.mixer_track}
                  channelName={ch.name}
                  onChange={(t) => onSetChannelRoute(ch.id, t)}
                  onSetHint={onSetHint}
                />

                <button
                  className={`channel-pill ${isSelected ? "selected" : ""}`}
                  onClick={(e) => {
                    if (e.ctrlKey || e.metaKey) {
                      // Ctrl+click adds or removes this channel from the marked set.
                      setMarked((prev) => {
                        const next = new Set(prev);
                        if (next.has(ch.id)) next.delete(ch.id);
                        else next.add(ch.id);
                        return next;
                      });
                      return;
                    }
                    setMarked(new Set());
                    onSelectChannel(ch.id);
                    if (ch.plugin_id.startsWith("ext.")) {
                      // A plugin channel opens its plugin's own window, as in FL Studio.
                      onOpenPluginEditor(ch.id);
                    } else {
                      onAuditionChannel(ch.id);
                    }
                  }}
                  onDoubleClick={() => onOpenPianoRoll(ch.id)}
                  title={frozen ? `${ch.name} is frozen: its recording plays in the song. Right-click to unfreeze` : `${ch.name} → mixer track ${idx + 1}`}
                >
                  {(() => {
                    const vst = vstPlugins.find((p) => p.id === ch.plugin_id);
                    return vst ? <PluginIcon name={vst.name} size={15} /> : null;
                  })()}
                  {(frozen || freezing.busy === ch.id) && <Snowflake className={`channel-frozen ${freezing.busy === ch.id ? "busy" : ""}`} size={11} />}
                  <span className="channel-pill-name">{ch.name}</span>
                  <div className="channel-meter-track">
                    <div
                      className="channel-meter-fill"
                      ref={(el) => {
                        if (el) meterRefs.current.set(ch.id, el);
                        else meterRefs.current.delete(ch.id);
                      }}
                    />
                  </div>
                </button>

                <button
                  className={`rack-roll-btn ${notes.length > 0 ? "has-notes" : ""}`}
                  onClick={() => onPreviewPianoRoll(ch.id)}
                  onDoubleClick={() => onOpenPianoRoll(ch.id)}
                  title="Piano roll — click to preview, double-click to keep the tab"
                >
                  <Music size={11} />
                </button>

                {showMiniPiano ? (
                  <div
                    className="mini-piano-strip"
                    onClick={() => onPreviewPianoRoll(ch.id)}
                    onDoubleClick={() => onOpenPianoRoll(ch.id)}
                    title="Open in piano roll (double-click keeps the tab)"
                  >
                    {(() => {
                      const loopSteps = patternLoopSteps(pattern);
                      return notes.map((n) => {
                        const leftPct = (n.start_step / loopSteps) * 100;
                        const widthPct = Math.max(2, (n.duration_steps / loopSteps) * 100);
                        const topPct = Math.max(8, Math.min(82, ((84 - n.pitch) / 48) * 100));
                        return (
                          <div
                            key={n.id}
                            className="mini-piano-note"
                            style={{ left: `${leftPct}%`, width: `${widthPct}%`, top: `${topPct}%` }}
                          />
                        );
                      });
                    })()}
                  </div>
                ) : (
                  <div className="steps-grid">
                    {Array.from({ length: pattern.num_steps }, (_, stepIdx) => {
                      const active = steps[stepIdx]?.active ?? false;
                      const groupB = Math.floor(stepIdx / beatGroup(signature)) % 2 === 1;
                      return (
                        <button
                          key={stepIdx}
                          data-step={stepIdx}
                          className={`step-btn ${groupB ? "group-b" : "group-a"} ${active ? "active" : ""}`}
                          onPointerDown={(e) => {
                            e.preventDefault();
                            const target = e.button === 2 ? false : !active;
                            paintModeRef.current = { channelId: ch.id, targetState: target };
                            onToggleStep(ch.id, stepIdx, target);
                          }}
                          onPointerEnter={() => {
                            if (paintModeRef.current?.channelId === ch.id) {
                              onToggleStep(ch.id, stepIdx, paintModeRef.current.targetState);
                            }
                          }}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            onToggleStep(ch.id, stepIdx, false);
                          }}
                        />
                      );
                    })}
                  </div>
                )}
              </div>
            );
          })}
          {dropPreview && dropTargetChannelId === null && (
            <div className="rack-drop-row">
              <span className="rack-drop-plus">+</span>
              {dropPreview.kind === "sample" ? "Add sampler" : "Add"} “{dropPreview.name}”
            </div>
          )}
        </div>
      </div>

      <div className="rack-add-bar">
        <button
          className="rack-plus-btn"
          onClick={(e) => {
            e.stopPropagation();
            setAddOpen((v) => !v);
          }}
          title="Add instrument"
        >
          <Plus size={12} /> Add instrument
        </button>
        {addOpen && (
          <div className="dropdown rack-add-menu" onClick={(e) => e.stopPropagation()}>
            {plugins.map((p) => (
              <button
                key={p.id}
                onClick={() => {
                  onAddChannel(p.id);
                  setAddOpen(false);
                }}
              >
                <span>{p.name}</span>
                <span className="menu-meta">{p.format === "builtin" ? "" : p.format.toUpperCase()}</span>
              </button>
            ))}
            {onGetPlugins && (
              <>
                <div className="menu-sep" />
                <button
                  onClick={() => {
                    setAddOpen(false);
                    onGetPlugins();
                  }}
                >
                  <span>Get free plugins…</span>
                  <Download size={12} />
                </button>
              </>
            )}
          </div>
        )}
      </div>

      {ctxMenu && (
        <div
          className="context-menu"
          style={{ left: ctxMenu.x, top: ctxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          {(() => {
            const id = ctxMenu.channelId;
            const ch = channels.find((c) => c.id === id);
            // Right-clicking a highlighted channel acts on all highlighted ones.
            const group = marked.has(id) && marked.size > 1 ? [...marked] : [id];
            const many = group.length > 1;
            return (
              <>
                {ch?.plugin_id.startsWith("ext.") && (
                  <button onClick={ctxRun(() => onOpenPluginEditor(id))}>Open plugin window</button>
                )}
                <button onClick={ctxRun(() => onOpenPianoRoll(id))}>Piano roll</button>
                {ch?.plugin_id === SAMPLER_ID && ch.sample_path && (
                  <button onClick={ctxRun(() => void openDialog("sample", { args: { channelId: id } }))}>Edit sample…</button>
                )}
                {onReplaceChannelPlugin && (replaceable.length > 0 || onGetPlugins) && (
                  <div className="ctx-sub">
                    <button className="ctx-sub-trigger">
                      <span>Replace with</span>
                      <ChevronRight size={12} />
                    </button>
                    {/* Opens beside the menu; flips left / up when there is no room. */}
                    <div
                      className={`context-menu ctx-sub-menu ${
                        ctxMenu.x > window.innerWidth - 480 ? "flip-x" : ""
                      } ${ctxMenu.y > window.innerHeight * 0.55 ? "flip-y" : ""}`}
                    >
                      {replaceable.length === 0 && <div className="ctx-sub-empty">No plugins installed yet</div>}
                      {replaceable.map((p) => (
                        <button
                          key={p.id}
                          className={p.id === ch?.plugin_id ? "active" : ""}
                          onClick={ctxRun(() => onReplaceChannelPlugin(id, p.id, p.name))}
                        >
                          <span>{p.name}</span>
                          <span className="menu-meta">{p.format.toUpperCase()}</span>
                        </button>
                      ))}
                      {onGetPlugins && (
                        <>
                          {replaceable.length > 0 && <div className="menu-sep" />}
                          <button onClick={ctxRun(onGetPlugins)}>
                            <span>Get free plugins…</span>
                            <Download size={12} />
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                )}
                {ch && (() => {
                  const source = frozenBehind(channels, id) ?? (isFrozen(channels, ch) ? ch : null);
                  return (
                    <>
                      <div className="menu-sep" />
                      {freezing.busy != null ? (
                        <button onClick={ctxRun(freezing.cancel)}>Cancel freezing</button>
                      ) : (
                        <button onClick={ctxRun(() => void freezing.freeze(source?.id ?? id))}>{source ? "Freeze again" : "Freeze"}</button>
                      )}
                      {source && <button onClick={ctxRun(() => void freezing.unfreeze(source.id))}>Unfreeze</button>}
                    </>
                  );
                })()}
                <div className="menu-sep" />
                <button onClick={ctxRun(() => copyChannels(group))}>
                  <span>{many ? `Copy ${plural(group.length)}` : "Copy"}</span>
                  <span className="menu-meta">{formatShortcut("Mod+C")}</span>
                </button>
                <button disabled={clipboardRef.current.length === 0} onClick={ctxRun(() => duplicate(clipboardRef.current))}>
                  <span>Paste</span>
                  <span className="menu-meta">{formatShortcut("Mod+V")}</span>
                </button>
                <button onClick={ctxRun(() => duplicate(group))}>
                  <span>{many ? `Duplicate ${plural(group.length)}` : "Duplicate"}</span>
                  <span className="menu-meta">{formatShortcut("Mod+D")}</span>
                </button>
                <div className="menu-sep" />
                <button onClick={ctxRun(() => onFillSteps(id, 2))}>Fill every 2 steps</button>
                <button onClick={ctxRun(() => onFillSteps(id, 4))}>Fill every 4 steps</button>
                <button onClick={ctxRun(() => onFillSteps(id, 8))}>Fill every 8 steps</button>
                <button onClick={ctxRun(() => onClearChannelSteps(id))}>Clear steps</button>
                <div className="menu-sep" />
                <button
                  onClick={ctxRun(() => {
                    const free = freeTrack(channels, mixer);
                    if (free != null) onSetChannelRoute(id, free);
                    else onSetHint("All mixer tracks are in use");
                  })}
                >
                  Route to free mixer track
                </button>
                {ch?.mixer_track != null && (
                  <button onClick={ctxRun(() => onSetChannelRoute(id, null))}>Unroute (send to master)</button>
                )}
                {channels.length > group.length && (
                  <>
                    <div className="menu-sep" />
                    <button
                      className="danger"
                      onClick={ctxRun(() => {
                        setMarked(new Set());
                        if (many) onRemoveChannels(group);
                        else onRemoveChannel(id);
                      })}
                    >
                      <span>{many ? `Delete ${plural(group.length)}` : "Delete channel"}</span>
                      <span className="menu-meta">Del</span>
                    </button>
                  </>
                )}
              </>
            );
          })()}
        </div>
      )}
    </section>
  );
};
