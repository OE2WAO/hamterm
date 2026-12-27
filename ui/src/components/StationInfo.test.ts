import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  stationInfo: vi.fn(),
  openUrl: vi.fn(() => Promise.resolve()),
  disconnect: vi.fn(() => Promise.resolve()),
  fetchPeerInfo: vi.fn(() => Promise.resolve()),
}));

import InfoPanel from "./InfoPanel.svelte";
import Terminal from "./Terminal.svelte";
import TabBar from "./TabBar.svelte";
import TerminalPane from "./TerminalPane.svelte";
import { fetchPeerInfo, openUrl, stationInfo } from "../lib/api";
import { setLang } from "../lib/i18n";
import { clearStationCache } from "../lib/stationCache";
import { applyEvent, dialog, muted, resetTerminal, sessions, settings, stationFocus, transcripts, view } from "../lib/stores";

type Kind = "User" | "Mailbox" | "Digi";

const station = (kind: Kind) => ({
  call: "OE2XZR", kind, name: "Zell am See", qth: "Zell", locator: "JN67NT", email: "box@oe2xzr.example", website: "https://example.org/x",
  notes: "Gute Box", preferred_port: 4,
});
const kennt = (kind: Kind = "Mailbox") => ({
  station: station(kind),
  stats: { last_ms: Date.UTC(2026, 10, 20, 12, 0), count: 7 },
  distance_km: 15.2,
  bearing_deg: 155.8,
  compass: "SE",
});
const unbekannt = { station: null, stats: { last_ms: null, count: 0 }, distance_km: null, bearing_deg: null, compass: null };

const zeilenVon = (t: HTMLElement) =>
  [...t.querySelectorAll("dt")].map((d) => [d.textContent, d.nextElementSibling?.textContent]);

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function oeffne(remote = "OE2XZR-8", id = 1) {
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote, port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
  applyEvent({ type: "SessionState", id, state: "Connected", reason: null });
  return get(sessions).find((s) => s.id === id)!;
}

function einhaengen(comp: never, props: Record<string, unknown>) {
  const target = document.createElement("div");
  document.body.appendChild(target);
  return { target, app: mount(comp, { target, props }) };
}

