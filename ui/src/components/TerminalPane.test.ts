import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  send: vi.fn(() => Promise.resolve(1)),
  connect: vi.fn(() => Promise.resolve(9)),
  stationInfo: vi.fn(() => Promise.reject("x")),
  revealFile: vi.fn(() => Promise.resolve()),
  saveSettings: vi.fn(() => Promise.resolve()),
  mailRadioAbort: vi.fn(() => Promise.resolve()),
  winlinkAbort: vi.fn(() => Promise.resolve()),
}));

const aufbereitet = vi.hoisted(() => ({ texte: [] as string[] }));
vi.mock("../lib/linkify", async (orig) => {
  const echt = await orig<typeof import("../lib/linkify")>();
  return { ...echt, linkify: (t: string) => (aufbereitet.texte.push(t), echt.linkify(t)) };
});

import TerminalPane from "./TerminalPane.svelte";
import { connect, mailRadioAbort, revealFile, send, winlinkAbort, type MailStatus, type WinlinkStatus } from "../lib/api";
import { mailState, winlinkStates } from "../lib/mail";
import { COMPOSER_ID } from "../lib/focus";
import { setLang } from "../lib/i18n";
import {
  activeSession,
  addCommand,
  applyEvent,
  closeSession,
  dialog,
  lastError,
  replaceSession,
  resetTerminal,
  searchRequest,
  sessions,
  settings,
  termStyleOverride,
  transcripts,
  view,
  windowActive,
} from "../lib/stores";

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function oeffne(id = 1) {
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote: "OE2XZR-8", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
  applyEvent({ type: "SessionState", id, state: "Connected", reason: null });
  return get(sessions).find((s) => s.id === id)!;
}

function einstellungen(term_style?: string) {
  settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [], ui: { theme: "system", lang: "de", term_style } } as never);
}

function einhaengen(session: unknown) {
  const target = document.createElement("div");
  document.body.appendChild(target);
  return { target, app: mount(TerminalPane, { target, props: { session } as never }) };
}

describe("TerminalPane: Bild auf/ab", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
  });

  it("Absenden einer Zeile springt wieder ganz nach unten", async () => {
    const s = oeffne();
    const { target, app } = einhaengen(s);
    await warten();
    const sc = target.querySelector(".term-scroll") as HTMLElement;
    Object.defineProperty(sc, "scrollHeight", { configurable: true, value: 2000 });
    Object.defineProperty(sc, "clientHeight", { configurable: true, value: 500 });
    // Weit oben gelesen: neue Ausgabe verschiebt nichts …
    sc.scrollTop = 200;
    sc.dispatchEvent(new Event("scroll"));
    const feld = document.getElementById(COMPOSER_ID) as HTMLTextAreaElement;
    // … Absenden aber schon.
    feld.value = "L";
    feld.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    await warten();
    expect(send).toHaveBeenCalled();
    expect(sc.scrollTop).toBe(2000);
    unmount(app);
  });

  it("blättert die Ausgabe um eine Seite, auch mit Fokus in der Eingabe", async () => {
    const s = oeffne();
    const { target, app } = einhaengen(s);
    await warten();
    const sc = target.querySelector(".term-scroll") as HTMLElement;
    Object.defineProperty(sc, "clientHeight", { configurable: true, value: 300 });
    sc.scrollTop = 1000;
    const feld = document.getElementById(COMPOSER_ID) as HTMLElement;
    const druecken = (key: string, mod: KeyboardEventInit = {}) => {
      const ev = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...mod });
      feld.dispatchEvent(ev);
      return ev;
    };
    const ev = druecken("PageUp");
    expect(ev.defaultPrevented).toBe(true);
    expect(sc.scrollTop).toBe(740);
    druecken("PageDown");
    expect(sc.scrollTop).toBe(1000);
    // Mit Strg (Tabwechsel o. Ä.) bleibt die Taste unberührt.
    expect(druecken("PageUp", { ctrlKey: true }).defaultPrevented).toBe(false);
    expect(sc.scrollTop).toBe(1000);
    unmount(app);
  });
});

describe("TerminalPane: Ansicht bleibt unten, getrennter Tab", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
  });

  it("wird der Verlauf niedriger (Monitor auf), bleibt die Ansicht unten; weiter oben bleibt sie stehen", async () => {
    let melden: () => void = () => {};
    const RO = globalThis.ResizeObserver;
    globalThis.ResizeObserver = class {
      constructor(cb: () => void) {
        melden = cb;
      }
      observe() {}
      disconnect() {}
      unobserve() {}
    } as never;
    try {
      const s = oeffne();
      const { target, app } = einhaengen(s);
      await warten();
      const sc = target.querySelector(".term-scroll") as HTMLElement;
      Object.defineProperty(sc, "scrollHeight", { configurable: true, value: 2000 });
      Object.defineProperty(sc, "clientHeight", { configurable: true, value: 500 });
      sc.scrollTop = 1500;
      sc.dispatchEvent(new Event("scroll"));
      // Monitor öffnet: Verlauf niedriger, Position stünde sonst 200 px über dem Ende
      Object.defineProperty(sc, "clientHeight", { configurable: true, value: 300 });
      melden();
      expect(sc.scrollTop).toBe(2000);
      // Weiter oben gelesen: Größenänderung verschiebt nichts
      sc.scrollTop = 400;
      sc.dispatchEvent(new Event("scroll"));
      Object.defineProperty(sc, "clientHeight", { configurable: true, value: 500 });
      melden();
      expect(sc.scrollTop).toBe(400);
      unmount(app);
    } finally {
      globalThis.ResizeObserver = RO;
    }
  });

  it("getrennter Tab: „Port oder Pfad ändern …“ öffnet den Dialog vorbelegt", async () => {
    const s = oeffne();
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    const knopf = target.querySelector("[data-testid=reconnect-other]") as HTMLButtonElement;
    expect(knopf.textContent).toContain("Port oder Pfad ändern");
    knopf.click();
    expect(get(dialog)).toEqual({ open: true, remote: s.remote, port: 4, path: "", replace: 1, profile: 1 });
    unmount(app);
  });

  it("„Port oder Pfad ändern …“ ohne passende Unterkonfiguration: kein Von vorbelegt", async () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-9", remote: "OE2XZR-8", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    (target.querySelector("[data-testid=reconnect-other]") as HTMLButtonElement).click();
    expect(get(dialog)).toEqual({ open: true, remote: "OE2XZR-8", port: 4, path: "", replace: 1 });
    unmount(app);
  });

  it("Pfad-Verbindung: Dialog mit Ziel und Pfad, Digipeater als V", async () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2XGR", port: 4, via: ["DB0ABC"], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    const info = { target: "OE2XZR-8", path: "V DB0ABC, OE2XGR", step: 1, total: 2 };
    applyEvent({ type: "Path", id: 1, info: { ...info, state: { kind: "Connecting" } } });
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    (target.querySelector("[data-testid=reconnect-other]") as HTMLButtonElement).click();
    expect(get(dialog)).toEqual({ open: true, remote: "OE2XZR-8", port: 4, path: "V DB0ABC, OE2XGR", replace: 1, profile: 1 });
    unmount(app);
  });

  it("ohne Pfad: Digipeater der Sitzung werden zum Pfad", async () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2XZR-8", port: 4, via: ["DB0ABC", "DB0XYZ"], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    (target.querySelector("[data-testid=reconnect-other]") as HTMLButtonElement).click();
    expect(get(dialog).path).toBe("V DB0ABC, V DB0XYZ");
    unmount(app);
  });
});

