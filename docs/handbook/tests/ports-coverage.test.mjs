// Das Kapitel „Ports & Anbindung“ ist der Grundstock der Einrichtung: Jeder Text des
// Port-Formulars (po_…) kommt darin vor, auch jede Fehlermeldung.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { pages, read } from "./pages.mjs";

const EXCLUDED = [
  /^po_later/, // geplant, wird nicht beschrieben
  /^po_em_|ext_modem/, // noch in keinem Release
  /_ph$/, // Platzhalter in leeren Feldern
  /^po_tag_|^po_target/, // Kurztexte der Portliste, im Bild zu sehen
  /^po_desc$|^po_none$/, // Einleitung und leere Liste
  /^po_(sc_)?(device_)?choose$|^po_sc_missing$/, // Einträge „– auswählen –“ und „(nicht gefunden)“
];
const labels = JSON.parse(readFileSync(new URL("../../../ui/src/lib/i18n/de.json", import.meta.url), "utf8"));
const wanted = Object.keys(labels).filter((k) => k.startsWith("po_") && !EXCLUDED.some((r) => r.test(k)));

for (const lang of ["de", "en"])
  test(`${lang}: Port-Formular vollständig beschrieben`, () => {
    const text = pages(lang)
      .filter((p) => p.startsWith("ports/"))
      .map((p) => read(lang, p))
      .join("\n");
    assert.deepEqual(wanted.filter((k) => !text.includes(`[[${k}]]`)), []);
  });
