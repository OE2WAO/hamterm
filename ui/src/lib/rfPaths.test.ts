import { describe, expect, it } from "vitest";
import { rfView, rfWeight, type HeardPath } from "./rfPaths";

const A = { lat: 47.8, lon: 13 };
const B = { lat: 47.9, lon: 13.1 };
const own = { lat: 47.7, lon: 13 };
const orte: Record<string, { lat: number; lon: number }> = { IG1: { lat: 48, lon: 13 }, DIGI: { lat: 47.5, lon: 13 } };
const locate = (n: string | null) => (n === null ? own : (orte[n] ?? null));
const p = (pos: HeardPath["pos"], digis: string[], gate: string | null, count = 1): HeardPath => ({ pos, digis, gate, count, last_ms: 0 });

describe("Funkwege", () => {
  it("Linie zum Empfänger, vom Digi gestrichelt weiter; Liste nennt nur, wer die Station selbst hörte", () => {
    const v = rfView([p(A, [], "IG1", 3), p(B, ["DIGI"], "IG1"), p(A, [], null)], locate, [A, B]);
    expect(v.segments).toEqual([
      { from: A, to: orte.IG1, relay: false, count: 3 },
      { from: B, to: orte.DIGI, relay: false, count: 1 },
      { from: orte.DIGI, to: orte.IG1, relay: true, count: 1 },
      { from: A, to: own, relay: false, count: 1 },
    ]);
    expect(v.hearers.map((h) => [h.name, h.count])).toEqual([["IG1", 3], ["DIGI", 1], [null, 1]]);
    expect(v.hearers[0]!.km).toBeCloseTo(22.2, 0);
    expect(v.names).toEqual(["IG1", "DIGI"]);
  });

  it("Empfänger ohne Position: in der Liste, Linie gestrichelt zum nächsten bekannten", () => {
    const v = rfView([p(A, ["NIX"], "IG1")], locate, [A]);
    expect(v.segments).toEqual([{ from: A, to: orte.IG1, relay: true, count: 1 }]);
    expect(v.hearers).toEqual([{ name: "NIX", count: 1, km: null }]);
  });

  it("Ballon: Empfänger ohne eigenen Standort steht am Gateway desselben Rufzeichens", () => {
    const v = rfView([{ ...p(A, [], "NIX-12", 2), near: "IG1" }, { ...p(A, [], "DIGI"), near: "IG1" }], locate, [A]);
    expect(v.segments).toEqual([
      { from: A, to: orte.IG1, relay: false, count: 2 },
      { from: A, to: orte.DIGI, relay: false, count: 1 },
    ]);
    expect(v.hearers.map((h) => h.name)).toEqual(["NIX-12", "DIGI"]);
    expect(v.hearers[0]!.km).toBeCloseTo(22.2, 0);
    expect(v.names).toEqual(["NIX-12", "IG1", "DIGI"]);
  });

  it("verworfene Positionen (nicht auf der Karte) bekommen keine Linie", () => {
    expect(rfView([p(B, [], "IG1")], locate, [A])).toEqual({ segments: [], hearers: [], names: [] });
  });

  it("Breite wächst mit der Zahl der Baken, höchstens 3 px", () => {
    expect(rfWeight(1)).toBe(1);
    expect(rfWeight(8)).toBeCloseTo(2.2, 5);
    expect(rfWeight(5000)).toBe(3);
  });
});
