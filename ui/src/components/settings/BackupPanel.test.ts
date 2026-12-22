import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  getSettings: vi.fn(),
  createBackup: vi.fn(() => Promise.resolve({ skipped_group_keys: 0, notes: [] })),
  inspectBackup: vi.fn(),
  restoreBackup: vi.fn(),
  listSafetyBackups: vi.fn(() => Promise.resolve([])),
  openDataFolder: vi.fn(() => Promise.resolve()),
  vaultAvailable: vi.fn(() => Promise.resolve(true)),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));

import BackupPanel from "./BackupPanel.svelte";
import { save, open } from "@tauri-apps/plugin-dialog";
import { createBackup, getSettings, inspectBackup, restoreBackup, vaultAvailable, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { backupDone, loadSettings, notice } from "../../lib/stores";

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
function eingabe(el: Element | null, v: string) {
  const i = el as HTMLInputElement;
  i.value = v;
  i.dispatchEvent(new Event("input", { bubbles: true }));
}

describe("BackupPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(createBackup).mockReset().mockResolvedValue({ skipped_group_keys: 0, notes: [] });
    vi.mocked(inspectBackup).mockReset();
    vi.mocked(restoreBackup).mockReset();
    vi.mocked(save).mockReset();
    vi.mocked(open).mockReset();
    vi.mocked(vaultAvailable).mockResolvedValue(true);
    vi.mocked(getSettings).mockReset().mockResolvedValue(basis());
    notice.set(null);
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("protection on by default; switched off: no passwords, station key stays", async () => {
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    const schutz = ziel.querySelector("#bk-protect") as HTMLInputElement;
    expect(schutz.checked).toBe(true);
    expect(ziel.querySelector("#bk-pw")).not.toBeNull();
    expect((ziel.querySelector("#bk-part-secrets") as HTMLInputElement).disabled).toBe(false);
    expect((ziel.querySelector("#bk-part-station_key") as HTMLInputElement).checked).toBe(true);
    schutz.click();
    await warten();
    expect(ziel.querySelector("#bk-pw")).toBeNull();
    const sec = ziel.querySelector("#bk-part-secrets") as HTMLInputElement;
    expect(sec.disabled).toBe(true);
    expect(sec.checked).toBe(false);
    expect((ziel.querySelector("#bk-part-station_key") as HTMLInputElement).disabled).toBe(false);
    expect(ziel.textContent).toContain("Passwörter werden nur in einer mit Passwort geschützten Sicherung gespeichert");
    expect(ziel.textContent).toContain("enthält keine Passwörter, aber den Stationsschlüssel");
    unmount(c);
  });

  it("protected backup needs a password", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/b.htbak");
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(createBackup).not.toHaveBeenCalled();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Passwort vergeben");
    unmount(c);
  });

  it("station key part needs a callsign", async () => {
    loadSettings({ ...basis(), calls: [] });
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    expect((ziel.querySelector("#bk-part-station_key") as HTMLInputElement).disabled).toBe(true);
    unmount(c);
  });

  it("secrets disabled when the vault is unavailable", async () => {
    vi.mocked(vaultAvailable).mockResolvedValue(false);
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    eingabe(ziel.querySelector("#bk-pw"), "geheim");
    await warten();
    expect((ziel.querySelector("#bk-part-secrets") as HTMLInputElement).disabled).toBe(true);
    unmount(c);
  });

  it("password mismatch shows error and does not call create_backup", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/b.htbak");
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    eingabe(ziel.querySelector("#bk-pw"), "eins");
    eingabe(ziel.querySelector("#bk-pw2"), "zwei");
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(createBackup).not.toHaveBeenCalled();
    expect(ziel.querySelector(".form-error")).not.toBeNull();
    unmount(c);
  });

  it("create warns when group keys had to be left out", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/b.htbak");
    vi.mocked(createBackup).mockResolvedValue({ skipped_group_keys: 2, notes: ["Kein Stationsschlüssel für OE1XYZ – nicht gesichert"] });
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    eingabe(ziel.querySelector("#bk-pw"), "geheim");
    eingabe(ziel.querySelector("#bk-pw2"), "geheim");
    await warten();
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(get(notice)?.key).toBe("bk_created_skipped");
    expect(get(notice)?.vars?.count).toBe("2");
    expect(ziel.querySelector("[data-bk-create-note]")?.textContent).toContain("OE1XYZ");
    unmount(c);
  });

  it("marks the backup as done only when the secrets part was included", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/b.htbak");
    localStorage.clear();
    let c = mount(BackupPanel, { target: ziel });
    await warten();
    // Ohne Schutz und ohne Stationsschlüssel: Erinnerung bleibt.
    (ziel.querySelector("#bk-protect") as HTMLInputElement).click();
    await warten();
    (ziel.querySelector("#bk-part-station_key") as HTMLInputElement).click();
    await warten();
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(createBackup).toHaveBeenCalledWith(["settings", "stations", "log", "aprs"], null, "C:/x/b.htbak");
    expect(backupDone()).toBe(false);
    unmount(c);
    // Ohne Schutz mit Stationsschlüssel: erledigt.
    ziel.innerHTML = "";
    c = mount(BackupPanel, { target: ziel });
    await warten();
    (ziel.querySelector("#bk-protect") as HTMLInputElement).click();
    await warten();
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(createBackup).toHaveBeenLastCalledWith(["settings", "stations", "log", "aprs", "station_key"], null, "C:/x/b.htbak");
    expect(backupDone()).toBe(true);
    unmount(c);
    localStorage.clear();
    // Mit Passwort, Passwörter und Schlüssel abgewählt: nicht erledigt.
    ziel.innerHTML = "";
    c = mount(BackupPanel, { target: ziel });
    await warten();
    eingabe(ziel.querySelector("#bk-pw"), "geheim");
    eingabe(ziel.querySelector("#bk-pw2"), "geheim");
    await warten();
    (ziel.querySelector("#bk-part-secrets") as HTMLInputElement).click();
    (ziel.querySelector("#bk-part-station_key") as HTMLInputElement).click();
    await warten();
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(backupDone()).toBe(false);
    unmount(c);
    // Mit Passwörtern: erledigt.
    ziel.innerHTML = "";
    c = mount(BackupPanel, { target: ziel });
    await warten();
    eingabe(ziel.querySelector("#bk-pw"), "geheim");
    eingabe(ziel.querySelector("#bk-pw2"), "geheim");
    await warten();
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(createBackup).toHaveBeenLastCalledWith(["settings", "stations", "log", "aprs", "secrets", "station_key"], "geheim", "C:/x/b.htbak");
    expect(backupDone()).toBe(true);
    unmount(c);
  });

  it("create calls command with chosen parts and path", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/b.htbak");
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    (ziel.querySelector("#bk-part-log") as HTMLInputElement).click();
    eingabe(ziel.querySelector("#bk-pw"), "geheim");
    eingabe(ziel.querySelector("#bk-pw2"), "geheim");
    await warten();
    (ziel.querySelector("[data-bk-create]") as HTMLButtonElement).click();
    await warten();
    expect(createBackup).toHaveBeenCalledWith(["settings", "stations", "aprs", "secrets", "station_key"], "geheim", "C:/x/b.htbak");
    expect((ziel.querySelector("#bk-pw") as HTMLInputElement).value).toBe("");
    expect(get(notice)?.key).toBe("bk_created");
    unmount(c);
  });

  it("inspect asks for password on PASSWORD_REQUIRED", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/b.htbak");
    vi.mocked(inspectBackup).mockRejectedValueOnce("PASSWORD_REQUIRED");
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    (ziel.querySelector("[data-bk-pick]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector("#bk-rpw")).not.toBeNull();
    expect(ziel.querySelector("[data-bk-restore]")).toBeNull();
    vi.mocked(inspectBackup).mockResolvedValueOnce({
      encrypted: true,
      created: "2026-11-23T10:00:00",
      app_version: "0.2.0",
      parts: ["settings", "secrets"],
    });
    eingabe(ziel.querySelector("#bk-rpw"), "pw");
    await warten();
    (ziel.querySelector("[data-bk-inspect]") as HTMLButtonElement).click();
    await warten();
    expect(inspectBackup).toHaveBeenLastCalledWith("C:/x/b.htbak", "pw");
    expect(ziel.querySelector("[data-bk-restore]")).not.toBeNull();
    unmount(c);
  });

  it("keeps the password field after a failed attempt", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/b.htbak");
    vi.mocked(inspectBackup).mockRejectedValueOnce("PASSWORD_REQUIRED");
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    (ziel.querySelector("[data-bk-pick]") as HTMLButtonElement).click();
    await warten();
    vi.mocked(inspectBackup).mockRejectedValueOnce("Falsches Passwort");
    eingabe(ziel.querySelector("#bk-rpw"), "falsch");
    await warten();
    (ziel.querySelector("[data-bk-inspect]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector("#bk-rpw")).not.toBeNull();
    expect((ziel.querySelector("#bk-rpw") as HTMLInputElement).value).toBe("");
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Falsches Passwort");
    unmount(c);
  });

  async function bereit() {
    vi.mocked(open).mockResolvedValue("C:/x/b.htbak");
    vi.mocked(inspectBackup).mockResolvedValue({
      encrypted: false,
      created: "2026-11-23T10:00:00",
      app_version: "0.2.0",
      parts: ["settings", "stations"],
    });
    (ziel.querySelector("[data-bk-pick]") as HTMLButtonElement).click();
    await warten();
  }

  it("restore shows safety path on success", async () => {
    vi.mocked(restoreBackup).mockResolvedValue({ safety: "C:/data/backups/vor-einspielen.htbak", notes: [] });
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    await bereit();
    (ziel.querySelector("[data-bk-restore]") as HTMLButtonElement).click();
    await warten();
    expect(restoreBackup).toHaveBeenCalledWith("C:/x/b.htbak", null, ["settings", "stations"]);
    expect(get(notice)?.key).toBe("bk_restored");
    expect(get(notice)?.vars.path).toBe("C:/data/backups/vor-einspielen.htbak");
    expect(getSettings).toHaveBeenCalled();
    unmount(c);
  });

  it("restore offers the APRS messages part", async () => {
    vi.mocked(restoreBackup).mockResolvedValue({ safety: "C:/data/backups/vor-einspielen.htbak", notes: [] });
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    vi.mocked(open).mockResolvedValue("C:/x/b.htbak");
    vi.mocked(inspectBackup).mockResolvedValue({
      encrypted: false,
      created: "2026-12-19T10:00:00",
      app_version: "0.9.5",
      parts: ["settings", "aprs"],
    });
    (ziel.querySelector("[data-bk-pick]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.textContent).toContain("APRS-Nachrichten");
    (ziel.querySelector("[data-bk-restore]") as HTMLButtonElement).click();
    await warten();
    expect(restoreBackup).toHaveBeenCalledWith("C:/x/b.htbak", null, ["settings", "aprs"]);
    unmount(c);
  });

  it("restore shows notes about dropped ports", async () => {
    vi.mocked(restoreBackup).mockResolvedValue({
      safety: "C:/data/backups/vor-einspielen.htbak",
      notes: ["Port „AGW“ (Kennung 2, Art „agwpe“) nicht lesbar, verworfen: x"],
    });
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    await bereit();
    (ziel.querySelector("[data-bk-restore]") as HTMLButtonElement).click();
    await warten();
    const n = ziel.querySelector("[data-bk-restore-note]");
    expect(n?.textContent).toContain("agwpe");
    unmount(c);
  });

  it("restore without vault leaves out secrets", async () => {
    vi.mocked(vaultAvailable).mockResolvedValue(false);
    vi.mocked(open).mockResolvedValue("C:/x/b.htbak");
    vi.mocked(inspectBackup).mockRejectedValueOnce("PASSWORD_REQUIRED");
    vi.mocked(restoreBackup).mockResolvedValue({ safety: "C:/data/backups/vor-einspielen.htbak", notes: [] });
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    (ziel.querySelector("[data-bk-pick]") as HTMLButtonElement).click();
    await warten();
    vi.mocked(inspectBackup).mockResolvedValueOnce({
      encrypted: true,
      created: "2026-11-23T10:00:00",
      app_version: "0.2.0",
      parts: ["settings", "stations", "secrets"],
    });
    eingabe(ziel.querySelector("#bk-rpw"), "pw");
    await warten();
    (ziel.querySelector("[data-bk-inspect]") as HTMLButtonElement).click();
    await warten();
    const sec = ziel.querySelector("#bk-rpart-secrets") as HTMLInputElement;
    expect(sec.disabled).toBe(true);
    expect(sec.checked).toBe(false);
    (ziel.querySelector("[data-bk-restore]") as HTMLButtonElement).click();
    await warten();
    expect(restoreBackup).toHaveBeenCalledWith("C:/x/b.htbak", "pw", ["settings", "stations"]);
    unmount(c);
  });

  it("failed restore of an encrypted backup forgets the password", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/b.htbak");
    vi.mocked(inspectBackup).mockRejectedValueOnce("PASSWORD_REQUIRED");
    vi.mocked(restoreBackup).mockRejectedValue("Bitte zuerst alle Verbindungen trennen");
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    (ziel.querySelector("[data-bk-pick]") as HTMLButtonElement).click();
    await warten();
    vi.mocked(inspectBackup).mockResolvedValueOnce({
      encrypted: true,
      created: "2026-11-23T10:00:00",
      app_version: "0.2.0",
      parts: ["settings"],
    });
    eingabe(ziel.querySelector("#bk-rpw"), "pw");
    await warten();
    (ziel.querySelector("[data-bk-inspect]") as HTMLButtonElement).click();
    await warten();
    (ziel.querySelector("[data-bk-restore]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Bitte zuerst alle Verbindungen trennen");
    // Das gemerkte Passwort ist weg: erneut eingeben statt still weiterverwenden.
    expect(ziel.querySelector("[data-bk-restore]")).toBeNull();
    expect(ziel.querySelector("#bk-rpw")).not.toBeNull();
    unmount(c);
  });

  it("restore error is shown", async () => {
    vi.mocked(restoreBackup).mockRejectedValue("Bitte zuerst alle Verbindungen trennen");
    const c = mount(BackupPanel, { target: ziel });
    await warten();
    await bereit();
    (ziel.querySelector("[data-bk-restore]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Bitte zuerst alle Verbindungen trennen");
    unmount(c);
  });
});