describe("Info-Spalte, Tab-Symbol, Rufzeichen-Menü", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    clearStationCache();
    stationFocus.set(null);
    view.set("terminal");
    document.body.innerHTML = "";
    settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [{ id: 4, name: "AXUDP" }], ui: { theme: "system", lang: "de" } } as never);
    vi.mocked(stationInfo).mockReset();
    vi.mocked(openUrl).mockClear();
  });

  it("zeigt bei bekannter Station Verzeichnisdaten, öffnet Webseite und springt zum Bearbeiten", async () => {
    vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
    const s = oeffne();
    const { target, app } = einhaengen(InfoPanel as never, { session: s });
    await warten();
    const text = target.textContent ?? "";
    expect(stationInfo).toHaveBeenCalledWith("OE2XZR-8");
    for (const w of ["Mailbox", "Zell am See", "Zell", "JN67NT", "15,2 km · 156° SE", "Gute Box"]) expect(text).toContain(w);
    const lokal = new Date(Date.UTC(2026, 10, 20, 12, 0));
    const p = (n: number) => String(n).padStart(2, "0");
    expect(text).toContain(`${p(lokal.getDate())}.${p(lokal.getMonth() + 1)}.${lokal.getFullYear()} ${p(lokal.getHours())}:${p(lokal.getMinutes())}`);
    expect(text).toContain("box@oe2xzr.example");
    expect(zeilenVon(target)).toContainEqual(["Bevorzugter Port", "AXUDP"]);
    expect(target.querySelector(".avatar")?.classList.contains("k-mailbox")).toBe(true);
    expect(target.querySelector(".chip.k-mailbox")).not.toBeNull();
    expect(target.querySelector(".inf-name")?.textContent).toContain("Zell am See");
    expect(target.querySelector(".inf-name")?.textContent).toContain("Verbunden");
    const zeilen = [...target.querySelectorAll("dt")].map((d) => [d.textContent, d.nextElementSibling?.textContent]);
    expect(zeilen).toContainEqual(["Verbindungen", "7"]);
    (target.querySelector(".lnk-btn") as HTMLButtonElement).click();
    expect(openUrl).toHaveBeenCalledWith("https://example.org/x");
    [...target.querySelectorAll("button")].find((b) => b.textContent === "Bearbeiten")!.click();
    expect(get(stationFocus)).toEqual({ call: "OE2XZR" });
    expect(get(view)).toBe("stations");
    unmount(app);
  });

  it("Letzte Verbindung folgt der Oberflächensprache", async () => {
    vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
    setLang("en");
    const { target, app } = einhaengen(InfoPanel as never, { session: oeffne() });
    await warten();
    const l = new Date(Date.UTC(2026, 10, 20, 12, 0));
    const p = (n: number) => String(n).padStart(2, "0");
    const en = `${p(l.getMonth() + 1)}/${p(l.getDate())}/2026 ${l.getHours() % 12 || 12}:${p(l.getMinutes())} ${l.getHours() < 12 ? "AM" : "PM"}`;
    expect(zeilenVon(target)).toContainEqual(["Last connection", en]);
    unmount(app);
  });

  it("zeigt einen nicht mehr vorhandenen bevorzugten Port mit Hinweis", async () => {
    vi.mocked(stationInfo).mockResolvedValue({ ...kennt(), station: { ...station("User"), preferred_port: 9 } } as never);
    const { target, app } = einhaengen(InfoPanel as never, { session: oeffne() });
    await warten();
    expect(zeilenVon(target)).toContainEqual(["Bevorzugter Port", "Port 9 (nicht mehr vorhanden)"]);
    expect(target.querySelector(".avatar")?.classList.contains("k-user")).toBe(true);
    unmount(app);
  });

  it("bietet bei unbekannter Station die Übernahme ins Verzeichnis an", async () => {
    vi.mocked(stationInfo).mockResolvedValue(unbekannt as never);
    const s = oeffne("DL1ABC");
    const { target, app } = einhaengen(InfoPanel as never, { session: s });
    await warten();
    [...target.querySelectorAll("button")].find((b) => b.textContent === "In die Kontakte übernehmen")!.click();
    expect(get(stationFocus)).toEqual({ call: "DL1ABC", create: true, path: "" });
    expect(get(view)).toBe("stations");
    unmount(app);
  });

  it("verbunden mit anderer SSID als im Verzeichnis: Hinzufügen übernimmt die Daten", async () => {
    vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
    const s = oeffne("OE2XZR-8");
    const { target, app } = einhaengen(InfoPanel as never, { session: s });
    await warten();
    const knopf = target.querySelector("[data-add-ssid]") as HTMLButtonElement;
    expect(knopf.textContent).toBe("Hinzufügen");
    expect(knopf.title).toContain("OE2XZR-8");
    knopf.click();
    expect(get(stationFocus)).toEqual({ call: "OE2XZR-8", create: true, template: station("Mailbox") });
    expect(get(view)).toBe("stations");
    unmount(app);
  });

  it("verbunden mit genau der gespeicherten SSID: kein Hinzufügen", async () => {
    vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
    const s = oeffne("OE2XZR");
    const { target, app } = einhaengen(InfoPanel as never, { session: s });
    await warten();
    expect(target.textContent).toContain("Bearbeiten");
    expect(target.querySelector("[data-add-ssid]")).toBeNull();
    unmount(app);
  });

  it("folgt nach SessionHops dem Ziel hinter dem Knoten", async () => {
    vi.mocked(stationInfo).mockResolvedValue(unbekannt as never);
    oeffne("OE2XZR-1");
    vi.stubGlobal("innerWidth", 1400);
    const { target, app } = einhaengen(Terminal as never, {});
    await warten();
    expect(stationInfo).toHaveBeenCalledWith("OE2XZR-1");
    expect(target.querySelector(".inf-call")?.textContent).toBe("OE2XZR-1");

    applyEvent({ type: "SessionHops", id: 1, hops: ["OE2XZR-8"] });
    await warten();
    expect(stationInfo).toHaveBeenCalledWith("OE2XZR-8");
    expect(target.querySelector(".inf-call")?.textContent).toBe("OE2XZR-8");
    vi.unstubAllGlobals();
    unmount(app);
  });

  it("ohne Datenbank zeigt die Info-Spalte nur Live-Daten", async () => {
    vi.mocked(stationInfo).mockRejectedValue("Datenbank nicht verfügbar: x");
    const s = oeffne();
    const { target, app } = einhaengen(InfoPanel as never, { session: s });
    await warten();
    expect(target.textContent).toContain("AXUDP");
    expect(target.textContent).not.toContain("In die Kontakte übernehmen");
    unmount(app);
  });

  it("Tab zeigt das Symbol je Stationstyp, unbekannt als User", async () => {
    vi.mocked(stationInfo).mockImplementation(((call: string) =>
      Promise.resolve(call === "OE2XZR-8" ? kennt("Digi") : unbekannt)) as never);
    oeffne("OE2XZR-8", 1);
    oeffne("DL1ABC", 2);
    const { target, app } = einhaengen(TabBar as never, {});
    await warten();
    const kinds = [...target.querySelectorAll(".kind-ic")].map((e) => e.getAttribute("data-kind"));
    expect(kinds).toEqual(["Digi", "User"]);
    unmount(app);
  });

  describe("Rufzeichen-Menü", () => {
    async function terminal(info: unknown = kennt()) {
      vi.mocked(stationInfo).mockResolvedValue(info as never);
      oeffne("OE1ABC");
      applyEvent({ type: "SessionData", id: 1, text: "Hallo OE2XZR-8 da\n" });
      const r = einhaengen(TerminalPane as never, { session: get(sessions)[0] });
      await warten();
      return r;
    }

    it("Klick öffnet das Menü; Verbinden setzt den Dialog mit Rufzeichen und Port", async () => {
      const { target, app } = await terminal();
      (target.querySelector(".cs") as HTMLElement).click();
      await warten();
      const menu = target.querySelector('[role="menu"]')!;
      expect([...menu.querySelectorAll('[role="menuitem"]')].map((b) => b.textContent)).toEqual(["Verbinden", "Station anzeigen"]);
      (menu.querySelector('[role="menuitem"]') as HTMLButtonElement).click();
      await warten();
      expect(get(dialog)).toEqual({ open: true, remote: "OE2XZR-8", port: 4 });
      expect(target.querySelector('[role="menu"]')).toBeNull();
      unmount(app);
    });

    it("Station anzeigen springt in die Stationsansicht", async () => {
      const { target, app } = await terminal();
      (target.querySelector(".cs") as HTMLElement).click();
      await warten();
      (target.querySelectorAll('[role="menuitem"]')[1] as HTMLButtonElement).click();
      expect(get(stationFocus)).toEqual({ call: "OE2XZR" });
      expect(get(view)).toBe("stations");
      unmount(app);
    });

    it("unbekanntes Rufzeichen bietet die Übernahme an", async () => {
      const { target, app } = await terminal(unbekannt);
      (target.querySelector(".cs") as HTMLElement).click();
      await warten();
      const item = target.querySelectorAll('[role="menuitem"]')[1] as HTMLButtonElement;
      expect(item.textContent).toBe("In die Kontakte übernehmen");
      item.click();
      expect(get(stationFocus)).toEqual({ call: "OE2XZR-8", create: true });
      unmount(app);
    });

    it("druckbare Taste im offenen Menü schließt es und geht ins Eingabefeld", async () => {
      const { target, app } = await terminal();
      (target.querySelector(".cs") as HTMLElement).click();
      await warten();
      const item = target.querySelector('[role="menuitem"]') as HTMLElement;
      expect(document.activeElement).toBe(item);
      item.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true, cancelable: true }));
      await warten();
      expect(target.querySelector('[role="menu"]')).toBeNull();
      expect(document.activeElement?.id).toBe("composer-input");
      unmount(app);
    });

    it("Escape schließt das Menü, der Fokus kehrt ins Eingabefeld zurück", async () => {
      const { target, app } = await terminal();
      (target.querySelector(".cs") as HTMLElement).click();
      await warten();
      (target.querySelector('[role="menu"]') as HTMLElement).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await warten();
      expect(target.querySelector('[role="menu"]')).toBeNull();
      expect(document.activeElement?.id).toBe("composer-input");
      unmount(app);
    });
  });

  describe("hamterm-Gegenstelle", () => {
    const abholen = (t: HTMLElement) => [...t.querySelectorAll("button")].find((b) => b.textContent === "Stationsdaten abholen") as HTMLButtonElement | undefined;

    it("ohne erkannte Gegenstelle weder Kennzeichen noch Knopf", async () => {
      vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
      const { target, app } = einhaengen(InfoPanel as never, { session: oeffne() });
      await warten();
      expect(abholen(target)).toBeUndefined();
      expect(target.textContent).not.toContain("hamterm 0.1.1");
      unmount(app);
    });

    it("zeigt Kennzeichen und Knopf; Klick fordert an und sperrt bis zum Ergebnis", async () => {
      vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
      vi.mocked(fetchPeerInfo).mockClear();
      const s = oeffne();
      applyEvent({ type: "PeerDetected", id: s.id, call: "OE2XZR-8", version: "0.1.1" });
      const { target, app } = einhaengen(InfoPanel as never, { session: s });
      await warten();
      expect(target.querySelector(".chips")?.textContent).toContain("hamterm 0.1.1");
      const k = abholen(target)!;
      expect(k.title).toContain("OE2XZR-8");
      expect(k.disabled).toBe(false);
      k.click();
      await warten();
      expect(fetchPeerInfo).toHaveBeenCalledWith(s.id);
      expect(abholen(target)!.disabled).toBe(true);
      applyEvent({ type: "PeerInfoResult", id: s.id, call: "OE2XZR-8", outcome: { kind: "NoAnswer" } });
      await warten();
      expect(abholen(target)!.disabled).toBe(false);
      unmount(app);
    });

    it("Knopf genau einmal, auch bei unbekannter Station", async () => {
      vi.mocked(stationInfo).mockResolvedValue(unbekannt as never);
      const s = oeffne();
      applyEvent({ type: "PeerDetected", id: s.id, call: "OE2XZR-8", version: "0.1.1" });
      const { target, app } = einhaengen(InfoPanel as never, { session: s });
      await warten();
      const alle = [...target.querySelectorAll("button")].filter((b) => b.textContent === "Stationsdaten abholen");
      expect(alle).toHaveLength(1);
      expect(target.textContent).toContain("In die Kontakte");
      unmount(app);
    });

    it("Zustand aus dem Store: sichtbar bei Wiederholung, weg nach Trennen (auch mit veralteter Prop)", async () => {
      vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
      const s = oeffne();
      applyEvent({ type: "PeerDetected", id: s.id, call: "OE2XZR-8", version: "0.1.1" });
      // Prop bleibt der Stand „Connected“; der Store ändert sich.
      const { target, app } = einhaengen(InfoPanel as never, { session: s });
      await warten();
      expect(abholen(target)).toBeDefined();
      applyEvent({ type: "SessionState", id: s.id, state: "TimerRecovery", reason: null });
      await warten();
      expect(abholen(target)).toBeDefined();
      applyEvent({ type: "SessionState", id: s.id, state: "Disconnected", reason: null });
      await warten();
      expect(abholen(target)).toBeUndefined();
      unmount(app);
    });

    it("abgelehnte Anfrage: Fehlerzeile, Knopf wieder frei", async () => {
      vi.mocked(stationInfo).mockResolvedValue(kennt() as never);
      vi.mocked(fetchPeerInfo).mockRejectedValueOnce("Sitzung getrennt");
      const s = oeffne();
      applyEvent({ type: "PeerDetected", id: s.id, call: "OE2XZR-8", version: "0.1.1" });
      const { target, app } = einhaengen(InfoPanel as never, { session: s });
      await warten();
      abholen(target)!.click();
      await warten();
      const z = get(transcripts)[s.id].filter((e) => e.k === "sys");
      expect(z[z.length - 1]).toMatchObject({ key: "sys_peer_failed", vars: { message: "Sitzung getrennt" } });
      expect(abholen(target)!.disabled).toBe(false);
      unmount(app);
    });
  });
});

