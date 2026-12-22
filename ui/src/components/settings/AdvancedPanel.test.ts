import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  groupKeys: vi.fn(() => Promise.resolve([])),
  openUrl: vi.fn(() => Promise.resolve()),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));

import AdvancedPanel from "./AdvancedPanel.svelte";
import { openUrl, saveSettings, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { loadSettings, markBackupDone, notice, settings, settingsPanel } from "../../lib/stores";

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

describe("AdvancedPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    notice.set(null);
    settingsPanel.set("advanced");
    loadSettings(basis());
    try {
      localStorage.removeItem("hamterm.backupDone");
    } catch {
      /* egal */
    }
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("zeigt Überschrift und Schalter, Umschalten speichert hamterm_mode", async () => {
    const c = mount(AdvancedPanel, { target: ziel });
    expect(ziel.querySelector("h2")?.textContent).toBe("Erweiterte Funktionen");
    const sw = ziel.querySelector("#adv-hamterm") as HTMLInputElement;
    expect(sw.checked).toBe(true);
    // Offenlegung: Kompression ist keine Verschlüsselung.
    const note = ziel.querySelector('[data-testid="adv-comp-note"]')?.textContent ?? "";
    expect(note).toContain("offen beschrieben und für jeden lesbar");
    expect(note).toContain("Klartext");
    const link = ziel.querySelector('[data-testid="adv-comp-link"]') as HTMLButtonElement;
    link.click();
    expect(vi.mocked(openUrl)).toHaveBeenCalledWith("https://github.com/OE2WAO/hamterm-protokoll");
    sw.click();
    await warten();
    expect(get(settings)?.advanced?.hamterm_mode).toBe(false);
    expect(vi.mocked(saveSettings).mock.calls[0][0].advanced?.hamterm_mode).toBe(false);
    unmount(c);
  });

  it("fehlender Abschnitt gilt als eingeschaltet", async () => {
    const s = basis();
    delete s.advanced;
    loadSettings(s);
    const c = mount(AdvancedPanel, { target: ziel });
    expect((ziel.querySelector("#adv-hamterm") as HTMLInputElement).checked).toBe(true);
    unmount(c);
  });

  it("Notfallfunktionen: Einschalten öffnet den Rechtshinweis, Abbrechen lässt aus", async () => {
    const c = mount(AdvancedPanel, { target: ziel });
    expect(ziel.querySelector("#adv-emergency-auto")).toBeNull();
    (ziel.querySelector("#adv-emergency") as HTMLInputElement).click();
    await warten();
    expect(ziel.querySelector('[data-testid="legal-dialog"]')).not.toBeNull();
    expect(ziel.querySelector('[data-testid="legal-text"]')?.textContent).toContain("die Verantwortung liegt bei dir als sendender Station");
    expect(ziel.querySelector('[data-testid="legal-text"]')?.textContent).toContain("Patientendaten");
    expect(vi.mocked(saveSettings)).not.toHaveBeenCalled();
    (ziel.querySelector('[data-testid="legal-cancel"]') as HTMLElement).click();
    await warten();
    expect(ziel.querySelector('[data-testid="legal-dialog"]')).toBeNull();
    expect(get(settings)?.advanced?.emergency?.enabled).toBe(false);
    expect((ziel.querySelector("#adv-emergency") as HTMLInputElement).checked).toBe(false);
    expect(vi.mocked(saveSettings)).not.toHaveBeenCalled();
    unmount(c);
  });

  it("Notfallfunktionen: Bestätigen setzt enabled und legal_ack_at, dann erscheint der Automatik-Schalter", async () => {
    const c = mount(AdvancedPanel, { target: ziel });
    (ziel.querySelector("#adv-emergency") as HTMLInputElement).click();
    await warten();
    (ziel.querySelector('[data-testid="legal-confirm"]') as HTMLElement).click();
    await warten();
    const e = vi.mocked(saveSettings).mock.calls[0][0].advanced?.emergency;
    expect(e?.enabled).toBe(true);
    expect(e?.legal_ack_at).toBeGreaterThan(1_700_000_000);
    expect(e?.auto_accept_encryption).toBe(false);
    const auto = ziel.querySelector("#adv-emergency-auto") as HTMLInputElement;
    expect(auto.checked).toBe(false);
    auto.click();
    await warten();
    expect(get(settings)?.advanced?.emergency?.auto_accept_encryption).toBe(true);
    unmount(c);
  });

  it("Notfallfunktionen: Ausschalten speichert sofort ohne Dialog und schaltet die Automatik ab", async () => {
    const s = basis();
    s.advanced = { hamterm_mode: true, emergency: { enabled: true, legal_ack_at: 1_700_000_000, auto_accept_encryption: true } };
    loadSettings(s);
    const c = mount(AdvancedPanel, { target: ziel });
    (ziel.querySelector("#adv-emergency") as HTMLInputElement).click();
    await warten();
    expect(ziel.querySelector('[data-testid="legal-dialog"]')).toBeNull();
    const e = vi.mocked(saveSettings).mock.calls[0][0].advanced?.emergency;
    expect(e?.enabled).toBe(false);
    expect(e?.auto_accept_encryption).toBe(false);
    expect(e?.legal_ack_at).toBe(1_700_000_000);
    unmount(c);
  });

  it("Backup-Hinweis nur ohne Backup, Knopf führt zum Backup-Bereich", async () => {
    const s = basis();
    s.advanced = { hamterm_mode: true, emergency: { enabled: true, legal_ack_at: 1, auto_accept_encryption: false } };
    loadSettings(s);
    const c = mount(AdvancedPanel, { target: ziel });
    expect(ziel.querySelector('[data-testid="emg-backup-hint"]')?.textContent).toContain("Noch kein Backup");
    (ziel.querySelector('[data-testid="emg-backup-btn"]') as HTMLElement).click();
    await warten();
    expect(get(settingsPanel)).toBe("backup");
    unmount(c);
    markBackupDone();
    const c2 = mount(AdvancedPanel, { target: ziel });
    expect(ziel.querySelector('[data-testid="emg-backup-hint"]')).toBeNull();
    unmount(c2);
  });

  it("Gruppenschlüssel-Bereich nur bei eingeschalteten Notfallfunktionen", async () => {
    const c = mount(AdvancedPanel, { target: ziel });
    expect(ziel.querySelector('[data-testid="gk-panel"]')).toBeNull();
    unmount(c);
    const s = basis();
    s.advanced = { hamterm_mode: true, emergency: { enabled: true, legal_ack_at: 1, auto_accept_encryption: false } };
    loadSettings(s);
    const c2 = mount(AdvancedPanel, { target: ziel });
    await warten();
    expect(ziel.querySelector('[data-testid="gk-panel"]')).not.toBeNull();
    unmount(c2);
  });
});
