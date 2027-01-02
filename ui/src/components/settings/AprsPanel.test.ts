import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  aprsPasscodeCheck: vi.fn(() => Promise.resolve(null)),
  setStationSecret: vi.fn(() => Promise.resolve()),
  revealStationSecret: vi.fn(() => Promise.resolve(null)),
  aprsNetStatus: vi.fn(() => Promise.resolve({ state: "off", addr: null, verified: false, retry_ms: null, missing: [] })),
  aprsNetRelogin: vi.fn(() => Promise.resolve()),
  renderTextPreview: vi.fn((t: string) => Promise.resolve({ text: t.replace("%myname%", "Jürgen"), unknown: [] })),
}));

import AprsPanel from "./AprsPanel.svelte";
import { aprsNetRelogin, aprsPasscodeCheck, revealStationSecret, saveSettings, setStationSecret, type Settings } from "../../lib/api";
import { aprsDefaults, aprsPickPosition } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { aprsNet, loadSettings, view } from "../../lib/stores";
import type { AprsNetStatus } from "../../lib/api";
import { readFileSync } from "node:fs";

const basis = (aprs: Partial<NonNullable<Settings["aprs"]>> = {}): Settings =>
  ({
    station: { auto_ssid: true, send_sid: true, default_profile: 1 },
    calls: [
      {
        call: "OE2WAO",
        name: "",
        locator: "",
        qth: "",
        email: "",
        website: "",
        note: "",
        profiles: [{ id: 1, label: "", ssids: [0, 9], ports: [1] }],
      },
    ],
    ports: [
      { id: 1, name: "2m", kind: { type: "kiss_tcp", host: "localhost", port: 8001, channel: 0 } },
      { id: 2, name: "HAMNET", kind: { type: "axudp", remote_host: "x", remote_port: 93, local_port: 93 } },
    ],
    ui: { theme: "system", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "auto" },
    monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
    diagnostics: { log_level: "info" },
    notify: { flash: true, toast: false, badge: false, sound: false },
    incoming: { accept: "all", focus_tab: false },
    texts: { ctext_known: { enabled: true, text: "" }, ctext_unknown: { enabled: true, text: "" } },
    aprs: { ...aprsDefaults(), profile: 1, ...aprs },
  }) as unknown as Settings;

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}
function aendern(el: HTMLInputElement | HTMLSelectElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}
const q = <T extends Element = HTMLInputElement>(sel: string) => document.querySelector(sel) as T;
const gespeichert = () => vi.mocked(saveSettings).mock.calls.at(-1)![0] as Settings;

