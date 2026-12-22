import React, { useEffect, useMemo, useRef, useState } from "react";
import { GripVertical, X, Sliders, ExternalLink } from "lucide-react";
import { DEPECHE_EQ_ID, FX_SLOTS, MIXER_INSERTS } from "../types";
import { isInstrumentPlugin } from "../pluginKind";
import { byVocalOrder, isVocalFx } from "../vocal";
import { dawBridge } from "../bridge";
import type { AutomationTarget, Channel, EffectSlot, MixerInsert, PluginDescriptor, Project, Telemetry, VocalChain } from "../types";
import { useAutomationMenu } from "../automationMenu";
import { Fader } from "./Fader";
import { Splitter } from "../dock/Splitter";
import { Knob, KNOB_NEUTRAL } from "./Knob";
import { InsertRouting } from "./InsertRouting";
import { isFed, trackName } from "../routing";
import { usePaneFocus } from "../paneFocus";
import { beginDrag, useDropTarget } from "../dnd";

interface MixerViewProps {
  channels: Channel[];
  mixer: MixerInsert[];
  masterEffects: (EffectSlot | null)[];
  masterVolume: number;
  selectedChannelId: number;
  effectPlugins: PluginDescriptor[];
  vstPlugins: PluginDescriptor[];
  telemetryRef: React.MutableRefObject<Telemetry>;
  onSelectChannel: (id: number) => void;
  onSetInsertMix: (track: number, insert: MixerInsert) => void;
  onSetChannelRoute: (channelId: number, mixerTrack: number | null) => void;
  /** The project after a change to outputs, sends or names. */
  onProject: (project: Project) => void;
  onSetSendLevel: (track: number, target: number, level: number) => void;
  onMasterVolumeChange: (vol: number) => void;
  onSetFxSlot: (bus: number, slot: number, pluginId: string | null, customName?: string) => void;
  /** Puts a ready-made chain of vocal effects on a mixer track. */
  onApplyVocalChain: (bus: number, chain: VocalChain) => void;
  onSetFxEnabled: (bus: number, slot: number, enabled: boolean) => void;
  onSetFxParam: (bus: number, slot: number, paramId: number, value: number) => void;
  onSetFxMix: (bus: number, slot: number, mix: number) => void;
  onMoveFxSlot: (bus: number, from: number, to: number) => void;
  onOpenFxEditor: (bus: number, slot: number) => void;
  onOpenDepecheEq: (bus: number, slot: number) => void;
  /** Built-in effects open in their own window; these are the windows that are open now. */
  fxWindows: { bus: number; slot: number }[];
  onOpenFxWindow: (bus: number, slot: number, pluginId: string) => void;
  onCloseFxWindow: (bus: number, slot: number) => void;
  openEq: { bus: number; slot: number } | null;
  onSetHint: (text: string) => void;
}

const FADER_MAX = 1.25;

/** Linear gain -> dB label. */
const formatDb = (gain: number) => {
  if (gain <= 0.001) return "-∞";
  const db = 20 * Math.log10(gain);
  return `${db > 0 ? "+" : ""}${db.toFixed(1)}`;
};

/** Scale marks along the fader travel, placed by linear gain to match the fader. */
const DB_MARKS: { label: string; gain: number }[] = [
  { label: "+2", gain: FADER_MAX },
  { label: "0", gain: 1 },
  { label: "-6", gain: 0.501 },
  { label: "-12", gain: 0.251 },
  { label: "-24", gain: 0.063 },
  { label: "-∞", gain: 0 },
];

/** Same inset the fader cap uses, so ticks line up with the cap's center line. */
const markTop = (gain: number) => `calc(5px + (100% - 10px) * ${(1 - gain / FADER_MAX).toFixed(4)})`;

const isMasteringFx = (id: string) =>
  id === DEPECHE_EQ_ID || id === "org.depeche.fx.limiter" || id === "org.depeche.fx.master_tone";

interface StripProps {
  index: string;
  name: string;
  volume: number;
  pan: number;
  muted?: boolean;
  solo?: boolean;
  hasFx?: boolean;
  selected: boolean;
  empty?: boolean;
  /** The group it goes into. */
  into?: string;
  master?: boolean;
  meterKeys: string[];
  barRefs: React.MutableRefObject<Map<string, HTMLDivElement>>;
  onSelect?: () => void;
  onVolume: (v: number) => void;
  onPan: (p: number) => void;
  onToggleMute?: () => void;
  onToggleSolo?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  /** What right-click "Create automation clip" on the fader and pan knob moves. */
  volumeTarget?: AutomationTarget;
  panTarget?: AutomationTarget;
  onSetHint: (text: string) => void;
}

