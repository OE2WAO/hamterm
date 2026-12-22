import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
}));

import IncomingPanel from "./IncomingPanel.svelte";
import { saveSettings, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { loadSettings, notice, settings, settingsPanel } from "../../lib/stores";

const basis = (): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
  ports: [],
  ui: { theme: "system", accent: "", colors: {}, font: "", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("IncomingPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    notice.set(null);
    settingsPanel.set("incoming");
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Erreichbar unter ist zur Station-Seite gewandert", async () => {
    const c = mount(IncomingPanel, { target: ziel });
    expect(ziel.querySelector("[data-testid=in-reach]")).toBeNull();
    const hinweis = ziel.querySelector("[data-testid=in-reach-moved]") as HTMLElement;
    expect(hinweis.textContent).toContain("je Rufzeichen unter Station");
    (hinweis.querySelector("[data-goto-station]") as HTMLButtonElement).click();
    await warten();
    expect(get(settingsPanel)).toBe("station");
    unmount(c);
  });

  it("speichert accept", async () => {
    const c = mount(IncomingPanel, { target: ziel });
    expect((ziel.querySelector('input[value="all"]') as HTMLInputElement).checked).toBe(true);
    (ziel.querySelector('input[value="known"]') as HTMLInputElement).click();
    await warten();
    expect(get(settings)?.incoming.accept).toBe("known");
    expect(vi.mocked(saveSettings).mock.calls[0][0].incoming.accept).toBe("known");
    (ziel.querySelector('input[value="none"]') as HTMLInputElement).click();
    await warten();
    expect(get(settings)?.incoming.accept).toBe("none");
    unmount(c);
  });

  it("speichert focus_tab", async () => {
    const c = mount(IncomingPanel, { target: ziel });
    (ziel.querySelector("#in-focus") as HTMLInputElement).click();
    await warten();
    expect(get(settings)?.incoming.focus_tab).toBe(true);
    unmount(c);
  });

  it("Link wechselt zu Texte und Vorlagen", async () => {
    const c = mount(IncomingPanel, { target: ziel });
    (ziel.querySelector("[data-goto-texts]") as HTMLButtonElement).click();
    await warten();
    expect(get(settingsPanel)).toBe("texts");
    unmount(c);
  });
});
