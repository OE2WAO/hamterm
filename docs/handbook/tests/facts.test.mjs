// Angaben, die schon einmal nicht zum Programm passten.
import assert from "node:assert/strict";
import { test } from "node:test";
import { LANGS, read } from "./pages.mjs";

const section = (text, from) => text.split(from)[1].split(/\n## /)[0];
const row = (text, start) => text.split("\n").find((l) => l.startsWith(start));

for (const lang of LANGS) {
  test(`${lang}: AXUDP nur mit IPv4 (axudp.rs bindet 0.0.0.0)`, () => {
    assert.doesNotMatch(row(read(lang, "ports/axudp.md"), "| [[po_host]]"), /IPv6/);
    assert.match(read(lang, "ports/troubleshooting.md"), /IPv4/);
  });
  test(`${lang}: Sender bleibt an – auch CI-V, Funkgerät ausschalten zuerst`, () => {
    const s = section(read(lang, "ports/troubleshooting.md"), "{#stuck-ptt}");
    assert.match(s, /CI-V/);
    assert.doesNotMatch(s.match(/^1\. .*$/m)[0], /USB/);
  });
  test(`${lang}: Leitungen serieller KISS-Ports können den Sender einschalten`, () => {
    assert.match(read(lang, "ports/ptt.md"), /\[\[po_kind_kiss_serial\]\]/);
  });
  test(`${lang}: Stand der Erprobung steht bei Kenwood und KISS seriell`, () => {
    for (const p of ["ports/kenwood.md", "ports/kiss-serial.md"]) assert.match(read(lang, p), /::: info (Stand der Erprobung|Test status|Stato delle prove)/, p);
  });
}

for (const lang of LANGS)
  test(`${lang}: Seite „Lizenz und Haftung“ nennt GPL, Abschnitte 15 bis 17 und Notruf`, () => {
    const s = read(lang, "help/license.md");
    assert.match(s, /GNU General Public License/);
    assert.match(s, /15 (bis|to|a) 17/);
    assert.match(s, /\[\[ab_gpl_show\]\]/);
    assert.match(s, /Notruf|emergency call|chiamat[ae] di emergenza/);
  });

for (const lang of LANGS)
  test(`${lang}: Seite „Für den Notfall“ verweist auf den Notruf und nennt nur Verfahren, die fortsetzen`, () => {
    const s = read(lang, "start/emergency.md");
    assert.match(s, /::: danger (Kein Ersatz für den Notruf|No substitute for an emergency call|Non sostituisce la chiamata di emergenza)/);
    assert.match(s, /112/);
    assert.match(s, /!TESTALARM!/);
    assert.doesNotMatch(s, /AutoBIN/);
  });

for (const lang of LANGS)
  test(`${lang}: Seite zur Code-Signatur verspricht keine Signatur, nennt Prüfsumme und Datenschutz`, () => {
    const s = read(lang, "help/code-signing.md");
    assert.doesNotMatch(s + read(lang, "start/installation.md"), /signpath/i);
    assert.match(s, /Get-FileHash/);
    assert.match(s, /\{#verify\}/);
    assert.match(s, /\{#privacy\}/);
    assert.match(s, /installation#uninstall/);
  });
