import { describe, expect, it } from "vitest";
import type { FrameSummary, MonitorEntry } from "./api";
import { copyText, hamtermBlock, tncHead, tncLines, timeOf, type FormatOpts } from "./monitorFormat";
import { hexOf } from "./monitorFilter";

const sum = (o: Partial<FrameSummary> = {}): FrameSummary => ({
  src: "OE2XZR",
  dst: "OE2WAO",
  via: [],
  kind: "I",
  category: "Info",
  ns: 4,
  nr: 2,
  pf: "P",
  pid: 0xf0,
  len: 12,
  ...o,
});

const entry = (o: Partial<MonitorEntry> = {}): MonitorEntry => ({
  time_ms: 1_700_000_000_000,
  port: 1 as MonitorEntry["port"],
  dir: "Rx",
  summary: sum(),
  text: "Hallo",
  raw: [1, 2, 255],
  ...o,
});

const opts = (o: Partial<FormatOpts> = {}): FormatOpts => ({
  showTime: true,
  showHex: false,
  showDetails: false,
  portName: () => "P1",
  plainLabel: "Klartext",
  plainMissing: "Verlauf fehlt",
  ...o,
});

describe("tncHead", () => {
  const t = timeOf(entry());
  it("I-Frame mit Digi", () => {
    const e = entry({ summary: sum({ via: [["OE2XNF", true]] }) });
    expect(tncHead(e, opts())).toBe(`${t} P1: OE2XZR>OE2WAO,OE2XNF* <I42+>:`);
  });
  it("RR ohne Text ohne Doppelpunkt", () => {
    const e = entry({ summary: sum({ kind: "RR", ns: null, nr: 3, pf: "F", pid: null, len: 0 }), text: "" });
    expect(tncHead(e, opts())).toMatch(/<RR3->$/);
  });
  it("Details nur bei I/UI", () => {
    const ui = entry({ summary: sum({ kind: "UI", ns: null, nr: null, pf: null }) });
    expect(tncHead(ui, opts({ showDetails: true }))).toContain("<UI pid=F0 len=12>:");
    const rr = entry({ summary: sum({ kind: "RR", pid: null }), text: "" });
    expect(tncHead(rr, opts({ showDetails: true }))).not.toContain("pid=");
  });
  it("ohne Zeit und Port", () => {
    expect(tncHead(entry(), opts({ showTime: false, portName: () => null }))).toMatch(/^OE2XZR>/);
  });
  it("Debug", () => {
    const e = entry({ dir: "Debug", summary: null, text: "Hallo" });
    expect(tncHead(e, opts({ portName: () => null }))).toBe(`${t} *** Hallo`);
  });
  it("ohne summary", () => {
    const e = entry({ summary: null });
    expect(tncHead(e, opts({ portName: () => null }))).toBe(`${t} ?`);
  });
});

describe("timeOf und leerer Port", () => {
  it("HH:MM:SS mit führenden Nullen", () => {
    expect(timeOf(entry({ time_ms: new Date(2026, 11, 8, 0, 5, 9).getTime() }))).toBe("00:05:09");
    expect(timeOf(entry({ time_ms: new Date(2026, 11, 8, 23, 59, 1).getTime() }))).toBe("23:59:01");
  });
  it("leerer Portname wie kein Port", () => {
    expect(tncHead(entry(), opts({ showTime: false, portName: () => "" }))).toMatch(/^OE2XZR>/);
    const l = hamtermBlock([entry()], opts({ showTime: false, portName: () => "" }))[0];
    expect(l.startsWith("◀")).toBe(true);
  });
});

