import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount, type Component } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  openUrl: vi.fn(() => Promise.resolve()),
  updateStatus: vi.fn(),
  updateCheck: vi.fn(),
  updateAck: vi.fn(),
  updateSkip: vi.fn(),
}));

import Titlebar from "./Titlebar.svelte";
import UpdateBar from "./UpdateBar.svelte";
import UpdateCard from "./settings/UpdateCard.svelte";
import { openUrl, updateAck, updateCheck, updateSkip, type Settings, type UpdateStatus } from "../lib/api";
import { setLang } from "../lib/i18n";
import { loadSettings, settings, settingsPanel, view } from "../lib/stores";
import { updateStatus } from "../lib/update";

const url = "https://github.com/OE2WAO/hamterm/releases/tag/v9.0.0";
const newer = { version: "9.0.0", notes: "### Neu\n- **Karte:** <i>größer</i>", url };
const stand = (o: Partial<UpdateStatus> = {}): UpdateStatus => ({ acknowledged: true, last_ok_ms: 1, newer, skipped: false, ...o });

describe("Update-Hinweis", () => {
  let ziel: HTMLElement;
  let c: ReturnType<typeof mount>;
  const zeigen = async (k: Component) => {
    ziel = document.createElement("div");
    c = mount(k, { target: ziel });
    await tick();
  };
  const klick = async (a: string) => {
    (ziel.querySelector(`[data-action="${a}"]`) as HTMLButtonElement).click();
    for (let i = 0; i < 8; i++) await tick();
  };
  beforeEach(() => {
    vi.clearAllMocks();
    setLang("de");
    loadSettings({ calls: [], ports: [], incoming: { accept: "all" }, ui: { theme: "system", lang: "de", date_format: "auto" } } as unknown as Settings);
    updateStatus.set(stand());
  });

  it("Titelleiste nennt die neue Version, der Klick öffnet „Über hamterm“; übersprungen bleibt sie still", async () => {
    await zeigen(Titlebar as Component);
    const knopf = () => ziel.querySelector<HTMLButtonElement>('[data-testid="update-pill"]');
    expect(knopf()?.textContent).toContain("9.0.0");
    knopf()?.click();
    expect(get(view)).toBe("settings");
    expect(get(settingsPanel)).toBe("about");
    updateStatus.set(stand({ skipped: true }));
    await tick();
    expect(knopf()).toBeNull();
    unmount(c);
  });

  it("Karte zeigt Neuerungen als Text, öffnet die Release-Seite und überspringt", async () => {
    vi.mocked(updateSkip).mockResolvedValue(stand({ skipped: true }));
    await zeigen(UpdateCard as Component);
    const text = ziel.querySelector('[data-testid="update-notes"]');
    expect(text?.textContent).toContain("Karte: <i>größer</i>");
    expect(text?.querySelector("i")).toBeNull();
    await klick("update-open");
    expect(openUrl).toHaveBeenCalledWith(url);
    await klick("update-skip");
    expect(updateSkip).toHaveBeenCalledWith("9.0.0");
    vi.mocked(updateSkip).mockResolvedValue(stand());
    await klick("update-skip");
    expect(updateSkip).toHaveBeenLastCalledWith(null);
    unmount(c);
  });

  it("„Jetzt prüfen“ meldet, wenn GitHub nicht erreichbar ist, und sonst den Stand", async () => {
    updateStatus.set(stand({ newer: null, last_ok_ms: null }));
    vi.mocked(updateCheck).mockRejectedValueOnce("upd_err_offline");
    await zeigen(UpdateCard as Component);
    await klick("update-check");
    expect(ziel.querySelector('[role="alert"]')?.textContent).toContain("GitHub ist nicht erreichbar");
    vi.mocked(updateCheck).mockResolvedValueOnce(stand({ newer: null }));
    await klick("update-check");
    expect(updateCheck).toHaveBeenLastCalledWith(true);
    expect(ziel.querySelector('[role="alert"]')).toBeNull();
    expect(ziel.querySelector('[data-testid="update-current"]')).not.toBeNull();
    unmount(c);
  });

  it("Frage beim ersten Start: „Ausschalten“ speichert und fragt GitHub nicht", async () => {
    updateStatus.set(stand({ acknowledged: false, newer: null, last_ok_ms: null }));
    vi.mocked(updateAck).mockResolvedValue(stand({ newer: null, last_ok_ms: null }));
    await zeigen(UpdateBar as Component);
    expect(ziel.textContent).toContain("GitHub");
    await klick("update-off");
    expect(get(settings)?.update?.check).toBe(false);
    expect(updateAck).toHaveBeenCalledTimes(1);
    expect(updateCheck).not.toHaveBeenCalled();
    unmount(c);
  });
});
