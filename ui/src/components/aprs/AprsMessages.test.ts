import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", async () => {
  const echt = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
  return {
    ...echt,
    aprsSend: vi.fn(() => Promise.resolve({})),
    aprsMsgAction: vi.fn(() => Promise.resolve()),
    aprsMarkRead: vi.fn(() => Promise.resolve()),
    aprsDeletePeer: vi.fn(() => Promise.resolve()),
    aprsRoutes: vi.fn(() => Promise.resolve([])),
    aprsSetRoute: vi.fn(() => Promise.resolve()),
    openUrl: vi.fn(() => Promise.resolve()),
  };
});

import AprsMessages from "./AprsMessages.svelte";
import { aprsDeletePeer, aprsMarkRead, aprsMsgAction, aprsRoutes, aprsSend, aprsSetRoute, openUrl } from "../../lib/api";
import type { AprsBeaconStatus, AprsMsgRow, Settings } from "../../lib/api";
import { aprsBeacon, aprsMessages, aprsMsgStyle, aprsPeer, aprsRouteMap, aprsUnread, NET_PORT } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { aprsNet, loadSettings, settingsPanel, view, windowActive } from "../../lib/stores";

const msg = (id: number, over: Partial<AprsMsgRow> = {}): AprsMsgRow => ({
  id,
  own_call: "OE2WAO-9",
  peer: "OE2ABC-7",
  outgoing: false,
  text: `Text ${id}`,
  number: "1",
  state: null,
  tries: 0,
  created_ms: id * 1000,
  last_tx_ms: null,
  done_ms: null,
  port: 1,
  read: false,
  bulletin: false,
  ...over,
});

function einstellungen(txPorts: number[] = [1]): Settings {
  return {
    station: { auto_ssid: true, send_sid: true, default_profile: 1 },
    calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [9], ports: [1] }] }],
    ports: [],
    ui: { theme: "dark", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "de" },
    monitor: {},
    diagnostics: { log_level: "info" },
    notify: { flash: true, toast: false, badge: false, sound: false },
    incoming: { accept: "all", focus_tab: false },
    texts: {},
    aprs: { enabled: true, profile: 1, ssid: 9, lat: 47.8, lon: 13.04, symbol: "/>", comment: "", path: "WIDE2-1", interval_min: 30, rx_ports: [1], tx_ports: txPorts, keep_hours: 2, net_enabled: false, net_servers: [], net_radius_km: 150, net_filter: "", net_beacon: true, answer_queries: true, emergency_alert: true, },
    map: { maps: [], active: "standard", cache_max_mb: 1024, refresh_days: 30 },
  } as unknown as Settings;
}

const laufend: AprsBeaconStatus = { state: "running", from: "OE2WAO-9", every_min: 30, last_ms: null, next_ms: 1, ports: [1] };

