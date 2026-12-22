import { beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";

vi.mock("./api", () => ({ stationInfo: vi.fn() }));

import { stationInfo } from "./api";
import { cacheSize, clearStationCache, infoFor, invalidate } from "./stationCache";
import { logTick } from "./stores";

const info = (name: string) =>
  ({ station: { call: "OE2XZR", name }, stats: { last_ms: null, count: 0 }, distance_km: null, bearing_deg: null, compass: null }) as never;

const warten = () => new Promise((r) => setTimeout(r, 0));

describe("stationCache", () => {
  beforeEach(() => {
    clearStationCache();
    vi.mocked(stationInfo).mockReset();
  });

  it("Leeren hält ein ausstehendes Nachladen an (kein Übergreifen auf den nächsten Test)", () => {
    vi.useFakeTimers();
    try {
      vi.mocked(stationInfo).mockResolvedValue(info("A"));
      const ab = infoFor("OE2XZR").subscribe(() => {});
      logTick.update((n) => n + 1);
      clearStationCache();
      ab();
      // „Nächster Test“: neuer Eintrag, einmal geladen – kein Nachladen vom alten Timer.
      vi.mocked(stationInfo).mockClear();
      const ab2 = infoFor("OE5DXL").subscribe(() => {});
      vi.advanceTimersByTime(5000);
      expect(stationInfo).toHaveBeenCalledTimes(1);
      ab2();
    } finally {
      vi.useRealTimers();
    }
  });

  it("lädt einmal je Rufzeichen und speichert zwischen", async () => {
    vi.mocked(stationInfo).mockResolvedValue(info("A"));
    const s = infoFor("oe2xzr-8");
    infoFor("OE2XZR-8");
    await warten();
    expect(stationInfo).toHaveBeenCalledTimes(1);
    expect(stationInfo).toHaveBeenCalledWith("OE2XZR-8");
    expect(get(s)?.station?.name).toBe("A");
  });

  it("invalidate lädt neu, einzeln und für alle", async () => {
    vi.mocked(stationInfo).mockResolvedValue(info("A"));
    const s = infoFor("OE2XZR");
    s.subscribe(() => {});
    await warten();
    vi.mocked(stationInfo).mockResolvedValue(info("B"));
    invalidate("oe2xzr");
    await warten();
    expect(get(s)?.station?.name).toBe("B");
    vi.mocked(stationInfo).mockResolvedValue(info("C"));
    invalidate();
    await warten();
    expect(get(s)?.station?.name).toBe("C");
  });

  it("logTick (Verbindungsende) lädt neu", async () => {
    vi.mocked(stationInfo).mockResolvedValue(info("A"));
    const s = infoFor("OE2XZR");
    s.subscribe(() => {});
    await warten();
    vi.mocked(stationInfo).mockResolvedValue(info("D"));
    logTick.update((n) => n + 1);
    await warten();
    expect(get(s)?.station?.name).toBe("D");
  });

  it("lädt angezeigte Einträge ~1 s nach logTick noch einmal (Protokoll schreibt verzögert)", async () => {
    vi.useFakeTimers();
    try {
      vi.mocked(stationInfo).mockResolvedValue(info("A"));
      const s = infoFor("OE2XZR");
      const un = s.subscribe(() => {});
      await vi.advanceTimersByTimeAsync(0);
      logTick.update((n) => n + 1);
      await vi.advanceTimersByTimeAsync(0);
      expect(stationInfo).toHaveBeenCalledTimes(2);
      vi.mocked(stationInfo).mockResolvedValue(info("E"));
      await vi.advanceTimersByTimeAsync(999);
      expect(stationInfo).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(1);
      expect(stationInfo).toHaveBeenCalledTimes(3);
      expect(get(s)?.station?.name).toBe("E");
      // Nicht mehr angezeigt: keine weitere Abfrage, Eintrag vergessen.
      un();
      logTick.update((n) => n + 1);
      await vi.advanceTimersByTimeAsync(1000);
      expect(stationInfo).toHaveBeenCalledTimes(3);
      expect(cacheSize()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("ohne Datenbank bleibt der Wert leer, ohne Fehler", async () => {
    vi.mocked(stationInfo).mockRejectedValue("Datenbank nicht verfügbar");
    const s = infoFor("OE2XZR");
    await warten();
    expect(get(s)).toBeNull();
  });

  it("lädt nur angezeigte Einträge neu und vergisst die übrigen", async () => {
    vi.mocked(stationInfo).mockResolvedValue(info("A"));
    const un = infoFor("OE2XZR").subscribe(() => {});
    infoFor("DL1ABC").subscribe(() => {})();
    await warten();
    expect(stationInfo).toHaveBeenCalledTimes(2);
    expect(cacheSize()).toBe(2);
    invalidate();
    await warten();
    expect(stationInfo).toHaveBeenCalledTimes(3);
    expect(stationInfo).toHaveBeenLastCalledWith("OE2XZR");
    expect(cacheSize()).toBe(1);
    un();
    invalidate();
    expect(cacheSize()).toBe(0);
  });
});
