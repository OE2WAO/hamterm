import { beforeEach, afterEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  renderTextPreview: vi.fn(),
}));

import TextsPanel from "./TextsPanel.svelte";
import { renderTextPreview, saveSettings, type Settings } from "../../lib/api";
import { PLACEHOLDERS, TEXTS } from "../../lib/placeholders";
import { setLang } from "../../lib/i18n";
import { loadSettings, notice, settings } from "../../lib/stores";

const basis = (): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
  ports: [],
  ui: { theme: "system", accent: "", colors: {}, font: "", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "Hallo %name%" },
    ctext_unknown: { enabled: true, text: "Hi" },
  },
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("placeholders", () => {
  it("15 Platzhalter mit Prozentzeichen; Begrüßungen, //INFO, //NEWS, Abschied, Mail-Signatur", () => {
    expect(PLACEHOLDERS.length).toBe(15);
    expect(PLACEHOLDERS[14].key).toBe("%uptime%");
    expect(PLACEHOLDERS.every((p) => /^%[a-z_]+%$/.test(p.key))).toBe(true);
    expect(TEXTS.map((x) => x.id)).toEqual(["ctext_known", "ctext_unknown", "info", "news", "bye", "mail_signature"]);
    // Vorgaben wie im Kern (settings.rs DEFAULT_*).
    expect(TEXTS[2].def).toBe("Station %mycall%, op %myname%, QTH %myqth% (%mylocator%). hamterm %version%.\n");
    expect(TEXTS[3].def).toBe("No news at %mycall%.\n");
    expect(TEXTS[4].def).toBe("73 %name%, thanks for the QSO. %mycall% disconnects.\n");
    expect(TEXTS[5].def).toBe("73 de %mycall%\n%myname%, %myqth% (%mylocator%)\n");
    // Signatur: nur eigene Angaben.
    expect(TEXTS[5].placeholders.some((p) => ["%call%", "%name%", "%qth%", "%last_conn%"].includes(p))).toBe(false);
    expect(TEXTS[0].def).toBe(
      "Hello %name%, welcome to %mycall% (hamterm %version%).\nLast connection: %last_conn%\n",
    );
    expect(TEXTS[1].def).toBe("Hello %call%, welcome to %mycall% (hamterm %version%).\n");
  });
});

