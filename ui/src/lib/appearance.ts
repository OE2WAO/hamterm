// Darstellung: wendet die Einstellungen als CSS-Variablen auf <html> an,
// damit Änderungen sofort wirken. Leere Werte fallen auf das Farbschema zurück.
import type { UiSettings } from "./api";
import { normalizeTheme } from "./stores";

/**
 * Akzentfarben wie im Mockup. `value` ist leer (Bernstein = Vorgabe des
 * Farbschemas) oder "hell,dunkel"; eine einzelne Farbe gilt für beide Schemata.
 */
export const ACCENTS: { id: string; label: string; value: string }[] = [
  { id: "amber", label: "acc_amber", value: "" },
  { id: "teal", label: "acc_teal", value: "#0b7a86,#3fc1cf" },
  { id: "red", label: "acc_red", value: "#c0392f,#f07068" },
  { id: "violet", label: "acc_violet", value: "#6a4bd0,#a58cff" },
  { id: "green", label: "acc_green", value: "#2f7a4a,#5cc486" },
];

/** Anpassbare Farben: Schlüssel in `ui.colors` = Name der CSS-Variable ohne "--". */
export const TERMINAL_COLORS = ["t-own", "t-peer", "t-sys", "enc"] as const;
export const MONITOR_COLORS = ["c-info", "c-ui", "c-status", "c-dbg"] as const;
/** Karte in APRS: Beschriftung der Stationen (der Schein darum folgt hell/dunkel passend). */
export const MAP_COLORS = ["m-label"] as const;
export const ALL_COLORS: readonly string[] = [...TERMINAL_COLORS, ...MONITOR_COLORS, ...MAP_COLORS];

export const SIZE_MIN = 10;
export const SIZE_MAX = 18;
/** Grundgröße: bei ihr sind Terminal, Info-Spalte und Monitor unskaliert. */
export const SIZE_BASE = 14;

/**
 * Faktoren zur Schriftgröße: `zoom` skaliert Terminal, Info-Spalte und Monitor
 * als Ganzes, `keep` hält Knöpfe beim Verkleinern auf ihrer normalen Größe
 * (gut sicht- und klickbar), beim Vergrößern wachsen sie mit.
 */
export function uiScale(size: number): { zoom: number; keep: number } {
  const z = size / SIZE_BASE;
  const r = (x: number) => Math.round(x * 10000) / 10000;
  return { zoom: r(z), keep: r(Math.max(1, 1 / z)) };
}

/** Schriften: gespeichert wird der Name; "system" und "sans" sind Sammelnamen. */
export const FONTS: { value: string; label: string }[] = [
  { value: "IBM Plex Mono", label: "font_plex" },
  { value: "Cascadia Mono", label: "font_cascadia" },
  { value: "system", label: "font_system" },
  { value: "sans", label: "font_sans" },
];

export const DENSITIES = ["compact", "normal", "airy"] as const;

const HEX = /^#[0-9a-f]{6}$/i;

/**
 * Farb-Emoji-Schriften, vor den Sammelnamen (monospace, sans-serif): unter Linux nähme
 * WebKit sonst die einfarbigen Teil-Emojis aus DejaVu und zeigte für den Rest Kästchen.
 */
export const EMOJI_FONTS = '"Noto Color Emoji", "Segoe UI Emoji", "Apple Color Emoji"';

export function fontStack(font: string): string | null {
  if (!font) return null;
  if (font === "system") return `ui-monospace, Consolas, ${EMOJI_FONTS}, monospace`;
  if (font === "sans") return `"IBM Plex Sans", "Segoe UI", ${EMOJI_FONTS}, system-ui, sans-serif`;
  return `"${font.replace(/["\\]/g, "")}", Consolas, ${EMOJI_FONTS}, ui-monospace, monospace`;
}

/** Lesbare Schriftfarbe auf einer Akzentfläche (hell oder dunkel). */
export function inkFor(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  const lin = (c: number) => {
    const v = c / 255;
    return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  };
  const l = 0.2126 * lin((n >> 16) & 255) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
  return l > 0.35 ? "#1b1306" : "#ffffff";
}

function setOrClear(style: CSSStyleDeclaration, name: string, value: string | null): void {
  if (value) style.setProperty(name, value);
  else style.removeProperty(name);
}

export function applyAppearance(root: HTMLElement, ui: UiSettings): void {
  const theme = normalizeTheme(ui.theme);
  if (theme === "system") delete root.dataset.theme;
  else root.dataset.theme = theme;

  const st = root.style;
  // Akzent: Paar "hell,dunkel" (Vorgabe) oder eine Farbe für beide Schemata.
  const teile = (ui.accent ?? "").split(",").map((x) => x.trim());
  const paar = teile.length === 2 && HEX.test(teile[0]) && HEX.test(teile[1]);
  const einzeln = teile.length === 1 && HEX.test(teile[0]);
  setOrClear(st, "--accent-light", paar ? teile[0] : null);
  setOrClear(st, "--accent-dark", paar ? teile[1] : null);
  setOrClear(st, "--accent", einzeln ? teile[0] : null);
  setOrClear(st, "--accent-ink", einzeln ? inkFor(teile[0]) : null);

  for (const k of ALL_COLORS) {
    const v = ui.colors?.[k];
    setOrClear(st, `--${k}`, v && HEX.test(v) ? v : null);
  }
  const lbl = ui.colors?.["m-label"];
  setOrClear(st, "--m-label-halo", lbl && HEX.test(lbl) ? (inkFor(lbl) === "#ffffff" ? "#ffffff" : "#111827") : null);

  setOrClear(st, "--font-term", fontStack(ui.font));
  const size = Math.min(SIZE_MAX, Math.max(SIZE_MIN, Math.round(ui.size) || 14));
  st.setProperty("--term-size", `${size}px`);
  const { zoom, keep } = uiScale(size);
  st.setProperty("--ui-zoom", String(zoom));
  st.setProperty("--ui-keep", String(keep));
  if (ui.density === "compact" || ui.density === "airy") root.dataset.density = ui.density;
  else delete root.dataset.density;
}