describe("TerminalPane: Verbindung über Pfad", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
    vi.mocked(connect).mockClear();
  });

  it("Tab heißt nach dem Ziel, Eingabe gesperrt mit Hinweis, danach frei", async () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2XGR", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    const info = { target: "OE2XZR-8", path: "OE2XGR", total: 2 };
    applyEvent({ type: "Path", id: 1, info: { ...info, step: 1, state: { kind: "Connecting" } } });
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    applyEvent({ type: "Path", id: 1, info: { ...info, step: 2, state: { kind: "Stepping", command: "C OE2XZR-8", send: 5 } } });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    expect(target.querySelector(".prompt")?.textContent).toContain("OE2XZR-8");
    expect(target.querySelector("[data-testid=path-lock]")?.textContent).toContain("Verbinde über Pfad … Schritt 2/2");
    expect((document.getElementById(COMPOSER_ID) as HTMLTextAreaElement).readOnly).toBe(true);
    expect(target.textContent).toContain("Pfad: Schritt 2/2");
    // Der Befehl an den Knoten steht als eigene Eingabe im Verlauf.
    const cmd = [...target.querySelectorAll(".txt")].map((x) => x.textContent);
    expect(cmd).toContain("C OE2XZR-8");
    unmount(app);
    applyEvent({ type: "SessionHops", id: 1, hops: ["OE2XZR-8"] });
    applyEvent({ type: "Path", id: 1, info: { ...info, step: 2, state: { kind: "Done" } } });
    const b = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    expect(b.target.querySelector("[data-testid=path-lock]")).toBeNull();
    expect((document.getElementById(COMPOSER_ID) as HTMLTextAreaElement).readOnly).toBe(false);
    expect(b.target.textContent).toContain("Pfad: OE2XZR-8 erreicht");
    unmount(b.app);
  });

  it("Befehl nicht gesendet bzw. Neuaufbau: eigene Systemzeilen", async () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2XGR", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    const info = { target: "OE2XZR-8", path: "OE2XGR", total: 2, step: 2 };
    const fehler = (why: never) => ({ ...info, state: { kind: "Failed" as const, error: { at: "OE2XGR", next: "OE2XZR-8", why } } });
    applyEvent({ type: "Path", id: 1, info: fehler({ kind: "SendFailed", message: "Sitzung wird getrennt" } as never) });
    applyEvent({ type: "Path", id: 1, info: fehler({ kind: "Reset" } as never) });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    expect(target.textContent).toContain("Pfad: Knoten OE2XGR erreichte OE2XZR-8 nicht (Befehl nicht gesendet: Sitzung wird getrennt)");
    expect(target.textContent).toContain("Pfad: Knoten OE2XGR erreichte OE2XZR-8 nicht (Verbindung zum Knoten neu aufgebaut)");
    unmount(app);
  });

  it("Knotenfehler: Systemzeile, Eingabe wieder frei, Neu verbinden nimmt den Pfad", async () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2XGR", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    const info = { target: "OE2XZR-8", path: "OE2XGR", total: 2, step: 2 };
    applyEvent({ type: "Path", id: 1, info: { ...info, step: 1, state: { kind: "Connecting" } } });
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    applyEvent({
      type: "Path",
      id: 1,
      info: { ...info, state: { kind: "Failed", error: { at: "OE2XGR", next: "OE2XZR-8", why: { kind: "Timeout", secs: 120 } } } },
    });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    expect(target.textContent).toContain("Pfad: Knoten OE2XGR erreichte OE2XZR-8 nicht (120 s ohne „connected to“)");
    expect((document.getElementById(COMPOSER_ID) as HTMLTextAreaElement).readOnly).toBe(false);
    unmount(app);
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    const b = einhaengen(get(sessions).find((x) => x.id === 1)!);
    await warten();
    (b.target.querySelector(".reconnect .btn.primary") as HTMLButtonElement).click();
    await warten();
    expect(connect).toHaveBeenCalledWith(4, 1, "OE2XZR-8", "OE2XGR");
    unmount(b.app);
  });
});

