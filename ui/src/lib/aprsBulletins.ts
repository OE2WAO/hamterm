// Bulletins im Bereich APRS: Adresse deuten, nach Art und Absender ordnen, Aktuelles von Altem
// trennen. Regeln nach der APRS-Referenz, Kapitel 14: gleiche Kennung desselben Absenders ersetzt
// die Zeile, geordnet nach Absender und Kennung.
import { writable } from "svelte/store";
import type { AprsMsgRow } from "./api";
import { aprsMessages, distanceKm, NET_PORT, type Position } from "./aprs";
import { baseCall } from "./ownCalls";

/** `warning` = Gruppe für Warnungen, `general` = BLN0–9, `announce` = BLNA–Z, `group` = übrige Gruppen. */
export type BulletinKind = "warning" | "general" | "announce" | "group";

export interface BulletinAddress {
  kind: BulletinKind;
  /** Name der Gruppe, sonst leer. */
  group: string;
  /** Kennung der Zeile (Ziffer, Buchstabe oder Gebiet einer Warnung). */
  label: string;
}

/** Umkreis der Vorauswahl. */
export const BULLETIN_NEAR_KM = 200;
/** So lange nach dem letzten Hören gilt eine Zeile als aktuell. */
const FRESH_MS = 24 * 3_600_000;
const FRESH_ANNOUNCE_MS = 7 * FRESH_MS;

/** Gruppen, deren Bulletins als Warnung oben stehen. `WX` trägt oft das Gebiet dahinter (`WXZL`). */
const WARN_GROUP = /^(?:ALERT|WARN|MOWA|EMER|KAT|SOS)/;

/** Alle Bulletins zeigen statt nur den Umkreis (diese Sitzung). */
export const aprsBulletinsAll = writable(false);

/** Adresse eines Bulletins (`BLN1`, `BLNA`, `BLN4WX`, `NWS-WARN` …) deuten. */
export function bulletinAddress(addr: string): BulletinAddress {
  if (addr.startsWith("NWS-")) return { kind: "warning", group: "NWS", label: addr.slice(4) };
  // Gestörte Zeichen kommen über NET wirklich vor.
  const id = addr.replace(/^BLN/, "").replace(/[\u0000-\u001f\u007f]/g, "").trim();
  if (id.length <= 1) return { kind: /^[a-z]$/i.test(id) ? "announce" : "general", group: "", label: id };
  const [, digit = "", rest = ""] = /^(\d?)(.*)$/.exec(id) ?? [];
  const name = rest.toUpperCase();
  if (name.startsWith("WX")) return { kind: "warning", group: "WX", label: rest.slice(2) || digit };
  return { kind: WARN_GROUP.test(name) ? "warning" : "group", group: name, label: digit };
}

export interface BulletinLine {
  /** Adresse und Absender, eindeutig (`BLN1/OE5XYZ`). */
  key: string;
  label: string;
  /** Geltender Text. */
  row: AprsMsgRow;
  heard: number;
  /** Ersetzte Texte, neueste zuerst. */
  earlier: AprsMsgRow[];
}

export interface BulletinCard {
  key: string;
  from: string;
  /** Entfernung zur eigenen Position, `null` ohne Position. */
  km: number | null;
  groups: string[];
  heard: number;
  lines: BulletinLine[];
}

export interface BulletinSection {
  id: string;
  kind: BulletinKind | "old";
  group: string;
  cards: BulletinCard[];
  unread: number;
}

export interface BulletinOptions {
  ownCall: string;
  own: Position | null;
  /** Auch Absender außerhalb des Umkreises. */
  all: boolean;
  now: number;
  pos: (call: string) => Position | null;
}

const heardMs = (r: AprsMsgRow): number => r.done_ms ?? r.created_ms;
const RANK = { warning: 0, general: 1, announce: 2, group: 3, old: 4 } as const;

export function bulletinSections(rows: AprsMsgRow[], o: BulletinOptions): BulletinSection[] {
  const base = baseCall(o.ownCall);
  const byLine = new Map<string, AprsMsgRow[]>();
  for (const r of rows) {
    if (!r.bulletin || (base && baseCall(r.own_call) !== base)) continue;
    const l = byLine.get(r.peer);
    if (l) l.push(r);
    else byLine.set(r.peer, [r]);
  }
  const sections = new Map<string, BulletinSection>();
  const cards = new Map<string, BulletinCard>();
  const kmOf = new Map<string, number | null>();
  for (const [key, l] of byLine) {
    const i = key.indexOf("/");
    const from = i < 0 ? "" : key.slice(i + 1);
    const a = bulletinAddress(i < 0 ? key : key.slice(0, i));
    let km = kmOf.get(from);
    if (km === undefined) {
      const p = o.own ? o.pos(from) : null;
      km = p && o.own ? distanceKm(o.own, p) : null;
      kmOf.set(from, km);
    }
    const near = !o.own || l.some((r) => r.port !== NET_PORT) || (km === null ? a.kind === "warning" : km <= BULLETIN_NEAR_KM);
    if (!o.all && !near) continue;
    l.sort((x, y) => heardMs(y) - heardMs(x) || y.id - x.id);
    const row = l[0]!;
    const heard = heardMs(row);
    const old = o.now - heard > (a.kind === "announce" ? FRESH_ANNOUNCE_MS : FRESH_MS);
    const kind = old ? "old" : a.kind;
    const id = kind === "group" ? `group-${a.group}` : kind;
    let s = sections.get(id);
    if (!s) sections.set(id, (s = { id, kind, group: kind === "group" ? a.group : "", cards: [], unread: 0 }));
    let c = cards.get(`${id}/${from}`);
    if (!c) {
      cards.set(`${id}/${from}`, (c = { key: `${id}/${from}`, from, km, groups: [], heard: 0, lines: [] }));
      s.cards.push(c);
    }
    if (a.group && !c.groups.includes(a.group)) c.groups.push(a.group);
    c.heard = Math.max(c.heard, heard);
    c.lines.push({ key, label: a.label, row, heard, earlier: l.slice(1) });
    if (!old && !row.read) s.unread += 1;
  }
  for (const c of cards.values()) c.lines.sort((x, y) => x.label.localeCompare(y.label, undefined, { numeric: true }) || x.key.localeCompare(y.key));
  // Feste Reihenfolge (nah zuerst, dann Rufzeichen): Karten springen beim Mitlesen nicht.
  for (const s of sections.values()) s.cards.sort((x, y) => (x.km ?? Infinity) - (y.km ?? Infinity) || x.from.localeCompare(y.from));
  return [...sections.values()].sort((x, y) => RANK[x.kind] - RANK[y.kind] || x.group.localeCompare(y.group));
}

/** Ungelesene aktuelle Zeilen, und ob eine Warnung dabei ist. */
export function bulletinUnread(s: BulletinSection[]): { n: number; warning: boolean } {
  return { n: s.reduce((n, x) => n + x.unread, 0), warning: s.some((x) => x.kind === "warning" && x.unread > 0) };
}

/** Bulletins bis einschließlich `upTo` als gelesen führen (nach `aprs_bulletins_read`). */
export function markBulletinsReadLocal(upTo: number): void {
  aprsMessages.update((l) => l.map((m) => (m.bulletin && !m.read && m.id <= upTo ? { ...m, read: true } : m)));
}
