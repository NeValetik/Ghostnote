import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { RotateCcw, X, Power, Waves, ChevronDown } from "lucide-react";
import type { EffectSlot, Telemetry } from "../types";
import { Knob } from "./Knob";
import { padReadout } from "../readout";
import { dawBridge } from "../bridge";

export interface DepecheEqualizerWindowProps {
  bus: number;
  slot: number;
  busLabel: string;
  fx: EffectSlot;
  telemetryRef: React.MutableRefObject<Telemetry>;
  onSetParam: (bus: number, slot: number, paramId: number, value: number) => void;
  onSetEnabled: (bus: number, slot: number, enabled: boolean) => void;
  onSetMix: (bus: number, slot: number, mix: number) => void;
  onClose: () => void;
  onSetHint: (text: string) => void;
}

const NUM_BANDS = 7;
const PARAMS_PER_BAND = 5;
const PARAM_MAIN_LEVEL = 35;

const MIN_FREQ = 20;
const MAX_FREQ = 20000;
const LOG_MIN = Math.log10(MIN_FREQ);
const LOG_MAX = Math.log10(MAX_FREQ);
const MIN_DB = -18;
const MAX_DB = 18;

const DEFAULT_FREQS = [45, 125, 320, 800, 2000, 5500, 12000];
const DEFAULT_QS = [0.71, 1.2, 1.2, 1.2, 1.2, 1.2, 0.71];
const DEFAULT_TYPES = [5, 6, 6, 6, 6, 6, 7];

const BAND_COLORS = [
  "#f25f5c", // 1: Coral Red (Sub)
  "#f49342", // 2: Warm Orange (Bass)
  "#f2c94c", // 3: Amber Gold (Low Mid)
  "#52d17c", // 4: Emerald Green (Mid)
  "#38c6d9", // 5: Cyan (High Mid)
  "#5b8ef2", // 6: Royal Blue (Presence)
  "#b374f5", // 7: Depeche Violet (Treble)
];

const BAND_TYPE_LABELS = [
  { id: 0, short: "OFF", name: "Off (Disabled)" },
  { id: 1, short: "LP", name: "Low Pass" },
  { id: 2, short: "BP", name: "Band Pass" },
  { id: 3, short: "HP", name: "High Pass" },
  { id: 4, short: "NT", name: "Notch" },
  { id: 5, short: "LS", name: "Low Shelf" },
  { id: 6, short: "PK", name: "Peaking" },
  { id: 7, short: "HS", name: "High Shelf" },
];

const ORDER_LABELS = ["12", "24", "36", "48"];

const FREQ_ZONES = [
  { label: "SUB", from: 20, to: 60 },
  { label: "BASS", from: 60, to: 250 },
  { label: "LOW MID", from: 250, to: 500 },
  { label: "MID", from: 500, to: 2000 },
  { label: "HIGH MID", from: 2000, to: 4000 },
  { label: "PRESENCE", from: 4000, to: 6000 },
  { label: "TREBLE", from: 6000, to: 20000 },
];

const FREQ_TICKS = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000];
const DB_TICKS = [18, 12, 6, 0, -6, -12, -18];
const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

interface BandValues {
  freq: number;
  gain: number;
  q: number;
  type: number;
  order: number;
}

interface EqPreset {
  name: string;
  mainLevel?: number;
  bands: Partial<BandValues>[];
}

const EQ_PRESETS: EqPreset[] = [
  {
    name: "Default (Flat)",
    mainLevel: 0,
    bands: DEFAULT_FREQS.map((freq, i) => ({
      freq,
      gain: 0,
      q: DEFAULT_QS[i],
      type: DEFAULT_TYPES[i],
      order: 0,
    })),
  },
  {
    name: "20Hz + 18kHz Cut (Mastering)",
    mainLevel: 0,
    bands: [
      { freq: 28, gain: 0, q: 0.71, type: 3, order: 2 },
      { freq: 110, gain: 0.8, q: 1.0, type: 6, order: 0 },
      { freq: 320, gain: -0.8, q: 1.4, type: 6, order: 0 },
      { freq: 900, gain: 0, q: 1.2, type: 6, order: 0 },
      { freq: 2800, gain: 0.6, q: 1.1, type: 6, order: 0 },
      { freq: 8500, gain: 1.2, q: 0.8, type: 7, order: 0 },
      { freq: 18000, gain: 0, q: 0.71, type: 1, order: 2 },
    ],
  },
  {
    name: "Punchy Kick & Sub",
    mainLevel: 0,
    bands: [
      { freq: 30, gain: 0, q: 0.71, type: 3, order: 1 },
      { freq: 62, gain: 4.5, q: 1.6, type: 6, order: 0 },
      { freq: 280, gain: -4.2, q: 1.8, type: 6, order: 0 },
      { freq: 800, gain: -1.5, q: 1.2, type: 6, order: 0 },
      { freq: 3200, gain: 3.4, q: 1.5, type: 6, order: 0 },
      { freq: 6000, gain: 1.2, q: 1.0, type: 6, order: 0 },
      { freq: 12000, gain: 0, q: 0.71, type: 7, order: 0 },
    ],
  },
  {
    name: "Vocal Presence & Air",
    mainLevel: 0,
    bands: [
      { freq: 95, gain: 0, q: 0.71, type: 3, order: 1 },
      { freq: 210, gain: -2.4, q: 1.6, type: 6, order: 0 },
      { freq: 480, gain: -1.6, q: 1.5, type: 6, order: 0 },
      { freq: 1200, gain: 0.5, q: 1.0, type: 6, order: 0 },
      { freq: 3400, gain: 3.2, q: 1.3, type: 6, order: 0 },
      { freq: 6800, gain: -1.5, q: 3.2, type: 6, order: 0 },
      { freq: 11500, gain: 3.8, q: 0.71, type: 7, order: 0 },
    ],
  },
  {
    name: "Radio / Telephone",
    mainLevel: 2.5,
    bands: [
      { freq: 420, gain: 0, q: 0.85, type: 3, order: 2 },
      { freq: 650, gain: 2.0, q: 1.2, type: 6, order: 0 },
      { freq: 1100, gain: 4.5, q: 1.5, type: 6, order: 0 },
      { freq: 1800, gain: 5.5, q: 1.8, type: 6, order: 0 },
      { freq: 2600, gain: 2.5, q: 1.4, type: 6, order: 0 },
      { freq: 3400, gain: 0, q: 0.85, type: 1, order: 2 },
      { freq: 12000, gain: 0, q: 0.71, type: 0, order: 0 },
    ],
  },
  {
    name: "Warm Analog Master",
    mainLevel: 0,
    bands: [
      { freq: 58, gain: 2.2, q: 0.65, type: 5, order: 0 },
      { freq: 160, gain: 1.1, q: 0.9, type: 6, order: 0 },
      { freq: 420, gain: -1.2, q: 1.4, type: 6, order: 0 },
      { freq: 1000, gain: 0, q: 1.0, type: 6, order: 0 },
      { freq: 2900, gain: -0.9, q: 1.3, type: 6, order: 0 },
      { freq: 7200, gain: 1.4, q: 0.9, type: 6, order: 0 },
      { freq: 14500, gain: 1.8, q: 0.65, type: 7, order: 0 },
    ],
  },
  {
    name: "Low Cut 40Hz (Steep)",
    mainLevel: 0,
    bands: [
      { freq: 40, gain: 0, q: 0.71, type: 3, order: 3 },
      { freq: 125, gain: 0, q: 1.2, type: 6, order: 0 },
      { freq: 320, gain: 0, q: 1.2, type: 6, order: 0 },
      { freq: 800, gain: 0, q: 1.2, type: 6, order: 0 },
      { freq: 2000, gain: 0, q: 1.2, type: 6, order: 0 },
      { freq: 5500, gain: 0, q: 1.2, type: 6, order: 0 },
      { freq: 12000, gain: 0, q: 0.71, type: 7, order: 0 },
    ],
  },
  {
    name: "Mid Scoop (Smile)",
    mainLevel: 0,
    bands: [
      { freq: 75, gain: 4.0, q: 0.71, type: 5, order: 0 },
      { freq: 180, gain: 1.2, q: 1.1, type: 6, order: 0 },
      { freq: 480, gain: -3.2, q: 1.1, type: 6, order: 0 },
      { freq: 1100, gain: -4.2, q: 0.95, type: 6, order: 0 },
      { freq: 2600, gain: -1.4, q: 1.2, type: 6, order: 0 },
      { freq: 6500, gain: 2.2, q: 1.1, type: 6, order: 0 },
      { freq: 11000, gain: 4.0, q: 0.71, type: 7, order: 0 },
    ],
  },
];

