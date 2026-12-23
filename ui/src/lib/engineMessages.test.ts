import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { get } from "svelte/store";
import { ENGINE_MESSAGES } from "./engineMessages";
import { engineText } from "./engineText";
import { setLang, t } from "./i18n";

/** Alle `.rs`-Dateien unter `dir` (Tests laufen im Ordner `ui/`). */
function rustDateien(dir: string): string[] {
  return (readdirSync(dir, { recursive: true }) as string[]).filter((f) => f.endsWith(".rs")).map((f) => join(dir, f));
}
const quellen = ["../crates", "../src-tauri/src"].flatMap(rustDateien).map((f) => readFileSync(f, "utf8"));

/** Rust-Quelltext in einer Form: Zeilenfortsetzung (`\` am Zeilenende) zusammengezogen, Werte als `{}`. */
const form = (s: string): string => s.replace(/\\\r?\n\s*/g, "").replace(/\{[^{}\n"]*\}/g, "{}");
const rust = form(quellen.join("\n"));

const werte = (s: string): string[] => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

describe("Tabelle der Rust-Meldungen", () => {
  it("jede deutsche Vorlage steht im Rust-Quelltext", () => {
    expect(quellen.length).toBeGreaterThan(50);
    const fehlt = ENGINE_MESSAGES.map(([de]) => de).filter((de) => !rust.includes(`"${form(de)}"`));
    expect(fehlt).toEqual([]);
  });

  it("gleiche Werte in allen Sprachen, keine Vorlage doppelt", () => {
    for (const [de, en, itText, esText, frText] of ENGINE_MESSAGES) {
      expect(werte(en), de).toEqual(werte(de));
      expect(werte(itText), de).toEqual(werte(de));
      expect(werte(esText), de).toEqual(werte(de));
      expect(werte(frText), de).toEqual(werte(de));
    }
    const alle = ENGINE_MESSAGES.map(([de]) => de);
    expect(alle.filter((x, i) => alle.indexOf(x) !== i)).toEqual([]);
  });

  it("übersetzt Werte, verschachtelte und aneinandergereihte Meldungen", () => {
    setLang("en");
    const en = get(t);
    expect(engineText("Port Funk ist ausgeschaltet", en)).toBe("Port Funk is switched off");
    expect(engineText("Port Funk nicht bereit: Tongerät lässt sich nicht öffnen: Eingang startet nicht", en)).toBe(
      "Port Funk not ready: Cannot open the audio device: The input does not start",
    );
    expect(engineText("Funk: „Test“: Verbindung zur Box getrennt (Box hat getrennt)", en)).toBe(
      "Radio: “Test”: Connection to the box lost (the box disconnected)",
    );
    expect(engineText("POP3: Zeitüberschreitung: die Box antwortet nicht · NNTP: übersprungen – Box nicht erreichbar", en)).toBe(
      "POP3: Timeout: the box does not respond · NNTP: skipped – box not reachable",
    );
    setLang("it");
    expect(engineText("Die Datei ist größer als 10 MB", get(t))).toBe("Il file è più grande di 10 MB");
    expect(engineText("Datenbankfehler: x", get(t))).not.toContain("Datenbankfehler");
    setLang("es");
    expect(engineText("Port Funk ist ausgeschaltet", get(t))).toBe("El puerto Funk está apagado");
    expect(engineText("POP3: Zeitüberschreitung: die Box antwortet nicht · NNTP: übersprungen – Box nicht erreichbar", get(t))).toBe(
      "POP3: Tiempo agotado: el buzón no responde · NNTP: omitido; buzón inalcanzable",
    );
    setLang("fr");
    expect(engineText("Port Funk ist ausgeschaltet", get(t))).toBe("Le port Funk est arrêté");
    expect(engineText("POP3: Zeitüberschreitung: die Box antwortet nicht · NNTP: übersprungen – Box nicht erreichbar", get(t))).toBe(
      "POP3\u00a0: Délai dépassé\u00a0: la boîte ne répond pas · NNTP\u00a0: ignoré – boîte injoignable",
    );
    setLang("de");
    expect(engineText("Port Funk ist ausgeschaltet", get(t))).toBe("Port Funk ist ausgeschaltet");
  });
});
