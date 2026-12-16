import React, { useEffect, useRef, useState } from "react";
import { MIXER_INSERTS } from "../types";
import type { Channel, MixerInsert, Telemetry } from "../types";
import { Fader } from "./Fader";
import { Knob, KNOB_NEUTRAL } from "./Knob";
import { usePaneFocus } from "../paneFocus";

interface MixerViewProps {
  channels: Channel[];
  mixer: MixerInsert[];
  masterVolume: number;
  selectedChannelId: number;
  telemetryRef: React.MutableRefObject<Telemetry>;
  onSelectChannel: (id: number) => void;
  onSetInsertMix: (track: number, insert: MixerInsert) => void;
  onSetChannelRoute: (channelId: number, mixerTrack: number | null) => void;
  onMasterVolumeChange: (vol: number) => void;
  onSetHint: (text: string) => void;
}

const FX_SLOTS = 8;
const EQ_W = 140;
const EQ_H = 62;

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

interface StripProps {
  index: string;
  name: string;
  volume: number;
  pan: number;
  muted?: boolean;
  solo?: boolean;
  selected: boolean;
  empty?: boolean;
  master?: boolean;
  meterKeys: string[];
  barRefs: React.MutableRefObject<Map<string, HTMLDivElement>>;
  onSelect?: () => void;
  onVolume: (v: number) => void;
  onPan: (p: number) => void;
  onToggleMute?: () => void;
  onToggleSolo?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  onSetHint: (text: string) => void;
}

const ChannelStrip: React.FC<StripProps> = ({
  index,
  name,
  volume,
  pan,
  muted = false,
  solo = false,
  selected,
  empty = false,
  master = false,
  meterKeys,
  barRefs,
  onSelect,
  onVolume,
  onPan,
  onToggleMute,
  onToggleSolo,
  onContextMenu,
  onSetHint,
}) => (
  <div
    className={`mixer-strip ${master ? "master-strip" : ""} ${selected ? "selected" : ""} ${
      empty ? "empty-insert" : ""
    } ${muted ? "is-muted" : ""}`}
    onClick={onSelect}
    onContextMenu={onContextMenu}
  >
    <div className="strip-num">{index}</div>

    <div className="strip-knob-well">
      <Knob
        value={pan}
        min={-1}
        max={1}
        defaultValue={0}
        size={24}
        bipolar
        accent={KNOB_NEUTRAL}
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

    <div className="strip-fader-area">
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
  </div>
);

