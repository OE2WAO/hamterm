import { beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";

vi.mock("./api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  getSettings: vi.fn(),
  aprsMessages: vi.fn(() => Promise.resolve([])),
  aprsStations: vi.fn(() => Promise.resolve([])),
  aprsRoutes: vi.fn(() => Promise.resolve([])),
  aprsNetRelogin: vi.fn(() => Promise.resolve()),
  aprsNetStatus: vi.fn(() => Promise.resolve({ state: "off", addr: null, verified: false, retry_ms: null, missing: [] })),
}));

import {
  aprsMessages as fetchAprsMessages,
  aprsNetRelogin,
  aprsRoutes as fetchAprsRoutes,
  aprsStations as fetchAprsStations,
  getSettings,
  saveSettings,
  type AprsMsgRow,
  type Settings,
} from "./api";
import { aprsDefaults, aprsMessages, aprsRouteMap } from "./aprs";
import { applyEvent, changeSettings, loadSettings, notice, reloadAfterRestore, settings } from "./stores";

const basis = (): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
  ports: [],
  ui: { theme: "system", accent: "", colors: {}, font: "", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
});

/** Ein Speichern, das der Test von Hand abschließt. */
function offen() {
  let ok!: () => void;
  let fehler!: (e: unknown) => void;
  const p = new Promise<void>((res, rej) => {
    ok = res;
    fehler = rej;
  });
  return { p, ok, fehler };
}

const wartet = () => new Promise((r) => setTimeout(r, 0));

const zeile = (id: number, own_call: string): AprsMsgRow => ({
  id,
  own_call,
  peer: "DL1ABC",
  outgoing: false,
  text: "x",
  number: null,
  state: null,
  tries: 0,
  created_ms: id,
  last_tx_ms: null,
  done_ms: null,
  port: 1,
  read: false,
  bulletin: false,
});

describe("APRS-Nachrichten in der Oberfläche", () => {
  beforeEach(() => {
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    vi.mocked(fetchAprsMessages).mockClear();
    vi.mocked(fetchAprsStations).mockClear();
    vi.mocked(fetchAprsRoutes).mockReset().mockResolvedValue([]);
    vi.mocked(aprsNetRelogin).mockReset().mockResolvedValue(undefined);
    loadSettings({ ...basis(), aprs: { ...aprsDefaults(), profile: 1, ssid: 0 } });
    aprsMessages.set([]);
    aprsRouteMap.set({ call: "", routes: {} });
  });

  it("anderes APRS-Rufzeichen (SSID) lädt die Nachrichten neu, andere Änderungen nicht", async () => {
    vi.mocked(fetchAprsMessages).mockResolvedValueOnce([zeile(7, "OE2WAO-9")]);
    await changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: "dark" } }));
    expect(fetchAprsMessages).not.toHaveBeenCalled();
    await changeSettings((s) => ({ ...s, aprs: { ...s.aprs!, ssid: 9 } }));
    await wartet();
    expect(fetchAprsMessages).toHaveBeenCalledTimes(1);
    expect(get(aprsMessages).map((m) => m.id)).toEqual([7]);
  });

  it("Einspielen lädt den APRS-Stand neu", async () => {
    vi.mocked(getSettings).mockResolvedValueOnce(basis());
    vi.mocked(fetchAprsMessages).mockResolvedValueOnce([zeile(3, "OE2WAO")]);
    aprsMessages.set([zeile(1, "OE2WAO")]);
    await reloadAfterRestore();
    await wartet();
    expect(fetchAprsStations).toHaveBeenCalled();
    expect(get(aprsMessages).map((m) => m.id)).toEqual([3]);
  });

  it("Einspielen lädt die Umschalter neu und meldet NET neu an", async () => {
    vi.mocked(getSettings).mockResolvedValueOnce(basis());
    aprsRouteMap.set({ call: "OE2WAO", routes: { DL1ABC: "rf" } });
    vi.mocked(fetchAprsRoutes).mockResolvedValueOnce([["OE5XYZ", "net"]]);
    await reloadAfterRestore();
    await wartet();
    expect(get(aprsRouteMap)).toEqual({ call: "OE2WAO", routes: { OE5XYZ: "net" } });
    expect(aprsNetRelogin).toHaveBeenCalledTimes(1);
  });

  it("Einspielen: fehlgeschlagene NET-Anmeldung stört nicht", async () => {
    vi.mocked(getSettings).mockResolvedValueOnce(basis());
    vi.mocked(aprsNetRelogin).mockRejectedValueOnce("APRS ist aus");
    await expect(reloadAfterRestore()).resolves.toBeUndefined();
  });

  it("Ereignis AprsPeerDeleted entfernt das Gespräch und seinen Umschalter", () => {
    aprsMessages.set([zeile(1, "OE2WAO"), zeile(2, "OE2WAO-9")]);
    aprsRouteMap.set({ call: "OE2WAO", routes: { DL1ABC: "net", OE5XYZ: "rf" } });
    applyEvent({ type: "AprsPeerDeleted", own_call: "OE2WAO", peer: "DL1ABC" });
    expect(get(aprsMessages).map((m) => m.id)).toEqual([2]);
    expect(get(aprsRouteMap).routes).toEqual({ OE5XYZ: "rf" });
  });
});

