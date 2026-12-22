import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
}));

import MonitorPanel from "./MonitorPanel.svelte";
import { saveSettings, type Settings } from "../../lib/api";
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
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
  advanced: { hamterm_mode: true, emergency: { enabled: false, legal_ack_at: null, auto_accept_encryption: false } },
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("MonitorPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    notice.set(null);
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Zeilen: ohne Wert 500, Ändern auf 2000 speichert", async () => {
    const c = mount(MonitorPanel, { target: ziel });
    await warten();
    const sel = ziel.querySelector("#m-lines") as HTMLSelectElement;
    expect(sel.value).toBe("500");
    expect([...sel.options].map((o) => o.value)).toEqual(["500", "1000", "2000", "5000"]);
    sel.value = "2000";
    sel.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.monitor.lines).toBe(2000);
    expect(saveSettings).toHaveBeenCalled();
    unmount(c);
  });

  it("Format: ohne Wert hamterm, tnc speichert", async () => {
    const c = mount(MonitorPanel, { target: ziel });
    await warten();
    const sel = ziel.querySelector("#m-format") as HTMLSelectElement;
    expect(sel.value).toBe("hamterm");
    sel.value = "tnc";
    sel.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.monitor.format).toBe("tnc");
    unmount(c);
  });
});
