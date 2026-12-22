import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  stationKeyInfo: vi.fn(),
  exportStationKey: vi.fn(),
  importStationKey: vi.fn(),
  rotateStationKey: vi.fn(),
  stationKeyFileProtected: vi.fn(() => Promise.resolve(false)),
  previewCallImport: vi.fn(),
  importCall: vi.fn(),
  getSettings: vi.fn(),
  mailOverview: vi.fn(() => Promise.resolve([])),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));

import StationPanel from "./StationPanel.svelte";
import { getSettings, importCall, previewCallImport, saveSettings, stationKeyInfo, type CallSettings, type Settings } from "../../lib/api";
import { open } from "@tauri-apps/plugin-dialog";
import { MAIL_DEFAULTS } from "../../lib/mail";
import { setLang } from "../../lib/i18n";
import { loadSettings, notice, settings, settingsPanel } from "../../lib/stores";

const eintrag = (call: string, profiles: CallSettings["profiles"], name = "", locator = ""): CallSettings => ({
  call,
  name,
  locator,
  qth: "",
  email: "",
  website: "",
  note: "",
  profiles,
});

const basis = (): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 },
  calls: [
    eintrag(
      "OE2WAO",
      [
        { id: 1, label: "HAMNET", ssids: [0, 1, 2, 3, 4], ports: [1] },
        { id: 2, label: "Funk", ssids: [5, 6, 7, 8, 9, 10], ports: [2] },
      ],
      "Mike",
      "JN67MW",
    ),
    eintrag("OE2XKL", [{ id: 3, label: "", ssids: [0], ports: [1] }], "Klubstation"),
  ],
  ports: [{ id: 1, name: "AXUDP" }, { id: 2, name: "KISS D75" }] as never,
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

