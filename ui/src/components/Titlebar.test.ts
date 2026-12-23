import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { flushSync, mount, unmount } from "svelte";

vi.mock("../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  retryPort: vi.fn(() => Promise.resolve()),
  getVersion: vi.fn(() => Promise.resolve("0.1.0")),
}));

import Titlebar from "./Titlebar.svelte";
import Statusbar from "./Statusbar.svelte";
import { retryPort, saveSettings, type PortSettings, type Settings } from "../lib/api";
import { setLang } from "../lib/i18n";
import { applyEvent, lastRx, portDevices, ports, resetTerminal, settings, settingsPanel, view } from "../lib/stores";
import { get } from "svelte/store";

/** Klick auf einen Eintrag des offenen Menüs. */
function menuePunkt(sel: string): HTMLButtonElement {
  const b = document.querySelector(`.drop-menu ${sel}`) as HTMLButtonElement | null;
  if (!b) throw new Error(`Menüeintrag ${sel} fehlt`);
  return b;
}

const port = (id: number, name: string, host: string): PortSettings => ({
  id,
  name,
  kind: { type: "axudp", remote_host: host, remote_port: 10094, local_port: 10000 + id },
  link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
  tx_charset: "Windows1252",
});

const mit = (p: PortSettings[]): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
  ports: p,
  ui: { theme: "system", accent: "", colors: {}, font: "", size: 14, density: "", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
});

