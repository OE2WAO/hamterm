import { describe, expect, it } from "vitest";
import { findMatches, offsets, segments } from "./search";

describe("findMatches", () => {
  it("findet ohne Groß-/Kleinschreibung und ohne Überlappung", () => {
    expect(findMatches("Mail an OE2XZR, oe2xzr ok", "oe2xzr")).toEqual([
      [8, 14],
      [16, 22],
    ]);
    expect(findMatches("aaaa", "aa")).toEqual([
      [0, 2],
      [2, 4],
    ]);
  });

  it("leere Suche oder kein Treffer", () => {
    expect(findMatches("abc", "")).toEqual([]);
    expect(findMatches("abc", "x")).toEqual([]);
  });
});

describe("segments", () => {
  it("zerlegt einen Text mit laufender Nummer", () => {
    const r = findMatches("ab OE2 cd OE2", "oe2");
    expect(segments("ab OE2 cd OE2", 0, r, 5)).toEqual([
      { text: "ab ", hit: -1 },
      { text: "OE2", hit: 5 },
      { text: " cd ", hit: -1 },
      { text: "OE2", hit: 6 },
    ]);
  });

  it("Ausschnitt mit Versatz und Treffer über die Grenze", () => {
    // Gesamttext "xxOE2XZRyy", Ausschnitt "OE2" ab 2 (z. B. ein Rufzeichen-Link), Suche "2XZ".
    const r = findMatches("xxOE2XZRyy", "2xz");
    expect(segments("OE2", 2, r, 0)).toEqual([
      { text: "OE", hit: -1 },
      { text: "2", hit: 0 },
    ]);
    expect(segments("XZRyy", 5, r, 0)).toEqual([
      { text: "XZ", hit: 0 },
      { text: "Ryy", hit: -1 },
    ]);
  });

  it("ohne Treffer ein Stück, auch bei leerem Text", () => {
    expect(segments("abc", 0, [], 0)).toEqual([{ text: "abc", hit: -1 }]);
    expect(segments("", 0, [], 0)).toEqual([{ text: "", hit: -1 }]);
  });
});

describe("offsets", () => {
  it("summiert die Längen", () => {
    expect(offsets([{ value: "ab" }, { value: "" }, { value: "cde" }])).toEqual([0, 2, 2]);
  });
});
