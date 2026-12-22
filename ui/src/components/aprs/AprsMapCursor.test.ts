import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";

// Kartenleiste unten (Zoomstufe, Mauszeiger mit Höhe) und Zoomfenster mit der rechten Maustaste.
type Handler = (e?: unknown) => void;
const k = vi.hoisted(() => ({
  handlers: {} as Record<string, Handler>,
  zoom: 9,
  host: null as HTMLElement | null,
  fitBounds: null as unknown as ReturnType<typeof import("vitest").vi.fn>,
  tileLayer: null as unknown as ReturnType<typeof import("vitest").vi.fn>,
}));

vi.mock("leaflet", () => {
  const layer = () => {
    const l: Record<string, unknown> = {};
    for (const f of ["addTo", "off", "on", "setLatLng", "setIcon", "remove", "redraw"]) l[f] = vi.fn(() => l);
    return l;
  };
  const mapObj: Record<string, unknown> = {
    getZoom: vi.fn(() => k.zoom),
    getCenter: vi.fn(() => ({ lat: 47.8, lng: 13.04 })),
    getSize: vi.fn(() => ({ x: 800, y: 600 })),
    mouseEventToContainerPoint: vi.fn((e: MouseEvent) => ({ x: e.clientX, y: e.clientY })),
    containerPointToLatLng: vi.fn(([x, y]: [number, number]) => ({ lat: 48 - y / 1000, lng: 13 + x / 1000 })),
    attributionControl: { setPrefix: vi.fn() },
  };
  for (const f of ["setView", "off", "remove", "invalidateSize"]) mapObj[f] = vi.fn(() => mapObj);
  mapObj.createPane = vi.fn(() => ({ style: {} }));
  mapObj.getBounds = vi.fn(() => ({ getNorth: () => 90, getSouth: () => -90, getWest: () => -180, getEast: () => 180 }));
  k.fitBounds = vi.fn(() => mapObj);
  mapObj.fitBounds = k.fitBounds;
  mapObj.on = vi.fn((name: string, h: Handler) => {
    k.handlers[name] = h;
    return mapObj;
  });
  k.tileLayer = vi.fn(() => layer());
  const L = {
    map: vi.fn((el: HTMLElement) => {
      k.host = el;
      return mapObj;
    }),
    tileLayer: k.tileLayer,
    marker: vi.fn(() => Object.assign(layer(), { getElement: () => null })),
    polyline: vi.fn(() => layer()),
    divIcon: vi.fn(),
    latLngBounds: vi.fn((a: unknown, b: unknown) => ({ a, b })),
    Util: { wrapNum: (v: number) => v },
  };
  return { default: L, ...L };
});

vi.mock("../../lib/keepTiles", async () => {
  const L = (await import("leaflet")).default as unknown as { tileLayer: (u: string, o: unknown) => unknown };
  return { keepTileLayer: (u: string, o: unknown) => L.tileLayer(u, o), keepLevels: <T>(B: T) => B };
});

vi.mock("../../lib/api", () => ({
  tileUrl: () => "",
  tileViaIpc: false,
  tileReload: vi.fn(),
  tileStatus: vi.fn(() => new Promise(() => {})),
  tileGet: vi.fn(),
  aprsElevation: vi.fn(() => Promise.resolve(432.4)),
  saveSettings: vi.fn(() => Promise.resolve()),
}));

import AprsMap from "./AprsMap.svelte";
import { aprsElevation, type AprsStation, type Settings } from "../../lib/api";
import { aprsDefaults, defaultMaps } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { loadSettings, view } from "../../lib/stores";

const einstellungen = {
  ui: { theme: "dark", lang: "de", date_format: "de" },
  ports: [],
  aprs: aprsDefaults(),
  map: { maps: defaultMaps(), active: "standard", cache_max_mb: 0, refresh_days: 0 },
} as unknown as Settings;

const flush = () => new Promise((r) => setTimeout(r, 0));
const stat = () => document.querySelector('[data-testid="aprs-tilestat"]')?.textContent ?? "";
const maus = (type: string, x: number, y: number, button = 2) =>
  new MouseEvent(type, { clientX: x, clientY: y, button, bubbles: true, cancelable: true });

