import { beforeEach, describe, expect, it } from "vitest";
import { get } from "svelte/store";
import type { AprsMsgRow } from "./api";
import { aprsMessages, NET_PORT } from "./aprs";
import { bulletinAddress, bulletinSections, bulletinUnread, markBulletinsReadLocal, type BulletinSection } from "./aprsBulletins";

const H = 3_600_000;
const NOW = 100 * 24 * H;
const own = { lat: 47.8, lon: 13.04 };
const near = { lat: 47.9, lon: 13.1 };
const far = { lat: 41.0, lon: 13.1 };
const pos: Record<string, { lat: number; lon: number }> = { OE0AAA: near, OE0BBB: far };

let id = 0;
const bln = (peer: string, text: string, over: Partial<AprsMsgRow> = {}): AprsMsgRow => ({
  id: ++id, own_call: "OE2WAO", peer, outgoing: false, text, number: null, state: null, tries: 0,
  created_ms: NOW - H, last_tx_ms: null, done_ms: null, port: NET_PORT, read: false, bulletin: true, ...over,
});
const build = (rows: AprsMsgRow[], o: { all?: boolean; own?: typeof own | null } = {}) =>
  bulletinSections(rows, { ownCall: "OE2WAO-9", own: o.own === undefined ? own : o.own, all: !!o.all, now: NOW, pos: (c) => pos[c] ?? null });
/** Abschnitte kurz: `id: Absender[Zeile=Text]`. */
const kurz = (s: BulletinSection[]) =>
  s.map((x) => `${x.id}: ${x.cards.map((c) => `${c.from}[${c.lines.map((l) => `${l.label}=${l.row.text}`).join("|")}]`).join(" ")}`);

describe("bulletinAddress", () => {
  it("ordnet nach dem APRS-Standard, verträgt Abweichungen aus der Praxis", () => {
    const k = (a: string) => {
      const x = bulletinAddress(a);
      return `${x.kind} ${x.group}/${x.label}`;
    };
    expect(["BLN3", "BLNQ", "BLNa", "BLN"].map(k)).toEqual(["general /3", "announce /Q", "announce /a", "general /"]);
    expect(["BLN4WX", "BLN1WXZL", "BLNWX3", "BLN1ALERT", "BLN0MOWA0", "NWS-WARN"].map(k)).toEqual([
      "warning WX/4", "warning WX/ZL", "warning WX/3", "warning ALERT/1", "warning MOWA0/0", "warning NWS/WARN",
    ]);
    expect(["BLN1EQ", "BLNALUX", "BLN\u00199EQ", "BLN-2137"].map(k)).toEqual(["group EQ/1", "group ALUX/", "group EQ/9", "group -2137/"]);
  });
});