describe("StationPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    vi.mocked(stationKeyInfo).mockReset();
    vi.mocked(stationKeyInfo).mockResolvedValue({ fingerprint: "a1b2", created_ms: 0 });
    notice.set(null);
    settingsPanel.set("station");
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Liste zeigt Rufzeichen und Unterkonfigurationen mit Standard-Stern", async () => {
    const c = mount(StationPanel, { target: ziel });
    await warten();
    const wao = ziel.querySelector('[data-call-row="OE2WAO"]') as HTMLElement;
    expect(wao.textContent).toContain("Mike · JN67MW");
    const p1 = ziel.querySelector('[data-profile-row="1"]') as HTMLElement;
    expect(p1.hasAttribute("data-default")).toBe(true);
    expect(p1.textContent).toContain("★");
    expect(p1.textContent).toContain("0–4");
    expect(p1.textContent).toContain("HAMNET");
    expect(p1.textContent).toContain("AXUDP");
    const p2 = ziel.querySelector('[data-profile-row="2"]') as HTMLElement;
    expect(p2.hasAttribute("data-default")).toBe(false);
    expect(p2.textContent).toContain("5–10");
    expect(p2.textContent).toContain("KISS D75");
    expect(ziel.querySelector('[data-call-row="OE2XKL"]')?.textContent).toContain("Klubstation");
    expect(ziel.querySelector('[data-profile-row="3"]')?.textContent).toContain("0");
    // Formular erst auf Klick.
    expect(ziel.querySelector("form")).toBeNull();
    expect(stationKeyInfo).not.toHaveBeenCalled();
    unmount(c);
  });

  it("Export und Import sind bei ungespeicherten Änderungen gesperrt", async () => {
    const c = mount(StationPanel, { target: ziel });
    await warten();
    (ziel.querySelector('[data-edit-call="OE2XKL"]') as HTMLButtonElement).click();
    await warten();
    expect((ziel.querySelector("[data-cm-export]") as HTMLButtonElement).disabled).toBe(false);
    expect((ziel.querySelector("[data-cm-import]") as HTMLButtonElement).disabled).toBe(false);
    const name = ziel.querySelector("#s-name") as HTMLInputElement;
    name.value = "Neu";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    expect((ziel.querySelector("[data-cm-export]") as HTMLButtonElement).disabled).toBe(true);
    expect((ziel.querySelector("[data-cm-import]") as HTMLButtonElement).disabled).toBe(true);
    unmount(c);
  });

  it("nach Abbrechen ist der Import wieder frei", async () => {
    const c = mount(StationPanel, { target: ziel });
    await warten();
    (ziel.querySelector('[data-edit-call="OE2XKL"]') as HTMLButtonElement).click();
    await warten();
    const name = ziel.querySelector("#s-name") as HTMLInputElement;
    name.value = "Neu";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    expect((ziel.querySelector("[data-cm-import]") as HTMLButtonElement).disabled).toBe(true);
    (ziel.querySelector("[data-cancel]") as HTMLButtonElement).click();
    await warten();
    expect((ziel.querySelector("[data-cm-import]") as HTMLButtonElement).disabled).toBe(false);
    unmount(c);
  });

  it("Bearbeiten öffnet das Formular des Rufzeichens, Abbrechen schließt", async () => {
    const c = mount(StationPanel, { target: ziel });
    await warten();
    (ziel.querySelector('[data-edit-call="OE2XKL"]') as HTMLButtonElement).click();
    await warten();
    expect((ziel.querySelector("#s-call") as HTMLInputElement).value).toBe("OE2XKL");
    expect(stationKeyInfo).toHaveBeenCalledWith("OE2XKL");
    (ziel.querySelector("[data-cancel]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector("form")).toBeNull();
    unmount(c);
  });

  it("Rufzeichen hinzufügen öffnet ein leeres Formular", async () => {
    const c = mount(StationPanel, { target: ziel });
    await warten();
    (ziel.querySelector("[data-add-call]") as HTMLButtonElement).click();
    await warten();
    expect((ziel.querySelector("#s-call") as HTMLInputElement).value).toBe("");
    expect(ziel.querySelector('[data-profile="4"]')).not.toBeNull();
    unmount(c);
  });

  it("Liste folgt dem Speichern (neues Rufzeichen)", async () => {
    const c = mount(StationPanel, { target: ziel });
    await warten();
    (ziel.querySelector("[data-add-call]") as HTMLButtonElement).click();
    await warten();
    const f = ziel.querySelector("#s-call") as HTMLInputElement;
    f.value = "OE2XKM";
    f.dispatchEvent(new Event("input", { bubbles: true }));
    (ziel.querySelector("form") as HTMLFormElement).dispatchEvent(new Event("submit", { cancelable: true, bubbles: true }));
    await warten();
    expect(ziel.querySelector('[data-call-row="OE2XKM"]')).not.toBeNull();
    expect(ziel.querySelector('[data-call-row="OE2XKL"]')).not.toBeNull();
    unmount(c);
  });

  it("ohne Rufzeichen: Hinweis und Formular offen, ohne Schlüsselaufruf", async () => {
    loadSettings({ ...basis(), calls: [], station: { ...basis().station, default_profile: 0 } });
    const c = mount(StationPanel, { target: ziel });
    await warten();
    expect(ziel.querySelector(".note")?.textContent).toContain("Rufzeichen");
    expect(ziel.querySelector("#s-call")).not.toBeNull();
    expect(ziel.querySelector("[data-cancel]")).toBeNull();
    expect(stationKeyInfo).not.toHaveBeenCalled();
    const f = ziel.querySelector("#s-call") as HTMLInputElement;
    f.value = "oe2xkl";
    f.dispatchEvent(new Event("input", { bubbles: true }));
    (ziel.querySelector("form") as HTMLFormElement).dispatchEvent(new Event("submit", { cancelable: true, bubbles: true }));
    await warten();
    const s = get(settings)!;
    expect(s.calls).toEqual([{ ...eintrag("OE2XKL", [{ id: 1, label: "", ssids: [0], ports: [1, 2] }]), mail: MAIL_DEFAULTS, no_log: false }]);
    expect(s.station.default_profile).toBe(1);
    unmount(c);
  });

  const counts = { contacts: 0, logins: 0, log: 0, mails: 0, boards: 0, station_key: true };

  /** Import über den Dialog bis zum Ergebnis; danach liefert `getSettings` `nachher`. */
  async function importieren(nachher: Settings) {
    vi.mocked(open).mockResolvedValue("C:/x/OE2XKL.hamterm-call");
    vi.mocked(previewCallImport).mockResolvedValue({
      call: "OE2XKL", created: "2026-12-01T10:00:00+01:00", app_version: "0.8.2", incoming: counts, existing: null,
    });
    vi.mocked(importCall).mockResolvedValue({
      call: "OE2XKL", replaced: false, counts, safety: "C:/s/x.htbak", needs_ports: false, notes: [],
    });
    vi.mocked(getSettings).mockResolvedValue(nachher);
    (ziel.querySelector("[data-cm-import]") as HTMLButtonElement).click();
    await warten();
    const pw = ziel.querySelector("#cm-ipw") as HTMLInputElement;
    pw.value = "geheim123";
    pw.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    (ziel.querySelector("[data-cm-check]") as HTMLButtonElement).click();
    await warten();
    (ziel.querySelector("[data-cm-do]") as HTMLButtonElement).click();
    await warten();
    expect(importCall).toHaveBeenCalled();
  }

  it("ohne Rufzeichen: Import angeboten, auch mit angefangenem Formular; danach Liste statt Formular", async () => {
    loadSettings({ ...basis(), calls: [], station: { ...basis().station, default_profile: 0 } });
    const c = mount(StationPanel, { target: ziel });
    await warten();
    const knopf = ziel.querySelector("[data-cm-import]") as HTMLButtonElement;
    expect(knopf).not.toBeNull();
    const f = ziel.querySelector("#s-call") as HTMLInputElement;
    f.value = "OE2X";
    f.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    expect(knopf.disabled).toBe(false);
    await importieren(basis());
    expect(ziel.querySelector("form")).toBeNull();
    expect(ziel.querySelector('[data-call-row="OE2XKL"]')).not.toBeNull();
    unmount(c);
  });

  it("nach dem Import ist das offene Formular geschlossen (kein veralteter Entwurf)", async () => {
    const c = mount(StationPanel, { target: ziel });
    await warten();
    (ziel.querySelector('[data-edit-call="OE2XKL"]') as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector("form")).not.toBeNull();
    await importieren(basis());
    expect(ziel.querySelector("form")).toBeNull();
    unmount(c);
  });

  it("globale Schalter unter „Für alle Rufzeichen“; hamterm-Kennung gesperrt", async () => {
    loadSettings({ ...basis(), station: { ...basis().station, send_sid: false } });
    const c = mount(StationPanel, { target: ziel });
    await warten();
    expect(ziel.textContent).toContain("Für alle Rufzeichen");
    const sw = ziel.querySelector("#s-sid") as HTMLInputElement;
    expect(sw.checked).toBe(true);
    expect(sw.disabled).toBe(true);
    expect(ziel.textContent).toContain("erweiterte Funktionen");
    expect(ziel.textContent).toContain("auf Anfrage");
    expect(ziel.textContent).toContain("leer lassen");
    (ziel.querySelector("#s-auto") as HTMLInputElement).click();
    await warten();
    expect(get(settings)!.station.auto_ssid).toBe(false);
    unmount(c);
  });
});
