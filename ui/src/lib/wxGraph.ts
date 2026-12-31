// Wetterverlauf einer Station (Grafiken wie `wxgraph` in aprsmap, aprstat.mod, dxlAPRS,
// Christian Rabler OE5DXL, GPL-2.0-or-later): 24 Stunden, Lücken über 65 Minuten bleiben offen.

import { weatherSplit } from "./aprs";

/** Messwerte eines Wetterberichts (metrisch); fehlende Felder bleiben `undefined`. */
export interface WxValues {
  /** °C */
  temp?: number;
  /** % */
  hum?: number;
  /** hPa */
  baro?: number;
  /** km/h */
  wind?: number;
  /** km/h */
  gust?: number;
  /** Grad, woher (1–360) */
  dir?: number;
  /** mm in der letzten Stunde */
  rain1?: number;
  /** mm in 24 Stunden */
  rain24?: number;
  /** mm seit Mitternacht */
  rain0?: number;
  /** W/m² */
  lum?: number;
}

const MPH_KMH = 1.609344;
const INCH100_MM = 0.254;

/** Feldkennung → Zahl der Stellen (APRS 1.01, Kapitel 12). */
const FIELDS: Record<string, number> = { c: 3, s: 3, g: 3, t: 3, r: 3, p: 3, P: 3, h: 2, b: 5, L: 3, l: 3, "#": 3 };

/** Wetterbericht (wie `Station.weather`) in Messwerte zerlegen. */
export function weatherValues(weather: string | null | undefined): WxValues {
  const v: WxValues = {};
  if (!weather) return v;
  const { pos, rest } = weatherSplit(weather);
  let i = 0;
  // `ddd/sss` direkt nach der Position; LoRa-APRS-Geräte hängen es auch an komprimierte Positionen.
  const m = pos.length > 0 ? /^(\d{3}|\.{3}| {3})\/(\d{3}|\.{3}| {3})/.exec(rest) : null;
  if (m) {
    if (/^\d+$/.test(m[1]!) && Number(m[1]) > 0 && Number(m[1]) <= 360) v.dir = Number(m[1]);
    if (/^\d+$/.test(m[2]!)) v.wind = Number(m[2]) * MPH_KMH;
    i = 7;
  } else if (pos.length === 13) {
    // Komprimierte Position: Kurs/Geschwindigkeit in den Zeichen c, s (Knoten).
    const c = pos.charCodeAt(10) - 33;
    const s = pos.charCodeAt(11) - 33;
    if (pos[10] !== " " && c >= 0 && c <= 89) {
      if (c > 0) v.dir = c * 4;
      v.wind = (1.08 ** s - 1) * 1.852;
    }
  }
  while (i < rest.length) {
    const key = rest[i]!;
    const n = FIELDS[key];
    if (n === undefined) break;
    const raw = rest.slice(i + 1, i + 1 + n);
    i += 1 + n;
    if (!/^-?\d+$/.test(raw) || raw.length !== n) continue;
    const x = Number(raw);
    switch (key) {
      case "c":
        if (x > 0 && x <= 360) v.dir = x;
        break;
      case "s":
        // Ohne Position: Windgeschwindigkeit (mit Position wäre es Schnee, kommt dort nach `t`).
        if (pos.length === 0) v.wind = x * MPH_KMH;
        break;
      case "g":
        v.gust = x * MPH_KMH;
        break;
      case "t":
        // -99 ist der Anfang von `t-999` (kein Sensor), keine Messung.
        if (x > -99 && x <= 199) v.temp = ((x - 32) * 5) / 9;
        break;
      case "r":
        v.rain1 = x * INCH100_MM;
        break;
      case "p":
        v.rain24 = x * INCH100_MM;
        break;
      case "P":
        v.rain0 = x * INCH100_MM;
        break;
      case "h":
        v.hum = x === 0 ? 100 : x;
        break;
      case "b":
        if (x >= 9000 && x <= 11000) v.baro = x / 10;
        break;
      case "L":
        v.lum = x;
        break;
      case "l":
        v.lum = x + 1000;
        break;
    }
  }
  return v;
}

/** Ein Wetterbericht mit Empfangszeit (vom Befehl `aprs_wx_history`). */
export interface WxSample {
  ts_ms: number;
  weather: string;
}

/** Zeitraum der Grafiken (ms). */
export const WX_SPAN_MS = 24 * 3600_000;
/** Größte Lücke, über die eine Linie noch verbunden wird (aprsmap MAXJOIN, 65 min). */
export const WX_JOIN_MS = 65 * 60_000;

export type WxKey = keyof WxValues;

/** Ein Diagramm: Kennungen der Linien, Achse ab 0 (Mengen) oder fest, sonst nach den Werten. */
export interface WxChartDef {
  id: string;
  keys: WxKey[];
  /** Achse beginnt bei 0 (Wind, Regen, Strahlung). */
  zero?: boolean;
  /** Größter möglicher Wert (Luftfeuchte 100 %). */
  cap?: number;
  /** Feste Achse: von, bis, Schritt. */
  fixed?: [number, number, number];
  /** Punkte statt Linie (Windrichtung). */
  dots?: boolean;
}

/** Diagramme in der Reihenfolge von aprsmap. */
export const WX_CHARTS: WxChartDef[] = [
  { id: "temp", keys: ["temp"] },
  { id: "baro", keys: ["baro"] },
  { id: "wind", keys: ["wind", "gust"], zero: true },
  { id: "dir", keys: ["dir"], fixed: [0, 360, 90], dots: true },
  { id: "hum", keys: ["hum"], cap: 100 },
  { id: "lum", keys: ["lum"], zero: true },
  { id: "rain", keys: ["rain1", "rain24", "rain0"], zero: true },
];

