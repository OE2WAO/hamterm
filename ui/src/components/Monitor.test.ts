import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.reject("Platte voll")),
  startCapture: vi.fn(() => Promise.resolve("C:/cap.pcap")),
  stopCapture: vi.fn(() => Promise.resolve()),
  traceStart: vi.fn(() => Promise.resolve(7)),
  traceStop: vi.fn(() => Promise.resolve()),
}));

import Monitor from "./Monitor.svelte";
import { saveSettings, traceStart } from "../lib/api";
import { monitorTab, traces } from "../lib/trace";
import { aprsTrackPick } from "../lib/aprs";
import { setLang } from "../lib/i18n";
import { copyText, type FormatOpts } from "../lib/monitorFormat";
import type { MonitorEntry } from "../lib/api";
import { applyEvent, capturing, monitorEntries, monitorFrozen, notice, settings, view } from "../lib/stores";

const frame = (text: string) =>
  applyEvent({ type: "Monitor", time_ms: 1, port: 1, dir: "Rx", summary: null, text, raw: [] });

describe("Monitor", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    monitorEntries.set([]);
    monitorFrozen.set(null);
    capturing.set(false);
    notice.set(null);
    settings.set({
      station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
      ports: [],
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
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it.each(["hamterm", "tnc"] as const)("APRS-Position (%s): nur diese Zeile zeigt per Symbol auf die Karte", (format) => {
    settings.update((s) => ({ ...s!, monitor: { ...s!.monitor, format } }));
    view.set("monitor");
    aprsTrackPick.set(null);
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    frame("ohne Position");
    applyEvent({ type: "Monitor", time_ms: 2, port: 1, dir: "Rx", summary: null, text: "mit Position", raw: [], aprs: { key: "N0CALL-9", ms: 42 } });
    flushSync();
    const zeilen = [...ziel.querySelectorAll(".fr")];
    expect(zeilen[0]!.querySelector('[data-action="aprs-map"]')).toBeNull();
    // Klick auf die Zeile selbst (z. B. beim Markieren von Text) wechselt nicht.
    (zeilen[1] as HTMLElement).click();
    expect(get(view)).toBe("monitor");
    const knopf = zeilen[1]!.querySelector('[data-action="aprs-map"]') as HTMLButtonElement;
    expect(knopf.tagName).toBe("BUTTON");
    expect(knopf.title).toBe("Auf der APRS-Karte zeigen");
    expect(knopf.getAttribute("aria-label")).toBe("Auf der APRS-Karte zeigen");
    knopf.click();
    expect(get(view)).toBe("aprs");
    const erste = get(aprsTrackPick);
    expect(erste).toEqual({ key: "N0CALL-9", ms: 42 });
    // Erneuter Klick: neues Objekt, damit die Karte wieder zentriert.
    knopf.click();
    expect(get(aprsTrackPick)).not.toBe(erste);
    unmount(c);
  });

  it("Bild auf/ab blättert die Liste seitenweise", async () => {
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    flushSync();
    const liste = ziel.querySelector(".mon-list") as HTMLElement;
    Object.defineProperty(liste, "clientHeight", { configurable: true, value: 300 });
    liste.scrollTop = 1000;
    const druecken = (el: EventTarget, key: string, mod: KeyboardEventInit = {}) => {
      const ev = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...mod });
      el.dispatchEvent(ev);
      return ev;
    };
    // Ohne Fokus (Ansicht Monitor) und aus dem Filterfeld.
    expect(druecken(document.body, "PageUp").defaultPrevented).toBe(true);
    expect(liste.scrollTop).toBe(740);
    druecken(ziel.querySelector('input[type="search"]')!, "PageDown");
    expect(liste.scrollTop).toBe(1000);
    druecken(liste, "PageUp");
    expect(liste.scrollTop).toBe(740);
    // Fokus auf einem Knopf außerhalb (z. B. Leiste links): blättert auch.
    const knopf = document.body.appendChild(document.createElement("button"));
    druecken(knopf, "PageDown");
    expect(liste.scrollTop).toBe(1000);
    // Fremdes Eingabefeld behält die Taste.
    const feld = document.body.appendChild(document.createElement("input"));
    expect(druecken(feld, "PageUp").defaultPrevented).toBe(false);
    expect(liste.scrollTop).toBe(1000);
    // Mit Strg bleibt die Taste unberührt.
    expect(druecken(document.body, "PageUp", { ctrlKey: true }).defaultPrevented).toBe(false);
    expect(liste.scrollTop).toBe(1000);
    unmount(c);
  });

  it.each(["hamterm", "tnc"] as const)("Info aus (%s): Zeile bleibt, Inhalt fehlt auch beim Kopieren", async (format) => {
    settings.update((s) => ({ ...s!, monitor: { ...s!.monitor, info: false, hex: true, format } }));
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    const summary = { src: "OE2WAO", dst: "OE2XZR", via: [], kind: "I", category: "Info" as const, ns: 1, nr: 2, pf: null, pid: 240, len: 6 };
    applyEvent({ type: "Monitor", time_ms: 1, port: 1, dir: "Rx", summary, text: "Geheim", raw: [0xab], plain: "Klar" });
    flushSync();
    const zeile = ziel.querySelector(".fr")!;
    expect(zeile.textContent).toContain("OE2WAO>OE2XZR");
    expect(zeile.textContent).toContain("I12");
    expect(zeile.textContent).not.toMatch(/Geheim|Klar|ab$/);
    const schreiben = vi.fn((_: string) => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: schreiben } });
    zeile.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    flushSync();
    (document.querySelector('[data-action="copy"]') as HTMLElement).click();
    expect(schreiben.mock.calls[0][0]).toContain("OE2WAO>OE2XZR");
    expect(schreiben.mock.calls[0][0]).not.toMatch(/Geheim|Klar/);
    unmount(c);
  });

  it("Dock-Monitor: Bild auf/ab nur bei Fokus im Monitor", async () => {
    const c = mount(Monitor, { target: ziel, props: { mode: "dock" } });
    flushSync();
    const liste = ziel.querySelector(".mon-list") as HTMLElement;
    Object.defineProperty(liste, "clientHeight", { configurable: true, value: 300 });
    liste.scrollTop = 1000;
    const ev = new KeyboardEvent("keydown", { key: "PageUp", bubbles: true, cancelable: true });
    document.body.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(false);
    expect(liste.scrollTop).toBe(1000);
    liste.dispatchEvent(new KeyboardEvent("keydown", { key: "PageUp", bubbles: true, cancelable: true }));
    expect(liste.scrollTop).toBe(740);
    unmount(c);
  });

  it("ausgeblendeter Monitor (TRACE-Tab gewählt) fängt Bild auf/ab nicht ab", async () => {
    const huelle = ziel.appendChild(document.createElement("div"));
    huelle.hidden = true;
    const c = mount(Monitor, { target: huelle, props: { mode: "full" } });
    flushSync();
    const liste = ziel.querySelector(".mon-list") as HTMLElement;
    Object.defineProperty(liste, "clientHeight", { configurable: true, value: 300 });
    liste.scrollTop = 1000;
    const ev = new KeyboardEvent("keydown", { key: "PageUp", bubbles: true, cancelable: true });
    document.body.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(false);
    expect(liste.scrollTop).toBe(1000);
    // Wieder sichtbar: blättert wie gewohnt.
    huelle.hidden = false;
    const ev2 = new KeyboardEvent("keydown", { key: "PageUp", bubbles: true, cancelable: true });
    document.body.dispatchEvent(ev2);
    expect(ev2.defaultPrevented).toBe(true);
    expect(liste.scrollTop).toBe(740);
    unmount(c);
  });

  it("gepackter Chat: Bytes über die Luft und darunter im selben Frame der Klartext", async () => {
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    applyEvent({ type: "Monitor", time_ms: 1, port: 1, dir: "Rx", summary: null, text: "hamterm CHAT/1 Z 12 B: ␀ä#k", raw: [], plain: "Hallo OM\n" });
    applyEvent({ type: "Monitor", time_ms: 2, port: 1, dir: "Rx", summary: null, text: "hamterm CHAT/1 Z 9 B: q§", raw: [], plain_missing: true });
    applyEvent({ type: "Monitor", time_ms: 3, port: 1, dir: "Rx", summary: null, text: "hamterm FILE/3 250 B: PK…", raw: [] });
    flushSync();
    const zeilen = [...ziel.querySelectorAll(".fr")];
    expect(zeilen).toHaveLength(3);
    const p = zeilen[0].querySelector('[data-testid="mon-plain"]')!;
    expect(zeilen[0].querySelector(".c-txt")!.textContent).toBe("hamterm CHAT/1 Z 12 B: ␀ä#k");
    expect(p.textContent).toBe("Klartext (entpackt)Hallo OM\n");
    expect(zeilen[1].querySelector('[data-testid="mon-plain-missing"]')!.textContent).toContain("Neuvorladen");
    // Dateidaten: nur was über die Luft geht.
    expect(zeilen[2].querySelector(".mon-plain")).toBeNull();
    unmount(c);
  });

  it("Schalter Port: Name des Ports je Frame, abschaltbar", async () => {
    vi.mocked(saveSettings).mockResolvedValueOnce(undefined);
    const s = get(settings)!;
    settings.set({
      ...s,
      ports: [
        {
          id: 1,
          name: "TH-D72",
          kind: { type: "kiss_serial", device: "COM16", baud: 9600, channel: 0, init: "kenwood", init_lines: [], exit_kiss: false },
          link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
          tx_charset: "Windows1252",
        },
      ],
    });
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    frame("über den D72");
    flushSync();
    // Ältere Einstellungen ohne `port`: Anzeige an.
    expect(ziel.querySelector('[data-testid="mon-port"]')?.textContent).toBe("TH-D72");
    const knopf = [...ziel.querySelectorAll("button.tog")].find((b) => b.textContent === "Port") as HTMLButtonElement;
    expect(knopf.getAttribute("aria-pressed")).toBe("true");
    knopf.click();
    await tick();
    await tick();
    expect(get(settings)?.monitor.port).toBe(false);
    expect(ziel.querySelector('[data-testid="mon-port"]')).toBeNull();
    unmount(c);
  });

  it("Dock-Monitor: Höhe am Griff mit Pfeiltasten, gespeichert", async () => {
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    const c = mount(Monitor, { target: ziel, props: { mode: "dock" } });
    flushSync();
    const dock = ziel.querySelector(".dock") as HTMLElement;
    expect(dock.style.height).toBe("236px");
    const griff = ziel.querySelector("[data-testid='dock-grip']") as HTMLElement;
    griff.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true, cancelable: true }));
    await tick();
    await tick();
    expect(get(settings)?.monitor.dock_height).toBe(260);
    expect(dock.style.height).toBe("260px");
    // Untergrenze.
    for (let i = 0; i < 20; i++) griff.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true }));
    await tick();
    await tick();
    expect(get(settings)?.monitor.dock_height).toBe(110);
    unmount(c);
    vi.mocked(saveSettings).mockImplementation(() => Promise.reject("Platte voll"));
  });

  it("Anzeigeformat: Auswahlliste hamterm/TNC, ohne Wert hamterm, Wechsel speichert", async () => {
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    flushSync();
    const sel = ziel.querySelector('select[aria-label="Anzeigeformat"]') as HTMLSelectElement;
    expect([...sel.options].map((o) => o.textContent)).toEqual(["hamterm", "TNC"]);
    expect(sel.value).toBe("hamterm");
    sel.value = "tnc";
    sel.dispatchEvent(new Event("change", { bubbles: true }));
    await tick();
    await tick();
    expect(get(settings)?.monitor.format).toBe("tnc");
    expect(sel.value).toBe("tnc");
    unmount(c);
    vi.mocked(saveSettings).mockImplementation(() => Promise.reject("Platte voll"));
  });

  it("Pause friert die Anzeige ein, der Puffer sammelt weiter", async () => {
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    frame("eins");
    flushSync();
    expect(ziel.textContent).toContain("eins");
    (ziel.querySelector('button[aria-label="Anhalten"]') as HTMLButtonElement).click();
    frame("zwei");
    flushSync();
    expect(ziel.textContent).not.toContain("zwei");
    expect(get(monitorEntries)).toHaveLength(2);
    (ziel.querySelector('button[aria-label="Fortsetzen"]') as HTMLButtonElement).click();
    flushSync();
    expect(ziel.textContent).toContain("zwei");
    unmount(c);
  });

  it("zugeklappter Dock-Monitor bleibt nach Ansichtswechsel zu", async () => {
    vi.mocked(saveSettings).mockResolvedValueOnce(undefined);
    let c = mount(Monitor, { target: ziel, props: { mode: "dock" } });
    flushSync();
    expect(ziel.querySelector(".mon-list")).not.toBeNull();
    (ziel.querySelector('button[aria-label="Ein-/Ausklappen"]') as HTMLButtonElement).click();
    await tick();
    await tick();
    expect(get(settings)?.monitor.dock_open).toBe(false);
    expect(ziel.querySelector(".mon-list")).toBeNull();
    // Wechsel in die Vollansicht und zurück: Komponente wird neu aufgebaut.
    unmount(c);
    ziel.innerHTML = "";
    c = mount(Monitor, { target: ziel, props: { mode: "dock" } });
    flushSync();
    expect(ziel.querySelector(".mon-list")).toBeNull();
    expect(ziel.querySelector(".dock.closed")).not.toBeNull();
    unmount(c);
  });

  it("zeigt einen Hinweis, wenn das Speichern eines Schalters scheitert", async () => {
    const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
    const debug = [...ziel.querySelectorAll("button.tog")].find((b) => b.textContent === "Debug") as HTMLButtonElement;
    debug.click();
    await tick();
    await tick();
    expect(saveSettings).toHaveBeenCalled();
    // Fehlgeschlagen: Schalter springt auf den gespeicherten Stand zurück, Hinweis erscheint.
    expect(get(settings)?.monitor.debug).toBe(false);
    expect(get(notice)?.key).toBe("notice_settings_save_failed");
    expect(get(notice)?.vars.error).toContain("Platte voll");
    unmount(c);
  });

  describe("TNC-Format und Kopieren", () => {
    const mk = (src: string, text: string, kind = "I"): MonitorEntry => ({
      time_ms: 1_700_000_000_000,
      port: 1 as MonitorEntry["port"],
      dir: "Rx",
      summary: { src, dst: "OE2WAO", via: [], kind, category: "Info", ns: 4, nr: 2, pf: null, pid: 0xf0, len: text.length },
      text,
      raw: [1, 2],
    });
    const e1 = mk("OE2XZR", "Hallo\r");
    const e2 = mk("DB0ABC", "Zweiter");
    const e3 = mk("DL1XYZ", "Dritter");
    const opts: FormatOpts = {
      showTime: true,
      showHex: false,
      showDetails: true,
      portName: () => "AXUDP",
      plainLabel: "Klartext",
      plainMissing: "Gepackter Chat: Klartext fehlt, bis der Verlauf neu geladen wird.",
    };

    function aufbauen(format: "hamterm" | "tnc", eintraege: MonitorEntry[]) {
      const s = get(settings)!;
      settings.set({ ...s, ports: [{ id: 1, name: "AXUDP" }] as never, monitor: { ...s.monitor, format } });
      monitorEntries.set(eintraege);
      const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
      flushSync();
      return c;
    }
    function kopieren(auswahl: (r: Range, fr: Element[]) => void) {
      const fr = [...ziel.querySelectorAll(".fr")];
      const r = document.createRange();
      auswahl(r, fr);
      const sel = window.getSelection()!;
      sel.removeAllRanges();
      sel.addRange(r);
      const ev = new Event("copy", { bubbles: true, cancelable: true });
      const setData = vi.fn();
      Object.defineProperty(ev, "clipboardData", { value: { setData } });
      ziel.querySelector(".mon-list")!.dispatchEvent(ev);
      return { ev, setData };
    }
    const ueberZwei = (r: Range, fr: Element[]) => {
      r.setStartBefore(fr[0]);
      r.setEndAfter(fr[1]);
    };

    it("TNC: Kopf ohne Richtungspfeil, Text darunter", () => {
      const c = aufbauen("tnc", [e1]);
      const kopf = ziel.querySelector(".fr.tnc .tnc-head")!;
      expect(kopf.textContent).toMatch(/OE2XZR>OE2WAO <I[^>]*>:$/);
      expect(kopf.textContent).not.toContain("▶");
      expect(kopf.textContent).not.toContain("◀");
      expect(ziel.querySelector(".tnc-txt")?.textContent).toBe("Hallo");
      unmount(c);
    });

    it("Markierung über zwei Frames kopiert im hamterm-Format", () => {
      const c = aufbauen("hamterm", [e1, e2]);
      const { ev, setData } = kopieren(ueberZwei);
      expect(setData).toHaveBeenCalledWith("text/plain", copyText([e1, e2], "hamterm", opts));
      expect(ev.defaultPrevented).toBe(true);
      unmount(c);
    });

    it("Markierung über zwei Frames kopiert im TNC-Format", () => {
      const c = aufbauen("tnc", [e1, e2]);
      const { ev, setData } = kopieren(ueberZwei);
      expect(setData).toHaveBeenCalledWith("text/plain", copyText([e1, e2], "tnc", opts));
      expect(ev.defaultPrevented).toBe(true);
      unmount(c);
    });

    it("Markierung innerhalb eines Textfeldes bleibt dem Browser", () => {
      const c = aufbauen("hamterm", [e1, e2]);
      const { ev, setData } = kopieren((r, fr) => {
        const t = fr[0].querySelector(".c-txt")!.firstChild!;
        r.setStart(t, 1);
        r.setEnd(t, 3);
      });
      expect(setData).not.toHaveBeenCalled();
      expect(ev.defaultPrevented).toBe(false);
      unmount(c);
    });

    for (const fmt of ["hamterm", "tnc"] as const) {
      const pfad = fmt === "tnc" ? ".tnc-head" : ".c-path";
      const text = fmt === "tnc" ? ".tnc-txt" : ".c-txt";
      it(`${fmt}: Doppelklick auf ein Rufzeichen bleibt dem Browser`, () => {
        const c = aufbauen(fmt, [e1, e2]);
        const { ev, setData } = kopieren((r, fr) => {
          const t = fr[0].querySelector(pfad)!.firstChild!;
          r.setStart(t, 0);
          r.setEnd(t, 3);
        });
        expect(setData).not.toHaveBeenCalled();
        expect(ev.defaultPrevented).toBe(false);
        unmount(c);
      });
      it(`${fmt}: Dreifachklick auf den Text (Ende in Folgefeld/-zeile) bleibt dem Browser`, () => {
        const c = aufbauen(fmt, [e1, e2]);
        const feld = kopieren((r, fr) => {
          const t = fr[0].querySelector(text)!;
          r.setStart(t.firstChild!, 0);
          r.setEnd(t.nextElementSibling ?? fr[1], 0);
        });
        expect(feld.setData).not.toHaveBeenCalled();
        expect(feld.ev.defaultPrevented).toBe(false);
        unmount(c);
      });
      it(`${fmt}: Markierung über Pfad und Text einer Zeile kopiert das Format`, () => {
        const c = aufbauen(fmt, [e1, e2]);
        const { ev, setData } = kopieren((r, fr) => {
          r.setStart(fr[0].querySelector(pfad)!.firstChild!, 2);
          r.setEnd(fr[0].querySelector(text)!.firstChild!, 3);
        });
        expect(setData).toHaveBeenCalledWith("text/plain", copyText([e1], fmt, opts));
        expect(ev.defaultPrevented).toBe(true);
        unmount(c);
      });
    }

    it("Strg+A in der Liste markiert nur die Liste, Strg+C kopiert alle Zeilen", () => {
      const c = aufbauen("hamterm", [e1, e2, e3]);
      const liste = ziel.querySelector(".mon-list") as HTMLElement;
      const ev = new KeyboardEvent("keydown", { key: "a", ctrlKey: true, bubbles: true, cancelable: true });
      liste.dispatchEvent(ev);
      expect(ev.defaultPrevented).toBe(true);
      const sel = window.getSelection()!;
      expect(sel.anchorNode).toBe(liste);
      const copy = new Event("copy", { bubbles: true, cancelable: true });
      const setData = vi.fn();
      Object.defineProperty(copy, "clipboardData", { value: { setData } });
      liste.dispatchEvent(copy);
      expect(setData).toHaveBeenCalledWith("text/plain", copyText([e1, e2, e3], "hamterm", opts));
      unmount(c);
    });

    it("Port ohne Namen (gelöscht) wie ohne Port: keine Spalte", () => {
      const c = aufbauen("hamterm", [{ ...e1, port: 9 as MonitorEntry["port"] }]);
      expect(ziel.querySelector('[data-testid="mon-port"]')).toBeNull();
      unmount(c);
    });

    it("Markierung endet am Anfang der nächsten Zeile: diese bleibt draußen", () => {
      const c = aufbauen("hamterm", [e1, e2]);
      const { ev, setData } = kopieren((r, fr) => {
        r.setStart(fr[0].querySelector(".c-txt")!.firstChild!, 1);
        r.setEnd(fr[1].firstChild!, 0);
      });
      expect(setData).toHaveBeenCalledWith("text/plain", copyText([e1], "hamterm", opts));
      expect(ev.defaultPrevented).toBe(true);
      unmount(c);
    });

    it("Markierung beginnt am Ende der vorigen Zeile: diese bleibt draußen", () => {
      const c = aufbauen("hamterm", [e1, e2]);
      const { setData } = kopieren((r, fr) => {
        r.setStart(fr[0], fr[0].childNodes.length);
        r.setEnd(fr[1].querySelector(".c-txt")!.firstChild!, 3);
      });
      expect(setData).toHaveBeenCalledWith("text/plain", copyText([e2], "hamterm", opts));
      unmount(c);
    });

    it("TNC: Debug-Eintrag zeigt erste Zeile im Kopf, Rest darunter", () => {
      const dbg: MonitorEntry = { time_ms: 1_700_000_000_000, port: 1 as MonitorEntry["port"], dir: "Debug", summary: null, text: "eins\nzwei\ndrei\n", raw: [] };
      const s = get(settings)!;
      settings.set({ ...s, monitor: { ...s.monitor, debug: true } });
      const c = aufbauen("tnc", [dbg]);
      expect(ziel.querySelector(".tnc-head")!.textContent).toMatch(/\*\*\* eins$/);
      expect(ziel.querySelector(".tnc-txt")!.textContent).toBe("zwei\ndrei");
      unmount(c);
    });

    it("Filter aktiv: kopiert genau die sichtbaren Zeilen", async () => {
      const c = aufbauen("hamterm", [e1, e2, e3]);
      const feld = ziel.querySelector('input[type="search"]') as HTMLInputElement;
      feld.value = "DB0ABC";
      feld.dispatchEvent(new Event("input", { bubbles: true }));
      await tick();
      expect(ziel.querySelectorAll(".fr").length).toBe(1);
      feld.value = "";
      feld.dispatchEvent(new Event("input", { bubbles: true }));
      await tick();
      // Einen Frame per Filter ausblenden: Status-Frames aus.
      const s = get(settings)!;
      const status = { ...e2, summary: { ...e2.summary!, category: "Status" as const } };
      settings.set({ ...s, monitor: { ...s.monitor, status: false } });
      monitorEntries.set([e1, status, e3]);
      await tick();
      expect(ziel.querySelectorAll(".fr").length).toBe(2);
      const { setData } = kopieren(ueberZwei);
      expect(setData).toHaveBeenCalledWith("text/plain", copyText([e1, e3], "hamterm", opts));
      unmount(c);
    });
  });
  describe("angezeigte Zeilen", () => {
    function zeichnen(lines: number | undefined, n: number): number {
      const s = get(settings)!;
      settings.set({ ...s, monitor: { ...s.monitor, ...(lines === undefined ? {} : { lines }) } });
      for (let i = 0; i < n; i++) frame(`t${i}`);
      const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
      flushSync();
      const z = ziel.querySelectorAll(".fr").length;
      unmount(c);
      return z;
    }
    it("ohne Einstellung 500", () => {
      expect(zeichnen(undefined, 1200)).toBe(500);
    });
    it("lines 1000 zeichnet 1000 von 1200", () => {
      expect(zeichnen(1000, 1200)).toBe(1000);
    });
  });
  describe("TRACE-Menü", () => {
    const eintrag = (dir: "Tx" | "Rx" | "Debug", category: "Info" | "Ui" | "Status" | null): MonitorEntry => ({
      time_ms: 1,
      port: 2,
      dir,
      summary: category
        ? { src: "DB0AAA", dst: "DB0BBB", via: [], kind: "I", category, ns: null, nr: null, pf: null, pid: null, len: 3 }
        : null,
      text: "hallo",
      raw: [],
    });
    const rechtsklick = (el: Element) =>
      el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 50, clientY: 60 }));

    beforeEach(() => {
      traces.set([]);
      monitorTab.set(null);
      vi.mocked(traceStart).mockClear();
    });

    const punkte = () => [...document.body.querySelectorAll('.call-menu [role="menuitem"]')].map((b) => b.textContent);

    it("Rechtsklick auf I-Frame im Vollbild zeigt Kopieren und TRACE, Klick öffnet", async () => {
      monitorEntries.set([eintrag("Rx", "Info")]);
      const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
      flushSync();
      rechtsklick(ziel.querySelector(".fr")!);
      await tick();
      expect(punkte()).toEqual(["Kopieren", "TRACE"]);
      const punkt = document.body.querySelector('.call-menu [data-action="trace"]') as HTMLElement;
      punkt.click();
      await tick();
      expect(traceStart).toHaveBeenCalledWith(2, "DB0AAA", "DB0BBB");
      expect(document.body.querySelector(".call-menu")).toBeNull();
      unmount(c);
    });

    it("UI-Frames, Debug-Zeilen und angedockter Monitor: nur Kopieren, kein TRACE", async () => {
      monitorEntries.set([eintrag("Rx", "Ui"), eintrag("Debug", null)]);
      const voll = mount(Monitor, { target: ziel, props: { mode: "full" } });
      flushSync();
      for (const z of ziel.querySelectorAll(".fr")) {
        rechtsklick(z);
        await tick();
        expect(punkte()).toEqual(["Kopieren"]);
        (document.body.querySelector(".menu-backdrop") as HTMLElement).dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
        await tick();
      }
      unmount(voll);
      monitorEntries.set([eintrag("Rx", "Info")]);
      const dock = mount(Monitor, { target: ziel, props: { mode: "dock" } });
      flushSync();
      for (const z of ziel.querySelectorAll(".fr")) rechtsklick(z);
      await tick();
      expect(punkte()).toEqual(["Kopieren"]);
      unmount(dock);
    });

    it("Kopieren ohne Markierung kopiert die angeklickte Zeile, mit Markierung die Markierung", async () => {
      const writeText = vi.fn(() => Promise.resolve());
      Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
      monitorEntries.set([eintrag("Rx", "Info")]);
      const c = mount(Monitor, { target: ziel, props: { mode: "full" } });
      flushSync();
      window.getSelection()?.removeAllRanges();
      rechtsklick(ziel.querySelector(".fr")!);
      await tick();
      (document.body.querySelector('.call-menu [data-action="copy"]') as HTMLElement).click();
      await tick();
      expect(writeText).toHaveBeenCalledTimes(1);
      const zeile = (writeText.mock.calls[0] as unknown as [string])[0];
      expect(zeile).toContain("DB0AAA");
      expect(zeile).toContain("hallo");
      expect(document.body.querySelector(".call-menu")).toBeNull();

      const txt = [...ziel.querySelectorAll(".fr *")].find((n) => n.childNodes.length === 1 && n.textContent === "hallo")!;
      const r = document.createRange();
      r.setStart(txt.firstChild!, 1);
      r.setEnd(txt.firstChild!, 4);
      window.getSelection()!.removeAllRanges();
      window.getSelection()!.addRange(r);
      rechtsklick(ziel.querySelector(".fr")!);
      await tick();
      (document.body.querySelector('.call-menu [data-action="copy"]') as HTMLElement).click();
      await tick();
      expect((writeText.mock.calls[1] as unknown as [string])[0]).toBe("all");
      window.getSelection()!.removeAllRanges();
      unmount(c);
    });
  });
});
