import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("./lib/api", () => ({
  getSettings: vi.fn(() => new Promise(() => {})),
  saveSettings: vi.fn(() => Promise.resolve()),
  onEngineEvent: vi.fn(() => Promise.resolve(() => {})),
  startupNotes: vi.fn(() => Promise.resolve([] as string[])),
  onMailEvent: vi.fn(() => Promise.resolve(() => {})),
  onWinlinkEvent: vi.fn(() => Promise.resolve(() => {})),
  onSettingsChanged: vi.fn(() => Promise.resolve(() => {})),
  mailStatus: vi.fn(() => new Promise(() => {})),
  mailOverview: vi.fn(() => Promise.resolve([])),
  updateStatus: vi.fn(() => Promise.resolve({ acknowledged: true, last_ok_ms: null, newer: null, skipped: false })),
  requestAttention: vi.fn(() => Promise.resolve()),
  setUnreadTitle: vi.fn(() => Promise.resolve()),
  showNotification: vi.fn(() => Promise.resolve()),
}));

const leereEinstellungen = (call: string): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 },
  calls: call
    ? [{ call, name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }]
    : [],
  ports: [],
  ui: { theme: "auto", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
});

// Nur Platzhalter: die Karte selbst prüft AprsView.test.ts.
vi.mock("./components/aprs/AprsView.svelte", () => ({ default: () => {} }));
vi.mock("./components/stations/StationsView.svelte", () => ({
  default: (anchor: ChildNode) => {
    const el = document.createElement("section");
    el.dataset.view = "stations";
    anchor.before(el);
  },
}));

import App from "./App.svelte";
import { ackEmergency, emergencies } from "./lib/aprsEmergency";
import * as klang from "./lib/notify";
import { getSettings, onEngineEvent, onMailEvent, onSettingsChanged, onWinlinkEvent, requestAttention, showNotification, startupNotes, updateStatus, type MailStatus, type Settings, type WinlinkStatus } from "./lib/api";
import { mailState } from "./lib/mail";
import { setLang } from "./lib/i18n";
import { notice, settings, settingsPanel, view } from "./lib/stores";