describe("TerminalPane: Neu verbinden mit eigenem Rufzeichen", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
    lastError.set(null);
    vi.mocked(connect).mockClear();
  });

  async function neu(): Promise<void> {
    const s = oeffne();
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    const { target, app } = einhaengen(get(sessions).find((x) => x.id === s.id)!);
    await warten();
    (target.querySelector(".reconnect .btn.primary") as HTMLButtonElement).click();
    await warten();
    unmount(app);
  }

  it("nimmt die Unterkonfiguration der Sitzung (local), nicht den Standard", async () => {
    settings.set({
      station: { default_profile: 1 },
      calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }, { id: 2, label: "", ssids: [1], ports: [] }] }],
      ports: [],
      ui: { theme: "system", lang: "de" },
    } as never);
    await neu();
    expect(connect).toHaveBeenCalledWith(4, 2, "OE2XZR-8", "");
  });

  it("ohne Unterkonfiguration zum lokalen Rufzeichen: Fehlermeldung, kein connect", async () => {
    settings.set({
      station: { default_profile: 1 },
      calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
      ports: [],
      ui: { theme: "system", lang: "de" },
    } as never);
    await neu();
    expect(connect).not.toHaveBeenCalled();
    expect(get(lastError)).toBe("Rufzeichen OE2WAO-1 ist keiner SSID-Unterkonfiguration mehr zugeordnet");
  });
});

describe("TerminalPane: Ordner der empfangenen Datei", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
  });

  it("7plus vollständig: Knopf öffnet den Ordner der Datei", async () => {
    const s = oeffne();
    const { target, app } = einhaengen(s);
    applyEvent({ type: "SevenPlus", id: 1, info: { name: "M.BIN", part: 2, parts: 2, have: 2, complete: true, path: "D:/dl/m.bin", message: null } });
    applyEvent({ type: "SevenPlus", id: 1, info: { name: "M.BIN", part: 1, parts: 2, have: 1, complete: false, path: null, message: null } });
    await warten();
    const knoepfe = target.querySelectorAll<HTMLElement>("[data-action=reveal]");
    expect(knoepfe.length).toBe(1);
    expect(knoepfe[0].textContent).toContain("Ordner öffnen");
    knoepfe[0].click();
    expect(revealFile).toHaveBeenCalledWith("D:/dl/m.bin");
    unmount(app);
  });
});