describe("Ports in Titel- und Statusleiste", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    ports.set({});
    document.body.textContent = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("ein Port: Name und Adresse", () => {
    settings.set(mit([port(1, "SIM", "127.0.0.1")]));
    ports.set({ 1: "Up" });
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const pills = [...ziel.querySelectorAll(".tb-port")].map((e) => e.textContent);
    expect(pills).toHaveLength(1);
    expect(pills[0]).toContain("SIM");
    expect(pills[0]).toContain("127.0.0.1:10094");
    unmount(c);
  });

  it("mehrere Ports: jeder erscheint, ausgefallener lässt sich neu starten", () => {
    settings.set(mit([port(1, "SIM", "127.0.0.1"), port(2, "OE2XZR", "44.143.40.90")]));
    ports.set({ 1: "Up", 2: { Busy: 10094 } });
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const pills = [...ziel.querySelectorAll(".tb-port")];
    expect(pills.map((e) => e.textContent)).toEqual([
      expect.stringContaining("SIM"),
      expect.stringContaining("OE2XZR"),
    ]);
    expect(pills[0].textContent).not.toContain("127.0.0.1");
    // Klick öffnet das Menü; „Neu verbinden“ öffnet den Port erneut.
    (pills[1] as HTMLButtonElement).click();
    flushSync();
    expect(retryPort).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(menuePunkt("[data-action='port-reconnect']"));
    menuePunkt("[data-action='port-reconnect']").click();
    flushSync();
    expect(retryPort).toHaveBeenCalledWith(2);
    expect(document.querySelector(".drop-menu")).toBeNull();
    unmount(c);
  });

  it("Port-Menü zeigt Gerätemeldung und TNC-Parameter; „Aus“ verwirft die Meldung", () => {
    const d75: PortSettings = {
      ...port(3, "D75", ""),
      kind: {
        type: "kiss_serial",
        device: "COM17",
        baud: 9600,
        channel: 0,
        init: "kenwood_tn",
        init_lines: [],
        exit_kiss: true,
        data_band: 0,
      },
    };
    settings.set(mit([d75]));
    applyEvent({ type: "Port", id: 3, status: "Up" });
    applyEvent({
      type: "PortDevice",
      id: 3,
      device: { model: "TH-D75", firmware: "1.03", radio_baud: 9600, band: 0, busy: false, tnc_on: true },
    });
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    (ziel.querySelector(".tb-port") as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector(".drop-menu [data-info='device']")?.textContent).toBe(
      "TH-D75 1.03 · 9600 Bd · Band A · Kanal frei · TNC bereit",
    );
    expect(document.querySelector(".drop-menu [data-info='tnc']")?.textContent).toContain("Werte des Geräts");
    applyEvent({ type: "Port", id: 3, status: "Off" });
    expect(get(portDevices)[3]).toBeUndefined();
    unmount(c);
  });

  it("shows TX while soundcard port transmits", () => {
    const sc: PortSettings = {
      ...port(5, "Funk", "x"),
      kind: {
        type: "soundcard",
        input_device: "In",
        output_device: "Out",
        channel: "mono",
        modem: "afsk1200",
        tx_level: 50,
        ptt: "none",
        ptt_device: "",
        civ_address: 164,
        civ_baud: 115200,
      },
    };
    settings.set(mit([sc]));
    applyEvent({ type: "Port", id: 5, status: "Up" });
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    expect(ziel.querySelector("[data-tx]")).toBeNull();
    const vorher = ziel.querySelector(".tb-port")?.textContent;
    applyEvent({ type: "PortTransmit", id: 5, on: true });
    flushSync();
    // Nur der Punkt wechselt die Farbe; kein zusätzlicher Text, der die Leiste verschiebt.
    expect(ziel.querySelector(".tb-port [data-tx]")?.classList.contains("tx")).toBe(true);
    expect(ziel.querySelector(".tb-port")?.textContent).toBe(vorher);
    expect(ziel.querySelector(".tb-port")?.getAttribute("title")).toContain("sendet");
    applyEvent({ type: "PortTransmit", id: 5, on: false });
    flushSync();
    expect(ziel.querySelector("[data-tx]")).toBeNull();
    unmount(c);
  });

  it("shows TX while an additional soundcard modem transmits", () => {
    const m: PortSettings = {
      ...port(6, "9k6", "x"),
      kind: {
        type: "soundcard_modem",
        base: 5,
        modem: { mode: "fsk", baud: 9600, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 },
        tx_level: 50,
        txdelay_ms: 200,
        txtail_ms: 30,
      },
    };
    settings.set(mit([m]));
    applyEvent({ type: "Port", id: 6, status: "Up" });
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    applyEvent({ type: "PortTransmit", id: 6, on: true });
    flushSync();
    expect(ziel.querySelector(".tb-port [data-tx]")?.classList.contains("tx")).toBe(true);
    (ziel.querySelector(".tb-port") as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector(".drop-menu .cm-call")?.textContent).toContain("FSK 9600 Bd");
    expect(document.querySelector(".drop-menu [data-info='tnc']")?.textContent).toBe("TX-Delay 200 ms · Tail 30 ms");
    unmount(c);
  });

  describe("Soundkanal mit weiterem Modem", () => {
    const grund: PortSettings = {
      ...port(5, "Funk", "x"),
      kind: {
        type: "soundcard",
        input_device: "In",
        output_device: "Out",
        channel: "mono",
        modem: "afsk1200",
        tx_level: 50,
        ptt: "none",
        ptt_device: "",
        civ_address: 164,
        civ_baud: 115200,
      },
    };
    const modem: PortSettings = {
      ...port(6, "9k6", "x"),
      kind: {
        type: "soundcard_modem",
        base: 5,
        modem: { mode: "fsk", baud: 9600, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 },
        tx_level: 50,
        txdelay_ms: 200,
        txtail_ms: 30,
      },
    };
    const verbunden = (id: number, port: number) => {
      applyEvent({ type: "SessionOpened", id, local: "OE2WAO", remote: "OE1XBB", port, via: [], incoming: false, ssid_auto: false, port_name: "" });
      applyEvent({ type: "SessionState", id, state: "Connected", reason: null });
    };

    it("Tooltip nennt den ausgeschalteten Grundport", () => {
      settings.set(mit([{ ...grund, enabled: false }, modem]));
      ports.set({ 6: "Off" });
      const c = mount(Titlebar, { target: ziel });
      flushSync();
      const pill = ziel.querySelector(".tb-port[data-port='6']") as HTMLElement;
      expect(pill.title).toContain("9k6: Aus – Grundport „Funk“ ist ausgeschaltet");
      unmount(c);
    });

    it("Ausschalten fragt nach, wenn auf dem Kanal Verbindungen offen sind", async () => {
      resetTerminal();
      settings.set(mit([grund, modem]));
      ports.set({ 5: "Up", 6: "Up" });
      verbunden(7, 5);
      vi.mocked(saveSettings).mockClear();
      const c = mount(Titlebar, { target: ziel });
      flushSync();
      (ziel.querySelector(".tb-port[data-port='6']") as HTMLButtonElement).click();
      flushSync();
      menuePunkt("[data-action='port-toggle']").click();
      flushSync();
      await Promise.resolve();
      expect(saveSettings).not.toHaveBeenCalled();
      expect(document.querySelector(".drop-menu [data-warn]")?.textContent).toContain(
        "1 Verbindung auf diesem Soundkanal",
      );
      menuePunkt("[data-action='port-toggle']").click();
      await Promise.resolve();
      await Promise.resolve();
      expect(vi.mocked(saveSettings).mock.calls[0][0].ports.find((p) => p.id === 6)?.enabled).toBe(false);
      unmount(c);
      resetTerminal();
    });

    it("Neu verbinden fragt nach, wenn auf dem Kanal Verbindungen offen sind", () => {
      resetTerminal();
      settings.set(mit([grund, modem]));
      ports.set({ 5: "Up", 6: "Up" });
      verbunden(8, 5);
      verbunden(9, 6);
      vi.mocked(retryPort).mockClear();
      const c = mount(Titlebar, { target: ziel });
      flushSync();
      (ziel.querySelector(".tb-port[data-port='5']") as HTMLButtonElement).click();
      flushSync();
      menuePunkt("[data-action='port-reconnect']").click();
      flushSync();
      expect(retryPort).not.toHaveBeenCalled();
      expect(document.querySelector(".drop-menu [data-warn]")?.textContent).toContain("2 Verbindungen");
      menuePunkt("[data-action='port-reconnect']").click();
      flushSync();
      expect(retryPort).toHaveBeenCalledWith(5);
      unmount(c);
      resetTerminal();
    });
  });

  it("Statusleiste nennt jeden Port", () => {
    settings.set(mit([port(1, "SIM", "127.0.0.1"), port(2, "OE2XZR", "44.143.40.90")]));
    ports.set({ 1: "Up", 2: { Busy: 10094 } });
    const c = mount(Statusbar, { target: ziel });
    flushSync();
    const text = ziel.textContent ?? "";
    expect(text).toContain("SIM");
    expect(text).toContain("OE2XZR");
    unmount(c);
  });

  it("getrennter KISS-Port: Titel- und Statusleiste zeigen „verbinde neu“ mit Grund, Klick startet nichts", () => {
    const kiss: PortSettings = {
      id: 3,
      name: "DW",
      kind: { type: "kiss_tcp", host: "127.0.0.1", port: 8001, channel: 0 },
      link: port(1, "x", "x").link,
      tx_charset: "Windows1252",
    };
    settings.set(mit([kiss]));
    ports.set({ 3: { Reconnecting: "keine Antwort von 127.0.0.1:8001" } });
    vi.mocked(retryPort).mockClear();
    const c = mount(Titlebar, { target: ziel });
    const d = mount(Statusbar, { target: ziel });
    flushSync();
    const pill = ziel.querySelector(".tb-port") as HTMLElement;
    expect(pill.textContent).toContain("getrennt, verbinde neu …");
    expect(pill.title).toContain("keine Antwort von 127.0.0.1:8001");
    expect(pill.querySelector(".live.warn")).not.toBeNull();
    // Einziger Port: Adresse auch im getrennten Zustand sichtbar
    expect(pill.textContent).toContain("127.0.0.1:8001");
    // Klick öffnet nur das Menü, startet selbst nichts.
    pill.click();
    flushSync();
    expect(retryPort).not.toHaveBeenCalled();
    expect(document.querySelector(".drop-menu")).not.toBeNull();
    const bar = ziel.querySelector(".statusbar .warn") as HTMLElement;
    expect(bar.textContent).toContain("DW: getrennt, verbinde neu …");
    expect(bar.title).toBe("keine Antwort von 127.0.0.1:8001");
    unmount(d);
    unmount(c);
  });

  it("ausgeschalteter Port: grau mit Aus, Menü schaltet ein, Neu verbinden gesperrt", async () => {
    const p = { ...port(1, "D72", "x"), enabled: false };
    settings.set(mit([p, port(2, "SIM", "127.0.0.1")]));
    ports.set({ 2: "Up" });
    vi.mocked(retryPort).mockClear();
    vi.mocked(saveSettings).mockClear();
    const c = mount(Titlebar, { target: ziel });
    const d = mount(Statusbar, { target: ziel });
    flushSync();
    const pill = ziel.querySelector(".tb-port[data-port='1']") as HTMLButtonElement;
    // Nur der graue Punkt, „Aus“ steht im Tooltip.
    expect(pill.textContent).not.toContain("Aus");
    expect(pill.title).toContain("D72: Aus");
    expect(pill.querySelector(".live.off")).not.toBeNull();
    expect(ziel.querySelector(".statusbar")?.textContent).toContain("D72: Aus");
    pill.click();
    flushSync();
    expect(menuePunkt("[data-action='port-reconnect']").disabled).toBe(true);
    const schalten = menuePunkt("[data-action='port-toggle']");
    expect(schalten.textContent).toContain("Einschalten");
    schalten.click();
    await Promise.resolve();
    await Promise.resolve();
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports[0].enabled).toBe(true);
    expect(retryPort).not.toHaveBeenCalled();
    unmount(d);
    unmount(c);
  });

  it("Port-Menü: Ausschalten und Port-Einstellungen; Escape schließt", async () => {
    settings.set(mit([port(1, "SIM", "127.0.0.1")]));
    ports.set({ 1: "Up" });
    vi.mocked(saveSettings).mockClear();
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const pill = ziel.querySelector(".tb-port") as HTMLButtonElement;
    pill.click();
    flushSync();
    const menue = document.querySelector(".drop-menu") as HTMLElement;
    menue.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    flushSync();
    expect(document.querySelector(".drop-menu")).toBeNull();
    expect(document.activeElement).toBe(pill);
    pill.click();
    flushSync();
    expect(menuePunkt("[data-action='port-toggle']").textContent).toContain("Ausschalten");
    menuePunkt("[data-action='port-toggle']").click();
    await Promise.resolve();
    await Promise.resolve();
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports[0].enabled).toBe(false);
    pill.click();
    flushSync();
    menuePunkt("[data-action='port-settings']").click();
    flushSync();
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("ports");
    unmount(c);
  });

  it("AXUDP ohne Empfang: hohler Punkt und Hinweis; nach Empfang voller Punkt", () => {
    settings.set(mit([port(1, "HAMNET", "44.143.40.90")]));
    ports.set({ 1: "Up" });
    lastRx.set({});
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const pill = ziel.querySelector(".tb-port") as HTMLElement;
    expect(pill.querySelector(".live.idle")).not.toBeNull();
    expect(pill.title).toContain("noch nichts empfangen");
    lastRx.set({ 1: Date.now() - 5000 });
    flushSync();
    expect(pill.querySelector(".live.idle")).toBeNull();
    expect(pill.title).toMatch(/zuletzt empfangen vor \d+ s/);
    // Länger als 10 Minuten nichts: wieder hohl.
    lastRx.set({ 1: Date.now() - 11 * 60_000 });
    flushSync();
    expect(pill.querySelector(".live.idle")).not.toBeNull();
    unmount(c);
  });

  it("Port-Punkt bleibt beim Empfang derselbe, keine Animation (CPU-Last unter Linux)", () => {
    settings.set(mit([port(1, "HAMNET", "44.143.40.90")]));
    ports.set({ 1: "Up" });
    lastRx.set({ 1: Date.now() - 1000 });
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const pill = ziel.querySelector(".tb-port") as HTMLElement;
    const vorher = pill.querySelector(".live");
    lastRx.set({ 1: Date.now() });
    flushSync();
    const nachher = pill.querySelector(".live");
    expect(nachher).not.toBeNull();
    expect(nachher).toBe(vorher);
    const css = readFileSync(resolve(__dirname, "../lib/theme.css"), "utf8");
    expect(css).not.toMatch(/@keyframes|animation\s*:/);
    unmount(c);
  });

  it("serieller Port: Adresse ist das Gerät", () => {
    settings.set(
      mit([
        {
          id: 1,
          name: "D75",
          kind: { type: "kiss_serial", device: "COM5", baud: 9600, channel: 0, init: "none", init_lines: [], exit_kiss: false },
          link: port(1, "x", "x").link,
          tx_charset: "Windows1252",
        },
      ]),
    );
    ports.set({ 1: "Up" });
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    expect(ziel.querySelector(".tb-port")?.textContent).toContain("COM5");
    unmount(c);
  });
});

