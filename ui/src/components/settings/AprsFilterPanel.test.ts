import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({ saveSettings: vi.fn(() => Promise.resolve()) }));

import AprsFilterPanel from "./AprsFilterPanel.svelte";
import { saveSettings, type Settings } from "../../lib/api";
import { aprsDefaults } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { loadSettings } from "../../lib/stores";

const load = (ignored: string[]) => loadSettings({ calls: [], ports: [], ui: { lang: "de" }, aprs: { ...aprsDefaults(), ignored } } as unknown as Settings);
const saved = () => vi.mocked(saveSettings).mock.calls.at(-1)?.[0].aprs?.ignored;
const q = <T extends Element = HTMLInputElement>(sel: string) => document.querySelector(sel) as T;

async function settle() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}
async function enter(v: string) {
  const el = q("#aprs-ign-new");
  el.value = v;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  await settle();
  q<HTMLButtonElement>("[data-ign-add]").click();
  await settle();
}

describe("AprsFilterPanel", () => {
  let app: ReturnType<typeof mount> | null = null;
  beforeEach(() => {
    if (app) unmount(app);
    setLang("de");
    vi.mocked(saveSettings).mockClear();
    document.body.innerHTML = "";
    app = null;
  });
  const open = () => (app = mount(AprsFilterPanel, { target: document.body }));

  it("adds several callsigns in capitals, sorted and without duplicates", async () => {
    load(["OE0BBB"]);
    open();
    await enter(" oe0ccc-7, oe0aaa oe0bbb ");
    expect(saved()).toEqual(["OE0AAA", "OE0BBB", "OE0CCC-7"]);
    expect(q("#aprs-ign-new").value).toBe("");
    expect([...document.querySelectorAll<HTMLElement>("[data-ign]")].map((e) => e.dataset.ign)).toEqual(["OE0AAA", "OE0BBB", "OE0CCC-7"]);
  });

  it("names the invalid entry and saves nothing", async () => {
    load([]);
    open();
    await enter("OE0AAA OE0-");
    expect(saveSettings).not.toHaveBeenCalled();
    expect(q("[data-error='aprs-ign']").textContent).toContain("OE0-");
    expect(q("#aprs-ign-new").value).toBe("OE0AAA OE0-");
  });

  it("removes an entry and warns about emergencies", async () => {
    load(["OE0AAA", "OE0BBB"]);
    open();
    expect(q("[data-hint='aprs-ign-emergency']").textContent).toContain("Notruf");
    q<HTMLButtonElement>("[data-ign='OE0AAA'] button").click();
    await settle();
    expect(saved()).toEqual(["OE0BBB"]);
    q<HTMLButtonElement>("[data-ign='OE0BBB'] button").click();
    await settle();
    expect(document.body.textContent).toContain("Niemand wird ignoriert");
  });
});
