// Weg-Knöpfe des Winlink-Kontos (Telnet, Packet): gleiche Bedienung wie bei der PR-Box.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", async (orig) => ({
  ...(await orig<typeof import("../../lib/api")>()),
  saveSettings: vi.fn(() => Promise.resolve([])),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  mailRouteSetEnabled: vi.fn(() => Promise.resolve()),
  winlinkSyncNow: vi.fn(() => Promise.resolve()),
  winlinkAbort: vi.fn(() => Promise.resolve()),
}));

import RouteButtons from "./RouteButtons.svelte";
import { mailRouteSetEnabled, mailSyncNow, saveSettings, winlinkAbort, winlinkSyncNow, type RouteStatus, type Settings, type WinlinkStatus } from "../../lib/api";
import { mailAnchor, mailSettingsCall, mailState, MAIL_DEFAULTS, winlinkStates } from "../../lib/mail";
import { setLang } from "../../lib/i18n";
import { setWinlinkTestModeForTests } from "../../lib/winlink";
import { settings, settingsPanel, view } from "../../lib/stores";

const aus: RouteStatus = { configured: true, enabled: false, state: "idle", detail: null };
const bereit: RouteStatus = { configured: true, enabled: true, state: "idle", detail: null };
const leer: RouteStatus = { configured: false, enabled: false, state: "idle", detail: null };

function stand(telnet: RouteStatus, packet: RouteStatus, over: Partial<WinlinkStatus> = {}): void {
  winlinkStates.set({
    OE2WAO: {
      account: "winlink",
      call: "OE2WAO",
      running: false,
      enabled: true,
      has_password: true,
      last_ok_ms: null,
      last_report: null,
      counts: { inbox_unread: 0, outbox: 0, boards: [] },
      note: null,
      next_ms: null,
      routes: { telnet, packet },
      packet_session: null,
      packet_gateway: "OE2XZR-11",
      checking: false,
      last_check: null,
      ...over,
    },
  });
}

function einstellungen(packetEnabled = true): void {
  settings.set({
    station: { default_profile: 1 },
    calls: [
      {
        call: "OE2WAO",
        mail: { ...MAIL_DEFAULTS, host: "box.example", radio: { ...MAIL_DEFAULTS.radio, box_call: "OE2XZR-8" } },
        winlink: {
          enabled: true,
          call: "",
          host: "cms.winlink.org",
          port: 8772,
          interval_min: 0,
          prefer: "telnet",
          packet: { enabled: packetEnabled, port: 1, gateway: "OE2XZR-11", via: "", interval_min: 0 },
        },
        profiles: [{ id: 1, label: "", ssids: [1], ports: [1] }],
      },
    ],
    ports: [],
    ui: { theme: "system", lang: "de" },
    advanced: { emergency: { enabled: true, legal_ack_at: 1 } },
  } as never);
}

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function einhaengen(account?: "winlink") {
  const target = document.createElement("div");
  document.body.appendChild(target);
  mount(RouteButtons, { target, props: account ? { account } : {} });
  return target;
}

const knopf = (t: HTMLElement, r: string) => t.querySelector<HTMLButtonElement>(`[data-route="${r}"]`);
const eintrag = (a: string) => document.querySelector<HTMLButtonElement>(`[role="menuitem"][data-action="${a}"]`);

beforeEach(() => {
  document.body.innerHTML = "";
  vi.clearAllMocks();
  setLang("de");
  einstellungen();
  mailState.set(null);
  winlinkStates.set({});
  mailAnchor.set(null);
  mailSettingsCall.set(null);
});

