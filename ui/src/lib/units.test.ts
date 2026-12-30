import { describe, expect, it } from "vitest";
import { fmtCoord, fmtDist, fmtHeight, speedValue, tempValue, toLocator, unitsOf } from "./units";

describe("Einheiten der Anzeige", () => {
  it("Vorgaben und Unbekanntes", () => {
    expect(unitsOf(null)).toEqual({ dist: "metric", temp: "c", coord: "dd" });
    expect(unitsOf({ dist_unit: "imperial", temp_unit: "f", coord_format: "loc" })).toEqual({ dist: "imperial", temp: "f", coord: "loc" });
    expect(unitsOf({ dist_unit: "x", temp_unit: "k", coord_format: "utm" } as never)).toEqual({ dist: "metric", temp: "c", coord: "dd" });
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

  it("Koordinaten in vier Formaten, Buchstaben immer N/S/E/W", () => {
    const p = { lat: 47.858833, lon: 13.109667 };
    expect(fmtCoord(p, "dm")).toBe("47°51.530 N 13°06.580 E");
    expect(fmtCoord(p, "dd")).toBe("47.85883, 13.10967");
    expect(fmtCoord({ lat: 47.714444, lon: 13.109722 }, "dms")).toBe(`47°42'52" N 13°06'35" E`);
    expect(fmtCoord(p, "loc")).toBe("JN67NU");
    expect(fmtCoord({ lat: -33.5, lon: -70.25 }, "dd")).toBe("-33.50000, -70.25000");
    expect(fmtCoord({ lat: 47.5, lon: -70.25 }, "dd")).toBe("47.50000, -70.25000");
    expect(fmtCoord({ lat: -0.000001, lon: 0 }, "dd")).toBe("0.00000, 0.00000");
    expect(fmtCoord({ lat: -33.9, lon: -70.65 }, "dm")).toBe("33°54.000 S 70°39.000 W");
  });

  it("ohne gespeicherten Wert gilt Dezimalgrad, gespeichertes dm bleibt", () => {
    expect(unitsOf(null).coord).toBe("dd");
    expect(unitsOf({}).coord).toBe("dd");
    expect(unitsOf({ coord_format: "dm" } as never).coord).toBe("dm");
  });
});
