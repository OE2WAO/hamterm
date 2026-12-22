import { describe, expect, it } from "vitest";
import { firstHop } from "./path";

describe("firstHop", () => {
  it("erster Knoten, Digis davor übersprungen", () => {
    expect(firstHop("V DB0ABC, v db0xyz oe2xgr, OE2XZR", "OE2XZR-8")).toBe("OE2XGR");
    expect(firstHop("OE2XZR, V DB0XYZ", "OE2XZR-8")).toBe("OE2XZR");
  });
  it("ohne Knoten: das Ziel", () => {
    expect(firstHop("", " oe2xzr-8 ")).toBe("OE2XZR-8");
    expect(firstHop("V DB0ABC", "OE2XZR-8")).toBe("OE2XZR-8");
    expect(firstHop("V", "OE2XZR-8")).toBe("OE2XZR-8");
  });
});
