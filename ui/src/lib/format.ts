// Formatierung von Dauer und Datenmengen für das Verbindungsprotokoll.
import { get } from "svelte/store";
import { lang } from "./i18n";

const p2 = (n: number): string => String(n).padStart(2, "0");

/** Dauer als `m:ss` bzw. `h:mm:ss`; `null` (nie verbunden) zeigt `0:00`. */
export function formatDuration(ms: number | null): string {
  const s = ms === null || !Number.isFinite(ms) || ms < 0 ? 0 : Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h > 0 ? `${h}:${p2(m)}:${p2(s % 60)}` : `${m}:${p2(s % 60)}`;
}

/** Dauer kurz in Worten: "7 s", "1 min 23 s", "1 h 05 min" (mindestens 1 s). */
export function formatSpan(ms: number): string {
  const s = Math.max(1, Math.round(Number.isFinite(ms) ? ms / 1000 : 0));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min ${p2(s % 60)} s`;
  return `${Math.floor(m / 60)} h ${p2(m % 60)} min`;
}

/** Datenmenge in B, kB oder MB (Basis 1024); Dezimaltrenner nach der Oberflächensprache. */
export function formatBytes(n: number): string {
  if (n < 1024) return `${Math.max(0, Math.floor(n))} B`;
  const f = new Intl.NumberFormat(get(lang), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  return n < 1024 * 1024 ? `${f.format(n / 1024)} kB` : `${f.format(n / 1024 / 1024)} MB`;
}

/** Geschwindigkeit als Datenmenge je Sekunde, z. B. "1,2 kB/s". */
export function formatRate(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec)}/s`;
}

/** Geschwindigkeit in bit/s mit Tausendertrennung, z. B. "9.600 bit/s". */
export function formatBits(bytesPerSec: number): string {
  return `${new Intl.NumberFormat(get(lang), { maximumFractionDigits: 0 }).format(Math.round(bytesPerSec * 8))} bit/s`;
}

/**
 * Entfernung und Richtung, z. B. "15,2 km · 156° SE" (bzw. Meilen mit `imperial`); Dezimaltrenner
 * nach der Oberflächensprache.
 */
export function formatDistance(km: number, bearing: number | null, compass: string | null, unit: "metric" | "imperial" = "metric"): string {
  const f = new Intl.NumberFormat(get(lang), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const richtung = bearing === null ? "" : ` · ${Math.round(bearing)}°${compass ? ` ${compass}` : ""}`;
  return unit === "imperial" ? `${f.format(km * 0.621371)} mi${richtung}` : `${f.format(km)} km${richtung}`;
}

/** Anteil in Prozent mit einer Nachkommastelle, z. B. "25,0 %" (Trenner nach der Oberflächensprache). */
export function formatPercent(part: number, whole: number): string {
  const f = new Intl.NumberFormat(get(lang), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  return `${f.format(whole > 0 ? (part / whole) * 100 : 0)} %`;
}