describe("TerminalPane: Wiederholen und Stil", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(send).mockClear();
    einstellungen();
  });

  it("einzelnes Emoji größer, gesendet und empfangen; Text bleibt vollständig", async () => {
    const s = oeffne();
    addCommand(s.id, "👍");
    addCommand(s.id, "Danke 👍");
    applyEvent({ type: "SessionData", id: s.id, text: "Servus\n🙂\nSchön 🙂\n" } as never);
    const { target, app } = einhaengen(s);
    await warten();
    const texte = (wahl: string): (string | null)[] => [...target.querySelectorAll(wahl)].map((x) => x.textContent);
    expect(texte(".e-cmd .emo")).toEqual(["👍", "👍"]);
    expect(texte(".e-cmd .emo.solo")).toEqual(["👍"]);
    expect(texte(".e-out .emo")).toEqual(["🙂", "🙂"]);
    expect(texte(".e-out .emo.solo")).toEqual(["🙂"]);
    expect(target.querySelector(".e-out")!.textContent).toBe("Servus\n🙂\nSchön 🙂\n");
    unmount(app);
  });

  it("Grund und Meldung einer Systemzeile als Text, in der gewählten Sprache", async () => {
    const s = oeffne();
    applyEvent({ type: "LoginFailed", id: s.id, call: "OE2XZR", sysop: false, reason: "kein Passwort gespeichert" });
    const { target, app } = einhaengen(s);
    await warten();
    expect(target.textContent).toContain("Anmeldung an OE2XZR nicht beantwortet: kein Passwort gespeichert");
    expect(target.textContent).not.toContain("reason_");
    setLang("en");
    await warten();
    expect(target.textContent).toContain("no password stored");
    setLang("de");
    unmount(app);
  });

  it("Wiederholen übernimmt den Text ins Eingabefeld, ohne zu senden", async () => {
    const s = oeffne();
    addCommand(s.id, "L 5");
    addCommand(s.id, "R 12");
    const { target, app } = einhaengen(s);
    await warten();
    const knoepfe = target.querySelectorAll<HTMLButtonElement>(".e-cmd .rep");
    expect(knoepfe).toHaveLength(2);
    knoepfe[0].click();
    await warten();
    const feld = document.getElementById(COMPOSER_ID) as HTMLTextAreaElement;
    expect(feld.value).toBe("L 5");
    expect(document.activeElement).toBe(feld);
    expect(send).not.toHaveBeenCalled();
    // Klick auf den Text selbst übernimmt nichts.
    feld.value = "";
    (target.querySelectorAll<HTMLElement>(".e-cmd .txt")[1]).click();
    await warten();
    expect(feld.value).toBe("");
    unmount(app);
  });

  it("Endmarke und Abbruch sind in gesendeten Zeilen sichtbar, Wiederholen lässt sie weg", async () => {
    const s = oeffne();
    addCommand(s.id, "73\x1a");
    addCommand(s.id, "\x18");
    const { target, app } = einhaengen(s);
    await warten();
    const texte = [...target.querySelectorAll<HTMLElement>(".e-cmd .txt")].map((x) => x.textContent);
    expect(texte).toEqual(["73␚", "␘"]);
    target.querySelectorAll<HTMLButtonElement>(".e-cmd .rep")[0].click();
    await warten();
    expect((document.getElementById(COMPOSER_ID) as HTMLTextAreaElement).value).toBe("73");
    unmount(app);
  });

  it("mehrzeilig gesendeter Text behält Zeilenumbrüche und Tabs in der Anzeige", async () => {
    const s = oeffne();
    addCommand(s.id, "Zeile 1\n\tZeile 2\nEnde\x1a");
    applyEvent({ type: "Greeting", id: s.id, text: "Hallo\rWelt\r", send: 5 });
    const { target, app } = einhaengen(s);
    await warten();
    const texte = [...target.querySelectorAll(".e-cmd .txt")].map((e) => e.textContent);
    expect(texte).toEqual(["Zeile 1\n\tZeile 2\nEnde␚", "Hallo\nWelt"]);
    unmount(app);
  });

  describe("Uhrzeiten der Zeilen", () => {
    const um = (s: number) => new Date(2026, 11, 28, 9, 12, s).getTime();
    const daten = (id: number, text: string) => applyEvent({ type: "SessionData", id, text } as never);
    /** Uhrzeit und Text danach bis zum Zeilenende, je Stempel. */
    const stempel = (target: HTMLElement) =>
      [...target.querySelectorAll<HTMLElement>(".line-time")].map((x) => {
        const r = document.createRange();
        r.selectNodeContents(x.closest(".e-out")!);
        r.setStartAfter(x);
        return `${x.dataset.time} ${r.toString().split("\n")[0]}`;
      });

    it("empfangene Zeilen: je Ankunft am Zeilenanfang, gleiche Zeit nur einmal, Text bleibt unverändert", async () => {
      const uhr = vi.spyOn(Date, "now");
      const s = oeffne();
      const { target, app } = einhaengen(s);
      uhr.mockReturnValue(um(1));
      daten(s.id, "eins\nzwei\n");
      daten(s.id, "drei\nvi");
      uhr.mockReturnValue(um(3));
      // Setzt „vi“ fort: der Stempel gehört an die nächste Zeile.
      daten(s.id, "er\nOE2XZR fünf\n");
      uhr.mockReturnValue(um(5));
      // Leerzeilen bekommen keinen, sondern der Text danach.
      daten(s.id, "\n");
      daten(s.id, "\nsechs\n");
      await warten();
      expect(stempel(target)).toEqual(["09:12:01 eins", "09:12:03 OE2XZR fünf", "09:12:05 sechs"]);
      expect(target.querySelector(".e-out")!.textContent).toBe("eins\nzwei\ndrei\nvier\nOE2XZR fünf\n\n\nsechs\n");
      uhr.mockRestore();
      unmount(app);
    });

    it("langer Text über mehrere Blöcke in derselben Sekunde: ein Stempel", async () => {
      const uhr = vi.spyOn(Date, "now").mockReturnValue(um(1));
      const s = oeffne();
      const { target, app } = einhaengen(s);
      daten(s.id, "Zeile mit etwas Text\n".repeat(500));
      await warten();
      expect(get(transcripts)[s.id].filter((e) => e.k === "out").length).toBeGreaterThan(1);
      expect(target.querySelectorAll(".line-time")).toHaveLength(1);
      uhr.mockRestore();
      unmount(app);
    });

    it("Einträge aus früheren Versionen zeigen die Zeit ihres Blocks", async () => {
      const s = oeffne();
      transcripts.set({ [s.id]: [{ k: "out", text: "alt\nälter\n", time: um(7) }] });
      const { target, app } = einhaengen(s);
      await warten();
      expect(stempel(target)).toEqual(["09:12:07 alt"]);
      unmount(app);
    });

    it("Knopf in der Leiste schaltet alle Uhrzeiten aus und ein und merkt sich das", async () => {
      const s = oeffne();
      daten(s.id, "Hallo\n");
      const { target, app } = einhaengen(s);
      await warten();
      const knopf = target.querySelector<HTMLButtonElement>('[data-testid="term-times"]')!;
      const sc = target.querySelector(".term-scroll")!;
      expect(knopf.getAttribute("aria-pressed")).toBe("true");
      knopf.click();
      await warten();
      expect(get(settings)!.ui.term_times).toBe(false);
      expect(knopf.getAttribute("aria-pressed")).toBe("false");
      expect(sc.classList.contains("no-times")).toBe(true);
      expect(target.querySelector(".line-time")).toBeNull();
      knopf.click();
      await warten();
      expect(get(settings)!.ui.term_times).toBe(true);
      expect(target.querySelector(".line-time")).not.toBeNull();
      unmount(app);
    });
  });

  it("Uhrzeit: ab Werk an, abschaltbar", async () => {
    const s = oeffne();
    const { target, app } = einhaengen(s);
    await warten();
    const sc = target.querySelector(".term-scroll")!;
    expect(sc.classList.contains("no-times")).toBe(false);
    settings.update((x) => ({ ...x!, ui: { ...x!.ui, term_times: false } }));
    await warten();
    expect(sc.classList.contains("no-times")).toBe(true);
    unmount(app);
  });

  it("globaler Stil Einfach und Umschalten je Tab", async () => {
    einstellungen("simple");
    const s = oeffne();
    const { target, app } = einhaengen(s);
    await warten();
    const scroll = () => target.querySelector(".term-scroll")!;
    expect(scroll().classList.contains("simple")).toBe(true);
    target.querySelector<HTMLButtonElement>('[data-testid="term-style"]')!.click();
    await warten();
    expect(scroll().classList.contains("simple")).toBe(false);
    expect(get(termStyleOverride)).toEqual({ [s.id]: "messenger" });
    // Zurück auf den globalen Stil: keine Abweichung mehr gespeichert.
    target.querySelector<HTMLButtonElement>('[data-testid="term-style"]')!.click();
    await warten();
    expect(scroll().classList.contains("simple")).toBe(true);
    expect(get(termStyleOverride)).toEqual({});
    unmount(app);
  });

  it("Umschalten des Stils bleibt ganz unten, wenn man unten war", async () => {
    const s = oeffne();
    const { target, app } = einhaengen(s);
    await warten();
    const sc = target.querySelector(".term-scroll") as HTMLElement;
    Object.defineProperty(sc, "scrollHeight", { configurable: true, value: 2000 });
    Object.defineProperty(sc, "clientHeight", { configurable: true, value: 500 });
    sc.scrollTop = 1500;
    sc.dispatchEvent(new Event("scroll"));
    // Messenger ist höher: ohne Nachführen stünde die Ansicht mitten im Verlauf.
    target.querySelector<HTMLButtonElement>('[data-testid="term-style"]')!.click();
    Object.defineProperty(sc, "scrollHeight", { configurable: true, value: 3000 });
    await warten();
    expect(sc.scrollTop).toBe(3000);
    unmount(app);
  });

  it("Stil je Tab bleibt beim Neu-Verbinden, entfällt beim Schließen", async () => {
    const s = oeffne(1);
    const { target, app } = einhaengen(s);
    await warten();
    target.querySelector<HTMLButtonElement>('[data-testid="term-style"]')!.click();
    await warten();
    expect(get(termStyleOverride)).toEqual({ 1: "simple" });
    unmount(app);
    oeffne(2);
    replaceSession(1, 2);
    expect(get(termStyleOverride)).toEqual({ 2: "simple" });
    closeSession(2);
    expect(get(termStyleOverride)).toEqual({});
  });
  it("lange Ausgabe über mehrere Blöcke steht in einem Element (keine Leerzeile beim Kopieren)", async () => {
    const s = oeffne();
    // Rubrikenliste über mehr als einen Block (4000 Zeichen); an der Grenze zweier Elemente
    // fügte der Browser beim Kopieren eine Leerzeile ein, im Messenger-Stil eine Lücke.
    const zeile = "   717 LA3RIA > WETTER.......37 09.12.26 WW      3987  54 (7+) 7+ WX-REP_1.JPG\n";
    applyEvent({ type: "SessionData", id: s.id, text: zeile.repeat(120), unverified: true } as never);
    applyEvent({ type: "SessionData", id: s.id, text: "fertig\n" } as never);
    expect(get(transcripts)[s.id].filter((e) => e.k === "out").length).toBe(4);
    const { target, app } = einhaengen(s);
    await warten();
    const bl = [...target.querySelectorAll(".e-out")];
    // Andere Kennzeichnung (bestätigt): eigenes Element.
    expect(bl.length).toBe(2);
    expect(bl[0].textContent).toBe(zeile.repeat(120) + "nicht bestätigt");
    expect(target.querySelectorAll('[data-testid="unverified-mark"]').length).toBe(1);
    unmount(app);
  });

  describe("Suche", () => {
    const taste = (el: HTMLElement, key: string, shiftKey = false) =>
      el.dispatchEvent(new KeyboardEvent("keydown", { key, shiftKey, bubbles: true, cancelable: true }));

    it("Strg+F-Anfrage öffnet, markiert Treffer, Enter springt zurück, Esc schließt", async () => {
      const s = oeffne();
      applyEvent({ type: "SessionData", id: s.id, text: "Mail fuer OE2XZR liegt bereit\nGruss oe2xzr\n" } as never);
      addCommand(s.id, "R OE2XZR");
      const { target, app } = einhaengen(s);
      await warten();
      expect(target.querySelector(".searchbar")).toBeNull();
      searchRequest.update((n) => n + 1);
      await warten();
      const feld = target.querySelector("#term-search") as HTMLInputElement;
      expect(document.activeElement).toBe(feld);
      feld.value = "oe2xzr";
      feld.dispatchEvent(new Event("input", { bubbles: true }));
      await warten();
      const marks = () => [...target.querySelectorAll("mark.hit")];
      // Auch Systemzeilen („Verbunden mit OE2XZR-8“) zählen.
      const imText = () => [...target.querySelectorAll(".e-out mark.hit, .e-cmd mark.hit")].map((m) => m.textContent);
      expect(imText()).toEqual(["OE2XZR", "oe2xzr", "OE2XZR"]);
      const n = marks().length;
      expect(n).toBeGreaterThan(3);
      const cnt = () => target.querySelector(".searchbar .cnt")!.textContent;
      // Beginnt beim neuesten Treffer (eigene Zeile unten).
      expect(cnt()).toBe(`${n} von ${n}`);
      expect(target.querySelector(".e-cmd mark.cur")).not.toBeNull();
      taste(feld, "Enter");
      await warten();
      expect(cnt()).toBe(`${n - 1} von ${n}`);
      expect(target.querySelector(".e-out mark.cur")?.textContent).toBe("oe2xzr");
      taste(feld, "Enter", true);
      await warten();
      expect(cnt()).toBe(`${n} von ${n}`);
      taste(feld, "ArrowDown");
      await warten();
      expect(cnt()).toBe(`1 von ${n}`);
      // Rufzeichen bleibt anklickbar und ist markiert.
      expect(target.querySelector(".e-out .cs mark.hit")).not.toBeNull();
      feld.value = "xyz";
      feld.dispatchEvent(new Event("input", { bubbles: true }));
      await warten();
      expect(cnt()).toBe("Keine Treffer");
      expect(marks()).toHaveLength(0);
      taste(feld, "Escape");
      await warten();
      expect(target.querySelector(".searchbar")).toBeNull();
      expect(document.activeElement).toBe(document.getElementById(COMPOSER_ID));
      unmount(app);
    });
      it("Treffer bleibt beim Kürzen am Limit derselbe, Klick in den Verlauf fokussiert das Suchfeld", async () => {
      settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [], ui: { theme: "system", lang: "de" }, terminal: { restore_tabs: true, max_entries: 100 } } as never);
      const s = oeffne();
      for (let i = 0; i < 98; i++) addCommand(s.id, i % 10 === 0 ? `treffer ${i}` : `x${i}`);
      const { target, app } = einhaengen(s);
      await warten();
      searchRequest.update((n) => n + 1);
      await warten();
      const feld = target.querySelector("#term-search") as HTMLInputElement;
      feld.value = "treffer";
      feld.dispatchEvent(new Event("input", { bubbles: true }));
      await warten();
      const cur = () => target.querySelector("mark.cur")?.parentElement?.textContent;
      feld.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      await warten();
      expect(cur()).toBe("treffer 80");
      // 20 neue Zeilen: vorne fallen 20 Einträge (mit zwei Treffern) weg.
      for (let i = 0; i < 20; i++) addCommand(s.id, `neu${i}`);
      await warten();
      expect(cur()).toBe("treffer 80");
      (target.querySelector(".term-scroll") as HTMLElement).click();
      await warten();
      expect(document.activeElement).toBe(feld);
      unmount(app);
    });
});
});

