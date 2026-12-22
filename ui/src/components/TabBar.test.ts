import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({
  disconnect: vi.fn(() => Promise.resolve()),
  stationInfo: vi.fn(() => Promise.reject("x")),
}));

import TabBar from "./TabBar.svelte";
import { disconnect } from "../lib/api";
import { setLang } from "../lib/i18n";
import { mailState } from "../lib/mail";
import type { MailStatus } from "../lib/api";
import { activeSession, applyEvent, lastError, requestDisconnect, resetTerminal, sessions } from "../lib/stores";

const oeffnen = (id: number) =>
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO", remote: `OE1AB-${id}`, port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });

describe("TabBar", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    [1, 2, 3].forEach(oeffnen);
  });

  it("Strg+Umschalt+Pfeil verschiebt den Tab, Fokus bleibt darauf", async () => {
    const ziel = document.body.appendChild(document.createElement("div"));
    const c = mount(TabBar, { target: ziel });
    flushSync();
    const tab = (id: number) => ziel.querySelector(`.tab[data-id="${id}"] .tab-main`) as HTMLButtonElement;
    tab(1).focus();
    tab(1).dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
    flushSync();
    await Promise.resolve();
    expect(get(sessions).map((s) => s.id)).toEqual([2, 1, 3]);
    expect([...ziel.querySelectorAll(".tab")].map((t) => (t as HTMLElement).dataset.id)).toEqual(["2", "1", "3"]);
    expect(document.activeElement).toBe(tab(1));
    // Ohne Strg+Umschalt: nichts.
    tab(1).dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    flushSync();
    expect(get(sessions).map((s) => s.id)).toEqual([2, 1, 3]);
    unmount(c);
  });

  it("ein Klick ohne Ziehen wählt den Tab", () => {
    const ziel = document.body.appendChild(document.createElement("div"));
    const c = mount(TabBar, { target: ziel });
    flushSync();
    const b = ziel.querySelector('.tab[data-id="3"] .tab-main') as HTMLButtonElement;
    b.dispatchEvent(new PointerEvent("pointerdown", { button: 0, clientX: 10, bubbles: true }));
    b.dispatchEvent(new PointerEvent("pointerup", { button: 0, clientX: 11, bubbles: true }));
    b.click();
    flushSync();
    expect(get(activeSession)).toBe(3);
    expect(get(sessions).map((s) => s.id)).toEqual([1, 2, 3]);
    unmount(c);
  });

  it("Tab der Funk-Mail-Sitzung heißt „Mail · <Box>“, danach wieder Rufzeichen", () => {
    const ziel = document.body.appendChild(document.createElement("div"));
    const c = mount(TabBar, { target: ziel });
    mailState.set({ radio_session: 2, radio_box: "OE2XZR" } as unknown as MailStatus);
    flushSync();
    const name = (id: number) => ziel.querySelector(`.tab[data-id="${id}"] .tab-call`)!.textContent;
    expect(name(2)).toBe("Mail · OE2XZR");
    expect(name(1)).toBe("OE1AB-1");
    mailState.set({ radio_session: null, radio_box: "OE2XZR" } as unknown as MailStatus);
    flushSync();
    expect(name(2)).toBe("OE1AB-2");
    void unmount(c);
  });

  it("scheitert das Trennen, verschwindet „wird getrennt“ wieder", async () => {
    vi.mocked(disconnect).mockRejectedValueOnce("nicht verbunden");
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    requestDisconnect(1);
    expect(get(sessions)[0].disconnecting).toBe(true);
    await Promise.resolve();
    await Promise.resolve();
    expect(get(sessions)[0].disconnecting).toBe(false);
    expect(get(lastError)).toBe("nicht verbunden");
  });

  it("Tooltip nennt die F-Taste des Tabs (nach dem Verschieben die neue)", () => {
    const ziel = document.body.appendChild(document.createElement("div"));
    const c = mount(TabBar, { target: ziel });
    flushSync();
    const titel = (id: number) => (ziel.querySelector(`.tab[data-id="${id}"] .tab-main`) as HTMLElement).title;
    expect(titel(1)).toMatch(/^Taste F1 · /);
    expect(titel(3)).toMatch(/^Taste F3 · /);
    const tab = ziel.querySelector('.tab[data-id="1"] .tab-main') as HTMLButtonElement;
    tab.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
    flushSync();
    expect(titel(1)).toMatch(/^Taste F2 · /);
    expect(titel(2)).toMatch(/^Taste F1 · /);
    unmount(c);
  });

  it("X trennt, zeigt dann „erneut = sofort trennen“ und schließt erst den getrennten Tab", async () => {
    vi.mocked(disconnect).mockClear();
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    const ziel = document.body.appendChild(document.createElement("div"));
    const c = mount(TabBar, { target: ziel });
    flushSync();
    const x = () => ziel.querySelector('.tab[data-id="1"] .tab-x') as HTMLButtonElement;
    expect(x().title).toBe("Trennen (Strg+D)");
    x().click();
    flushSync();
    expect(disconnect).toHaveBeenCalledTimes(1);
    expect(x().title).toContain("erneut = sofort trennen");
    x().click();
    flushSync();
    expect(disconnect).toHaveBeenCalledTimes(2);
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    flushSync();
    expect(x().title).toBe("Tab schließen");
    expect(get(sessions)[0].disconnecting).toBe(false);
    x().click();
    flushSync();
    expect(disconnect).toHaveBeenCalledTimes(2);
    expect(get(sessions).some((s) => s.id === 1)).toBe(false);
    unmount(c);
  });
});
