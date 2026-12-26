// Meldungen aus dem Rust-Teil kommen deutsch. Bekannte Meldungen (Datenbank, Kontakte, Logbuch,
// Sicherung, Rufzeichen umziehen) werden hier über i18n-Schlüssel `eng_*` übersetzt,
// alle übrigen über die Tabelle in `engineMessages.ts`; unbekannte bleiben unverändert.
import { get } from "svelte/store";
import { ENGINE_MESSAGES } from "./engineMessages";
import { fill, lang, t } from "./i18n";

type Tr = (key: string) => string;

/** Muster der deutschen Meldung → Schlüssel; benannte Gruppen füllen die Platzhalter. */
const MUSTER: [RegExp, string][] = [
  // Vor allen anderen: enthält eine weitere Meldung.
  [/^(?<error>.+)\. Nicht alles ließ sich zurücknehmen, bitte die Sicherung vor dem Einspielen einspielen: (?<path>.+)$/s, "eng_cm_partial_undo"],
  [/^Datenbank nicht verfügbar: (?<error>.+)$/s, "eng_db_unavailable_why"],
  [/^Datenbank nicht verfügbar$/, "eng_db_unavailable"],
  [/^Datenbankfehler: (?<error>.+)$/s, "eng_db_error"],
  [/^Datenbank stammt von einer neueren hamterm-Version$/, "eng_db_newer"],
  [/^Die Sicherung stammt aus einer neueren hamterm-Version$/, "eng_backup_newer"],
  [/^Kontakte nicht verfügbar$/, "eng_contacts_unavailable"],
  [/^Vertrauensspeicher nicht verfügbar$/, "eng_trust_unavailable"],
  [/^Passwortspeicher nicht verfügbar$/, "eng_secrets_unavailable"],
  [/^Verbindungsprotokoll nicht verfügbar$/, "eng_log_unavailable"],
  [/^Logbuch ist beendet$/, "eng_log_ended"],
  [/^Logbuch antwortet nicht$/, "eng_log_no_answer"],
  [/^Protokolleintrag nicht gefunden$/, "eng_log_entry_missing"],
  [/^Ungültiger Locator$/, "eng_bad_locator"],
  [/^Ungültiger Benutzername$/, "eng_bad_user"],
  [/^Ungültige E-Mail-Adresse$/, "eng_bad_email"],
  [/^Ungültiges Rufzeichen: (?<call>.*)$/s, "eng_bad_call"],
  // Pfad (Kontakt, Neue Verbindung)
  [/^Ungültiges Rufzeichen „(?<call>.*)“$/s, "eng_bad_call"],
  [/^Gegenstelle fehlt$/, "eng_path_no_target"],
  [/^Rufzeichen nach V fehlt$/, "eng_path_v_missing"],
  [/^Höchstens (?<n>\d+) Digipeater \(V\) je Schritt erlaubt$/, "eng_path_max_digis"],
  [/^Verbindung über Pfad wird aufgebaut$/, "eng_path_busy"],
  // Winlink über Packet (Optionen → Winlink)
  [/^Gateway-Rufzeichen fehlt$/, "eng_wl_gateway_missing"],
  [/^Gateway-Rufzeichen mit SSID angeben \(z\. B\. OE2XZR-11\)$/, "eng_wl_gateway_ssid"],
  [/^Gateway-Rufzeichen über Funkmodem ungültig$/, "eng_wl_modem_gateway"],
  [/^Abgleich-Intervall über Funkmodem: 0 oder mindestens 10 Minuten$/, "eng_wl_modem_interval"],
  [/^Verbindung gehört dem Winlink-Abgleich – keine Eingabe$/, "eng_wl_pure_input"],
  [/^Winlink ist aus – bitte in den Optionen einschalten$/, "eng_wl_off"],
  [/^Telnet ist aus – bitte in den Optionen einschalten$/, "eng_wl_telnet_off"],
  [/^Rufzeichen (?<call>\S+) ist bereits vorhanden$/, "eng_call_exists"],
  [
    /^Eintrag (?<call>\S+) ist ein (?<kind>\S+)-Eintrag; Stationsdaten werden nur für Benutzer übernommen$/,
    "eng_peer_not_user",
  ],
  [/^Zieldatei existiert schon: (?<path>.+)$/s, "eng_target_exists"],
  [/^(?<path>.+) ist schreibgeschützt$/s, "eng_read_only"],
  [/^Einspielen läuft bereits$/, "eng_restore_running"],
  [/^Bitte zuerst alle Verbindungen trennen$/, "eng_disconnect_first"],
  // Rufzeichen umziehen
  [/^Passwort falsch oder Datei beschädigt$/, "eng_wrong_pw"],
  [/^Passwortspeicher nicht lesbar, Export abgebrochen$/, "eng_cm_vault_export"],
  [/^Passwortspeicher nicht verfügbar, Import abgebrochen$/, "eng_cm_vault_import"],
  [/^Zu viele Daten für eine Rufzeichen-Datei \(über 512 MB\)$/, "eng_cm_too_big"],
  [/^Rufzeichen ungültig \((?<error>.*)\)$/s, "eng_cm_call_invalid"],
  [/^Rufzeichen darf keine SSID enthalten$/, "eng_cm_no_ssid"],
  [/^Rufzeichen (?<call>\S+) steht nicht in den Einstellungen$/, "eng_cm_not_in_settings"],
  [/^Rufzeichen nicht in Großschreibung$/, "eng_cm_not_upper"],
  [/^Rufzeichen stimmt nicht mit den Einstellungen überein$/, "eng_cm_call_mismatch"],
  [/^Daten nicht lesbar: (?<error>.+)$/s, "eng_cm_data_unreadable"],
  [/^Keine hamterm-Rufzeichen-Datei$/, "eng_cm_not_call_file"],
  [/^Das ist eine Sicherung, keine Rufzeichen-Datei$/, "eng_cm_is_backup"],
  [/^Datei stammt von einer neueren hamterm-Version, bitte hamterm aktualisieren$/, "eng_cm_newer"],
  [/^Rufzeichen-Datei ungültig: (?<why>.+)$/s, "eng_cm_invalid_why"],
  [/^Rufzeichen-Datei ungültig$/, "eng_cm_invalid"],
  [/^Rufzeichen-Datei enthält fremde Daten$/, "eng_cm_foreign"],
  [/^Stationsschlüssel in der Rufzeichen-Datei nicht lesbar$/, "eng_cm_key_unreadable"],
  [/^Arbeitskopie nicht schreibbar: (?<error>.+)$/s, "eng_cm_work_copy"],
  [/^Arbeitskopie nicht gelöst: (?<error>.+)$/s, "eng_cm_detach"],
  [/^Keine freie Kennung für eine Unterkonfiguration$/, "eng_cm_no_free_id"],
  [/^Einstellungen nicht speicherbar: (?<error>.+)$/s, "eng_cm_settings_unsaved"],
  [/^Einstellungen nicht lesbar: (?<error>.+)$/s, "eng_cm_settings_unreadable"],
  [/^Einstellungen gespeichert, aber nicht übernommen: (?<error>.+)$/s, "eng_cm_not_applied"],
  [/^Datei nicht lesbar: (?<error>.+)$/s, "eng_cm_file_unreadable"],
  [/^Datei ist zu groß$/, "eng_cm_file_too_big"],
  [/^Pfad ist kein gültiger Text$/, "eng_cm_path_text"],
  [/^Mail über Funk: Port in Optionen › Mail › Mailboxen prüfen, sobald Ports zugeordnet sind\.$/, "eng_cm_radio_port"],
];

