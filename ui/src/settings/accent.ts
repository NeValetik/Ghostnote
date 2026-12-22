import { getSetting } from "./settings";

/** Each accent: its colour, and the lighter one for text and highlights. As "r, g, b". */
const ACCENTS: Record<string, [string, string]> = {
  violet: ["154, 140, 236", "184, 174, 245"],
  blue: ["104, 158, 232", "152, 192, 245"],
  teal: ["78, 178, 170", "132, 210, 203"],
  green: ["122, 182, 116", "166, 212, 160"],
  amber: ["214, 164, 84", "236, 198, 134"],
  rose: ["222, 126, 160", "242, 170, 194"],
};

const chosen = () => ACCENTS[getSetting("appearance.accent")] ?? ACCENTS.violet;

/** The accent for drawing on a canvas, where CSS variables don't work. */
export const accent = (alpha = 1) => `rgba(${chosen()[0]}, ${alpha})`;
export const accentHi = (alpha = 1) => `rgba(${chosen()[1]}, ${alpha})`;
const numbers = (rgb: string) => rgb.split(",").map(Number) as [number, number, number];
export const accentRgb = () => numbers(chosen()[0]);
export const accentHiRgb = () => numbers(chosen()[1]);
export const accentSwatch = (id: string) => `rgb(${(ACCENTS[id] ?? ACCENTS.violet)[0]})`;

/** Puts the accent where the style sheets read it. */
export function applyAccent() {
  const [base, hi] = chosen();
  document.documentElement.style.setProperty("--accent-rgb", base);
  document.documentElement.style.setProperty("--accent-hi-rgb", hi);
}