/** Punkte einer Linie. */
export interface WxPoint {
  ts: number;
  v: number;
}

/** Fertig berechnetes Diagramm: Linien, Achse, letzte Werte. */
export interface WxChart {
  def: WxChartDef;
  lines: { key: WxKey; points: WxPoint[]; last: number }[];
  min: number;
  max: number;
  /** Bezifferte Stufen der y-Achse von `min` bis `max`, gleichmäßig und ganzzahlig. */
  ticks: number[];
}

/** Höchstens so viele Abstände auf der y-Achse (so passt jede Zahl neben ihre Linie). */
export const WX_MAX_STEPS = 12;

/**
 * y-Achse, die `min` … `max` umschließt, ohne Nachkommastellen: 1000,5 … 1010,2 ergibt 1000, 1001 … 1011.
 * Bei großer Spanne ganze Schritte 2, 5, 10, 20, 50 …; Anfang und Ende sind Vielfache davon.
 * `minStep` (Zehnerpotenz) erlaubt feinere Schritte, z. B. 0,1 für Spannungen.
 */
export function wxAxis(min: number, max: number, cap = Infinity, minStep = 1): { min: number; max: number; ticks: number[] } {
  // Rundung gegen Reste wie 0,30000000000000004.
  const exact = (v: number) => Math.round(v * 1e6) / 1e6;
  for (let mag = minStep; ; mag *= 10)
    for (const f of [1, 2, 5]) {
      const step = f * mag;
      let lo = Math.floor(exact(min / step));
      let hi = Math.ceil(exact(max / step));
      if (lo === hi) {
        // Nur ein Wert auf der Stufe: eine Stufe darüber, an der Obergrenze darunter.
        if ((hi + 1) * step > cap) lo--;
        else hi++;
      }
      if (hi - lo > WX_MAX_STEPS) continue;
      const ticks = Array.from({ length: hi - lo + 1 }, (_, i) => exact((lo + i) * step));
      return { min: exact(lo * step), max: exact(hi * step), ticks };
    }
}

/** Zeitlich nächster Messwert zu `ts`, höchstens `within` ms entfernt (sonst `null`: Lücke). */
export function nearestPoint<T extends { ts: number }>(points: T[], ts: number, within: number): T | null {
  let best: T | null = null;
  for (const p of points) if (!best || Math.abs(p.ts - ts) < Math.abs(best.ts - ts)) best = p;
  return best && Math.abs(best.ts - ts) <= within ? best : null;
}

/**
 * Diagramme aus den Berichten der letzten 24 Stunden vor `now`; nur solche mit Werten (Wind nur,
 * wenn je Wind wehte, wie in aprsmap).
 */
/**
 * Diagramme der letzten 24 Stunden. `conv` rechnet einzelne Größen vor dem Zeichnen um
 * (z. B. °C in °F); die Achse richtet sich nach den umgerechneten Werten.
 */
export function wxCharts(samples: WxSample[], now: number, conv: Partial<Record<WxKey, (v: number) => number>> = {}): WxChart[] {
  const from = now - WX_SPAN_MS;
  const series = new Map<WxKey, WxPoint[]>();
  const sorted = samples.filter((s) => s.ts_ms > from && s.ts_ms <= now).sort((a, b) => a.ts_ms - b.ts_ms);
  for (const s of sorted) {
    const v = weatherValues(s.weather);
    for (const k of Object.keys(v) as WxKey[]) {
      const x = v[k];
      if (x === undefined || !Number.isFinite(x)) continue;
      let arr = series.get(k);
      if (!arr) series.set(k, (arr = []));
      arr.push({ ts: s.ts_ms, v: conv[k]?.(x) ?? x });
    }
  }
  const out: WxChart[] = [];
  for (const def of WX_CHARTS) {
    const lines = def.keys.flatMap((key) => {
      const points = series.get(key);
      return points?.length ? [{ key, points, last: points[points.length - 1]!.v }] : [];
    });
    if (!lines.length) continue;
    const all = lines.flatMap((l) => l.points.map((p) => p.v));
    const max = Math.max(...all);
    if (def.id === "wind" && max <= 0) continue;
    if (def.fixed) {
      const [min, top, step] = def.fixed;
      const ticks = Array.from({ length: (top - min) / step + 1 }, (_, i) => min + i * step);
      out.push({ def, lines, min, max: top, ticks });
    } else out.push({ def, lines, ...wxAxis(def.zero ? 0 : Math.min(...all), max, def.cap) });
  }
  return out;
}

/**
 * SVG-Pfad einer Linie in einem Feld `w` × `h` (y nach unten) für den Zeitraum `from` … `to`;
 * Lücken über `join` beginnen einen neuen Teilpfad.
 */
export function linePath(
  points: WxPoint[],
  a: { from: number; to: number; join: number; min: number; max: number; w: number; h: number },
): string {
  const span = a.max - a.min || 1;
  const time = a.to - a.from || 1;
  let d = "";
  let prev: number | null = null;
  for (const p of points) {
    const x = ((p.ts - a.from) / time) * a.w;
    const y = a.h - ((p.v - a.min) / span) * a.h;
    d += `${prev === null || p.ts - prev > a.join ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
    prev = p.ts;
  }
  return d;
}