describe("tncLines", () => {
  const o = opts({ showTime: false, portName: () => null });
  it("mehrzeiliger Text", () => {
    const l = tncLines(entry({ text: "a\nb" }), o);
    expect(l.slice(1)).toEqual(["a", "b"]);
  });
  it("abschliessende Umbrueche und CR", () => {
    expect(tncLines(entry({ text: "a\r\nb\r" }), o).slice(1)).toEqual(["a", "b"]);
    expect(tncLines(entry({ text: "a\rb\n\n" }), o).slice(1)).toEqual(["a", "b"]);
  });
  it("Text nur aus Zeilenende: kein Doppelpunkt, keine Textzeile", () => {
    const l = tncLines(entry({ text: "\r" }), o);
    expect(l).toHaveLength(1);
    expect(l[0]).toMatch(/<I42\+>$/);
  });
  it("ohne summary folgt der Text", () => {
    expect(tncLines(entry({ summary: null, text: "x\ny" }), o)).toEqual(["?", "x", "y"]);
  });
  it("Klartext und Hex", () => {
    const e = entry({ plain: "x" });
    expect(tncLines(e, o)).toContain("Klartext x");
    expect(tncLines(entry({ plain_missing: true }), o)).toContain("Verlauf fehlt");
    const l = tncLines(entry(), opts({ ...o, showHex: true }));
    expect(l[l.length - 1]).toBe(hexOf([1, 2, 255]));
    const d = tncLines(entry({ dir: "Debug", summary: null }), opts({ ...o, showHex: true }));
    expect(d).not.toContain(hexOf([1, 2, 255]));
  });
});

describe("hamtermBlock", () => {
  const o = opts({ portName: () => null });
  const a = entry({ dir: "Tx", summary: sum({ via: [["OE2XNF", true]] }) });
  const b = entry({ dir: "Rx", summary: sum({ src: "A", dst: "B", kind: "RR", ns: null, nr: 1, pf: null }), text: "" });
  it("Spalten fluchten, Richtung, Digis, kein Leerzeichen am Ende", () => {
    const [x, y] = hamtermBlock([a, b], o);
    expect(x).toContain("▶");
    expect(y).toContain("◀");
    expect(x).toContain(" via OE2XNF*");
    expect(x.indexOf("I42+")).toBe(y.indexOf("RR1"));
    for (const z of [x, y]) expect(z).toBe(z.trimEnd());
  });
  it("Port-Spalte aufgefuellt, Art fluchtet", () => {
    const names = new Map<MonitorEntry, string>([
      [a, "P1"],
      [b, "LONGPORT"],
    ]);
    const [x, y] = hamtermBlock([a, b], opts({ portName: (e) => names.get(e) ?? null }));
    expect(x).toContain("P1        ");
    expect(x.indexOf("I42+")).toBe(y.indexOf("RR1"));
  });
  it("Folgezeilen eingerueckt", () => {
    const [x, y] = hamtermBlock([entry({ text: "ab\ncd" })], o);
    expect(y).toBe(" ".repeat(x.indexOf("ab")) + "cd");
  });
  it("ohne Port und Zeit beginnt mit Richtung", () => {
    const [x] = hamtermBlock([a], opts({ showTime: false, portName: () => null }));
    expect(x.startsWith("▶")).toBe(true);
  });
  it("Details hinter dem Text", () => {
    const [x] = hamtermBlock([entry()], opts({ showDetails: true, portName: () => null }));
    expect(x).toMatch(/Hallo {2}PID F0 · 12 B$/);
  });
  it("Klartext und Hex eingerueckt", () => {
    const l = hamtermBlock([entry({ plain: "kl" })], opts({ showHex: true, portName: () => null }));
    const col = l[0].indexOf("Hallo");
    expect(l[1]).toBe(" ".repeat(col) + "Klartext kl");
    expect(l[2]).toBe(" ".repeat(col) + hexOf([1, 2, 255]));
  });
  it("Debug", () => {
    const [x] = hamtermBlock([entry({ dir: "Debug", summary: null, text: "hi" })], o);
    expect(x).toMatch(/⚙ {2}hamterm {2}DBG {2}hi$/);
  });
});

describe("copyText", () => {
  it("verbindet mit \\n ohne Ende", () => {
    const o = opts({ portName: () => null });
    for (const f of ["hamterm", "tnc"] as const) {
      const s = copyText([entry(), entry()], f, o);
      expect(s.endsWith("\n")).toBe(false);
      expect(s).toContain("\n");
    }
    expect(copyText([], "tnc", o)).toBe("");
    expect(copyText([], "hamterm", o)).toBe("");
  });
});