describe("changeSettings", () => {
  beforeEach(() => {
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    notice.set(null);
    loadSettings(basis());
  });

  it("übernimmt die Änderung sofort und speichert sie", async () => {
    const r = await changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: "dark" } }));
    expect(r).toBe(true);
    expect(get(settings)?.ui.theme).toBe("dark");
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(vi.mocked(saveSettings).mock.calls[0][0].ui.theme).toBe("dark");
  });

  it("speichert nacheinander; nie ein älterer Stand nach einem neueren", async () => {
    const a = offen();
    vi.mocked(saveSettings).mockReturnValueOnce(a.p);
    const pa = changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: "light" } }));
    await wartet(); // das erste Speichern ist jetzt unterwegs
    const pb = changeSettings((s) => ({ ...s, ui: { ...s.ui, size: 16 } }));
    const pc = changeSettings((s) => ({ ...s, ui: { ...s.ui, size: 17 } }));
    await wartet();
    // Solange das erste Speichern läuft, startet kein zweites.
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(vi.mocked(saveSettings).mock.calls[0][0].ui).toMatchObject({ theme: "light", size: 14 });
    a.ok();
    await Promise.all([pa, pb, pc]);
    // Die wartenden Änderungen werden zu einem Speichern des neuesten Stands zusammengefasst.
    expect(saveSettings).toHaveBeenCalledTimes(2);
    const zweites = vi.mocked(saveSettings).mock.calls[1][0];
    expect(zweites.ui.theme).toBe("light");
    expect(zweites.ui.size).toBe(17);
    expect(get(settings)).toEqual(zweites);
  });

  it("bei Fehler zurück auf den zuletzt gespeicherten Stand, mit Hinweis", async () => {
    vi.mocked(saveSettings).mockRejectedValueOnce("Platte voll");
    const r = await changeSettings((s) => ({ ...s, monitor: { ...s.monitor, hex: true } }));
    expect(r).toBe(false);
    expect(get(settings)).toEqual(basis());
    expect(get(notice)?.key).toBe("notice_settings_save_failed");
    expect(get(notice)?.vars.error).toContain("Platte voll");
  });

  it("Rücksetzen geht auf den letzten erfolgreichen Stand, nicht auf den Start", async () => {
    await changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: "dark" } }));
    vi.mocked(saveSettings).mockRejectedValueOnce("kaputt");
    await changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: "light" } }));
    expect(get(settings)?.ui.theme).toBe("dark");
    // und danach funktioniert Speichern wieder
    expect(await changeSettings((s) => ({ ...s, ui: { ...s.ui, size: 15 } }))).toBe(true);
    expect(get(settings)?.ui).toMatchObject({ theme: "dark", size: 15 });
  });

  it("ein fehlgeschlagenes Speichern blockiert die Warteschlange nicht", async () => {
    const a = offen();
    vi.mocked(saveSettings).mockReturnValueOnce(a.p);
    const pa = changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: "light" } }));
    a.fehler("weg");
    expect(await pa).toBe(false);
    expect(await changeSettings((s) => ({ ...s, ui: { ...s.ui, size: 13 } }))).toBe(true);
    expect(get(settings)?.ui.size).toBe(13);
    expect(get(settings)?.ui.theme).toBe("system");
  });

  it("ohne geladene Einstellungen passiert nichts", async () => {
    settings.set(null);
    expect(await changeSettings((s) => s)).toBe(false);
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("loadSettings macht aus dem alten Farbschema auto system", () => {
    const s = basis();
    s.ui.theme = "auto";
    loadSettings(s);
    expect(get(settings)?.ui.theme).toBe("system");
    s.ui.theme = "kaputt";
    loadSettings(s);
    expect(get(settings)?.ui.theme).toBe("system");
  });
});
