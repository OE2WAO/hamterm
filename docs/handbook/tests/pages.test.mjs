import assert from "node:assert/strict";
import { test } from "node:test";
import { pages, read } from "./pages.mjs";

const LANGS = ["de", "en"];
// Nicht veröffentlichte oder nur geplante Funktionen und private Angaben.
const FORBIDDEN = /winlink|ardop|\bvara\b|agwpe|flexnet|192\.168\.|office@/i;
// Beispielrufzeichen nur aus dem nicht vergebenen Block OE0.
const FOREIGN_CALL = /\b(?!OE0(?:AAA|BBB|XBB)\b|OE2WAO\b|G3RUH\b)[A-Z]{1,2}\d[A-Z]{2,3}\b/;

test("jede Seite gibt es in allen Sprachen", () => {
  assert.deepEqual(pages("en"), pages("de"));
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
  test(`${p}: gleiche Bezeichnungen und Sprungziele in beiden Sprachen`, () => {
    assert.ok(pages("en").includes(p), `en/${p} fehlt`);
    assert.deepEqual(keysIn("en", p), keysIn("de", p));
    assert.deepEqual(anchorsIn("en", p), anchorsIn("de", p));
  });
