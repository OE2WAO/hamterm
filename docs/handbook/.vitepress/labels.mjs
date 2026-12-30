// Bezeichnungen der Oberfläche: `[[schlüssel]]` im Text wird beim Bau durch den Text aus
// ui/src/lib/i18n/<sprache>.json ersetzt, damit das Handbuch dieselben Wörter wie hamterm verwendet.
import { readFileSync } from "node:fs";

const load = (lang) => JSON.parse(readFileSync(new URL(`../../../ui/src/lib/i18n/${lang}.json`, import.meta.url), "utf8"));
const TABLES = { de: load("de"), en: load("en"), it: load("it") };

/** Sprache aus dem Pfad relativ zum Handbuch (`de/…`, `en/…`, `it/…`); sonst Englisch. */
export function langOf(relativePath) {
  const first = relativePath.split("/")[0];
  return first in TABLES ? first : "en";
}

/** Ersetzt `[[schlüssel]]`; ein unbekannter Schlüssel bricht den Bau ab. */
export function resolveLabels(src, lang, file) {
  return src.replace(/\[\[([a-z]\w*)\]\]/g, (_, key) => {
    const text = TABLES[lang][key];
    if (text === undefined) throw new Error(`${file}: unbekannter Schlüssel ${key}`);
    return text;
  });
}

/** markdown-it-Erweiterung; läuft vor allem anderen und damit auch für die Suche. */
export function labelsPlugin(md) {
  md.core.ruler.before("normalize", "ui-labels", (state) => {
    const file = state.env?.relativePath ?? "index.md";
    state.src = resolveLabels(state.src, langOf(file), file);
  });
}
