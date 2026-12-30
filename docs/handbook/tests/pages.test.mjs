import assert from "node:assert/strict";
import { test } from "node:test";
import { LANGS, pages, read } from "./pages.mjs";

// Nicht veröffentlichte oder nur geplante Funktionen und private Angaben.
const FORBIDDEN = /winlink|agwpe|flexnet|192\.168\.|office@/i;
// Beispielrufzeichen nur aus dem nicht vergebenen Block OE0.
const FOREIGN_CALL = /\b(?!OE0(?:AAA|BBB|XBB)\b|OE2WAO\b|G3RUH\b|EA5HVK\b)[A-Z]{1,2}\d[A-Z]{2,3}\b/;

test("jede Seite gibt es in allen Sprachen", () => {
  for (const lang of LANGS) assert.deepEqual(pages(lang), pages("de"), lang);
});

for (const lang of LANGS)
  for (const p of pages(lang))
    test(`${lang}/${p}: nichts Unveröffentlichtes, keine fremden Rufzeichen`, () => {
      assert.doesNotMatch(read(lang, p), FORBIDDEN);
      assert.doesNotMatch(read(lang, p), FOREIGN_CALL);
    });

const keysIn = (lang, p) => [...read(lang, p).matchAll(/\[\[([a-z]\w*)\]\]/g)].map((m) => m[1]).sort();
const anchorsIn = (lang, p) => [...read(lang, p).matchAll(/\{#([\w-]+)\}/g)].map((m) => m[1]);

for (const p of pages("de"))
  test(`${p}: gleiche Bezeichnungen und Sprungziele in allen Sprachen`, () => {
    for (const lang of LANGS) {
      assert.ok(pages(lang).includes(p), `${lang}/${p} fehlt`);
      assert.deepEqual(keysIn(lang, p), keysIn("de", p), lang);
      assert.deepEqual(anchorsIn(lang, p), anchorsIn("de", p), lang);
    }
  });