const ChannelStrip: React.FC<StripProps> = ({
  index,
  name,
  volume,
  pan,
  muted = false,
  solo = false,
  hasFx = false,
  selected,
  empty = false,
  into,
  master = false,
  meterKeys,
  barRefs,
  onSelect,
  onVolume,
  onPan,
  onToggleMute,
  onToggleSolo,
  onContextMenu,
  volumeTarget,
  panTarget,
  onSetHint,
}) => {
  const menu = useAutomationMenu();
  return (
  <div
    className={`mixer-strip ${master ? "master-strip" : ""} ${selected ? "selected" : ""} ${
      empty ? "empty-insert" : ""
    } ${muted ? "is-muted" : ""}`}
    onClick={onSelect}
    onContextMenu={onContextMenu}
  >
    <div className="strip-num">
      {index}
      {hasFx && <span className="strip-fx-dot" title="Has active effects" />}
    </div>

    <div className="strip-knob-well">
      <Knob
        value={pan}
        min={-1}
        max={1}
        defaultValue={0}
        size={24}
        bipolar
        accent={KNOB_NEUTRAL}
        automation={panTarget}
        onChange={onPan}
        onHint={(h) => onSetHint(h || (empty ? "" : `${name} pan`))}
      />
    </div>

    <div className="strip-ms">
      {master ? (
        <span className="strip-ms-label">STEREO</span>
      ) : (
        <>
          <button
            className={`ms-btn mute ${muted ? "on" : ""}`}
            title="Mute"
            onClick={(e) => {
              e.stopPropagation();
              onToggleMute?.();
            }}
          >
            M
          </button>
          <button
            className={`ms-btn solo ${solo ? "on" : ""}`}
            title="Solo"
            onClick={(e) => {
              e.stopPropagation();
              onToggleSolo?.();
            }}
          >
            S
          </button>
        </>
      )}
    </div>

    <div className="strip-fader-area" onContextMenu={volumeTarget ? (e) => menu.open(e, volumeTarget) : undefined}>
      <div className="strip-scale">
        {DB_MARKS.map((m) => (
          <span key={m.label} className="strip-tick" style={{ top: markTop(m.gain) }}>
            {master && <span className="strip-tick-label">{m.label}</span>}
          </span>
        ))}
      </div>
      <Fader
        value={volume}
        max={FADER_MAX}
        defaultValue={master ? 0.85 : 0.82}
        accentCap={master}
        label={name}
        onChange={onVolume}
        onHint={onSetHint}
      />
      <div className="strip-meters">
        {meterKeys.map((key) => (
          <div className="v-meter-track" key={key}>
            <div
              className="v-meter-fill"
              ref={(el) => {
                if (el) barRefs.current.set(key, el);
                else barRefs.current.delete(key);
              }}
            />
          </div>
        ))}
      </div>
    </div>

    <div className="strip-db">{formatDb(volume)}</div>
    <div className="strip-name" title={name}>
      {name}
    </div>
    {into && (
      <div className="strip-out" title={`Goes into ${into}`}>
        → {into}
      </div>
    )}
  </div>
  );
};

