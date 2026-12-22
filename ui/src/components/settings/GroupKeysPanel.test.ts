import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  groupKeys: vi.fn(),
  createGroupKey: vi.fn(),
  deleteGroupKey: vi.fn(),
  exportGroupKey: vi.fn(),
  groupKeyQr: vi.fn(),
  groupKeyText: vi.fn(),
  importGroupKeyFile: vi.fn(),
  importGroupKeyText: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));

import GroupKeysPanel from "./GroupKeysPanel.svelte";
import * as api from "../../lib/api";
import { open, save } from "@tauri-apps/plugin-dialog";
import { setLang } from "../../lib/i18n";

const eintrag = { id: "091829fc", name: "Notfunk", created_ms: 1, file_name: "Notfunk.hamterm-group", readable: true };

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("GroupKeysPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.resetAllMocks();
    vi.mocked(api.groupKeys).mockResolvedValue([]);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  const btn = (act: string) => ziel.querySelector(`[data-act="${act}"]`) as HTMLButtonElement;

  it("leere Liste, Anlegen mit Name ruft das Backend und lädt neu", async () => {
    const c = mount(GroupKeysPanel, { target: ziel });
    await warten();
    expect(ziel.querySelector('[data-testid="gk-empty"]')).not.toBeNull();
    vi.mocked(api.createGroupKey).mockResolvedValue(eintrag);
    vi.mocked(api.groupKeys).mockResolvedValue([eintrag]);
    const name = ziel.querySelector("#gk-name") as HTMLInputElement;
    name.value = "Notfunk";
    name.dispatchEvent(new Event("input", { bubbles: true }));
    (ziel.querySelector("#gk-create") as HTMLElement).click();
    await warten();
    expect(api.createGroupKey).toHaveBeenCalledWith("Notfunk");
    expect(ziel.querySelector("[data-gk-name]")?.textContent).toBe("Notfunk");
    expect(ziel.querySelector('[data-testid="gk-status"]')?.textContent).toBe("Gruppenschlüssel angelegt");
    unmount(c);
  });

  it("Anlegen ohne Name zeigt Fehler und ruft nichts auf", async () => {
    const c = mount(GroupKeysPanel, { target: ziel });
    await warten();
    (ziel.querySelector("#gk-create") as HTMLElement).click();
    await warten();
    expect(api.createGroupKey).not.toHaveBeenCalled();
    expect(ziel.querySelector('[data-testid="gk-error"]')?.textContent).toBe("Bitte einen Namen eingeben");
    unmount(c);
  });

  it("Backend-Fehler beim Einlesen (schon vorhanden) wird angezeigt", async () => {
    const c = mount(GroupKeysPanel, { target: ziel });
    await warten();
    vi.mocked(api.importGroupKeyText).mockRejectedValue("Gruppenschlüssel schon vorhanden");
    const text = ziel.querySelector("#gk-text") as HTMLInputElement;
    text.value = "hamterm-group:v1:A:B:C";
    text.dispatchEvent(new Event("input", { bubbles: true }));
    (ziel.querySelector("#gk-import-text") as HTMLElement).click();
    await warten();
    expect(api.importGroupKeyText).toHaveBeenCalledWith("hamterm-group:v1:A:B:C");
    expect(ziel.querySelector('[data-testid="gk-error"]')?.textContent).toBe("Gruppenschlüssel schon vorhanden");
    unmount(c);
  });

  it("Datei einlesen und als Datei speichern nutzen die Dialoge", async () => {
    vi.mocked(api.groupKeys).mockResolvedValue([eintrag]);
    const c = mount(GroupKeysPanel, { target: ziel });
    await warten();
    vi.mocked(open).mockResolvedValue("C:\\x\\g.hamterm-group");
    vi.mocked(api.importGroupKeyFile).mockResolvedValue(eintrag);
    (ziel.querySelector("#gk-import-file") as HTMLElement).click();
    await warten();
    expect(api.importGroupKeyFile).toHaveBeenCalledWith("C:\\x\\g.hamterm-group");
    vi.mocked(save).mockResolvedValue("C:\\x\\out.hamterm-group");
    btn("save").click();
    await warten();
    expect(vi.mocked(save).mock.calls[0][0]?.defaultPath).toBe("Notfunk.hamterm-group");
    expect(api.exportGroupKey).toHaveBeenCalledWith("091829fc", "C:\\x\\out.hamterm-group");
    // Abbruch im Dialog: nichts aufrufen.
    vi.mocked(api.exportGroupKey).mockClear();
    vi.mocked(save).mockResolvedValue(null);
    btn("save").click();
    await warten();
    expect(api.exportGroupKey).not.toHaveBeenCalled();
    unmount(c);
  });

  it("QR-Code wird als Bild (data:-URL) gezeigt, nie als HTML eingefügt", async () => {
    vi.mocked(api.groupKeys).mockResolvedValue([eintrag]);
    vi.mocked(api.groupKeyQr).mockResolvedValue('<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>');
    const c = mount(GroupKeysPanel, { target: ziel });
    await warten();
    btn("qr").click();
    await warten();
    const img = ziel.querySelector('[data-testid="gk-qr"]') as HTMLImageElement;
    expect(img.tagName).toBe("IMG");
    expect(img.src.startsWith("data:image/svg+xml")).toBe(true);
    expect(ziel.querySelector("svg")).toBeNull();
    expect(ziel.querySelector("script")).toBeNull();
    btn("qr").click();
    await warten();
    expect(ziel.querySelector('[data-testid="gk-qr"]')).toBeNull();
    unmount(c);
  });

  it("Text kopieren schreibt in die Zwischenablage, Löschen fragt nach", async () => {
    vi.mocked(api.groupKeys).mockResolvedValue([eintrag]);
    vi.mocked(api.groupKeyText).mockResolvedValue("hamterm-group:v1:X:Y:Z");
    const write = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { value: { writeText: write }, configurable: true });
    const c = mount(GroupKeysPanel, { target: ziel });
    await warten();
    btn("copy").click();
    await warten();
    expect(write).toHaveBeenCalledWith("hamterm-group:v1:X:Y:Z");
    expect(ziel.querySelector('[data-testid="gk-status"]')?.textContent).toBe("Text kopiert");
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
    btn("delete").click();
    await warten();
    expect(api.deleteGroupKey).not.toHaveBeenCalled();
    expect(confirm.mock.calls[0][0]).toContain("Notfunk");
    confirm.mockReturnValue(true);
    vi.mocked(api.groupKeys).mockResolvedValue([]);
    btn("delete").click();
    await warten();
    expect(api.deleteGroupKey).toHaveBeenCalledWith("091829fc");
    expect(ziel.querySelector('[data-testid="gk-empty"]')).not.toBeNull();
    confirm.mockRestore();
    unmount(c);
  });

  it("nicht lesbare Schlüssel sind markiert, Nutzen gesperrt, Löschen und Neu-Einlesen möglich", async () => {
    vi.mocked(api.groupKeys).mockResolvedValue([{ ...eintrag, readable: false }]);
    const c = mount(GroupKeysPanel, { target: ziel });
    await warten();
    expect(ziel.querySelector('[data-testid="gk-unreadable"]')?.textContent).toContain("nicht lesbar");
    expect(btn("save").disabled).toBe(true);
    expect(btn("qr").disabled).toBe(true);
    expect(btn("copy").disabled).toBe(true);
    expect(btn("delete").disabled).toBe(false);
    unmount(c);
  });
});
