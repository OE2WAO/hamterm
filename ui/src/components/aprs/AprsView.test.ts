import { beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

// Leaflet ohne echte Karte: nur die Aufrufe, die AprsMap braucht.
vi.mock("leaflet", () => {
  const layer = () => {
    const l: Record<string, unknown> = {};
    for (const f of ["addTo", "on", "off", "setLatLng", "setIcon", "setZIndexOffset", "setLatLngs", "setStyle", "remove", "redraw", "bringToFront"])
      l[f] = vi.fn(() => l);
    return l;
  };
  // Sichtbarer Ausschnitt (die Karte zeichnet nur Stationen darin); „Neu laden“ setzt ihn enger.
  const box = { n: 56, s: 40, w: 5, e: 20 };
  const bounds = { getNorth: () => box.n, getSouth: () => box.s, getWest: () => box.w, getEast: () => box.e };
  const handlers: Record<string, (e?: unknown) => void> = {};
  const markers: { ll: [number, number]; click?: () => void }[] = [];
  const mapObj: Record<string, unknown> = {
    // Pixel der Karte: 10 000 je Grad (Stationen am selben Ort liegen aufeinander).
    latLngToContainerPoint: vi.fn((ll: { lat: number; lng: number }) => ({ x: ll.lng * 10000, y: -ll.lat * 10000 })),
    getZoom: vi.fn(() => 9),
    getBounds: vi.fn(() => bounds),
    getCenter: vi.fn(() => ({ lat: 47.8, lng: 13.04 })),
    mouseEventToContainerPoint: vi.fn(() => ({ x: 10, y: 10 })),
    getSize: vi.fn(() => ({ x: 800, y: 600 })),
    attributionControl: { setPrefix: vi.fn() },
  };
  for (const f of ["setView", "panBy", "fitBounds", "off", "remove", "invalidateSize", "addLayer", "removeLayer"]) mapObj[f] = vi.fn(() => mapObj);
  mapObj.createPane = vi.fn(() => document.createElement("div"));
  mapObj.getPane = vi.fn(() => undefined);
  mapObj.containerPointToLayerPoint = vi.fn(() => ({ x: 0, y: 0 }));
  for (const f of ["zoomIn", "zoomOut"]) mapObj[f] = vi.fn(() => mapObj);
  mapObj.on = vi.fn((name: string, h: (e?: unknown) => void) => {
    handlers[name] = h;
    return mapObj;
  });
  const TileLayer = { extend: vi.fn(() => function () { return layer(); }) };
  const L = {
    map: vi.fn(() => mapObj),
    tileLayer: vi.fn(() => layer()),
    marker: vi.fn((ll: [number, number]) => {
      const l = layer();
      const rec: (typeof markers)[number] = { ll };
      markers.push(rec);
      l.getLatLng = () => ({ lat: rec.ll[0], lng: rec.ll[1] });
      l.getElement = () => null;
      l.on = vi.fn((name: string, h: () => void) => {
        if (name === "click") rec.click = h;
        return l;
      });
      return l;
    }),
    polyline: vi.fn(() => {
      const l = layer();
      l.on = vi.fn((name: string, h: (e: unknown) => void) => {
        if (name === "click") (l as { __click?: (e: unknown) => void }).__click = h;
        return l;
      });
      return l;
    }),
    circleMarker: vi.fn(() => layer()),
    layerGroup: vi.fn(() => layer()),
    canvas: vi.fn(() => ({})),
    latLngBounds: vi.fn((pts: unknown) => ({ pts })),
    DomEvent: { stopPropagation: vi.fn() },
    DomUtil: {
      create: vi.fn((tag: string, _cls: string, parent: HTMLElement) => parent.appendChild(document.createElement(tag))),
      setPosition: vi.fn(),
    },
    divIcon: vi.fn((o: unknown) => o),
    TileLayer,
    __map: mapObj,
    __handlers: handlers,
    __markers: markers,
    __bounds: bounds,
    __box: box,
  };
  return { default: L, ...L };
});

vi.mock("../../lib/keepTiles", async () => {
  const L = (await import("leaflet")).default as unknown as { tileLayer: (u: string, o: unknown) => unknown };
  return { keepTileLayer: (u: string, o: unknown) => L.tileLayer(u, o), keepLevels: <T>(B: T) => B };
});

vi.mock("../../lib/api", async () => {
  const echt = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
  return {
    tileUrl: echt.tileUrl,
    tileViaIpc: false,
    tileReload: vi.fn(),
    tileStatus: vi.fn(() => Promise.resolve({ map: "standard", source: null, pending: 0, offline: false })),
    tileGet: vi.fn(),
    aprsElevation: vi.fn(() => Promise.resolve(null)),
    aprsElevations: vi.fn((p: unknown[]) => Promise.resolve(p.map(() => null))),
    aprsNetView: vi.fn(() => Promise.resolve()),
    aprsWxHistory: vi.fn(() => Promise.resolve([])),
    aprsTrackHistory: vi.fn(() => Promise.resolve([])),
    aprsHeardPaths: vi.fn(() => Promise.resolve([])),
    aprsTrackFrames: vi.fn(() => Promise.resolve([])),
    saveSettings: vi.fn(() => Promise.resolve()),
  };
});

import AprsView from "./AprsView.svelte";
import L from "leaflet";
import { aprsHeardPaths, aprsNetView, aprsTrackFrames, aprsTrackHistory, aprsWxHistory, saveSettings, tileReload, tileStatus } from "../../lib/api";
import type { AprsEmergency, AprsStation, MapDef, Settings } from "../../lib/api";
import { applyStations, aprsMessages, aprsMuted, aprsPeer, aprsSelected, aprsSideOpen, aprsStations, aprsTrackPick, NET_PORT, ROW_H, trackColor } from "../../lib/aprs";
import { ackEmergency, applyEmergency, emergencies, emergencyIndex, emergencyJump, emergencySilent, endEmergency } from "../../lib/aprsEmergency";
import { setLang } from "../../lib/i18n";
import { clock, loadSettings, view } from "../../lib/stores";

const karte = (id: string, enabled: boolean): MapDef => ({
  id,
  name: id === "standard" ? "Standard" : "Topo",
  ext: "png",
  max_zoom: 18,
  attribution: "© OpenStreetMap",
  sources: [{ url: `http://x/${id}/{z}/{x}/{y}.png`, enabled }],
});

function einstellungen(standardAn = true): Settings {
  return {
    station: { auto_ssid: true, send_sid: true, default_profile: 1 },
    calls: [],
    ports: [],
    ui: { theme: "dark", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "de" },
    monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
    diagnostics: { log_level: "info" },
    notify: { flash: true, toast: false, badge: false, sound: false },
    incoming: { accept: "all", focus_tab: false },
    texts: { ctext_known: { enabled: true, text: "" }, ctext_unknown: { enabled: true, text: "" } },
    aprs: {
      enabled: true,
      profile: 1,
      ssid: 9,
      lat: 47.8,
      lon: 13.04,
      symbol: "/>",
      comment: "",
      path: "WIDE2-1",
      interval_min: 30,
      rx_ports: [],
      tx_ports: [],
      keep_hours: 2,
      net_enabled: false,
      net_servers: [],
      net_radius_km: 150,
      net_filter: "",
      net_beacon: true, answer_queries: true, emergency_alert: true, ignored: [],
    },
    map: { maps: [karte("standard", standardAn), karte("topo", false)], active: "standard", cache_max_mb: 1024, refresh_days: 30 },
  };
}

/** Beginn der Testspuren: knapp vor „jetzt“, sonst fallen die Punkte aus dem Zeitfenster der Karte. */
const SPUR0 = Date.now() - 1_000_000;

const station = (key: string, last_ms: number, lat: number, comment = ""): AprsStation => ({
  key,
  name: key.replace(/^obj:/, ""),
  kind: { type: "Station" },
  symbol: { table: "/", code: "#" },
  pos: { lat, lon: 13.06 },
  pos_implausible: false,
  track: [],
  // Kleine Werte als Abstand vor „jetzt“ (sonst blendet die Karte die Station aus).
  last_ms: last_ms < 1e9 ? Date.now() - 100_000 + last_ms : last_ms,
  port: 1,
  via: { type: "Direct" },
  path: "APNU19,WIDE2-1",
  comment,
  status: "",
  weather: null,
  raw: [`${key}>APNU19:!4748.21N/01306.58E#${comment}`],
  echo_by: null,
});

describe("AprsView", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    aprsStations.set(new Map());
    aprsSelected.set(null);
    aprsSideOpen.set(true);
    aprsMuted.set(false);
    aprsMessages.set([]);
    vi.mocked(tileReload).mockReset();
    emergencies.set([]);
    emergencyIndex.set(0);
    emergencyJump.set(null);
    emergencySilent.set(false);
  });

  const alarm = (key: string, extra: Partial<AprsEmergency> = {}): AprsEmergency => ({
    key, name: key, from: key, kind: "Emergency", sign: "MicE", text: "Fuss gebrochen", pos: { lat: 47.85, lon: 13.06 },
    symbol: null, port: 1, port_name: "Funk", via: "OE0XBB-10", local: "OE2WAO", time_ms: Date.now(), first: true, ...extra,
  });
  const qa = (id: string) => ziel.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  const setzen = async () => {
    flushSync();
    await tick();
    await tick();
    flushSync();
  };

  it.each([
    ["dd", "47.85000, 13.06000"],
    ["loc", "JN67MU"],
    ["dm", "47°51.000 N 13°03.600 E JN67MU"],
  ] as const)("Notfall: „Position kopieren“ im Format %s", async (format, text) => {
    const writeText = vi.fn(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    onTestFinished(() => void vi.unstubAllGlobals());
    const s = einstellungen();
    loadSettings({ ...s, ui: { ...s.ui, coord_format: format } });
    applyEmergency(alarm("OE0BBB-9"));
    const c = mount(AprsView, { target: ziel });
    onTestFinished(() => void unmount(c));
    await setzen();
    [...qa("aprs-emergency")!.querySelectorAll("button")].find((b) => b.textContent === "Position kopieren")!.click();
    expect(writeText).toHaveBeenCalledWith(text);
  });

  it("Notfall: Karte auf die Station, Fokus auf der Meldung, Rahmen; Quittieren lässt eine Zeile", async () => {
    loadSettings(einstellungen());
    applyEmergency(alarm("OE0BBB-9"));
    const m = (L as unknown as { __map: Record<string, ReturnType<typeof vi.fn>> }).__map;
    m.setView!.mockClear();
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [station("OE0BBB-9", 2000, 47.85)], removed: [] });
    await setzen();
    expect(m.setView!.mock.calls.at(-1)).toEqual([[47.85, 13.06], 14, { animate: false }]);
    expect(get(aprsSelected)).toBe("OE0BBB-9");
    const karte = qa("aprs-emergency")!;
    expect(karte.textContent).toContain("NOTFALL");
    expect(karte.textContent).toContain("Fuss gebrochen");
    expect(qa("aprs-emergency-source")!.textContent).toBe("Mic-E-Status „Emergency“ · Funk über OE0XBB-10");
    expect(document.activeElement).toBe(karte);
    const icons = vi.mocked(L.divIcon).mock.calls.map((x) => String(x[0]!.html));
    expect(icons.at(-1)).toContain('class="emgbox real"');
    // Tippen auf der Meldung löst kein Kartenkürzel aus („l“ blendet sonst Rufzeichen aus) und quittiert nicht.
    vi.mocked(L.divIcon).mockClear();
    for (const key of ["l", "Enter", " "]) karte.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    await setzen();
    expect(vi.mocked(L.divIcon)).not.toHaveBeenCalled();
    expect(get(emergencies)[0].ackedMs).toBeNull();
    qa("aprs-emergency-ack")!.click();
    await setzen();
    expect(qa("aprs-emergency")).toBeNull();
    expect(qa("aprs-emergency-strip")!.textContent).toContain("Notfall quittiert");
    // Aufgehoben: Zeile und Rahmen verschwinden.
    vi.mocked(L.divIcon).mockClear();
    endEmergency("OE0BBB-9");
    await setzen();
    expect(qa("aprs-emergency-strip")).toBeNull();
    expect(String(vi.mocked(L.divIcon).mock.calls.at(-1)![0]!.html)).not.toContain("emgbox");
    unmount(c);
  });

  it("Zwei Notfälle: Blättern bewegt die Karte; Probealarm ist als solcher erkennbar", async () => {
    loadSettings(einstellungen());
    applyEmergency(alarm("OE0BBB-9"));
    const c = mount(AprsView, { target: ziel });
    await setzen();
    const m = (L as unknown as { __map: Record<string, ReturnType<typeof vi.fn>> }).__map;
    m.setView!.mockClear();
    applyEmergency(alarm("OE0AAA", { kind: "Test", sign: "Keyword", text: "", pos: { lat: 48, lon: 14 } }));
    await setzen();
    expect(m.setView).not.toHaveBeenCalled();
    expect(qa("aprs-emergency")!.textContent).toContain("1 von 2");
    qa("aprs-emergency")!.querySelector<HTMLButtonElement>('[aria-label="Nächster Notfall"]')!.click();
    await setzen();
    expect(m.setView!.mock.calls.at(-1)![0]).toEqual([48, 14]);
    expect(qa("aprs-emergency")!.textContent).toContain("PROBEALARM");
    expect(qa("aprs-emergency")!.textContent).toContain("kein Text gesendet");
    ackEmergency("OE0AAA");
    await setzen();
    expect(m.setView!.mock.calls.at(-1)![0]).toEqual([47.85, 13.06]);
    unmount(c);
  });

  it("Seitenleiste lässt sich über das Symbol zu- und aufklappen; Klick auf ein Symbol öffnet sie", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [station("OE2XZR-10", 2000, 47.83)], removed: [] });
    flushSync();
    await tick();
    const knopf = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-side-toggle"]')!;
    expect(knopf.getAttribute("aria-expanded")).toBe("true");
    expect(knopf.getAttribute("title")).toBe("Seitenleiste zuklappen");
    expect(ziel.querySelector("aside.side")).not.toBeNull();
    knopf.click();
    flushSync();
    expect(ziel.querySelector("aside.side")).toBeNull();
    expect(ziel.querySelector('[data-testid="aprs-row"]')).toBeNull();
    expect(knopf.getAttribute("aria-expanded")).toBe("false");
    expect(knopf.getAttribute("title")).toBe("Seitenleiste aufklappen");
    const mk = (L as unknown as { __markers: { click?: () => void }[] }).__markers;
    mk.at(-1)?.click?.();
    flushSync();
    expect(ziel.querySelector("aside.side")).not.toBeNull();
    unmount(c);
  });

  it("Zugeklappt zeigt der Knopf die Zahl ungelesener Nachrichten", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const neu = (id: number) => ({
      id, own_call: "OE2WAO-9", peer: "OE5DXL", outgoing: false, text: "Hallo", number: "1", state: null, tries: 0,
      created_ms: id, last_tx_ms: null, done_ms: null, port: NET_PORT, read: false, bulletin: false,
    });
    aprsMessages.set([neu(1), neu(2)]);
    flushSync();
    // Offen: Zahl steht am Reiter NACHRICHTEN, nicht am Knopf.
    expect(ziel.querySelector('[data-testid="aprs-side-badge"]')).toBeNull();
    aprsSideOpen.set(false);
    flushSync();
    expect(ziel.querySelector('[data-testid="aprs-side-badge"]')?.textContent).toBe("2");
    unmount(c);
  });

  it("Glocke schaltet die Hinweise für APRS stumm und wieder ein", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    flushSync();
    const knopf = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-mute"]')!;
    expect(knopf.getAttribute("aria-pressed")).toBe("false");
    knopf.click();
    flushSync();
    expect(get(aprsMuted)).toBe(true);
    expect(knopf.getAttribute("aria-pressed")).toBe("true");
    knopf.click();
    flushSync();
    expect(get(aprsMuted)).toBe(false);
    unmount(c);
  });

  /** Menü ANSICHT öffnen. */
  function ansicht(): void {
    ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-view-menu"]')!.click();
    flushSync();
  }

  it("Namen: Schalter im Menü ANSICHT folgt der Taste l", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    flushSync();
    expect(ziel.querySelector(".mapbar input[type=checkbox]")).toBeNull();
    const names = () => ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-view-names"]')!;
    view.set("aprs");
    flushSync();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "l" }));
    flushSync();
    ansicht();
    expect(names().getAttribute("aria-checked")).toBe("false");
    names().click();
    flushSync();
    expect(names().getAttribute("aria-checked")).toBe("true");
    unmount(c);
  });

  it("Spuren: an alle in eigener Farbe, aus nur die der gewählten Station", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const mitSpur = (key: string, lat: number) => ({
      ...station(key, 2000, lat),
      track: [
        { pos: { lat, lon: 13.0 }, ms: SPUR0 + 1000 },
        { pos: { lat, lon: 13.06 }, ms: SPUR0 + 601_000 },
      ],
    });
    const pl = vi.mocked(L.polyline);
    pl.mockClear();
    applyStations({ stations: [mitSpur("OE2AAA-9", 47.8), mitSpur("OE5BBB-9", 48.2)], removed: [] });
    flushSync();
    await tick();
    const farben = pl.mock.calls.map((a) => (a[1] as { color: string }).color);
    expect(farben).toEqual(expect.arrayContaining([trackColor("OE2AAA-9"), trackColor("OE5BBB-9")]));
    // Spuren ausschalten: keine neuen Linien; nur die gewählte Station bekommt eine.
    ansicht();
    const tracks = ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-view-tracks"]')!;
    expect(tracks.getAttribute("aria-checked")).toBe("true");
    tracks.click();
    flushSync();
    // Das Menü bleibt zum Umschalten offen.
    expect(tracks.getAttribute("aria-checked")).toBe("false");
    pl.mockClear();
    aprsSelected.set("OE5BBB-9");
    flushSync();
    await tick();
    expect(pl.mock.calls.map((a) => (a[1] as { color: string }).color)).toEqual([trackColor("OE5BBB-9")]);
    unmount(c);
  });

  it("Wetterstation mit Wind bekommt eine Windfahne", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const wx = (key: string, w: string) => ({ ...station(key, 2000, 47.8), symbol: { table: "/", code: "_" }, weather: w });
    applyStations({
      stations: [wx("WX-WIND", "!4748.21N/01306.58E_270/023g030t050"), wx("WX-STILL", "!4748.21N/01306.58E_.../...t050")],
      removed: [],
    });
    flushSync();
    await tick();
    const html = vi.mocked(L.divIcon).mock.calls.map((a) => (a[0] as { html: string }).html);
    const von = (k: string) => html.filter((h) => h.includes(k)).at(-1) ?? "";
    expect(von("WX-WIND")).toContain('<svg class="wind"');
    expect(von("WX-WIND")).toContain("rotate(270)");
    expect(von("WX-STILL")).not.toContain('class="wind"');
    unmount(c);
  });

  /** Marker je Rufzeichen (zuletzt angelegter) und ob er entfernt wurde. */
  const markerOf = (key: string) => {
    const html = vi.mocked(L.marker).mock.results.map((r, i) => ({ r: r.value as { remove: ReturnType<typeof vi.fn> }, i }));
    const icons = vi.mocked(L.marker).mock.calls.map((c) => ((c[1] as unknown as { icon: { html: string } }).icon.html));
    const idx = icons.map((h, i) => (h.includes(`>${key}<`) ? i : -1)).filter((i) => i >= 0).at(-1);
    return idx === undefined ? null : html[idx]!.r;
  };

  it("Taste w zeigt nur Wetterstationen, ESC wieder alle; Rechtsklick geht zurück", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    applyStations({
      stations: [
        { ...station("WX-OK", 2000, 47.8), weather: "!4748.21N/01306.58E_270/005t050" },
        station("OE2AAA-9", 2000, 47.9),
      ],
      removed: [],
    });
    flushSync();
    await tick();
    const plain = markerOf("OE2AAA-9")!;
    expect(plain.remove).not.toHaveBeenCalled();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "w" }));
    flushSync();
    expect(plain.remove).toHaveBeenCalled();
    expect(markerOf("WX-OK")!.remove).not.toHaveBeenCalled();
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')?.textContent).toContain("Wetterstationen");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    flushSync();
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')).toBeNull();
    expect(markerOf("OE2AAA-9")!.remove).not.toHaveBeenCalled();
    // In einem Eingabefeld ist w nur ein Buchstabe.
    const such = ziel.querySelector<HTMLInputElement>(".mapbar input[type=search]")!;
    such.dispatchEvent(new KeyboardEvent("keydown", { key: "w", bubbles: true }));
    flushSync();
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')).toBeNull();
    unmount(c);
  });

  it("w zweimal: Temperaturkarte (Karte grau, Legende), drittes w: aus", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [{ ...station("WX-OK", 2000, 47.8), weather: "!4748.21N/01306.58E_270/005t050" }], removed: [] });
    flushSync();
    const taste = (key: string) => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key }));
      flushSync();
    };
    const wrap = ziel.querySelector<HTMLElement>(".mapwrap")!;
    taste("w");
    taste("w");
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')?.textContent).toContain("Temperaturkarte");
    expect(ziel.querySelector('[data-testid="aprs-temp-legend"]')).not.toBeNull();
    expect(wrap.style.getPropertyValue("--tile-filter")).toContain("grayscale(1)");
    await new Promise((r) => setTimeout(r, 5));
    const dom = (L as unknown as { DomUtil: { create: ReturnType<typeof vi.fn> } }).DomUtil;
    const cv = dom.create.mock.results.at(-1)?.value as HTMLCanvasElement;
    expect(cv.tagName).toBe("CANVAS");
    expect(cv.isConnected || cv.parentElement !== null).toBe(true);
    taste("w");
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')).toBeNull();
    expect(ziel.querySelector('[data-testid="aprs-temp-legend"]')).toBeNull();
    expect(cv.parentElement).toBeNull();
    unmount(c);
  });

  it("unplausible Temperatur: graue Pille auch ohne Temperaturkarte, nach einem plausiblen Wert wieder farbig", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    vi.mocked(L.divIcon).mockClear();
    const c = mount(AprsView, { target: ziel });
    onTestFinished(() => {
      applyStations({ stations: [], removed: ["W1", "W2", "W3", "WX", "ALT"] });
      void unmount(c);
    });
    const jetzt = Date.now();
    const wx = (key: string, lat: number, lon: number, tF: string, ms = jetzt): AprsStation => ({
      ...station(key, ms, lat),
      pos: { lat, lon },
      weather: `!4748.21N/01306.58E_270/005t${tF}`,
    });
    const pille = (key: string) => {
      const html = vi.mocked(L.divIcon).mock.calls.map((x) => String(x[0]?.html)).filter((h) => h.includes(`>${key}<`));
      return /class="tmp (\w+)"/.exec(html.at(-1) ?? "")?.[1];
    };
    applyStations({
      stations: [wx("W1", 47.8, 13.04, "034"), wx("W2", 47.83, 13.04, "034"), wx("W3", 47.8, 13.07, "035"), wx("WX", 47.815, 13.055, "070"), wx("ALT", 40, 13, "185", jetzt - 2 * 3_600_000)],
      removed: [],
    });
    flushSync();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();
    expect(["W1", "W2", "W3", "WX", "ALT"].map(pille)).toEqual(["mild", "mild", "mild", "off", "off"]);
    // Neuer, plausibler Wert: sofort wieder farbig.
    applyStations({ stations: [wx("WX", 47.815, 13.055, "036")], removed: [] });
    flushSync();
    expect(pille("WX")).toBe("mild");
  });

  it("Temperaturkarte: Ausreißer ausgeblendet (Hinweis), NET lädt den Ausschnitt nach und hört danach auf", async () => {
    view.set("aprs");
    const e = einstellungen();
    loadSettings({ ...e, aprs: { ...e.aprs!, net_enabled: true } });
    vi.mocked(aprsNetView).mockClear();
    const box = (L as unknown as { __box: { n: number; s: number; w: number; e: number } }).__box;
    const alt = { ...box };
    Object.assign(box, { n: 48.5, s: 47, w: 12, e: 14 });
    onTestFinished(() => void Object.assign(box, alt));
    const c = mount(AprsView, { target: ziel });
    const jetzt = Date.now();
    const wx = (key: string, lat: number, lon: number, tF: string): AprsStation => ({
      ...station(key, jetzt, lat),
      pos: { lat, lon },
      weather: `!4748.21N/01306.58E_270/005t${tF}`,
    });
    applyStations({
      stations: [wx("W1", 47.8, 13.04, "032"), wx("W2", 47.83, 13.04, "034"), wx("W3", 47.8, 13.07, "030"), wx("WX", 47.815, 13.055, "070")],
      removed: [],
    });
    flushSync();
    const taste = (key: string) => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key }));
      flushSync();
    };
    taste("w");
    taste("w");
    await new Promise((r) => setTimeout(r, 20));
    flushSync();
    expect(ziel.querySelector('[data-testid="aprs-temp-outliers"]')?.textContent).toContain("1 unplausible");
    expect(ziel.querySelector('[data-testid="aprs-temp-net"]')).not.toBeNull();
    await new Promise((r) => setTimeout(r, 1600));
    expect(vi.mocked(aprsNetView).mock.calls.at(-1)?.[0]).toEqual([47, 12, 48.5, 14]);
    taste("w");
    expect(vi.mocked(aprsNetView).mock.calls.at(-1)?.[0]).toBeNull();
    unmount(c);
  });

  it("Klick auf das Rufzeichen: Funkwege zu den Empfängern; ESC und erneuter Klick blenden sie aus", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const jetzt = Date.now();
    vi.mocked(aprsHeardPaths).mockResolvedValue([
      { pos: { lat: 47.8, lon: 13 }, digis: [], gate: "OE2IG-10", count: 4, last_ms: jetzt },
      { pos: { lat: 47.8, lon: 13 }, digis: [], gate: "OE9WEG", count: 1, last_ms: jetzt },
    ]);
    const c = mount(AprsView, { target: ziel });
    applyStations({
      stations: [
        {
          ...station("OE2ABC-9", jetzt, 47.8),
          pos: { lat: 47.8, lon: 13 },
          track: [
            { pos: { lat: 47.7, lon: 12.9 }, ms: jetzt - 600_000 },
            { pos: { lat: 47.8, lon: 13 }, ms: jetzt },
          ],
        },
        // Länger nicht gehört als „voll sichtbar“ + „ausblenden“: als Empfänger trotzdem auf der Karte.
        { ...station("OE2IG-10", jetzt - 10 * 3600_000, 48), pos: { lat: 48, lon: 13 } },
        { ...station("OE5BBB-9", jetzt, 48.2), pos: { lat: 48.2, lon: 14 } },
      ],
      removed: [],
    });
    flushSync();
    expect(markerOf("OE2IG-10")).toBeNull();
    // Punkte der Spur nicht breiter als die Spur.
    const breite = (vi.mocked(L.polyline).mock.calls.at(-1)![1] as { weight: number }).weight;
    const punkt = vi.mocked(L.circleMarker).mock.calls.at(-1)![1] as { radius: number; stroke: boolean };
    expect(punkt.stroke).toBe(false);
    expect(punkt.radius * 2).toBeLessThanOrEqual(breite);
    const mapObj = (L as unknown as { __map: Record<string, ReturnType<typeof vi.fn>> }).__map;
    mapObj.fitBounds!.mockClear();
    const i = vi.mocked(L.marker).mock.calls.findIndex((a) => (a[1] as unknown as { icon: { html: string } }).icon.html.includes("OE2ABC-9"));
    const click = (L as unknown as { __markers: { click?: (e?: unknown) => void }[] }).__markers.at(i - vi.mocked(L.marker).mock.calls.length)!.click!;
    const lbl = document.createElement("span");
    lbl.className = "lbl";
    const klick = async () => {
      click({ originalEvent: { target: lbl } });
      flushSync();
      await new Promise((r) => setTimeout(r, 5));
      flushSync();
    };
    const box = () => ziel.querySelector('[data-testid="aprs-rf"]');
    await klick();
    expect(vi.mocked(aprsHeardPaths)).toHaveBeenCalledWith("OE2ABC-9");
    expect(get(aprsSelected)).toBe("OE2ABC-9");
    expect(box()!.textContent).toContain("OE2IG-10");
    expect(box()!.textContent).toContain("4×");
    expect(box()!.textContent).toContain("ohne Position");
    // Saum und weiße Linie zum bekannten Empfänger.
    const rfLinien = vi.mocked(L.polyline).mock.calls.filter((a) => (a[1] as { pane?: string }).pane === "aprsRf");
    expect(rfLinien.map((a) => a[0])).toEqual([[[47.8, 13], [48, 13]], [[47.8, 13], [48, 13]]]);
    // Gesamtbild: Ausschnitt über Spur, Station und Empfänger; andere Stationen ausgeblendet.
    expect(mapObj.fitBounds).toHaveBeenCalledTimes(1);
    const pts = (mapObj.fitBounds!.mock.calls[0]![0] as { pts: number[][] }).pts;
    expect(pts).toEqual(expect.arrayContaining([[47.7, 12.9], [47.8, 13], [48, 13]]));
    expect(markerOf("OE2IG-10")!.remove).not.toHaveBeenCalled();
    expect(markerOf("OE5BBB-9")!.remove).toHaveBeenCalled();
    // Rechtsklick: vorherige Ansicht ohne Funkwege, wieder alle Stationen.
    const host = ziel.querySelector<HTMLElement>(".map")!;
    host.dispatchEvent(new MouseEvent("mousedown", { button: 2, bubbles: true }));
    window.dispatchEvent(new MouseEvent("mouseup", { button: 2 }));
    flushSync();
    expect(box()).toBeNull();
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')).toBeNull();
    await klick();
    expect(box()).not.toBeNull();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    flushSync();
    expect(box()).toBeNull();
    await klick();
    expect(box()).not.toBeNull();
    await klick();
    expect(box()).toBeNull();
    vi.mocked(aprsHeardPaths).mockResolvedValue([]);
    unmount(c);
  });

  it("Wetterstation gewählt: Wetterverlauf 24 h mit Diagrammen, × schließt", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const jetzt = Date.now();
    vi.mocked(aprsWxHistory).mockResolvedValue([
      { ts_ms: jetzt - 7200_000, weather: "!4748.21N/01306.58E_270/005g010t041h80b10130" },
      { ts_ms: jetzt - 3600_000, weather: "!4748.21N/01306.58E_270/007g012t043h82b10128" },
    ]);
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [{ ...station("WX-1", jetzt, 47.8), weather: "!4748.21N/01306.58E_270/007g012t043h82b10128" }], removed: [] });
    aprsSelected.set("WX-1");
    flushSync();
    await new Promise((r) => setTimeout(r, 5));
    flushSync();
    expect(vi.mocked(aprsWxHistory)).toHaveBeenCalledWith("WX-1");
    const box = ziel.querySelector('[data-testid="aprs-wx"]')!;
    const ids = [...box.querySelectorAll<HTMLElement>('[data-testid="aprs-wx-chart"]')].map((e) => e.dataset.chart);
    expect(ids).toEqual(["temp", "baro", "wind", "dir", "hum"]);
    expect(box.textContent).toContain("6,1 °C");
    // Maus über einem Diagramm: alle zeigen die Werte zu diesem Zeitpunkt (vor 2 h).
    const svg = box.querySelector("svg")!;
    svg.getBoundingClientRect = () => ({ left: 0, width: 240 }) as DOMRect;
    const maus = (typ: string, x: number) => {
      svg.dispatchEvent(new MouseEvent(typ, { clientX: x, bubbles: true }));
      flushSync();
    };
    maus("pointermove", 220);
    expect(box.textContent).toContain("5,0 °C");
    expect(box.textContent).toContain("80 %");
    expect(box.querySelectorAll("line.cursor")).toHaveLength(5);
    maus("pointermove", 20);
    expect(box.textContent).toContain("– °C");
    maus("pointerleave", 0);
    expect(box.textContent).toContain("6,1 °C");
    box.querySelector<HTMLButtonElement>("button")!.click();
    flushSync();
    expect(ziel.querySelector('[data-testid="aprs-wx"]')).toBeNull();
    aprsSelected.set(null);
    vi.mocked(aprsWxHistory).mockResolvedValue([]);
    unmount(c);
  });

  it("Sonde gewählt: Höhe und Steigrate als Diagramm, die Maus markiert die Stelle auf der Karte", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const jetzt = Date.now();
    vi.mocked(aprsTrackHistory).mockResolvedValue([
      { ts_ms: jetzt - 1200_000, pos: { lat: 47.7, lon: 13 }, alt_m: 1000, climb_ms: 5 },
      { ts_ms: jetzt, pos: { lat: 47.8, lon: 13 }, alt_m: 7000, climb_ms: 4.5 },
    ]);
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [station("OE0AAA-11", jetzt, 47.8)], removed: [] });
    flushSync();
    aprsSelected.set("OE0AAA-11");
    flushSync();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();
    expect(vi.mocked(aprsTrackHistory)).toHaveBeenCalledWith("OE0AAA-11");
    const box = () => ziel.querySelector('[data-testid="aprs-tr"]');
    const ids = [...box()!.querySelectorAll<HTMLElement>('[data-testid="aprs-tr-chart"]')].map((e) => e.dataset.chart);
    expect(ids).toEqual(["alt", "climb"]);
    expect(box()!.textContent).toContain("7000 m");
    const punkt = () => {
      const m = vi.mocked(L.circleMarker).mock;
      const i = m.calls.findLastIndex((a) => (a[1] as { className?: string }).className === "aprs-graph-point");
      return i >= 0 && !vi.mocked((m.results[i]!.value as { remove: () => void }).remove).mock.calls.length ? m.calls[i]![0] : null;
    };
    expect(punkt()).toBeNull();
    const svg = box()!.querySelector("svg")!;
    svg.getBoundingClientRect = () => ({ left: 0, width: 300 }) as DOMRect;
    const maus = (typ: string, x: number) => {
      svg.dispatchEvent(new MouseEvent(typ, { clientX: x, bubbles: true }));
      flushSync();
    };
    maus("pointermove", 5);
    expect(box()!.textContent).toContain("1000 m");
    expect(punkt()).toEqual([47.7, 13]);
    maus("pointerleave", 0);
    expect(punkt()).toBeNull();
    // Schließen nimmt auch die Markierung weg; der Verlauf bleibt zu.
    maus("pointermove", 5);
    box()!.querySelector<HTMLButtonElement>("button")!.click();
    flushSync();
    expect(box()).toBeNull();
    expect(punkt()).toBeNull();
    aprsSelected.set(null);
    vi.mocked(aprsTrackHistory).mockResolvedValue([]);
    unmount(c);
  });

  it("Kürzel: l Beschriftung, T Alter, ~ Spurfarbe, M Nachricht, \\ Liste, 0 alle", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const st = {
      ...station("OE2AAA-9", 2000, 47.8),
      track: [
        { pos: { lat: 47.8, lon: 13.0 }, ms: SPUR0 + 1000 },
        { pos: { lat: 47.81, lon: 13.06 }, ms: SPUR0 + 601_000 },
      ],
    };
    applyStations({ stations: [st], removed: [] });
    flushSync();
    aprsSelected.set("OE2AAA-9");
    flushSync();
    const taste = (key: string) => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key }));
      flushSync();
    };
    const html = () => vi.mocked(L.divIcon).mock.calls.map((a) => (a[0] as { html: string }).html).filter((h) => h.includes("OE2AAA-9") || !h.includes("lbl")).at(-1) ?? "";
    taste("T");
    expect(html()).toMatch(/<span class="age">\d+m<\/span>/);
    taste("l");
    expect(vi.mocked(L.divIcon).mock.calls.at(-1)![0]).not.toHaveProperty("html", expect.stringContaining("lbl"));
    taste("l");
    const vorher = (vi.mocked(L.polyline).mock.calls.at(-1)![1] as { color: string }).color;
    taste("~");
    expect((vi.mocked(L.polyline).mock.calls.at(-1)![1] as { color: string }).color).not.toBe(vorher);
    taste("\\");
    expect(ziel.querySelector('[data-testid="aprs-keys"]')?.textContent).toContain("weitere Kürzel folgen");
    taste("Escape");
    expect(ziel.querySelector('[data-testid="aprs-keys"]')).toBeNull();
    taste("M");
    expect(ziel.querySelector('[data-testid="aprs-tab-messages"]')?.getAttribute("aria-selected") ?? ziel.querySelector('[data-testid="aprs-thread"], [data-slot="aprs-messages"]')).toBeTruthy();
    expect(get(aprsPeer)).toBe("OE2AAA-9");
    taste(".");
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')?.textContent).toContain("OE2AAA-9");
    taste("0");
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')).toBeNull();
    unmount(c);
  });

  it("Liste zeichnet nur die sichtbaren Zeilen, beim Blättern die passenden", () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    // Auch wenn eine Prüfung scheitert: aushängen, sonst stören Reste die folgenden Tests.
    onTestFinished(() => unmount(c));
    applyStations({ stations: Array.from({ length: 1000 }, (_, i) => station(`OE${i}`, 1000 + i, 47.8)), removed: [] });
    flushSync();
    const zeilen = () => [...ziel.querySelectorAll<HTMLElement>('[data-testid="aprs-row"]')];
    const hoehe = (id: string) => parseFloat((ziel.querySelector(`[data-testid="${id}"]`) as HTMLElement).style.height);
    // Gesamthöhe unabhängig vom Ausschnitt: der Rollbalken zeigt alle Stationen.
    const gesamt = () => hoehe("aprs-pad-top") + hoehe("aprs-pad-bottom") + zeilen().length * ROW_H;
    // Neueste zuerst.
    expect(zeilen()[0]?.dataset.key).toBe("OE999");
    expect(zeilen().length).toBeLessThan(80);
    expect(gesamt()).toBe(1000 * ROW_H);
    const liste = ziel.querySelector('[role="listbox"]') as HTMLElement;
    liste.scrollTop = 500 * ROW_H;
    liste.dispatchEvent(new Event("scroll"));
    flushSync();
    expect(zeilen().map((z) => z.dataset.key)).toContain("OE499");
    expect(zeilen().map((z) => z.dataset.key)).not.toContain("OE999");
    expect(zeilen().length).toBeLessThan(80);
    expect(gesamt()).toBe(1000 * ROW_H);
    // Ganz unten: auch die älteste Station ist erreichbar.
    liste.scrollTop = 1000 * ROW_H;
    liste.dispatchEvent(new Event("scroll"));
    flushSync();
    expect(zeilen().at(-1)?.dataset.key).toBe("OE0");
    expect(hoehe("aprs-pad-bottom")).toBe(0);
    // Liste wird kürzer (Filter), während weit unten geblättert ist: nicht leer.
    applyStations({ stations: [], removed: Array.from({ length: 995 }, (_, i) => `OE${i + 5}`) });
    flushSync();
    expect(zeilen().map((z) => z.dataset.key)).toEqual(["OE4", "OE3", "OE2", "OE1", "OE0"]);
    expect(gesamt()).toBe(5 * ROW_H);
  });

  it("zeichnet nur Stationen im Ausschnitt (mit Rand), die gewählte immer", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    vi.mocked(L.marker).mockClear();
    applyStations({ stations: [station("OE2NAH-1", 2000, 47.8), station("ZS6FERN-1", 2000, -26.2)], removed: [] });
    flushSync();
    const names = () => vi.mocked(L.marker).mock.calls.map((a) => (a[1] as unknown as { icon: { html: string } }).icon.html);
    expect(names().some((h) => h.includes("OE2NAH-1"))).toBe(true);
    expect(names().some((h) => h.includes("ZS6FERN-1"))).toBe(false);
    aprsSelected.set("ZS6FERN-1");
    flushSync();
    expect(names().some((h) => h.includes("ZS6FERN-1"))).toBe(true);
    unmount(c);
  });

  it("Spur, die durch den Ausschnitt läuft, wird auch bei Standort außerhalb gezeichnet", async () => {
    view.set("aprs");
    const e = einstellungen();
    e.map!.track_filter = false;
    loadSettings(e);
    const c = mount(AprsView, { target: ziel });
    onTestFinished(() => void unmount(c));
    vi.mocked(L.polyline).mockClear();
    const jetzt = Date.now();
    const mit = (key: string, lats: number[]) => ({
      ...station(key, jetzt, lats[lats.length - 1]!),
      track: lats.map((lat, i) => ({ pos: { lat, lon: 13 }, ms: jetzt - (lats.length - i) * 60_000 })),
    });
    // Ausschnitt mit Rand: Breite 36 bis 60.
    applyStations({
      stations: [
        mit("OE2AAA-9", [47.8, 47.9, 10]),
        // Beide Punkte außerhalb, die Linie dazwischen quert den Ausschnitt.
        mit("OE2BBB-9", [70, 20]),
        mit("ZS6FERN-9", [-26, -27]),
      ],
      removed: [],
    });
    flushSync();
    await tick();
    const linien = vi
      .mocked(L.polyline)
      .mock.calls.filter((a) => (a[1] as { className?: string }).className === "aprs-track")
      .map((a) => (a[0] as number[][]).map((x) => x[0]));
    expect(linien).toContainEqual([47.8, 47.9, 10]);
    expect(linien).toContainEqual([70, 20]);
    expect(linien).toHaveLength(2);
  });

  it("Spur wird kürzer: Punkte älter als voll sichtbar + ausblenden fallen weg", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    vi.mocked(L.polyline).mockClear();
    const jetzt = Date.now();
    // Vorgabe: 6 h voll sichtbar + 30 min ausblenden = 390 min.
    const p = (lat: number, minAlt: number) => ({ pos: { lat, lon: 13 }, ms: jetzt - minAlt * 60_000 });
    applyStations({
      stations: [{ ...station("OE2AAA-9", jetzt, 47.83), track: [p(47.8, 500), p(47.81, 400), p(47.82, 300), p(47.825, 100), p(47.83, 1)] }],
      removed: [],
    });
    flushSync();
    await tick();
    const linie = vi.mocked(L.polyline).mock.calls.at(-1)![0] as number[][];
    expect(linie.map((x) => x[0])).toEqual([47.82, 47.825, 47.83]);
    unmount(c);
  });

  it("Spurfilter: ab Werk an, Taste f und Knopf F schalten ihn (gespeichert)", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    vi.mocked(L.polyline).mockClear();
    const p = (lat: number, lon: number, ms: number) => ({ pos: { lat, lon }, ms: SPUR0 + ms });
    applyStations({
      stations: [{ ...station("OE2AAA-9", 2000, 47.83), track: [p(47.8, 13, 60_000), p(47.81, 13.01, 120_000), p(48, 13, 180_000), p(47.82, 13.02, 240_000), p(47.83, 13.04, 300_000)] }],
      removed: [],
    });
    flushSync();
    await tick();
    const punkte = () => (vi.mocked(L.polyline).mock.calls.at(-1)![0] as number[][]).length;
    expect(punkte()).toBe(4);
    const knopf = () => ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-track-filter"]')!;
    expect(knopf().getAttribute("aria-pressed")).toBe("true");
    vi.mocked(saveSettings).mockClear();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "f" }));
    await new Promise((r) => setTimeout(r, 5));
    flushSync();
    expect(vi.mocked(saveSettings).mock.calls.at(-1)?.[0].map?.track_filter).toBe(false);
    expect(knopf().getAttribute("aria-pressed")).toBe("false");
    expect(punkte()).toBe(5);
    knopf().click();
    await new Promise((r) => setTimeout(r, 5));
    flushSync();
    expect(punkte()).toBe(4);
    unmount(c);
  });

  it("Klick auf eine Spur zoomt auf sie und zeigt nur diese Station; Rechtsklick zurück", async () => {
    view.set("aprs");
    loadSettings(einstellungen());
    const mapObj = (L as unknown as { __map: Record<string, ReturnType<typeof vi.fn>> }).__map;
    const c = mount(AprsView, { target: ziel });
    const mitSpur = (key: string, lat: number) => ({
      ...station(key, 2000, lat),
      track: [
        { pos: { lat, lon: 13.0 }, ms: SPUR0 + 1000 },
        { pos: { lat: lat + 0.1, lon: 13.06 }, ms: SPUR0 + 601_000 },
      ],
    });
    vi.mocked(L.polyline).mockClear();
    applyStations({ stations: [mitSpur("OE2AAA-9", 47.8), mitSpur("OE5BBB-9", 48.2)], removed: [] });
    flushSync();
    await tick();
    const linie = vi.mocked(L.polyline).mock.results.find((r, i) => (vi.mocked(L.polyline).mock.calls[i]![0] as number[][])[0]![0] === 47.8)!
      .value as { __click: (e: unknown) => void };
    mapObj.fitBounds!.mockClear();
    linie.__click({ originalEvent: {} });
    flushSync();
    await tick();
    expect(mapObj.fitBounds).toHaveBeenCalledTimes(1);
    expect(markerOf("OE5BBB-9")!.remove).toHaveBeenCalled();
    expect(get(aprsSelected)).toBe("OE2AAA-9");
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')?.textContent).toContain("OE2AAA-9");
    // Rechtsklick ohne Aufziehen: vorherige Ansicht (wieder alle Stationen).
    const host = ziel.querySelector<HTMLElement>(".map")!;
    host.dispatchEvent(new MouseEvent("mousedown", { button: 2, bubbles: true }));
    window.dispatchEvent(new MouseEvent("mouseup", { button: 2 }));
    flushSync();
    await tick();
    expect(ziel.querySelector('[data-testid="aprs-filter-hint"]')).toBeNull();
    expect(markerOf("OE5BBB-9")!.remove).not.toHaveBeenCalled();
    unmount(c);
  });

  it("ANSICHT → HELLIGKEIT: Regler zeigt sofort und speichert beim Loslassen (je Karte, wie aprsmap gerechnet)", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    flushSync();
    ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-view-menu"]')!.click();
    flushSync();
    ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-view-bright"]')!.click();
    flushSync();
    const regler = ziel.querySelector<HTMLInputElement>('[data-look="map"]')!;
    regler.value = "40";
    regler.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    const wrap = ziel.querySelector<HTMLElement>(".mapwrap")!;
    // 40 % in linearem Licht, Gamma 2,2: 0,4^(1/2,2) ≈ 0,659
    expect(Number(wrap.style.getPropertyValue("--lum-map"))).toBeCloseTo(0.659, 3);
    // Helligkeit und Gamma in einem SVG-Filter in sRGB (ohne Sprung bei Gamma 2,2).
    expect(wrap.style.getPropertyValue("--tile-filter")).toBe("url(#aprs-tiles)");
    const f = ziel.querySelector("#aprs-tiles")!;
    expect(f.getAttribute("color-interpolation-filters")).toBe("sRGB");
    expect(Number(f.querySelector("feFuncR")!.getAttribute("amplitude"))).toBeCloseTo(0.659, 3);
    expect(Number(f.querySelector("feFuncR")!.getAttribute("exponent"))).toBe(1);
    vi.mocked(saveSettings).mockClear();
    regler.dispatchEvent(new Event("change", { bubbles: true }));
    await tick();
    await tick();
    const look = vi.mocked(saveSettings).mock.calls.at(-1)?.[0].map?.look;
    expect(look?.map_bright).toEqual({ standard: 40, topo: 30, sat: 100 });
    expect(look?.map).toBe(30);
    unmount(c);
  });

  it("Temperatur aus dem Wetterbericht steht farbig neben dem Rufzeichen", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const wx = (key: string, w: string) => ({ ...station(key, 2000, 47.8), symbol: { table: "/", code: "_" }, weather: w });
    applyStations({
      stations: [
        wx("WX-KALT", "!4748.21N/01306.58E_090/005g010t014"),
        wx("WX-MILD", "!4748.21N/01306.58E_090/005g010t050"),
        wx("WX-HEISS", "!4748.21N/01306.58E_090/005g010t095"),
      ],
      removed: [],
    });
    flushSync();
    await tick();
    const html = vi.mocked(L.divIcon).mock.calls.map((a) => (a[0] as { html: string }).html);
    const von = (k: string) => html.filter((h) => h.includes(k)).at(-1) ?? "";
    expect(von("WX-KALT")).toContain('<span class="tmp cold">-10°</span>');
    expect(von("WX-MILD")).toContain('<span class="tmp mild">10°</span>');
    expect(von("WX-HEISS")).toContain('<span class="tmp hot">35°</span>');
    unmount(c);
  });

  it("Liste zeigt Stationen aus dem Ereignis", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [station("OE2XZR-10", 2000, 47.83), station("OE5DXL-9", 1000, 48.3)], removed: [] });
    flushSync();
    await tick();
    const zeilen = [...ziel.querySelectorAll('[data-testid="aprs-row"]')].map((z) => z.getAttribute("data-key"));
    expect(zeilen).toEqual(["OE2XZR-10", "OE5DXL-9"]);
    expect(ziel.querySelector('[data-testid="aprs-tab-stations"]')?.textContent).toContain("2");
    unmount(c);
  });

  it("drei Bereiche: nur der aktive zeigt seinen Namen, Zähler immer; Warnung hebt sich ab", async () => {
    loadSettings(einstellungen());
    const zeile = (id: number, peer: string, bulletin: boolean) => ({
      id, own_call: "OE2WAO-9", peer, outgoing: false, text: "Text", number: null, state: null, tries: 0,
      created_ms: Date.now(), last_tx_ms: null, done_ms: null, port: 1, read: false, bulletin,
    });
    aprsMessages.set([zeile(1, "OE0AAA", false), zeile(2, "BLN1/OE0AAA", true), zeile(3, "BLN2/OE0AAA", true)]);
    const c = mount(AprsView, { target: ziel });
    await tick();
    const reiter = (id: string) => ziel.querySelector<HTMLButtonElement>(`[data-testid="aprs-tab-${id}"]`)!;
    expect(reiter("stations").textContent).toContain("Stationen");
    expect(reiter("messages").textContent).toBe("1");
    expect(reiter("messages").getAttribute("aria-label")).toBe("Nachrichten, 1 ungelesen");
    expect(reiter("bulletins").textContent).toBe("2");
    expect(reiter("bulletins").querySelector(".badge.warn")).toBeNull();
    reiter("bulletins").click();
    flushSync();
    expect(reiter("bulletins").textContent).toBe("Bulletins2");
    expect(reiter("stations").textContent).toBe("");
    expect(ziel.querySelectorAll('[data-testid="aprs-bln-card"]').length).toBe(1);
    aprsMessages.update((l) => [...l, zeile(4, "BLN1WX/OE0AAA", true)]);
    flushSync();
    expect(reiter("bulletins").querySelector(".badge.warn")?.textContent).toBe("3");
    aprsMessages.set([]);
    unmount(c);
  });

  it("Liste ordnet höchstens alle 3 s neu, Inhalte und Entfernen sofort, Sortierwechsel sofort", async () => {
    vi.useFakeTimers();
    onTestFinished(() => {
      vi.useRealTimers();
    });
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    onTestFinished(() => unmount(c));
    applyStations({ stations: [station("OE2AAA-1", 2000, 47.8), station("OE2BBB-1", 1000, 47.8)], removed: [] });
    flushSync();
    const zeilen = () => [...ziel.querySelectorAll<HTMLElement>('[data-testid="aprs-row"]')].map((z) => z.dataset.key);
    // Erste Stationen sofort.
    expect(zeilen()).toEqual(["OE2AAA-1", "OE2BBB-1"]);
    const zeitVon = (k: string) => ziel.querySelector(`[data-key="${k}"] .t`)?.textContent;
    const alt = zeitVon("OE2BBB-1");
    // Neues Paket von BBB (jetzt die neueste) und neue Station CCC: Reihenfolge bleibt vorerst, CCC folgt.
    applyStations({ stations: [station("OE2BBB-1", 7_200_000, 47.8), station("OE2CCC-1", 4000, 47.8)], removed: [] });
    flushSync();
    expect(zeilen()).toEqual(["OE2AAA-1", "OE2BBB-1"]);
    // Inhalt der Zeile ist schon neu.
    const neu = zeitVon("OE2BBB-1");
    expect(neu).not.toBe(alt);
    // Entfernte Station verschwindet sofort.
    applyStations({ stations: [], removed: ["OE2AAA-1"] });
    flushSync();
    expect(zeilen()).toEqual(["OE2BBB-1"]);
    vi.advanceTimersByTime(3000);
    flushSync();
    expect(zeilen()).toEqual(["OE2BBB-1", "OE2CCC-1"]);
    expect(zeitVon("OE2BBB-1")).toBe(neu);
    // Sortierwechsel ordnet sofort.
    applyStations({ stations: [station("OE2AAA-1", 5000, 47.8)], removed: [] });
    flushSync();
    expect(zeilen()).toEqual(["OE2BBB-1", "OE2CCC-1"]);
    const kopf = [...ziel.querySelectorAll<HTMLButtonElement>(".lhead button")].find((b) => b.textContent === "Rufzeichen")!;
    kopf.click();
    flushSync();
    expect(zeilen()).toEqual(["OE2AAA-1", "OE2BBB-1", "OE2CCC-1"]);
  });

  it("Liste zeigt unter der Empfangszeit, wie lange der Empfang her ist", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    onTestFinished(() => unmount(c));
    // An der Uhr der Liste messen (läuft nur alle 15 s): mit `Date.now()` stand unter Last
    // „vor 1 min“ da, und ohne Aushängen scheiterten die folgenden Tests mit.
    applyStations({ stations: [{ ...station("OE2XZR-10", 2000, 47.83), last_ms: get(clock) - 125_000 }], removed: [] });
    flushSync();
    await tick();
    expect(ziel.querySelector('[data-testid="aprs-ago"]')?.textContent).toBe("vor 2 min");
  });

  it("list shows NET and filters by way", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const netStation = { ...station("DL1ABC-9", 3000, 47.9), via: { type: "Net" } as const };
    applyStations({ stations: [station("OE2XZR-10", 2000, 47.83), netStation], removed: [] });
    flushSync();
    const zeilen = () => [...ziel.querySelectorAll('[data-testid="aprs-row"]')].map((z) => z.getAttribute("data-key"));
    const weg = (w: string) => {
      (ziel.querySelector(`[data-testid="aprs-way-${w}"]`) as HTMLElement).click();
      flushSync();
    };
    expect(zeilen()).toEqual(["DL1ABC-9", "OE2XZR-10"]);
    expect(ziel.querySelector('[data-key="DL1ABC-9"]')?.textContent).toContain("NET");
    weg("net");
    expect(zeilen()).toEqual(["DL1ABC-9"]);
    weg("rf");
    expect(zeilen()).toEqual(["OE2XZR-10"]);
    weg("all");
    expect(zeilen()).toHaveLength(2);
    unmount(c);
  });

  it("NET station shows no raw port number in list and detail", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [{ ...station("DL1ABC-9", 1000, 47.9), via: { type: "Net" } as const, port: NET_PORT }], removed: [] });
    flushSync();
    const zeile = ziel.querySelector('[data-key="DL1ABC-9"]') as HTMLElement;
    expect(zeile.textContent).not.toContain("4294967295");
    expect(zeile.textContent?.match(/NET/g)).toHaveLength(1);
    zeile.click();
    flushSync();
    const detail = ziel.querySelector('[data-testid="aprs-detail"]')?.textContent ?? "";
    expect(detail).not.toContain("4294967295");
    expect(detail.match(/NET/g)).toHaveLength(1);
    unmount(c);
  });

  it("detail shows last rf and net", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const s = { ...station("OE2XZR-10", 2000, 47.83), last_rf_ms: 1_700_000_000_000, last_net_ms: null };
    applyStations({ stations: [s, { ...station("DL1ABC-9", 1000, 47.9), via: { type: "Net" } as const, last_net_ms: 1_700_000_100_000 }], removed: [] });
    flushSync();
    (ziel.querySelector('[data-key="OE2XZR-10"]') as HTMLElement).click();
    flushSync();
    const detail = () => ziel.querySelector('[data-testid="aprs-detail"]')?.textContent ?? "";
    expect(detail()).toContain("Zuletzt über Funk");
    expect(detail()).not.toContain("Zuletzt über NET");
    (ziel.querySelector('[data-key="DL1ABC-9"]') as HTMLElement).click();
    flushSync();
    expect(detail()).toContain("Zuletzt über NET");
    expect(detail()).not.toContain("Zuletzt über Funk");
    unmount(c);
  });

  it("Klick wählt die Station und zeigt das Detail", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    applyStations({ stations: [station("OE2XZR-10", 2000, 47.83, "Gaisberg 1287 m")], removed: [] });
    flushSync();
    (ziel.querySelector('[data-testid="aprs-row"]') as HTMLElement).click();
    flushSync();
    await tick();
    const detail = ziel.querySelector('[data-testid="aprs-detail"]');
    expect(detail?.textContent).toContain("OE2XZR-10");
    expect(detail?.textContent).toContain("Gaisberg 1287 m");
    expect(detail?.textContent).toContain("APNU19,WIDE2-1");
    expect(detail?.textContent).toContain("direkt");
    expect(ziel.querySelector('[data-testid="aprs-row"]')?.getAttribute("aria-selected")).toBe("true");
    unmount(c);
  });

  it("Klick auf ein Symbol: Liste nur mit den Stationen am Standort, erneuter Klick rotiert, Klick in die Karte hebt auf", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const mk = (L as unknown as { __markers: { ll: [number, number]; click?: () => void }[] }).__markers;
    mk.length = 0;
    applyStations({
      stations: [station("OE2XZR-10", 3000, 47.83), station("OE2XZR-11", 2000, 47.83), station("OE5DXL-9", 1000, 48.3)],
      removed: [],
    });
    flushSync();
    const zeilen = () => [...ziel.querySelectorAll('[data-testid="aprs-row"]')].map((z) => z.getAttribute("data-key"));
    const detail = () => ziel.querySelector('[data-testid="aprs-detail"] b')?.textContent;
    expect(zeilen()).toHaveLength(3);
    const klick = (i: number) => {
      mk[i]!.click!();
      flushSync();
    };
    klick(0);
    expect(zeilen()).toEqual(["OE2XZR-10", "OE2XZR-11"]);
    expect(detail()).toBe("OE2XZR-10");
    expect(ziel.querySelector('[data-testid="aprs-pickbar"]')?.textContent).toContain("2 Stationen");
    klick(0);
    expect(detail()).toBe("OE2XZR-11");
    klick(0);
    expect(detail()).toBe("OE2XZR-10");
    // Einzelne Station: nur sie in der Liste.
    klick(2);
    expect(zeilen()).toEqual(["OE5DXL-9"]);
    expect(detail()).toBe("OE5DXL-9");
    // Klick in die freie Karte: Markierung, Detail und Auswahl weg.
    (L as unknown as { __handlers: Record<string, (e?: unknown) => void> }).__handlers.click!({ latlng: { lat: 47, lng: 13 } });
    flushSync();
    expect(zeilen()).toHaveLength(3);
    expect(ziel.querySelector('[data-testid="aprs-pickbar"]')).toBeNull();
    expect(get(aprsSelected)).toBeNull();
    unmount(c);
  });

  it("„Alle zeigen“ hebt die Standort-Auswahl auf, die Station bleibt gewählt", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const mk = (L as unknown as { __markers: { click?: () => void }[] }).__markers;
    mk.length = 0;
    applyStations({ stations: [station("OE2XZR-10", 3000, 47.83), station("OE5DXL-9", 1000, 48.3)], removed: [] });
    flushSync();
    mk[0]!.click!();
    flushSync();
    (ziel.querySelector('[data-testid="aprs-show-all"]') as HTMLElement).click();
    flushSync();
    expect(ziel.querySelectorAll('[data-testid="aprs-row"]')).toHaveLength(2);
    expect(get(aprsSelected)).toBe("OE2XZR-10");
    unmount(c);
  });

  it("Objekt zeigt den Namen ohne Präfix obj: in Liste und Detail", async () => {
    loadSettings(einstellungen());
    const c = mount(AprsView, { target: ziel });
    const obj = { ...station("obj:FIELDDAY", 2000, 47.83), kind: { type: "Object" as const, from: "OE2XZR" }, raw: [] };
    applyStations({ stations: [obj], removed: [] });
    flushSync();
    const zeile = ziel.querySelector('[data-testid="aprs-row"]') as HTMLElement;
    expect(zeile.getAttribute("data-key")).toBe("obj:FIELDDAY");
    expect(zeile.textContent).toContain("FIELDDAY");
    expect(zeile.textContent).not.toContain("obj:");
    zeile.click();
    flushSync();
    await tick();
    const detail = ziel.querySelector('[data-testid="aprs-detail"]');
    expect(detail?.textContent).toContain("FIELDDAY");
    expect(detail?.textContent).not.toContain("obj:");
    unmount(c);
  });

  it("„Neu laden“ ruft tileReload mit dem Bereich und ist währenddessen gesperrt", async () => {
    loadSettings(einstellungen());
    let fertig: (v: [number, number]) => void = () => {};
    vi.mocked(tileReload).mockImplementation(() => new Promise((r) => (fertig = r)));
    const box = (L as unknown as { __box: { n: number; s: number; w: number; e: number } }).__box;
    const alt = { ...box };
    Object.assign(box, { n: 47.85, s: 47.75, w: 13.0, e: 13.1 });
    onTestFinished(() => void Object.assign(box, alt));
    const c = mount(AprsView, { target: ziel });
    flushSync();
    const knopf = () => ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-reload"]')!;
    expect(knopf()).toBeNull();
    ansicht();
    expect(knopf().disabled).toBe(false);
    knopf().click();
    flushSync();
    expect(tileReload).toHaveBeenCalledWith("standard", 9, 274, 274, 178, 178);
    // Das Menü schließt; erneut geöffnet ist der Punkt gesperrt.
    expect(knopf()).toBeNull();
    ansicht();
    expect(knopf().disabled).toBe(true);
    knopf().click();
    expect(tileReload).toHaveBeenCalledTimes(1);
    fertig([1, 0]);
    await tick();
    await tick();
    flushSync();
    expect(knopf().disabled).toBe(false);
    unmount(c);
  });

  it("Karte ohne eingeschaltete Quelle zeigt „offline“", async () => {
    loadSettings(einstellungen(false));
    const c = mount(AprsView, { target: ziel });
    flushSync();
    await tick();
    expect(ziel.querySelector('[data-testid="aprs-tilestat"]')?.textContent).toContain("offline");
    // Menü ANSICHT → KARTEN zeigt die aktive Karte trotzdem.
    ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-view-menu"]')!.click();
    flushSync();
    ziel.querySelector<HTMLButtonElement>('[data-testid="aprs-view-maps"]')!.click();
    flushSync();
    const opts = [...ziel.querySelectorAll('[data-testid="aprs-view-maps-panel"] [data-map]')].map((o) => o.textContent?.trim());
    expect(opts).toEqual(["●Standard"]);
    unmount(c);
  });

  it("Karte bewegt sich ohne Animation (Start und „Auf Karte“)", async () => {
    loadSettings(einstellungen());
    const setView = (L as unknown as { __map: { setView: ReturnType<typeof vi.fn> } }).__map.setView;
    setView.mockClear();
    const c = mount(AprsView, { target: ziel });
    flushSync();
    expect(setView).toHaveBeenCalledWith([47.8, 13.04], 11, { animate: false });
    applyStations({ stations: [station("OE2XZR-10", 2000, 47.83)], removed: [] });
    flushSync();
    (ziel.querySelector('[data-testid="aprs-row"]') as HTMLElement).click();
    flushSync();
    const aufKarte = [...ziel.querySelectorAll<HTMLButtonElement>('[data-testid="aprs-detail"] button')].find((b) =>
      b.textContent?.includes("Auf Karte"),
    )!;
    aufKarte.click();
    expect(setView).toHaveBeenLastCalledWith([47.83, 13.06], 12, { animate: false });
    unmount(c);
  });

  it("Kachelstand einer anderen Karte wird nicht übernommen", async () => {
    loadSettings(einstellungen());
    vi.mocked(tileStatus).mockResolvedValueOnce({ map: "topo", source: null, pending: 0, offline: true });
    const c = mount(AprsView, { target: ziel });
    flushSync();
    await tick();
    await tick();
    expect(ziel.querySelector('[data-testid="aprs-tilestat"]')?.textContent).not.toContain("offline");
    unmount(c);
  });
});