describe("TerminalPane: Lesemarke", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
    windowActive.set(true);
    view.set("terminal");
  });
  const daten = (id: number, text: string) => applyEvent({ type: "SessionData", id, text } as never);
  /** Text vor und nach der Marke im Element der Marke. */
  function umMarke(target: HTMLElement): [string, string] | null {
    const m = target.querySelectorAll(".read-mark");
    if (m.length === 0) return null;
    expect(m).toHaveLength(1);
    expect(m[0].textContent).toBe("");
    const el = m[0].closest(".e-out, .txt, .e-sys")!;
    const r = document.createRange();
    r.setStart(el, 0);
    r.setEndBefore(m[0]);
    const vor = r.toString();
    return [vor, el.textContent!.slice(vor.length)];
  }

  it("Fenster nicht aktiv: Marke an der Stelle, bis zu der gelesen war; Text unverändert", async () => {
    const s = oeffne();
    activeSession.set(s.id);
    daten(s.id, "alt 1\nalt 2\n");
    const { target, app } = einhaengen(s);
    await warten();
    daten(s.id, "noch gesehen\n");
    await warten();
    expect(umMarke(target)).toBeNull();
    windowActive.set(false);
    daten(s.id, "neu 1\n");
    daten(s.id, "neu 2\n");
    await warten();
    expect(umMarke(target)).toEqual(["alt 1\nalt 2\nnoch gesehen\n", "neu 1\nneu 2\n"]);
    expect(target.querySelector(".e-out")!.textContent).toBe("alt 1\nalt 2\nnoch gesehen\nneu 1\nneu 2\n");
    // Zurück: Marke bleibt stehen, auch wenn weiterer Text kommt.
    windowActive.set(true);
    daten(s.id, "live\n");
    await warten();
    expect(umMarke(target)![1]).toBe("neu 1\nneu 2\nlive\n");
    // Nächste Abwesenheit: Marke wandert erst mit neuen Daten.
    windowActive.set(false);
    await warten();
    expect(umMarke(target)![1]).toBe("neu 1\nneu 2\nlive\n");
    daten(s.id, "später\n");
    await warten();
    expect(umMarke(target)![1]).toBe("später\n");
    unmount(app);
  });

  it("Uhrzeit am Strich: Ankunft des ersten neuen Texts, bleibt bei weiterem Text; nicht vor Zeilen mit eigener Uhrzeit", async () => {
    const uhr = vi.spyOn(Date, "now");
    const um = (h: number, m: number) => uhr.mockReturnValue(new Date(2026, 11, 16, h, m, 5).getTime());
    const hm = (h: number, m: number) => `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
    const s = oeffne();
    activeSession.set(s.id);
    um(8, 0);
    daten(s.id, "alt\n");
    const { target, app } = einhaengen(s);
    windowActive.set(false);
    um(9, 12);
    daten(s.id, "neu\n");
    um(9, 40);
    daten(s.id, "mehr\n");
    await warten();
    const m = () => target.querySelector<HTMLElement>(".read-mark")!;
    // Die erste neue Zeile zeigt ihre Uhrzeit selbst, der Strich bleibt ohne.
    expect(m().dataset.time).toBeUndefined();
    const zeiten = [...target.querySelectorAll<HTMLElement>(".line-time")].map((x) => x.dataset.time);
    expect(zeiten).toEqual([`${hm(8, 0)}:05`, `${hm(9, 12)}:05`, `${hm(9, 40)}:05`]);
    expect(m().textContent).toBe("");
    windowActive.set(true);
    windowActive.set(false);
    um(10, 1);
    addCommand(s.id, "x");
    await warten();
    expect(m().dataset.time).toBeUndefined();
    uhr.mockRestore();
    unmount(app);
  });

  it("anderer Tab und andere Ansicht zählen als abwesend; Marke vor der nächsten Zeile", async () => {
    const a = oeffne(1);
    const b = oeffne(2);
    activeSession.set(a.id);
    addCommand(a.id, "l");
    activeSession.set(b.id);
    daten(a.id, "Liste\n");
    const { target, app } = einhaengen(a);
    await warten();
    expect(umMarke(target)).toEqual(["", "Liste\n"]);
    activeSession.set(a.id);
    view.set("mail");
    daten(a.id, "mehr\n");
    await warten();
    expect(umMarke(target)).toEqual(["Liste\n", "mehr\n"]);
    unmount(app);
  });

  it("Marke mitten in einem Suchtreffer lässt Text und Treffer ganz", async () => {
    const s = oeffne();
    activeSession.set(s.id);
    daten(s.id, "abc OE2");
    windowActive.set(false);
    daten(s.id, "XZR def\n");
    const { target, app } = einhaengen(s);
    await warten();
    expect(umMarke(target)).toEqual(["abc OE2", "XZR def\n"]);
    unmount(app);
  });
});

describe("TerminalPane: Funk-Tab der Mail", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
    vi.clearAllMocks();
    mailState.set(null);
  });

  it("gesperrte Eingabe mit Hinweis; Abbrechen ruft mail_radio_abort; danach wieder frei", async () => {
    const s = oeffne(7);
    mailState.set({ radio_session: 7, radio_box: "OE2XZR" } as unknown as MailStatus);
    const { target, app } = einhaengen(s);
    await warten();
    const feld = target.querySelector<HTMLTextAreaElement>(`#${COMPOSER_ID}`)!;
    expect(feld.readOnly).toBe(true);
    expect(target.querySelector('[data-testid="mail-lock"]')!.textContent).toContain("Mail-Abgleich läuft – Eingabe gesperrt");
    target.querySelector<HTMLButtonElement>('[data-action="radio-abort"]')!.click();
    await warten();
    expect(mailRadioAbort).toHaveBeenCalledTimes(1);
    mailState.set({ radio_session: null, radio_box: "OE2XZR" } as unknown as MailStatus);
    await warten();
    expect(feld.readOnly).toBe(false);
    expect(target.querySelector('[data-action="radio-abort"]')).toBeNull();
    unmount(app);
  });

  it("Winlink über Packet: gesperrt, Abbrechen ruft winlink_abort des Rufzeichens", async () => {
    const s = oeffne(9);
    winlinkStates.set({ OE2XKL: { account: "winlink", call: "OE2XKL", running: true, packet_session: 9, packet_gateway: "OE2XZR-11" } as unknown as WinlinkStatus });
    const { target, app } = einhaengen(s);
    await warten();
    const feld = target.querySelector<HTMLTextAreaElement>(`#${COMPOSER_ID}`)!;
    expect(feld.readOnly).toBe(true);
    expect(target.querySelector('[data-testid="mail-lock"]')).not.toBeNull();
    target.querySelector<HTMLButtonElement>('[data-action="radio-abort"]')!.click();
    await warten();
    expect(winlinkAbort).toHaveBeenCalledWith("OE2XKL");
    expect(mailRadioAbort).not.toHaveBeenCalled();
    winlinkStates.set({ OE2XKL: { account: "winlink", call: "OE2XKL", running: false, packet_session: null, packet_gateway: "OE2XZR-11" } as unknown as WinlinkStatus });
    await warten();
    expect(feld.readOnly).toBe(false);
    unmount(app);
    winlinkStates.set({});
  });

  it("andere Sitzung bleibt frei", async () => {
    const s = oeffne(8);
    mailState.set({ radio_session: 7, radio_box: "OE2XZR" } as unknown as MailStatus);
    const { target, app } = einhaengen(s);
    await warten();
    expect(target.querySelector<HTMLTextAreaElement>(`#${COMPOSER_ID}`)!.readOnly).toBe(false);
    expect(target.querySelector('[data-action="radio-abort"]')).toBeNull();
    unmount(app);
  });
});

