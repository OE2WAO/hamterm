import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  tileCheck: vi.fn(() => Promise.resolve(84)),
  tileUsage: vi.fn(() => Promise.resolve(312 * 1024 * 1024)),
  tileClear: vi.fn(() => Promise.resolve()),
  tileOpenFolder: vi.fn(() => Promise.resolve()),
  mapFolders: vi.fn(() => Promise.resolve({ tiles: "C:\\Daten\\tiles", srtm: "C:\\Daten\\srtm", srtm_files: 2 })),
  srtmOpenFolder: vi.fn(() => Promise.resolve()),
}));

import MapPanel from "./MapPanel.svelte";
import { saveSettings, srtmOpenFolder, tileCheck, tileClear, tileUsage, type MapSettings, type Settings } from "../../lib/api";
import { defaultMaps } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { loadSettings } from "../../lib/stores";

const basis = (map?: Partial<MapSettings>): Settings =>
  ({
    station: { auto_ssid: true, send_sid: true, default_profile: 1 },
    calls: [],
    ports: [],
    ui: { theme: "system", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "auto" },
    map: { maps: defaultMaps(), active: "standard", cache_max_mb: 1024, refresh_days: 30, ...map },
  }) as unknown as Settings;

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}
function aendern(el: HTMLInputElement | HTMLSelectElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}
const q = <T extends Element = HTMLButtonElement>(sel: string) => document.querySelector(sel) as T;
const gespeichert = () => (vi.mocked(saveSettings).mock.calls.at(-1)![0] as Settings).map!;

describe("MapPanel", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | null = null;
  const einhaengen = () => (app = mount(MapPanel, { target: ziel }));
  beforeEach(() => {
    if (app) unmount(app);
    app = null;
    setLang("de");
    for (const f of [saveSettings, tileCheck, tileClear, tileUsage]) vi.mocked(f).mockClear();
    vi.mocked(saveSettings).mockImplementation(() => Promise.resolve());
    vi.mocked(tileCheck).mockImplementation(() => Promise.resolve(84));
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("zeigt die Ordner der Kachelablage und der Höhendaten mit Zahl der .hgt-Dateien", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("[data-testid='map-tiles-path']").textContent).toBe("C:\\Daten\\tiles");
    expect(q("[data-testid='map-srtm-path']").textContent).toBe("C:\\Daten\\srtm");
    expect(q("[data-testid='map-srtm-files']").textContent).toContain("2");
    q("#srtm-open").click();
    await warten();
    expect(srtmOpenFolder).toHaveBeenCalledTimes(1);
  });

  it("Quelle ausschalten speichert enabled = false", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q<HTMLInputElement>("[data-src-switch='standard:1']").click();
    await warten();
    const m = gespeichert().maps[0];
    expect(m.sources[1].enabled).toBe(false);
    expect(m.sources[0].enabled).toBe(true);
  });

  it("Reihenfolge tauschen", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("[data-src-down='standard:0']").click();
    await warten();
    expect(gespeichert().maps[0].sources.map((s) => s.url)).toEqual([
      "https://tile.openstreetmap.org/{z}/{x}/{y}.png",
      "http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png",
    ]);
    q("[data-src-up='standard:1']").click();
    await warten();
    expect(gespeichert().maps[0].sources[0].url).toBe("http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png");
  });

  it("„Prüfen“ zeigt die Zeit, sonst den Fehler", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("[data-src-check='standard:0']").click();
    await warten();
    expect(tileCheck).toHaveBeenCalledWith("http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png");
    expect(q("[data-src-result='standard:0']").textContent).toContain("84 ms");
    vi.mocked(tileCheck).mockImplementation(() => Promise.reject("Zeitüberschreitung"));
    q("[data-src-check='topo:0']").click();
    await warten();
    expect(q("[data-src-result='topo:0']").textContent).toContain("Zeitüberschreitung");
  });

  it("„Vorgaben wiederherstellen“ setzt drei Karten", async () => {
    loadSettings(basis({ maps: [{ id: "eigen", name: "Eigen", ext: "png", max_zoom: 12, attribution: "", sources: [] }], active: "eigen" }));
    einhaengen();
    await warten();
    q("#map-defaults").click();
    await warten();
    q("[data-testid='map-confirm-ok']").click();
    await warten();
    const m = gespeichert();
    expect(m.maps.map((x) => x.id)).toEqual(["standard", "topo", "sat"]);
    expect(m.maps).toEqual(defaultMaps());
    expect(m.active).toBe("standard");
  });

  it("Bearbeiten, Quelle hinzufügen und neue Karte", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("[data-edit-map='topo']").click();
    await warten();
    aendern(q<HTMLInputElement>("#map-name-topo"), "Gelände");
    await warten();
    expect(gespeichert().maps[1].name).toBe("Gelände");
    aendern(q<HTMLInputElement>("#map-zoom-topo"), "15");
    await warten();
    expect(gespeichert().maps[1].max_zoom).toBe(15);
    aendern(q<HTMLInputElement>("#map-newsrc-topo"), "https://example.org/{z}/{x}/{y}.png");
    await warten();
    expect(gespeichert().maps[1].sources.at(-1)).toEqual({ url: "https://example.org/{z}/{x}/{y}.png", enabled: true });
    q("#map-new").click();
    await warten();
    expect(gespeichert().maps.length).toBe(4);
    expect(gespeichert().maps[3].id).toMatch(/^map-\d+$/);
  });

  it("Ablage: Belegung, Grenze, Erneuern und Leeren mit Rückfrage in der App", async () => {
    const confirmSpy = vi.spyOn(window, "confirm");
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("[data-testid='map-usage']").textContent).toContain("312");
    aendern(q<HTMLSelectElement>("#map-limit"), "0");
    await warten();
    expect(gespeichert().cache_max_mb).toBe(0);
    aendern(q<HTMLSelectElement>("#map-refresh"), "7");
    await warten();
    expect(gespeichert().refresh_days).toBe(7);
    q("#map-clear").click();
    await warten();
    expect(tileClear).not.toHaveBeenCalled();
    q("[data-testid='map-confirm-ok']").click();
    await warten();
    expect(tileClear).toHaveBeenCalledWith(null);
    expect(confirmSpy).not.toHaveBeenCalled();
    confirmSpy.mockRestore();
  });
});