describe("AprsMap: Kartenleiste und Zoomfenster", () => {
  let c: ReturnType<typeof mount> | null = null;
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    k.handlers = {};
    k.zoom = 9;
    vi.mocked(aprsElevation).mockClear();
    k.fitBounds.mockClear();
    k.tileLayer.mockClear();
    loadSettings(einstellungen);
    view.set("aprs");
    c = mount(AprsMap, {
      target: document.body.appendChild(document.createElement("div")),
      props: { stations: [], selected: null, own: null, onpick: () => {}, onclear: () => {} },
    });
    flushSync();
  });
  afterEach(() => {
    if (c) unmount(c);
  });

  it("nicht weiter hineinzoomen als die höchste Stufe der Karte", () => {
    expect(k.tileLayer).toHaveBeenCalledWith("", expect.objectContaining({ maxNativeZoom: 19, maxZoom: 19 }));
  });

  it("zeigt die Zoomstufe und folgt ihr", () => {
    expect(stat()).toContain("Zoom 9");
    k.zoom = 14;
    k.handlers.zoomend!();
    flushSync();
    expect(stat()).toContain("Zoom 14");
  });

  it("zeigt Position und Höhe unter dem Mauszeiger, beim Verlassen nichts mehr", async () => {
    k.handlers.mousemove!({ latlng: { lat: 47.80345, lng: 13.04322 } });
    await flush();
    flushSync();
    expect(aprsElevation).toHaveBeenCalledWith(47.80345, 13.04322);
    expect(document.querySelector('[data-testid="aprs-cursor"]')?.textContent).toBe("47°48.207 N 13°02.593 O · JN67MT · 432 m");
    k.handlers.mouseout!();
    flushSync();
    expect(document.querySelector('[data-testid="aprs-cursor"]')).toBeNull();
  });

  it("gewählte Station: Entfernung und Richtung von ihr zum Mauszeiger", () => {
    const dist = () => document.querySelector('[data-testid="aprs-cursor-dist"]')?.textContent ?? null;
    k.handlers.mousemove!({ latlng: { lat: 47.9, lng: 13 } });
    flushSync();
    expect(dist()).toBeNull();
    unmount(c!);
    const st = { key: "OE2ABC-9", name: "OE2ABC-9", kind: { type: "Station" }, symbol: null, pos: { lat: 47.8, lon: 13 }, pos_implausible: false, track: [], last_ms: Date.now(), weather: null };
    c = mount(AprsMap, {
      target: document.body.appendChild(document.createElement("div")),
      props: { stations: [st as unknown as AprsStation], selected: "OE2ABC-9", own: null, onpick: () => {}, onclear: () => {} },
    });
    flushSync();
    k.handlers.mousemove!({ latlng: { lat: 47.9, lng: 13 } });
    flushSync();
    expect(dist()).toBe("OE2ABC-9 → 11,1 km · 0°");
    k.handlers.mousemove!({ latlng: { lat: 47.795, lng: 13 } });
    flushSync();
    expect(dist()).toBe("OE2ABC-9 → 556 m · 180°");
    k.handlers.mouseout!();
    flushSync();
    expect(dist()).toBeNull();
  });

  it("ohne Höhendaten nur die Position", async () => {
    vi.mocked(aprsElevation).mockImplementationOnce(() => Promise.resolve(null));
    k.handlers.mousemove!({ latlng: { lat: 47.5, lng: 13.5 } });
    await flush();
    flushSync();
    expect(document.querySelector('[data-testid="aprs-cursor"]')?.textContent).toBe("47°30.000 N 13°30.000 O · JN67SM");
  });

  it("Leiste folgt den Einheiten: Dezimalgrad, Fuß, Locator; keine Kachelangabe mehr", async () => {
    loadSettings({ ...einstellungen, ui: { ...einstellungen.ui, coord_format: "dd", dist_unit: "imperial" } } as Settings);
    flushSync();
    k.handlers.mousemove!({ latlng: { lat: 47.8, lng: 13.04 } });
    await flush();
    flushSync();
    expect(document.querySelector('[data-testid="aprs-cursor"]')?.textContent).toBe("47.80000 13.04000 · JN67MT · 1419 ft");
    expect(stat()).not.toContain("Kacheln");
    loadSettings({ ...einstellungen, ui: { ...einstellungen.ui, coord_format: "loc" } } as Settings);
    flushSync();
    expect(document.querySelector('[data-testid="aprs-cursor"]')?.textContent).toBe("JN67MT · 432 m");
  });

  it("rechte Maustaste: Fenster aufziehen, beim Loslassen hineinzoomen", () => {
    const host = k.host!;
    const menu = maus("contextmenu", 100, 100);
    host.dispatchEvent(menu);
    expect(menu.defaultPrevented).toBe(true);
    host.dispatchEvent(maus("mousedown", 100, 100));
    window.dispatchEvent(maus("mousemove", 300, 250));
    flushSync();
    const box = document.querySelector<HTMLElement>('[data-testid="aprs-zoombox"]')!;
    expect([box.style.left, box.style.top, box.style.width, box.style.height]).toEqual(["100px", "100px", "200px", "150px"]);
    window.dispatchEvent(maus("mouseup", 300, 250));
    flushSync();
    expect(document.querySelector('[data-testid="aprs-zoombox"]')).toBeNull();
    expect(k.fitBounds).toHaveBeenCalledWith(
      { a: { lat: 47.9, lng: 13.1 }, b: { lat: 47.75, lng: 13.3 } },
      { animate: false },
    );
  });

  it("winziges Fenster, linke Maustaste oder Esc zoomen nicht", () => {
    const host = k.host!;
    host.dispatchEvent(maus("mousedown", 100, 100));
    window.dispatchEvent(maus("mousemove", 104, 103));
    window.dispatchEvent(maus("mouseup", 104, 103));
    host.dispatchEvent(maus("mousedown", 100, 100, 0));
    window.dispatchEvent(maus("mousemove", 400, 400, 0));
    window.dispatchEvent(maus("mouseup", 400, 400, 0));
    host.dispatchEvent(maus("mousedown", 100, 100));
    window.dispatchEvent(maus("mousemove", 400, 400));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    window.dispatchEvent(maus("mouseup", 400, 400));
    flushSync();
    expect(k.fitBounds).not.toHaveBeenCalled();
    expect(document.querySelector('[data-testid="aprs-zoombox"]')).toBeNull();
  });
});