describe("Stummschalter im Tab", () => {
  const mit = (toast: boolean, sound: boolean) =>
    settings.set({
      station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
      ports: [{ id: 4, name: "AXUDP" }],
      ui: { theme: "system", lang: "de" },
      notify: { flash: true, toast, badge: false, sound },
    } as never);
  const knopf = (t: HTMLElement) => t.querySelector<HTMLButtonElement>('button[aria-label="Hinweise für diesen Tab stummschalten (Hinweisfenster und Ton)"]');

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
  });

  it("erscheint nur, wenn Hinweisfenster oder Ton eingeschaltet ist", async () => {
    mit(false, false);
    const s = oeffne();
    const { target, app } = einhaengen(TerminalPane as never, { session: s });
    await tick();
    expect(knopf(target)).toBeNull();
    mit(false, true);
    await tick();
    expect(knopf(target)).not.toBeNull();
    mit(true, false);
    await tick();
    expect(knopf(target)).not.toBeNull();
    unmount(app);
  });

  it("schaltet nur diesen Tab stumm und wieder ein", async () => {
    mit(true, true);
    oeffne("OE2XZR-8", 1);
    const s2 = oeffne("OE5DXL", 2);
    const { target, app } = einhaengen(TerminalPane as never, { session: s2 });
    await tick();
    const b = knopf(target)!;
    expect(b.getAttribute("aria-pressed")).toBe("false");
    b.click();
    await tick();
    expect(get(muted)).toEqual({ 2: true });
    expect(b.getAttribute("aria-pressed")).toBe("true");
    expect(b.title).toBe("Hinweise für diesen Tab wieder einschalten");
    b.click();
    await tick();
    expect(get(muted)).toEqual({});
    unmount(app);
  });
});

