import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  startCapture: vi.fn(() => Promise.resolve("C:/x.pcap")),
  stopCapture: vi.fn(() => Promise.resolve()),
  openDataFolder: vi.fn(() => Promise.resolve()),
  createDiagnostics: vi.fn(() => Promise.resolve()),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));

import DiagnosticsPanel from "./DiagnosticsPanel.svelte";
import { save } from "@tauri-apps/plugin-dialog";
import { createDiagnostics, saveSettings, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { loadSettings, notice, settings } from "../../lib/stores";

const basis = (): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
  ports: [],
  ui: { theme: "system", accent: "", colors: {}, font: "", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: { ctext_known: { enabled: true, text: "" }, ctext_unknown: { enabled: true, text: "" } },
});

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("DiagnosticsPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset().mockResolvedValue(undefined);
    vi.mocked(createDiagnostics).mockReset().mockResolvedValue(undefined);
    vi.mocked(save).mockReset();
    notice.set(null);
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("diagnostics level change saves settings", async () => {
    const c = mount(DiagnosticsPanel, { target: ziel });
    const sel = ziel.querySelector("#dg-level") as HTMLSelectElement;
    expect(sel.value).toBe("info");
    sel.value = "debug";
    sel.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.diagnostics.log_level).toBe("debug");
    expect(vi.mocked(saveSettings).mock.calls[0][0].diagnostics.log_level).toBe("debug");
    unmount(c);
  });

  it("capture hint warns about login data", () => {
    const c = mount(DiagnosticsPanel, { target: ziel });
    expect(ziel.textContent).toContain("Anmeldedaten");
    unmount(c);
  });

  it("diagnostics package passes include_captures false by default", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/d.zip");
    const c = mount(DiagnosticsPanel, { target: ziel });
    (ziel.querySelector("[data-dg-package]") as HTMLButtonElement).click();
    await warten();
    expect(createDiagnostics).toHaveBeenCalledWith("C:/x/d.zip", false);
    expect(get(notice)?.key).toBe("dg_created");
    unmount(c);
  });

  it("diagnostics package can include captures", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/d.zip");
    const c = mount(DiagnosticsPanel, { target: ziel });
    (ziel.querySelector("#dg-captures") as HTMLInputElement).click();
    await warten();
    (ziel.querySelector("[data-dg-package]") as HTMLButtonElement).click();
    await warten();
    expect(createDiagnostics).toHaveBeenCalledWith("C:/x/d.zip", true);
    unmount(c);
  });
});
