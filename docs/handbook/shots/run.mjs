// Nimmt die Bilder des Handbuchs je Sprache aus der echten Oberfläche auf (npm run shots [-- name …]).
// Voraussetzungen: `npm --prefix ../../ui ci` und installiertes Chrome.
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { LANGS } from "../tests/pages.mjs";
import { installBridge } from "./bridge.js";
import { commands } from "./fixtures.mjs";
import { SHOTS } from "./shots.mjs";
import { tile } from "./tiles.mjs";

const HERE = fileURLToPath(new URL(".", import.meta.url));
const UI = join(HERE, "../../../ui");
const URL_UI = "http://localhost:5199";
const only = process.argv.slice(2);

const server = spawn(process.execPath, ["node_modules/vite/bin/vite.js", "--port", "5199", "--strictPort"], { cwd: UI, stdio: "ignore" });
const failed = [];
let browser;
try {
  for (let i = 0; ; i++) {
    if (server.exitCode !== null) throw new Error("Vite der Oberfläche startet nicht (Port 5199 belegt oder npm ci in ui/ fehlt)");
    try {
      await fetch(URL_UI);
      break;
    } catch (e) {
      if (i > 60) throw e;
      await new Promise((r) => setTimeout(r, 250));
    }
  }
  browser = await chromium.launch({ channel: "chrome" });
  // Sprachen gleichzeitig, Bilder je Sprache nacheinander.
  const record = async (lang) => {
    mkdirSync(join(HERE, `../public/shots/${lang}`), { recursive: true });
    for (const shot of SHOTS.filter((s) => !only.length || only.includes(s.name))) {
      const page = await browser.newPage({ viewport: { width: 1280, height: shot.height ?? 800 } });
      page.setDefaultTimeout(8000);
      try {
        // Karte: erfundene Kacheln statt fremder Kartendaten (Adresse je nach System, siehe `tileUrl`).
        await page.route(/^http:\/\/hamtile\.localhost\//, (r) => {
          const [z, x, y] = r.request().url().split("/").slice(-3).map(Number);
          return r.fulfill({ contentType: "image/png", body: tile(z, x, y) });
        });
        const data = { ...commands(lang, shot.ports, shot.dock), ...shot.commands };
        shot.adjust?.(data, lang);
        await page.addInitScript(installBridge, data);
        await page.goto(URL_UI);
        await page.waitForSelector("nav.rail");
        await shot.setup(page, lang);
        await page.evaluate(() => document.fonts.ready);
        await page.evaluate(() => document.activeElement?.blur());
        const unknown = await page.evaluate(() => [...new Set(window.__shots.unknown)]);
        if (unknown.length) throw new Error(`ohne Beispieldaten: ${unknown.join(", ")}`);
        const foreign = await page.evaluate(() => {
          const fields = [...document.querySelectorAll("input,textarea")].map((f) => f.value || f.placeholder);
          const text = [document.body.innerText, ...fields].join("\n");
          return [...new Set(text.match(/\b(?!OE0(?:AAA|BBB|XBB)\b|OE2WAO\b|G3RUH\b|EA5HVK\b)[A-Z]{1,2}\d[A-Z]{2,3}\b/g) ?? [])];
        });
        if (foreign.length) throw new Error(`fremde Rufzeichen im Bild: ${foreign.join(", ")}`);
        const path = join(HERE, `../public/shots/${lang}/${shot.name}.png`);
        if (shot.clip) await page.locator(shot.clip).first().screenshot({ path });
        else await page.screenshot({ path, clip: shot.region });
        console.log(`${lang}/${shot.name}`);
      } catch (e) {
        failed.push(`${lang}/${shot.name}: ${String(e.message).split("\n")[0]}`);
      } finally {
        await page.close();
      }
    }
  };
  await Promise.all(LANGS.map(record));
} finally {
  await browser?.close();
  server.kill();
}
if (failed.length) {
  console.error(failed.join("\n"));
  process.exitCode = 1;
}
