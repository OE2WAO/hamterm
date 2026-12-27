import { describe, expect, it } from "vitest";
import { tempColor, tempColorSmooth, tempGrid, tempOutliers, tempRadius, type TempStation } from "./tempMap";

describe("Temperaturkarte", () => {
  it("Farben: um −6 °C blau, um 5 °C grün, heiß rot; außerhalb der Skala begrenzt", () => {
    const [r1, , b1] = tempColor(-6);
    expect(b1).toBeGreaterThan(r1);
    const [r2, g2, b2] = tempColor(5);
    expect(g2).toBeGreaterThan(r2);
    expect(g2).toBeGreaterThan(b2);
    const [r3, g3] = tempColor(35);
    expect(r3).toBeGreaterThan(g3);
    expect(tempColor(-80)).toEqual(tempColor(-30));
    expect(tempColor(99)).toEqual(tempColor(50));
  });

  it("stufenlose Farbe: Stufenmitte wie aprsmap, dazwischen ohne Sprung", () => {
    // Stufe 15 reicht von 0 bis 2 °C, Mitte 1 °C.
    expect(tempColorSmooth(1)).toEqual(tempColor(1));
    for (let c = -29; c < 49; c += 0.25) {
      const a = tempColorSmooth(c);
      const b = tempColorSmooth(c + 0.25);
      for (let k = 0; k < 3; k++) expect(Math.abs(a[k]! - b[k]!)).toBeLessThanOrEqual(70);
    }
  });

  it("Radius wächst mit dem Zoom, höchstens 1000 px", () => {
    expect(tempRadius(8)).toBe(294);
    expect(tempRadius(9)).toBe(588);
    expect(tempRadius(14)).toBe(1000);
  });

  it("gewichtetes Mittel: genau zwischen zwei Stationen deren Mittelwert, ohne Station durchsichtig", () => {
    const g = tempGrid(
      [
        { x: 5, y: 45, t: 0 },
        { x: 85, y: 45, t: 20 },
      ],
      90,
      90,
      60,
      10,
    );
    expect(g.cols).toBe(9);
    const at = (col: number, row: number) => Array.from(g.data.slice((row * g.cols + col) * 4, (row * g.cols + col) * 4 + 4));
    // Zelle 4/4 (Mitte 45/45) liegt gleich weit von beiden: Mittel 10 °C.
    expect(at(4, 4).slice(0, 3)).toEqual(tempColorSmooth(10));
    // Auf der kalten Station deren Farbe.
    expect(at(0, 4).slice(0, 3)).toEqual(tempColorSmooth(0));
    // Ecke außerhalb beider Kreise: durchsichtig.
    expect(at(4, 0)[3]).toBe(0);
  });
});

describe("Plausibilität der Temperaturen", () => {
  // Stationen rund um Salzburg, wenige km auseinander.
  const st = (key: string, dLat: number, dLon: number, t: number, h: number | null): TempStation => ({
    key,
    lat: 47.8 + dLat,
    lon: 13.04 + dLon,
    t,
    h,
  });

  it("Ausreißer auf gleicher Höhe fällt heraus, die Nachbarn bleiben", () => {
    const s = [st("A", 0, 0, 0, 430), st("B", 0.05, 0, 1, 440), st("C", 0, 0.05, -1, 420), st("D", -0.05, 0, 0.5, 450), st("X", 0.02, 0.02, 15, 435)];
    expect([...tempOutliers(s)]).toEqual(["X"]);
  });

  it("Bergstation mit großem Höhenunterschied darf deutlich abweichen (Inversion)", () => {
    // 1400 m höher: bis 4 + 14 = 18 K erlaubt.
    const s = [st("A", 0, 0, -2, 430), st("B", 0.05, 0, -1, 440), st("C", 0, 0.05, -3, 420), st("BERG", 0.03, 0.03, 8, 1830)];
    expect(tempOutliers(s).size).toBe(0);
  });

  it("ohne Höhendaten wächst die Toleranz mit der Entfernung", () => {
    // Nah (≈ 3 km): 4,5 K erlaubt, 15 K ist zu viel.
    const near = [st("A", 0, 0, 0, null), st("B", 0.03, 0, 1, null), st("C", 0, 0.03, -1, null), st("X", 0.015, 0.015, 15, null)];
    expect([...tempOutliers(near)]).toEqual(["X"]);
    // Weit (≈ 35 km): bis 9 K erlaubt, 8 K Abweichung bleibt.
    const far = [st("A", 0, 0, 0, null), st("B", 0.02, 0, 0, null), st("C", 0, 0.02, 0, null), st("Y", 0.3, 0.2, 8, null)];
    expect(tempOutliers(far).size).toBe(0);
  });

  it("zu wenige Nachbarn: keine Prüfung", () => {
    expect(tempOutliers([st("A", 0, 0, 0, 400), st("X", 0.01, 0, 20, 400)]).size).toBe(0);
  });

  it("unmögliche Werte fallen auch ohne genügend Nachbarn heraus", () => {
    const s = [st("KALT", 0, 0, -72.8, 105), st("HEISS", 0.2, 0, 85, 110), st("A", 0.3, 0, 4, 120), st("FROST", 0.8, 0, -35, 900)];
    expect([...tempOutliers(s)].sort()).toEqual(["HEISS", "KALT"]);
  });

  it("unmögliche Werte zählen nicht als Nachbarn", () => {
    // Mit KALT und KALT2 wären es genug Nachbarn, um A und B zu verwerfen.
    const s = [st("KALT", 0, 0, -72.8, 400), st("KALT2", 0.01, 0, -72.8, 400), st("KALT3", 0, 0.01, -72.8, 400), st("A", 0.02, 0, 4, 400), st("B", 0, 0.02, 5, 400)];
    expect([...tempOutliers(s)].sort()).toEqual(["KALT", "KALT2", "KALT3"]);
  });

  it("dünn besetzt: die nächsten Nachbarn bis 100 km zählen (S57PNX-10 am 21.12.2026)", () => {
    // Nur zwei Nachbarn in 40 km, weitere bei etwa 55 bis 85 km.
    const s = [st("PNX", 0, 0, 25.6, 22), st("A", 0.1, 0, 11, 197), st("B", 0, 0.15, 8, 18), st("C", 0.5, 0, 6, 688), st("D", 0.7, 0.2, 9, 250)];
    expect([...tempOutliers(s)]).toEqual(["PNX"]);
  });

  it("mehrere falsche Werte stützen sich nicht gegenseitig", () => {
    // Drei warme Sensoren beisammen, vier richtige Werte ringsum.
    const s = [
      st("W1", 0, 0, 25, 300),
      st("W2", 0.03, 0, 24, 300),
      st("W3", 0, 0.03, 20, 300),
      st("A", 0.1, 0, 8, 300),
      st("B", -0.1, 0, 9, 310),
      st("C", 0, 0.12, 8, 290),
      st("D", 0, -0.12, 7, 300),
    ];
    expect([...tempOutliers(s)].sort()).toEqual(["W1", "W2", "W3"]);
  });
});
