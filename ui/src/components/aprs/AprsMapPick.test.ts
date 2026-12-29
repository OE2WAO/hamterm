import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { get } from "svelte/store";

// „Auf Karte wählen“: nächster Klick in die Karte übernimmt die Position.
type Click = (e: { latlng: { lat: number; lng: number } }) => void;
const k = vi.hoisted(() => ({ handlers: {} as Record<string, Click> }));

vi.mock("leaflet", () => {
  const layer = () => {
    const l: Record<string, unknown> = {};
    for (const f of ["addTo", "off", "on", "setLatLng", "setIcon", "remove", "redraw"]) l[f] = vi.fn(() => l);
    return l;
  };
  const mapObj: Record<string, unknown> = {
    getZoom: vi.fn(() => 9),
    getCenter: vi.fn(() => ({ lat: 47.8, lng: 13.04 })),
    attributionControl: { setPrefix: vi.fn() },
  };
  for (const f of ["setView", "off", "remove", "invalidateSize"]) mapObj[f] = vi.fn(() => mapObj);
  mapObj.createPane = vi.fn(() => ({ style: {} }));
  mapObj.getBounds = vi.fn(() => ({ getNorth: () => 90, getSouth: () => -90, getWest: () => -180, getEast: () => 180 }));
  mapObj.on = vi.fn((name: string, h: Click) => {
    k.handlers[name] = h;
    return mapObj;
  });
  const L = { map: vi.fn(() => mapObj), tileLayer: vi.fn(() => layer()), marker: vi.fn(() => layer()), polyline: vi.fn(() => layer()), divIcon: vi.fn() };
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
  aprsElevation: vi.fn(() => Promise.resolve(null)),
  saveSettings: vi.fn(() => Promise.resolve()),
}));

import AprsMap from "./AprsMap.svelte";
import { saveSettings, type Settings } from "../../lib/api";
import { aprsDefaults, aprsPickPosition } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { newObjectDraft, objectDraft } from "../../lib/aprsObjects";
import { loadSettings, settingsPanel, view } from "../../lib/stores";

const einstellungen = {
  ui: { theme: "dark", lang: "de", date_format: "de" },
  ports: [],
  aprs: aprsDefaults(),
  map: { maps: [], active: "", cache_max_mb: 0, refresh_days: 0 },
} as unknown as Settings;

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("AprsMap: Position wählen", () => {
  let c: ReturnType<typeof mount> | null = null;
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    k.handlers = {};
    vi.mocked(saveSettings).mockClear();
    vi.mocked(saveSettings).mockImplementation(() => Promise.resolve());
    loadSettings(einstellungen);
    view.set("aprs");
    settingsPanel.set("station");
    c = mount(AprsMap, {
      target: document.body.appendChild(document.createElement("div")),
      props: { stations: [], selected: null, own: null, onpick: () => {}, onclear: () => {} },
    });
    flushSync();
  });
  afterEach(() => {
    if (c) unmount(c);
    aprsPickPosition.set(false);
  });

  it("ohne Wählmodus ändert ein Klick nichts", async () => {
    k.handlers.click!({ latlng: { lat: 47.1, lng: 13.1 } });
    await flush();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("Klick übernimmt die Position (5 Stellen) und kehrt zu OPTIONEN → APRS zurück", async () => {
    aprsPickPosition.set(true);
    flushSync();
    expect(document.querySelector("[data-testid='aprs-pick-hint']")).not.toBeNull();
    k.handlers.click!({ latlng: { lat: 47.801712345, lng: 13.044834567 } });
    await flush();
    const s = vi.mocked(saveSettings).mock.calls.at(-1)![0] as Settings;
    expect(s.aprs?.lat).toBe(47.80171);
    expect(s.aprs?.lon).toBe(13.04483);
    expect(get(aprsPickPosition)).toBe(false);
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("aprs");
  });

  it("Objektformular offen: Klick setzt die Position des Objekts, nicht die eigene", async () => {
    unmount(c!);
    objectDraft.set(newObjectDraft("rf"));
    c = mount(AprsMap, {
      target: document.body,
      props: { stations: [], selected: null, own: null, onpick: () => {}, onclear: () => {}, placing: true },
    });
    flushSync();
    expect(document.querySelector("[data-testid='aprs-place-hint']")).not.toBeNull();
    // Eine Weltkopie weiter östlich.
    k.handlers.click!({ latlng: { lat: 47.801712345, lng: 373.044834567 } });
    await flush();
    expect(get(objectDraft)!.content.pos).toEqual({ lat: 47.80171, lon: 13.04483 });
    expect(saveSettings).not.toHaveBeenCalled();
    objectDraft.set(null);
  });

  it("Speichern scheitert: bleibt auf der Karte und zeigt den Fehler", async () => {
    vi.mocked(saveSettings).mockImplementationOnce(() => Promise.reject("Platte voll"));
    aprsPickPosition.set(true);
    flushSync();
    k.handlers.click!({ latlng: { lat: 47.1, lng: 13.1 } });
    await flush();
    await flush();
    flushSync();
    expect(get(view)).toBe("aprs");
    expect(get(settingsPanel)).toBe("station");
    expect(get(aprsPickPosition)).toBe(true);
    expect(document.querySelector("[data-testid='aprs-pick-hint']")?.textContent).toContain("Platte voll");
  });

  it("Verlassen von APRS beendet den Wählmodus", () => {
    aprsPickPosition.set(true);
    flushSync();
    view.set("terminal");
    flushSync();
    expect(get(aprsPickPosition)).toBe(false);
  });

  it("Abbau der Karte beendet den Wählmodus", () => {
    aprsPickPosition.set(true);
    flushSync();
    unmount(c!);
    c = null;
    expect(get(aprsPickPosition)).toBe(false);
  });

  it("Esc bricht ab", async () => {
    aprsPickPosition.set(true);
    flushSync();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    flushSync();
    expect(get(aprsPickPosition)).toBe(false);
    expect(document.querySelector("[data-testid='aprs-pick-hint']")).toBeNull();
    expect(saveSettings).not.toHaveBeenCalled();
  });
});
