import { describe, expect, it } from "vitest";
import { portsFit } from "./portsFit";

describe("portsFit", () => {
  it("alle passen: kein „+N“ nötig", () => {
    expect(portsFit([100, 100, 100], 324, 50, 12)).toBe(3);
  });
  it("nicht alle: Platz für „+N“ bleibt frei", () => {
    // 100 + 12 + 100 + 12 + 50 = 274 passt, mit dem dritten nicht mehr.
    expect(portsFit([100, 100, 100], 300, 50, 12)).toBe(2);
    expect(portsFit([100, 100, 100], 120, 50, 12)).toBe(0);
  });
  it("ohne Layout (Breite 0) alle", () => {
    expect(portsFit([100, 100], 0, 50, 12)).toBe(2);
    expect(portsFit([], 300, 50, 12)).toBe(0);
  });
});