describe("AprsMessages", () => {
  it("lässt lange Zustände umbrechen, statt sie aus dem Feld ragen zu lassen", () => {
    // theme.css setzt für `.bub .meta` nowrap; jsdom rechnet kein Layout, darum die Regel selbst prüfen.
    const src = readFileSync(resolve(process.cwd(), "src/components/aprs/AprsMessages.svelte"), "utf8");
    const rule = /\n {2}\.bub \.meta \{([^}]*)\}/.exec(src)?.[1] ?? "";
    expect(rule).toMatch(/white-space:\s*normal/);
  });

  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    aprsMessages.set([]);
    aprsPeer.set(null);
    aprsRouteMap.set({ call: "", routes: {} });
    aprsBeacon.set(laufend);
    loadSettings(einstellungen());
    vi.mocked(aprsSend).mockClear();
    vi.mocked(aprsMsgAction).mockClear();
    vi.mocked(aprsMarkRead).mockClear();
    vi.mocked(aprsDeletePeer).mockClear();
    vi.mocked(aprsRoutes).mockReset().mockResolvedValue([]);
    vi.mocked(aprsSetRoute).mockReset().mockResolvedValue(undefined);
    aprsNet.set({ state: "off", addr: null, verified: false, retry_ms: null, missing: [] });
    view.set("aprs");
    windowActive.set(true);
  });

  const text = () => ziel.textContent ?? "";
  const eingabe = () => ziel.querySelector<HTMLInputElement>('[data-testid="aprs-input"]')!;

  it("Senden ruft aprsSend, leert die Eingabe; Zähler 10/67; nicht über 67", async () => {
    aprsMessages.set([msg(1)]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const i = eingabe();
    expect(i.getAttribute("maxlength")).toBe("67");
    const senden = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-send"]')!;
    expect(senden.disabled).toBe(true);
    // Schmaler Knopf mit Symbol, Beschriftung nur als Tooltip und für Screenreader.
    expect(senden.getAttribute("aria-label")).toBe("Senden");
    expect(senden.querySelector("svg")).not.toBeNull();
    expect(senden.textContent?.trim()).toBe("");
    i.value = "Alles klar";
    i.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(ziel.querySelector('[data-testid="aprs-count"]')?.textContent).toBe("10/67");
    expect(senden.disabled).toBe(false);
    senden.click();
    await tick();
    await tick();
    flushSync();
    expect(aprsSend).toHaveBeenCalledWith("OE2ABC-7", "Alles klar");
    expect(eingabe().value).toBe("");
    i.value = "x".repeat(80);
    i.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(eingabe().value.length).toBe(67);
    unmount(c);
  });

  it("Pfeiltasten blättern in den eigenen Nachrichten dieses Gesprächs, der Entwurf bleibt", async () => {
    aprsMessages.set([
      msg(1, { outgoing: true, text: "eins" }),
      msg(2, { text: "von drüben" }),
      msg(3, { outgoing: true, text: "zwei" }),
      msg(4, { outgoing: true, text: "zwei" }),
      msg(5, { outgoing: true, peer: "OE0AAA", text: "anderes Gespräch" }),
    ]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const taste = async (key: string) => {
      const e = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
      eingabe().dispatchEvent(e);
      await tick();
      return [eingabe().value, e.defaultPrevented];
    };
    const i = eingabe();
    i.value = "Entwurf";
    i.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(await taste("ArrowDown")).toEqual(["Entwurf", false]);
    expect(await taste("ArrowUp")).toEqual(["zwei", true]);
    expect(i.selectionStart).toBe(4);
    expect(await taste("ArrowUp")).toEqual(["eins", true]);
    expect(await taste("ArrowUp")).toEqual(["eins", false]);
    expect(await taste("ArrowDown")).toEqual(["zwei", true]);
    expect(await taste("ArrowDown")).toEqual(["Entwurf", true]);
    // Anderes Gespräch: dessen eigene Nachrichten.
    aprsPeer.set("OE0AAA");
    await tick();
    expect(await taste("ArrowUp")).toEqual(["anderes Gespräch", true]);
    unmount(c);
  });

  it("Weblinks sind anklickbar: empfangen und gesendet; anderer Text nicht", async () => {
    vi.mocked(openUrl).mockClear();
    aprsMessages.set([
      msg(1, { text: "Info: https://a.example/x." }),
      msg(2, { outgoing: true, state: "acked", text: "http://b.example" }),
      msg(3, { text: "javascript:alert(1) OE0AAA" }),
    ]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const links = () => [...ziel.querySelectorAll<HTMLElement>('[data-testid="aprs-thread"] [role="link"]')];
    expect(links().map((l) => l.textContent)).toEqual(["https://a.example/x", "http://b.example"]);
    expect(ziel.querySelector('[data-id="1"]')?.textContent).toContain("Info: https://a.example/x.");
    links()[0]!.click();
    expect(openUrl).toHaveBeenLastCalledWith("https://a.example/x");
    links()[1]!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(openUrl).toHaveBeenLastCalledWith("http://b.example");
    unmount(c);
  });

  it("Umschalter: Ansicht Einfach zeigt Zeilen mit Rufzeichen, zurück zu Messenger", async () => {
    aprsMessages.set([msg(1)]);
    aprsPeer.set("OE2ABC-7");
    aprsMsgStyle.set(null);
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const thread = () => ziel.querySelector('[data-testid="aprs-thread"]')!;
    const knopf = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-msg-style"]')!;
    expect(thread().classList.contains("simple")).toBe(false);
    knopf.click();
    flushSync();
    expect(thread().classList.contains("simple")).toBe(true);
    expect(get(aprsMsgStyle)).toBe("simple");
    expect(thread().querySelector(".who")?.textContent).toBe("OE2ABC-7›");
    knopf.click();
    flushSync();
    expect(thread().classList.contains("simple")).toBe(false);
    expect(get(aprsMsgStyle)).toBeNull();
    unmount(c);
  });

  it("Umlaute zählen so, wie sie gesendet werden (ü → ue)", async () => {
    aprsMessages.set([msg(1)]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const i = eingabe();
    i.value = "Grüße";
    i.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(ziel.querySelector('[data-testid="aprs-count"]')?.textContent).toBe("7/67");
    i.value = "ü".repeat(40);
    i.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(eingabe().value).toBe("ü".repeat(33));
    unmount(c);
  });

  it("Zustände: waiting zeigt Versuch und Knöpfe, acked bestätigt ohne Knöpfe", async () => {
    aprsMessages.set([
      msg(1, { outgoing: true, state: "waiting", tries: 3, last_tx_ms: 1_000_000 }),
      msg(2, { outgoing: true, state: "acked", done_ms: 2_000_000 }),
    ]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    expect(text()).toContain("3 von 20");
    expect(text()).toContain("bestätigt");
    expect(ziel.querySelectorAll('[data-act="kick"]').length).toBe(1);
    ziel.querySelector<HTMLButtonElement>('[data-act="pause"]')!.click();
    expect(aprsMsgAction).toHaveBeenCalledWith(1, "pause");
    ziel.querySelector<HTMLButtonElement>('[data-act="discard"]')!.click();
    expect(aprsMsgAction).toHaveBeenCalledWith(1, "discard");
    unmount(c);
  });

  it("Öffnen markiert als gelesen mit dem own_call der Zeile", async () => {
    aprsMessages.set([msg(1, { own_call: "OE2WAO" }), msg(2)]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    expect(aprsMarkRead).toHaveBeenCalledWith("OE2WAO", "OE2ABC-7");
    expect(aprsMarkRead).toHaveBeenCalledWith("OE2WAO-9", "OE2ABC-7");
    unmount(c);
  });

  it("gelesen erst, wenn die letzte Nachricht zu sehen ist (Bereich APRS, Fenster aktiv, Verlauf unten)", async () => {
    aprsMessages.set([msg(1)]);
    aprsPeer.set("OE2ABC-7");
    view.set("terminal");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    expect(aprsMarkRead).not.toHaveBeenCalled();
    windowActive.set(false);
    view.set("aprs");
    flushSync();
    expect(aprsMarkRead).not.toHaveBeenCalled();
    // Verlauf nicht unten: weiter ungelesen.
    const th = ziel.querySelector<HTMLElement>('[data-testid="aprs-thread"]')!;
    Object.defineProperty(th, "scrollHeight", { configurable: true, value: 1000 });
    Object.defineProperty(th, "clientHeight", { configurable: true, value: 200 });
    th.scrollTop = 100;
    th.dispatchEvent(new Event("scroll"));
    windowActive.set(true);
    flushSync();
    expect(aprsMarkRead).not.toHaveBeenCalled();
    th.scrollTop = 800;
    th.dispatchEvent(new Event("scroll"));
    flushSync();
    expect(aprsMarkRead).toHaveBeenCalledWith("OE2WAO-9", "OE2ABC-7");
    unmount(c);
  });

  it("nach dem Markieren sinkt der Zähler ungelesener Nachrichten", async () => {
    aprsMessages.set([msg(1), msg(2), msg(3, { peer: "DL1XYZ" })]);
    expect(get(aprsUnread)).toBe(3);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    await tick();
    expect(get(aprsUnread)).toBe(1);
    unmount(c);
  });

  it("Hinweis bei anderer SSID und bei nicht bestätigt", async () => {
    aprsMessages.set([msg(1, { own_call: "OE2WAO-7", read: true }), msg(2, { port: 3, read: true })]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    expect(text()).toContain("an OE2WAO-7");
    expect(text()).toContain("Port ohne APRS senden");
    unmount(c);
  });

  it("conversation route switch saves and greys NET without passcode", async () => {
    aprsMessages.set([msg(1, { read: true })]);
    aprsPeer.set("OE2ABC-7");
    vi.mocked(aprsRoutes).mockResolvedValue([["OE2ABC-7", "rf"]]);
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    await tick();
    const knopf = (w: string) => ziel.querySelector<HTMLButtonElement>(`[data-testid="aprs-route-${w}"]`)!;
    // Zugeklappt nennt der Kopf den gewählten Weg.
    const kopf = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-route-open"]')!;
    expect(kopf.textContent).toBe("Weg: Funk");
    expect(knopf("rf")).toBeNull();
    kopf.click();
    flushSync();
    expect(aprsRoutes).toHaveBeenCalledTimes(1);
    expect(knopf("rf").getAttribute("aria-pressed")).toBe("true");
    expect(knopf("net").disabled).toBe(true);
    expect(text()).toContain("NET ist aus");
    expect(text()).not.toContain("NET nur mit Passcode");
    knopf("net").click();
    expect(aprsSetRoute).not.toHaveBeenCalled();
    const mitNet = einstellungen();
    mitNet.aprs!.net_enabled = true;
    loadSettings(mitNet);
    aprsNet.set({ state: "connecting", addr: "x:14580", verified: false, retry_ms: null, missing: [] });
    await tick();
    expect(text()).toContain("NET: verbinde x…");
    aprsNet.set({ state: "connected", addr: "x:14580", verified: false, retry_ms: null, missing: [] });
    await tick();
    expect(knopf("net").disabled).toBe(true);
    expect(text()).toContain("NET nur mit Passcode");
    aprsNet.set({ state: "connected", addr: "x:14580", verified: true, retry_ms: null, missing: [] });
    await tick();
    expect(knopf("net").disabled).toBe(false);
    knopf("net").click();
    await tick();
    expect(aprsSetRoute).toHaveBeenCalledWith("OE2ABC-7", "net");
    expect(knopf("net").getAttribute("aria-pressed")).toBe("true");
    knopf("auto").click();
    expect(aprsSetRoute).toHaveBeenLastCalledWith("OE2ABC-7", "auto");
    unmount(c);
  });

  it("ohne Funk und ohne NET: beide Hinweise als Text", async () => {
    loadSettings(einstellungen([]));
    aprsMessages.set([msg(1, { read: true })]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const hinweise = [...ziel.querySelectorAll(".route .hint")].map((e) => e.textContent?.trim());
    expect(hinweise).toEqual(["NET ist aus", "Funk nur mit Sendeport für APRS"]);
    unmount(c);
  });

  it("gelöschtes Gespräch: neues Gespräch mit derselben Station steht auf Automatik", async () => {
    aprsMessages.set([msg(1, { read: true })]);
    aprsPeer.set("OE2ABC-7");
    vi.mocked(aprsRoutes).mockResolvedValue([["OE2ABC-7", "rf"]]);
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    await tick();
    const weg = () => ziel.querySelector('[data-testid="aprs-route-open"]')?.textContent;
    expect(weg()).toBe("Weg: Funk");
    const b = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-delete"]')!;
    b.click();
    flushSync();
    b.click();
    await tick();
    await tick();
    flushSync();
    expect(get(aprsPeer)).toBeNull();
    aprsPeer.set("OE2ABC-7");
    await tick();
    expect(weg()).toBe("Weg: Automatik");
    unmount(c);
  });

  it("own message shows way tag", async () => {
    aprsMessages.set([
      msg(1, { outgoing: true, state: "acked", port: 1, read: true, text: "über Funk" }),
      msg(2, { outgoing: true, state: "acked", port: NET_PORT, read: true, text: "über NET" }),
    ]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const tags = [...ziel.querySelectorAll('[data-testid="aprs-way-tag"]')].map((e) => e.textContent?.trim());
    expect(tags).toEqual(["Funk", "NET"]);
    unmount(c);
  });

  it("net incoming not flagged as unacked-without-port", async () => {
    aprsMessages.set([msg(1, { port: NET_PORT, read: true }), msg(2, { port: 3, read: true })]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    expect(ziel.querySelectorAll(".st.err")).toHaveLength(1);
    unmount(c);
  });

  const suche = () => ziel.querySelector<HTMLInputElement>('[data-testid="aprs-conv-search"]')!;
  const tippe = (v: string, key = "") => {
    suche().value = v;
    suche().dispatchEvent(new Event("input", { bubbles: true }));
    if (key) suche().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    flushSync();
  };
  const liste = () => [...ziel.querySelectorAll<HTMLElement>('[data-testid="aprs-conv"]')];

  it("Liste: neuestes zuerst, Vorschau, Zustand und ungelesene; keine Bulletins", async () => {
    aprsMessages.set([
      msg(1, { text: "eins" }),
      msg(2, { text: "zwei" }),
      msg(3, { peer: "OE0AAA", outgoing: true, state: "waiting", tries: 10, text: "Kommst du?" }),
      msg(4, { peer: "OE0BBB", outgoing: true, state: "acked", text: "Danke" }),
      msg(5, { peer: "OE0CCC", outgoing: true, state: "gave_up", text: "Test" }),
      msg(6, { peer: "BLN1/OE5XYZ", bulletin: true, text: "Rundspruch" }),
    ]);
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    expect(liste().map((e) => e.querySelector("b")?.textContent)).toEqual(["OE0CCC", "OE0BBB", "OE0AAA", "OE2ABC-7"]);
    expect(liste().map((e) => e.querySelector(".last")?.textContent)).toEqual(["aufgegeben · Test", "✓ · Danke", "wartet 10/20 · Kommst du?", "zwei"]);
    expect(liste().map((e) => e.querySelector(".badge")?.textContent ?? "")).toEqual(["", "", "", "2"]);
    unmount(c);
  });

  it("Klick öffnet das Gespräch, „Alle“ zählt andere ungelesene und führt zurück", async () => {
    aprsMessages.set([msg(1), msg(2, { peer: "OE0AAA" })]);
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    liste()[1]!.click();
    await tick();
    expect(get(aprsPeer)).toBe("OE2ABC-7");
    const back = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-conv-back"]')!;
    expect(back.textContent).toBe("Alle1");
    back.click();
    await tick();
    expect(liste().length).toBe(2);
    unmount(c);
  });

  it("Suchfeld filtert; ein unbekanntes Rufzeichen beginnt ein neues Gespräch", async () => {
    aprsMessages.set([msg(1), msg(2, { peer: "OE0AAA" })]);
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    tippe("abc");
    expect(liste().map((e) => e.querySelector("b")?.textContent)).toEqual(["OE2ABC-7"]);
    expect(ziel.querySelector('[data-testid="aprs-conv-new"] b')?.textContent).toBe("+ ABC");
    // Vorhandenes Rufzeichen: Eingabe öffnet es, ohne „neu“ anzubieten.
    tippe("oe0aaa");
    expect(ziel.querySelector('[data-testid="aprs-conv-new"]')).toBeNull();
    tippe("oe0aaa", "Enter");
    expect(get(aprsPeer)).toBe("OE0AAA");
    aprsPeer.set(null);
    await tick();
    tippe("oe0zzz-7", "Enter");
    expect(get(aprsPeer)).toBe("OE0ZZZ-7");
    aprsPeer.set(null);
    await tick();
    // Kein gültiges Rufzeichen: nichts öffnen.
    tippe("oe0-", "Enter");
    expect(get(aprsPeer)).toBeNull();
    expect(text()).toContain("Kein Gespräch gefunden");
    unmount(c);
  });

  it("nur Sendeport fehlt: Link führt zu Konnektivität", async () => {
    aprsBeacon.set({ state: "missing", what: ["tx_port"] });
    aprsPeer.set("OE0AAA-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const link = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-setup-link"]')!;
    expect(link.textContent).toContain("OPTIONEN › APRS › Konnektivität einrichten");
    link.click();
    expect(get(settingsPanel)).toBe("aprs_conn");
    unmount(c);
  });

  it("ohne Einrichtung: Hinweis mit Link, Senden nicht möglich", async () => {
    aprsBeacon.set({ state: "off" });
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const link = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-setup-link"]')!;
    expect(link.textContent).toContain("OPTIONEN › APRS › Allgemein einrichten");
    link.click();
    expect(get(settingsPanel)).toBe("aprs");
    expect(get(view)).toBe("settings");
    expect(ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-send"]')!.disabled).toBe(true);
    unmount(c);
  });

  it("Gespräch löschen braucht zwei Klicks", async () => {
    aprsMessages.set([msg(1, { read: true })]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const b = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-delete"]')!;
    b.click();
    flushSync();
    expect(aprsDeletePeer).not.toHaveBeenCalled();
    b.click();
    expect(aprsDeletePeer).toHaveBeenCalledWith("OE2WAO-9", "OE2ABC-7");
    unmount(c);
  });

  it("gelöschtes Gespräch verschwindet aus der Liste", async () => {
    aprsMessages.set([msg(1, { read: true }), msg(2, { peer: "DL1XYZ", read: true })]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const b = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-delete"]')!;
    b.click();
    flushSync();
    b.click();
    await tick();
    await tick();
    flushSync();
    expect(get(aprsMessages).map((m) => m.id)).toEqual([2]);
    expect(text()).not.toContain("OE2ABC-7");
    expect(text()).toContain("DL1XYZ");
    unmount(c);
  });

  it("Löschen schlägt fehl: Gespräch bleibt offen, Fehler sichtbar", async () => {
    vi.mocked(aprsDeletePeer).mockRejectedValueOnce("Datenbank gesperrt");
    aprsMessages.set([msg(1, { read: true })]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    const b = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-delete"]')!;
    b.click();
    flushSync();
    b.click();
    await tick();
    await tick();
    flushSync();
    expect(get(aprsPeer)).toBe("OE2ABC-7");
    expect(text()).toContain("Datenbank gesperrt");
    unmount(c);
  });

  it("Gelesen-Markieren schlägt fehl: später erneut versucht", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    vi.mocked(aprsMarkRead).mockRejectedValueOnce("fehler");
    aprsMessages.set([msg(1)]);
    aprsPeer.set("OE2ABC-7");
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    await tick();
    expect(aprsMarkRead).toHaveBeenCalledTimes(1);
    aprsMessages.set([msg(1), msg(2, { created_ms: 5000 })]);
    await tick();
    await tick();
    expect(aprsMarkRead).toHaveBeenCalledTimes(2);
    unmount(c);
  });

  it("Neues Gespräch mit BLN… wird abgelehnt", async () => {
    const c = mount(AprsMessages, { target: ziel });
    await tick();
    tippe("bln1", "Enter");
    expect(get(aprsPeer)).toBeNull();
    expect(ziel.querySelector('[data-testid="aprs-new-error"]')).not.toBeNull();
    unmount(c);
  });
});
