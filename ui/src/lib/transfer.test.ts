import { describe, expect, it } from "vitest";
import { COMPRESSIONS, compressionFor, fileWindow, hasPastedText, isActive, pastedImage, percent, protocolLabel, rate, linkRate } from "./transfer";

describe("transfer", () => {
  it("Prozent und Zustand", () => {
    expect(percent({ done: 0, size: 0 })).toBe(0);
    expect(percent({ done: 512, size: 1024 })).toBe(50);
    expect(percent({ done: 1023, size: 1024 })).toBe(99);
    expect(percent({ done: 2000, size: 1024 })).toBe(100);
    expect(isActive("waiting")).toBe(true);
    expect(isActive("running")).toBe(true);
    expect(isActive("done")).toBe(false);
    expect(isActive("aborted")).toBe(false);
  });

  it("Geschwindigkeit erst ab einer Sekunde", () => {
    const start = { t: 10_000, done: 100 };
    expect(rate(start, 600, 10_999)).toBeNull();
    expect(rate(start, 1100, 12_000)).toBe(500);
    expect(rate(start, 50, 12_000)).toBe(0);
  });

  it("Kompression je Verfahren: DIDADIT ohne //COMP, Rückfall auf den Vorschlag", () => {
    expect(COMPRESSIONS.autobin).toEqual(["none", "zip", "huffman"]);
    expect(COMPRESSIONS.didadit).toEqual(["none", "zip"]);
    expect(COMPRESSIONS.yapp).toEqual(["none", "zip", "huffman"]);
    expect(compressionFor("yapp", "huffman", "zip")).toBe("huffman");
    expect(compressionFor("didadit", "zip", "none")).toBe("zip");
    expect(compressionFor("didadit", "huffman", "zip")).toBe("zip");
    expect(compressionFor("didadit", "huffman", "none")).toBe("none");
    // Gilt auch der Vorschlag nicht: Keine.
    expect(compressionFor("didadit", "huffman", "huffman")).toBe("none");
  });

  it("Anzeigename des Verfahrens", () => {
    expect(protocolLabel("autobin")).toBe("AutoBIN");
    expect(protocolLabel("didadit")).toBe("DIDADIT");
    expect(protocolLabel("yapp")).toBe("YAPP");
    expect(protocolLabel("7plus")).toBe("7plus");
  });
});

describe("linkRate", () => {
  it("ohne Messung: Funk-Datenrate des Ports, Vorgabe 1200 Baud", () => {
    const r = linkRate(null, undefined, 0);
    expect(r).toMatchObject({ measured: false, baud: 1200 });
    // 1024 B Nutzlast, 1088 B auf der Strecke: 1 s + 9,07 s → ca. 102 B/s
    expect(Math.round(r.rate)).toBe(102);
    const r96 = linkRate(null, 9600, 0);
    expect(r96.baud).toBe(9600);
    expect(Math.round(r96.rate)).toBe(480);
  });

  it("mit Messung: Grundzeit + Zeit je Byte über ein volles Fenster", () => {
    const r = linkRate({ rtt_base_ms: 50, rtt_per_byte_us: 10, window: 7, maxframe: 7, paclen: 256 }, 1200, 0);
    expect(r.measured).toBe(true);
    // 1792 B Nutzlast, 1904 B auf der Strecke: 50 + 19,04 ms
    expect(Math.round(r.rate)).toBe(Math.round(1792_000 / 69.04));
  });

  it("Digipeater verlängern die Frames, verkleinertes Fenster senkt die Rate", () => {
    const st = { rtt_base_ms: 1000, rtt_per_byte_us: 8333, window: 4, maxframe: 4, paclen: 256 };
    expect(linkRate(st, 1200, 2).rate).toBeLessThan(linkRate(st, 1200, 0).rate);
    expect(linkRate({ ...st, window: 1 }, 1200, 0).rate).toBeLessThan(linkRate(st, 1200, 0).rate);
  });
});

describe("fileWindow (wie file_window in file.rs)", () => {
  it("folgt der Zeit je Byte, mindestens 2, höchstens Fenster weniger eins", () => {
    expect(fileWindow(null, 256, 7)).toBe(2);
    expect(fileWindow(8333, 256, 7)).toBe(2);
    expect(fileWindow(1042, 256, 4)).toBe(3);
    expect(fileWindow(1042, 256, 7)).toBe(6);
    expect(fileWindow(5, 256, 7)).toBe(6);
    expect(fileWindow(5, 256, 1)).toBe(2);
    expect(fileWindow(4166, 128, 7)).toBe(6);
    expect(fileWindow(2083, 256, 7)).toBe(6);
    expect(fileWindow(4166, 256, 7)).toBe(4);
  });

  it("linkRate mit hamterm rechnet mit dem Dateifenster", () => {
    const st = { rtt_base_ms: 250, rtt_per_byte_us: 5, window: 4, maxframe: 4, paclen: 256 };
    // 3 statt 4 Blöcke je Umlauf
    // 768 B Nutzlast, 816 B auf der Strecke: 250 + 4,08 ms
    expect(linkRate(st, 1200, 0, true).rate).toBeCloseTo(768_000 / 254.08, 3);
  });
});

describe("pastedImage", () => {
  const blob = {} as Blob;
  const daten = (items: { kind: string; type: string }[], text = "") => ({
    items: items.map((i) => ({ ...i, getAsFile: () => blob })),
    getData: (f: string) => (f === "text/plain" ? text : ""),
  });

  it("liefert das erste Bild, sonst null; Text geht vor", () => {
    expect(pastedImage(daten([{ kind: "string", type: "text/html" }, { kind: "file", type: "image/png" }]))).toBe(blob);
    expect(pastedImage(daten([{ kind: "file", type: "application/pdf" }]))).toBeNull();
    expect(pastedImage(daten([{ kind: "file", type: "image/png" }], "Text"))).toBeNull();
    expect(pastedImage(null)).toBeNull();
    expect(hasPastedText(daten([], "Text"))).toBe(true);
    expect(hasPastedText(daten([{ kind: "file", type: "image/png" }]))).toBe(false);
    expect(hasPastedText(null)).toBe(false);
  });
});
