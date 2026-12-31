import { describe, expect, it } from "vitest";
import { linePath, nearestPoint, weatherValues, wxAxis, wxCharts, WX_JOIN_MS, WX_SPAN_MS } from "./wxGraph";

describe("Wetterwerte zerlegen", () => {
  it("Objekt mit Zeitstempel (OE-11049)", () => {
    const v = weatherValues("/210650z4805.83N/01309.07E_159/004g008t033r000p027P000h00b10090L000 Mattighofen");
    expect(v.dir).toBe(159);
    expect(v.wind).toBeCloseTo(6.44, 1);
    expect(v.gust).toBeCloseTo(12.87, 1);
    expect(v.temp).toBeCloseTo(0.56, 2);
    expect(v.rain1).toBe(0);
    expect(v.rain24).toBeCloseTo(6.86, 2);
    expect(v.rain0).toBe(0);
    expect(v.hum).toBe(100);
    expect(v.baro).toBe(1009);
    expect(v.lum).toBe(0);
  });

  it("fehlende Werte (Punkte) bleiben leer, Kommentarzahlen zählen nicht", () => {
    const v = weatherValues("@201608z4756.27N/01303.83E_.../...g...t042h99b10018 Ho p123");
    expect(v.wind).toBeUndefined();
    expect(v.gust).toBeUndefined();
    expect(v.temp).toBeCloseTo(5.56, 2);
    expect(v.hum).toBe(99);
    expect(v.baro).toBe(1001.8);
    expect(v.rain24).toBeUndefined();
  });

  it("komprimierte Position mit angehängtem .../... (LoRa APRS, DF4ND-16)", () => {
    const v = weatherValues("!L5L[AQ2EH_ xG.../...g...t044r...p...P...h..b10070LoRa APRS DF4ND Eschenbach Batt=4.80V");
    expect(v.temp).toBeCloseTo(6.67, 2);
    expect(v.baro).toBe(1007);
    expect(v.wind).toBeUndefined();
    expect(v.hum).toBeUndefined();
    const w = weatherValues("!L5L[AQ2EH_ xG180/004g010t044");
    expect(w.dir).toBe(180);
    expect(w.wind).toBeCloseTo(6.44, 1);
    expect(w.gust).toBeCloseTo(16.09, 1);
  });

  it("ohne Position (c/s) und negative Temperatur; Helligkeit über 1000", () => {
    // Kein Sensor: Manche Stationen senden dafür -999.
    expect(weatherValues("!L6p,0Rud__ xG.../...g...t-999r...p...P...h00b-154-6LoRa iGate").temp).toBeUndefined();
    const v = weatherValues("_10090556c220s004g005t-05l050");
    expect(v.dir).toBe(220);
    expect(v.wind).toBeCloseTo(6.44, 1);
    expect(v.temp).toBeCloseTo(-20.56, 2);
    expect(v.lum).toBe(1050);
  });
});

describe("Verlauf", () => {
  const now = 1_800_000_000_000;
  const h = 3600_000;
  const sample = (ago: number, t: string, extra = "") => ({
    ts_ms: now - ago,
    weather: `!4748.21N/01306.58E_090/000g000t${t}${extra}`,
  });

  it("nur Diagramme mit Werten, Wind ohne Wind weggelassen, Achse nach den Werten", () => {
    const c = wxCharts([sample(2 * h, "041", "h50"), sample(h, "043", "h55"), sample(25 * h, "099")], now);
    expect(c.map((x) => x.def.id)).toEqual(["temp", "dir", "hum"]);
    const temp = c[0]!;
    expect(temp.lines[0]!.points).toHaveLength(2);
    // 5,0 … 6,1 °C
    expect(temp.ticks).toEqual([5, 6, 7]);
    expect(temp.lines[0]!.last).toBeCloseTo(6.11, 2);
    expect(c[1]!.ticks).toEqual([0, 90, 180, 270, 360]);
    expect(c[2]!.ticks).toEqual([50, 51, 52, 53, 54, 55]);
  });

  it("y-Achse ganzzahlig und gleichmäßig", () => {
    expect(wxAxis(1000.5, 1010.2).ticks).toEqual([1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011]);
    expect(wxAxis(-3.4, 1.2).ticks).toEqual([-4, -3, -2, -1, 0, 1, 2]);
    expect(wxAxis(3, 27).ticks).toEqual([0, 5, 10, 15, 20, 25, 30]);
    expect(wxAxis(0, 0).ticks).toEqual([0, 1]);
    expect(wxAxis(100, 100, 100).ticks).toEqual([99, 100]);
    expect(wxAxis(0, 830).ticks).toEqual([0, 100, 200, 300, 400, 500, 600, 700, 800, 900]);
  });

  it("Achse mit Zehntelschritten (Spannung)", () => {
    expect(wxAxis(3.92, 4.1, Infinity, 0.1)).toEqual({ min: 3.9, max: 4.1, ticks: [3.9, 4, 4.1] });
    expect(wxAxis(4.1, 4.1, Infinity, 0.1)).toEqual({ min: 4.1, max: 4.2, ticks: [4.1, 4.2] });
    expect(wxAxis(2, 14, Infinity, 0.1).ticks).toHaveLength(13);
  });

  it("Wert zum Zeitpunkt: der nächste, in einer Lücke keiner", () => {
    const p = [{ ts: 0, v: 1 }, { ts: 600_000, v: 2 }];
    expect(nearestPoint(p, 200_000, WX_JOIN_MS / 2)?.v).toBe(1);
    expect(nearestPoint(p, 400_000, WX_JOIN_MS / 2)?.v).toBe(2);
    expect(nearestPoint(p, 600_000 + WX_JOIN_MS, WX_JOIN_MS / 2)).toBeNull();
    expect(nearestPoint([], 0, WX_JOIN_MS / 2)).toBeNull();
  });

  it("Pfad: Lücke über 65 Minuten beginnt neu", () => {
    const pts = [
      { ts: now - 3 * h, v: 0 },
      { ts: now - 3 * h + 30 * 60_000, v: 5 },
      { ts: now - h, v: 10 },
    ];
    const d = linePath(pts, { from: now - WX_SPAN_MS, to: now, join: WX_JOIN_MS, min: 0, max: 10, w: 240, h: 100 });
    expect(d.match(/M/g)).toHaveLength(2);
    expect(d.startsWith(`M${((21 * h) / WX_SPAN_MS * 240).toFixed(1)},100.0`)).toBe(true);
    expect(d.endsWith("230.0,0.0")).toBe(true);
  });
});
