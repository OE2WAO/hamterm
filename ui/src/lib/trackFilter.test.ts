import { describe, expect, it } from "vitest";
import type { AprsTrackPoint } from "./api";
import { filterTrack, maxSpeedKmh } from "./trackFilter";

const tr = (...p: [number, number, boolean?][]): AprsTrackPoint[] =>
  p.map(([lat, lon, dup], i) => ({ pos: { lat, lon }, ms: i * 60_000, ...(dup ? { dup } : {}) }));
const lats = (t: AprsTrackPoint[]) => t.map((p) => p.pos.lat);

describe("Spurfilter (wie Trackfilter in aprsmap)", () => {
  it("gewöhnliche Fahrt bleibt unverändert", () => {
    const t = tr([47.8, 13], [47.81, 13.02], [47.82, 13.03], [47.82, 13.06]);
    expect(filterTrack(t, 60)).toEqual({ points: t, hidden: "" });
    expect(filterTrack([], null)).toEqual({ points: [], hidden: "" });
  });

  it("verzögert wiederholte Baken werden ausgelassen", () => {
    const f = filterTrack(tr([47.8, 13], [47.81, 13.02], [47.82, 13.03], [47.8, 13, true], [47.83, 13.05]), 60);
    expect(f.hidden).toBe("3");
  });

  it("einzelner Zacken wird ausgelassen, die Punkte davor und danach bleiben", () => {
    const f = filterTrack(tr([47.8, 13], [47.81, 13.01], [48.0, 13.0], [47.82, 13.02], [47.83, 13.03]), 60);
    expect(lats(f.points)).toEqual([47.8, 47.81, 47.82, 47.83]);
    expect(f.hidden).toBe("2");
  });

  it("nach einer zu langen Lücke bleibt nur der neuere Teil", () => {
    const f = filterTrack(tr([47, 13], [47.01, 13.02], [48, 14], [48.01, 14.02], [48.01, 14.05]), 0);
    expect(lats(f.points)).toEqual([48, 48.01, 48.01]);
    expect(f.hidden).toBe("0,1");
  });

  it("schnelle Stationen dürfen größere Abstände haben", () => {
    // Rund 33 km je Bake alle 3 min (667 km/h): bei 900 km/h erlaubt (47 km), im Stand nicht (20 km).
    const t = tr([47, 13], [47.3, 13], [47.6, 13]).map((p, i) => ({ ...p, ms: i * 180_000 }));
    expect(filterTrack(t, 900).points).toHaveLength(3);
    expect(filterTrack(t, 0).points).toHaveLength(1);
  });
});

describe("Spurfilter: zu schnelle Sprünge je Art der Station", () => {
  // Zwei Geräte unter demselben Rufzeichen, 33 km auseinander, abwechselnd alle 2 min (wie IN3CBN).
  const pingPong = (): AprsTrackPoint[] =>
    [46.049, 45.768, 46.049, 45.768, 46.049, 46.0491].map((lat, i) => ({ pos: { lat, lon: 11 }, ms: i * 120_000 }));

  it("hin und her schon ab 100 km/h: jeder zweite Punkt fällt weg", () => {
    const f = filterTrack(pingPong(), 0, { table: "/", code: "[" });
    expect(f.hidden).toBe("1,3");
    expect(lats(f.points)).toEqual([46.049, 46.049, 46.049, 46.0491]);
  });

  it("Fahrzeug: 990 km/h ist zu schnell, Flugzeug darf", () => {
    expect(filterTrack(pingPong(), 0, { table: "/", code: ">" }).hidden).toBe("1,3");
    // Gerader Flug, rund 28 km alle 2 min (830 km/h).
    const flug: AprsTrackPoint[] = [47, 47.25, 47.5, 47.75].map((lat, i) => ({ pos: { lat, lon: 13 }, ms: i * 120_000 }));
    expect(filterTrack(flug, 900, { table: "/", code: "^" }).hidden).toBe("");
    expect(filterTrack(flug, 0, { table: "/", code: ">" }).points).toHaveLength(1);
  });

  it("echter Ortswechsel: der nächste Punkt bestätigt den neuen Ort", () => {
    const t: AprsTrackPoint[] = [47.8, 47.8001, 48.3, 48.3001, 48.3002].map((lat, i) => ({ pos: { lat, lon: 13 }, ms: i * 60_000 }));
    const f = filterTrack(t, 0, { table: "/", code: "-" });
    expect(f.points.map((p) => p.pos.lat)).toContain(48.3);
    expect(f.hidden.split(",")).not.toContain("2");
  });

  it("letzter Sprung ohne Bestätigung bleibt vorerst ausgeblendet", () => {
    const t: AprsTrackPoint[] = [47.8, 47.8001, 47.8002, 48.3].map((lat, i) => ({ pos: { lat, lon: 13 }, ms: i * 60_000 }));
    expect(filterTrack(t, 0, null).hidden).toBe("3");
  });

  it("langsames Hin und her (132 km/h) fällt auch weg, die Fahrt dazwischen nicht", () => {
    const t: AprsTrackPoint[] = [46.049, 45.768, 46.049, 45.768, 46.049, 46.0491].map((lat, i) => ({ pos: { lat, lon: 11 }, ms: i * 900_000 }));
    expect(filterTrack(t, 0, { table: "/", code: ">" }).hidden).toBe("1,3");
  });

  it("falscher erster Punkt: die bestätigte Fahrt danach bleibt ganz sichtbar", () => {
    // Erster Punkt 33 km daneben, danach Fahrt mit 60 km/h.
    const t: AprsTrackPoint[] = [[47.5, 13], [47.8, 13], [47.81, 13], [47.82, 13], [47.83, 13]].map(([lat, lon], i) => ({ pos: { lat, lon }, ms: i * 60_000 }));
    const f = filterTrack(t, 60, null);
    expect(lats(f.points)).toEqual([47.8, 47.81, 47.82, 47.83]);
  });

  it("Höchstgeschwindigkeit: Boden 300, Luft 1000, gemeldete Geschwindigkeit zählt", () => {
    expect(maxSpeedKmh({ table: "/", code: "[" })).toBe(300);
    expect(maxSpeedKmh({ table: "/", code: ">" })).toBe(300);
    expect(maxSpeedKmh({ table: "/", code: "'" })).toBe(1000);
    expect(maxSpeedKmh({ table: "\\", code: "^" })).toBe(1000);
    expect(maxSpeedKmh(null)).toBe(300);
    expect(maxSpeedKmh({ table: "/", code: ">" }, 250)).toBe(375);
    expect(maxSpeedKmh({ table: "/", code: ">" }, 5000)).toBe(1000);
  });

  it("Fahrt mit Fußgänger-Symbol im Auto bleibt sichtbar", () => {
    const t: AprsTrackPoint[] = [0, 1, 2, 3, 4, 5].map((k) => ({ pos: { lat: 47 + k * 0.02, lon: 13 }, ms: k * 60_000 }));
    expect(filterTrack(t, 0, { table: "/", code: "[" }).hidden).toBe("");
  });

  it("zwei zueinander passende Punkte bestätigen einen schnellen Ortswechsel", () => {
    const t: AprsTrackPoint[] = [47.8, 47.8001, 47.9, 47.9001, 47.9002].map((lat, i) => ({ pos: { lat, lon: 13 }, ms: i * 10_000 }));
    expect(filterTrack(t, 0, null).hidden.split(",")).not.toContain("3");
  });
});
