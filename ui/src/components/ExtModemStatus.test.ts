import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  stationInfo: vi.fn(() => Promise.resolve(null)),
}));

import InfoPanel from "./InfoPanel.svelte";
import PortPill from "./PortPill.svelte";
import type { PortSettings } from "../lib/api";
import { setLang } from "../lib/i18n";
import { applyEvent, portExtModem, resetTerminal, sessions, settings } from "../lib/stores";

const port = { id: 4, name: "KW", kind: { type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515 } } as unknown as PortSettings;

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

const zustand = (buffer: number) =>
  applyEvent({ type: "PortExtModem", id: 4, state: { remote: "N1CALL", bandwidth: 500, busy: true, buffer } });

describe("Externes Modem: Zustandsanzeige", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    portExtModem.set({});
    settings.set({ station: { default_profile: 1 }, calls: [], ports: [port], ui: { theme: "system", lang: "de" } } as never);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    applyEvent({ type: "Port", id: 4, status: "Up" });
  });

  it("Infospalte: verbunden mit, Bandbreite, Kanal belegt, Sendepuffer", async () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO", remote: "N1CALL", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "KW" });
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    const app = mount(InfoPanel, { target: ziel, props: { session: get(sessions)[0] } });
    zustand(12);
    await warten();
    const wert = (id: string) => ziel.querySelector(`[data-testid='${id}']`)?.textContent;
    expect([wert("em-remote"), wert("em-bandwidth"), wert("em-channel"), wert("em-buffer")]).toEqual(["N1CALL", "500 Hz", "Kanal belegt", "12 Byte"]);
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    await warten();
    expect(wert("em-remote")).toBeUndefined();
    unmount(app);
  });

  it("Portmenü zeigt den Zustand; fällt der Port aus, entfällt er", async () => {
    const app = mount(PortPill, { target: ziel, props: { port } });
    zustand(0);
    (ziel.querySelector("[data-port='4']") as HTMLButtonElement).click();
    await warten();
    expect(document.querySelector("[data-info='modem']")?.textContent).toBe("Verbunden mit N1CALL · 500 Hz · Kanal belegt · Sendepuffer 0 Byte");
    applyEvent({ type: "Port", id: 4, status: { Reconnecting: "Verbindung zum Modem verloren" } });
    await warten();
    expect(get(portExtModem)[4]).toBeUndefined();
    expect(document.querySelector("[data-info='modem']")).toBeNull();
    unmount(app);
  });
});