describe("Rufzeichen-Menü (Verfügbarkeit)", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    ports.set({});
    vi.mocked(saveSettings).mockClear();
    document.body.textContent = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Symbol der Verfügbarkeit, Auswahl schaltet eingehende Verbindungen", async () => {
    const s = mit([]);
    s.incoming.accept = "known";
    settings.set(s);
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const knopf = ziel.querySelector(".tb-call") as HTMLButtonElement;
    expect(knopf.dataset.avail).toBe("known");
    // Symbol aus dem Menü in seiner Farbe statt eines Punkts.
    expect(knopf.querySelector(".live")).toBeNull();
    expect(knopf.querySelector("[data-avail-icon]")?.className).toContain("av-private");
    expect(knopf.title).toContain("Privat");
    knopf.click();
    flushSync();
    const punkte = [...document.querySelectorAll<HTMLButtonElement>(".drop-menu [role='menuitemradio']")];
    expect(punkte.map((b) => b.textContent?.trim())).toEqual(["Online", "Privat", "Nicht stören"]);
    expect(punkte.map((b) => b.getAttribute("aria-checked"))).toEqual(["false", "true", "false"]);
    // Symbole in der Farbe der Verfügbarkeit.
    expect(punkte.map((b) => b.querySelector("span")?.className)).toEqual(["av-online", "av-private", "av-dnd"]);
    expect(document.querySelector(".drop-menu .cm-sec")?.textContent).toBe("Verfügbarkeit");
    punkte[2].click();
    await Promise.resolve();
    await Promise.resolve();
    flushSync();
    expect(vi.mocked(saveSettings).mock.calls[0][0].incoming.accept).toBe("none");
    expect(document.querySelector(".drop-menu")).toBeNull();
    expect(knopf.querySelector("[data-avail-icon]")?.className).toContain("av-dnd");
    unmount(c);
  });

  it("Sprachmenü: Kürzel im Knopf, Englisch zuerst, Auswahl speichert", async () => {
    vi.mocked(saveSettings).mockClear();
    settings.set(mit([]));
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const knopf = ziel.querySelector(".tb-lang") as HTMLButtonElement;
    expect(knopf.dataset.langCurrent).toBe("de");
    expect(knopf.textContent?.trim()).toBe("DE");
    expect(knopf.getAttribute("aria-label")).toBe("Sprache: Deutsch");
    knopf.click();
    flushSync();
    const punkte = [...document.querySelectorAll<HTMLButtonElement>(".drop-menu [data-lang-item]")];
    expect(punkte.map((b) => b.dataset.langItem)).toEqual(["en", "de", "it", "es", "fr"]);
    expect(punkte.map((b) => b.textContent?.trim())).toEqual(["ENEnglish", "DEDeutsch", "ITItaliano", "ESEspañol", "FRFrançais"]);
    expect(punkte.map((b) => b.getAttribute("aria-checked"))).toEqual(["false", "true", "false", "false", "false"]);
    punkte[2].click();
    await Promise.resolve();
    await Promise.resolve();
    flushSync();
    expect(vi.mocked(saveSettings).mock.calls[0][0].ui.lang).toBe("it");
    expect(document.querySelector(".drop-menu")).toBeNull();
    unmount(c);
  });

  it("Knopf zeigt Statuswort statt Rufzeichen", () => {
    const s = mit([]);
    s.incoming.accept = "known";
    settings.set(s);
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    const knopf = ziel.querySelector(".tb-call") as HTMLButtonElement;
    expect(knopf.querySelector("[data-avail-word]")?.textContent).toBe("Privat");
    expect(knopf.textContent).not.toContain("OE2WAO");
    unmount(c);
  });

  it("Einstellungen … öffnet die Einstellungen", () => {
    settings.set(mit([]));
    view.set("terminal");
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    (ziel.querySelector(".tb-call") as HTMLButtonElement).click();
    flushSync();
    const e = menuePunkt("[data-action='open-settings']");
    expect(e.textContent).toContain("Optionen");
    e.click();
    flushSync();
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("station");
    unmount(c);
  });
});

