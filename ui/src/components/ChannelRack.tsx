import React, { useEffect, useRef, useState } from "react";
import { Plus, Music, ChevronLeft, ChevronRight, Copy } from "lucide-react";
import type { Channel, Pattern, PluginDescriptor, Telemetry } from "../types";
import { Knob, KNOB_NEUTRAL } from "./Knob";

interface ChannelRackProps {
  channels: Channel[];
  pattern: Pattern;
  patternIndex: number;
  patternCount: number;
  swing: number;
  plugins: PluginDescriptor[];
  selectedChannelId: number;
  telemetryRef: React.MutableRefObject<Telemetry>;
  onSelectChannel: (id: number) => void;
  onOpenPianoRoll: (id: number) => void;
  onToggleStep: (channelId: number, stepIdx: number, active: boolean) => void;
  onSetChannelMix: (
    channelId: number,
    volume: number,
    pan: number,
    muted: boolean,
    solo: boolean
  ) => void;
  onAddChannel: (pluginId: string) => void;
  onRemoveChannel: (channelId: number) => void;
  onFillSteps: (channelId: number, everyN: number) => void;
  onClearChannelSteps: (channelId: number) => void;
  onSetPatternSteps: (numSteps: number) => void;
  onSelectPattern: (idx: number) => void;
  onClonePattern: () => void;
  onSwingChange: (swing: number) => void;
  onAuditionChannel: (channelId: number) => void;
  onSetHint: (text: string) => void;
}

export const ChannelRack: React.FC<ChannelRackProps> = ({
  channels,
  pattern,
  patternIndex,
  patternCount,
  swing,
  plugins,
  selectedChannelId,
  telemetryRef,
  onSelectChannel,
  onOpenPianoRoll,
  onToggleStep,
  onSetChannelMix,
  onAddChannel,
  onRemoveChannel,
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
  const ctxRun = (fn: () => void) => () => {
    fn();
    setCtxMenu(null);
  };

  return (
    <section className="pane channel-rack-window">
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
            <span className="pattern-name" key={pattern.name + patternIndex}>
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
            {[16, 32].map((n) => (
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

            return (
              <div
                key={ch.id}
                className={`rack-row ${isSelected ? "selected" : ""} ${!audible ? "muted-row" : ""}`}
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
                  onChange={(pan) => onSetChannelMix(ch.id, ch.volume, pan, ch.muted, ch.solo)}
                  onHint={(h) => onSetHint(h || `${ch.name} pan`)}
                />
                <Knob
                  value={ch.volume}
                  min={0}
                  max={1.25}
                  defaultValue={0.82}
                  size={20}
                  onChange={(vol) => onSetChannelMix(ch.id, vol, ch.pan, ch.muted, ch.solo)}
                  onHint={(h) => onSetHint(h || `${ch.name} volume`)}
                />

                <span className="rack-track-num" title={`Mixer track ${idx + 1}`}>
                  {idx + 1}
                </span>

                <button
                  className={`channel-pill ${isSelected ? "selected" : ""}`}
                  onClick={() => {
                    onSelectChannel(ch.id);
                    onAuditionChannel(ch.id);
                  }}
                  onDoubleClick={() => onOpenPianoRoll(ch.id)}
                  title={`${ch.name} → mixer track ${idx + 1}`}
                >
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

                {showMiniPiano ? (
                  <div
                    className="mini-piano-strip"
                    onClick={() => onOpenPianoRoll(ch.id)}
                    title="Open in piano roll"
                  >
                    {notes.map((n) => {
                      const leftPct = (n.start_step / pattern.num_steps) * 100;
                      const widthPct = Math.max(2, (n.duration_steps / pattern.num_steps) * 100);
                      const topPct = Math.max(8, Math.min(82, ((84 - n.pitch) / 48) * 100));
                      return (
                        <div
                          key={n.id}
                          className="mini-piano-note"
                          style={{ left: `${leftPct}%`, width: `${widthPct}%`, top: `${topPct}%` }}
                        />
                      );
                    })}
                  </div>
                ) : (
                  <div className="steps-grid">
                    {Array.from({ length: pattern.num_steps }, (_, stepIdx) => {
                      const active = steps[stepIdx]?.active ?? false;
                      const groupB = Math.floor(stepIdx / 4) % 2 === 1;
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
          </div>
        )}
      </div>

      {ctxMenu && (
        <div
          className="context-menu"
          style={{ left: ctxMenu.x, top: ctxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button onClick={ctxRun(() => onOpenPianoRoll(ctxMenu.channelId))}>Piano roll</button>
          <div className="menu-sep" />
          <button onClick={ctxRun(() => onFillSteps(ctxMenu.channelId, 2))}>Fill every 2 steps</button>
          <button onClick={ctxRun(() => onFillSteps(ctxMenu.channelId, 4))}>Fill every 4 steps</button>
          <button onClick={ctxRun(() => onFillSteps(ctxMenu.channelId, 8))}>Fill every 8 steps</button>
          <div className="menu-sep" />
          <button onClick={ctxRun(() => onClearChannelSteps(ctxMenu.channelId))}>Clear steps</button>
          {channels.length > 1 && (
            <button className="danger" onClick={ctxRun(() => onRemoveChannel(ctxMenu.channelId))}>
              Delete channel
            </button>
          )}
        </div>
      )}
    </section>
  );
};
