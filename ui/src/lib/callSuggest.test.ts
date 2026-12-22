import { describe, expect, it } from "vitest";
import { buildSuggestions, recentOutgoing, suggestPort } from "./callSuggest";
import type { LogEntry, Station } from "./api";

function log(remote: string, started_ms: number, incoming = false): LogEntry {
  return {
    id: started_ms,
    started_ms,
    connected_ms: null,
    ended_ms: null,
    local: "OE2WAO",
    remote,
    via: [],
    visits: [],
    incoming,
    port_id: 1,
    port_name: "HAMNET",
    rx_bytes: 0,
    tx_bytes: 0,
    end: "Local",
  };
}

function station(call: string, name = "", preferred_port: number | null = null): Station {
  return { call, name, preferred_port } as Station;
}

describe("suggestPort", () => {
  const mit = (e: LogEntry, p: Partial<LogEntry>): LogEntry => ({ ...e, ...p });
  it("letzte zustande gekommene ausgehende Verbindung zu genau diesem Rufzeichen", () => {
    const l = [
      mit(log("OE2XZR", 1), { port_id: 2, connected_ms: 1 }),
      // späterer Versuch über SIM ohne Verbindung zählt nicht
      mit(log("OE2XZR", 5), { port_id: 1, connected_ms: null }),
      // andere Station (andere SSID) und eingehend zählen nicht
      mit(log("OE2XZR-8", 6), { port_id: 3, connected_ms: 6 }),
      mit(log("OE2XZR", 7, true), { port_id: 4, connected_ms: 7 }),
    ];
    expect(suggestPort("oe2xzr", l, [])).toBe(2);
    expect(suggestPort("OE2XZR-8", l, [])).toBe(3);
    expect(suggestPort("OE9ZZZ", l, [])).toBeNull();
    expect(suggestPort("", l, [])).toBeNull();
  });

  it("bevorzugter Port aus dem Stationsverzeichnis geht vor", () => {
    const l = [mit(log("OE2XZR", 1), { port_id: 2, connected_ms: 1 })];
    expect(suggestPort("OE2XZR", l, [station("OE2XZR", "", 9)])).toBe(9);
    expect(suggestPort("OE2XZR", l, [station("OE2XZR")])).toBe(2);
  });
});

describe("recentOutgoing", () => {
  it("liefert ausgehende Rufzeichen, neueste zuerst, ohne Doppelte", () => {
    const l = [log("OE2XZR-8", 1), log("OE1XBB-8", 3), log("oe2xzr-8", 5), log("DB0ABC", 4, true)];
    expect(recentOutgoing(l)).toEqual(["OE2XZR-8", "OE1XBB-8"]);
  });

  it("begrenzt auf acht", () => {
    const l = Array.from({ length: 12 }, (_, i) => log(`OE${i}X`, i));
    expect(recentOutgoing(l)).toHaveLength(8);
    expect(recentOutgoing(l)[0]).toBe("OE11X");
  });
});

describe("buildSuggestions", () => {
  const recent = ["OE2XZR-8", "OE1XBB-8", "OE2XGR"];

  it("ohne Eingabe nur die zuletzt angerufenen", () => {
    expect(buildSuggestions("", recent, [station("OE5XYZ")]).map((s) => s.call)).toEqual(recent);
  });

  it("beim Tippen zuerst passende zuletzt angerufene, dann Stationen ohne Doppelte", () => {
    const st = [station("OE2XGR", "Gaisberg", 2), station("OE2XAB", "Test", null)];
    const r = buildSuggestions("oe2", recent, st);
    expect(r.map((s) => s.call)).toEqual(["OE2XZR-8", "OE2XGR", "OE2XAB"]);
    expect(r[1]).toMatchObject({ name: "Gaisberg", port: 2, recent: true });
    expect(r[2]).toMatchObject({ recent: false });
  });

  it("lässt das vollständig eingegebene Rufzeichen weg", () => {
    expect(buildSuggestions("OE2XZR-8", recent, []).map((s) => s.call)).toEqual([]);
  });
});
