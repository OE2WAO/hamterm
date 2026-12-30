import assert from "node:assert/strict";
import { test } from "node:test";
import { langOf, resolveLabels } from "../.vitepress/labels.mjs";

test("Schlüssel werden durch die Bezeichnung der Sprache ersetzt", () => {
  assert.equal(resolveLabels("**[[po_name]]**", "de", "a.md"), "**Name**");
  assert.equal(resolveLabels("[[set_ports]]", "de", "a.md"), "Ports & Anbindung");
  assert.notEqual(resolveLabels("[[set_ports]]", "en", "a.md"), "Ports & Anbindung");
});

test("unbekannter Schlüssel bricht mit Datei und Schlüssel ab", () => {
  assert.throws(() => resolveLabels("[[gibt_es_nicht]]", "en", "en/x.md"), /en\/x\.md.*gibt_es_nicht/);
});

test("Sprache kommt aus dem ersten Pfadteil", () => {
  assert.equal(langOf("de/ports/axudp.md"), "de");
  assert.equal(langOf("en/index.md"), "en");
  assert.equal(langOf("it/index.md"), "it");
  assert.equal(langOf("index.md"), "en");
});
