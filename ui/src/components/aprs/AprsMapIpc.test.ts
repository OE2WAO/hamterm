import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";

// Rückfall „Kacheln über IPC“: Leaflet-Ebene nachgebildet, `createTile` und `tileunload` direkt aufgerufen.
type Handler = (e: { tile: HTMLImageElement }) => void;
const ipc = vi.hoisted(() => ({
  proto: null as null | { createTile: (c: unknown, done: (e?: Error, el?: HTMLElement) => void) => HTMLElement },
  handlers: {} as Record<string, (e: { tile: HTMLImageElement }) => void>,
}));

vi.mock("leaflet", () => {
  const layer = () => {
    const l: Record<string, unknown> = {};
    for (const f of ["addTo", "off", "setLatLng", "setIcon", "remove", "redraw"]) l[f] = vi.fn(() => l);
    l.on = vi.fn((name: string, h: Handler) => {
      ipc.handlers[name] = h;
      return l;
    });
    return l;
  };
  const mapObj: Record<string, unknown> = {
    getZoom: vi.fn(() => 9),
    getCenter: vi.fn(() => ({ lat: 47.8, lng: 13.04 })),
    attributionControl: { setPrefix: vi.fn() },
  };
  for (const f of ["setView", "on", "off", "remove", "invalidateSize"]) mapObj[f] = vi.fn(() => mapObj);
  mapObj.createPane = vi.fn(() => ({ style: {} }));
  mapObj.getBounds = vi.fn(() => ({ getNorth: () => 90, getSouth: () => -90, getWest: () => -180, getEast: () => 180 }));
  const TileLayer = {
    extend: vi.fn((proto: NonNullable<typeof ipc.proto>) => {
      ipc.proto = proto;
      return function () {
        return layer();
      };
    }),
  };
  const L = { map: vi.fn(() => mapObj), tileLayer: vi.fn(() => layer()), marker: vi.fn(() => layer()), polyline: vi.fn(() => layer()), divIcon: vi.fn(), TileLayer };
  return { default: L, ...L };
});

vi.mock("../../lib/keepTiles", async () => {
  const L = (await import("leaflet")).default as unknown as { tileLayer: (u: string, o: unknown) => unknown };
  return { keepTileLayer: (u: string, o: unknown) => L.tileLayer(u, o), keepLevels: <T>(B: T) => B };
});

vi.mock("../../lib/api", () => ({
  tileUrl: () => "",
  tileViaIpc: true,
  tileReload: vi.fn(),
  tileStatus: vi.fn(() => new Promise(() => {})),
  tileGet: vi.fn(),
  aprsElevation: vi.fn(() => Promise.resolve(null)),
  saveSettings: vi.fn(() => Promise.resolve()),
}));

import AprsMap from "./AprsMap.svelte";
import { tileGet, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { loadSettings } from "../../lib/stores";

const einstellungen = {
  ui: { theme: "dark", lang: "de", date_format: "de" },
  ports: [],
  map: {
    maps: [{ id: "standard", name: "Standard", ext: "png", max_zoom: 18, attribution: "", sources: [{ url: "x", enabled: true }] }],
    active: "standard",
    cache_max_mb: 0,
    refresh_days: 0,
  },
} as unknown as Settings;

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("AprsMap über IPC", () => {
  let create: ReturnType<typeof vi.fn>;
  let revoke: ReturnType<typeof vi.fn>;
  let c: ReturnType<typeof mount> | null = null;
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    ipc.proto = null;
    ipc.handlers = {};
    let n = 0;
    create = vi.fn(() => `blob:t${++n}`);
    revoke = vi.fn();
    vi.stubGlobal("URL", Object.assign(Object.create(URL), { createObjectURL: create, revokeObjectURL: revoke }));
    loadSettings(einstellungen);
    c = mount(AprsMap, {
      target: document.body.appendChild(document.createElement("div")),
      props: { stations: [], selected: null, own: null, onpick: () => {}, onclear: () => {} },
    });
    flushSync();
  });
  afterEach(() => {
    if (c) unmount(c);
    vi.unstubAllGlobals();
  });

  it("gibt die Blob-URL nach dem Laden, bei Fehlern und beim Entladen frei", async () => {
    expect(ipc.proto).not.toBeNull();
    vi.mocked(tileGet).mockResolvedValue(new ArrayBuffer(4));
    const done = vi.fn();
    // Geladen: URL nach onload frei.
    const a = ipc.proto!.createTile({ z: 9, x: 274, y: 178 }, done) as HTMLImageElement;
    await flush();
    expect(tileGet).toHaveBeenCalledWith("standard", 9, 274, 178);
    expect(create).toHaveBeenCalledTimes(1);
    a.onload?.(new Event("load"));
    expect(revoke).toHaveBeenCalledWith("blob:t1");
    expect(done).toHaveBeenCalledWith(undefined, a);
    // Fehler beim Dekodieren: ebenfalls frei.
    const b = ipc.proto!.createTile({ z: 9, x: 275, y: 178 }, done) as HTMLImageElement;
    await flush();
    b.onerror?.(new Event("error"));
    expect(revoke).toHaveBeenCalledWith("blob:t2");
    // Entladen vor onload: Leaflet hat `src` schon geleert, die URL wird trotzdem frei.
    const d = ipc.proto!.createTile({ z: 9, x: 276, y: 178 }, done) as HTMLImageElement;
    await flush();
    d.src = "data:image/gif;base64,";
    ipc.handlers.tileunload!({ tile: d });
    expect(revoke).toHaveBeenCalledWith("blob:t3");
    expect(revoke).toHaveBeenCalledTimes(3);
  });

  it("legt für eine schon entladene Kachel keine URL an", async () => {
    let liefern: (b: ArrayBuffer) => void = () => {};
    vi.mocked(tileGet).mockImplementation(() => new Promise((r) => (liefern = r)));
    const done = vi.fn();
    const img = ipc.proto!.createTile({ z: 9, x: 1, y: 1 }, done) as HTMLImageElement;
    ipc.handlers.tileunload!({ tile: img });
    liefern(new ArrayBuffer(4));
    await flush();
    expect(create).not.toHaveBeenCalled();
    expect(revoke).not.toHaveBeenCalled();
    expect(done).not.toHaveBeenCalled();
  });
});
