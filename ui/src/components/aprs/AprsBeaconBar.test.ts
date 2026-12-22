import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", async () => {
  const echt = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
  return { ...echt, aprsBeaconNow: vi.fn(() => Promise.resolve()), aprsBeaconPause: vi.fn(() => Promise.resolve()) };
});

import AprsBeaconBar from "./AprsBeaconBar.svelte";
import { aprsBeaconNow, aprsBeaconPause } from "../../lib/api";
import { aprsBeacon } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { aprsNet, settings } from "../../lib/stores";
import type { Settings } from "../../lib/api";

describe("AprsBeaconBar", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    vi.mocked(aprsBeaconNow).mockReset().mockResolvedValue(undefined);
    vi.mocked(aprsBeaconPause).mockClear();
  });
  const knopf = (id: string) => ziel.querySelector<HTMLButtonElement>(`[data-testid="${id}"]`)!;

  it("beacon bar shows net status", async () => {
    aprsBeacon.set({ state: "running", from: "OE2WAO-9", every_min: 30, last_ms: null, next_ms: 1_000_000, ports: [] });
    aprsNet.set({ state: "connected", addr: "euro.aprs2.net:14580", verified: true, retry_ms: null, missing: [] });
    settings.set({ ui: { date_format: "de" }, aprs: { net_enabled: true } } as unknown as Settings);
    const c = mount(AprsBeaconBar, { target: ziel });
    await tick();
    expect(ziel.textContent).toContain("NET: euro.aprs2.net verbunden");
    expect(ziel.querySelector('[data-testid="aprs-beacon-net"]')).not.toBeNull();
    unmount(c);
    settings.set({ ui: { date_format: "de" }, aprs: { net_enabled: false } } as unknown as Settings);
    const d = mount(AprsBeaconBar, { target: ziel });
    await tick();
    expect(ziel.querySelector('[data-testid="aprs-beacon-net"]')).toBeNull();
    unmount(d);
    settings.set(null);
  });

  it("verbunden: Statusleiste nennt die Verbindungsdauer", async () => {
    aprsBeacon.set({ state: "paused" });
    aprsNet.set({ state: "connected", addr: "euro.aprs2.net:14580", verified: true, retry_ms: null, missing: [], since_ms: Date.now() - (72 * 60 + 5) * 1000 });
    settings.set({ ui: { date_format: "de" }, aprs: { net_enabled: true } } as unknown as Settings);
    const c = mount(AprsBeaconBar, { target: ziel });
    await tick();
    expect(ziel.textContent).toContain("NET: euro.aprs2.net verbunden seit 1 h 12 min");
    unmount(c);
    settings.set(null);
  });

  it("Missing nennt Position, Jetzt senden gesperrt", async () => {
    aprsBeacon.set({ state: "missing", what: ["position"] });
    const c = mount(AprsBeaconBar, { target: ziel });
    await tick();
    expect(ziel.textContent).toContain("Position");
    expect(knopf("aprs-beacon-now").disabled).toBe(true);
    unmount(c);
  });

  it("Paused: Fortsetzen ruft aprsBeaconPause(false)", async () => {
    aprsBeacon.set({ state: "paused" });
    const c = mount(AprsBeaconBar, { target: ziel });
    await tick();
    expect(knopf("aprs-beacon-pause").textContent).toContain("Fortsetzen");
    knopf("aprs-beacon-pause").click();
    expect(aprsBeaconPause).toHaveBeenCalledWith(false);
    unmount(c);
  });

  it("Running: Pause ruft aprsBeaconPause(true); Fehler beim Senden wird gezeigt", async () => {
    aprsBeacon.set({ state: "running", from: "OE2WAO-9", every_min: 30, last_ms: null, next_ms: 1_000_000, ports: [1] });
    vi.mocked(aprsBeaconNow).mockRejectedValue("zu früh (30 s)");
    const c = mount(AprsBeaconBar, { target: ziel });
    await tick();
    expect(ziel.textContent).toContain("OE2WAO-9");
    expect(ziel.textContent).toContain("30 min");
    knopf("aprs-beacon-pause").click();
    expect(aprsBeaconPause).toHaveBeenCalledWith(true);
    knopf("aprs-beacon-now").click();
    await tick();
    await tick();
    flushSync();
    expect(ziel.textContent).toContain("zu früh");
    unmount(c);
  });

  it("Off: Jetzt senden gesperrt", async () => {
    aprsBeacon.set({ state: "off" });
    const c = mount(AprsBeaconBar, { target: ziel });
    await tick();
    expect(knopf("aprs-beacon-now").disabled).toBe(true);
    unmount(c);
  });
});