describe("AprsPanel", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | null = null;
  const einhaengen = () => (app = mount(AprsPanel, { target: ziel }));
  afterEach(() => {
    aprsPickPosition.set(false);
    view.set("settings");
  });
  beforeEach(() => {
    if (app) unmount(app);
    app = null;
    setLang("de");
    for (const f of [saveSettings, aprsPasscodeCheck, setStationSecret, revealStationSecret, aprsNetRelogin]) vi.mocked(f).mockClear();
    vi.mocked(revealStationSecret).mockImplementation(() => Promise.resolve(null));
    vi.mocked(saveSettings).mockImplementation(() => Promise.resolve());
    vi.mocked(aprsPasscodeCheck).mockImplementation(() => Promise.resolve(null));
    aprsPickPosition.set(false);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Hauptschalter speichert aprs.enabled", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("#aprs-on").click();
    await warten();
    expect(gespeichert().aprs?.enabled).toBe(true);
  });

  it("Kommentar über 43 Zeichen wird nicht gespeichert", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    aendern(q("#aprs-comment"), "x".repeat(44));
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    expect(q("[data-error='aprs-comment']")?.textContent).toContain("43");
    aendern(q("#aprs-comment"), "hamterm · Salzburg".replace("·", "-"));
    await warten();
    expect(gespeichert().aprs?.comment).toBe("hamterm - Salzburg");
  });

  it("eigener Pfad WIDE3-3 → Fehlermeldung, nichts gespeichert", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    aendern(q<HTMLSelectElement>("#aprs-path"), "custom");
    await warten();
    aendern(q("#aprs-path-custom"), "WIDE3-3");
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    expect(q("[data-error='aprs-path']")?.textContent).toContain("WIDE3-3");
    aendern(q("#aprs-path-custom"), "wide1-1,oe2xzr-10");
    await warten();
    expect(gespeichert().aprs?.path).toBe("WIDE1-1,OE2XZR-10");
  });

  it("Symbol-Dialog: Tooltip mit Name und Kürzel", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("#aprs-sym-all").click();
    await warten();
    const imDialog = (sym: string) => [...document.querySelectorAll<HTMLButtonElement>("[data-sym]")].filter((b) => b.dataset.sym === sym).at(-1)!;
    expect(imDialog("/-").title).toBe("House QTH (VHF) /-");
    expect(imDialog("\\!").title).toBe("Emergency (!) \\!");
    expect(imDialog("/(").title).toBe("/(");
  });

  it("Passcode-Anzeige je nach Prüfung", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("[data-passcode-state]").textContent).toContain("fehlt");
    unmount(app!);
    vi.mocked(aprsPasscodeCheck).mockImplementation(() => Promise.resolve(true));
    einhaengen();
    await warten();
    expect(q("[data-passcode-state]").textContent).toContain("passt zu OE2WAO");
    unmount(app!);
    vi.mocked(aprsPasscodeCheck).mockImplementation(() => Promise.resolve(false));
    einhaengen();
    await warten();
    expect(q("[data-passcode-state]").textContent).toContain("passt nicht zum Rufzeichen");
  });

  it("Passcode wird im Schlüsselspeicher unter dem Grundrufzeichen abgelegt, nie in den Einstellungen", async () => {
    loadSettings(basis({ ssid: 9 }));
    einhaengen();
    await warten();
    vi.mocked(aprsPasscodeCheck).mockImplementation(() => Promise.resolve(true));
    vi.mocked(revealStationSecret).mockImplementation(() => Promise.resolve("12345"));
    aendern(q("#aprs-passcode"), " 12345 ");
    await warten();
    expect(setStationSecret).toHaveBeenCalledWith("OE2WAO", "aprs", "12345");
    // Klartext bleibt dauerhaft im Feld stehen.
    expect(q("#aprs-passcode").type).toBe("text");
    expect(q("#aprs-passcode").value).toBe("12345");
    expect(q("[data-passcode-state]").textContent).toContain("passt zu OE2WAO");
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("gespeicherter Passcode steht beim Öffnen im Klartext im Feld; leeren entfernt ihn", async () => {
    vi.mocked(aprsPasscodeCheck).mockImplementation(() => Promise.resolve(true));
    vi.mocked(revealStationSecret).mockImplementation(() => Promise.resolve("23456"));
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(revealStationSecret).toHaveBeenCalledWith("OE2WAO", "aprs");
    expect(q("#aprs-passcode").value).toBe("23456");
    vi.mocked(revealStationSecret).mockImplementation(() => Promise.resolve(null));
    aendern(q("#aprs-passcode"), "");
    await warten();
    expect(setStationSecret).toHaveBeenLastCalledWith("OE2WAO", "aprs", null);
    expect(q("#aprs-passcode").value).toBe("");
  });

  it("SSID-Auswahl nur aus der Unterkonfiguration; Position aus Locator; Vorschau", async () => {
    loadSettings(basis({ lat: 47.8017, lon: 13.04483, comment: "hamterm" }));
    einhaengen();
    await warten();
    expect([...q<HTMLSelectElement>("#aprs-ssid").options].map((o) => o.value)).toEqual(["0", "9"]);
    expect(q("[data-testid='aprs-preview']").textContent).toBe("OE2WAO>APHMTM:=4748.10N/01302.69E-hamterm");
    expect(document.body.textContent).toContain("Bei direkter Erreichbarkeit eines Gateways ist kein Pfad erforderlich");
    aendern(q<HTMLSelectElement>("#aprs-ssid"), "9");
    await warten();
    expect(gespeichert().aprs?.ssid).toBe(9);
    aendern(q("#aprs-pos"), "JN67NT");
    await warten();
    expect(gespeichert().aprs?.lat).toBe(47.8125);
    expect(gespeichert().aprs?.lon).toBe(13.125);
    aendern(q("#aprs-pos"), "Unsinn");
    await warten();
    expect(q("[data-error='aprs-pos']")).not.toBeNull();
  });

  it("Vorschau ersetzt Platzhalter im Kommentar wie gesendet", async () => {
    loadSettings(basis({ lat: 47.8017, lon: 13.04483, comment: "%myname% mit hamterm" }));
    einhaengen();
    await warten();
    expect(q("[data-testid='aprs-preview']").textContent).toBe("OE2WAO>APHMTM:=4748.10N/01302.69E-Juergen mit hamterm");
    expect(document.body.textContent).toContain("Platzhalter wie %myname% aus STATION möglich");
  });

  it("Passcode wird nur beim Wechsel des Grundrufzeichens neu geprüft; Fehler → unbekannt", async () => {
    const s = basis();
    s.calls.push({ ...s.calls[0], call: "OE2XKL", profiles: [{ id: 2, label: "", ssids: [0], ports: [] }] });
    loadSettings(s);
    einhaengen();
    await warten();
    expect(aprsPasscodeCheck).toHaveBeenCalledTimes(1);
    aendern(q<HTMLSelectElement>("#aprs-ssid"), "9");
    await warten();
    expect(aprsPasscodeCheck).toHaveBeenCalledTimes(1);
    vi.mocked(aprsPasscodeCheck).mockImplementation(() => Promise.reject("Tresor gesperrt"));
    aendern(q<HTMLSelectElement>("#aprs-profile"), "2");
    await warten();
    expect(aprsPasscodeCheck).toHaveBeenCalledTimes(2);
    expect(q("[data-passcode-state]").textContent).toContain("fehlt");
    expect(q("#aprs-passcode-remove")).toBeNull();
  });

  it("Symbol: häufiges wählen und Dialog mit Overlay", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("[data-sym='/>']").click();
    await warten();
    expect(gespeichert().aprs?.symbol).toBe("/>");
    q("#aprs-sym-all").click();
    await warten();
    expect(q("[data-testid='aprs-sym-dialog']")).not.toBeNull();
    q("[data-testid='aprs-sym-dialog'] [data-sym='\\\\#']").click();
    await warten();
    aendern(q("#aprs-overlay"), "s");
    await warten();
    q("#aprs-sym-ok").click();
    await warten();
    expect(gespeichert().aprs?.symbol).toBe("S#");
    expect(q("[data-testid='aprs-sym-dialog']")).toBeNull();
  });

  it("Notfallsymbol: Warnung vor dem Übernehmen und solange es eingestellt ist", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("[data-hint='aprs-emergency-symbol']")).toBeNull();
    q("#aprs-sym-all").click();
    await warten();
    const ok = () => q("#aprs-sym-ok").textContent;
    expect(ok()).toBe("Übernehmen");
    q("[data-testid='aprs-sym-dialog'] [data-sym='\\\\!']").click();
    await warten();
    expect(q("[data-hint='aprs-emergency-pick']")?.getAttribute("role")).toBe("alert");
    // Die Aufforderung steht für sich in der letzten Zeile.
    const hinweis = q("[data-hint='aprs-emergency-pick']");
    expect(hinweis.textContent?.split("\n").at(-1)).toBe("Nur im Ernstfall verwenden!");
    expect(hinweis.classList.contains("lines")).toBe(true);
    expect(ok()).toBe("Trotzdem übernehmen und Notfall senden");
    // Mit Overlay oder aus der anderen Tabelle ist es kein Notfallsymbol.
    aendern(q("#aprs-overlay"), "a");
    await warten();
    expect(q("[data-hint='aprs-emergency-pick']")).toBeNull();
    aendern(q("#aprs-overlay"), "");
    await warten();
    q("#aprs-sym-ok").click();
    await warten();
    expect(gespeichert().aprs?.symbol).toBe("\\!");
    expect(q("[data-hint='aprs-emergency-symbol']")).not.toBeNull();
    q("[data-sym='/>']").click();
    await warten();
    expect(q("[data-hint='aprs-emergency-symbol']")).toBeNull();
  });

  it("Notfallkennung im Kommentar: Warnung", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("[data-hint='aprs-emergency-comment']")).toBeNull();
    aendern(q("#aprs-comment"), "Hilfe !em!");
    await warten();
    expect(q("[data-hint='aprs-emergency-comment']")).not.toBeNull();
  });

  it("„Auf Karte wählen“ wechselt in APRS und setzt den Wählmodus", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("#aprs-pick").click();
    await warten();
    expect(get(aprsPickPosition)).toBe(true);
    expect(get(view)).toBe("aprs");
  });
  it("shows interval label and hint", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    const feld = q("#aprs-interval").closest("label")!;
    expect(feld.textContent).toContain("Intervall");
    expect(feld.textContent).not.toContain("Abstand");
    expect(feld.textContent).toContain("Empfehlung: 30 min oder länger");
  });

  it("answering queries is on by default and can be switched off", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("#aprs-answer-queries").getAttribute("aria-checked") ?? String(q("#aprs-answer-queries").checked)).toBe("true");
    q("#aprs-answer-queries").click();
    await warten();
    expect(gespeichert().aprs?.answer_queries).toBe(false);
  });

  it("emergency warning is on by default and can be switched off", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("#aprs-emergency").getAttribute("aria-checked") ?? String(q("#aprs-emergency").checked)).toBe("true");
    q("#aprs-emergency").click();
    await warten();
    expect(gespeichert().aprs?.emergency_alert).toBe(false);
  });

  it("passcode change relogs", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    aendern(q("#aprs-passcode"), "12345");
    await warten();
    expect(setStationSecret).toHaveBeenCalledWith("OE2WAO", "aprs", "12345");
    expect(aprsNetRelogin).toHaveBeenCalledTimes(1);
  });

});
