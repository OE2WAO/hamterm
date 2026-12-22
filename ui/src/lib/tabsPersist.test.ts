import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";

vi.mock("./api", async (orig) => ({
  ...(await orig<typeof import("./api")>()),
  loadTabs: vi.fn(() => Promise.resolve(null)),
  putTabs: vi.fn(() => Promise.resolve()),
}));

import { loadTabs, putTabs } from "./api";
import { startTabPersistence } from "./tabsPersist";
import {
  activeSession,
  addCommand,
  applyEvent,
  closeSession,
  delivered,
  drafts,
  resetTerminal,
  restoreTabs,
  sessions,
  setCommandSend,
  settings,
  tabsSnapshot,
  termStyleOverride,
  toggleTermStyle,
  transcriptMax,
  transcripts,
  type TabsSnapshot,
} from "./stores";

function oeffne(id: number, remote = "OE2XZR-8") {
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote, port: 4, via: ["OE2XGR"], incoming: false, ssid_auto: false, port_name: "AXUDP" });
  applyEvent({ type: "SessionState", id, state: "Connected", reason: null });
}

function einstellungen(terminal?: { restore_tabs: boolean; max_entries: number }) {
  settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [], ui: { theme: "system", lang: "de" }, terminal } as never);
}

describe("Tabs speichern und wiederherstellen", () => {
  beforeEach(() => {
    resetTerminal();
    einstellungen();
    vi.mocked(putTabs).mockClear();
    vi.mocked(loadTabs).mockReset();
    vi.mocked(loadTabs).mockResolvedValue(null);
  });
  let stop: (() => void) | null = null;
  afterEach(() => {
    stop?.();
    stop = null;
    vi.useRealTimers();
  });

  it("Schnappschuss und Wiederherstellen: getrennt, negative Kennung, Zustellstatus eingefroren", () => {
    oeffne(1);
    oeffne(2, "OE1XBB-8");
    applyEvent({ type: "SessionData", id: 1, text: "Willkommen\n" } as never);
    const a = addCommand(1, "L");
    setCommandSend(1, a, 7);
    delivered.update((d) => ({ ...d, "1:7": true }));
    addCommand(1, "R 3");
    drafts.update((d) => ({ ...d, 2: "halb getippt" }));
    activeSession.set(2);
    const snap = tabsSnapshot(Date.UTC(2026, 10, 24, 18, 0));
    expect(snap.tabs).toHaveLength(2);
    expect(snap.active).toBe(1);
    const cmds = snap.tabs[0].entries.filter((e) => e.k === "cmd");
    expect(cmds.map((e) => e.k === "cmd" && e.acked)).toEqual([true, false]);
    // Gestapelte Zeilen aus älteren Versionen.
    snap.tabs[0].entries.push({ k: "sys", key: "sys_restored", vars: { time: "x" }, time: 1 }, { k: "sys", key: "sys_restored", vars: { time: "y" }, time: 2 });

    resetTerminal();
    expect(restoreTabs(JSON.stringify(snap))).toBe(2);
    const l = get(sessions);
    expect(l.map((s) => [s.remote, s.state, s.id < 0])).toEqual([
      ["OE2XZR-8", "Disconnected", true],
      ["OE1XBB-8", "Disconnected", true],
    ]);
    expect(l[0].via).toEqual(["OE2XGR"]);
    expect(get(activeSession)).toBe(l[1].id);
    expect(get(drafts)[l[1].id]).toBe("halb getippt");
    const tr = get(transcripts)[l[0].id];
    expect(tr.some((e) => e.k === "out" && e.text.includes("Willkommen"))).toBe(true);
    // Kein „Tab wiederhergestellt“ mehr (auch alte gestapelte Zeilen fallen weg).
    expect(tr.some((e) => e.k === "sys" && e.key === "sys_restored")).toBe(false);
    // Neue Befehle bekommen Kennungen jenseits der wiederhergestellten.
    const maxUid = Math.max(...tr.filter((e) => e.k === "cmd").map((e) => (e.k === "cmd" ? e.uid : 0)));
    expect(addCommand(l[0].id, "neu")).toBeGreaterThan(maxUid);
  });

  it("merkt sich den Anzeigestil je Tab über den Neustart", () => {
    oeffne(1);
    oeffne(2, "OE1XBB-8");
    toggleTermStyle(1, "messenger");
    const snap = tabsSnapshot();
    expect(snap.tabs.map((t) => t.style)).toEqual(["simple", undefined]);
    resetTerminal();
    expect(restoreTabs(JSON.stringify(snap))).toBe(2);
    const [a, b] = get(sessions);
    expect(get(termStyleOverride)[a.id]).toBe("simple");
    expect(get(termStyleOverride)[b.id]).toBeUndefined();
    // Unbekannter Stil wird übergangen.
    resetTerminal();
    restoreTabs(JSON.stringify({ ...snap, tabs: [{ ...snap.tabs[0], style: "bunt" }] }));
    expect(get(termStyleOverride)).toEqual({});
  });

  it("Umschalten des Stils wird sofort übergeben", async () => {
    oeffne(1);
    stop = await startTabPersistence(60_000);
    await Promise.resolve();
    vi.mocked(putTabs).mockClear();
    toggleTermStyle(1, "messenger");
    await Promise.resolve();
    expect(putTabs).toHaveBeenCalledTimes(1);
    expect(JSON.parse(vi.mocked(putTabs).mock.calls[0][0] as string).tabs[0].style).toBe("simple");
  });

  it("Unbrauchbares wird ignoriert", () => {
    expect(restoreTabs("{kaputt")).toBe(0);
    expect(restoreTabs(JSON.stringify({ v: 2, tabs: [] }))).toBe(0);
    const snap = { v: 1, saved_ms: 0, active: null, tabs: [{ remote: 5 }, { local: "A", remote: "B", port: 1, via: "x", hops: null, draft: 3, entries: [{ k: "out", text: "ok", time: 1 }, { k: "?", time: 1 }, null] }] };
    expect(restoreTabs(JSON.stringify(snap))).toBe(1);
    const s = get(sessions)[0];
    expect(s.via).toEqual([]);
    expect(get(transcripts)[s.id].filter((e) => e.k !== "sys")).toEqual([{ k: "out", text: "ok", time: 1 }]);
  });

  it("Einträge je Tab folgen der Einstellung (begrenzt auf 100 bis 20000)", () => {
    einstellungen({ restore_tabs: true, max_entries: 150 });
    expect(transcriptMax()).toBe(150);
    oeffne(1);
    for (let i = 0; i < 200; i++) addCommand(1, `c${i}`);
    expect(get(transcripts)[1]).toHaveLength(150);
    einstellungen({ restore_tabs: true, max_entries: 5 });
    expect(transcriptMax()).toBe(100);
    einstellungen({ restore_tabs: true, max_entries: 999999 });
    expect(transcriptMax()).toBe(20000);
    einstellungen();
    expect(transcriptMax()).toBe(1500);
  });

  it("stellt beim Start wieder her und übergibt Änderungen gedrosselt", async () => {
    vi.useFakeTimers();
    const snap: TabsSnapshot = { v: 1, saved_ms: 1, active: 0, tabs: [{ local: "OE2WAO-1", remote: "OE2XZR-8", port: 4, via: [], incoming: false, hops: [], draft: "", entries: [] }] };
    vi.mocked(loadTabs).mockResolvedValue(JSON.stringify(snap));
    stop = await startTabPersistence(2000);
    expect(get(sessions)).toHaveLength(1);
    oeffne(5);
    await Promise.resolve();
    addCommand(5, "a");
    vi.advanceTimersByTime(1000);
    addCommand(5, "b");
    vi.advanceTimersByTime(1000);
    // Neuer Tab sofort, die Befehle gedrosselt danach.
    expect(putTabs).toHaveBeenCalledTimes(2);
    const gesendet = JSON.parse(vi.mocked(putTabs).mock.calls[1][0]) as TabsSnapshot;
    expect(gesendet.tabs.map((t) => t.remote)).toEqual(["OE2XZR-8", "OE2XZR-8"]);
    expect(gesendet.tabs[1].entries.filter((e) => e.k === "cmd")).toHaveLength(2);
  });

  it("Tab schließen wird sofort übergeben, Wiedereinschalten merkt den Stand vor", async () => {
    vi.useFakeTimers();
    oeffne(1);
    oeffne(2);
    stop = await startTabPersistence(2000);
    vi.mocked(putTabs).mockClear();
    closeSession(1);
    await Promise.resolve();
    expect(putTabs).toHaveBeenCalledTimes(1);
    expect((JSON.parse(vi.mocked(putTabs).mock.calls[0][0]) as TabsSnapshot).tabs).toHaveLength(1);
    // Zustand/Statistik ohne neue Tabs: gedrosselt, nicht sofort.
    vi.mocked(putTabs).mockClear();
    applyEvent({ type: "SessionState", id: 2, state: "Disconnected", reason: null });
    expect(putTabs).not.toHaveBeenCalled();
    vi.advanceTimersByTime(2000);
    expect(putTabs).toHaveBeenCalledTimes(1);
    vi.mocked(putTabs).mockClear();
    einstellungen({ restore_tabs: false, max_entries: 1500 });
    einstellungen({ restore_tabs: true, max_entries: 1500 });
    await Promise.resolve();
    expect(putTabs).toHaveBeenCalledTimes(1);
  });

  it("ausgeschaltet: nichts übergeben", async () => {
    vi.useFakeTimers();
    einstellungen({ restore_tabs: false, max_entries: 1500 });
    stop = await startTabPersistence(2000);
    oeffne(1);
    addCommand(1, "x");
    vi.advanceTimersByTime(5000);
    expect(putTabs).not.toHaveBeenCalled();
  });
});