function clamp(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v));
}

function freqToNorm(freq: number): number {
  return clamp((Math.log10(clamp(freq, MIN_FREQ, MAX_FREQ)) - LOG_MIN) / (LOG_MAX - LOG_MIN), 0, 1);
}

function normToFreq(norm: number): number {
  return Math.pow(10, LOG_MIN + clamp(norm, 0, 1) * (LOG_MAX - LOG_MIN));
}

function dbToY(db: number, top: number, height: number): number {
  const t = (MAX_DB - clamp(db, MIN_DB, MAX_DB)) / (MAX_DB - MIN_DB);
  return top + t * height;
}

function yToDb(y: number, top: number, height: number): number {
  const t = clamp((y - top) / height, 0, 1);
  return MAX_DB - t * (MAX_DB - MIN_DB);
}

function formatFreq(hz: number): string {
  if (hz >= 10000) return `${(hz / 1000).toFixed(1)}k`;
  if (hz >= 1000) return `${(hz / 1000).toFixed(2)}k`;
  return `${Math.round(hz)}`;
}

function freqToNote(hz: number): string {
  const midi = Math.round(69 + 12 * Math.log2(Math.max(1, hz) / 440));
  const note = NOTE_NAMES[((midi % 12) + 12) % 12];
  const octave = Math.floor(midi / 12) - 1;
  return `${note}${octave}`;
}

function usesGain(type: number): boolean {
  return type === 5 || type === 6 || type === 7;
}

function usesOrder(type: number): boolean {
  return type === 1 || type === 2 || type === 3 || type === 4;
}

/** Exact RBJ biquad coefficients matching `crates/plugins-builtin/src/equalizer.rs`. */
function designBiquad(
  type: number,
  sr: number,
  freq: number,
  gainDb: number,
  q: number
): [number, number, number, number, number] {
  if (type === 0) return [1, 0, 0, 0, 0];
  const nyqRatio = clamp(freq / Math.max(1, sr), 0.00035, 0.485);
  const w0 = 2 * Math.PI * nyqRatio;
  const cosW = Math.cos(w0);
  const sinW = Math.sin(w0);
  const qc = clamp(q, 0.2, 12);
  const alpha = sinW / (2 * qc);

  let b0 = 1,
    b1 = 0,
    b2 = 0,
    a0 = 1,
    a1 = 0,
    a2 = 0;

  if (type === 1) {
    // Low Pass
    b0 = (1 - cosW) * 0.5;
    b1 = 1 - cosW;
    b2 = (1 - cosW) * 0.5;
    a0 = 1 + alpha;
    a1 = -2 * cosW;
    a2 = 1 - alpha;
  } else if (type === 3) {
    // High Pass
    b0 = (1 + cosW) * 0.5;
    b1 = -(1 + cosW);
    b2 = (1 + cosW) * 0.5;
    a0 = 1 + alpha;
    a1 = -2 * cosW;
    a2 = 1 - alpha;
  } else if (type === 2) {
    // Band Pass
    b0 = alpha;
    b1 = 0;
    b2 = -alpha;
    a0 = 1 + alpha;
    a1 = -2 * cosW;
    a2 = 1 - alpha;
  } else if (type === 4) {
    // Notch
    b0 = 1;
    b1 = -2 * cosW;
    b2 = 1;
    a0 = 1 + alpha;
    a1 = -2 * cosW;
    a2 = 1 - alpha;
  } else if (type === 6) {
    // Peaking
    if (Math.abs(gainDb) < 0.005) return [1, 0, 0, 0, 0];
    const A = Math.pow(10, gainDb / 40);
    b0 = 1 + alpha * A;
    b1 = -2 * cosW;
    b2 = 1 - alpha * A;
    a0 = 1 + alpha / A;
    a1 = -2 * cosW;
    a2 = 1 - alpha / A;
  } else if (type === 5) {
    // Low Shelf
    if (Math.abs(gainDb) < 0.005) return [1, 0, 0, 0, 0];
    const A = Math.pow(10, gainDb / 40);
    const twoSqrtAAlpha = 2 * Math.sqrt(A) * alpha;
    b0 = A * (A + 1 - (A - 1) * cosW + twoSqrtAAlpha);
    b1 = 2 * A * (A - 1 - (A + 1) * cosW);
    b2 = A * (A + 1 - (A - 1) * cosW - twoSqrtAAlpha);
    a0 = A + 1 + (A - 1) * cosW + twoSqrtAAlpha;
    a1 = -2 * (A - 1 + (A + 1) * cosW);
    a2 = A + 1 + (A - 1) * cosW - twoSqrtAAlpha;
  } else if (type === 7) {
    // High Shelf
    if (Math.abs(gainDb) < 0.005) return [1, 0, 0, 0, 0];
    const A = Math.pow(10, gainDb / 40);
    const twoSqrtAAlpha = 2 * Math.sqrt(A) * alpha;
    b0 = A * (A + 1 + (A - 1) * cosW + twoSqrtAAlpha);
    b1 = -2 * A * (A - 1 + (A + 1) * cosW);
    b2 = A * (A + 1 + (A - 1) * cosW - twoSqrtAAlpha);
    a0 = A + 1 - (A - 1) * cosW + twoSqrtAAlpha;
    a1 = 2 * (A - 1 - (A + 1) * cosW);
    a2 = A + 1 - (A - 1) * cosW - twoSqrtAAlpha;
  }

  const inv = Math.abs(a0) > 1e-12 ? 1 / a0 : 1;
  return [b0 * inv, b1 * inv, b2 * inv, a1 * inv, a2 * inv];
}

