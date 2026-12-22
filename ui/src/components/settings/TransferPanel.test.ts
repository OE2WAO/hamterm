import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  defaultDownloadDir: vi.fn(() => Promise.resolve("C:/Users/x/Downloads/hamterm")),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import TransferPanel from "./TransferPanel.svelte";
import { open } from "@tauri-apps/plugin-dialog";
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
  texts: { ctext_known: { enabled: true, text: "" }, ctext_unknown: { enabled: true, text: "" } },
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("TransferPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset().mockResolvedValue(undefined);
    vi.mocked(open).mockReset();
    notice.set(null);
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("zeigt den Standardordner und speichert automatisch empfangen", async () => {
    const c = mount(TransferPanel, { target: ziel });
    await warten();
    expect(ziel.querySelector('[data-testid="tr-default"]')?.textContent).toContain("C:/Users/x/Downloads/hamterm");
    expect(ziel.textContent).toContain("Dateien automatisch empfangen (AutoBIN, DIDADIT, YAPP, 7plus)");
    const sw = ziel.querySelector("#tr-autobin") as HTMLInputElement;
    expect(sw.checked).toBe(true);
    sw.click();
    await warten();
    expect(get(settings)?.transfer?.autobin_receive).toBe(false);
    expect(vi.mocked(saveSettings).mock.calls[0][0].transfer).toEqual({ download_dir: "", autobin_receive: false });
    unmount(c);
  });

  it("Ordner per Eingabe, Auswahl und Standard", async () => {
    const c = mount(TransferPanel, { target: ziel });
    await warten();
    const feld = ziel.querySelector("#tr-dir") as HTMLInputElement;
    feld.value = "  D:/Funk  ";
    feld.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.transfer?.download_dir).toBe("D:/Funk");
    vi.mocked(open).mockResolvedValueOnce("E:/Empfang");
    (ziel.querySelector('[data-testid="tr-choose"]') as HTMLButtonElement).click();
    await warten();
    expect(vi.mocked(open).mock.calls[0][0]).toMatchObject({ directory: true });
    expect(get(settings)?.transfer?.download_dir).toBe("E:/Empfang");
    (ziel.querySelector('[data-testid="tr-reset"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.transfer?.download_dir).toBe("");
    expect(vi.mocked(saveSettings).mock.calls.at(-1)![0].transfer?.download_dir).toBe("");
    unmount(c);
  });

  it("relativer Pfad wird nicht gespeichert und zeigt einen Hinweis", async () => {
    const c = mount(TransferPanel, { target: ziel });
    await warten();
    const feld = ziel.querySelector("#tr-dir") as HTMLInputElement;
    feld.value = "Funk/empfang";
    feld.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.transfer?.download_dir ?? "").toBe("");
    expect(saveSettings).not.toHaveBeenCalled();
    expect(ziel.querySelector('[role="alert"]')?.textContent).toContain("vollständigen Pfad");
    for (const p of ["/home/funk", "\\\\server\\x", "C:\\Funk"]) {
      feld.value = p;
      feld.dispatchEvent(new Event("change", { bubbles: true }));
      await warten();
      expect(get(settings)?.transfer?.download_dir).toBe(p);
    }
    expect(ziel.querySelector('[role="alert"]')).toBeNull();
    unmount(c);
  });
});
