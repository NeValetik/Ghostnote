import React from "react";

interface PluginIconProps {
  name: string;
  /** "vst3" / "vst2" get a tiny format dot in the corner. */
  format?: string;
  size?: number;
}

/** Two-letter monogram: "Dexed" → "Dx", "Surge XT" → "SX", "JC303" → "JC". */
export function monogram(name: string): string {
  const words = name
    .replace(/[^A-Za-z0-9 ]+/g, " ")
    .split(/\s+/)
    .filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length >= 2) return (words[0][0] + words[1][0]).toUpperCase();
  const w = words[0];
  // Keep a second capital or digit when the name has one (JC303, OBXd), else the next consonant.
  const second = w.slice(1).match(/[A-Z0-9]/)?.[0] ?? w.slice(1).match(/[bcdfghjklmnpqrstvwxyz]/i)?.[0] ?? w[1] ?? "";
  return w[0].toUpperCase() + second;
}

/** A stable hue per plugin name, so each plugin keeps its colour everywhere. */
function hueOf(name: string): number {
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) >>> 0;
  return h % 360;
}

/** A small tinted tile with the plugin's monogram. Muted so it sits in the dark theme. */
export const PluginIcon: React.FC<PluginIconProps> = ({ name, format, size = 18 }) => {
  const hue = hueOf(name.toLowerCase());
  return (
    <span
      className="plugin-icon"
      aria-hidden
      style={
        {
          width: size,
          height: size,
          fontSize: Math.round(size * 0.47),
          "--pi-hue": hue,
        } as React.CSSProperties
      }
    >
      {monogram(name)}
      {format && <span className={`plugin-icon-fmt ${format}`} />}
    </span>
  );
};
