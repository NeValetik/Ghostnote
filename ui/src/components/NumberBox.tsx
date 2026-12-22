import React from "react";

interface Props {
  label: string;
  value: number;
  min: number;
  max: number;
  unit?: string;
  disabled?: boolean;
  onCommit: (v: number) => void;
}

/** A number to type, taken over on Enter or when leaving the box. */
export const NumberBox: React.FC<Props> = ({ label, value, min, max, unit, disabled, onCommit }) => (
  <span className="set-number">
    <input
      type="number"
      aria-label={label}
      key={value}
      defaultValue={Math.round(value * 100) / 100}
      min={min}
      max={max}
      step="any"
      disabled={disabled}
      onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
      onBlur={(e) => {
        const n = e.target.valueAsNumber;
        const clean = Number.isFinite(n) ? Math.max(min, Math.min(max, n)) : value;
        e.target.value = String(Math.round(clean * 100) / 100);
        if (Math.abs(clean - value) > 0.005) onCommit(clean);
      }}
    />
    {unit}
  </span>
);