export const MixerView: React.FC<MixerViewProps> = ({
  channels,
  mixer,
  masterVolume,
  selectedChannelId,
  telemetryRef,
  onSelectChannel,
  onSetInsertMix,
  onSetChannelRoute,
  onMasterVolumeChange,
  onSetHint,
}) => {
  const pane = usePaneFocus("mixer");
  const barRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const eqCanvasRef = useRef<HTMLCanvasElement>(null);
  const eqDrawnRef = useRef<[number, number, number]>([0, 0, 0]);
  const [selectedMaster, setSelectedMaster] = useState(true);
  const [selectedInsert, setSelectedInsert] = useState<number | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; track: number } | null>(null);

  // Follow the rack: selecting a channel highlights the insert it feeds.
  const selectedCh = channels.find((c) => c.id === selectedChannelId);
  const selectedTrack = selectedCh?.mixer_track ?? null;
  useEffect(() => {
    if (selectedTrack != null) {
      setSelectedInsert(selectedTrack);
      setSelectedMaster(false);
    }
  }, [selectedChannelId, selectedTrack]);

  useEffect(() => {
    if (!ctxMenu) return;
    const close = () => setCtxMenu(null);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("pointerdown", close);
    window.addEventListener("keydown", onKey);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("blur", close);
    };
  }, [ctxMenu]);
  const [eqBands, setEqBands] = useState<[number, number, number]>([0, 0, 0]);
  const [slotEnabled, setSlotEnabled] = useState<boolean[]>(() =>
    Array.from({ length: FX_SLOTS }, (_, i) => i === FX_SLOTS - 1)
  );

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

  // EQ curve eases toward the target bands instead of snapping.
  useEffect(() => {
    let raf = 0;
    const draw = () => {
      const canvas = eqCanvasRef.current;
      const ctx = canvas?.getContext("2d");
      if (!canvas || !ctx) return;

      const cur = eqDrawnRef.current;
      let settled = true;
      for (let i = 0; i < 3; i++) {
        const d = eqBands[i] - cur[i];
        if (Math.abs(d) > 0.002) settled = false;
        cur[i] += d * 0.25;
      }

      const dpr = window.devicePixelRatio || 1;
      const w = canvas.clientWidth || EQ_W;
      const h = canvas.clientHeight || EQ_H;
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);

      ctx.strokeStyle = "rgba(255,255,255,0.08)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(0, Math.floor(h / 2) + 0.5);
      ctx.lineTo(w, Math.floor(h / 2) + 0.5);
      ctx.stroke();

      const [low, mid, high] = cur;
      const yAt = (x: number) => {
        const t = x / w;
        const g =
          low * Math.exp(-Math.pow((t - 0.16) / 0.22, 2)) +
          mid * Math.exp(-Math.pow((t - 0.5) / 0.22, 2)) +
          high * Math.exp(-Math.pow((t - 0.84) / 0.22, 2));
        return h / 2 - g * (h * 0.34);
      };

      ctx.beginPath();
      ctx.moveTo(0, h / 2);
      for (let x = 0; x <= w; x++) ctx.lineTo(x, yAt(x));
      ctx.lineTo(w, h / 2);
      ctx.closePath();
      ctx.fillStyle = "rgba(148,134,232,0.12)";
      ctx.fill();

      ctx.beginPath();
      for (let x = 0; x <= w; x++) {
        if (x === 0) ctx.moveTo(x, yAt(x));
        else ctx.lineTo(x, yAt(x));
      }
      ctx.strokeStyle = "#a99ff0";
      ctx.lineWidth = 1.4;
      ctx.stroke();

      if (!settled) raf = requestAnimationFrame(draw);
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [eqBands]);

  const anyInsertSolo = mixer.some((ins) => ins.solo);
  const insertName = (track: number) => {
    const fed = channels.filter((c) => c.mixer_track === track);
    if (fed.length === 0) return `Insert ${track}`;
    return fed.length === 1 ? fed[0].name : `${fed[0].name} +${fed.length - 1}`;
  };
  const activeLabel = selectedMaster || selectedInsert == null ? "Master" : insertName(selectedInsert);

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
          volume={masterVolume}
          pan={0}
          selected={selectedMaster}
          meterKeys={["master-l", "master-r"]}
          barRefs={barRefs}
          onSelect={() => setSelectedMaster(true)}
          onVolume={onMasterVolumeChange}
          onPan={() => {}}
          onSetHint={onSetHint}
        />

        <div className="mixer-strips-scroll">
          {Array.from({ length: MIXER_INSERTS }, (_, idx) => {
            const track = idx + 1;
            const ins = mixer[idx] ?? { volume: 1, pan: 0, muted: false, solo: false };
            const fed = channels.filter((c) => c.mixer_track === track);
            const audible = anyInsertSolo ? ins.solo : !ins.muted;
            const set = (patch: Partial<MixerInsert>) => onSetInsertMix(track, { ...ins, ...patch });
            return (
              <ChannelStrip
                key={track}
                index={String(track)}
                name={insertName(track)}
                empty={fed.length === 0}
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
                onToggleMute={() => set({ muted: !ins.muted })}
                onToggleSolo={() => set({ solo: !ins.solo })}
                onSetHint={onSetHint}
              />
            );
          })}
        </div>

        <div className="mixer-fx-rack">
          <div className="fx-head">
            <span>Effects</span>
            <span key={activeLabel}>{activeLabel}</span>
          </div>

          <div className="fx-slots-list">
            {Array.from({ length: FX_SLOTS }, (_, idx) => {
              const isLimiter = selectedMaster && idx === FX_SLOTS - 1;
              return (
                <div
                  key={idx}
                  className="fx-slot-row"
                  onClick={() => onSetHint(`${activeLabel} · slot ${idx + 1} — FX hosting coming soon`)}
                >
                  <span className="fx-slot-idx">{idx + 1}</span>
                  <span className={`fx-slot-label ${isLimiter ? "loaded" : ""}`}>
                    {isLimiter ? "Soft Limiter" : "Empty"}
                  </span>
                  <button
                    className={`mute-led ${slotEnabled[idx] ? "on" : "off"}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      setSlotEnabled((prev) => prev.map((v, i) => (i === idx ? !v : v)));
                    }}
                  />
                </div>
              );
            })}
          </div>

          <div className="mixer-eq-box">
            <div className="eq-canvas-wrap">
              <canvas ref={eqCanvasRef} className="eq-canvas" />
              <span className="eq-title">EQ</span>
            </div>
            <div className="eq-sliders">
              {([0, 1, 2] as const).map((bandIdx) => (
                <Fader
                  key={bandIdx}
                  value={eqBands[bandIdx]}
                  min={-1}
                  max={1}
                  defaultValue={0}
                  height={EQ_H}
                  onChange={(v) =>
                    setEqBands((prev) => {
                      const next: [number, number, number] = [...prev];
                      next[bandIdx] = v;
                      return next;
                    })
                  }
                />
              ))}
            </div>
          </div>

          <div className="fx-out">Out 1–2</div>
        </div>
      </div>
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
