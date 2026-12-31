import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  saveSettings: vi.fn(() => Promise.resolve()),
  beaconSend: vi.fn(() => Promise.resolve()),
  beaconStop: vi.fn(() => Promise.resolve()),
  renderTextPreview: vi.fn((text: string) => Promise.resolve({ text, unknown: [] })),
}));

import Monitor from "./Monitor.svelte";
import { beaconSend, beaconStop, renderTextPreview } from "../lib/api";
import { beacon, beaconVia } from "../lib/beacon";
import { setLang } from "../lib/i18n";
import { applyEvent, settings } from "../lib/stores";

const warten = async (ms = 0) => {
  await new Promise((r) => setTimeout(r, ms));
  await tick();
};
const port = (id: number, name: string, enabled = true) => ({ id, name, enabled, kind: { type: "axudp", remote_host: "x", remote_port: 1, local_port: 1 }, link: {}, tx_charset: "Windows1252" });

describe("Bake in MONITOR", () => {
  let ziel: HTMLElement;
  const q = <T extends HTMLElement>(s: string) => ziel.querySelector<T>(s);
  const eingabe = (s: string, v: string, typ = "change") => {
    const el = q<HTMLInputElement>(s)!;
    el.value = v;
    if (typ === "change") el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event(typ, { bubbles: true }));
  };

  beforeEach(() => {
    setLang("de");
    vi.clearAllMocks();
    beacon.set({ status: null, error: "" });
    settings.set({
      station: { default_profile: 1 },
      calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [3, 0], ports: [1, 2] }, { id: 2, label: "", ssids: [7], ports: [2] }] }],
      ports: [port(1, "Aus", false), port(2, "Funk")],
      ui: { lang: "de", date_format: "auto" },
      monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
    } as never);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Knopf klappt die Zeile auf; einmal senden mit allen Angaben", async () => {
    const app = mount(Monitor, { target: ziel, props: { mode: "full" } });
    expect(q("[data-testid='beacon-bar']")).toBeNull();
    q("[data-action='beacon']")!.click();
    await warten();
    expect(get(settings)!.beacon!.open).toBe(true);
    // Nur eingeschaltete Ports; alle SSIDs aller Unterkonfigurationen des Ports.
    expect([...q<HTMLSelectElement>("#bc-port")!.options].map((o) => o.text)).toEqual(["Funk"]);
    expect([...q<HTMLSelectElement>("#bc-from")!.options].map((o) => o.text)).toEqual(["OE2WAO", "OE2WAO-3", "OE2WAO-7"]);
    eingabe("#bc-from", "2:7");
    eingabe("#bc-dest", " cq ");
    eingabe("#bc-via", "v oe2xzr, oe5xbl-1");
    eingabe("#bc-text", "Servus %mycall%");
    await warten(200);
    expect(q<HTMLInputElement>("#bc-via")!.value).toBe("OE2XZR OE5XBL-1");
    q("[data-action='beacon-once']")!.click();
    await warten();
    expect(beaconSend).toHaveBeenCalledWith({ port: 2, profile: 2, ssid: 7, dest: "CQ", via: ["OE2XZR", "OE5XBL-1"], text: "Servus %mycall%" }, null);
    expect(ziel.textContent).toContain("An den Port übergeben");
    unmount(app);
  });

  it("Wiederholen mit Mindestabstand; laufende Bake sichtbar und zu beenden", async () => {
    settings.update((s) => ({ ...s!, beacon: { open: true, port: 2, profile: 1, ssid: 0, dest: "BEACON", via: "", text: "Test", interval_min: 30 } }));
    const app = mount(Monitor, { target: ziel, props: { mode: "full" } });
    await warten(200);
    eingabe("#bc-min", "3");
    await warten();
    expect(q<HTMLInputElement>("#bc-min")!.value).toBe("10");
    q("[data-action='beacon-repeat']")!.click();
    await warten();
    expect(vi.mocked(beaconSend).mock.calls[0][1]).toBe(10);
    applyEvent({ type: "Beacon", status: { port: 2, from: "OE2WAO", dest: "BEACON", every_min: 10, next_ms: new Date(2026, 11, 16, 18, 5).getTime() }, error: null });
    await warten();
    expect(ziel.textContent).toContain("OE2WAO an BEACON, alle 10 min, nächste um 18:05");
    expect(q("[data-action='beacon']")!.classList.contains("on")).toBe(true);
    q("[data-action='beacon-stop']")!.click();
    expect(beaconStop).toHaveBeenCalled();
    unmount(app);
  });

  it("zu langer Text sperrt das Senden; Fehler der Engine sichtbar", async () => {
    settings.update((s) => ({ ...s!, beacon: { open: true, port: 2, profile: 1, ssid: 0, dest: "BEACON", via: "", text: "x", interval_min: 30 } }));
    vi.mocked(renderTextPreview).mockResolvedValue({ text: "x".repeat(257), unknown: [] });
    const app = mount(Monitor, { target: ziel, props: { mode: "full" } });
    // Auf den Zustand warten, nicht auf die Uhr: unter Last dauert die Vorschau länger.
    const bald = (f: () => void) => vi.waitFor(f, { timeout: 4000 });
    await bald(() => expect(ziel.textContent).toContain("257/256"));
    expect(q<HTMLButtonElement>("[data-action='beacon-once']")!.disabled).toBe(true);
    vi.mocked(renderTextPreview).mockResolvedValue({ text: "x", unknown: [] });
    eingabe("#bc-text", "kurz");
    await bald(() => expect(q<HTMLButtonElement>("[data-action='beacon-once']")!.disabled).toBe(false));
    vi.mocked(beaconSend).mockRejectedValueOnce("Port Funk nicht bereit: Port ausgefallen");
    q("[data-action='beacon-once']")!.click();
    await bald(() => expect(q("[role='alert']")?.textContent).toContain("Port Funk nicht bereit"));
    unmount(app);
  });

  it("im angedockten Monitor nur bei laufender Bake", async () => {
    const app = mount(Monitor, { target: ziel, props: { mode: "dock" } });
    expect(q("[data-action='beacon']")).toBeNull();
    applyEvent({ type: "Beacon", status: { port: 2, from: "OE2WAO", dest: "CQ", every_min: 10, next_ms: 0 }, error: null });
    await warten();
    expect(q("[data-action='beacon']")).not.toBeNull();
    unmount(app);
  });

  it("Weg aus der Eingabe", () => {
    expect(beaconVia(" via oe2xzr ,oe5xbl ")).toEqual(["OE2XZR", "OE5XBL"]);
    expect(beaconVia("")).toEqual([]);
  });
});

