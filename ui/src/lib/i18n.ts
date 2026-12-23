// Mehrsprachigkeit: alle Oberflächentexte stehen in i18n/{en,de,it,es,fr}.json.
// `t` ist ein Store mit Übersetzungsfunktion: in Komponenten `$t("schluessel")`.
import { derived, writable } from "svelte/store";
import de from "./i18n/de.json";
import en from "./i18n/en.json";
import it from "./i18n/it.json";
import es from "./i18n/es.json";
import fr from "./i18n/fr.json";

export type Lang = "en" | "de" | "it" | "es" | "fr";

/** Angebotene Sprachen in Anzeigereihenfolge (Englisch zuerst), jeweils im eigenen Namen. */
export const LANGS: readonly { id: Lang; name: string; short: string }[] = [
  { id: "en", name: "English", short: "EN" },
  { id: "de", name: "Deutsch", short: "DE" },
  { id: "it", name: "Italiano", short: "IT" },
  { id: "es", name: "Español", short: "ES" },
  { id: "fr", name: "Français", short: "FR" },
];

export const isLang = (l: unknown): l is Lang => LANGS.some((x) => x.id === l);

const tabellen: Record<Lang, Record<string, string>> = { en, de, it, es, fr };

export const lang = writable<Lang>("de");

export function setLang(l: Lang): void {
  lang.set(l);
}

/** Übersetzt einen Schlüssel; unbekannte Schlüssel kommen unverändert zurück. */
export const t = derived(lang, ($lang) => (key: string): string => tabellen[$lang][key] ?? key);

/** Setzt `{name}`-Platzhalter in einem übersetzten Text ein. */
export function fill(text: string, vars: Record<string, string> = {}): string {
  return text.replace(/\{(\w+)\}/g, (m, k: string) => vars[k] ?? m);
}