describe("bulletinSections", () => {
  beforeEach(() => (id = 0));

  it("Reihenfolge der Abschnitte, Zeilen nach Kennung, eine Karte je Absender", () => {
    const s = build([
      bln("BLN1EQ/OE0AAA", "Beben"),
      bln("BLNA/OE0AAA", "Fieldday"),
      bln("BLN2/OE0AAA", "zwei"),
      bln("BLN1/OE0AAA", "eins"),
      bln("BLN1WXZL/OE0AAA", "Sturm"),
      bln("BLN1WXB/OE0AAA", "Frost"),
    ]);
    expect(kurz(s)).toEqual([
      "warning: OE0AAA[B=Frost|ZL=Sturm]",
      "general: OE0AAA[1=eins|2=zwei]",
      "announce: OE0AAA[A=Fieldday]",
      "group-EQ: OE0AAA[1=Beben]",
    ]);
  });

  it("gleiche Kennung und Absender: neue Zeile ersetzt, frühere bleiben abrufbar; zuletzt gehört zählt", () => {
    const alt = bln("BLN1/OE0AAA", "19 Uhr", { created_ms: NOW - 3 * H });
    const neu = bln("BLN1/OE0AAA", "20 Uhr", { created_ms: NOW - 2 * H });
    const line = (r: AprsMsgRow[]) => build(r)[0]!.cards[0]!.lines[0]!;
    expect(line([alt, neu]).row.text).toBe("20 Uhr");
    expect(line([alt, neu]).earlier.map((r) => r.text)).toEqual(["19 Uhr"]);
    // Der frühere Text kommt wieder: er gilt.
    expect(line([{ ...alt, done_ms: NOW - H }, neu]).row.text).toBe("19 Uhr");
    // Anderer Absender ersetzt nichts.
    expect(kurz(build([neu, bln("BLN1/OE0BBB", "fern")], { all: true }))).toEqual(["general: OE0AAA[1=20 Uhr] OE0BBB[1=fern]"]);
  });

  it("Umkreis: fern und ohne Position ausgeblendet, Warnungen ohne Position und Funk immer da", () => {
    const rows = [
      bln("BLN1/OE0AAA", "nah"),
      bln("BLN1/OE0BBB", "fern"),
      bln("BLN1/OE0CCC", "unbekannt"),
      bln("BLN1/OE0DDD", "über Funk", { port: 2 }),
      bln("BLN1WX/OE0BBB", "ferne Warnung"),
      bln("BLN1WX/OE0CCC", "Warnung ohne Ort"),
    ];
    expect(kurz(build(rows))).toEqual(["warning: OE0CCC[1=Warnung ohne Ort]", "general: OE0AAA[1=nah] OE0DDD[1=über Funk]"]);
    expect(build(rows, { all: true }).flatMap((s) => s.cards).length).toBe(6);
    // Ohne eigene Position lässt sich nichts eingrenzen: alles zeigen.
    expect(build(rows, { own: null }).flatMap((s) => s.cards).length).toBe(6);
  });

  it("nicht mehr gehört: Eiliges nach einem Tag, Ankündigungen nach einer Woche, am Ende", () => {
    const s = build([
      bln("BLN1/OE0AAA", "alt", { created_ms: NOW - 26 * H }),
      bln("BLN2/OE0AAA", "wiederholt", { created_ms: NOW - 90 * H, done_ms: NOW - H }),
      bln("BLNA/OE0AAA", "läuft", { created_ms: NOW - 6 * 24 * H }),
      bln("BLNB/OE0AAA", "vorbei", { created_ms: NOW - 8 * 24 * H }),
    ]);
    expect(kurz(s)).toEqual(["general: OE0AAA[2=wiederholt]", "announce: OE0AAA[A=läuft]", "old: OE0AAA[1=alt|B=vorbei]"]);
  });

  it("ungelesen zählt Aktuelles im Umkreis, nicht Altes, Fernes oder Ersetztes", () => {
    const rows = [
      bln("BLN1/OE0AAA", "ersetzt", { created_ms: NOW - 3 * H }),
      bln("BLN1/OE0AAA", "neu"),
      bln("BLN2/OE0AAA", "gelesen", { read: true }),
      bln("BLN3/OE0AAA", "alt", { created_ms: NOW - 30 * H }),
      bln("BLN1/OE0BBB", "fern"),
      bln("BLN1WX/OE0AAA", "Sturm"),
    ];
    expect(bulletinUnread(build(rows))).toEqual({ n: 2, warning: true });
    expect(bulletinUnread(build([rows[1]!]))).toEqual({ n: 1, warning: false });
  });

  it("nur Bulletins des eigenen Rufzeichens, Nachrichten nie", () => {
    expect(build([bln("BLN1/OE0AAA", "x", { own_call: "OE0ZZZ" }), bln("OE0AAA", "y", { bulletin: false })])).toEqual([]);
  });

  it("markBulletinsReadLocal: nur Bulletins bis zur Kennung", () => {
    aprsMessages.set([bln("BLN1/OE0AAA", "a"), bln("OE0AAA", "b", { bulletin: false }), bln("BLN2/OE0AAA", "c")]);
    markBulletinsReadLocal(2);
    expect(get(aprsMessages).map((m) => m.read)).toEqual([true, false, false]);
  });
});
