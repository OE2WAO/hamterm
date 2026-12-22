import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  exportCall: vi.fn(),
  previewCallImport: vi.fn(),
  importCall: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));
vi.mock("../../lib/stores", async (orig) => ({
  ...(await orig<typeof import("../../lib/stores")>()),
  reloadAfterRestore: vi.fn(() => Promise.resolve()),
}));
vi.mock("../../lib/mail", async (orig) => ({
  ...(await orig<typeof import("../../lib/mail")>()),
  refreshMailOverview: vi.fn(),
}));

import CallExportDialog from "./CallExportDialog.svelte";
import CallImportDialog, { importReport } from "./CallImportDialog.svelte";
import { save, open } from "@tauri-apps/plugin-dialog";
import { exportCall, importCall, previewCallImport, type CallMoveCounts } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { reloadAfterRestore } from "../../lib/stores";
import { refreshMailOverview } from "../../lib/mail";

const zahlen = (o: Partial<CallMoveCounts> = {}): CallMoveCounts => ({
  contacts: 4,
  logins: 3,
  log: 120,
  mails: 850,
  boards: 0,
  station_key: true,
  ...o,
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
const klick = (el: Element | null) => (el as HTMLElement).click();

describe("CallExportDialog", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(exportCall).mockReset();
    vi.mocked(save).mockReset();
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("is locked with a hint when there are unsaved changes", async () => {
    const c = mount(CallExportDialog, { target: ziel, props: { call: "OE2WAO", unsaved: true } });
    await warten();
    expect((ziel.querySelector("[data-cm-export]") as HTMLButtonElement).disabled).toBe(true);
    expect(ziel.textContent).toContain("Erst speichern, dann exportieren");
    unmount(c);
  });

  it("password confirmation must match, then saves and reports the counts", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/OE2WAO.hamterm-call");
    vi.mocked(exportCall).mockResolvedValue(zahlen());
    const c = mount(CallExportDialog, { target: ziel, props: { call: "OE2WAO", unsaved: false } });
    await warten();
    klick(ziel.querySelector("[data-cm-export]"));
    await warten();
    eingabe(ziel.querySelector("#cm-pw"), "geheim123");
    eingabe(ziel.querySelector("#cm-pw2"), "anders123");
    klick(ziel.querySelector("[data-cm-export-go]"));
    await warten();
    expect(ziel.querySelector("[data-cm-error]")?.textContent).toContain("stimmen nicht überein");
    expect(exportCall).not.toHaveBeenCalled();
    eingabe(ziel.querySelector("#cm-pw2"), "geheim123");
    klick(ziel.querySelector("[data-cm-export-go]"));
    await warten();
    expect(save).toHaveBeenCalledWith(
      expect.objectContaining({ defaultPath: "OE2WAO.hamterm-call", filters: [expect.objectContaining({ extensions: ["hamterm-call"] })] }),
    );
    expect(exportCall).toHaveBeenCalledWith("OE2WAO", "C:/x/OE2WAO.hamterm-call", "geheim123");
    expect(ziel.querySelector("[data-cm-result]")?.textContent).toContain(
      "Exportiert: Stationsschlüssel, 3 Anmeldungen, 4 Kontakte, 120 Logbucheinträge, 850 Mails",
    );
    unmount(c);
  });

  it("names a missing station key", async () => {
    vi.mocked(save).mockResolvedValue("C:/x/OE2WAO.hamterm-call");
    vi.mocked(exportCall).mockResolvedValue(zahlen({ station_key: false }));
    const c = mount(CallExportDialog, { target: ziel, props: { call: "OE2WAO", unsaved: false } });
    await warten();
    klick(ziel.querySelector("[data-cm-export]"));
    await warten();
    eingabe(ziel.querySelector("#cm-pw"), "geheim123");
    eingabe(ziel.querySelector("#cm-pw2"), "geheim123");
    klick(ziel.querySelector("[data-cm-export-go]"));
    await warten();
    expect(ziel.querySelector("[data-cm-result]")?.textContent).toContain("Exportiert: kein Stationsschlüssel, 3 Anmeldungen");
    unmount(c);
  });

  it("rejects a short password", async () => {
    const c = mount(CallExportDialog, { target: ziel, props: { call: "OE2WAO", unsaved: false } });
    await warten();
    klick(ziel.querySelector("[data-cm-export]"));
    await warten();
    eingabe(ziel.querySelector("#cm-pw"), "kurz");
    eingabe(ziel.querySelector("#cm-pw2"), "kurz");
    klick(ziel.querySelector("[data-cm-export-go]"));
    await warten();
    expect(ziel.querySelector("[data-cm-error]")?.textContent).toContain("mindestens 8");
    expect(exportCall).not.toHaveBeenCalled();
    unmount(c);
  });
});