describe("hamterm-Modus: Abzeichen und Abschnitt Verbindung", () => {
  const grund = { blocks_tx: 3, blocks_rx: 2, payload_tx: 60, payload_rx: 0, wire_tx: 80, wire_rx: 0, chat_raw_tx: 0, chat_sent_tx: 0, chat_raw_rx: 0, chat_sent_rx: 0 };
  const hm = (state: "off" | "offered" | "active", stats = grund, protocol = 1) =>
    applyEvent({
      type: "Hamterm",
      id: 1,
      info: {
        state,
        protocol: state === "active" ? protocol : 0,
        peer_version: "0.6.0",
        peer_caps: "H",
        reason: state === "off" ? "keine Antwort" : null,
        stats,
        dict: state === "active" && protocol >= 2 ? 1 : null,
      },
    });

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    clearStationCache();
    document.body.innerHTML = "";
    settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [{ id: 4, name: "AXUDP" }], ui: { theme: "system", lang: "de" } } as never);
    vi.mocked(stationInfo).mockReset().mockResolvedValue(unbekannt as never);
  });

  const conn = (t: HTMLElement) => t.querySelector('[data-testid="info-conn"]') as HTMLElement;

  it("aktiv: Modus, Protokoll v1 und Verwaltung 25,0 % (wire 80 / payload 60)", async () => {
    oeffne();
    hm("active");
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    const z = zeilenVon(conn(target));
    expect(z).toContainEqual(["Modus", "hamterm"]);
    expect(z).toContainEqual(["Protokoll", "v1"]);
    expect(z).toContainEqual(["Gegenstelle", "hamterm 0.6.0 (H)"]);
    expect(z).toContainEqual(["Kanäle", "Steuerung, Chat"]);
    expect(z).toContainEqual(["Gesendet", "60 B Nutzdaten / 80 B auf Funk"]);
    expect(z).toContainEqual(["Verwaltung", "25,0 %"]);
    expect(z).toContainEqual(["Blöcke", "3 / 2"]);
    unmount(app);
  });

  it("v1: keine Zeile Kompression", async () => {
    oeffne();
    hm("active");
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    expect(zeilenVon(conn(target)).map(([k]) => k)).not.toContain("Kompression");
    unmount(app);
  });

  it("v2: Kompression über beide Richtungen (200 B → 100 B, 50,0 % gespart)", async () => {
    oeffne();
    hm("active", { ...grund, chat_raw_tx: 120, chat_sent_tx: 50, chat_raw_rx: 80, chat_sent_rx: 50 }, 2);
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    const z = zeilenVon(conn(target));
    expect(z).toContainEqual(["Protokoll", "v2"]);
    expect(z).toContainEqual(["Kompression", "Wörterbuch v1 · Chat 200 B → 100 B (50,0 % gespart)"]);
    unmount(app);
  });

  it("v2 englisch: dictionary v1 · chat … saved", async () => {
    setLang("en");
    oeffne();
    hm("active", { ...grund, chat_raw_tx: 40, chat_sent_tx: 30 }, 2);
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    expect(zeilenVon(conn(target))).toContainEqual(["Compression", "dictionary v1 · chat 40 B → 30 B (25.0 % saved)"]);
    unmount(app);
  });

  it("englisch: Punkt als Dezimaltrenner", async () => {
    setLang("en");
    oeffne();
    hm("active");
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    expect(zeilenVon(conn(target))).toContainEqual(["Overhead", "25.0 %"]);
    unmount(app);
  });

  it("ohne Modus nur Terminal, nach Ende mit letztem Grund", async () => {
    oeffne();
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    expect(zeilenVon(conn(target))).toEqual([["Modus", "Terminal"]]);
    hm("off");
    await warten();
    expect(zeilenVon(conn(target))).toEqual([["Modus", "Terminal"], ["Letzter Grund", "keine Antwort"]]);
    unmount(app);
  });

  it("Software aus der Begrüßung: neutrales Abzeichen, weicht der hamterm-Kennung", async () => {
    oeffne();
    applyEvent({ type: "SessionData", id: 1, text: "OpenBCM V1.13-39-g3c61-langer-zusatz (Linux)\n" } as never);
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    const chip = () => target.querySelector('[data-testid="chip-software"]');
    expect(chip()?.textContent).toBe("OpenBCM V1.13-39-g3c61-lang…");
    expect(chip()?.className).toBe("chip");
    expect(chip()?.getAttribute("title")).toContain("OpenBCM V1.13-39-g3c61-langer-zusatz");
    applyEvent({ type: "PeerDetected", id: 1, call: "OE5DXL", version: "0.5.0-H" });
    await warten();
    expect(chip()).toBeNull();
    unmount(app);
  });

  it("erkannte hamterm-Gegenstelle: Abzeichen in Akzentfarbe", async () => {
    oeffne();
    applyEvent({ type: "PeerDetected", id: 1, call: "OE5DXL", version: "0.5.0-H" });
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    const chip = target.querySelector('[data-testid="chip-hamterm"]');
    expect(chip?.textContent).toBe("hamterm 0.5.0-H");
    expect(chip?.classList.contains("hm")).toBe(true);
    unmount(app);
  });

  it("AX.25-Werte: T1, T2, T3, Versuche, Unbestätigt, Max Frames, Paketlänge, belegt", async () => {
    oeffne();
    applyEvent({
      type: "SessionStats",
      id: 1,
      stats: {
        tx_frames: 5, rx_frames: 4, retries: 1, rtt_ms: 900, tx_bytes: 100, rx_bytes: 50,
        t1_ms: 2300, t1_running: true, t2_ms: 200, t2_running: false, t3_ms: 180000,
        tries: 2, n2: 10, unacked: 3, queued: 2, maxframe: 4, window: 2, paclen: 256, peer_busy: true,
        rtt_base_ms: 200, rtt_per_byte_us: 8330, rtt_dev_ms: 40,
      },
    });
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    const z = zeilenVon(conn(target));
    expect(z).toContainEqual(["T1 · Frack (F)", "2300 ms · läuft"]);
    expect(z).toContainEqual(["T2 · Bestätigung", "200 ms"]);
    expect(z).toContainEqual(["T3 · Leerlauf", "180 s"]);
    expect(z).toContainEqual(["Versuche (T)", "2 / 10"]);
    expect(z).toContainEqual(["Unbestätigt (U)", "3 / 4 · 2 wartend"]);
    expect(z).toContainEqual(["Max Frames (M)", "2 / 4"]);
    expect(z).toContainEqual(["Paketlänge", "256"]);
    expect(z).toContainEqual(["Gegenstelle", "belegt (RNR)"]);
    expect(z).toContainEqual(["Laufzeit-Modell", "200 ms + 8,3 ms/Byte ± 40 ms"]);
    // Zeile direkt nach T1
    const t1 = z.findIndex(([k]) => k === "T1 · Frack (F)");
    expect(z[t1 + 1]?.[0]).toBe("Laufzeit-Modell");
    unmount(app);
  });

  it("AX.25-Werte: Laufzeit-Modell erst nach der ersten Messung", async () => {
    oeffne();
    applyEvent({
      type: "SessionStats",
      id: 1,
      stats: {
        tx_frames: 1, rx_frames: 0, retries: 0, rtt_ms: null, tx_bytes: 0, rx_bytes: 0,
        t1_ms: 15000, t1_running: true, t2_ms: 200, t2_running: false, t3_ms: 180000,
        tries: 1, n2: 10, unacked: 0, queued: 0, maxframe: 4, window: 4, paclen: 256, peer_busy: false,
        rtt_base_ms: null, rtt_per_byte_us: null, rtt_dev_ms: null,
      },
    });
    const { target, app } = einhaengen(InfoPanel as never, { session: get(sessions)[0] });
    await warten();
    const z = zeilenVon(conn(target));
    expect(z).toContainEqual(["T1 · Frack (F)", "15 s · läuft"]);
    expect(z.map(([k]) => k)).not.toContain("Laufzeit-Modell");
    expect(z).toContainEqual(["Max Frames (M)", "4 / 4"]);
    unmount(app);
  });

  it("kein hamterm-Abzeichen am Tab (Anzeige nur in der Info-Spalte)", async () => {
    oeffne();
    const { target, app } = einhaengen(TabBar as never, {});
    await warten();
    const badge = () => target.querySelector('[data-testid="tab-hamterm"]');
    expect(badge()).toBeNull();
    hm("active");
    await warten();
    expect(badge()).toBeNull();
    hm("off");
    await warten();
    expect(badge()).toBeNull();
    unmount(app);
  });
});
