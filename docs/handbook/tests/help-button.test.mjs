// Der Hilfe-Knopf in hamterm öffnet Seiten des Handbuchs: Jedes Ziel muss es geben.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { pages, read, ROOT } from "./pages.mjs";

const table = JSON.parse(readFileSync(join(ROOT, "../../ui/src/lib/helpPages.json"), "utf8"));
const targets = [...new Set(Object.values(table).flatMap((v) => (typeof v === "string" ? [v] : Object.values(v))))];

for (const lang of ["de", "en"])
  for (const target of targets)
    test(`Hilfe-Knopf: ${lang}/${target}`, () => {
      const [path, anchor] = target.split("#");
      const page = path.endsWith("/") ? `${path}index.md` : `${path}.md`;
      assert.ok(pages(lang).includes(page), `${lang}/${page} fehlt`);
      if (anchor) assert.ok(read(lang, page).includes(`{#${anchor}}`), `Sprungziel ${anchor} fehlt`);
    });
