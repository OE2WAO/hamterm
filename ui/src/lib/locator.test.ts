import { describe, expect, it } from "vitest";
import { locatorCenter, validLocator } from "./locator";

describe("validLocator", () => {
  it("akzeptiert 4, 6 und 8 Zeichen, auch klein", () => {
    for (const ok of ["JN67", "jn67mw", "JN67MW12", "RR99XX99"]) expect(validLocator(ok), ok).toBe(true);
  });
  it("lehnt falsche Längen und Zeichen ab", () => {
    for (const bad of ["", "JN6", "JN67M", "JN67MW1", "ZZ67MW", "JN67MZ", "JN67MW1A", "JN67MW123", " JN67"])
      expect(validLocator(bad), bad).toBe(false);
  });
});

describe("locatorCenter", () => {
  it("liefert die Mitte des Feldes", () => {
    const p = locatorCenter("JN67NT")!;
    expect(p.lat).toBeCloseTo(47.8125, 6);
    expect(p.lon).toBeCloseTo(13.125, 6);
    const q = locatorCenter("jn67")!;
    expect(q.lat).toBeCloseTo(47.5, 6);
    expect(q.lon).toBeCloseTo(13, 6);
    const r = locatorCenter("JN67NT55")!;
    expect(r.lat).toBeCloseTo(47.79167 + 5 / 240 + 1 / 480, 4);
    expect(r.lon).toBeCloseTo(13.08333 + 5 / 120 + 1 / 240, 4);
  });
  it("ungültig → null", () => {
    expect(locatorCenter("XX00")).toBeNull();
    expect(locatorCenter("")).toBeNull();
  });
});