describe("AprsView: Spurpunkte anklicken und durchgehen", () => {
  let ziel: HTMLElement;
  let c: ReturnType<typeof mount>;
  const jetzt = Date.now();
  const ms = (i: number) => jetzt - (10 - i) * 60_000;
  /** Spur mit vier Punkten, der dritte ist eine verzögerte Bake (vom Spurfilter ausgeblendet). */
  const mitSpur = (key: string, lon = 13): AprsStation => ({
    ...station(key, jetzt, 47.83),
    track: [47.8, 47.81, 47.805, 47.83].map((lat, i) => ({ pos: { lat, lon }, ms: ms(i), ...(i === 2 ? { dup: true } : {}) })),
  });
  const bilder = vi.fn();
  type Kreis = { pos: number[]; opts: { pane?: string; className?: string; radius: number; interactive?: boolean }; layer: ReturnType<typeof L.circleMarker> };
  const kreise = (pane: string): Kreis[] =>
    vi
      .mocked(L.circleMarker)
      .mock.calls.map((a, i) => ({
        pos: a[0] as number[],
        opts: a[1] as Kreis["opts"],
        layer: vi.mocked(L.circleMarker).mock.results[i]!.value as Kreis["layer"],
      }))
      .filter((k) => k.opts.pane === pane);
  /** Der zuletzt angelegte, nicht entfernte Markierungspunkt. */
  const markiert = () => kreise("aprsPick").filter((k) => !vi.mocked(k.layer.remove).mock.calls.length);
  const warte = async () => {
    flushSync();
    await new Promise((r) => setTimeout(r, 0));
    flushSync();
  };
  const taste = async (key: string, ziel2: EventTarget = window) => {
    ziel2.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    await warte();
  };
  const zeilen = () => [...ziel.querySelectorAll<HTMLElement>('[data-testid="aprs-detail-raw"] > div')];

  beforeEach(async () => {
    setLang("de");
    view.set("aprs");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    aprsStations.set(new Map());
    aprsSelected.set(null);
    aprsTrackPick.set(null);
    aprsSideOpen.set(true);
    loadSettings(einstellungen());
    bilder.mockClear();
    Element.prototype.scrollIntoView = bilder;
    vi.mocked(L.circleMarker).mockClear();
    vi.mocked(aprsTrackFrames).mockReset();
    vi.mocked(aprsTrackFrames).mockImplementation((key) => Promise.resolve([0, 1, 2, 3].map((i) => ({ ms: ms(i), raw: `${key}>APRS:frame${i}` }))));
    c = mount(AprsView, { target: ziel });
    onTestFinished(() => void unmount(c));
    applyStations({ stations: [mitSpur("N0CALL-9"), mitSpur("N1ABC-9", 14)], removed: [] });
    await warte();
  });

  const waehle = async (key = "N0CALL-9") => {
    aprsSelected.set(key);
    await warte();
  };

  it("nur die Wegpunkte der gewählten Station sind anklickbar (Klickfläche mindestens 8 px)", async () => {
    expect(kreise("aprsHit")).toHaveLength(0);
    await waehle();
    const hits = kreise("aprsHit");
    expect(hits.map((k) => k.pos[0])).toEqual([47.8, 47.81, 47.83]);
    for (const k of hits) {
      expect(k.opts.interactive).toBe(true);
      expect(k.opts.radius * 2).toBeGreaterThanOrEqual(8);
    }
  });

  it("Klick auf einen Wegpunkt markiert ihn und zeigt seinen Frame", async () => {
    await waehle();
    expect(zeilen()).toHaveLength(0);
    const [, click] = vi.mocked(kreise("aprsHit")[1]!.layer.on).mock.calls[0] as unknown as [string, (e: unknown) => void];
    click({});
    await warte();
    expect(get(aprsTrackPick)).toEqual({ key: "N0CALL-9", ms: ms(1) });
    expect(vi.mocked(L.DomEvent.stopPropagation)).toHaveBeenCalled();
    expect(markiert()).toHaveLength(1);
    expect(markiert()[0]!.pos).toEqual([47.81, 13]);
    expect(markiert()[0]!.opts.className).toBe("aprs-wp-pick");
    expect(vi.mocked(aprsTrackFrames)).toHaveBeenCalledWith("N0CALL-9");
    expect(zeilen().map((z) => z.textContent)).toEqual([3, 2, 1, 0].map((i) => `N0CALL-9>APRS:frame${i}`));
    const an = zeilen().filter((z) => z.getAttribute("aria-current") === "true");
    expect(an.map((z) => z.textContent)).toEqual(["N0CALL-9>APRS:frame1"]);
    expect(an[0]!.classList.contains("pick")).toBe(true);
    expect(bilder).toHaveBeenCalledWith({ block: "nearest" });
  });

  it("Tasten < und > gehen durch die angezeigte Spur und bleiben an den Enden stehen", async () => {
    await waehle();
    const pick = () => get(aprsTrackPick)?.ms;
    await taste("<");
    expect(pick()).toBe(ms(3));
    await taste("<");
    expect(pick()).toBe(ms(1));
    await taste("<");
    expect(pick()).toBe(ms(0));
    await taste("<");
    expect(pick()).toBe(ms(0));
    expect(markiert().map((k) => k.pos[0])).toEqual([47.8]);
    await taste(">");
    expect(pick()).toBe(ms(1));
    await taste(">");
    await taste(">");
    expect(pick()).toBe(ms(3));
  });

  it("> ohne Auswahl beginnt beim neuesten Punkt", async () => {
    await waehle();
    await taste(">");
    expect(get(aprsTrackPick)?.ms).toBe(ms(3));
  });

  it("ohne gewählte Station und im Eingabefeld wirken die Tasten nicht", async () => {
    await taste("<");
    expect(get(aprsTrackPick)).toBeNull();
    await waehle();
    await taste("<", ziel.querySelector('input[type="search"]')!);
    expect(get(aprsTrackPick)).toBeNull();
  });

  it("Escape und ein Wechsel der Station leeren die Auswahl; dann wieder die Rohframes", async () => {
    await waehle();
    await taste("<");
    await taste("Escape");
    expect(get(aprsTrackPick)).toBeNull();
    expect(markiert()).toHaveLength(0);
    expect(zeilen()).toHaveLength(0);
    expect(ziel.querySelector(".raw")!.textContent).toContain("N0CALL-9>APNU19");
    await taste("<");
    await waehle("N1ABC-9");
    expect(get(aprsTrackPick)).toBeNull();
    expect(markiert()).toHaveLength(0);
  });

  it("Auswahl endet, wenn der Punkt aus der Spur fällt", async () => {
    await waehle();
    await taste("<");
    await taste("<");
    const s = mitSpur("N0CALL-9");
    applyStations({ stations: [{ ...s, track: s.track.slice(2) }], removed: [] });
    await warte();
    expect(get(aprsTrackPick)).toBeNull();
  });

  it("von außen: ein Punkt vor dem Zeitfenster bleibt markiert; < bleibt, > zum ältesten gezeigten", async () => {
    // Vorgabe: 390 min sichtbar; der erste Punkt ist älter.
    const s = mitSpur("N0CALL-9");
    const alt = { pos: { lat: 47.7, lon: 13 }, ms: jetzt - 500 * 60_000 };
    applyStations({ stations: [{ ...s, track: [alt, ...s.track] }], removed: [] });
    await warte();
    aprsTrackPick.set({ key: "N0CALL-9", ms: alt.ms });
    await warte();
    expect(get(aprsSelected)).toBe("N0CALL-9");
    expect(get(aprsTrackPick)?.ms).toBe(alt.ms);
    expect(markiert().map((k) => k.pos)).toEqual([[47.7, 13]]);
    await taste("<");
    expect(get(aprsTrackPick)?.ms).toBe(alt.ms);
    await taste(">");
    expect(get(aprsTrackPick)?.ms).toBe(ms(0));
    // Der Punkt verschwindet aus der Spur: Auswahl endet.
    aprsTrackPick.set({ key: "N0CALL-9", ms: alt.ms });
    await warte();
    applyStations({ stations: [s], removed: [] });
    await warte();
    expect(get(aprsTrackPick)).toBeNull();
    expect(markiert()).toHaveLength(0);
  });

  it("von einem ausgeblendeten Punkt gehen < und > zum nächsten gezeigten", async () => {
    await waehle();
    for (const [key, ziel3] of [["<", ms(1)], [">", ms(3)]] as const) {
      aprsTrackPick.set({ key: "N0CALL-9", ms: ms(2) });
      await warte();
      expect(get(aprsTrackPick)?.ms).toBe(ms(2));
      expect(markiert().map((k) => k.pos[0])).toEqual([47.805]);
      await taste(key);
      expect(get(aprsTrackPick)?.ms).toBe(ziel3);
    }
  });

  it("neu geholte Frames rollen die gewählte Zeile wieder ins Bild", async () => {
    await waehle();
    await taste("<");
    bilder.mockClear();
    const s = mitSpur("N0CALL-9");
    applyStations({ stations: [{ ...s, last_ms: s.last_ms + 1000 }], removed: [] });
    await warte();
    expect(bilder).toHaveBeenCalledWith({ block: "nearest" });
  });

  it("Fehler beim Holen der Frames: die Rohframes bleiben stehen", async () => {
    vi.mocked(aprsTrackFrames).mockRejectedValue("kaputt");
    await waehle();
    await taste("<");
    expect(zeilen()).toHaveLength(0);
    expect(ziel.querySelector(".raw")!.textContent).toContain("N0CALL-9>APNU19");
  });

  it("von außen gesetzt: wählt die Station, öffnet die Seitenleiste und zentriert auf den Punkt", async () => {
    aprsSideOpen.set(false);
    await waehle("N0CALL-9");
    const mapObj = (L as unknown as { __map: Record<string, ReturnType<typeof vi.fn>> }).__map;
    mapObj.setView!.mockClear();
    aprsTrackPick.set({ key: "N1ABC-9", ms: ms(1) });
    await warte();
    expect(get(aprsSelected)).toBe("N1ABC-9");
    expect(get(aprsSideOpen)).toBe(true);
    expect(get(aprsTrackPick)).toEqual({ key: "N1ABC-9", ms: ms(1) });
    expect(mapObj.setView!.mock.calls.map((a) => a[0])).toEqual([[47.81, 14]]);
    expect(markiert().map((k) => k.pos)).toEqual([[47.81, 14]]);
    // Schritte mit den Tasten zentrieren nicht.
    mapObj.setView!.mockClear();
    await taste("<");
    expect(mapObj.setView).not.toHaveBeenCalled();
  });

  it("von außen gesetzt bei schon gewählter Station: öffnet die geschlossene Seitenleiste", async () => {
    await waehle("N1ABC-9");
    aprsSideOpen.set(false);
    await warte();
    aprsTrackPick.set({ key: "N1ABC-9", ms: ms(1) });
    await warte();
    expect(get(aprsSideOpen)).toBe(true);
  });

  it("von außen vor dem Öffnen der Karte gesetzt: wirkt beim Öffnen", async () => {
    unmount(c);
    aprsTrackPick.set({ key: "N1ABC-9", ms: ms(1) });
    c = mount(AprsView, { target: ziel });
    await warte();
    expect(get(aprsSelected)).toBe("N1ABC-9");
    expect(markiert().map((k) => k.pos)).toEqual([[47.81, 14]]);
  });

  it("Kürzelliste nennt < und >", async () => {
    await taste("?");
    expect(ziel.querySelector('[data-testid="aprs-keys"]')!.textContent).toContain("< >");
  });
});