describe("TerminalPane: Nachrichten aus einer Box-Liste lesen", () => {
  const LISTE =
    "\nDirectory of DX:\n" +
    "  7  OE5ZYW > DX       10.09.24    5 #999 @OE  Eins\n" +
    "  8  OE2WAO > DX       12.09.24   61 #999 @OE  Zwei\n" +
    "  9  OE2WAO > DX       12.09.24   61 #999 @OE  Drei\n";
  const daten = (id: number, text: string) => applyEvent({ type: "SessionData", id, text } as never);
  const gesendet = () => vi.mocked(send).mock.calls.map((c) => c[1]);

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(send).mockClear();
    einstellungen();
  });

  function knopf(t: HTMLElement, a: string): HTMLButtonElement | null {
    return t.querySelector<HTMLButtonElement>(`[data-action='${a}']`);
  }

  async function mitAuswahl() {
    const s = oeffne(21);
    daten(21, LISTE + "1(DX)-->");
    const { target, app } = einhaengen(s);
    await warten();
    const nr = [...target.querySelectorAll<HTMLElement>(".msgno")];
    expect(nr.map((x) => x.textContent)).toEqual(["7", "8", "9"]);
    nr[0].click();
    nr[2].click();
    await warten();
    return { target, app, nr };
  }

  it("Auswählen sendet nichts; Lesen holt nacheinander, jeweils erst nach dem Prompt", async () => {
    const { target, app } = await mitAuswahl();
    expect(send).not.toHaveBeenCalled();
    expect(target.querySelector("[data-testid='read-bar']")!.textContent).toContain("2 ausgewählt");
    knopf(target, "read-start")!.click();
    await warten();
    expect(gesendet()).toEqual(["R DX 7\n"]);
    expect(target.querySelector("[data-testid='read-bar']")!.textContent).toContain("1 von 2");
    daten(21, "\nOE5ZYW > DX 10.09.24\nText\n");
    await warten();
    expect(gesendet()).toHaveLength(1);
    // Der Prompt kommt in zwei Stücken an.
    daten(21, "1(D");
    daten(21, "X)-->");
    await warten();
    expect(gesendet()).toEqual(["R DX 7\n", "R DX 9\n"]);
    daten(21, "\nText\n1(DX)-->");
    await warten();
    expect(gesendet()).toHaveLength(2);
    expect(target.querySelector("[data-testid='read-bar']")).toBeNull();
    unmount(app);
  });

  it("Abbrechen und Verbindungsende: keine weiteren Befehle", async () => {
    const { target, app } = await mitAuswahl();
    knopf(target, "read-start")!.click();
    await warten();
    knopf(target, "read-stop")!.click();
    daten(21, "\nText\n1(DX)-->");
    await warten();
    expect(gesendet()).toHaveLength(1);
    // Neue Auswahl, dann getrennt: die Auswahl ist weg.
    target.querySelector<HTMLElement>(".msgno")!.click();
    await warten();
    expect(knopf(target, "read-start")!.disabled).toBe(false);
    applyEvent({ type: "SessionState", id: 21, state: "Disconnected", reason: "Remote" });
    await warten();
    expect(target.querySelector("[data-testid='read-bar']")).toBeNull();
    unmount(app);
  });

  it("Lesen gesperrt, solange die Box noch sendet; erneuter Klick hebt die Auswahl auf", async () => {
    const s = oeffne(22);
    daten(22, LISTE);
    const { target, app } = einhaengen(s);
    await warten();
    const nr = target.querySelector<HTMLElement>(".msgno")!;
    nr.click();
    await warten();
    expect(nr.getAttribute("aria-checked")).toBe("true");
    expect(knopf(target, "read-start")!.disabled).toBe(true);
    daten(22, "1(DX)-->");
    await warten();
    expect(knopf(target, "read-start")!.disabled).toBe(false);
    target.querySelector<HTMLElement>(".msgno")!.click();
    await warten();
    expect(target.querySelector("[data-testid='read-bar']")).toBeNull();
    unmount(app);
  });

  it("Senden scheitert: die Reihe endet", async () => {
    const { target, app } = await mitAuswahl();
    vi.mocked(send).mockRejectedValueOnce("Sitzung ist nicht verbunden");
    knopf(target, "read-start")!.click();
    await warten();
    daten(21, "1(DX)-->");
    await warten();
    expect(gesendet()).toHaveLength(1);
    expect(target.textContent).toContain("Sitzung ist nicht verbunden");
    unmount(app);
  });
});