describe("App", () => {
  beforeEach(() => {
    setLang("de");
    view.set("terminal");
    settings.set(null);
    vi.mocked(onEngineEvent).mockClear();
  });

  it("zeigt Rahmen mit Marke, Navigation und Statusleiste", () => {
    const target = document.createElement("div");
    const app = mount(App, { target });
    expect(target.querySelector(".brand")?.textContent).toContain("hamterm");
    expect(target.querySelector("nav.rail")).not.toBeNull();
    expect(target.querySelector("footer.statusbar")).not.toBeNull();
    unmount(app);
  });

  it("fragt einmal nach der Updateprüfung, solange sie unbeantwortet und eingeschaltet ist", async () => {
    vi.mocked(updateStatus).mockResolvedValueOnce({ acknowledged: false, last_ok_ms: null, newer: null, skipped: false });
    const target = document.createElement("div");
    const app = mount(App, { target });
    for (let i = 0; i < 6; i++) await tick();
    const frage = () => target.querySelector('[data-testid="update-bar"]');
    expect(frage()).toBeNull();
    settings.set(leereEinstellungen("OE2WAO"));
    await tick();
    expect(frage()).not.toBeNull();
    settings.set({ ...leereEinstellungen("OE2WAO"), update: { check: false } });
    await tick();
    expect(frage()).toBeNull();
    unmount(app);
  });

  it("Alle Navigationspunkte aktiv (Mail seit Phase 3)", () => {
    const target = document.createElement("div");
    const app = mount(App, { target });
    const knoepfe = [...target.querySelectorAll<HTMLButtonElement>(".rail button")];
    const off = knoepfe.filter((b) => b.disabled).map((b) => b.textContent?.trim());
    expect(off).toEqual([]);
    // Reihenfolge wie in Phase 1, neue Einträge an ihrem Platz; Optionen unten.
    expect(knoepfe.map((b) => b.textContent?.trim())).toEqual([
      "Terminal",
      "Monitor",
      "Mail",
      "APRS",
      "Kontakte",
      "Logbuch",
      "Optionen",
    ]);
    const optionen = knoepfe.find((b) => b.textContent?.trim() === "Optionen");
    expect(optionen?.disabled).toBe(false);
    unmount(app);
  });

  it("Navigation wechselt die Ansicht", async () => {
    const target = document.createElement("div");
    const app = mount(App, { target });
    [...target.querySelectorAll<HTMLButtonElement>(".rail button")]
      .find((b) => b.textContent?.trim() === "Monitor")!
      .click();
    await tick();
    expect(get(view)).toBe("monitor");
    unmount(app);
  });

  it("Ereignis mail setzt den Mail-Zustand (Zähler in der Navigation)", async () => {
    mailState.set(null);
    const target = document.createElement("div");
    const app = mount(App, { target });
    flushSync();
    const cb = vi.mocked(onMailEvent).mock.calls.at(-1)![0] as (s: MailStatus) => void;
    cb({
      running: false,
      last_ok_ms: 1,
      last_report: { new_personal: 2, new_board: 0, sent: 0, deleted: 0, errors: [], finished_ms: 1 },
      counts: { inbox_unread: 2, outbox: 0, boards: [] },
      enabled: true,
      has_password: true,
      note: null,
    });
    await tick();
    expect(get(mailState)?.counts.inbox_unread).toBe(2);
    expect(target.querySelector(".rail .badge")?.textContent).toBe("2");
    unmount(app);
  });

  it("APRS-Notfall schaltet auf die Karte, läutet und lässt offene Formulare stehen", async () => {
    vi.useFakeTimers();
    const ton = vi.spyOn(klang, "notfallTon").mockImplementation(() => {});
    emergencies.set([]);
    const s = leereEinstellungen("OE2WAO");
    settings.set(s);
    view.set("stations");
    const target = document.createElement("div");
    const app = mount(App, { target });
    flushSync();
    const formular = target.querySelector('[data-view="stations"]');
    expect(formular).not.toBeNull();
    const cb = vi.mocked(onEngineEvent).mock.calls.at(-1)![0] as (e: unknown) => void;
    const alert = {
      key: "OE0BBB-9", name: "OE0BBB-9", from: "OE0BBB-9", kind: "Emergency", sign: "MicE", text: "Hilfe", pos: null,
      symbol: null, port: 1, port_name: "Funk", via: null, local: "OE2WAO", time_ms: 1, first: true,
    };
    cb({ type: "AprsEmergency", alert });
    flushSync();
    expect(get(view)).toBe("aprs");
    expect(ton).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(klang.NOTFALL_TON_MS * 2);
    expect(ton).toHaveBeenCalledTimes(3);
    expect(target.querySelector('[data-view="stations"]')).toBe(formular);
    expect((formular!.parentElement as HTMLElement).style.display).toBe("none");
    view.set("stations");
    flushSync();
    expect(target.querySelector('[data-view="stations"]')).toBe(formular);
    expect((formular!.parentElement as HTMLElement).style.display).toBe("contents");
    // Weitere Bake derselben Station schaltet nicht wieder um; quittiert ist Ruhe.
    cb({ type: "AprsEmergency", alert: { ...alert, first: false } });
    flushSync();
    expect(get(view)).toBe("stations");
    ackEmergency("OE0BBB-9");
    flushSync();
    ton.mockClear();
    vi.advanceTimersByTime(klang.NOTFALL_TON_MS * 2);
    expect(ton).not.toHaveBeenCalled();
    // Danach normal wegschalten: nichts bleibt im Hintergrund.
    view.set("aprs");
    flushSync();
    expect(target.querySelector('[data-view="stations"]')).toBeNull();
    // Warnung ausgeschaltet: keine Meldung, kein Umschalten.
    emergencies.set([]);
    settings.set({ ...s, aprs: { emergency_alert: false } as never });
    view.set("monitor");
    cb({ type: "AprsEmergency", alert });
    flushSync();
    expect(get(view)).toBe("monitor");
    expect(get(emergencies)).toEqual([]);
    unmount(app);
    ton.mockRestore();
    vi.useRealTimers();
  });

  it("neue Winlink-Mail meldet sich bei inaktivem Fenster, je Abgleich einmal", async () => {
    vi.mocked(requestAttention).mockClear();
    vi.mocked(showNotification).mockClear();
    const app = mount(App, { target: document.createElement("div") });
    flushSync();
    const s = leereEinstellungen("OE2WAO");
    settings.set({ ...s, notify: { ...s.notify, toast: true } });
    const cb = vi.mocked(onWinlinkEvent).mock.calls.at(-1)![0] as (s: WinlinkStatus) => void;
    const stand = (finished_ms: number, received: number, running = false) =>
      cb({
        account: "winlink",
        call: "OE2WAO",
        running,
        counts: { inbox_unread: received, outbox: 0, boards: [] },
        last_report: { sent: 0, received, rejected: 0, error: null, tx_bytes: 0, rx_bytes: 0, finished_ms, duration_ms: 1 },
      } as unknown as WinlinkStatus);
    window.dispatchEvent(new Event("blur"));
    stand(10, 0);
    expect(showNotification).not.toHaveBeenCalled();
    stand(20, 2);
    expect(requestAttention).toHaveBeenCalledTimes(1);
    expect(showNotification).toHaveBeenCalledExactlyOnceWith("Neue Mail", "2 neue persönliche Mail(s)");
    // Nächster Abgleich läuft bzw. endet ohne neue Mail: keine weitere Meldung.
    stand(20, 2, true);
    stand(20, 2);
    stand(30, 0);
    expect(showNotification).toHaveBeenCalledTimes(1);
    // Aktives Fenster: keine Meldung, und auch später nicht für diesen Abgleich.
    window.dispatchEvent(new Event("focus"));
    stand(40, 1);
    window.dispatchEvent(new Event("blur"));
    stand(40, 1);
    expect(showNotification).toHaveBeenCalledTimes(1);
    window.dispatchEvent(new Event("focus"));
    unmount(app);
  });

  it("Ereignis settings übernimmt die Einstellungen (kein veralteter Stand bei späterem Speichern)", async () => {
    const target = document.createElement("div");
    const app = mount(App, { target });
    flushSync();
    const cb = vi.mocked(onSettingsChanged).mock.calls.at(-1)![0] as (s: Settings) => void;
    cb(leereEinstellungen("OE2NEU"));
    await tick();
    expect(get(settings)?.calls[0].call).toBe("OE2NEU");
    unmount(app);
  });

  it("abonniert Engine-Ereignisse genau einmal", () => {
    const target = document.createElement("div");
    const app = mount(App, { target });
    flushSync();
    expect(vi.mocked(onEngineEvent)).toHaveBeenCalledTimes(1);
    unmount(app);
  });

  it("Einstellungen setzen data-theme, Verfügbarkeitswort und Sprache", async () => {
    const target = document.createElement("div");
    const app = mount(App, { target });
    settings.set({
      ...leereEinstellungen("OE3XYZ"),
      ui: { ...leereEinstellungen("").ui, theme: "light", lang: "en" },
      station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE3XYZ", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    });
    await tick();
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(target.querySelector(".tb-call [data-avail-word]")?.textContent).toBe("Online");
    const namen = [...target.querySelectorAll(".rail button")].map((b) => b.textContent?.trim());
    expect(namen).toContain("Settings");
    unmount(app);
  });

  it("erster Start ohne Rufzeichen öffnet Optionen/Station mit Hinweis", async () => {
    vi.mocked(getSettings).mockResolvedValueOnce(leereEinstellungen(""));
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(App, { target });
    for (let i = 0; i < 6; i++) {
      await Promise.resolve();
      await tick();
    }
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("station");
    expect(target.querySelector("[data-view=settings] .note")?.textContent).toContain("Rufzeichen");
    // altes Farbschema "auto" wurde zu "system" und entfernt data-theme
    expect(get(settings)?.ui.theme).toBe("system");
    unmount(app);
  });

  it("zeigt nach einem Absturz einmal den Hinweis", async () => {
    vi.mocked(startupNotes).mockResolvedValueOnce(["notice_crash_report"]);
    notice.set(null);
    const target = document.createElement("div");
    const app = mount(App, { target });
    for (let i = 0; i < 6; i++) {
      await Promise.resolve();
      await tick();
    }
    expect(get(notice)?.key).toBe("notice_crash_report");
    unmount(app);
  });

  it("zeigt nach unterbrochenem Einspielen diesen Hinweis zuerst", async () => {
    vi.mocked(startupNotes).mockResolvedValueOnce(["notice_restore_interrupted", "notice_crash_report"]);
    notice.set(null);
    const target = document.createElement("div");
    const app = mount(App, { target });
    for (let i = 0; i < 6; i++) {
      await Promise.resolve();
      await tick();
    }
    expect(get(notice)?.key).toBe("notice_restore_interrupted");
    unmount(app);
  });

  it("ignoriert unbekannte Start-Hinweise", async () => {
    vi.mocked(startupNotes).mockResolvedValueOnce(["etwas_anderes"]);
    notice.set(null);
    const target = document.createElement("div");
    const app = mount(App, { target });
    for (let i = 0; i < 6; i++) {
      await Promise.resolve();
      await tick();
    }
    expect(get(notice)).toBeNull();
    unmount(app);
  });

  it("mit Rufzeichen bleibt das Terminal die Startansicht", async () => {
    vi.mocked(getSettings).mockResolvedValueOnce(leereEinstellungen("OE2WAO"));
    const target = document.createElement("div");
    const app = mount(App, { target });
    for (let i = 0; i < 6; i++) {
      await Promise.resolve();
      await tick();
    }
    expect(get(view)).toBe("terminal");
    unmount(app);
  });
});