export const MixerView: React.FC<MixerViewProps> = ({
  channels,
  mixer,
  masterEffects,
  masterVolume,
  selectedChannelId,
  effectPlugins,
  vstPlugins,
  telemetryRef,
  onSelectChannel,
  onSetInsertMix,
  onSetChannelRoute,
  onProject,
  onSetSendLevel,
  onMasterVolumeChange,
  onSetFxSlot,
  onApplyVocalChain,
  onSetFxEnabled,
  onSetFxParam,
  onSetFxMix,
  onMoveFxSlot,
  onOpenFxEditor,
  onOpenDepecheEq,
  fxWindows,
  onOpenFxWindow,
  onCloseFxWindow,
  openEq,
  onSetHint,
}) => {
  const pane = usePaneFocus("mixer");
  const barRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const [selectedMaster, setSelectedMaster] = useState(true);
  const [selectedInsert, setSelectedInsert] = useState<number | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; track: number } | null>(null);
  const [fxPicker, setFxPicker] = useState<{ x: number; y: number; bus: number; slot: number } | null>(null);
  const [fxCtx, setFxCtx] = useState<{ x: number; y: number; bus: number; slot: number } | null>(null);
  const isFxOpen = (bus: number, slot: number) => fxWindows.some((w) => w.bus === bus && w.slot === slot);
  const [dropSlotIdx, setDropSlotIdx] = useState<number | null>(null);
  const [draggingSlotIdx, setDraggingSlotIdx] = useState<number | null>(null);

  // Follow the rack: selecting a channel highlights the insert it feeds.
  const selectedCh = channels.find((c) => c.id === selectedChannelId);
  const selectedTrack = selectedCh?.mixer_track ?? null;
  useEffect(() => {
    if (selectedTrack != null) {
      setSelectedInsert(selectedTrack);
      setSelectedMaster(false);
    }
  }, [selectedChannelId, selectedTrack]);

  // Close popups on outside click / Escape.
  useEffect(() => {
    if (!ctxMenu && !fxPicker && !fxCtx) return;
    const close = () => {
      setCtxMenu(null);
      setFxPicker(null);
      setFxCtx(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("pointerdown", close);
    window.addEventListener("keydown", onKey);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("blur", close);
    };
  }, [ctxMenu, fxPicker, fxCtx]);

  useEffect(() => {
    let raf = 0;
    const smooth = new Map<string, number>();

    const updateBar = (key: string, target: number) => {
      const prev = smooth.get(key) ?? 0;
      const val = Math.max(target, prev * 0.9);
      smooth.set(key, val);
      const el = barRefs.current.get(key);
      if (el) el.style.height = `${Math.min(100, val * 100).toFixed(1)}%`;
    };

    const tick = () => {
      const t = telemetryRef.current;
      updateBar("master-l", t.peak_left);
      updateBar("master-r", t.peak_right);
      t.insert_peaks?.forEach((peak, i) => updateBar(`ins-${i + 1}`, peak));
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef]);

  const anyInsertSolo = mixer.some((ins) => ins.solo);
  const insertName = (track: number) => trackName(channels, mixer, track);

  const activeBus = selectedMaster || selectedInsert == null ? 0 : selectedInsert;
  const activeLabel = activeBus === 0 ? "Master" : insertName(activeBus);
  const activeSlots: (EffectSlot | null)[] = useMemo(() => {
    const raw = activeBus === 0 ? masterEffects : mixer[activeBus - 1]?.effects ?? [];
    return Array.from({ length: FX_SLOTS }, (_, i) => raw[i] ?? null);
  }, [activeBus, masterEffects, mixer]);

  const activeFxCount = activeSlots.filter(Boolean).length;

  // Group effects cleanly in the picker: Mastering, Built-in Mixing FX, VST3/VST2 Effects.
  const masteringBuiltins = useMemo(
    () => effectPlugins.filter((p) => isMasteringFx(p.id)),
    [effectPlugins]
  );
  const mixingBuiltins = useMemo(
    () => effectPlugins.filter((p) => !isMasteringFx(p.id) && !isVocalFx(p.id)),
    [effectPlugins]
  );
  const vocalBuiltins = useMemo(() => effectPlugins.filter((p) => isVocalFx(p.id)).sort(byVocalOrder), [effectPlugins]);
  const [vocalChains, setVocalChains] = useState<VocalChain[]>([]);
  useEffect(() => {
    void dawBridge.vocalChains().then(setVocalChains, () => {});
  }, []);
  // VST plugins for the effect picker: everything that is not an instrument.
  const vstEffects = useMemo(() => vstPlugins.filter((p) => !isInstrumentPlugin(p)), [vstPlugins]);

  // Dragging a plugin from Browser onto an FX slot loads it there; dragging an FX slot reorders the stack.
  const fxListRef = useDropTarget<HTMLDivElement>({
    accepts: ["plugin", "fx-slot"],
    onOver: ({ payload, clientX, clientY }) => {
      const el = document.elementFromPoint(clientX, clientY)?.closest("[data-fx-slot]") as HTMLElement | null;
      const idx = el ? Number(el.dataset.fxSlot) : null;
      if (payload.kind === "fx-slot") {
        setDraggingSlotIdx(payload.bus === activeBus ? payload.slot : null);
      }
      setDropSlotIdx(idx != null && Number.isFinite(idx) ? idx : null);
    },
    onLeave: () => {
      setDropSlotIdx(null);
      setDraggingSlotIdx(null);
    },
    onDrop: ({ payload, clientX, clientY }) => {
      setDropSlotIdx(null);
      setDraggingSlotIdx(null);
      const el = document.elementFromPoint(clientX, clientY)?.closest("[data-fx-slot]") as HTMLElement | null;
      if (payload.kind === "fx-slot") {
        if (payload.bus !== activeBus || !el) return;
        const targetSlot = Number(el.dataset.fxSlot);
        if (!Number.isFinite(targetSlot) || targetSlot < 0 || targetSlot >= FX_SLOTS) return;
        if (targetSlot === payload.slot) return;
        onMoveFxSlot(activeBus, payload.slot, targetSlot);
        // The slots swap contents, so close their windows rather than show the wrong effect.
        onCloseFxWindow(activeBus, payload.slot);
        onCloseFxWindow(activeBus, targetSlot);
        return;
      }
      if (payload.kind !== "plugin") return;
      const targetSlot = el ? Number(el.dataset.fxSlot) : activeSlots.findIndex((s) => s === null);
      if (targetSlot < 0 || targetSlot >= FX_SLOTS) return;
      onSetFxSlot(activeBus, targetSlot, payload.pluginId, payload.name);
      if (payload.pluginId !== DEPECHE_EQ_ID && !payload.pluginId.startsWith("ext.")) {
        onOpenFxWindow(activeBus, targetSlot, payload.pluginId);
      }
    },
  });


  const openPickerAt = (e: React.MouseEvent, slot: number) => {
    e.stopPropagation();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const menuW = 210;
    const menuH = 310;
    const x = Math.max(8, Math.min(window.innerWidth - menuW - 8, rect.left - menuW - 4));
    const y = Math.max(8, Math.min(window.innerHeight - menuH - 8, rect.top));
    setFxCtx(null);
    setFxPicker({ x, y, bus: activeBus, slot });
  };

  return (
    <section className="pane mixer-window" {...pane.paneProps}>
      <div className="pane-head">
        <div className="pane-title-group">
          <span className="pane-title">Mixer</span>
          <span className="pane-sub" key={activeLabel}>
            {activeLabel}
          </span>
        </div>
      </div>

      <div className="mixer-body">
        <ChannelStrip
          index="M"
          name="Master"
          master
          hasFx={masterEffects.some((f) => f && f.enabled)}
          volume={masterVolume}
          pan={0}
          selected={selectedMaster}
          meterKeys={["master-l", "master-r"]}
          barRefs={barRefs}
          onSelect={() => setSelectedMaster(true)}
          onVolume={onMasterVolumeChange}
          onPan={() => {}}
          volumeTarget={{ kind: "master_volume" }}
          onSetHint={onSetHint}
        />

        <div className="mixer-strips-scroll">
          {Array.from({ length: MIXER_INSERTS }, (_, idx) => {
            const track = idx + 1;
            const ins = mixer[idx] ?? { volume: 1, pan: 0, muted: false, solo: false, effects: [] };
            const fed = channels.filter((c) => c.mixer_track === track);
            const audible = anyInsertSolo ? ins.solo : !ins.muted;
            const hasFx = (ins.effects ?? []).some((f) => f && f.enabled);
            const set = (patch: Partial<MixerInsert>) => onSetInsertMix(track, { ...ins, ...patch });
            return (
              <ChannelStrip
                key={track}
                index={String(track)}
                name={insertName(track)}
                empty={fed.length === 0 && !isFed(mixer, track)}
                into={ins.output ? insertName(ins.output) : undefined}
                hasFx={hasFx}
                volume={ins.volume}
                pan={ins.pan}
                muted={!audible}
                solo={ins.solo}
                selected={!selectedMaster && selectedInsert === track}
                meterKeys={[`ins-${track}`]}
                barRefs={barRefs}
                onSelect={() => {
                  setSelectedMaster(false);
                  setSelectedInsert(track);
                  if (fed.length > 0 && !fed.some((c) => c.id === selectedChannelId)) {
                    onSelectChannel(fed[0].id);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setCtxMenu({ x: e.clientX, y: e.clientY, track });
                }}
                onVolume={(volume) => set({ volume })}
                onPan={(pan) => set({ pan })}
                volumeTarget={{ kind: "insert_volume", insert: track }}
                panTarget={{ kind: "insert_pan", insert: track }}
                onToggleMute={() => set({ muted: !ins.muted })}
                onToggleSolo={() => set({ solo: !ins.solo })}
                onSetHint={onSetHint}
              />
            );
          })}
        </div>

        <Splitter id="mixer.effects" pane="after" size={220} min={180} max={460} label="Effects width" />
        <div className="mixer-fx-rack">
          <div className="fx-head">
            <span>{activeBus === 0 ? "Master FX" : "Effects"}</span>
            <span key={activeLabel}>
              {activeLabel}
              {activeFxCount > 0 ? ` · ${activeFxCount}/${FX_SLOTS}` : ""}
            </span>
          </div>

          <div className="fx-slots-list" ref={fxListRef}>
            {activeSlots.map((fx, idx) => {
              const isVst = !!fx && fx.plugin_id.startsWith("ext.");
              const isDepecheEq = !!fx && fx.plugin_id === DEPECHE_EQ_ID;
              const isEditing =
                (isFxOpen(activeBus, idx) && !!fx) ||
                (isDepecheEq && openEq?.bus === activeBus && openEq?.slot === idx);
              return (
                <div
                  key={idx}
                  data-fx-slot={idx}
                  className={`fx-slot-row ${fx ? "has-fx" : ""} ${isEditing ? "editing" : ""} ${
                    dropSlotIdx === idx && draggingSlotIdx !== idx ? "drop-over" : ""
                  } ${draggingSlotIdx === idx ? "is-dragging" : ""}`}
                  onClick={(e) => {
                    if (!fx) {
                      openPickerAt(e, idx);
                    } else if (isDepecheEq) {
                      onOpenDepecheEq(activeBus, idx);
                    } else if (isVst) {
                      onOpenFxEditor(activeBus, idx);
                    } else {
                      if (isFxOpen(activeBus, idx)) onCloseFxWindow(activeBus, idx);
                      else onOpenFxWindow(activeBus, idx, fx.plugin_id);
                    }
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    if (!fx) {
                      openPickerAt(e, idx);
                    } else {
                      setFxPicker(null);
                      setFxCtx({
                        x: Math.min(window.innerWidth - 170, e.clientX),
                        y: Math.min(window.innerHeight - 170, e.clientY),
                        bus: activeBus,
                        slot: idx,
                      });
                    }
                  }}
                  title={
                    fx
                      ? isDepecheEq
                        ? `${fx.name} — click to open 7-band graphical EQ · right-click for options`
                        : isVst
                          ? `${fx.name} — click to open VST window · right-click for options`
                          : `${fx.name} — click to open its window · right-click for options`
                      : `Slot ${idx + 1} — click to add effect (or drag from Browser)`
                  }
                >
                  <span className="fx-slot-idx">{idx + 1}</span>
                  <span className={`fx-slot-label ${fx ? "loaded" : ""} ${fx && !fx.enabled ? "bypassed" : ""}`}>
                    {fx ? fx.name : "Empty"}
                  </span>
                  {fx && (
                    <>
                      <span
                        className="fx-mix"
                        title="Effect mix: how much of this effect is heard"
                        onClick={(e) => e.stopPropagation()}
                        onPointerDown={(e) => e.stopPropagation()}
                        onDoubleClick={(e) => e.stopPropagation()}
                      >
                        <Knob
                          value={fx.mix ?? 1}
                          min={0}
                          max={1}
                          defaultValue={1}
                          size={16}
                          accent={KNOB_NEUTRAL}
                          onChange={(v) => onSetFxMix(activeBus, idx, v)}
                          onHint={(h) => onSetHint(h || `${fx.name} · effect mix: ${Math.round((fx.mix ?? 1) * 100)}%`)}
                        />
                      </span>
                      <span
                        className="fx-drag-handle"
                        title="Drag to reorder effect in stack"
                        onClick={(e) => e.stopPropagation()}
                        onPointerDown={(e) => {
                          e.stopPropagation();
                          beginDrag(e, {
                            kind: "fx-slot",
                            bus: activeBus,
                            slot: idx,
                            name: fx.name,
                          });
                        }}
                      >
                        <GripVertical size={12} />
                      </span>
                      <span className="fx-slot-actions" onClick={(e) => e.stopPropagation()}>
                        <button
                          className="fx-mini-btn"
                          title="Remove effect"
                          onClick={() => {
                            if (isEditing) onCloseFxWindow(activeBus, idx);
                            onSetFxSlot(activeBus, idx, null);
                          }}
                        >
                          <X size={10} />
                        </button>
                      </span>
                    </>
                  )}
                  {fx && (
                    <button
                      className={`mute-led ${fx.enabled ? "on" : "off"}`}
                      title={fx.enabled ? "Bypass effect" : "Enable effect"}
                      onClick={(e) => {
                        e.stopPropagation();
                        onSetFxEnabled(activeBus, idx, !fx.enabled);
                      }}
                    />
                  )}
                </div>
              );
            })}
          </div>

          <div className="fx-footer-hint">
            {activeBus === 0
              ? "Click a slot to stack mastering FX · chain runs 1 → 8"
              : "Click a slot to stack channel FX · chain runs 1 → 8"}
          </div>

          {activeBus === 0 ? (
            <div className="fx-out">Out 1–2</div>
          ) : (
            <InsertRouting
              track={activeBus}
              channels={channels}
              mixer={mixer}
              onProject={onProject}
              onSetSendLevel={onSetSendLevel}
              onSetHint={onSetHint}
            />
          )}
        </div>
      </div>

      {/* Effect Picker dropdown */}
      {fxPicker && (
        <div
          className="context-menu fx-picker-menu"
          style={{ left: fxPicker.x, top: fxPicker.y }}
          onPointerDown={(e) => e.stopPropagation()}
        >
          <div className="menu-group-lbl">Equalizer &amp; Mastering</div>
          {masteringBuiltins.map((p) => (
            <button
              key={p.id}
              onClick={() => {
                onSetFxSlot(fxPicker.bus, fxPicker.slot, p.id, p.name);
                if (p.id !== DEPECHE_EQ_ID) onOpenFxWindow(fxPicker.bus, fxPicker.slot, p.id);
                setFxPicker(null);
              }}
            >
              <span>{p.name}</span>
              <span className="menu-meta">{p.id === DEPECHE_EQ_ID ? "EQ" : "FX"}</span>
            </button>
          ))}

          <div className="menu-sep" />
          <div className="menu-group-lbl">Voice</div>
          {vocalBuiltins.map((p) => (
            <button
              key={p.id}
              onClick={() => {
                onSetFxSlot(fxPicker.bus, fxPicker.slot, p.id, p.name);
                onOpenFxWindow(fxPicker.bus, fxPicker.slot, p.id);
                setFxPicker(null);
              }}
            >
              <span>{p.name}</span>
              <span className="menu-meta">FX</span>
            </button>
          ))}
          {fxPicker.bus > 0 && vocalChains.length > 0 && (
            <>
              <div className="menu-sep" />
              <div className="menu-group-lbl">Whole voice chains</div>
              {vocalChains.map((c) => (
                <button
                  key={c.id}
                  title={`${c.about}: ${c.effects.join(" → ")}`}
                  onClick={() => {
                    onApplyVocalChain(fxPicker.bus, c);
                    setFxPicker(null);
                  }}
                >
                  <span>{c.name}</span>
                  <span className="menu-meta">{c.effects.length} FX</span>
                </button>
              ))}
            </>
          )}

          <div className="menu-sep" />
          <div className="menu-group-lbl">Mixing &amp; Creative FX</div>
          {mixingBuiltins.map((p) => (
            <button
              key={p.id}
              onClick={() => {
                onSetFxSlot(fxPicker.bus, fxPicker.slot, p.id, p.name);
                onOpenFxWindow(fxPicker.bus, fxPicker.slot, p.id);
                setFxPicker(null);
              }}
            >
              <span>{p.name}</span>
              <span className="menu-meta">FX</span>
            </button>
          ))}

          {vstEffects.length > 0 && (
            <>
              <div className="menu-sep" />
              <div className="menu-group-lbl">VST3 / VST2 Effects</div>
              {vstEffects.map((p) => (
                <button
                  key={p.id}
                  onClick={() => {
                    onSetFxSlot(fxPicker.bus, fxPicker.slot, p.id, p.name);
                    setFxPicker(null);
                  }}
                >
                  <span>{p.name}</span>
                  <span className="menu-meta">{p.format.toUpperCase()}</span>
                </button>
              ))}
            </>
          )}
        </div>
      )}

      {/* Loaded FX slot context menu */}
      {fxCtx && (
        <div
          className="context-menu"
          style={{ left: fxCtx.x, top: fxCtx.y }}
          onPointerDown={(e) => e.stopPropagation()}
        >
          {(() => {
            const fx = (fxCtx.bus === 0 ? masterEffects : mixer[fxCtx.bus - 1]?.effects ?? [])[fxCtx.slot];
            if (!fx) return null;
            const isVst = fx.plugin_id.startsWith("ext.");
            const isDepecheEq = fx.plugin_id === DEPECHE_EQ_ID;
            return (
              <>
                <button
                  className="context-item"
                  onClick={() => {
                    if (isDepecheEq) onOpenDepecheEq(fxCtx.bus, fxCtx.slot);
                    else if (isVst) onOpenFxEditor(fxCtx.bus, fxCtx.slot);
                    else onOpenFxWindow(fxCtx.bus, fxCtx.slot, fx.plugin_id);
                    setFxCtx(null);
                  }}
                >
                  {isDepecheEq ? (
                    <>
                      <Sliders size={12} />
                      <span>Open Ghostnote Equalizer</span>
                    </>
                  ) : isVst ? (
                    <>
                      <ExternalLink size={12} />
                      <span>Open VST window</span>
                    </>
                  ) : (
                    <>
                      <Sliders size={12} />
                      <span>Open effect window</span>
                    </>
                  )}
                </button>
                <button
                  onClick={() => {
                    const { x, y, bus, slot } = fxCtx;
                    setFxCtx(null);
                    setFxPicker({
                      x: Math.max(8, Math.min(window.innerWidth - 220, x)),
                      y: Math.max(8, Math.min(window.innerHeight - 320, y)),
                      bus,
                      slot,
                    });
                  }}
                >
                  Replace effect…
                </button>
                <div className="menu-sep" />
                {fxCtx.slot > 0 && (
                  <button
                    onClick={() => {
                      onMoveFxSlot(fxCtx.bus, fxCtx.slot, fxCtx.slot - 1);
                      setFxCtx(null);
                    }}
                  >
                    Move up
                  </button>
                )}
                {fxCtx.slot < FX_SLOTS - 1 && (
                  <button
                    onClick={() => {
                      onMoveFxSlot(fxCtx.bus, fxCtx.slot, fxCtx.slot + 1);
                      setFxCtx(null);
                    }}
                  >
                    Move down
                  </button>
                )}
                <button
                  onClick={() => {
                    onCloseFxWindow(fxCtx.bus, fxCtx.slot);
                    onSetFxSlot(fxCtx.bus, fxCtx.slot, null);
                    setFxCtx(null);
                  }}
                >
                  Remove
                </button>
              </>
            );
          })()}
        </div>
      )}

      {/* Insert strip context menu */}
      {ctxMenu && (
        <div
          className="context-menu"
          style={{ left: ctxMenu.x, top: ctxMenu.y }}
          onPointerDown={(e) => e.stopPropagation()}
        >
          {selectedCh && selectedCh.mixer_track !== ctxMenu.track && (
            <button
              onClick={() => {
                onSetChannelRoute(selectedCh.id, ctxMenu.track);
                setCtxMenu(null);
              }}
            >
              Route “{selectedCh.name}” here
            </button>
          )}
          {channels
            .filter((c) => c.mixer_track === ctxMenu.track)
            .map((c) => (
              <button
                key={c.id}
                onClick={() => {
                  onSetChannelRoute(c.id, null);
                  setCtxMenu(null);
                }}
              >
                Unroute “{c.name}”
              </button>
            ))}
          <div className="menu-sep" />
          <button
            onClick={() => {
              onSetInsertMix(ctxMenu.track, { volume: 1, pan: 0, muted: false, solo: false });
              setCtxMenu(null);
            }}
          >
            Reset insert {ctxMenu.track}
          </button>
        </div>
      )}
    </section>
  );
};
