import { describe, expect, it } from "vitest";
import { get } from "svelte/store";
import de from "./i18n/de.json";
import en from "./i18n/en.json";
import itTab from "./i18n/it.json";
import esTab from "./i18n/es.json";
import frTab from "./i18n/fr.json";
import { t, setLang, LANGS, isLang } from "./i18n";

describe("i18n", () => {
  it("de und en haben dieselbe Schlüsselmenge", () => {
    expect(Object.keys(en).sort()).toEqual(Object.keys(de).sort());
  });
  it("it hat dieselben Schlüssel und Platzhalter wie en", () => {
    expect(Object.keys(itTab)).toEqual(Object.keys(en));
    const ph = (s: string) => (s.match(/\{\w+\}/g) ?? []).sort();
    for (const [k, v] of Object.entries(en)) expect(ph((itTab as Record<string, string>)[k]), k).toEqual(ph(v));
  });
  it("es hat dieselben Schlüssel und Platzhalter wie en", () => {
    expect(Object.keys(esTab)).toEqual(Object.keys(en));
    const ph = (s: string) => (s.match(/\{\w+\}/g) ?? []).sort();
    for (const [k, v] of Object.entries(en)) expect(ph((esTab as Record<string, string>)[k]), k).toEqual(ph(v));
  });
  it("fr hat dieselben Schlüssel und Platzhalter wie en", () => {
    expect(Object.keys(frTab)).toEqual(Object.keys(en));
    const ph = (s: string) => (s.match(/\{\w+\}/g) ?? []).sort();
    for (const [k, v] of Object.entries(en)) expect(ph((frTab as Record<string, string>)[k]), k).toEqual(ph(v));
  });
  it("Hinweise nennen nur Beispielrufzeichen, Windows-1252 heißt nicht Standard", () => {
    for (const tab of [de, en, itTab, esTab, frTab]) {
      for (const s of [tab.nc_via_ph, tab.nc_via_hint])
        for (const call of s.match(/\b[A-Z]{1,2}\d[A-Z]{2,3}\b/g) ?? []) expect(call).toMatch(/^OE0/);
      expect(tab.cs_Windows1252).toBe("Windows-1252");
    }
  });
  it("Sprachliste: Englisch zuerst, jede Sprache hat eine Tabelle", () => {
    expect(LANGS.map((l) => l.id)).toEqual(["en", "de", "it", "es", "fr"]);
    expect(isLang("it")).toBe(true);
    expect(isLang("fr")).toBe(true);
    expect(isLang("nl")).toBe(false);
    setLang("it");
    expect(get(t)("nav_settings")).not.toBe("nav_settings");
    expect(get(t)("lang_group")).toBe("Lingua");
    setLang("es");
    expect(get(t)("lang_group")).toBe("Idioma");
    setLang("fr");
    expect(get(t)("lang_group")).toBe("Langue");
    setLang("de");
  });
  it("kein Wert ist leer", () => {
    for (const m of [de, en, itTab, esTab, frTab])
      for (const [k, v] of Object.entries(m)) expect(v.trim(), k).not.toBe("");
  });
  it("t liefert je nach Sprache den Text", () => {
    setLang("en");
    expect(get(t)("nav_terminal")).toBe("Terminal");
    expect(get(t)("nav_settings")).toBe("Settings");
    setLang("de");
    expect(get(t)("nav_terminal")).toBe("Terminal");
    expect(get(t)("nav_settings")).toBe("Optionen");
  });
  it("unbekannter Schlüssel wird als Schlüssel ausgegeben", () => {
    expect(get(t)("gibt_es_nicht")).toBe("gibt_es_nicht");
  });
  it("Texte zu eingehenden Verbindungen: Protokollbegriff und Feldbezeichnung", () => {
    expect(de.in_known_sub).toContain("abgewiesen");
    expect(en.in_known_sub).toContain("rejected");
    expect(de.log_end_Rejected).toBe("abgewiesen");
    expect(de.ph_mynote).toContain(de.st_note);
    expect(en.ph_mynote.toLowerCase()).toContain(en.st_note.toLowerCase());
    expect(de.ph_name).toContain("Rufzeichen");
    expect(en.ph_name).toContain("callsign");
  });
});