describe("CallImportDialog", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(previewCallImport).mockReset();
    vi.mocked(importCall).mockReset();
    vi.mocked(open).mockReset();
    vi.mocked(reloadAfterRestore).mockClear();
    vi.mocked(refreshMailOverview).mockClear();
    importReport.set(null);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  async function bisVorschau(onports = vi.fn(), onimported = vi.fn()) {
    const c = mount(CallImportDialog, { target: ziel, props: { unsaved: false, onports, onimported } });
    await warten();
    klick(ziel.querySelector("[data-cm-import]"));
    await warten();
    eingabe(ziel.querySelector("#cm-ipw"), "geheim123");
    await warten();
    klick(ziel.querySelector("[data-cm-check]"));
    await warten();
    return c;
  }

  it("is locked while there are unsaved changes", async () => {
    const c = mount(CallImportDialog, { target: ziel, props: { unsaved: true, onports: vi.fn() } });
    await warten();
    expect((ziel.querySelector("[data-cm-import]") as HTMLButtonElement).disabled).toBe(true);
    unmount(c);
  });

  it("shows the replace warning with numbers only when the call exists", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/OE2WAO.hamterm-call");
    vi.mocked(previewCallImport).mockResolvedValue({
      call: "OE2WAO", created: "2026-12-01", app_version: "0.8.2", incoming: zahlen(), existing: zahlen({ mails: 7, log: 8, logins: 2 }),
    });
    const c = await bisVorschau();
    expect(previewCallImport).toHaveBeenCalledWith("C:/x/OE2WAO.hamterm-call", "geheim123");
    const warn = ziel.querySelector("[data-cm-replace-warn]")?.textContent ?? "";
    expect(warn).toContain(
      "OE2WAO gibt es hier schon. Ersetzen löscht hier: 7 Mails, 8 Logbucheinträge, 2 Anmeldungen, der Stationsschlüssel wird ggf. abgelöst (nie gelöscht). Mails sind in der Sicherung nicht enthalten.",
    );
    expect(ziel.querySelector("[data-cm-do]")?.textContent).toContain("Ersetzen");
    unmount(c);
  });

  it("no warning and 'Importieren' for a new call", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/a.hamterm-call");
    vi.mocked(previewCallImport).mockResolvedValue({
      call: "OE2NEU", created: "2026-12-01T10:00:00+01:00", app_version: "0.8.2", incoming: zahlen({ boards: 5 }), existing: null,
    });
    const c = await bisVorschau();
    expect(ziel.querySelector("[data-cm-replace-warn]")).toBeNull();
    expect(ziel.querySelector("[data-cm-do]")?.textContent).toContain("Importieren");
    expect(ziel.querySelector("[data-cm-preview]")?.textContent).toContain(
      "OE2NEU, erstellt am 01.12.2026 (hamterm 0.8.2): Stationsschlüssel, 3 Anmeldungen, 4 Kontakte, 120 Logbucheinträge, 850 Mails, 5 Rubriken",
    );
    unmount(c);
  });

  it("preview names a missing station key", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/a.hamterm-call");
    vi.mocked(previewCallImport).mockResolvedValue({
      call: "OE2NEU", created: "kaputt", app_version: "0.8.2", incoming: zahlen({ station_key: false }), existing: null,
    });
    const c = await bisVorschau();
    const text = ziel.querySelector("[data-cm-preview]")?.textContent ?? "";
    expect(text).toContain("erstellt am kaputt");
    expect(text).toContain("kein Stationsschlüssel");
    unmount(c);
  });

  it("reloads after import and offers 'Ports zuordnen' when needed", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/a.hamterm-call");
    vi.mocked(previewCallImport).mockResolvedValue({
      call: "OE2NEU", created: "2026-12-01", app_version: "0.8.2", incoming: zahlen(), existing: null,
    });
    vi.mocked(importCall).mockResolvedValue({
      call: "OE2NEU", replaced: false, counts: zahlen(), safety: "C:/s/x.htbak", needs_ports: true, notes: ["Hinweis eins"],
    });
    const onports = vi.fn();
    const onimported = vi.fn();
    const c = await bisVorschau(onports, onimported);
    klick(ziel.querySelector("[data-cm-do]"));
    await warten();
    expect(importCall).toHaveBeenCalledWith("C:/x/a.hamterm-call", "geheim123");
    expect(onimported).toHaveBeenCalledTimes(1);
    expect(reloadAfterRestore).toHaveBeenCalled();
    expect(refreshMailOverview).toHaveBeenCalled();
    const res = ziel.querySelector("[data-cm-result]")?.textContent ?? "";
    expect(res).toContain("OE2NEU importiert. Sicherung vorher: C:/s/x.htbak");
    expect(res).toContain("Hinweis eins");
    klick(ziel.querySelector("[data-cm-ports]"));
    expect(onports).toHaveBeenCalledWith("OE2NEU");
    unmount(c);
  });

  it("result survives the instance swap after reloading the settings until closed or a new import", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/a.hamterm-call");
    vi.mocked(previewCallImport).mockResolvedValue({
      call: "OE2NEU", created: "2026-12-01", app_version: "0.8.2", incoming: zahlen(), existing: null,
    });
    vi.mocked(importCall).mockResolvedValue({
      call: "OE2NEU", replaced: false, counts: zahlen(), safety: "C:/s/x.htbak", needs_ports: false, notes: [],
    });
    const c = await bisVorschau();
    klick(ziel.querySelector("[data-cm-do]"));
    await warten();
    // Erstes Rufzeichen: die Station-Seite ersetzt die Instanz durch die in der Liste.
    unmount(c);
    ziel.innerHTML = "";
    const d = mount(CallImportDialog, { target: ziel, props: { unsaved: false, onports: vi.fn() } });
    await warten();
    expect(ziel.querySelector("[data-cm-result]")?.textContent).toContain("OE2NEU importiert");
    // Schließen blendet es aus.
    klick(ziel.querySelector("[data-cm-result-close]"));
    await warten();
    expect(ziel.querySelector("[data-cm-result]")).toBeNull();
    // Ein neuer Import räumt es ebenfalls weg.
    importReport.set({ call: "OE2NEU", replaced: false, counts: zahlen(), safety: "x", needs_ports: false, notes: [] });
    await warten();
    expect(ziel.querySelector("[data-cm-result]")).not.toBeNull();
    klick(ziel.querySelector("[data-cm-import]"));
    await warten();
    expect(ziel.querySelector("[data-cm-result]")).toBeNull();
    unmount(d);
  });

  it("no ports button without needs_ports; errors are shown verbatim", async () => {
    vi.mocked(open).mockResolvedValue("C:/x/a.hamterm-call");
    vi.mocked(previewCallImport).mockRejectedValue(new Error("Falsches Passwort oder Datei beschädigt."));
    const c = await bisVorschau();
    expect(ziel.querySelector("[data-cm-error]")?.textContent).toBe("Falsches Passwort oder Datei beschädigt.");
    expect(ziel.querySelector("[data-cm-ports]")).toBeNull();
    unmount(c);
  });
});
