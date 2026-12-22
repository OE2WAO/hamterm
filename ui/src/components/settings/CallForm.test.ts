import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  stationKeyInfo: vi.fn(),
  exportStationKey: vi.fn(),
  importStationKey: vi.fn(),
  rotateStationKey: vi.fn(),
  stationKeyFileProtected: vi.fn(() => Promise.resolve(false)),
  mailCountCall: vi.fn(() => Promise.resolve(0)),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));

import CallForm from "./CallForm.svelte";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  exportStationKey,
  importStationKey,
  mailCountCall,
  rotateStationKey,
  saveSettings,
  stationKeyFileProtected,
  stationKeyInfo,
  type CallSettings,
  type Settings,
} from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { MAIL_DEFAULTS } from "../../lib/mail";
import { loadSettings, notice, settings, settingsPanel } from "../../lib/stores";

const eintrag = (call: string, profiles: CallSettings["profiles"], name = ""): CallSettings => ({
  call,
  name,
  locator: "",
  qth: "",
  email: "",
  website: "",
  note: "",
  profiles,
  mail: { ...MAIL_DEFAULTS, host: call === "OE2WAO" ? "box.example" : "" },
});

const basis = (): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 },
  calls: [
    eintrag("OE2WAO", [
      { id: 1, label: "HAMNET", ssids: [0, 1, 2, 3, 4], ports: [1] },
      { id: 2, label: "", ssids: [5, 6, 7, 8, 9, 10], ports: [2] },
    ]),
    eintrag("OE2XKL", [{ id: 3, label: "", ssids: [0], ports: [1] }]),
  ],
  ports: [{ id: 1, name: "AXUDP" }, { id: 2, name: "KISS D75" }] as never,
  ui: { theme: "system", accent: "", colors: {}, font: "", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function setze(ziel: HTMLElement, sel: string, wert: string) {
  const el = ziel.querySelector(sel) as HTMLInputElement | HTMLTextAreaElement;
  el.value = wert;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

const absenden = (ziel: HTMLElement) =>
  (ziel.querySelector("form") as HTMLFormElement).dispatchEvent(new Event("submit", { cancelable: true, bubbles: true }));

/** Angehakte SSIDs eines Blocks. */
const angehakt = (ziel: HTMLElement, id: number, attr = "data-ssid") =>
  [...ziel.querySelectorAll(`[data-profile="${id}"] input[${attr}]`)]
    .filter((x) => (x as HTMLInputElement).checked)
    .map((x) => Number(x.getAttribute(attr)));

describe("CallForm", () => {
  let ziel: HTMLElement;
  let schreiben: ReturnType<typeof vi.fn>;
  beforeEach(() => {
    setLang("de");
    vi.mocked(mailCountCall).mockReset();
    vi.mocked(mailCountCall).mockResolvedValue(0);
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    vi.mocked(stationKeyInfo).mockReset();
    vi.mocked(stationKeyInfo).mockResolvedValue({ fingerprint: "a1b2 c3d4 e5f6 0718", created_ms: Date.UTC(2026, 10, 28, 12) });
    vi.mocked(exportStationKey).mockReset();
    vi.mocked(exportStationKey).mockResolvedValue(undefined);
    vi.mocked(importStationKey).mockReset();
    vi.mocked(rotateStationKey).mockReset();
    vi.mocked(save).mockReset();
    vi.mocked(open).mockReset();
    notice.set(null);
    settingsPanel.set("station");
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    schreiben = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { value: { writeText: schreiben }, configurable: true });
  });

  describe("Unterkonfigurationen", () => {
    it("Alle SSIDs auswählen wählt nur freie, Auswahl aufheben leert", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      const fuenf = ziel.querySelector('[data-profile="1"] input[data-ssid="5"]') as HTMLInputElement;
      expect(fuenf.disabled).toBe(true);
      expect(fuenf.getAttribute("title")).toBe("belegt durch OE2WAO (5–10)");
      expect((ziel.querySelector('[data-profile="1"] input[data-ssid="4"]') as HTMLInputElement).disabled).toBe(false);
      (ziel.querySelector('[data-profile="1"] [data-ssid-all]') as HTMLButtonElement).click();
      await warten();
      expect(angehakt(ziel, 1)).toEqual([0, 1, 2, 3, 4, 11, 12, 13, 14, 15]);
      // Der andere Block bleibt unverändert.
      expect(angehakt(ziel, 2)).toEqual([5, 6, 7, 8, 9, 10]);
      (ziel.querySelector('[data-profile="1"] [data-ssid-none]') as HTMLButtonElement).click();
      await warten();
      expect(angehakt(ziel, 1)).toEqual([]);
      expect(angehakt(ziel, 2)).toEqual([5, 6, 7, 8, 9, 10]);
      unmount(c);
    });

    it("Alle Ports auswählen / Auswahl aufheben", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      expect(angehakt(ziel, 1, "data-port")).toEqual([1]);
      (ziel.querySelector('[data-profile="1"] [data-port-all]') as HTMLButtonElement).click();
      await warten();
      expect(angehakt(ziel, 1, "data-port")).toEqual([1, 2]);
      expect(angehakt(ziel, 2, "data-port")).toEqual([2]);
      (ziel.querySelector('[data-profile="1"] [data-port-none]') as HTMLButtonElement).click();
      await warten();
      expect(angehakt(ziel, 1, "data-port")).toEqual([]);
      expect(angehakt(ziel, 2, "data-port")).toEqual([2]);
      // Erst Speichern schreibt.
      expect(saveSettings).not.toHaveBeenCalled();
      absenden(ziel);
      await warten();
      expect(get(settings)!.calls[0].profiles[0].ports).toEqual([]);
      expect(saveSettings).toHaveBeenCalledTimes(1);
      unmount(c);
    });

    it("Logbuch-Schalter speichert no_log; Winlink und Mail des Eintrags bleiben", async () => {
      settings.update((s) => ({ ...s!, calls: s!.calls.map((c, i) => (i ? c : { ...c, winlink: { enabled: true, host: "x" } as never })) }));
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      const schalter = ziel.querySelector("#s-nolog") as HTMLInputElement;
      expect(schalter.checked).toBe(false);
      schalter.click();
      await warten();
      absenden(ziel);
      await warten();
      const e = get(settings)!.calls;
      expect(e[0].no_log).toBe(true);
      expect(e[0].winlink).toEqual({ enabled: true, host: "x" });
      expect(e[0].mail?.host).toBe("box.example");
      expect(e[1].no_log ?? false).toBe(false);
      unmount(c);
    });

    it("einzelne SSID anhaken und speichern", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      (ziel.querySelector('[data-profile="1"] input[data-ssid="12"]') as HTMLInputElement).click();
      await warten();
      expect(ziel.querySelector('[data-profile="1"]')?.textContent).toContain("Ausgehend: OE2WAO");
      absenden(ziel);
      await warten();
      expect(get(settings)!.calls[0].profiles[0].ssids).toEqual([0, 1, 2, 3, 4, 12]);
      unmount(c);
    });

    it("Speichern mit leerem Pool zeigt Fehler und speichert nicht", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      (ziel.querySelector('[data-profile="2"] [data-ssid-none]') as HTMLButtonElement).click();
      await warten();
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("Mindestens eine SSID anhaken.");
      expect(saveSettings).not.toHaveBeenCalled();
      unmount(c);
    });

    it("Unterkonfiguration hinzufügen bekommt nextProfileId und keine belegten SSIDs", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      (ziel.querySelector("[data-add-profile]") as HTMLButtonElement).click();
      await warten();
      const block = ziel.querySelector('[data-profile="4"]') as HTMLElement;
      expect(block).toBeTruthy();
      expect(angehakt(ziel, 4)).toEqual([]);
      // In anderen Blöcken belegte SSIDs sind gesperrt.
      for (const n of [0, 4, 5, 10]) expect((block.querySelector(`input[data-ssid="${n}"]`) as HTMLInputElement).disabled).toBe(true);
      (block.querySelector("[data-ssid-all]") as HTMLButtonElement).click();
      await warten();
      expect(angehakt(ziel, 4)).toEqual([11, 12, 13, 14, 15]);
      setze(ziel, '[data-profile="4"] input[data-profile-label]', " Funk ");
      absenden(ziel);
      await warten();
      expect(get(settings)!.calls[0].profiles[2]).toEqual({ id: 4, label: "Funk", ssids: [11, 12, 13, 14, 15], ports: [] });
      unmount(c);
    });

    it("Standard wechseln und Unterkonfiguration löschen", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      // Standard (1) nicht löschbar, 2 schon.
      expect((ziel.querySelector('[data-profile="1"] [data-delete-profile]') as HTMLButtonElement).disabled).toBe(true);
      expect(ziel.querySelector('[data-profile="1"]')?.hasAttribute("data-default")).toBe(true);
      (ziel.querySelector('[data-profile="2"] [data-make-default]') as HTMLButtonElement).click();
      await warten();
      expect(ziel.querySelector('[data-profile="2"]')?.hasAttribute("data-default")).toBe(true);
      (ziel.querySelector('[data-profile="1"] [data-delete-profile]') as HTMLButtonElement).click();
      await warten();
      expect(ziel.querySelector('[data-profile="1"]')).toBeNull();
      // Letzte Unterkonfiguration nicht löschbar.
      expect((ziel.querySelector('[data-profile="2"] [data-delete-profile]') as HTMLButtonElement).disabled).toBe(true);
      absenden(ziel);
      await warten();
      const s = get(settings)!;
      expect(s.station.default_profile).toBe(2);
      expect(s.calls[0].profiles.map((p) => p.id)).toEqual([2]);
      expect(saveSettings).toHaveBeenCalledTimes(1);
      unmount(c);
    });
  });

  describe("Rufzeichen", () => {
    it("doppeltes Rufzeichen abgewiesen", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: null } });
      await warten();
      setze(ziel, "#s-call", "oe2wao");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("Rufzeichen OE2WAO ist schon eingetragen.");
      expect(saveSettings).not.toHaveBeenCalled();
      unmount(c);
    });

    it("neues Rufzeichen: SSID 0 und keine Ports vorbelegt", async () => {
      const zu = vi.fn();
      const c = mount(CallForm, { target: ziel, props: { call: null, onclose: zu } });
      await warten();
      // Ohne gespeichertes Rufzeichen kein Schlüssel.
      expect(stationKeyInfo).not.toHaveBeenCalled();
      expect(ziel.querySelector("[data-station-key]")?.textContent).toContain("Erst ein Rufzeichen speichern");
      expect(angehakt(ziel, 4)).toEqual([0]);
      expect(angehakt(ziel, 4, "data-port")).toEqual([]);
      expect(ziel.querySelector("[data-delete-call]")).toBeNull();
      // Neues Rufzeichen: Feld bearbeitbar, ohne Hinweis.
      expect((ziel.querySelector("#s-call") as HTMLInputElement).readOnly).toBe(false);
      expect(ziel.querySelector("[data-call-fixed]")).toBeNull();
      setze(ziel, "#s-call", " oe2xnf ");
      absenden(ziel);
      await warten();
      const s = get(settings)!;
      expect(s.calls).toHaveLength(3);
      expect(s.calls[2]).toEqual({ ...eintrag("OE2XNF", [{ id: 4, label: "", ssids: [0], ports: [] }]), no_log: false });
      // Standard bleibt.
      expect(s.station.default_profile).toBe(1);
      expect(saveSettings).toHaveBeenCalledTimes(1);
      // Danach Bearbeiten des gespeicherten Rufzeichens: Schlüssel wird geladen.
      expect(stationKeyInfo).toHaveBeenCalledWith("OE2XNF");
      expect(ziel.querySelector("[data-delete-call]")).not.toBeNull();
      // Nach dem Speichern ist das Rufzeichen fest.
      expect((ziel.querySelector("#s-call") as HTMLInputElement).readOnly).toBe(true);
      unmount(c);
    });

    it("erstes Rufzeichen übernimmt aufgehobenes altes Mail und leert es", async () => {
      loadSettings({ ...basis(), calls: [], pending_mail: { ...MAIL_DEFAULTS, host: "alt.example" } });
      const c = mount(CallForm, { target: ziel, props: { call: null } });
      await warten();
      setze(ziel, "#s-call", "oe2xnf");
      absenden(ziel);
      await warten();
      const s = get(settings)!;
      expect(s.calls).toHaveLength(1);
      expect(s.calls[0].mail?.host).toBe("alt.example");
      expect(s.pending_mail).toBeNull();
      unmount(c);
    });

    it("gespeichertes Rufzeichen ist nicht änderbar, mit Hinweis", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      const feld = ziel.querySelector("#s-call") as HTMLInputElement;
      expect(feld.readOnly).toBe(true);
      expect(ziel.querySelector("[data-call-fixed]")?.textContent).toBe(
        "Das Rufzeichen eines gespeicherten Eintrags lässt sich nicht ändern – neues Rufzeichen anlegen und das alte löschen.",
      );
      // Selbst ein erzwungener Wert benennt nichts um; Mail bleibt.
      setze(ziel, "#s-call", "oe2abc");
      setze(ziel, "#s-name", "Mike");
      absenden(ziel);
      await warten();
      const s = get(settings)!;
      expect(s.calls.map((x) => x.call)).toEqual(["OE2WAO", "OE2XKL"]);
      expect(s.calls[0].name).toBe("Mike");
      expect(s.calls[0].mail?.host).toBe("box.example");
      unmount(c);
    });

    it("Standard-Rufzeichen nicht löschbar, anderes mit Rückfrage", async () => {
      const frage = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);
      const c1 = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      const knopf = ziel.querySelector("[data-delete-call]") as HTMLButtonElement;
      expect(knopf.disabled).toBe(true);
      expect(knopf.getAttribute("title")).toBeTruthy();
      unmount(c1);
      const zu = vi.fn();
      const c2 = mount(CallForm, { target: ziel, props: { call: "OE2XKL", onclose: zu } });
      await warten();
      (ziel.querySelector("[data-delete-call]") as HTMLButtonElement).click();
      await warten();
      expect(frage.mock.calls[0][0]).toBe("OE2XKL löschen? Stationsschlüssel und Logbuch bleiben erhalten.");
      expect(saveSettings).not.toHaveBeenCalled();
      (ziel.querySelector("[data-delete-call]") as HTMLButtonElement).click();
      await warten();
      expect(get(settings)!.calls.map((x) => x.call)).toEqual(["OE2WAO"]);
      expect(saveSettings).toHaveBeenCalledTimes(1);
      expect(zu).toHaveBeenCalled();
      frage.mockRestore();
      unmount(c2);
    });

    it("Rückfrage nennt die Zahl der Mails; früheres Mail-Rufzeichen ist löschbar", async () => {
      const b = basis();
      b.calls[1].mail = { ...MAIL_DEFAULTS, host: "box.example" };
      loadSettings(b);
      vi.mocked(mailCountCall).mockResolvedValueOnce(4);
      const frage = vi.spyOn(window, "confirm").mockReturnValue(true);
      const c = mount(CallForm, { target: ziel, props: { call: "OE2XKL" } });
      await warten();
      const knopf = ziel.querySelector("[data-delete-call]") as HTMLButtonElement;
      expect(knopf.disabled).toBe(false);
      knopf.click();
      await warten();
      expect(mailCountCall).toHaveBeenCalledWith("OE2XKL");
      expect(frage.mock.calls[0][0]).toBe(
        "OE2XKL löschen? 4 Mails dieses Rufzeichens werden gelöscht. Stationsschlüssel und Logbuch bleiben erhalten.",
      );
      expect(get(settings)!.calls.map((x) => x.call)).toEqual(["OE2WAO"]);
      frage.mockRestore();
      unmount(c);
    });

    it("Speichern überschreibt einen inzwischen geänderten Standard nicht", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2XKL" } });
      await warten();
      // Anderswo (z. B. zweites Formular, Port-Seite) wird der Standard geändert.
      loadSettings({ ...basis(), station: { ...basis().station, default_profile: 2 } });
      setze(ziel, "#s-name", "Klub");
      absenden(ziel);
      await warten();
      expect(get(settings)!.station.default_profile).toBe(2);
      expect(get(settings)!.calls[1].name).toBe("Klub");
      unmount(c);
    });

    it("Als Standard verwenden schreibt default_profile", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2XKL" } });
      await warten();
      (ziel.querySelector('[data-profile="3"] [data-make-default]') as HTMLButtonElement).click();
      await warten();
      absenden(ziel);
      await warten();
      expect(get(settings)!.station.default_profile).toBe(3);
      unmount(c);
    });

    it("ungültiges Rufzeichen abgelehnt", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: null } });
      await warten();
      setze(ziel, "#s-call", "OE2WAO-1");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("gültiges Rufzeichen");
      expect(saveSettings).not.toHaveBeenCalled();
      unmount(c);
    });
  });

  describe("Angaben", () => {
    it("zeigt Platzhalter-Kennzeichen mit exakten Texten", () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      const texte = [...ziel.querySelectorAll("button.ph-chip")].map((b) => b.textContent?.trim());
      expect(texte).toEqual(["%mycall%", "%myname%", "%mylocator%", "%myqth%", "%myemail%", "%mywebsite%", "%mynote%"]);
      expect(ziel.querySelector("button.ph-chip")?.getAttribute("title")).toContain("Klick kopiert");
      expect([...ziel.querySelectorAll("button.ph-chip")].every((b) => b.getAttribute("tabindex") === "-1")).toBe(true);
      unmount(c);
    });

    it("Klick auf Kennzeichen kopiert den Platzhalter", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      (ziel.querySelectorAll("button.ph-chip")[3] as HTMLButtonElement).click();
      await warten();
      expect(schreiben).toHaveBeenCalledWith("%myqth%");
      unmount(c);
    });

    it("Klick auf den Feldtitel fokussiert das Feld und kopiert nichts", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      const namen: [string, string][] = [
        ["Rufzeichen", "s-call"],
        ["Name", "s-name"],
        ["Locator", "s-loc"],
        ["QTH", "s-qth"],
        ["E-Mail", "s-email"],
        ["Webseite", "s-web"],
        ["Bemerkung", "s-note"],
      ];
      for (const [titel, id] of namen) {
        const span = [...ziel.querySelectorAll(".lbl-row")].find((x) =>
          x.firstChild?.textContent?.trim().startsWith(titel),
        ) as HTMLElement;
        expect(span, titel).toBeTruthy();
        const label = span.closest("label") as HTMLLabelElement;
        expect(label.control?.id, titel).toBe(id);
        const klicks = vi.fn();
        label.control!.addEventListener("click", klicks);
        span.click();
        expect(klicks, titel).toHaveBeenCalledTimes(1);
        expect(ziel.querySelector(`#${id}`)?.getAttribute("aria-label"), titel).toBe(titel);
      }
      expect(schreiben).not.toHaveBeenCalled();
      unmount(c);
    });

    it("Hinweis verweist auf Texte und Vorlagen", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      (ziel.querySelector("[data-goto-texts]") as HTMLButtonElement).click();
      await warten();
      expect(get(settingsPanel)).toBe("texts");
      unmount(c);
    });

    it("speichert die Felder getrimmt beim richtigen Rufzeichen", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2XKL" } });
      setze(ziel, "#s-qth", "  Salzburg ");
      setze(ziel, "#s-email", " mike@example.org ");
      setze(ziel, "#s-web", " https://example.org ");
      setze(ziel, "#s-note", " Zeile 1\nZeile 2 ");
      absenden(ziel);
      await warten();
      const st = get(settings)!.calls[1];
      expect(st.call).toBe("OE2XKL");
      expect(st.profiles).toEqual(basis().calls[1].profiles);
      expect(st.qth).toBe("Salzburg");
      expect(st.email).toBe("mike@example.org");
      expect(st.website).toBe("https://example.org");
      expect(st.note).toBe("Zeile 1\nZeile 2");
      expect(get(settings)!.calls[0]).toEqual(basis().calls[0]);
      expect(saveSettings).toHaveBeenCalledTimes(1);
      expect(ziel.textContent).toContain("Gespeichert");
      unmount(c);
    });

    it("lehnt ungültige Webseite ab", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      setze(ziel, "#s-web", "ftp://example.org");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("http");
      expect(saveSettings).not.toHaveBeenCalled();
      unmount(c);
    });

    it("lehnt ungültige E-Mail ab", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      setze(ziel, "#s-email", "keine-mail");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("E-Mail");
      expect(saveSettings).not.toHaveBeenCalled();
      unmount(c);
    });
  });

  describe("Stationsschlüssel", () => {
    const klick = (sel: string) => (ziel.querySelector(sel) as HTMLButtonElement).click();
    async function schutzEin() {
      klick("#k-protect");
      await warten();
    }

    it("Schlüsselbereich ruft stationKeyInfo mit dem Rufzeichen des Formulars", async () => {
      vi.mocked(save).mockResolvedValue("C:/x/OE2XKL.hamterm-key");
      vi.mocked(rotateStationKey).mockResolvedValue({ fingerprint: "1111 2222 3333 4444", created_ms: 0 });
      const frage = vi.spyOn(window, "confirm").mockReturnValue(true);
      const c = mount(CallForm, { target: ziel, props: { call: "OE2XKL" } });
      await warten();
      expect(stationKeyInfo).toHaveBeenCalledWith("OE2XKL");
      expect(stationKeyInfo).not.toHaveBeenCalledWith("OE2WAO");
      klick("#k-export");
      await warten();
      expect(save).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: "OE2XKL.hamterm-key" }));
      expect(exportStationKey).toHaveBeenCalledWith("OE2XKL", "C:/x/OE2XKL.hamterm-key", null);
      klick("#k-rotate");
      await warten();
      expect(rotateStationKey).toHaveBeenCalledWith("OE2XKL");
      frage.mockRestore();
      unmount(c);
    });

    it("zeigt den Fingerabdruck", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      expect(ziel.querySelector("[data-key-fp]")?.textContent).toBe("a1b2 c3d4 e5f6 0718");
      expect(ziel.querySelector("[data-station-key]")?.textContent).toContain("28.11.2026");
      expect((ziel.querySelector("#k-protect") as HTMLInputElement).checked).toBe(false);
      expect(ziel.querySelector("#k-pw")).toBeNull();
      await schutzEin();
      expect((ziel.querySelector("#k-pw") as HTMLInputElement).type).toBe("password");
      expect((ziel.querySelector("#k-pw2") as HTMLInputElement).type).toBe("password");
      unmount(c);
    });

    it("Fehler beim Laden wird angezeigt", async () => {
      vi.mocked(stationKeyInfo).mockRejectedValue("Passwortspeicher gesperrt");
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      expect(ziel.querySelector("[data-key-error]")?.textContent).toContain("Passwortspeicher gesperrt");
      unmount(c);
    });

    it("Export ohne Passwort (Standard)", async () => {
      vi.mocked(save).mockResolvedValue("C:/x/OE2WAO.hamterm-key");
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      klick("#k-export");
      await warten();
      expect(exportStationKey).toHaveBeenCalledWith("OE2WAO", "C:/x/OE2WAO.hamterm-key", null);
      expect(ziel.textContent).toContain("Exportiert");
      expect(ziel.textContent).toContain("Haustürschlüssel");
      unmount(c);
    });

    it("Export ruft die API mit dem Passwort", async () => {
      vi.mocked(save).mockResolvedValue("C:/x/OE2WAO.hamterm-key");
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      await schutzEin();
      setze(ziel, "#k-pw", "geheim-123");
      setze(ziel, "#k-pw2", "geheim-123");
      klick("#k-export");
      await warten();
      expect(save).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: "OE2WAO.hamterm-key" }));
      expect(exportStationKey).toHaveBeenCalledWith("OE2WAO", "C:/x/OE2WAO.hamterm-key", "geheim-123");
      expect(ziel.textContent).toContain("Exportiert");
      expect((ziel.querySelector("#k-pw") as HTMLInputElement).value).toBe("");
      unmount(c);
    });

    it("Passwort unter 8 Zeichen → Fehler, kein Export", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      await schutzEin();
      setze(ziel, "#k-pw", "1234567");
      setze(ziel, "#k-pw2", "1234567");
      klick("#k-export");
      await warten();
      expect(ziel.querySelector("[data-key-error]")?.textContent).toContain("mindestens 8 Zeichen");
      expect(save).not.toHaveBeenCalled();
      expect(exportStationKey).not.toHaveBeenCalled();
      unmount(c);
    });

    it("abweichende Wiederholung → Fehler, kein Export", async () => {
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      await schutzEin();
      setze(ziel, "#k-pw", "geheim-123");
      setze(ziel, "#k-pw2", "geheim-124");
      klick("#k-export");
      await warten();
      expect(ziel.querySelector("[data-key-error]")?.textContent).toContain("stimmen nicht");
      expect(exportStationKey).not.toHaveBeenCalled();
      unmount(c);
    });

    it("Import übernimmt den neuen Fingerabdruck, Fehler werden angezeigt", async () => {
      vi.mocked(open).mockResolvedValue("C:/x/OE2WAO.hamterm-key");
      vi.mocked(importStationKey).mockResolvedValueOnce({ fingerprint: "ffff eeee dddd cccc", created_ms: 0 });
      const frage = vi.spyOn(window, "confirm").mockReturnValue(true);
      vi.mocked(stationKeyFileProtected).mockResolvedValue(true);
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      klick("#k-import");
      await warten();
      expect(ziel.querySelector("[data-key-error]")?.textContent).toContain("mit Passwort geschützt");
      expect(importStationKey).not.toHaveBeenCalled();
      expect((ziel.querySelector("#k-protect") as HTMLInputElement).checked).toBe(true);
      setze(ziel, "#k-pw", "geheim-123");
      klick("#k-import");
      await warten();
      expect(importStationKey).toHaveBeenCalledWith("OE2WAO", "C:/x/OE2WAO.hamterm-key", "geheim-123");
      expect(ziel.querySelector("[data-key-fp]")?.textContent).toBe("ffff eeee dddd cccc");
      vi.mocked(importStationKey).mockRejectedValueOnce("Schlüssel gehört zu OE2XYZ, nicht zum eigenen Rufzeichen OE2WAO");
      setze(ziel, "#k-pw", "geheim-123");
      klick("#k-import");
      await warten();
      expect(ziel.querySelector("[data-key-error]")?.textContent).toContain("gehört zu OE2XYZ");
      expect(frage.mock.calls[0][0]).toContain("melden dann „strittig“");
      vi.mocked(stationKeyFileProtected).mockResolvedValue(false);
      vi.mocked(importStationKey).mockResolvedValueOnce({ fingerprint: "aaaa bbbb cccc dddd", created_ms: 0 });
      klick("#k-import");
      await warten();
      expect(importStationKey).toHaveBeenLastCalledWith("OE2WAO", "C:/x/OE2WAO.hamterm-key", null);
      frage.mockRestore();
      unmount(c);
    });

    it("Import ersetzt den vorhandenen Schlüssel nur nach Bestätigung", async () => {
      vi.mocked(open).mockResolvedValue("C:/x/OE2WAO.hamterm-key");
      const frage = vi.spyOn(window, "confirm").mockReturnValue(false);
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      klick("#k-import");
      await warten();
      expect(frage).toHaveBeenCalledTimes(1);
      expect(importStationKey).not.toHaveBeenCalled();
      expect(ziel.querySelector("[data-key-fp]")?.textContent).toBe("a1b2 c3d4 e5f6 0718");
      frage.mockRestore();
      unmount(c);
    });

    it("neuer Schlüssel nur nach Bestätigung", async () => {
      vi.mocked(rotateStationKey).mockResolvedValue({ fingerprint: "1111 2222 3333 4444", created_ms: 0 });
      const frage = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);
      const c = mount(CallForm, { target: ziel, props: { call: "OE2WAO" } });
      await warten();
      klick("#k-rotate");
      await warten();
      expect(frage.mock.calls[0][0]).toContain("ohne Warnung, solange der alte ihn unterschreibt");
      expect(frage.mock.calls[0][0]).toContain("Andere Rechner mit demselben Schlüssel und frühere Exporte");
      expect(frage.mock.calls[0][0]).toContain("neu exportieren");
      expect(rotateStationKey).not.toHaveBeenCalled();
      klick("#k-rotate");
      await warten();
      expect(rotateStationKey).toHaveBeenCalledTimes(1);
      expect(rotateStationKey).toHaveBeenCalledWith("OE2WAO");
      expect(ziel.querySelector("[data-key-fp]")?.textContent).toBe("1111 2222 3333 4444");
      frage.mockRestore();
      unmount(c);
    });
  });
});
