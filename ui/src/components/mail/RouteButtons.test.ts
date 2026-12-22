import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";
import { readFileSync } from "node:fs";

vi.mock("../../lib/api", async (orig) => ({
  ...(await orig<typeof import("../../lib/api")>()),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  mailRouteSetEnabled: vi.fn((_call: string, route: string, on: boolean) => Promise.resolve({ ui: { theme: "system", lang: "de" }, station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [], mail: { route, on } })),
}));

import RouteButtons from "./RouteButtons.svelte";
import { mailRouteSetEnabled, mailSyncNow, type MailStatus, type RouteStatus } from "../../lib/api";
import { mailAnchor, mailEnabled, mailState, MAIL_DEFAULTS } from "../../lib/mail";
import { setLang } from "../../lib/i18n";
import { settings, settingsPanel, view } from "../../lib/stores";

const aus: RouteStatus = { configured: true, enabled: false, state: "idle", detail: null };
const bereit: RouteStatus = { configured: true, enabled: true, state: "idle", detail: null };

function status(tcp: RouteStatus, radio: RouteStatus): MailStatus {
  return { tcp, radio, radio_session: null, radio_box: "OE2XZR" } as unknown as MailStatus;
}

function einstellungen(tcpHost: string, boxCall: string) {
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", mail: { ...MAIL_DEFAULTS, host: tcpHost, radio: { ...MAIL_DEFAULTS.radio, box_call: boxCall } }, profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [],
    ui: { theme: "system", lang: "de" },
  } as never);
}

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function einhaengen() {
  const target = document.createElement("div");
  document.body.appendChild(target);
  return { target, app: mount(RouteButtons, { target }) };
}

const knopf = (t: HTMLElement, r: string) => t.querySelector<HTMLButtonElement>(`[data-route="${r}"]`)!;
const eintrag = (a: string) => document.querySelector<HTMLButtonElement>(`[role="menuitem"][data-action="${a}"]`);

beforeEach(() => {
  document.body.innerHTML = "";
  vi.clearAllMocks();
  setLang("de");
  einstellungen("box.example", "OE2XZR-8");
  mailState.set(null);
  mailAnchor.set(null);
});

describe("Weg-Knöpfe: Darstellung", () => {
  it("setzt je Zustand die Klasse", async () => {
    const cases: [RouteStatus, string][] = [
      [aus, "route-off"],
      [{ configured: false, enabled: false, state: "idle", detail: null }, "route-off"],
      [bereit, "route-idle"],
      [{ ...bereit, state: "active" }, "route-active"],
      [{ ...bereit, state: "running" }, "route-running"],
      [{ ...bereit, state: "failed", detail: "Zeitüberschreitung" }, "route-failed"],
    ];
    for (const [r, klasse] of cases) {
      mailState.set(status(r, aus));
      const { target, app } = einhaengen();
      await warten();
      expect(knopf(target, "tcp").classList.contains(klasse), klasse).toBe(true);
      void unmount(app);
      target.remove();
    }
  });

  it("aus und nicht eingerichtet: kein Punkt, sonst ein Punkt", async () => {
    mailState.set(status(aus, bereit));
    const { target } = einhaengen();
    await warten();
    expect(knopf(target, "tcp").querySelector(".route-dot")).toBeNull();
    expect(knopf(target, "radio").querySelector(".route-dot")).not.toBeNull();
    mailState.set(status({ configured: false, enabled: false, state: "idle", detail: null }, aus));
    await warten();
    expect(knopf(target, "tcp").querySelector(".route-dot")).toBeNull();
  });

  it("Tooltips: läuft und Fehlertext", async () => {
    mailState.set(status({ ...bereit, state: "running" }, { ...bereit, state: "failed", detail: "Keine Verbindung zum Knoten" }));
    const { target } = einhaengen();
    await warten();
    expect(knopf(target, "tcp").title).toContain("Abgleich läuft");
    expect(knopf(target, "radio").title).toContain("Keine Verbindung zum Knoten");
  });

  it("der Punkt hat keine Animationsklasse und keine animation/transition im CSS", async () => {
    mailState.set(status({ ...bereit, state: "running" }, bereit));
    const { target } = einhaengen();
    await warten();
    const punkt = knopf(target, "tcp").querySelector(".route-dot")!;
    expect([...punkt.classList]).toEqual(["route-dot"]);
    const css = readFileSync("src/lib/theme.css", "utf8");
    const regeln = css.split("\n").filter((z) => /\.route-(btn|dot)/.test(z));
    expect(regeln.length).toBeGreaterThan(3);
    for (const z of regeln.filter((x) => x.includes(".route-dot") || x.includes(".route-btn."))) {
      expect(z).not.toMatch(/animation|transition/);
    }
  });
});

