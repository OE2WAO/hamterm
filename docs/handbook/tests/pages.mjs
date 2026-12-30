// Zugriff der Prüfungen auf die Handbuchseiten.
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

export const ROOT = fileURLToPath(new URL("..", import.meta.url));

/** Sprachen des Handbuchs; Deutsch ist das Original. */
export const LANGS = ["de", "en", "it"];

/** Alle Seiten einer Sprache, relativ zum Sprachordner, sortiert. */
export function pages(lang) {
  return readdirSync(join(ROOT, lang), { recursive: true })
    .map((p) => String(p).replaceAll("\\", "/"))
    .filter((p) => p.endsWith(".md"))
    .sort();
}

export const read = (lang, page) => readFileSync(join(ROOT, lang, page), "utf8");