/** Exact magnitude response in dB at frequency `f` Hz for a single biquad stage. */
function biquadMagDb(
  coeffs: [number, number, number, number, number],
  f: number,
  sr: number,
  stages: number
): number {
  const [b0, b1, b2, a1, a2] = coeffs;
  const w = (2 * Math.PI * f) / Math.max(1, sr);
  const cos1 = Math.cos(w);
  const sin1 = Math.sin(w);
  const cos2 = Math.cos(2 * w);
  const sin2 = Math.sin(2 * w);

  const numRe = b0 + b1 * cos1 + b2 * cos2;
  const numIm = -(b1 * sin1 + b2 * sin2);
  const denRe = 1 + a1 * cos1 + a2 * cos2;
  const denIm = -(a1 * sin1 + a2 * sin2);

  const numSq = numRe * numRe + numIm * numIm;
  const denSq = Math.max(1e-18, denRe * denRe + denIm * denIm);
  const magDb = 10 * Math.log10(Math.max(1e-12, numSq / denSq));
  return magDb * stages;
}

/** Crisp inline SVG glyph for each filter type (FL Studio Parametric EQ 2 style). */
const FilterGlyph: React.FC<{ type: number; color: string }> = ({ type, color }) => {
  const stroke = type === 0 ? "#5f5f5f" : color;
  return (
    <svg width="20" height="12" viewBox="0 0 20 12" fill="none" aria-hidden="true">
      {type === 0 && (
        <path d="M5 3L15 9M15 3L5 9" stroke={stroke} strokeWidth="1.5" strokeLinecap="round" />
      )}
      {type === 1 && (
        <path d="M2 4H10C13 4 14.5 6.5 17 10.5" stroke={stroke} strokeWidth="1.6" strokeLinecap="round" />
      )}
      {type === 2 && (
        <path d="M2 10.5C5 10.5 7.5 2.5 10 2.5C12.5 2.5 15 10.5 18 10.5" stroke={stroke} strokeWidth="1.6" strokeLinecap="round" />
      )}
      {type === 3 && (
        <path d="M3 10.5C5.5 6.5 7 4 10 4H18" stroke={stroke} strokeWidth="1.6" strokeLinecap="round" />
      )}
      {type === 4 && (
        <path d="M2 4H6.5C8 4 9 10.5 10 10.5C11 10.5 12 4 13.5 4H18" stroke={stroke} strokeWidth="1.6" strokeLinecap="round" />
      )}
      {type === 5 && (
        <path d="M2 3.5H7.5C9.5 3.5 10.5 8.5 12.5 8.5H18" stroke={stroke} strokeWidth="1.6" strokeLinecap="round" />
      )}
      {type === 6 && (
        <path d="M2 8.5H5.5C7.5 8.5 8.5 3 10 3C11.5 3 12.5 8.5 14.5 8.5H18" stroke={stroke} strokeWidth="1.6" strokeLinecap="round" />
      )}
      {type === 7 && (
        <path d="M2 8.5H7.5C9.5 8.5 10.5 3.5 12.5 3.5H18" stroke={stroke} strokeWidth="1.6" strokeLinecap="round" />
      )}
    </svg>
  );
};

