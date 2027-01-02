import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
}));

import SettingsView from "./SettingsView.svelte";
import { saveSettings, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { loadSettings, notice, settings, settingsPanel } from "../../lib/stores";

const basis = (call = "OE2WAO"): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 },
  calls: call
    ? [{ call, name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }]
    : [],
  ports: [],
  ui: { theme: "system", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
});

const mitNotfall = (an: boolean): Settings => ({ ...basis(), advanced: { emergency: { enabled: an, legal_ack_at: 1 } } } as unknown as Settings);

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("SettingsView", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    notice.set(null);
    settingsPanel.set("station");
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Hauptmenüs als Überschrift, Untermenüs darunter, alles sichtbar", () => {
    loadSettings(mitNotfall(true));
    const c = mount(SettingsView, { target: ziel });
    const eintraege = [...ziel.querySelectorAll(".subnav .sn-h, .subnav .fbtn")].map(
      (b) => (b.classList.contains("sn-h") ? "# " : "") + b.textContent?.trim(),
    );
    expect(eintraege).toEqual([
      "# Station", "Rufzeichen", "Ports & Anbindung", "Eingehende Verbindungen",
      "# Terminal", "Anzeige", "Texte und Vorlagen", "Übertragung",
      "Monitor",
      "# Mail", "Mailboxen", "Winlink",
      "# APRS", "Allgemein", "Konnektivität", "Filter", "Karte",
      "# Programm", "Darstellung", "Sprache", "Hinweise", "Erweiterte Funktionen", "Backup & Restore", "Diagnose",
      "Über hamterm",
    ]);
    // Hauptmenüs ohne Untermenü sind selbst anklickbar
    (ziel.querySelector('[data-panel="monitor"]') as HTMLButtonElement).click();
    expect(get(settingsPanel)).toBe("monitor");
    unmount(c);
  });

  it("Station: ohne Rufzeichen Hinweis, ungültiges Rufzeichen wird abgelehnt, gültiges gespeichert", async () => {
    loadSettings(basis(""));
    const c = mount(SettingsView, { target: ziel });
    expect(ziel.querySelector(".note")?.textContent).toContain("Rufzeichen");
    const call = ziel.querySelector("#s-call") as HTMLInputElement;
    call.value = "x";
    call.dispatchEvent(new Event("input", { bubbles: true }));
    (ziel.querySelector("form") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    expect(ziel.querySelector(".form-error")).not.toBeNull();
    call.value = "oe2wao";
    call.dispatchEvent(new Event("input", { bubbles: true }));
    (ziel.querySelector("form") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(vi.mocked(saveSettings).mock.calls[0][0].calls[0].call).toBe("OE2WAO");
    expect(ziel.querySelector(".note")).toBeNull();
    unmount(c);
  });

  it("Terminal: Wiederherstellen ab Werk an, Einträge je Tab begrenzt", async () => {
    settingsPanel.set("terminal");
    const c = mount(SettingsView, { target: ziel });
    await warten();
    const schalter = ziel.querySelector("#t-restore") as HTMLInputElement;
    expect(schalter.checked).toBe(true);
    const zahl = ziel.querySelector("#t-max") as HTMLInputElement;
    expect(zahl.value).toBe("1500");
    zahl.value = "50";
    zahl.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.terminal).toEqual({ restore_tabs: true, max_entries: 100 });
    expect(zahl.value).toBe("100");
    zahl.value = "abc";
    zahl.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.terminal?.max_entries).toBe(100);
    schalter.click();
    await warten();
    expect(vi.mocked(saveSettings).mock.calls.at(-1)?.[0].terminal).toEqual({ restore_tabs: false, max_entries: 100 });
    unmount(c);
  });

  it("Darstellung: Farbschema wirkt sofort im Store und wird gespeichert", async () => {
    settingsPanel.set("appearance");
    const c = mount(SettingsView, { target: ziel });
    (ziel.querySelector('[data-theme-set="dark"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.theme).toBe("dark");
    expect(vi.mocked(saveSettings).mock.calls[0][0].ui.theme).toBe("dark");
    (ziel.querySelector('[data-accent="teal"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.accent).toBe("#0b7a86,#3fc1cf");
    (ziel.querySelector('[data-density="compact"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.density).toBe("compact");
    expect(ziel.querySelector('[data-term-style="messenger"]')?.getAttribute("aria-pressed")).toBe("true");
    (ziel.querySelector('[data-term-style="simple"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.term_style).toBe("simple");
    expect(ziel.querySelector('[data-term-style="simple"]')?.textContent).toBe("Einfach");
    unmount(c);
  });

  it("Darstellung: eigene Farbe setzen und zurücksetzen", async () => {
    settingsPanel.set("appearance");
    const c = mount(SettingsView, { target: ziel });
    const farbe = ziel.querySelector('[data-color="c-info"]') as HTMLInputElement;
    farbe.value = "#112233";
    farbe.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    expect(get(settings)?.ui.colors["c-info"]).toBe("#112233");
    (ziel.querySelector('[data-reset="monitor"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.colors).toEqual({});
    unmount(c);
  });

  it("Monitor-Schalter speichern über denselben Weg", async () => {
    settingsPanel.set("monitor");
    const c = mount(SettingsView, { target: ziel });
    (ziel.querySelector("#m-hex") as HTMLInputElement).click();
    await warten();
    expect(get(settings)?.monitor.hex).toBe(true);
    expect(saveSettings).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("Sprache wechselt in den Einstellungen", async () => {
    settingsPanel.set("language");
    const c = mount(SettingsView, { target: ziel });
    expect([...ziel.querySelectorAll<HTMLButtonElement>("[data-lang]")].map((b) => b.textContent)).toEqual(["English", "Deutsch", "Italiano", "Español", "Français"]);
    (ziel.querySelector('[data-lang="en"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.lang).toBe("en");
    unmount(c);
  });

  it("Sprache: Datum und Uhrzeit wird gespeichert", async () => {
    settingsPanel.set("language");
    const c = mount(SettingsView, { target: ziel });
    expect(ziel.querySelectorAll("[data-date-format]").length).toBe(5);
    expect(ziel.querySelector('[data-date-format="auto"]')?.getAttribute("aria-pressed")).toBe("true");
    (ziel.querySelector('[data-date-format="iso"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.date_format).toBe("iso");
    expect(vi.mocked(saveSettings).mock.calls.at(-1)![0].ui.date_format).toBe("iso");
    unmount(c);
  });

  it("Sprache: Einheiten werden gespeichert, Beispiele zeigen jedes Koordinatenformat", async () => {
    settingsPanel.set("language");
    const c = mount(SettingsView, { target: ziel });
    expect(ziel.querySelector('[data-dist-unit="metric"]')?.getAttribute("aria-pressed")).toBe("true");
    expect([...ziel.querySelectorAll("[data-coord-format] .mono")].map((e) => e.textContent)).toEqual([
      "47°51.530 N 13°06.580 E",
      "47.85883, 13.10967",
      `47°51'32" N 13°06'35" E`,
      "JN67NU",
    ]);
    (ziel.querySelector('[data-dist-unit="imperial"]') as HTMLButtonElement).click();
    await warten();
    (ziel.querySelector('[data-temp-unit="f"]') as HTMLButtonElement).click();
    await warten();
    (ziel.querySelector('[data-coord-format="loc"]') as HTMLButtonElement).click();
    await warten();
    const ui = vi.mocked(saveSettings).mock.calls.at(-1)![0].ui;
    expect([ui.dist_unit, ui.temp_unit, ui.coord_format]).toEqual(["imperial", "f", "loc"]);
    unmount(c);
  });

  it("Fehler beim Speichern setzt die Darstellung zurück und meldet es", async () => {
    settingsPanel.set("appearance");
    vi.mocked(saveSettings).mockRejectedValueOnce("kaputt");
    const c = mount(SettingsView, { target: ziel });
    (ziel.querySelector('[data-theme-set="light"]') as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.ui.theme).toBe("system");
    expect(get(notice)?.key).toBe("notice_settings_save_failed");
    unmount(c);
  });

  it("Winlink nur mit freigegebenen Funktionen in der Navigation", () => {
    loadSettings(mitNotfall(false));
    const c = mount(SettingsView, { target: ziel });
    expect(ziel.querySelector('[data-panel="winlink"]')).toBeNull();
    expect(ziel.querySelector(".subnav")?.textContent).not.toContain("Winlink");
    unmount(c);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    loadSettings(mitNotfall(true));
    const d = mount(SettingsView, { target: ziel });
    expect(ziel.querySelector('[data-panel="winlink"]')).not.toBeNull();
    unmount(d);
  });

  it("Bereich Winlink fällt weg, wenn die Freigabe endet", async () => {
    loadSettings(mitNotfall(true));
    settingsPanel.set("winlink");
    const c = mount(SettingsView, { target: ziel });
    await warten();
    loadSettings(mitNotfall(false));
    await warten();
    expect(get(settingsPanel)).toBe("station");
    expect(ziel.querySelector('[data-panel="winlink"]')).toBeNull();
    unmount(c);
  });

  it("Bereich Winlink ohne Freigabe nie gezeigt, auch nicht vor dem Zurückspringen", () => {
    // Eingeschaltet, aber ohne bestätigten Hinweis: keine Freigabe (wie im Backend).
    const ohneHinweis = { ...basis(), advanced: { emergency: { enabled: true, legal_ack_at: null } } } as unknown as Settings;
    loadSettings(ohneHinweis);
    settingsPanel.set("winlink");
    const c = mount(SettingsView, { target: ziel });
    expect(ziel.querySelector("#wl-telnet-fields")).toBeNull();
    expect(ziel.querySelector('[data-panel="winlink"]')).toBeNull();
    unmount(c);
  });
});