type Uebersetzung = "en" | "it" | "es" | "fr";
type Vorlage = { re: RegExp; fest: number; en: string; it: string; es: string; fr: string };

/** Vorlage mit `{a}` … als Ausdruck; `fest` = Länge des festen Textes. */
function vorlage(de: string, en: string, it: string, es: string, fr: string): Vorlage {
  const teile = de.split(/\{(\w+)\}/);
  const re = teile.map((x, i) => (i % 2 ? `(?<${x}>.+?)` : x.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))).join("");
  const fest = teile.reduce((n, x, i) => (i % 2 ? n : n + x.length), 0);
  return { re: new RegExp(`^${re}$`, "s"), fest, en, it, es, fr };
}

/** Genaueste Vorlage zuerst: „Funk: Löschen von …“ vor „Funk: {a}“. Erst bei Bedarf aufgebaut. */
let vorlagen: Vorlage[] | null = null;
const alleVorlagen = (): Vorlage[] =>
  (vorlagen ??= ENGINE_MESSAGES.map(([de, en, it, es, fr]) => vorlage(de, en, it, es, fr)).sort((a, b) => b.fest - a.fest));

/** Übersetzt `msg`; eingesetzte Werte, die selbst Meldungen sind, bis zur Tiefe `tiefe`. */
function uebersetze(msg: string, tr: Tr, l: Uebersetzung, tiefe: number): string {
  for (const [re, key] of MUSTER) {
    const m = re.exec(msg);
    if (m) return fill(tr(key), m.groups ?? {});
  }
  const tiefer = (x: string): string => (tiefe > 0 ? uebersetze(x, tr, l, tiefe - 1) : x);
  // Mehrere Fehler in einem Bericht (Mail): einzeln, sonst schluckt ein Wert den Rest.
  if (msg.includes(" · ")) return msg.split(" · ").map(tiefer).join(" · ");
  for (const v of alleVorlagen()) {
    const m = v.re.exec(msg);
    if (m) return fill(v[l], Object.fromEntries(Object.entries(m.groups ?? {}).map(([k, w]) => [k, tiefer(w)])));
  }
  return msg.includes("; ") ? msg.split("; ").map(tiefer).join("; ") : msg;
}

/** Übersetzt eine bekannte Meldung des Rust-Teils; sonst unverändert. */
export function engineText(msg: string, tr: Tr): string {
  const l = get(lang);
  return l === "de" ? msg : uebersetze(msg, tr, l, 4);
}

/** Fehler (aus `invoke`) als Text in der aktuellen Sprache. */
export function errText(e: unknown): string {
  return engineText(e instanceof Error ? e.message : String(e), get(t));
}
