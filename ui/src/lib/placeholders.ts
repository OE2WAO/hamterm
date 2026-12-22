import type { TextSettings } from "./api";

/** Platzhalter für Vorlagen; gleiche Namen und Reihenfolge wie `template::PLACEHOLDERS` im Kern. `desc` ist ein i18n-Schlüssel. */
export const PLACEHOLDERS: { key: string; desc: string }[] = [
  "call",
  "name",
  "qth",
  "last_conn",
  "mycall",
  "myname",
  "myqth",
  "mylocator",
  "myemail",
  "mywebsite",
  "mynote",
  "date",
  "time",
  "version",
  "uptime",
].map((n) => ({ key: `%${n}%`, desc: `ph_${n}` }));

const ALL_KEYS = PLACEHOLDERS.map((p) => p.key);
/** Nur eigene Angaben (Mail-Signatur: keine Gegenstelle). */
const OWN_KEYS = ["%mycall%", "%myname%", "%myqth%", "%mylocator%", "%myemail%", "%mywebsite%", "%mynote%", "%date%", "%time%", "%version%", "%uptime%"];

/** Bearbeitbare Texte; `def` ist der Vorgabetext wie im Kern (`DEFAULT_CTEXT_*`), `placeholders` die zum Text passenden Platzhalter. */
export const TEXTS: { id: keyof TextSettings; label: string; known: boolean; def: string; placeholders: string[] }[] = [
  {
    id: "ctext_known",
    label: "tx_ctext_known",
    known: true,
    def: "Hello %name%, welcome to %mycall% (hamterm %version%).\nLast connection: %last_conn%\n",
    placeholders: ALL_KEYS,
  },
  {
    id: "ctext_unknown",
    label: "tx_ctext_unknown",
    known: false,
    def: "Hello %call%, welcome to %mycall% (hamterm %version%).\n",
    placeholders: ALL_KEYS,
  },
  {
    id: "info",
    label: "tx_info",
    known: true,
    def: "Station %mycall%, op %myname%, QTH %myqth% (%mylocator%). hamterm %version%.\n",
    placeholders: ALL_KEYS,
  },
  {
    id: "news",
    label: "tx_news",
    known: true,
    def: "No news at %mycall%.\n",
    placeholders: ALL_KEYS,
  },
  {
    id: "bye",
    label: "tx_bye",
    known: true,
    def: "73 %name%, thanks for the QSO. %mycall% disconnects.\n",
    placeholders: ALL_KEYS,
  },
  {
    id: "mail_signature",
    label: "tx_mail_signature",
    known: false,
    def: "73 de %mycall%\n%myname%, %myqth% (%mylocator%)\n",
    placeholders: OWN_KEYS,
  },
];

/** Gespeicherte Vorlage oder Vorgabe (ältere Einstellungen ohne die neuen Texte). */
export function textOf(t: TextSettings | undefined, id: keyof TextSettings): { enabled: boolean; text: string } {
  return t?.[id] ?? { enabled: true, text: TEXTS.find((x) => x.id === id)?.def ?? "" };
}
