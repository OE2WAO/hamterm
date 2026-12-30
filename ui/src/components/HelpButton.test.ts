import { beforeEach, describe, expect, it, vi } from "vitest";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({ openUrl: vi.fn(() => Promise.resolve()) }));

import HelpButton from "./HelpButton.svelte";
import Titlebar from "./Titlebar.svelte";
import { openUrl } from "../lib/api";
import { helpUrl, portPage, viewPage } from "../lib/help";
import pages from "../lib/helpPages.json";
import { setLang } from "../lib/i18n";
import { lastError, settingsPanel, view } from "../lib/stores";
import { monitorTab } from "../lib/trace";

const alle = [...Object.values(pages.views), pages.trace, ...Object.values(pages.settings), ...Object.values(pages.dialogs), ...Object.values(pages.ports), pages.kenwood];

describe("Hilfe-Knopf", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    vi.mocked(openUrl).mockReset().mockResolvedValue(undefined);
    lastError.set(null);
    settingsPanel.set("station");
    view.set("terminal");
    monitorTab.set(null);
  });

  it.each([...new Set(alle)])("Seite und Sprungmarke gibt es in allen Sprachen des Handbuchs: %s", (page) => {
    const [path, anchor] = page.split("#");
    for (const l of ["de", "en", "it"]) {
      const datei = resolve("../docs/handbook", l, path.endsWith("/") ? `${path}index.md` : `${path}.md`);
      expect(existsSync(datei), datei).toBe(true);
      if (anchor) expect(readFileSync(datei, "utf8")).toContain(`{#${anchor}}`);
    }
  });

  it("Adresse: jede Handbuchsprache ihre eigene, alle anderen englisch", () => {
    expect(helpUrl("ports/", "de")).toBe("https://oe2wao.github.io/hamterm/de/ports/");
    expect(helpUrl("ports/modems#second", "en")).toBe("https://oe2wao.github.io/hamterm/en/ports/modems.html#second");
    expect(helpUrl("contacts/log", "it")).toBe("https://oe2wao.github.io/hamterm/it/contacts/log.html");
    for (const l of ["es", "fr"] as const) expect(helpUrl("contacts/log", l)).toBe("https://oe2wao.github.io/hamterm/en/contacts/log.html");
  });

  it("Seite zur Ansicht und zur Port-Art", () => {
    expect(viewPage("settings", "ports", false)).toBe("ports/");
    expect(viewPage("settings", "winlink", false)).toBe("mail/");
    expect(viewPage("monitor", "ports", false)).toBe("monitor/");
    expect(viewPage("monitor", "ports", true)).toBe("monitor/trace");
    expect(portPage("kiss_serial", "none")).toBe("ports/kiss-serial");
    expect(portPage("kiss_serial", "kenwood_tn")).toBe("ports/kenwood");
    expect(portPage("axudp", "kenwood")).toBe("ports/axudp");
  });

  it("in der Titelleiste folgt er der offenen Ansicht", async () => {
    const target = document.body.appendChild(document.createElement("div"));
    const c = mount(Titlebar, { target });
    const knopf = () => target.querySelector("[data-help]") as HTMLButtonElement;
    flushSync();
    expect(knopf().dataset.help).toBe("terminal/");
    view.set("settings");
    settingsPanel.set("map");
    await tick();
    expect(knopf().dataset.help).toBe("aprs/sources");
    knopf().click();
    expect(openUrl).toHaveBeenCalledWith("https://oe2wao.github.io/hamterm/de/aprs/sources.html");
    view.set("monitor");
    monitorTab.set(7);
    await tick();
    expect(knopf().dataset.help).toBe("monitor/trace");
    unmount(c);
  });

  it("meldet, wenn sich der Browser nicht öffnen lässt", async () => {
    vi.mocked(openUrl).mockRejectedValue("kein Browser");
    const target = document.body.appendChild(document.createElement("div"));
    const c = mount(HelpButton, { target, props: { page: "help/" } });
    (target.querySelector("button") as HTMLButtonElement).click();
    await new Promise((r) => setTimeout(r));
    expect(get(lastError)).toContain("kein Browser");
    unmount(c);
  });
});