describe("Weg-Knöpfe Winlink", () => {
  it("zeigt Telnet und Packet mit Zustand; ohne Stand aus den Einstellungen", async () => {
    const t = einhaengen("winlink");
    await warten();
    expect(t.querySelector('[role="group"]')?.getAttribute("aria-label")).toBe("Winlink-Wege");
    expect(knopf(t, "tcp")).toBeNull();
    expect(knopf(t, "telnet")!.textContent).toContain("Telnet");
    expect(knopf(t, "packet")!.textContent).toContain("Packet");
    expect(knopf(t, "telnet")!.classList.contains("route-idle")).toBe(true);
    expect(knopf(t, "packet")!.classList.contains("route-idle")).toBe(true);
    stand(leer, { ...bereit, state: "running" });
    await warten();
    expect(knopf(t, "telnet")!.classList.contains("route-off")).toBe(true);
    expect(knopf(t, "telnet")!.title).toContain("nicht eingerichtet");
    expect(knopf(t, "packet")!.classList.contains("route-running")).toBe(true);
    expect(knopf(t, "packet")!.title).toContain("Abgleich läuft");
    stand(bereit, { ...bereit, state: "failed", detail: "keine Verbindung zu OE2XZR-11" });
    await warten();
    expect(knopf(t, "packet")!.classList.contains("route-failed")).toBe(true);
    expect(knopf(t, "packet")!.title).toContain("keine Verbindung zu OE2XZR-11");
  });

  it("Abgleichen über den gewählten Weg", async () => {
    stand(bereit, bereit);
    const t = einhaengen("winlink");
    await warten();
    knopf(t, "packet")!.click();
    await warten();
    expect(eintrag("sync")!.textContent).toContain("Jetzt über Packet abgleichen");
    eintrag("sync")!.click();
    await warten();
    expect(winlinkSyncNow).toHaveBeenCalledWith("OE2WAO", "packet");
    knopf(t, "telnet")!.click();
    await warten();
    expect(eintrag("sync")!.textContent).toContain("Jetzt über Telnet abgleichen");
    // Telnet hat wie Packet einen eigenen Schalter („Telnet nutzen“).
    expect(eintrag("toggle")!.textContent).toContain("Ausschalten");
    eintrag("sync")!.click();
    await warten();
    expect(winlinkSyncNow).toHaveBeenLastCalledWith("OE2WAO", "telnet");
    expect(mailSyncNow).not.toHaveBeenCalled();
  });

  it("laufender Packet-Abgleich: Abbrechen statt Abgleichen", async () => {
    stand(bereit, { ...bereit, state: "running" }, { running: true, packet_session: 7 });
    const t = einhaengen("winlink");
    await warten();
    knopf(t, "packet")!.click();
    await warten();
    expect(eintrag("sync")).toBeNull();
    eintrag("abort")!.click();
    await warten();
    expect(winlinkAbort).toHaveBeenCalledWith("OE2WAO");
    // Während des Laufs kein zweiter Abgleich über Telnet.
    knopf(t, "telnet")!.click();
    await warten();
    expect(eintrag("sync")!.disabled).toBe(true);
  });

  it("Packet ein-/ausschalten über die Einstellungen", async () => {
    stand(bereit, bereit);
    const t = einhaengen("winlink");
    await warten();
    knopf(t, "packet")!.click();
    await warten();
    expect(eintrag("toggle")!.textContent).toContain("Ausschalten");
    eintrag("toggle")!.click();
    await warten();
    const s = vi.mocked(saveSettings).mock.calls.at(-1)![0] as Settings;
    expect(s.calls[0].winlink?.packet.enabled).toBe(false);
    expect(s.calls[0].winlink?.enabled).toBe(true);
    expect(mailRouteSetEnabled).not.toHaveBeenCalled();
  });

  it("Einstellungen öffnet Optionen → Winlink beim Abschnitt des Wegs", async () => {
    stand(bereit, leer);
    const t = einhaengen("winlink");
    await warten();
    knopf(t, "packet")!.click();
    await warten();
    expect(eintrag("sync")).toBeNull();
    eintrag("settings")!.click();
    await warten();
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("winlink");
    expect(get(mailAnchor)).toBe("wl-packet");
    expect(get(mailSettingsCall)).toBe("OE2WAO");
  });

  it("PR-Box-Knöpfe bleiben ohne Angabe unverändert", async () => {
    const t = einhaengen();
    await warten();
    expect(knopf(t, "tcp")).not.toBeNull();
    expect(knopf(t, "radio")).not.toBeNull();
    expect(knopf(t, "telnet")).toBeNull();
  });
});

describe("Winlink im Testbetrieb", () => {
  afterEach(() => setWinlinkTestModeForTests(null));

  it("nur der Telnet-Knopf, auch mit gespeichertem Gateway, und eingerichtet ohne gespeicherten Host", async () => {
    setWinlinkTestModeForTests(true);
    einstellungen();
    settings.update((s) => {
      s!.calls[0].winlink!.host = "";
      return s;
    });
    winlinkStates.set({});
    const t = einhaengen("winlink");
    await warten();
    expect(knopf(t, "packet")).toBeNull();
    expect(knopf(t, "telnet")!.className).not.toContain("route-off");
  });
});