describe("TerminalPane: Uhrzeit nach Einstellung", () => {
  beforeEach(() => {
    resetTerminal();
    document.body.innerHTML = "";
  });

  it("deutsch 24 Stunden, unabhängig von der Systemsprache", async () => {
    const system = vi.spyOn(Date.prototype, "toLocaleTimeString").mockReturnValue("6:58:07 PM");
    setLang("de");
    einstellungen();
    const s = oeffne(23);
    addCommand(23, "L");
    const { target, app } = einhaengen(s);
    await warten();
    const zeiten = [...target.querySelectorAll("time")].map((x) => x.textContent);
    expect(zeiten.length).toBeGreaterThan(0);
    for (const z of zeiten) expect(z).toMatch(/^\d{2}:\d{2}:\d{2}$/);
    unmount(app);
    system.mockRestore();
  });
});

describe("TerminalPane: langer Verlauf", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    einstellungen();
  });

  // Sonst wächst die Arbeit je Paket mit dem Verlauf, und die Anzeige hinkt dem Funk minutenlang nach.
  it("ein neues Paket bereitet nur den letzten Block neu auf", async () => {
    const s = oeffne();
    const paket = (n: number) => applyEvent({ type: "SessionData", id: 1, text: `${n} OE0AAA > OE0BBB ${"x".repeat(200)}\n` });
    for (let n = 0; n < 200; n++) paket(n);
    addCommand(1, "eigene Zeile");
    for (let n = 200; n < 400; n++) paket(n);
    const { target, app } = einhaengen(s);
    await warten();
    expect(get(transcripts)[1].length).toBeGreaterThan(15);
    aufbereitet.texte.length = 0;
    const vorher = target.querySelector(".e-out")!.firstElementChild;
    for (let n = 400; n < 403; n++) {
      paket(n);
      await warten();
    }
    expect(aufbereitet.texte.length).toBeLessThanOrEqual(6);
    expect(target.textContent).toContain("402 OE0AAA");
    expect(target.querySelector(".e-out")!.firstElementChild).toBe(vorher);
    unmount(app);
  });

  // Ein Absatz mitten in einer Zeile ergäbe einen Umbruch, den niemand gesendet hat.
  it("nur Blöcke aus ganzen Zeilen sind eigene Absätze", async () => {
    const s = oeffne();
    // Drei Blöcke: 1 endet mitten in der Zeile, 2 beendet sie, 3 und 4 beginnen am Zeilenanfang.
    const zeile = `${"y".repeat(99)}\n`;
    const text = ["x".repeat(4000), `${"x".repeat(99)}\n${zeile.repeat(39)}`, zeile.repeat(40), "Ende"];
    for (const t of text) applyEvent({ type: "SessionData", id: 1, text: t });
    const { target, app } = einhaengen(s);
    await warten();
    const bloecke = [...target.querySelectorAll<HTMLElement>(".e-out > span")];
    expect(bloecke.map((b) => b.textContent).join("")).toBe(text.join(""));
    for (const [n, b] of bloecke.entries()) {
      if (!b.classList.contains("blk")) continue;
      expect(b.textContent!.endsWith("\n")).toBe(true);
      expect(n === 0 || bloecke[n - 1].textContent!.endsWith("\n")).toBe(true);
    }
    expect(bloecke[0].classList.contains("blk")).toBe(false);
    expect(bloecke[1].classList.contains("blk")).toBe(false);
    expect(bloecke[2].classList.contains("blk")).toBe(true);
    unmount(app);
  });
});

