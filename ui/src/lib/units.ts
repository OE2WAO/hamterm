// Einheiten der Anzeige (Optionen › Sprache): Entfernung, Temperatur, Koordinaten.
// Gerechnet wird immer metrisch; umgerechnet wird nur beim Anzeigen.
import { derived } from "svelte/store";
import type { UiSettings } from "./api";
import { settings } from "./stores";

export type DistUnit = "metric" | "imperial";
export type TempUnit = "c" | "f";
/** Grad/Minuten, Dezimalgrad, Grad/Minuten/Sekunden, Locator. */
export type CoordFormat = "dm" | "dd" | "dms" | "loc";

export interface Units {
  dist: DistUnit;
  temp: TempUnit;
  coord: CoordFormat;
}

export const DEFAULT_UNITS: Units = { dist: "metric", temp: "c", coord: "dd" };

/** Einheiten aus den Einstellungen; Unbekanntes gilt als Vorgabe. */
export function unitsOf(ui: Partial<UiSettings> | null | undefined): Units {
  return {
    dist: ui?.dist_unit === "imperial" ? "imperial" : "metric",
    temp: ui?.temp_unit === "f" ? "f" : "c",
    coord: ui?.coord_format === "dm" || ui?.coord_format === "dms" || ui?.coord_format === "loc" ? ui.coord_format : "dd",
  };
}

export const units = derived(settings, (s) => unitsOf(s?.ui));

const KM_MI = 0.621371;
const M_FT = 3.28084;

function zahl(v: number, lang: string, digits: number): string {
  return new Intl.NumberFormat(lang === "en" ? "en-US" : lang, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(v);
}

/**
 * Entfernung: km bzw. Meilen, unter 10 mit einer Nachkommastelle (`genau`: immer eine);
 * `fein`: unter 1 km in Metern bzw. unter 0,1 Meilen in Fuß.
 */
export function fmtDist(km: number, lang: string, u: DistUnit, opt: { genau?: boolean; fein?: boolean } = {}): string {
  if (u === "imperial") {
    const mi = km * KM_MI;
    if (opt.fein && mi < 0.1) return `${Math.round(km * 1000 * M_FT)} ft`;
    return `${zahl(mi, lang, opt.genau || mi < 10 ? 1 : 0)} mi`;
  }
  if (opt.fein && km < 1) return `${Math.round(km * 1000)} m`;
  return `${zahl(km, lang, opt.genau || km < 10 ? 1 : 0)} km`;
}

/** Höhe in Metern bzw. Fuß, ganzzahlig. */
export function fmtHeight(m: number, u: DistUnit): string {
  return u === "imperial" ? `${Math.round(m * M_FT)} ft` : `${Math.round(m)} m`;
}

/** Höhe aus Metern in der gewählten Einheit (ungerundet). */
export function heightValue(m: number, u: DistUnit): number {
  return u === "imperial" ? m * M_FT : m;
}

export function heightUnitText(u: DistUnit): string {
  return u === "imperial" ? "ft" : "m";
}

/** Temperatur aus °C in der gewählten Einheit (ungerundet). */
export function tempValue(c: number, u: TempUnit): number {
  return u === "f" ? (c * 9) / 5 + 32 : c;
}

export function tempUnitText(u: TempUnit): string {
  return u === "f" ? "°F" : "°C";
}

/** Geschwindigkeit aus km/h: km/h bzw. mph. */
export function speedValue(kmh: number, u: DistUnit): number {
  return u === "imperial" ? kmh * KM_MI : kmh;
}

export function speedUnitText(u: DistUnit): string {
  return u === "imperial" ? "mph" : "km/h";
}

/** Maidenhead-Locator einer Position (6 Zeichen, z. B. JN67MW). */
export function toLocator(p: { lat: number; lon: number }): string {
  const lon = Math.min(179.99999, Math.max(-180, p.lon)) + 180;
  const lat = Math.min(89.99999, Math.max(-90, p.lat)) + 90;
  const A = "A".charCodeAt(0);
  const f = (n: number) => String.fromCharCode(A + n);
  return (
    f(Math.floor(lon / 20)) +
    f(Math.floor(lat / 10)) +
    String(Math.floor((lon % 20) / 2)) +
    String(Math.floor(lat % 10)) +
    f(Math.floor(((lon % 2) * 60) / 5)) +
    f(Math.floor(((lat % 1) * 60) / 2.5))
  );
}

/**
 * Position im gewählten Format: Grad/Minuten „47°51.530 N 13°06.580 E“, Dezimalgrad
 * „47.85883, 13.10967“, Grad/Minuten/Sekunden „47°42'52" N 13°06'35" E“,
 * Locator „JN67MW“. Die Himmelsrichtungen sind in jeder Sprache N/S/E/W;
 * Dezimalgrad stehen ohne sie, Süd und West negativ, wie Kartendienste sie annehmen.
 */
export function fmtCoord(p: { lat: number; lon: number }, f: CoordFormat): string {
  if (f === "loc") return toLocator(p);
  if (f === "dd") {
    // `+ 0`: aus „-0“ (knapp unter null) wird „0“.
    const grad = (v: number) => (Math.round(v * 1e5) / 1e5 + 0).toFixed(5);
    return `${grad(p.lat)}, ${grad(p.lon)}`;
  }
  const ns = p.lat < 0 ? "S" : "N";
  const ew = p.lon < 0 ? "W" : "E";
  if (f === "dms") {
    const teil = (v: number) => {
      let s = Math.round(Math.abs(v) * 3600);
      const g = Math.floor(s / 3600);
      s -= g * 3600;
      const m = Math.floor(s / 60);
      s -= m * 60;
      return `${g}°${String(m).padStart(2, "0")}'${String(s).padStart(2, "0")}"`;
    };
    return `${teil(p.lat)} ${ns} ${teil(p.lon)} ${ew}`;
  }
  const teil = (v: number) => {
    const tausendstel = Math.round(Math.abs(v) * 60_000);
    const g = Math.floor(tausendstel / 60_000);
    const rest = tausendstel - g * 60_000;
    return `${g}°${String(Math.floor(rest / 1000)).padStart(2, "0")}.${String(rest % 1000).padStart(3, "0")}`;
  };
  return `${teil(p.lat)} ${ns} ${teil(p.lon)} ${ew}`;
}
