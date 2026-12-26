import { describe, expect, it } from "vitest";
import { get } from "svelte/store";
import { setLang, t } from "./i18n";
import { engineText, errText } from "./engineText";
import de from "./i18n/de.json";
import en from "./i18n/en.json";

describe("Meldungen des Rust-Teils", () => {
  it("englisch: bekannte Meldungen übersetzt, Werte übernommen", () => {
    setLang("en");
    const tr = get(t);
    expect(engineText("Datenbank nicht verfügbar: Datei gesperrt", tr)).toBe("Database not available: Datei gesperrt");
    expect(engineText("Ungültiger Locator", tr)).toBe("Invalid locator");
    expect(engineText("Rufzeichen OE5DXL ist bereits vorhanden", tr)).toBe("Callsign OE5DXL already exists");
    expect(engineText("C:\\hamterm\\hamterm.db ist schreibgeschützt", tr)).toBe("C:\\hamterm\\hamterm.db is write-protected");
    expect(
      engineText("Eintrag OE2XZR ist ein Digi-Eintrag; Stationsdaten werden nur für Benutzer übernommen", tr),
    ).toBe("Entry OE2XZR is a Digi entry; station data is only taken over for users");
    expect(errText(new Error("Kontakte nicht verfügbar"))).toBe("Contacts not available");
    expect(errText("Ungültiges Rufzeichen: !!")).toBe("Invalid callsign: !!");
    setLang("de");
  });

  it("englisch: Meldungen von Rufzeichen umziehen", () => {
    setLang("en");
    const tr = get(t);
    expect(engineText("Das ist eine Sicherung, keine Rufzeichen-Datei", tr)).toBe("This is a backup, not a callsign file");
    expect(engineText("Passwort falsch oder Datei beschädigt", tr)).toBe("Wrong password or file damaged");
    expect(engineText("Rufzeichen OE2XYZ steht nicht in den Einstellungen", tr)).toBe("Callsign OE2XYZ is not in the settings");
    expect(engineText("Rufzeichen-Datei ungültig: call.json fehlt", tr)).toBe("Callsign file invalid: call.json fehlt");
    expect(engineText("Mail über Funk: Port in Optionen › Mail › Mailboxen prüfen, sobald Ports zugeordnet sind.", tr)).toBe(
      "Mail over radio: check the port in Settings › Mail › Mailboxes once ports are assigned.",
    );
    expect(
      engineText("Datenbankfehler: x. Nicht alles ließ sich zurücknehmen, bitte die Sicherung vor dem Einspielen einspielen: C:\s.htbak", tr),
    ).toBe("Datenbankfehler: x. Not everything could be undone, please restore the backup made before importing: C:\s.htbak");
    setLang("de");
  });

  it("englisch: Winlink-Meldungen (reine Sitzung, aus)", () => {
    setLang("en");
    const tr = get(t);
    expect(engineText("Verbindung gehört dem Winlink-Abgleich – keine Eingabe", tr)).toBe("Connection belongs to the Winlink sync – no input");
    expect(engineText("Winlink ist aus – bitte in den Optionen einschalten", tr)).toBe("Winlink is off – please turn it on in the options");
    expect(engineText("Telnet ist aus – bitte in den Optionen einschalten", tr)).toBe("Telnet is off – please turn it on in the options");
    setLang("de");
  });

  it("deutsch unverändert, unbekannte Meldungen unverändert", () => {
    setLang("de");
    const tr = get(t);
    for (const m of [
      "Datenbank nicht verfügbar: x",
      "Rufzeichen OE5DXL ist bereits vorhanden",
      "Eintrag OE2XZR ist ein Mailbox-Eintrag; Stationsdaten werden nur für Benutzer übernommen",
    ])
      expect(engineText(m, tr)).toBe(m);
    setLang("en");
    expect(engineText("Irgendein anderer Fehler", get(t))).toBe("Irgendein anderer Fehler");
    setLang("de");
  });

  it("jeder Schlüssel in beiden Sprachen", () => {
    const keys = (o: Record<string, string>) => Object.keys(o).filter((k) => k.startsWith("eng_"));
    expect(keys(en).sort()).toEqual(keys(de).sort());
    expect(keys(de).length).toBeGreaterThan(15);
  });
});

describe("Meldungen zu Winlink über Funkmodem", () => {
  it("englisch übersetzt, Werte übernommen", () => {
    setLang("en");
    const tr = get(t);
    expect(engineText("Winlink über Funkmodem ist aus oder nicht eingerichtet", tr)).toBe("Winlink over radio modem is off or not set up");
    expect(engineText("Winlink über Funkmodem: OE0ABC ist auf Port KW nicht eingerichtet (SSID in keiner Unterkonfiguration des Ports)", tr)).toBe(
      "Winlink over radio modem: OE0ABC is not set up on port KW (SSID not in any sub-configuration of the port)",
    );
    expect(engineText("Winlink über Funkmodem: OE0ABC-5 ist auf Port KW nicht eingerichtet (das Modem meldet nur die ersten 5 Rufzeichen des Ports an)", tr)).toBe(
      "Winlink over radio modem: OE0ABC-5 is not set up on port KW (the modem registers only the first 5 callsigns of the port)",
    );
    expect(engineText("Rufzeichen OE0ABC-5 ist auf Port KW nicht eingerichtet", tr)).toBe("Callsign OE0ABC-5 is not set up on port KW");
    expect(engineText("Gateway-Rufzeichen über Funkmodem ungültig", tr)).toBe("Invalid gateway callsign for radio modem");
    expect(engineText("Abgleich-Intervall über Funkmodem: 0 oder mindestens 10 Minuten", tr)).toBe("Sync interval over radio modem: 0 or at least 10 minutes");
    expect(engineText("Port KW ist belegt: Winlink über Funkmodem von OE0ABC läuft – bitte gleich noch einmal versuchen", tr)).toContain("Winlink over radio modem of OE0ABC");
  });
});
