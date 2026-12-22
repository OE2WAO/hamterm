import { describe, expect, it } from "vitest";
import { fmtCoord, fmtDist, fmtHeight, speedValue, tempValue, toLocator, unitsOf } from "./units";

const dir = (d: "N" | "S" | "O" | "W") => d;

describe("Einheiten der Anzeige", () => {
  it("Vorgaben und Unbekanntes", () => {
    expect(unitsOf(null)).toEqual({ dist: "metric", temp: "c", coord: "dm" });
    expect(unitsOf({ dist_unit: "imperial", temp_unit: "f", coord_format: "loc" })).toEqual({ dist: "imperial", temp: "f", coord: "loc" });
    expect(unitsOf({ dist_unit: "x", temp_unit: "k", coord_format: "utm" } as never)).toEqual({ dist: "metric", temp: "c", coord: "dm" });
  });

  it("Entfernung metrisch und in Meilen", () => {
    expect(fmtDist(3.21, "de", "metric")).toBe("3,2 km");
    expect(fmtDist(12.44, "de", "metric", { genau: true })).toBe("12,4 km");
    expect(fmtDist(0.556, "de", "metric", { fein: true })).toBe("556 m");
    expect(fmtDist(20, "en", "imperial")).toBe("12 mi");
    expect(fmtDist(5, "en", "imperial")).toBe("3.1 mi");
    expect(fmtDist(0.1, "en", "imperial", { fein: true })).toBe("328 ft");
  });

  it("Höhe, Temperatur, Geschwindigkeit", () => {
    expect(fmtHeight(1234.4, "metric")).toBe("1234 m");
    expect(fmtHeight(1000, "imperial")).toBe("3281 ft");
    expect(tempValue(20, "f")).toBe(68);
    expect(tempValue(-40, "f")).toBe(-40);
    expect(tempValue(20, "c")).toBe(20);
    expect(Math.round(speedValue(100, "imperial"))).toBe(62);
  });

  it("Locator", () => {
    expect(toLocator({ lat: 47.8, lon: 13.04 })).toBe("JN67MT");
    expect(toLocator({ lat: 47.86, lon: 13.02 })).toBe("JN67MU");
    expect(toLocator({ lat: -33.9, lon: 18.4 })).toBe("JF96EC");
  });

  it("Koordinaten in vier Formaten", () => {
    const p = { lat: 47.858833, lon: 13.109667 };
    expect(fmtCoord(p, "dm", dir)).toBe("47°51.530 N 13°06.580 O");
    expect(fmtCoord(p, "dd", dir)).toBe("47.85883 13.10967");
    expect(fmtCoord({ lat: 47.714444, lon: 13.109722 }, "dms", dir)).toBe(`47°42'52" N 13°06'35" O`);
    expect(fmtCoord(p, "loc", dir)).toBe("JN67NU");
    expect(fmtCoord({ lat: -33.9, lon: -70.65 }, "dd", dir)).toBe("-33.90000 -70.65000");
    expect(fmtCoord({ lat: -33.9, lon: -70.65 }, "dm", dir)).toBe("33°54.000 S 70°39.000 W");
  });
});
