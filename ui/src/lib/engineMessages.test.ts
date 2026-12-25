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

describe("Meldungen externer Modems", () => {
  const meldungen = [
    "Port KW ist ein Modemport: keine Digipeater möglich",
    "Das Modem an Port KW hat schon eine Verbindung",
    "Das Modem an Port KW beendet noch die letzte Verbindung – bitte gleich noch einmal",
    "Port KW ist ein Modemport: kein AX.25-Frame möglich – Frame verworfen",
    "Verbindung zum Modem verloren",
    "Modem meldet Verbindung mit N1CALL – eigener Verbindungsaufbau zu N2CALL beendet",
    "Modem meldet neue Verbindung mit N1CALL – Verbindung mit N2CALL beendet",
    "Verbindung mit „X“ abgewiesen: Rufzeichen ungültig",
    "Verbindungswunsch von N1CALL abgewiesen: kein eigenes Rufzeichen für das Modem",
    "Modem: 5 Byte ohne Verbindung verworfen",
    "Modem: Zustand IDLE",
    "Modem meldet Fehler: x",
    "Modem: Modemprogramm beendet, neu gestartet",
    "Modem: Kennung N1CALL",
    "Kein Modemport – Auftrag an das Modem verworfen",
    "Modem nicht offen – Auftrag verworfen",
    "Modem nicht verbunden: 5 Byte verworfen",
    "3 unbestätigte Datenblöcke verworfen",
    "Modem: PTT nach Verbindungsende abgeschaltet",
    "Verbindungswunsch von N1CALL abgewiesen: Port nimmt keine Rufe an",
    "Port 65535 ohne Datenport",
    "Modem nicht verbunden: Verbindungsaufbau verworfen",
    "PTT nach 30 s abgeschaltet",
    "PTT an COM5 lässt sich nicht schalten: x",
    "Verbindung zum Modem 127.0.0.1:8515 fehlgeschlagen: x",
    "keine Antwort vom Modem 127.0.0.1:8515 innerhalb von 5 s",
    "Befehlsport vom Modem beendet",
    "Datenport vom Modem beendet",
    "Lesefehler: x",
    "Schreibfehler: x",
    "Modem nimmt keine Daten an",
    "Modem nimmt keine Befehle an",
    "Daten einer beendeten Verbindung verworfen",
    "Weitere Rufzeichen nicht beim Modem angemeldet: N1CALL",
    "Rufzeichen „X“ für das Modem ungültig",
    "Kein eigenes Rufzeichen für das Modem",
    "Modemprogramm „x“ nicht gefunden",
    "Modemprogramm „x“ lässt sich nicht starten: y",
    "Modemprogramm gestartet, antwortet aber nicht auf Port 8515",
    "Modemprogramm „x“ beendet sich sofort (Code 1)",
    "Modemprogramm beendet, neu gestartet",
    "Port „KW“: Host fehlt",
    "Port „KW“: Port 0 ungültig (1 bis 65534)",
    "Port „KW“: Bandbreite 300 gibt es bei ARDOP nicht",
    "Port „KW“: Verbindungsversuche 1 ungültig (2 bis 15)",
    "Ports „A“ und „B“ nutzen dasselbe Modem (127.0.0.1:8515)",
    "Port „KW“: Modemprogramm aus der Sicherung nicht übernommen – bitte unter PORTS prüfen und neu eintragen",
    "Trennen wartet, bis das Modem die Daten gesendet hat (bis 120 s ohne Fortschritt; erneut Trennen = sofort)",
    "Modem sendet seit 120 s nichts mehr – Verbindung wird getrennt",
    "VARA lehnt „BW2300“ ab",
    "VARA nimmt nur ein Rufzeichen an: N0CALL-7 nicht angemeldet",
    "VARA findet die Soundkarte nicht",
    "Zeile vom Modem zu lang – verworfen",
  ];

  it.each(["en", "it", "es", "fr"] as const)("alle übersetzt (%s)", (l) => {
    setLang(l);
    const offen = meldungen.filter((m) => {
      const u = engineText(m, get(t));
      // Kein deutsches Wort darf übrig bleiben.
      return u === m || /\b(Modemprogramm|Verbindung|verworfen|Rufzeichen|Auftrag|Zustand|fehlgeschlagen)\b/.test(u);
    });
    expect(offen).toEqual([]);
    setLang("de");
  });

  it.each(["en", "it", "es", "fr"] as const)("VARA-Meldungen auch innerhalb von „Modem …“ übersetzt (%s)", (l) => {
    setLang(l);
    const innen = meldungen.filter((m) => m.startsWith("VARA ") || m.startsWith("Zeile "));
    expect(innen).toHaveLength(4);
    for (const m of innen) {
      const allein = engineText(m, get(t));
      expect(allein).not.toBe(m);
      for (const rahmen of ["Modem: ", "Modem meldet Fehler: "]) {
        const u = engineText(rahmen + m, get(t));
        expect(u.endsWith(allein), u).toBe(true);
      }
    }
    setLang("de");
  });
});
