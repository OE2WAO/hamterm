// Verlauf von Höhe, Geschwindigkeit und Messwerten einer APRS-Station oder eines Objekts:
// aus den Baken (Befehl `aprs_track_history`) werden Diagramme mit passender Zeitachse.
import type { AprsPosition } from "./api";
import { wxAxis, type WxPoint } from "./wxGraph";

/** Eine Bake mit den Werten, die sie enthielt (metrisch). */
export interface TrackSample {
  ts_ms: number;
  pos: AprsPosition;
  alt_m?: number;
  speed_kmh?: number;
  /** Steigrate in m/s, Sinken negativ. */
  climb_ms?: number;
  press_hpa?: number;
  temp_c?: number;
  hum_pct?: number;
  volt?: number;
  /** Rohwerte der Kurzform-Telemetrie, Kanal 1 bis 5. */
  analog?: number[];
}

export type TrackKey = "alt" | "speed" | "climb" | "temp" | "press" | "hum" | "volt" | "ch1" | "ch2" | "ch3" | "ch4" | "ch5";

export interface TrackChart {
  key: TrackKey;
  points: WxPoint[];
  last: number;
  min: number;
  max: number;
  ticks: number[];
}

/** Kleinster Höhenunterschied (m), ab dem die Höhe ein Diagramm bekommt. */
export const ALT_MIN_RANGE_M = 20;
/** Ab dieser Geschwindigkeit (km/h) gilt eine Station als bewegt. */
export const SPEED_MIN_KMH = 3;
/** Kürzester gezeigter Zeitraum. */
export const TRACK_MIN_SPAN_MS = 10 * 60_000;

const CHANNELS = [0, 1, 2, 3, 4];

const VALUES: { key: TrackKey; of: (s: TrackSample) => number | undefined; show?: (min: number, max: number) => boolean }[] = [
  { key: "alt", of: (s) => s.alt_m, show: (min, max) => max - min >= ALT_MIN_RANGE_M },
  { key: "speed", of: (s) => s.speed_kmh, show: (_, max) => max >= SPEED_MIN_KMH },
  { key: "climb", of: (s) => s.climb_ms },
  { key: "temp", of: (s) => s.temp_c },
  { key: "press", of: (s) => s.press_hpa },
  { key: "hum", of: (s) => s.hum_pct },
  { key: "volt", of: (s) => s.volt },
  // Unbenutzte Kanäle senden dauernd 0.
  ...CHANNELS.map((i) => ({
    key: `ch${i + 1}` as TrackKey,
    of: (s: TrackSample) => s.analog?.[i],
    show: (min: number, max: number) => min !== 0 || max !== 0,
  })),
];

/** Diagramme mit mindestens zwei Werten; `conv` rechnet Größen in die gewählte Einheit um. */
export function trackCharts(samples: TrackSample[], conv: Partial<Record<TrackKey, (v: number) => number>> = {}): TrackChart[] {
  const out: TrackChart[] = [];
  for (const d of VALUES) {
    const raw = samples.flatMap((s) => {
      const v = d.of(s);
      return v === undefined || !Number.isFinite(v) ? [] : [{ ts: s.ts_ms, v }];
    });
    if (raw.length < 2) continue;
    const ends = (p: WxPoint[]) => p.reduce(([lo, hi], x) => [Math.min(lo, x.v), Math.max(hi, x.v)] as [number, number], [Infinity, -Infinity] as [number, number]);
    if (d.show && !d.show(...ends(raw))) continue;
    const f = conv[d.key];
    const points = f ? raw.map((p) => ({ ts: p.ts, v: f(p.v) })) : raw;
    const [min, max] = ends(points);
    const axis = wxAxis(d.key === "speed" ? 0 : min, max, d.key === "hum" ? 100 : Infinity, d.key === "volt" ? 0.1 : 1);
    out.push({ key: d.key, points, last: points[points.length - 1]!.v, ...axis });
  }
  return out;
}

/** Zeitraum der Diagramme: vom ersten bis zum letzten Wert, mindestens zehn Minuten. */
export function trackSpan(charts: TrackChart[]): { from: number; to: number } {
  let from = Infinity;
  let to = -Infinity;
  for (const c of charts) {
    from = Math.min(from, c.points[0]!.ts);
    to = Math.max(to, c.points[c.points.length - 1]!.ts);
  }
  if (!Number.isFinite(from)) return { from: 0, to: TRACK_MIN_SPAN_MS };
  return { from: Math.min(from, to - TRACK_MIN_SPAN_MS), to };
}

/** Größte Lücke in einer Linie: das Dreifache des üblichen Abstands, 5 bis 65 Minuten. */
export function trackJoin(samples: TrackSample[]): number {
  const gaps = samples.slice(1).map((s, i) => s.ts_ms - samples[i]!.ts_ms);
  gaps.sort((a, b) => a - b);
  const typical = gaps[Math.floor(gaps.length / 2)] ?? 0;
  return Math.max(5 * 60_000, Math.min(65 * 60_000, typical * 3));
}

const STEPS_MIN = [2, 5, 10, 15, 30, 60, 120, 180, 240];

/** Runde Uhrzeiten (Ortszeit) im Zeitraum, höchstens sechs, mit Abstand zum Rand. */
export function trackTicks(from: number, to: number): { ts: number; label: string }[] {
  const step = STEPS_MIN.find((m) => (to - from) / (m * 60_000) <= 6) ?? STEPS_MIN[STEPS_MIN.length - 1]!;
  const out: { ts: number; label: string }[] = [];
  const d = new Date(from);
  d.setHours(0, 0, 0, 0);
  const edge = (to - from) * 0.04;
  // In Minuten des Tages gezählt: so stimmen die Uhrzeiten auch bei Zeitumstellung.
  for (; d.getTime() <= to; d.setMinutes(d.getMinutes() + step)) {
    const ts = d.getTime();
    if (ts < from + edge || ts > to - edge) continue;
    out.push({ ts, label: `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}` });
  }
  return out;
}