/** Compact vertical gain slider for each EQ band and Main Level. */
const VerticalGainSlider: React.FC<{
  value: number;
  min?: number;
  max?: number;
  color: string;
  disabled?: boolean;
  height?: number;
  onChange: (v: number) => void;
  onDoubleClick?: () => void;
}> = ({ value, min = MIN_DB, max = MAX_DB, color, disabled = false, height = 96, onChange, onDoubleClick }) => {
  const trackRef = useRef<HTMLDivElement>(null);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (disabled) return;
    e.preventDefault();
    e.stopPropagation();
    const el = trackRef.current;
    if (!el) return;
    el.setPointerCapture(e.pointerId);
    const startY = e.clientY;
    const startVal = value;
    const range = max - min;

    const onMove = (ev: PointerEvent) => {
      const dy = startY - ev.clientY;
      const scale = ev.shiftKey ? 0.25 : 1.0;
      const next = clamp(startVal + (dy / height) * range * scale, min, max);
      onChange(Math.round(next * 10) / 10);
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const norm = clamp((value - min) / (max - min), 0, 1);
  const zeroNorm = clamp((0 - min) / (max - min), 0, 1);
  const fillBottom = Math.min(norm, zeroNorm) * 100;
  const fillHeight = Math.abs(norm - zeroNorm) * 100;

  return (
    <div
      ref={trackRef}
      className={`deq-vslider ${disabled ? "disabled" : ""}`}
      style={{ height }}
      onPointerDown={handlePointerDown}
      onDoubleClick={(e) => {
        e.stopPropagation();
        if (!disabled) onDoubleClick?.();
      }}
      onWheel={(e) => {
        if (disabled) return;
        e.preventDefault();
        e.stopPropagation();
        const step = e.shiftKey ? 0.2 : 0.6;
        const next = clamp(value + (e.deltaY < 0 ? step : -step), min, max);
        onChange(Math.round(next * 10) / 10);
      }}
    >
      <div className="deq-vslider-rail">
        <div className="deq-vslider-zero" style={{ bottom: `${zeroNorm * 100}%` }} />
        {!disabled && (
          <div
            className="deq-vslider-fill"
            style={{
              bottom: `${fillBottom}%`,
              height: `${fillHeight}%`,
              background: color,
            }}
          />
        )}
      </div>
      <div
        className="deq-vslider-thumb"
        style={{
          bottom: `calc(${norm * 100}% - 5px)`,
          borderColor: disabled ? "#4e4e4e" : color,
        }}
      />
    </div>
  );
};

export const DepecheEqualizerWindow: React.FC<DepecheEqualizerWindowProps> = ({
  bus,
  slot,
  busLabel,
  fx,
  telemetryRef,
  onSetParam,
  onSetEnabled,
  onSetMix,
  onClose,
  onSetHint,
}) => {
  const [selectedBand, setSelectedBand] = useState(0);
  const [hoveredBand, setHoveredBand] = useState<number | null>(null);
  const [draggingBand, setDraggingBand] = useState<number | null>(null);
  const [spectrumMode, setSpectrumMode] = useState<"heat" | "bars" | "off">("heat");
  const [presetsOpen, setPresetsOpen] = useState(false);
  const [activePreset, setActivePreset] = useState("Default (Flat)");

  // Draggable floating window position
  const [pos, setPos] = useState<{ x: number; y: number }>(() => ({
    x: Math.max(24, Math.round((window.innerWidth - 880) / 2)),
    y: Math.max(44, Math.round((window.innerHeight - 480) / 2)),
  }));

  const canvasRef = useRef<HTMLCanvasElement>(null);
  const peakHoldRef = useRef<Float32Array>(new Float32Array(64));

  // Route engine spectrum analyzer to the bus this EQ is sitting on!
  useEffect(() => {
    void dawBridge.setSpectrumBus(bus);
    return () => {
      void dawBridge.setSpectrumBus(0);
    };
  }, [bus]);

  // Escape closes the EQ window.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (presetsOpen) setPresetsOpen(false);
        else onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, presetsOpen]);

  // Extract current parameter map
  const paramMap = useMemo(() => {
    const m = new Map<number, number>();
    for (const [id, val] of fx.param_values) m.set(id, val);
    return m;
  }, [fx.param_values]);

  const bands: BandValues[] = useMemo(
    () =>
      Array.from({ length: NUM_BANDS }, (_, i) => ({
        freq: paramMap.get(i * PARAMS_PER_BAND + 0) ?? DEFAULT_FREQS[i],
        gain: paramMap.get(i * PARAMS_PER_BAND + 1) ?? 0,
        q: paramMap.get(i * PARAMS_PER_BAND + 2) ?? DEFAULT_QS[i],
        type: Math.round(paramMap.get(i * PARAMS_PER_BAND + 3) ?? DEFAULT_TYPES[i]),
        order: Math.round(paramMap.get(i * PARAMS_PER_BAND + 4) ?? 0),
      })),
    [paramMap]
  );

  const mainLevel = paramMap.get(PARAM_MAIN_LEVEL) ?? 0;

  const setBandParam = useCallback(
    (bandIdx: number, field: 0 | 1 | 2 | 3 | 4, value: number) => {
      onSetParam(bus, slot, bandIdx * PARAMS_PER_BAND + field, value);
    },
    [bus, slot, onSetParam]
  );

  const applyPreset = (preset: EqPreset) => {
    setActivePreset(preset.name);
    setPresetsOpen(false);
    preset.bands.forEach((b, i) => {
      if (b.freq !== undefined) setBandParam(i, 0, b.freq);
      if (b.gain !== undefined) setBandParam(i, 1, b.gain);
      if (b.q !== undefined) setBandParam(i, 2, b.q);
      if (b.type !== undefined) setBandParam(i, 3, b.type);
      if (b.order !== undefined) setBandParam(i, 4, b.order);
    });
    if (preset.mainLevel !== undefined) {
      onSetParam(bus, slot, PARAM_MAIN_LEVEL, preset.mainLevel);
    }
    onSetHint(`Ghostnote Equalizer · Preset: ${preset.name}`);
  };

  // Keep latest bands/state in refs for smooth 60 FPS canvas animation
  const drawStateRef = useRef({
    bands,
    mainLevel,
    enabled: fx.enabled,
    selectedBand,
    hoveredBand,
    draggingBand,
    spectrumMode,
  });
  drawStateRef.current = {
    bands,
    mainLevel,
    enabled: fx.enabled,
    selectedBand,
    hoveredBand,
    draggingBand,
    spectrumMode,
  };

  // Layout constants inside the graph canvas
  const PAD_L = 34;
  const PAD_R = 12;
  const PAD_T = 20;
  const PAD_B = 22;

  // 60 FPS canvas loop: spectrum heatmap/bars + exact RBJ frequency curves + 7 colored band tokens
  useEffect(() => {
    let raf = 0;

    const render = () => {
      const canvas = canvasRef.current;
      if (canvas) {
        const dpr = window.devicePixelRatio || 1;
        const rect = canvas.getBoundingClientRect();
        const w = Math.max(200, Math.round(rect.width));
        const h = Math.max(140, Math.round(rect.height));
        if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
          canvas.width = Math.round(w * dpr);
          canvas.height = Math.round(h * dpr);
        }
        const ctx = canvas.getContext("2d");
        if (ctx) {
          ctx.save();
          ctx.scale(dpr, dpr);

          const st = drawStateRef.current;
          const t = telemetryRef.current;
          const sr = t.sample_rate || 44100;
          const gw = w - PAD_L - PAD_R;
          const gh = h - PAD_T - PAD_B;

          // 1. Background
          const bgGrad = ctx.createLinearGradient(0, 0, 0, h);
          bgGrad.addColorStop(0, "#141414");
          bgGrad.addColorStop(1, "#0c0c0c");
          ctx.fillStyle = bgGrad;
          ctx.fillRect(0, 0, w, h);

          // 2. Real-time spectrum (FL Parametric EQ 2 heatmap OR bars)
          const spec = t.spectrum;
          if (st.spectrumMode !== "off" && spec && spec.length > 0) {
            const n = spec.length;
            const holds = peakHoldRef.current;
            if (holds.length !== n) peakHoldRef.current = new Float32Array(n);
            const curHolds = peakHoldRef.current;

            if (st.spectrumMode === "heat") {
              // Iconic FL Parametric EQ 2 vertical thermal glow bands
              const colW = gw / n;
              for (let i = 0; i < n; i++) {
                const raw = clamp(spec[i] ?? 0, 0, 1);
                curHolds[i] = Math.max(raw, curHolds[i] * 0.965);
                const energy = raw;
                if (energy < 0.015 && curHolds[i] < 0.02) continue;

                const x = PAD_L + i * colW;
                const intensity = Math.pow(energy, 1.15);
                const grad = ctx.createLinearGradient(0, PAD_T + gh, 0, PAD_T);
                const alphaBase = intensity * 0.58;
                grad.addColorStop(0, `rgba(110, 56, 200, ${(alphaBase * 0.65).toFixed(3)})`);
                grad.addColorStop(0.45, `rgba(196, 72, 168, ${(alphaBase * 0.92).toFixed(3)})`);
                grad.addColorStop(0.78, `rgba(255, 134, 68, ${(alphaBase * 1.15).toFixed(3)})`);
                grad.addColorStop(1, `rgba(255, 224, 150, ${(Math.min(1, intensity * 0.9)).toFixed(3)})`);

                const barH = Math.max(2, intensity * gh);
                ctx.fillStyle = grad;
                ctx.fillRect(x, PAD_T + gh - barH, Math.ceil(colW) + 0.5, barH);

                // Subtle vertical thermal column halo (signature FL look)
                if (intensity > 0.12) {
                  ctx.fillStyle = `rgba(236, 118, 178, ${(intensity * 0.13).toFixed(3)})`;
                  ctx.fillRect(x, PAD_T, Math.ceil(colW) + 0.5, gh);
                }

                // Peak hold spark
                const py = PAD_T + gh - curHolds[i] * gh;
                ctx.fillStyle = `rgba(255, 210, 140, ${(curHolds[i] * 0.65).toFixed(3)})`;
                ctx.fillRect(x, py, Math.max(1.5, colW - 0.5), 1.5);
              }
            } else {
              // Smooth filled spectrum analyzer silhouette
              ctx.beginPath();
              ctx.moveTo(PAD_L, PAD_T + gh);
              for (let i = 0; i < n; i++) {
                const raw = clamp(spec[i] ?? 0, 0, 1);
                curHolds[i] = Math.max(raw, curHolds[i] * 0.96);
                const x = PAD_L + ((i + 0.5) / n) * gw;
                const y = PAD_T + gh - Math.pow(raw, 1.05) * gh;
                ctx.lineTo(x, y);
              }
              ctx.lineTo(PAD_L + gw, PAD_T + gh);
              ctx.closePath();
              const fillGrad = ctx.createLinearGradient(0, PAD_T, 0, PAD_T + gh);
              fillGrad.addColorStop(0, "rgba(154, 140, 236, 0.36)");
              fillGrad.addColorStop(1, "rgba(154, 140, 236, 0.04)");
              ctx.fillStyle = fillGrad;
              ctx.fill();

              ctx.beginPath();
              for (let i = 0; i < n; i++) {
                const x = PAD_L + ((i + 0.5) / n) * gw;
                const y = PAD_T + gh - Math.pow(curHolds[i], 1.05) * gh;
                if (i === 0) ctx.moveTo(x, y);
                else ctx.lineTo(x, y);
              }
              ctx.strokeStyle = "rgba(190, 180, 255, 0.38)";
              ctx.lineWidth = 1;
              ctx.stroke();
            }
          }

          // 3. Frequency zone headers & vertical grid lines
          ctx.font = "600 9px 'Inter', system-ui, sans-serif";
          ctx.textAlign = "center";
          ctx.textBaseline = "middle";
          for (const z of FREQ_ZONES) {
            const x0 = PAD_L + freqToNorm(z.from) * gw;
            const x1 = PAD_L + freqToNorm(z.to) * gw;
            ctx.fillStyle = "rgba(171, 171, 171, 0.45)";
            ctx.fillText(z.label, (x0 + x1) * 0.5, 10);
          }

          // Vertical frequency grid lines & bottom labels
          ctx.font = "500 9px 'JetBrains Mono', monospace";
          for (const hz of FREQ_TICKS) {
            const x = PAD_L + freqToNorm(hz) * gw;
            ctx.strokeStyle =
              hz === 100 || hz === 1000 || hz === 10000
                ? "rgba(255, 255, 255, 0.09)"
                : "rgba(255, 255, 255, 0.045)";
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.moveTo(Math.round(x) + 0.5, PAD_T);
            ctx.lineTo(Math.round(x) + 0.5, PAD_T + gh);
            ctx.stroke();

            ctx.fillStyle = "rgba(171, 171, 171, 0.58)";
            ctx.textAlign = hz === 20 ? "left" : hz === 20000 ? "right" : "center";
            ctx.fillText(hz >= 1000 ? `${hz / 1000}k` : `${hz}`, x, h - 10);
          }

          // Horizontal dB grid lines & left labels
          ctx.textAlign = "right";
          for (const db of DB_TICKS) {
            const y = dbToY(db, PAD_T, gh);
            ctx.strokeStyle =
              db === 0 ? "rgba(255, 255, 255, 0.16)" : "rgba(255, 255, 255, 0.05)";
            ctx.lineWidth = db === 0 ? 1.2 : 1;
            ctx.beginPath();
            ctx.moveTo(PAD_L, Math.round(y) + 0.5);
            ctx.lineTo(PAD_L + gw, Math.round(y) + 0.5);
            ctx.stroke();

            ctx.fillStyle = db === 0 ? "rgba(225, 225, 225, 0.78)" : "rgba(155, 155, 155, 0.52)";
            ctx.fillText(db > 0 ? `+${db}` : `${db}`, PAD_L - 6, y);
          }

          // Clip graph region for curves
          ctx.save();
          ctx.beginPath();
          ctx.rect(PAD_L, PAD_T, gw, gh);
          ctx.clip();

          // Precompute exact biquad coefficients for all 7 bands
          const bandCoeffs = st.bands.map((b) => ({
            coeffs: designBiquad(b.type, sr, b.freq, b.gain, b.q),
            stages: usesOrder(b.type) ? b.order + 1 : b.type === 0 ? 0 : 1,
            active: b.type !== 0,
          }));

          const samples = Math.min(360, Math.max(180, Math.round(gw / 2)));
          const totalY = new Float32Array(samples + 1);
          const zeroY = dbToY(0, PAD_T, gh);

          // 4. Individual band response curves (subtle fill for selected/hovered band)
          for (let bi = 0; bi < NUM_BANDS; bi++) {
            const b = st.bands[bi];
            const info = bandCoeffs[bi];
            if (!info.active) continue;
            const isFocus = st.selectedBand === bi || st.hoveredBand === bi || st.draggingBand === bi;
            const isFlat = usesGain(b.type) && Math.abs(b.gain) < 0.05;
            if (isFlat && !isFocus) continue;

            ctx.beginPath();
            for (let s = 0; s <= samples; s++) {
              const tNorm = s / samples;
              const f = normToFreq(tNorm);
              const db = biquadMagDb(info.coeffs, f, sr, info.stages);
              const x = PAD_L + tNorm * gw;
              const y = dbToY(db, PAD_T, gh);
              if (s === 0) ctx.moveTo(x, y);
              else ctx.lineTo(x, y);
            }
            ctx.strokeStyle = isFocus ? BAND_COLORS[bi] : `${BAND_COLORS[bi]}66`;
            ctx.lineWidth = isFocus ? 1.5 : 1;
            ctx.stroke();

            if (isFocus && !isFlat) {
              ctx.lineTo(PAD_L + gw, zeroY);
              ctx.lineTo(PAD_L, zeroY);
              ctx.closePath();
              ctx.fillStyle = `${BAND_COLORS[bi]}22`;
              ctx.fill();
            }
          }

          // 5. Composite master EQ curve
          for (let s = 0; s <= samples; s++) {
            const tNorm = s / samples;
            const f = normToFreq(tNorm);
            let sumDb = st.mainLevel;
            for (let bi = 0; bi < NUM_BANDS; bi++) {
              const info = bandCoeffs[bi];
              if (!info.active) continue;
              sumDb += biquadMagDb(info.coeffs, f, sr, info.stages);
            }
            totalY[s] = dbToY(sumDb, PAD_T, gh);
          }

          // Fill under composite curve relative to 0 dB
          ctx.beginPath();
          ctx.moveTo(PAD_L, zeroY);
          for (let s = 0; s <= samples; s++) {
            ctx.lineTo(PAD_L + (s / samples) * gw, totalY[s]);
          }
          ctx.lineTo(PAD_L + gw, zeroY);
          ctx.closePath();
          ctx.fillStyle = st.enabled ? "rgba(182, 168, 255, 0.11)" : "rgba(125, 125, 125, 0.06)";
          ctx.fill();

          // Glowing composite stroke
          ctx.beginPath();
          for (let s = 0; s <= samples; s++) {
            const x = PAD_L + (s / samples) * gw;
            if (s === 0) ctx.moveTo(x, totalY[s]);
            else ctx.lineTo(x, totalY[s]);
          }
          ctx.strokeStyle = st.enabled ? "#f1f1f1" : "rgba(160, 160, 160, 0.45)";
          ctx.lineWidth = 2.2;
          ctx.shadowColor = st.enabled ? "rgba(154, 140, 236, 0.65)" : "transparent";
          ctx.shadowBlur = st.enabled ? 8 : 0;
          ctx.stroke();
          ctx.shadowBlur = 0;

          ctx.restore(); // end graph clip

          // 6. Colored draggable Band Tokens (1..7)
          for (let bi = 0; bi < NUM_BANDS; bi++) {
            const b = st.bands[bi];
            const x = PAD_L + freqToNorm(b.freq) * gw;
            const yDb = usesGain(b.type) ? b.gain : 0;
            const y = dbToY(yDb, PAD_T, gh);
            const isSelected = st.selectedBand === bi;
            const isHover = st.hoveredBand === bi || st.draggingBand === bi;
            const isOff = b.type === 0;
            const color = BAND_COLORS[bi];
            const r = isHover ? 11.5 : isSelected ? 10.5 : 9.2;

            // Crosshair guide when dragging/hovering
            if (isHover && !isOff) {
              ctx.strokeStyle = `${color}55`;
              ctx.lineWidth = 1;
              ctx.setLineDash([3, 3]);
              ctx.beginPath();
              ctx.moveTo(x, PAD_T);
              ctx.lineTo(x, PAD_T + gh);
              ctx.moveTo(PAD_L, y);
              ctx.lineTo(PAD_L + gw, y);
              ctx.stroke();
              ctx.setLineDash([]);
            }

            // Outer selection ring
            if (isSelected || isHover) {
              ctx.beginPath();
              ctx.arc(x, y, r + 3.5, 0, Math.PI * 2);
              ctx.strokeStyle = isOff ? "rgba(167,167,167,0.45)" : `${color}aa`;
              ctx.lineWidth = 1.6;
              ctx.stroke();
            }

            // Token disc
            ctx.beginPath();
            ctx.arc(x, y, r, 0, Math.PI * 2);
            ctx.fillStyle = isOff ? "#292929" : color;
            ctx.fill();
            ctx.strokeStyle = isOff ? "#636363" : "#141414";
            ctx.lineWidth = 1.6;
            ctx.stroke();

            // Band number
            ctx.fillStyle = isOff ? "#919191" : "#0f0f0f";
            ctx.font = "700 10px 'Inter', system-ui, sans-serif";
            ctx.textAlign = "center";
            ctx.textBaseline = "middle";
            ctx.fillText(String(bi + 1), x, y + 0.5);
          }

          // 7. Live floating readout badge while dragging or hovering a band
          const focusIdx = st.draggingBand ?? st.hoveredBand;
          if (focusIdx !== null) {
            const b = st.bands[focusIdx];
            const bx = PAD_L + freqToNorm(b.freq) * gw;
            const by = dbToY(usesGain(b.type) ? b.gain : 0, PAD_T, gh);
            const typeName = BAND_TYPE_LABELS[b.type]?.short ?? "PK";
            const label = `${focusIdx + 1} · ${formatFreq(b.freq)} Hz (${freqToNote(b.freq)}) · ${
              usesGain(b.type) ? `${b.gain >= 0 ? "+" : ""}${b.gain.toFixed(1)} dB` : typeName
            } · Q ${b.q.toFixed(2)}`;
            ctx.font = "600 10px 'JetBrains Mono', monospace";
            const tw = ctx.measureText(label).width + 14;
            const th = 20;
            const tx = clamp(bx - tw * 0.5, PAD_L + 4, PAD_L + gw - tw - 4);
            const ty = by > PAD_T + 34 ? by - 32 : by + 18;

            ctx.fillStyle = "rgba(21, 21, 21, 0.94)";
            ctx.strokeStyle = BAND_COLORS[focusIdx];
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.roundRect(tx, ty, tw, th, 4);
            ctx.fill();
            ctx.stroke();

            ctx.fillStyle = "#f6f6f6";
            ctx.textAlign = "left";
            ctx.textBaseline = "middle";
            ctx.fillText(label, tx + 7, ty + th * 0.5 + 0.5);
          }

          // Border around plot area
          ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
          ctx.lineWidth = 1;
          ctx.strokeRect(PAD_L + 0.5, PAD_T + 0.5, gw - 1, gh - 1);

          ctx.restore();
        }
      }
      raf = requestAnimationFrame(render);
    };

    raf = requestAnimationFrame(render);
    return () => cancelAnimationFrame(raf);
  }, [telemetryRef]);

  // Hit-test band tokens on graph canvas
  const hitTestBand = (clientX: number, clientY: number): number | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const x = clientX - rect.left;
    const y = clientY - rect.top;
    const gw = rect.width - PAD_L - PAD_R;
    const gh = rect.height - PAD_T - PAD_B;
    let best: number | null = null;
    let bestDist = 18;
    for (let bi = 0; bi < NUM_BANDS; bi++) {
      const b = bands[bi];
      const bx = PAD_L + freqToNorm(b.freq) * gw;
      const by = dbToY(usesGain(b.type) ? b.gain : 0, PAD_T, gh);
      const d = Math.hypot(x - bx, y - by);
      if (d < bestDist) {
        bestDist = d;
        best = bi;
      }
    }
    return best;
  };

  const handleCanvasPointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button === 2) {
      // Right-click a token to cycle filter type
      const hit = hitTestBand(e.clientX, e.clientY);
      if (hit !== null) {
        e.preventDefault();
        setSelectedBand(hit);
        const nextType = (bands[hit].type + 1) % BAND_TYPE_LABELS.length;
        setBandParam(hit, 3, nextType);
        onSetHint(`Band ${hit + 1} type → ${BAND_TYPE_LABELS[nextType].name}`);
      }
      return;
    }
    if (e.button !== 0) return;

    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const gw = rect.width - PAD_L - PAD_R;
    const gh = rect.height - PAD_T - PAD_B;

    let hit = hitTestBand(e.clientX, e.clientY);
    if (hit === null) {
      // Clicking empty graph selects the nearest band horizontally and moves it there
      const x = e.clientX - rect.left;
      const y = e.clientY - rect.top;
      if (x < PAD_L || x > PAD_L + gw || y < PAD_T || y > PAD_T + gh) return;
      let nearest = 0;
      let nearestDx = Infinity;
      for (let bi = 0; bi < NUM_BANDS; bi++) {
        const bx = PAD_L + freqToNorm(bands[bi].freq) * gw;
        const dx = Math.abs(x - bx);
        if (dx < nearestDx) {
          nearestDx = dx;
          nearest = bi;
        }
      }
      hit = nearest;
    }

    setSelectedBand(hit);
    setDraggingBand(hit);
    const bandIdx = hit;
    const startX = e.clientX;
    const startY = e.clientY;
    const startNormX = freqToNorm(bands[bandIdx].freq);
    const startGain = bands[bandIdx].gain;
    const bandType = bands[bandIdx].type;

    // If band was Off, auto-enable as Peaking on drag
    if (bandType === 0) {
      setBandParam(bandIdx, 3, 6);
    }

    canvas.setPointerCapture(e.pointerId);

    const onMove = (ev: PointerEvent) => {
      const fine = ev.shiftKey ? 0.25 : 1.0;
      let nextFreq: number;
      let nextGain: number;
      if (ev.shiftKey) {
        const dx = (ev.clientX - startX) * fine;
        const dy = (ev.clientY - startY) * fine;
        nextFreq = normToFreq(startNormX + dx / gw);
        nextGain = clamp(startGain - (dy / gh) * (MAX_DB - MIN_DB), MIN_DB, MAX_DB);
      } else {
        const rx = clamp((ev.clientX - rect.left - PAD_L) / gw, 0, 1);
        nextFreq = normToFreq(rx);
        nextGain = yToDb(ev.clientY - rect.top, PAD_T, gh);
      }
      setBandParam(bandIdx, 0, Math.round(nextFreq * 10) / 10);
      if (usesGain(bandType === 0 ? 6 : bandType)) {
        setBandParam(bandIdx, 1, Math.round(nextGain * 10) / 10);
      }
    };

    const onUp = () => {
      setDraggingBand(null);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const handleCanvasDoubleClick = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const hit = hitTestBand(e.clientX, e.clientY);
    if (hit !== null) {
      setBandParam(hit, 1, 0);
      onSetHint(`Band ${hit + 1} gain reset to 0.0 dB`);
    }
  };

  const handleCanvasWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    const target = hitTestBand(e.clientX, e.clientY) ?? selectedBand;
    setSelectedBand(target);
    const curQ = bands[target].q;
    const factor = e.shiftKey ? 1.04 : 1.14;
    const nextQ = clamp(e.deltaY < 0 ? curQ * factor : curQ / factor, 0.2, 12.0);
    setBandParam(target, 2, Math.round(nextQ * 100) / 100);
    onSetHint(`Band ${target + 1} Q: ${nextQ.toFixed(2)}`);
  };

  // Drag window by header
  const handleWindowDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if ((e.target as HTMLElement).closest("button")) return;
    e.preventDefault();
    const startX = e.clientX;
    const startY = e.clientY;
    const origX = pos.x;
    const origY = pos.y;
    const onMove = (ev: PointerEvent) => {
      setPos({
        x: clamp(origX + (ev.clientX - startX), 8, Math.max(8, window.innerWidth - 260)),
        y: clamp(origY + (ev.clientY - startY), 32, Math.max(32, window.innerHeight - 120)),
      });
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const curBand = bands[selectedBand];

  return (
    <div
      className="deq-window"
      style={{ left: pos.x, top: pos.y }}
      onPointerDown={(e) => e.stopPropagation()}
    >
      {/* Titlebar (FL Wrapper + Plugin Bar) */}
      <div className="deq-titlebar" onPointerDown={handleWindowDrag}>
        <div className="deq-brand">
          <span className="deq-logo-dot" />
          <span className="deq-title">GHOSTNOTE EQUALIZER</span>
          <span className="deq-bus-pill">
            {busLabel} · Slot {slot + 1}
          </span>
        </div>

        <div className="deq-header-controls">
          {/* Presets dropdown */}
          <div className="deq-preset-wrap">
            <button
              className="deq-hdr-btn deq-preset-btn"
              onClick={() => setPresetsOpen((o) => !o)}
              title="Load equalizer preset"
            >
              <span>{activePreset}</span>
              <ChevronDown size={11} />
            </button>
            {presetsOpen && (
              <div className="context-menu deq-preset-menu" onPointerDown={(e) => e.stopPropagation()}>
                {EQ_PRESETS.map((p) => (
                  <button
                    key={p.name}
                    className={activePreset === p.name ? "active" : ""}
                    onClick={() => applyPreset(p)}
                  >
                    <span>{p.name}</span>
                  </button>
                ))}
              </div>
            )}
          </div>

          <button
            className={`deq-hdr-btn ${spectrumMode !== "off" ? "on" : ""}`}
            onClick={() =>
              setSpectrumMode((m) => (m === "heat" ? "bars" : m === "bars" ? "off" : "heat"))
            }
            title="Cycle real-time spectrum display (Heatmap / Bars / Off)"
          >
            <Waves size={11} />
            <span>{spectrumMode === "heat" ? "HEAT" : spectrumMode === "bars" ? "SPEC" : "OFF"}</span>
          </button>

          <button
            className="deq-hdr-btn"
            onClick={() => applyPreset(EQ_PRESETS[0])}
            title="Reset all bands flat"
          >
            <RotateCcw size={11} />
            <span>Flat</span>
          </button>

          <div className="deq-amount" title="How much of the equalizer is heard. 0% is the untouched signal.">
            <Knob
              value={fx.mix ?? 1}
              min={0}
              max={1}
              defaultValue={1}
              size={20}
              onChange={(v) => onSetMix(bus, slot, v)}
              onHint={(h) => onSetHint(h || `Ghostnote Equalizer · amount: ${Math.round((fx.mix ?? 1) * 100)}%`)}
            />
            <span className="readout">{padReadout(`${Math.round((fx.mix ?? 1) * 100)}%`, 4)}</span>
          </div>

          <button
            className={`deq-hdr-btn deq-power ${fx.enabled ? "on" : "off"}`}
            onClick={() => onSetEnabled(bus, slot, !fx.enabled)}
            title={fx.enabled ? "Bypass Ghostnote Equalizer" : "Enable Ghostnote Equalizer"}
          >
            <Power size={11} />
          </button>

          <button className="deq-hdr-btn deq-close" onClick={onClose} title="Close (Esc)">
            <X size={13} />
          </button>
        </div>
      </div>

      {/* Main Studio Body: Main Level + Graph + 7 Band Strips */}
      <div className="deq-body">
        {/* Left: Main Level fader */}
        <div className="deq-main-col">
          <span className="deq-col-head">MAIN</span>
          <VerticalGainSlider
            value={mainLevel}
            color="#a79af2"
            height={176}
            onChange={(v) => onSetParam(bus, slot, PARAM_MAIN_LEVEL, v)}
            onDoubleClick={() => onSetParam(bus, slot, PARAM_MAIN_LEVEL, 0)}
          />
          <span className="deq-col-val readout">
            {padReadout(mainLevel > 0 ? `+${mainLevel.toFixed(1)}` : mainLevel.toFixed(1), 5)}
          </span>
          <span className="deq-col-unit">dB</span>
        </div>

        {/* Center: Interactive 20 Hz - 20 kHz Graph + Heatmap */}
        <div className="deq-graph-wrap">
          <canvas
            ref={canvasRef}
            className="deq-canvas"
            onPointerDown={handleCanvasPointerDown}
            onPointerMove={(e) => {
              if (draggingBand !== null) return;
              setHoveredBand(hitTestBand(e.clientX, e.clientY));
            }}
            onPointerLeave={() => {
              if (draggingBand === null) setHoveredBand(null);
            }}
            onDoubleClick={handleCanvasDoubleClick}
            onWheel={handleCanvasWheel}
            onContextMenu={(e) => e.preventDefault()}
          />
        </div>

        {/* Right: 7 FL-style Colored Band Columns (Type, Order, Gain Slider, FREQ & BW Knobs) */}
        <div className="deq-bands-bank">
          {bands.map((b, i) => {
            const color = BAND_COLORS[i];
            const isSel = selectedBand === i;
            const isOff = b.type === 0;
            const typeInfo = BAND_TYPE_LABELS[b.type] ?? BAND_TYPE_LABELS[6];
            const gainActive = usesGain(b.type);
            const orderActive = usesOrder(b.type);

            return (
              <div
                key={i}
                className={`deq-band-col ${isSel ? "selected" : ""} ${isOff ? "off" : ""}`}
                onPointerDown={() => setSelectedBand(i)}
              >
                {/* Band Number Badge */}
                <div
                  className="deq-band-badge"
                  style={{
                    background: isOff ? "#2d2d2d" : color,
                    color: isOff ? "#848484" : "#0f0f0f",
                  }}
                >
                  {i + 1}
                </div>

                {/* Filter Type Selector Button */}
                <button
                  className="deq-type-btn"
                  title={`${typeInfo.name} — click or scroll to switch filter shape`}
                  onClick={(e) => {
                    e.stopPropagation();
                    const next = (b.type + 1) % BAND_TYPE_LABELS.length;
                    setBandParam(i, 3, next);
                    onSetHint(`Band ${i + 1}: ${BAND_TYPE_LABELS[next].name}`);
                  }}
                  onWheel={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    const dir = e.deltaY < 0 ? 1 : -1;
                    const next = (b.type + dir + BAND_TYPE_LABELS.length) % BAND_TYPE_LABELS.length;
                    setBandParam(i, 3, next);
                  }}
                >
                  <FilterGlyph type={b.type} color={color} />
                  <span>{typeInfo.short}</span>
                </button>

                {/* Order / Steepness Toggle (12 / 24 / 36 / 48 dB/oct) */}
                <button
                  className={`deq-order-btn ${orderActive ? "active" : ""}`}
                  disabled={!orderActive}
                  title={
                    orderActive
                      ? `Filter slope: ${ORDER_LABELS[b.order]} dB/oct (click to cycle)`
                      : "Slope applies to LP / HP / BP / Notch"
                  }
                  onClick={(e) => {
                    e.stopPropagation();
                    const next = (b.order + 1) % ORDER_LABELS.length;
                    setBandParam(i, 4, next);
                    onSetHint(`Band ${i + 1} slope: ${ORDER_LABELS[next]} dB/oct`);
                  }}
                >
                  {orderActive ? `${ORDER_LABELS[b.order]}dB` : "—"}
                </button>

                {/* Vertical Band Gain Slider */}
                <VerticalGainSlider
                  value={b.gain}
                  color={color}
                  disabled={!gainActive}
                  height={94}
                  onChange={(v) => setBandParam(i, 1, v)}
                  onDoubleClick={() => setBandParam(i, 1, 0)}
                />

                <span className="deq-band-db">
                  {gainActive ? `${b.gain > 0 ? "+" : ""}${b.gain.toFixed(1)}` : typeInfo.short}
                </span>

                {/* FREQ Knob (logarithmic) */}
                <div className="deq-knob-slot">
                  <Knob
                    value={freqToNorm(b.freq)}
                    min={0}
                    max={1}
                    defaultValue={freqToNorm(DEFAULT_FREQS[i])}
                    size={22}
                    accent={isOff ? "#6f6f6f" : color}
                    onChange={(norm) => setBandParam(i, 0, Math.round(normToFreq(norm) * 10) / 10)}
                    onHint={(h) => onSetHint(h || `Band ${i + 1} Freq: ${formatFreq(b.freq)} Hz`)}
                  />
                  <span className="deq-knob-lbl readout">{padReadout(formatFreq(b.freq), 5)}</span>
                </div>

                {/* BW / Q Knob */}
                <div className="deq-knob-slot">
                  <Knob
                    value={Math.log(b.q / 0.2) / Math.log(12 / 0.2)}
                    min={0}
                    max={1}
                    defaultValue={Math.log(DEFAULT_QS[i] / 0.2) / Math.log(12 / 0.2)}
                    size={20}
                    accent={isOff ? "#6f6f6f" : color}
                    onChange={(norm) => {
                      const nextQ = 0.2 * Math.pow(12 / 0.2, clamp(norm, 0, 1));
                      setBandParam(i, 2, Math.round(nextQ * 100) / 100);
                    }}
                    onHint={(h) => onSetHint(h || `Band ${i + 1} Q: ${b.q.toFixed(2)}`)}
                  />
                  <span className="deq-knob-lbl">Q {b.q.toFixed(1)}</span>
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {/* Bottom Selected Band Readout & Shortcut Bar */}
      <div className="deq-footer">
        <div className="deq-footer-band">
          <span
            className="deq-footer-dot"
            style={{ background: BAND_COLORS[selectedBand] }}
          />
          <strong>Band {selectedBand + 1}</strong>
          <span>{BAND_TYPE_LABELS[curBand.type]?.name}</span>
          <span className="deq-footer-sep">·</span>
          <span className="readout" style={{ minWidth: "17ch" }}>
            {padReadout(formatFreq(curBand.freq), 5)} Hz ({freqToNote(curBand.freq)})
          </span>
          {usesGain(curBand.type) && (
            <>
              <span className="deq-footer-sep">·</span>
              <span className="readout">
                {padReadout(`${curBand.gain >= 0 ? "+" : ""}${curBand.gain.toFixed(1)}`, 5)} dB
              </span>
            </>
          )}
          <span className="deq-footer-sep">·</span>
          <span className="readout">Q {padReadout(curBand.q.toFixed(2), 5)}</span>
          {usesOrder(curBand.type) && (
            <>
              <span className="deq-footer-sep">·</span>
              <span>{ORDER_LABELS[curBand.order]} dB/oct</span>
            </>
          )}
        </div>
        <div className="deq-footer-tip">
          Drag token: Freq/Gain · Wheel: Q · Shift: Fine · Right-click: Shape · Double-click: Reset
        </div>
      </div>
    </div>
  );
};
