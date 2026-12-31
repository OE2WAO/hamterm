import { describe, expect, it } from "vitest";
import { trackCharts, trackJoin, trackSpan, trackTicks, type TrackSample } from "./trackGraph";

const MIN = 60_000;
const pos = { lat: 47.8, lon: 13.04 };
const at = (min: number, v: Partial<TrackSample>): TrackSample => ({ ts_ms: min * MIN, pos, ...v });

describe("Verlaufsdiagramme", () => {
  it("Sonde: jede Größe ein Diagramm, Achsen passend", () => {
    const c = trackCharts([
      at(0, { alt_m: 500, speed_kmh: 20, climb_ms: 5, temp_c: 3.5, press_hpa: 950, hum_pct: 98, volt: 2.9 }),
      at(1, { alt_m: 800, speed_kmh: 30, climb_ms: -9.2, temp_c: 1, press_hpa: 920, hum_pct: 100, volt: 2.8 }),
    ]);
    expect(c.map((x) => x.key)).toEqual(["alt", "speed", "climb", "temp", "press", "hum", "volt"]);
    const by = Object.fromEntries(c.map((x) => [x.key, x]));
    expect(by.speed!.min).toBe(0);
    expect(by.climb!.min).toBeLessThanOrEqual(-9.2);
    expect(by.hum!.max).toBe(100);
    expect(by.volt).toMatchObject({ min: 2.8, max: 2.9, last: 2.8 });
  });

  it("feste Station: weder Höhe noch Geschwindigkeit", () => {
    expect(trackCharts([at(0, { alt_m: 500, speed_kmh: 0 }), at(30, { alt_m: 505, speed_kmh: 0 })])).toEqual([]);
    expect(trackCharts([at(0, { alt_m: 500, speed_kmh: 50 })])).toEqual([]);
    expect(trackCharts([])).toEqual([]);
  });

  it("Kurzform-Telemetrie: nur benutzte Kanäle", () => {
    const c = trackCharts([at(0, { analog: [410, 0, 7] }), at(1, { analog: [411, 0, 7] })]);
    expect(c.map((x) => x.key)).toEqual(["ch1", "ch3"]);
  });

  it("rechnet in die gewählte Einheit um, Schwelle bleibt metrisch", () => {
    const c = trackCharts([at(0, { alt_m: 100 }), at(1, { alt_m: 110 })], { alt: (v) => v * 3.28 });
    expect(c).toEqual([]);
    expect(trackCharts([at(0, { alt_m: 100 }), at(1, { alt_m: 200 })], { alt: (v) => v * 3 })[0]!.last).toBe(600);
  });

  it("Zeitraum nach den Daten, mindestens zehn Minuten", () => {
    const c = (a: number, b: number) => trackSpan(trackCharts([at(a, { alt_m: 0 }), at(b, { alt_m: 100 })]));
    expect(c(100, 220)).toEqual({ from: 100 * MIN, to: 220 * MIN });
    expect(c(100, 102)).toEqual({ from: 92 * MIN, to: 102 * MIN });
    expect(trackSpan([]).to).toBeGreaterThan(trackSpan([]).from);
  });

  it("Lücke richtet sich nach dem üblichen Abstand", () => {
    const every = (m: number) => trackJoin([0, 1, 2, 3].map((i) => at(i * m, {})));
    expect(every(0.1)).toBe(5 * MIN);
    expect(every(10)).toBe(30 * MIN);
    expect(every(60)).toBe(65 * MIN);
    expect(trackJoin([])).toBe(5 * MIN);
  });

  it("runde Uhrzeiten, höchstens sechs", () => {
    const from = new Date(2026, 11, 31, 12, 3).getTime();
    expect(trackTicks(from, from + 115 * MIN).map((x) => x.label)).toEqual(["12:30", "13:00", "13:30"]);
    for (const m of [10, 25, 60, 200, 700, 1440]) {
      const n = trackTicks(from, from + m * MIN).length;
      expect(n).toBeGreaterThan(1);
      expect(n).toBeLessThanOrEqual(6);
    }
  });
});
