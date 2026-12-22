import { beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";

vi.mock("./api", async (orig) => ({
  ...(await orig<typeof import("./api")>()),
  traceStart: vi.fn(),
  traceStop: vi.fn(),
}));

import { traceStart, traceStop } from "./api";
import type { TraceItem } from "./api";
import { lastError } from "./stores";
import {
  TRACE_MAX_BLOCKS,
  appendItems,
  applyTraceEvent,
  closeTrace,
  monitorTab,
  openTrace,
  pendingCount,
  traces,
} from "./trace";

const text = (from: string, t: string, time_ms = 0): TraceItem => ({ kind: "text", time_ms, from, text: t });
const sys = (s: "start" | "connect", from: string | null, time_ms = 0): TraceItem => ({ kind: "sys", time_ms, sys: s, from });

beforeEach(() => {
  traces.set([]);
  monitorTab.set(null);
  lastError.set(null);
  vi.mocked(traceStart).mockReset();
  vi.mocked(traceStop).mockReset();
});

describe("Spur", () => {
  it("Stücke derselben Seite werden zusammengefügt, Zeilenende beginnt neuen Block", () => {
    const b = appendItems([], [text("A", "Hal"), text("A", "lo\r"), text("A", "Wie\r"), text("B", "Gut\r\n")]);
    expect(b.map((x) => (x.kind === "text" ? x.text : ""))).toEqual(["Hallo\n", "Wie\n", "Gut\n"]);
  });

  it("Sys ist eigener Block, Grenze 5000", () => {
    const items: TraceItem[] = Array.from({ length: TRACE_MAX_BLOCKS + 1 }, (_, i) => ({
      kind: "sys",
      time_ms: i,
      sys: "gap",
      from: null,
    }));
    const b = appendItems([], items);
    expect(b.length).toBe(5000);
    expect(b[0].time_ms).toBe(1);
  });

  it("Ereignis vor der Antwort geht nicht verloren", async () => {
    let res!: (n: number) => void;
    vi.mocked(traceStart).mockReturnValue(new Promise<number>((r) => (res = r)));
    const p = openTrace(1, "A", "B");
    applyTraceEvent(7, [sys("start", "A"), text("A", "x\n")]);
    res(7);
    await p;
    const tr = get(traces).find((x) => x.id === 7)!;
    expect(tr.blocks.length).toBe(2);
    expect(tr.caller).toBe("A");
    expect(get(monitorTab)).toBe(7);
  });

  it("gleiches Paar umgekehrt öffnet keine zweite Spur", async () => {
    vi.mocked(traceStart).mockResolvedValue(3);
    await openTrace(1, "A", "B");
    await openTrace(1, "B", "A");
    expect(traceStart).toHaveBeenCalledTimes(1);
    expect(get(monitorTab)).toBe(3);
    expect(get(traces).length).toBe(1);
  });

  it("Schließen stoppt und wählt Monitor", async () => {
    vi.mocked(traceStart).mockResolvedValue(3);
    vi.mocked(traceStop).mockResolvedValue(undefined);
    await openTrace(1, "A", "B");
    await closeTrace(3);
    expect(traceStop).toHaveBeenCalledWith(3);
    expect(get(traces)).toEqual([]);
    expect(get(monitorTab)).toBeNull();
  });

  it("Schließen entfernt die Spur auch bei Fehler", async () => {
    vi.mocked(traceStart).mockResolvedValue(4);
    vi.mocked(traceStop).mockRejectedValue("kaputt");
    await openTrace(1, "A", "B");
    await closeTrace(4);
    expect(get(traces)).toEqual([]);
    expect(get(lastError)).toBe("kaputt");
  });

  it("Doppelklick vor der Antwort: nur ein Start, eine Spur", async () => {
    let res!: (n: number) => void;
    vi.mocked(traceStart).mockReturnValue(new Promise<number>((r) => (res = r)));
    const p1 = openTrace(1, "C", "D");
    const p2 = openTrace(1, "D", "C");
    res(11);
    await Promise.all([p1, p2]);
    expect(traceStart).toHaveBeenCalledTimes(1);
    expect(get(traces).map((x) => x.id)).toEqual([11]);
    expect(pendingCount()).toBe(0);
  });

  it("Ereignis ohne laufenden Start wird verworfen", async () => {
    applyTraceEvent(21, [text("A", "spät\n")]);
    expect(pendingCount()).toBe(0);
    vi.mocked(traceStart).mockResolvedValue(21);
    await openTrace(1, "E", "F");
    expect(get(traces).find((x) => x.id === 21)!.blocks).toEqual([]);
  });

  it("Puffer wird nach dem Start geleert, auch bei Fehler", async () => {
    let rej!: (e: unknown) => void;
    vi.mocked(traceStart).mockReturnValue(new Promise<number>((_, r) => (rej = r)));
    const p = openTrace(1, "G", "H");
    applyTraceEvent(31, [text("A", "x\n")]);
    expect(pendingCount()).toBe(1);
    rej("Zeitüberschreitung");
    await p;
    expect(pendingCount()).toBe(0);
    expect(get(lastError)).toBe("Zeitüberschreitung");
    expect(get(traces)).toEqual([]);
  });

  it("Ereignis für geschlossene Spur wird nicht gepuffert", async () => {
    vi.mocked(traceStart).mockResolvedValue(41);
    vi.mocked(traceStop).mockResolvedValue(undefined);
    await openTrace(1, "I", "J");
    await closeTrace(41);
    let res!: (n: number) => void;
    vi.mocked(traceStart).mockReturnValue(new Promise<number>((r) => (res = r)));
    const p = openTrace(1, "K", "L");
    applyTraceEvent(41, [text("I", "nachzügler\n")]);
    expect(pendingCount()).toBe(0);
    res(42);
    await p;
  });
});
