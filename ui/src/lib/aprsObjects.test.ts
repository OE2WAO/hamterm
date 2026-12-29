import { describe, expect, it } from "vitest";
import type { AprsStation, OwnObject } from "./api";
import { cleanName, freeName, nameOwner, ownNameTaken, raisesAlarm } from "./aprsObjects";

describe("eigene Objekte", () => {
  it("Name: Großschreibung, Umlaute, verbotene Zeichen, höchstens 9 Zeichen", () => {
    expect(cleanName("Übung_1!*")).toBe("UEBUNG1");
    expect(cleanName("Sammelplatz")).toBe("SAMMELPLA");
  });

  it("freier Name zählt hoch und bleibt kurz genug", () => {
    expect(freeName("GEFAHR", () => false)).toBe("GEFAHR");
    const belegt = ["ERSTEHILF", "ERSTEHIL2"];
    expect(freeName("ERSTEHILF", (n) => belegt.includes(n))).toBe("ERSTEHIL3");
  });

  it("Namen anderer Stationen gehören ihnen, eigene mit anderer SSID nicht", () => {
    const s = (name: string, kind: object) => ({ name, kind }) as unknown as AprsStation;
    const m = new Map([
      ["obj:RELAIS", s("RELAIS", { type: "Object", from: "OE0AAA-10" })],
      ["obj:WASSER", s("WASSER", { type: "Object", from: "OE2WAO-7" })],
      ["OE0XBB", s("OE0XBB", { type: "Station" })],
    ]);
    expect(nameOwner(m, "RELAIS", "OE2WAO")).toBe("OE0AAA-10");
    expect(nameOwner(m, "WASSER", "OE2WAO")).toBeNull();
    expect(nameOwner(m, "OE0XBB", "OE2WAO")).toBe("OE0XBB");
  });

  it("beendete eigene Objekte geben den Namen frei", () => {
    const o = (id: number, name: string, state: string) => ({ id, name, state }) as OwnObject;
    const l = [o(1, "A", "running"), o(2, "B", "done"), o(3, "C", "ending")];
    expect(["A", "B", "C"].map((n) => ownNameTaken(l, n, null))).toEqual([true, false, true]);
    expect(ownNameTaken(l, "A", 1)).toBe(false);
  });

  it("Notfallsymbol und Kennungen lösen Alarm aus", () => {
    expect(raisesAlarm("\\!", "")).toBe(true);
    expect(raisesAlarm("/o", "Lage !em!")).toBe(true);
    expect(raisesAlarm("/o", "Achtung!")).toBe(false);
  });
});