describe("TextsPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    vi.useFakeTimers();
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    vi.mocked(renderTextPreview).mockReset();
    vi.mocked(renderTextPreview).mockImplementation((t) =>
      Promise.resolve({ text: "Vorschau:" + t, unknown: t.includes("%foo%") ? ["%foo%"] : [] }),
    );
    notice.set(null);
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });
  afterEach(() => vi.useRealTimers());

  async function vorschau() {
    await vi.advanceTimersByTimeAsync(250);
    await warten();
  }

  it("zeigt Vorschau aus renderTextPreview, entprellt", async () => {
    const c = mount(TextsPanel, { target: ziel });
    await vorschau();
    expect(renderTextPreview).toHaveBeenCalledWith("Hallo %name%", true);
    expect(ziel.querySelector(".text-preview")?.textContent).toContain("Vorschau:Hallo %name%");
    unmount(c);
  });

  it("markiert unbekannte Platzhalter", async () => {
    const c = mount(TextsPanel, { target: ziel });
    const ta = ziel.querySelector("textarea") as HTMLTextAreaElement;
    ta.value = "a %foo% b";
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    await vorschau();
    const m = ziel.querySelector(".text-preview mark");
    expect(m?.textContent).toBe("%foo%");
    unmount(c);
  });

  it("Klick auf Platzhalter fügt an der Cursorposition ein", async () => {
    const c = mount(TextsPanel, { target: ziel });
    const ta = ziel.querySelector("textarea") as HTMLTextAreaElement;
    ta.value = "ab";
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    ta.setSelectionRange(1, 1);
    (ziel.querySelector('[data-ph="%call%"]') as HTMLButtonElement).click();
    await warten();
    expect(ta.value).toBe("a%call%b");
    await vorschau();
    expect(get(settings)?.texts.ctext_known.text).toBe("a%call%b");
    unmount(c);
  });

  it("Vorgabe wiederherstellen setzt den Vorgabetext", async () => {
    const c = mount(TextsPanel, { target: ziel });
    (ziel.querySelector("[data-restore]") as HTMLButtonElement).click();
    await warten();
    expect(get(settings)?.texts.ctext_known.text).toBe(TEXTS[0].def);
    expect((ziel.querySelector("textarea") as HTMLTextAreaElement).value).toBe(TEXTS[0].def);
    unmount(c);
  });

  it("Schalter speichert enabled; Verlassen des Textfelds speichert Text", async () => {
    const c = mount(TextsPanel, { target: ziel });
    (ziel.querySelector("#tx-enabled") as HTMLInputElement).click();
    await warten();
    expect(get(settings)?.texts.ctext_known.enabled).toBe(false);
    expect(saveSettings).toHaveBeenCalledTimes(1);
    const ta = ziel.querySelector("textarea") as HTMLTextAreaElement;
    ta.value = "neu";
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    expect(saveSettings).toHaveBeenCalledTimes(1);
    ta.dispatchEvent(new Event("blur"));
    await warten();
    expect(get(settings)?.texts.ctext_known.text).toBe("neu");
    expect(saveSettings).toHaveBeenCalledTimes(2);
    unmount(c);
  });

  it("speichert einen offenen Entwurf beim Zerstören ohne Blur", async () => {
    const c = mount(TextsPanel, { target: ziel });
    const ta = ziel.querySelector("textarea") as HTMLTextAreaElement;
    ta.value = "ungespeichert";
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    expect(get(settings)?.texts.ctext_known.text).toBe("Hallo %name%");
    unmount(c);
    await warten();
    expect(get(settings)?.texts.ctext_known.text).toBe("ungespeichert");
    expect(saveSettings).toHaveBeenCalledTimes(1);
  });

  it("speichert beim Zerstören nichts, wenn der Text unverändert ist", async () => {
    const c = mount(TextsPanel, { target: ziel });
    await warten();
    unmount(c);
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("Auswahlliste enthält alle Texte; Platzhalter sind ohne Aufklappen als Knöpfe sichtbar", async () => {
    const c = mount(TextsPanel, { target: ziel });
    await warten();
    const sel = ziel.querySelector("#tx-select") as HTMLSelectElement;
    expect([...sel.options].map((o) => o.value)).toEqual(["ctext_known", "ctext_unknown", "info", "news", "bye", "mail_signature"]);
    expect(sel.value).toBe("ctext_known");
    expect(ziel.querySelector("details")).toBeNull();
    const chips = [...ziel.querySelectorAll<HTMLButtonElement>(".ph-chips [data-ph]")];
    expect(chips.map((b) => b.dataset.ph)).toEqual(TEXTS[0].placeholders);
    expect(chips[0].title).not.toBe("");
    unmount(c);
  });

  it("zweiter Eintrag der Auswahlliste zeigt den Unbekannten-Text und speichert den alten", async () => {
    const c = mount(TextsPanel, { target: ziel });
    const ta0 = ziel.querySelector("textarea") as HTMLTextAreaElement;
    ta0.value = "geändert";
    ta0.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    const sel = ziel.querySelector("#tx-select") as HTMLSelectElement;
    sel.value = "ctext_unknown";
    sel.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    expect(get(settings)?.texts.ctext_known.text).toBe("geändert");
    expect((ziel.querySelector("textarea") as HTMLTextAreaElement).value).toBe("Hi");
    await vorschau();
    expect(renderTextPreview).toHaveBeenLastCalledWith("Hi", false);
    unmount(c);
  });
});
