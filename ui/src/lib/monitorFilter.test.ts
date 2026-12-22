import { describe, expect, it } from "vitest";
import type { FrameSummary, MonitorEntry } from "./api";
import { withContentSwitch, detail, kindLabel, kindTitle, hexOf, pushEntry, visible, type MonitorOpts } from "./monitorFilter";

function sum(kind: string, category: FrameSummary["category"], o: Partial<FrameSummary> = {}): FrameSummary {
  return { src: "OE2WAO", dst: "OE1XBB-8", via: [], kind, category, ns: null, nr: null, pf: null, pid: null, len: 0, ...o };
}
function eintrag(kind: string, category: FrameSummary["category"], o: Partial<FrameSummary> = {}): MonitorEntry {
  return { time_ms: 1, port: 1, dir: "Rx", summary: sum(kind, category, o), text: "", raw: [] };
}
const debug: MonitorEntry = { time_ms: 2, port: 1, dir: "Debug", summary: null, text: "T1 abgelaufen", raw: [] };
const alle: MonitorOpts = { time: true, hex: false, info: true, ui: true, status: true, debug: true, filter: "" };

describe("visible", () => {
  const liste = [
    eintrag("I", "Info"),
    eintrag("UI", "Ui"),
    eintrag("RR", "Status"),
    eintrag("SABM", "Status"),
    eintrag("UA", "Status"),
    eintrag("DISC", "Status"),
    debug,
  ];
  it("Status-Frames aus: kein RR/SABM/UA/DISC, I und UI bleiben", () => {
    const k = visible(liste, { ...alle, status: false }).map((e) => e.summary?.kind ?? "DBG");
    expect(k).toEqual(["I", "UI", "DBG"]);
  });
  it("Debug aus: keine Debug-Einträge", () => {
    const r = visible(liste, { ...alle, debug: false });
    expect(r.some((e) => e.dir === "Debug")).toBe(false);
    expect(r).toHaveLength(6);
  });
  it("Info und UI aus: die Zeilen bleiben (nur der Inhalt entfällt)", () => {
    expect(visible(liste, { ...alle, info: false, ui: false })).toEqual(liste);
  });
  it("Filter trifft Quelle, Ziel und Digipeater, ohne Groß/Klein", () => {
    const q = eintrag("I", "Info", { src: "OE2XZR" });
    const z = eintrag("I", "Info", { dst: "OE2XZR-3" });
    const v = eintrag("UI", "Ui", { via: [["OE2XZR", true]] });
    const x = eintrag("I", "Info", { src: "DL1ABC" });
    const r = visible([q, z, v, x], { ...alle, filter: " oe2xzr " });
    expect(r).toEqual([q, z, v]);
  });
  it("Filter berücksichtigt den Text von Debug-Einträgen", () => {
    const d: MonitorEntry = { ...debug, text: "OE2XZR T3" };
    expect(visible([d, debug], { ...alle, filter: "oe2xzr" })).toEqual([d]);
  });
});

describe("withContentSwitch", () => {
  const voll = (kind: string, category: FrameSummary["category"]): MonitorEntry => ({
    ...eintrag(kind, category, { pid: 240, len: 5 }), text: "Hallo", raw: [72], plain: "Klartext", plain_missing: false,
  });
  it("Info aus: Kopf bleibt, Text, Klartext und Hex entfallen; UI und Status unberührt", () => {
    const i = voll("I", "Info");
    const r = withContentSwitch(i, { info: false, ui: true });
    expect(r.summary).toEqual(i.summary);
    expect(r).toMatchObject({ text: "", raw: [], plain_missing: false });
    expect(r.plain).toBeUndefined();
    expect(i.text).toBe("Hallo");
    for (const e of [voll("UI", "Ui"), voll("RR", "Status"), debug]) expect(withContentSwitch(e, { info: false, ui: true })).toBe(e);
  });
  it("UI aus: nur UI-Frames ohne Inhalt, immer dasselbe Objekt je Eintrag", () => {
    const u = voll("UI", "Ui");
    const r = withContentSwitch(u, { info: true, ui: false });
    expect(r.text).toBe("");
    expect(withContentSwitch(u, { info: true, ui: false })).toBe(r);
    const i = voll("I", "Info");
    expect(withContentSwitch(i, { info: true, ui: false })).toBe(i);
  });
});

describe("pushEntry", () => {
  it("hält höchstens max Einträge und verwirft die ältesten", () => {
    let l: MonitorEntry[] = [];
    for (let i = 0; i < 5003; i++) l = pushEntry(l, { ...debug, time_ms: i });
    expect(l).toHaveLength(5000);
    expect(l[0].time_ms).toBe(3);
    expect(l[4999].time_ms).toBe(5002);
  });
  it("verändert die übergebene Liste nicht", () => {
    const l = [debug];
    pushEntry(l, debug, 5);
    expect(l).toHaveLength(1);
  });
});

describe("Anzeigehilfen", () => {
  it("hexOf formatiert Bytes und kürzt lange Daten", () => {
    expect(hexOf([0, 15, 255])).toBe("00 0f ff");
    expect(hexOf(Array(100).fill(1), 4)).toBe("01 01 01 01 …");
  });
  it("detail fasst Folgenummern zusammen", () => {
    expect(detail(sum("I", "Info", { ns: 2, nr: 3, pf: "P", pid: 240, len: 5 }))).toBe("PID F0 · 5 B");
    expect(detail(sum("UI", "Ui", { pid: 0xcf, len: 9 }))).toBe("PID CF · 9 B");
    expect(detail(sum("RR", "Status", { nr: 3 }))).toBe("");
    expect(detail(sum("SABM", "Status", { pf: "P" }))).toBe("");
    // Kurzform: I<N(S)><N(R)>, S-Frames <Art><N(R)>, + Poll / - Final.
    expect(kindLabel(sum("SABM", "Status", { pf: "P" }))).toBe("SABM+");
    expect(kindLabel(sum("UA", "Status", { pf: "F" }))).toBe("UA-");
    expect(kindLabel(sum("I", "Info", { ns: 0, nr: 0, pid: 240, len: 5 }))).toBe("I00");
    expect(kindLabel(sum("I", "Info", { ns: 4, nr: 2, pid: 240, len: 5 }))).toBe("I42");
    expect(kindLabel(sum("I", "Info", { ns: 7, nr: 5, pf: "P", pid: 240, len: 5 }))).toBe("I75+");
    expect(kindLabel(sum("I", "Info", { ns: 5, nr: 0, pf: "F", pid: 240, len: 5 }))).toBe("I50-");
    expect(kindLabel(sum("RR", "Status", { nr: 3, pf: "F" }))).toBe("RR3-");
    expect(kindLabel(sum("REJ", "Status", { nr: 1, pf: "F" }))).toBe("REJ1-");
    expect(kindLabel(sum("UI", "Ui", { pid: 0xf0, len: 9 }))).toBe("UI");
    const tr = (k: string) => ({ mon_ns: "N(S)", mon_nr: "N(R)", mon_poll: "Poll", mon_final: "Final" })[k] ?? k;
    expect(kindTitle(sum("I", "Info", { ns: 7, nr: 5, pf: "P", pid: 240, len: 5 }), tr)).toBe("N(S) 7 · N(R) 5 · Poll");
    expect(kindTitle(sum("UI", "Ui", { pid: 0xf0, len: 9 }), tr)).toBe("");
  });
});