describe("Lange Verläufe: nur Sichtbares wird berechnet", () => {
  let target: HTMLElement;
  let app: ReturnType<typeof mount>;
  beforeEach(() => {
    resetTerminal();
    einstellungen("simple");
    target = document.createElement("div");
    document.body.append(target);
  });
  afterEach(() => {
    unmount(app);
    target.remove();
  });
  const out = (text: string) => ({ k: "out" as const, text, time: 0 });

  it("gibt Blöcken ihre Zeilenzahl als geschätzte Höhe mit", async () => {
    const session = oeffne();
    transcripts.set({ 1: [out("a\nb\nc\n"), out("d\ne")] });
    app = mount(TerminalPane, { target, props: { session } });
    await warten();
    const e = target.querySelector<HTMLElement>(".e-out")!;
    expect(e.style.getPropertyValue("--z")).toBe("5");
    expect((e.firstElementChild as HTMLElement).style.getPropertyValue("--z")).toBe("3");
  });

  it("bleibt unten, wenn Blöcke höher sind als geschätzt, aber nicht nach dem Hochblättern", async () => {
    const session = oeffne();
    transcripts.set({ 1: [out("a\n")] });
    app = mount(TerminalPane, { target, props: { session } });
    await warten();
    const el = target.querySelector<HTMLElement>(".term-scroll")!;
    let hoehe = 1000;
    Object.defineProperty(el, "scrollHeight", { get: () => hoehe });
    Object.defineProperty(el, "clientHeight", { get: () => 200 });
    const sichtbar = () => el.firstElementChild!.dispatchEvent(new Event("contentvisibilityautostatechange", { bubbles: true }));
    el.scrollTop = 800;
    el.dispatchEvent(new Event("scroll"));
    hoehe = 1500;
    el.dispatchEvent(new Event("scroll"));
    sichtbar();
    expect(el.scrollTop).toBe(1500);
    el.scrollTop = 300;
    el.dispatchEvent(new Event("scroll"));
    hoehe = 1800;
    sichtbar();
    expect(el.scrollTop).toBe(300);
  });
});