describe("Titelleiste: EMCOM-Hinweis und zu viele Ports", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    ports.set({});
    document.body.textContent = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("EMCOM Modus nur bei eingeschalteten Notfallfunktionen; Klick führt zu Erweitert", () => {
    settings.set(mit([]));
    const c = mount(Titlebar, { target: ziel });
    flushSync();
    expect(ziel.querySelector('[data-testid="emcom"]')).toBeNull();
    settings.set({ ...mit([]), advanced: { emergency: { enabled: true, legal_ack_at: 1, auto_accept_encryption: false } } } as Settings);
    flushSync();
    const b = ziel.querySelector('[data-testid="emcom"]') as HTMLButtonElement;
    expect(b.textContent).toContain("EMCOM Modus");
    expect(b.textContent).toContain("Nutzung für Notfälle bzw. außerhalb des Amateurfunks");
    b.click();
    flushSync();
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("advanced");
    // Ohne bestätigten Rechtshinweis kein Hinweis.
    settings.set({ ...mit([]), advanced: { emergency: { enabled: true, legal_ack_at: null, auto_accept_encryption: false } } } as Settings);
    flushSync();
    expect(ziel.querySelector('[data-testid="emcom"]')).toBeNull();
    unmount(c);
  });

  it("was nicht passt, steht unter „+N“ mit eigenem Port-Menü", async () => {
    // Leiste 300 px, jeder Port 100 px, „+N“ 50 px: zwei Ports und „+2“.
    const cw = Object.getOwnPropertyDescriptor(Element.prototype, "clientWidth")!;
    const ow = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetWidth")!;
    Object.defineProperty(Element.prototype, "clientWidth", { configurable: true, get(this: Element) { return this.classList.contains("tb-ports") ? 300 : 0; } });
    Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get(this: HTMLElement) { return this.dataset.portW ? 100 : this.classList.contains("tb-more") ? 50 : 0; } });
    try {
      settings.set(mit([port(1, "A", "h1"), port(2, "B", "h2"), port(3, "C", "h3"), port(4, "D", "h4")]));
      ports.set({ 1: "Up", 2: "Up", 3: "Up", 4: { Error: "kaputt" } } as never);
      const c = mount(Titlebar, { target: ziel });
      flushSync();
      for (let i = 0; i < 4; i++) await Promise.resolve();
      flushSync();
      const pills = [...ziel.querySelectorAll(".tb-ports .tb-port[data-port]")].map((b) => b.getAttribute("data-port"));
      expect(pills).toEqual(["1", "2"]);
      const mehr = ziel.querySelector('[data-testid="tb-more"]') as HTMLButtonElement;
      expect(mehr.textContent).toContain("+2");
      // Der versteckte Fehler bleibt sichtbar: roter Punkt am Knopf.
      expect(mehr.querySelector(".live")?.classList.contains("err")).toBe(true);
      mehr.click();
      flushSync();
      const zeilen = [...document.querySelectorAll(".drop-menu .tb-port-row")];
      expect(zeilen.map((z) => z.getAttribute("data-port"))).toEqual(["3", "4"]);
      (zeilen[1] as HTMLButtonElement).click();
      flushSync();
      expect(document.querySelector(".drop-menu [data-action='port-reconnect']")).not.toBeNull();
      unmount(c);
    } finally {
      Object.defineProperty(Element.prototype, "clientWidth", cw);
      Object.defineProperty(HTMLElement.prototype, "offsetWidth", ow);
    }
  });
});
