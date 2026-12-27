import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

import AboutPanel from "./AboutPanel.svelte";
import { setLang } from "../../lib/i18n";

describe("AboutPanel", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("zeigt Entwickler und Lizenz", async () => {
    setLang("de");
    const ziel = document.createElement("div");
    const c = mount(AboutPanel, { target: ziel });
    await tick();
    const text = ziel.textContent ?? "";
    expect(text).toContain("Entwickelt von");
    expect(text).toContain("OE2WAO Mike");
    expect(text).toContain("GNU GPL v3.0");
    unmount(c);
  });

  it("verlinkt Quelltext und Fehlermeldungen auf GitHub", async () => {
    setLang("de");
    const ziel = document.createElement("div");
    const c = mount(AboutPanel, { target: ziel });
    await tick();
    expect(ziel.querySelector('[data-testid="ab-handbook"]')?.getAttribute("title")).toBe("https://oe2wao.github.io/hamterm/de/");
    expect(ziel.querySelector('[data-testid="ab-source"]')?.textContent).toBe("https://github.com/OE2WAO/hamterm");
    expect(ziel.querySelector('[data-testid="ab-issues"]')?.textContent).toBe("auf GitHub melden");
    unmount(c);
  });

  it("zeigt ohne Tauri den Platzhalter statt einer erfundenen Version", async () => {
    setLang("de");
    const ziel = document.createElement("div");
    const c = mount(AboutPanel, { target: ziel });
    await tick();
    const dt = [...ziel.querySelectorAll("dt")].find((x) => x.textContent === "Version");
    expect(dt?.nextElementSibling?.textContent).toBe("–");
    unmount(c);
  });

  it("zeigt die Lizenztexte der Drittanbieter auf Knopfdruck und blendet sie wieder aus", async () => {
    setLang("de");
    const holen = vi.fn().mockResolvedValue({ ok: true, text: () => Promise.resolve("svelte 5 (npm, MIT)") });
    vi.stubGlobal("fetch", holen);
    const ziel = document.createElement("div");
    const c = mount(AboutPanel, { target: ziel });
    await tick();
    expect(ziel.textContent).toContain("Lizenzen von Drittanbietern");
    const knopf = ziel.querySelector<HTMLButtonElement>('[data-action="third-party"]')!;
    knopf.click();
    await vi.waitFor(() => expect(ziel.querySelector('[data-testid="third-text"]')?.textContent).toBe("svelte 5 (npm, MIT)"));
    expect(holen).toHaveBeenCalledWith("/third-party-licenses.txt");
    expect(knopf.getAttribute("aria-expanded")).toBe("true");
    knopf.click();
    await tick();
    expect(ziel.querySelector('[data-testid="third-text"]')).toBeNull();
    unmount(c);
  });

  it("meldet, wenn die Lizenztexte nicht geladen werden können", async () => {
    setLang("de");
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue({ ok: false, status: 404 }));
    const ziel = document.createElement("div");
    const c = mount(AboutPanel, { target: ziel });
    await tick();
    ziel.querySelector<HTMLButtonElement>('[data-action="third-party"]')!.click();
    await vi.waitFor(() => expect(ziel.querySelector('[data-testid="third-error"]')).not.toBeNull());
    unmount(c);
  });
});
