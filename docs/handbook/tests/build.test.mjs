// Prüft die gebaute Website (npm test baut zuerst).
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { ROOT } from "./pages.mjs";

const DIST = join(ROOT, ".vitepress/dist");
const files = readdirSync(DIST, { recursive: true })
  .map((p) => String(p).replaceAll("\\", "/"))
  .filter((p) => /\.(html|js)$/.test(p));

test("keine rohen Schlüssel in Seiten und Suchindex", () => {
  assert.ok(files.some((f) => f.includes("localSearchIndex")), "Suchindex fehlt");
  const roh = files.filter((f) => /\[\[[a-z]\w+\]\]/.test(readFileSync(join(DIST, f), "utf8")));
  assert.deepEqual(roh, []);
});

test("Verweise liegen unter /hamterm/ und nichts kommt von fremden Servern", () => {
  for (const f of files.filter((p) => p.endsWith(".html"))) {
    const html = readFileSync(join(DIST, f), "utf8");
    for (const [, url] of html.matchAll(/<(?:script|img|link)\b[^>]*?\s(?:src|href)="([^"]+)"/g))
      assert.match(url, /^(\/hamterm\/|data:)/, `${f}: ${url}`);
  }
});