describe("Bake: kein Modemport", () => {
  const modem = { id: 3, name: "KW", enabled: true, kind: { type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515 }, link: {}, tx_charset: "Utf8" };
  const mitPort = (gewaehlt: number) => {
    setLang("de");
    vi.clearAllMocks();
    beacon.set({ status: null, error: "" });
    settings.set({
      station: { default_profile: 1 },
      calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [0], ports: [2, 3] }] }],
      ports: [port(2, "Funk"), modem],
      ui: { lang: "de", date_format: "auto" },
      monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
      beacon: { open: true, port: gewaehlt, profile: 1, ssid: 0, dest: "BEACON", via: "", text: "Test", interval_min: 30 },
    } as never);
    document.body.innerHTML = "";
    const ziel = document.body.appendChild(document.createElement("div"));
    return { ziel, app: mount(Monitor, { target: ziel, props: { mode: "full" } }) };
  };

  it("Modemports stehen nicht zur Wahl", async () => {
    const { ziel, app } = mitPort(2);
    await warten(200);
    expect([...ziel.querySelector<HTMLSelectElement>("#bc-port")!.options].map((o) => o.text)).toEqual(["Funk"]);
    expect(ziel.querySelector("[data-hint='bc-port-modem']")).toBeNull();
    expect(ziel.querySelector<HTMLSelectElement>("#bc-from")!.disabled).toBe(false);
    unmount(app);
  });

  it("gespeicherter Modemport: als ungültig gezeigt, Senden gesperrt", async () => {
    const { ziel, app } = mitPort(3);
    await warten(200);
    const sel = ziel.querySelector<HTMLSelectElement>("#bc-port")!;
    expect(sel.value).toBe("3");
    expect(sel.selectedOptions[0].disabled).toBe(true);
    expect(sel.selectedOptions[0].textContent).toContain("Modemport");
    expect(ziel.querySelector("[data-hint='bc-port-modem']")?.textContent).toContain("KW");
    expect(ziel.querySelector<HTMLSelectElement>("#bc-from")!.disabled).toBe(true);
    expect(ziel.querySelector<HTMLButtonElement>("[data-action='beacon-once']")!.disabled).toBe(true);
    expect(ziel.querySelector<HTMLButtonElement>("[data-action='beacon-repeat']")!.disabled).toBe(true);
    unmount(app);
  });
});