describe("Weg-Knöpfe: Menü", () => {
  it("eingerichtet und aus: Einschalten, Abgleich gesperrt, Einstellungen", async () => {
    mailState.set(status(bereit, aus));
    const { target } = einhaengen();
    await warten();
    knopf(target, "radio").click();
    await warten();
    expect(eintrag("toggle")!.textContent).toContain("Einschalten");
    expect(eintrag("sync")!.disabled).toBe(true);
    expect(eintrag("settings")).not.toBeNull();
  });

  it("eingerichtet und ein: Ausschalten und Abgleichen", async () => {
    mailState.set(status(bereit, bereit));
    const { target } = einhaengen();
    await warten();
    knopf(target, "tcp").click();
    await warten();
    expect(eintrag("toggle")!.textContent).toContain("Ausschalten");
    expect(eintrag("sync")!.textContent).toContain("Jetzt über TCP abgleichen");
    expect(eintrag("sync")!.disabled).toBe(false);
  });

  it("nicht eingerichtet: nur Einstellungen", async () => {
    mailState.set(status(bereit, { configured: false, enabled: false, state: "idle", detail: null }));
    const { target } = einhaengen();
    await warten();
    knopf(target, "radio").click();
    await warten();
    expect(eintrag("toggle")).toBeNull();
    expect(eintrag("sync")).toBeNull();
    expect(eintrag("settings")).not.toBeNull();
  });

  it("toggle ruft mail_route_set_enabled(radio, true) und übernimmt die Einstellungen", async () => {
    mailState.set(status(bereit, aus));
    const { target } = einhaengen();
    await warten();
    knopf(target, "radio").click();
    await warten();
    eintrag("toggle")!.click();
    await warten();
    expect(mailRouteSetEnabled).toHaveBeenCalledWith("OE2WAO", "radio", true);
    expect((get(settings) as unknown as { mail: unknown }).mail).toEqual({ route: "radio", on: true });
  });

  it("sync ruft mail_sync_now(tcp)", async () => {
    mailState.set(status(bereit, aus));
    const { target } = einhaengen();
    await warten();
    knopf(target, "tcp").click();
    await warten();
    eintrag("sync")!.click();
    await warten();
    expect(mailSyncNow).toHaveBeenCalledWith("OE2WAO", "tcp");
  });

  it("Einstellungen öffnet Optionen → Mail mit Abschnitt", async () => {
    mailState.set(status(bereit, bereit));
    const { target } = einhaengen();
    await warten();
    knopf(target, "radio").click();
    await warten();
    eintrag("settings")!.click();
    await warten();
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("mail");
    expect(get(mailAnchor)).toBe("radio");
  });
});

describe("mailEnabled", () => {
  it("jeder eingerichtete Weg genügt", () => {
    einstellungen("", "");
    expect(mailEnabled(get(settings))).toBe(false);
    einstellungen("box.example", "");
    expect(mailEnabled(get(settings))).toBe(true);
    einstellungen("", "OE2XZR-8");
    expect(mailEnabled(get(settings))).toBe(true);
  });
});
