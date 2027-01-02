// APRS in der Oberfläche: Stationen, Nachrichten und Bake aus den Engine-Ereignissen,
// dazu Sortieren, Filtern, Entfernung/Richtung und Kachelbereich für die Karte.
import { derived, get, writable, type Readable } from "svelte/store";
import { SYMBOL_NAMES } from "./aprsSymbolNames";
import { baseCall } from "./ownCalls";
import { locatorCenter } from "./locator";
import {
  aprsBeaconStatus as fetchBeacon,
  aprsMessages as fetchMessages,
  aprsRoutes as fetchRoutes,
  aprsStations as fetchStations,
  type AprsBeaconStatus,
  type AprsRoute,
  type AprsNetStatus,
  type AprsMsgRow,
  type AprsPosition,
  type AprsSettings,
  type MapDef,
  type MapLook,
  type AprsStation,
  type AprsSymbol,
  type Settings,
} from "./api";
import { loadOwnBulletins } from "./aprsOwnBulletins";
import { loadOwnObjects } from "./aprsObjects";

export type Position = AprsPosition;
export type SortKey = "dist" | "time" | "call";
/** Weg-Filter der Stationsliste. */
export type WayFilter = "all" | "rf" | "net";

/** Port-Kennung für NET (APRS-IS) in `AprsMsgRow.port`; entspricht `NET_PORT` in der Engine. */
export const NET_PORT = 4294967295;

/** Gehörte Stationen, Objekte und Items je Schlüssel. */
export const aprsStations = writable<Map<string, AprsStation>>(new Map());
/** Gewählte Station (Detail, hervorgehobene Spur). */
export const aprsSelected = writable<string | null>(null);
/**
 * Gewählter Spurpunkt (Station und Zeit). Wird er von außen gesetzt, wählt die Karte die
 * Station und zentriert auf den Punkt.
 *
 * Immer ein neues Objekt setzen: die Karte erkennt eine neue Auswahl an der Identität, ein
 * erneut gesetztes altes Objekt zentriert nicht.
 */
export const aprsTrackPick = writable<{ key: string; ms: number } | null>(null);
/** Zuletzt von der Karte verarbeitete Auswahl; ein anderes Objekt kam von außen. */
export const trackPickSeen: { pick: object | null } = { pick: null };
/** Seitenleiste in APRS offen (zugeklappt: nur Karte, weniger Rechenlast). */
export const aprsSideOpen = writable(true);
/** Hinweisfenster und Ton für neue APRS-Nachrichten stumm (wie der Glocken-Knopf im TERMINAL, bis zum Programmende). */
export const aprsMuted = writable(false);
/** Darstellung der Nachrichten in dieser Sitzung (`null` = wie im TERMINAL eingestellt). */
export const aprsMsgStyle = writable<"messenger" | "simple" | null>(null);
/** Nachrichten des eigenen APRS-Rufzeichens (alle SSIDs). */
export const aprsMessages = writable<AprsMsgRow[]>([]);
/** Geöffnetes Gespräch (Gegenstelle); `null` = Liste der Gespräche. */
export const aprsPeer = writable<string | null>(null);
export const aprsBeacon = writable<AprsBeaconStatus>({ state: "off" });

/** Server ohne Port (`host:14580` → `host`) für die Anzeige. */
const netHost = (addr: string | null): string => (addr ?? "").replace(/:\d+$/, "");

/** Statuszeile der NET-Verbindung; `tr` übersetzt einen Schlüssel, `fmt` setzt Werte ein. */
export function netStatusText(s: AprsNetStatus, tr: (key: string) => string, fmt: (tpl: string, v: Record<string, string>) => string): string {
  const host = netHost(s.addr);
  switch (s.state) {
    case "off":
      return tr("aps_net_off");
    case "missing":
      return fmt(tr("aps_net_missing"), { what: s.missing.map((m) => tr(`aps_net_miss_${m}`)).join(", ") });
    case "connecting":
      return fmt(tr("aps_net_connecting"), { host });
    case "connected":
      return fmt(tr(s.verified ? "aps_net_connected" : "aps_net_rx_only"), { host });
    case "waiting": {
      const sec = Math.max(1, Math.ceil((s.retry_ms ?? 0) / 1000));
      const time = sec < 90 ? fmt(tr("aps_net_secs"), { n: String(sec) }) : fmt(tr("aps_net_mins"), { n: String(Math.ceil(sec / 60)) });
      return fmt(tr("aps_net_waiting"), { time });
    }
  }
}

/** Steht der Absender auf der Ignorierliste? Ohne SSID gilt ein Eintrag für alle SSIDs, `-0` heißt
 *  ohne SSID. Dieselbe Regel wie `AprsSettings::ignores` im Backend. */
export function isIgnored(ignored: readonly string[], call: string): boolean {
  const c = call.toUpperCase();
  const [base, ssid = "0"] = c.split("-", 2);
  return ignored.some((e) => {
    const u = e.toUpperCase();
    return u.includes("-") ? u === `${base}-${ssid}` : u === base;
  });
}

/** Eingabe für die Ignorierliste (mehrere durch Komma oder Leerzeichen); `bad` = erster ungültiger Eintrag. */
export function parseIgnored(text: string): { calls: string[]; bad: string } {
  const calls = text.toUpperCase().split(/[\s,;]+/).filter(Boolean);
  return { calls, bad: calls.find((c) => c.length > 9 || !/^[A-Z0-9]+(-[A-Z0-9]+)?$/.test(c)) ?? "" };
}

/** Absender bzw. Gegenstelle einer Zeile; Bulletins stehen unter `BLN1/ABSENDER`. */
const senderOf = (m: AprsMsgRow): string => (m.bulletin ? m.peer.slice(m.peer.lastIndexOf("/") + 1) : m.peer);

/** Ignorierliste aus den Einstellungen (`stores.ts` führt sie nach). */
export const aprsIgnored = writable<readonly string[]>([]);

/** Nachrichten und Bulletins ohne die ignorierter Absender: das, was angezeigt wird. Gelöscht wird
 *  nichts; ohne den Eintrag sind sie wieder da. */
export const aprsShownMessages: Readable<AprsMsgRow[]> = derived([aprsMessages, aprsIgnored], ([l, ignored]) =>
  ignored.length ? l.filter((m) => !isIgnored(ignored, senderOf(m))) : l,
);

/** Ungelesene eingehende Nachrichten (Bulletins zählen nicht). */
export const aprsUnread: Readable<number> = derived(
  aprsShownMessages,
  (l) => l.filter((m) => !m.outgoing && !m.read && !m.bulletin).length,
);

/** Letzter Kartenausschnitt dieser Sitzung (nur im Speicher). */
export const mapView: { center: Position | null; zoom: number } = { center: null, zoom: 9 };

/** Ereignis `AprsStations`: neue oder geänderte Stationen übernehmen, entfernte löschen. */
export function applyStations(ev: { stations: AprsStation[]; removed: string[] }): void {
  aprsStations.update((alt) => {
    const m = new Map(alt);
    for (const s of ev.stations) m.set(s.key, s);
    for (const k of ev.removed) m.delete(k);
    return m;
  });
  if (ev.removed.length) aprsSelected.update((k) => (k !== null && ev.removed.includes(k) ? null : k));
}

/** Ereignis `AprsMessage`: Zeile anhand der Kennung ersetzen oder anhängen. */
export function applyMessage(msg: AprsMsgRow): void {
  aprsMessages.update((l) => {
    const i = l.findIndex((m) => m.id === msg.id);
    if (i < 0) return [...l, msg];
    const n = l.slice();
    n[i] = msg;
    return n;
  });
}

/** Eingehende Nachrichten eines Gesprächs als gelesen führen (nach `aprs_mark_read`). */
export function markReadLocal(ownCall: string, peer: string): void {
  aprsMessages.update((l) =>
    l.some((m) => m.own_call === ownCall && m.peer === peer && !m.outgoing && !m.read)
      ? l.map((m) => (m.own_call === ownCall && m.peer === peer && !m.outgoing ? { ...m, read: true } : m))
      : l,
  );
}

/** Gespräch entfernen (nach `aprs_delete_peer` bzw. Ereignis `AprsPeerDeleted`); gehört es zum
 *  Rufzeichen der Umschalter, gilt danach wieder Automatik (wie in der Engine). */
export function removeConversation(ownCall: string, peer: string): void {
  aprsMessages.update((l) => l.filter((m) => !(m.own_call === ownCall && m.peer === peer)));
  const key = peer.toUpperCase();
  aprsRouteMap.update((r) => {
    if (r.call !== ownCall || !(key in r.routes)) return r;
    const routes = { ...r.routes };
    delete routes[key];
    return { call: r.call, routes };
  });
}

/** Umschalter je Gespräch des eigenen APRS-Rufzeichens `call` (Gegenstelle groß geschrieben);
 *  fehlt ein Eintrag, gilt Automatik. */
export const aprsRouteMap = writable<{ call: string; routes: Record<string, AprsRoute> }>({ call: "", routes: {} });

let routesSeq = 0;

/** Umschalter neu holen; `call` = eigenes APRS-Rufzeichen, ohne Angabe das bisherige.
 *  Eine ältere, später eintreffende Antwort überschreibt keine neuere. */
export async function loadAprsRoutes(call: string = get(aprsRouteMap).call): Promise<void> {
  const seq = ++routesSeq;
  try {
    const routes = Object.fromEntries(await fetchRoutes());
    if (seq === routesSeq) aprsRouteMap.set({ call, routes });
  } catch (e) {
    console.warn("aprs_routes fehlgeschlagen", e);
  }
}

/** Hinweis am Umschalter NET; leer, wenn NET zum Senden bereit ist. `enabled`: NET in den Einstellungen eingeschaltet. */
export function netRouteHint(
  s: AprsNetStatus,
  enabled: boolean,
  tr: (key: string) => string,
  fmt: (tpl: string, v: Record<string, string>) => string,
): string {
  if (!enabled || s.state === "off") return tr("aprs_route_net_off");
  if (s.state !== "connected") return netStatusText(s, tr, fmt);
  return s.verified ? "" : tr("aprs_route_net_hint");
}

/** Nachrichten neu holen (anderes APRS-Rufzeichen). */
export async function loadAprsMessages(): Promise<void> {
  try {
    aprsMessages.set(await fetchMessages());
  } catch {
    /* bisheriger Stand bleibt; Ereignisse halten ihn aktuell */
  }
}

/** Stand beim Programmstart bzw. nach dem Einspielen holen (Ereignisse danach halten ihn aktuell). */
export async function loadAprs(): Promise<void> {
  try {
    const [st, msgs] = await Promise.all([fetchStations(), fetchMessages()]);
    applyStations({ stations: st, removed: [] });
    aprsMessages.set(msgs);
  } catch {
    /* ohne Stand bleibt die Liste leer; Ereignisse füllen sie */
  }
  await loadAprsBeacon();
  await loadOwnBulletins();
  await loadOwnObjects();
  // Umschalter: nach dem Einspielen gelten die der Sicherung.
  await loadAprsRoutes();
}

/**
 * Bakenzustand von der Engine holen: das erste Ereignis `AprsBeacon` kommt beim Start, bevor die
 * Oberfläche zuhört (sonst gälte die Bake als aus und das Nachrichtenfeld bliebe gesperrt).
 */
export async function loadAprsBeacon(): Promise<void> {
  try {
    const st = await fetchBeacon();
    if (st && typeof st === "object" && "state" in st) aprsBeacon.set(st);
  } catch {
    /* bisheriger Stand bleibt; das Ereignis hält ihn aktuell */
  }
}

/** Dauer für „seit …“: „45 s“, „12 min“, „1 h 12 min“, „2 d 3 h“. */
export function durText(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  if (h < 24) return m % 60 ? `${h} h ${m % 60} min` : `${h} h`;
  const d = Math.floor(h / 24);
  return h % 24 ? `${d} d ${h % 24} h` : `${d} d`;
}

/** Eigene Position aus OPTIONEN → APRS, sonst `null`. */
export function ownPosition(s: Settings | null): Position | null {
  const a = s?.aprs;
  if (!a || a.lat === null || a.lon === null || !Number.isFinite(a.lat) || !Number.isFinite(a.lon)) return null;
  return { lat: a.lat, lon: a.lon };
}

const rad = (d: number) => (d * Math.PI) / 180;

/** Großkreisentfernung in km. */
export function distanceKm(a: Position, b: Position): number {
  const dLat = rad(b.lat - a.lat);
  const dLon = rad(b.lon - a.lon);
  const h = Math.sin(dLat / 2) ** 2 + Math.cos(rad(a.lat)) * Math.cos(rad(b.lat)) * Math.sin(dLon / 2) ** 2;
  return 2 * 6371 * Math.asin(Math.min(1, Math.sqrt(h)));
}

/** Richtung von `a` nach `b` in Grad (0 = Nord, im Uhrzeigersinn). */
export function bearingDeg(a: Position, b: Position): number {
  const y = Math.sin(rad(b.lon - a.lon)) * Math.cos(rad(b.lat));
  const x = Math.cos(rad(a.lat)) * Math.sin(rad(b.lat)) - Math.sin(rad(a.lat)) * Math.cos(rad(b.lat)) * Math.cos(rad(b.lon - a.lon));
  return ((Math.atan2(y, x) * 180) / Math.PI + 360) % 360;
}

const COMPASS = ["N", "NO", "O", "SO", "S", "SW", "W", "NW"] as const;
export type Compass = (typeof COMPASS)[number];

/** Himmelsrichtung (deutsche Kürzel; Anzeige über `aprs_dir_<Kürzel>`). */
export function compass(deg: number): Compass {
  const d = ((deg % 360) + 360) % 360;
  return COMPASS[Math.round(d / 45) % 8] ?? "N";
}

/** Entfernung einer Station zur eigenen Position (`null` ohne eine der beiden). */
export function stationDistance(s: AprsStation, own: Position | null): number | null {
  return own && s.pos ? distanceKm(own, s.pos) : null;
}

/** Sortierte Kopie: Entfernung (nächste zuerst, ohne Position zuletzt), Zeit (neueste zuerst), Rufzeichen. */
export function sortStations(list: AprsStation[], key: SortKey, own: Position | null): AprsStation[] {
  const l = list.slice();
  if (key === "call") return l.sort((a, b) => a.name.localeCompare(b.name) || a.key.localeCompare(b.key));
  if (key === "time") return l.sort((a, b) => b.last_ms - a.last_ms || a.name.localeCompare(b.name));
  const d = new Map(l.map((s) => [s.key, stationDistance(s, own)]));
  return l.sort((a, b) => {
    const da = d.get(a.key) ?? null;
    const db = d.get(b.key) ?? null;
    if (da === null && db === null) return b.last_ms - a.last_ms;
    if (da === null) return 1;
    if (db === null) return -1;
    return da - db;
  });
}

/** Höhe einer Zeile der Stationsliste in Pixeln (fest, damit nur sichtbare Zeilen gezeichnet werden müssen). */
export const ROW_H = 46;

/**
 * Zu zeichnender Ausschnitt einer Liste mit fester Zeilenhöhe: Zeilen `start` bis vor `end`,
 * oben und unten `extra` Zeilen Rand. Zu weit geblättert (Liste kürzer geworden) = Listenende.
 */
export function listWindow(count: number, scrollTop: number, height: number, rowH: number, extra: number): { start: number; end: number } {
  const top = Math.max(0, Math.min(scrollTop, count * rowH - height));
  const first = Math.floor(top / rowH);
  // Eine Zeile mehr: oben und unten kann je eine angeschnitten sein.
  const visible = Math.ceil(height / rowH) + 1;
  return { start: Math.max(0, first - extra), end: Math.min(count, first + visible + extra) };
}

/** Suchfeld: Teilstring des Namens ohne Groß/klein; leer = alle. */
export function filterStations(list: AprsStation[], q: string): AprsStation[] {
  const n = q.trim().toUpperCase();
  return n ? list.filter((s) => s.name.toUpperCase().includes(n)) : list;
}

/** Weg-Umschalter: Funk = nicht über NET gehört. */
export function filterWay(list: AprsStation[], way: WayFilter): AprsStation[] {
  if (way === "all") return list;
  return list.filter((s) => (s.via.type === "Net") === (way === "net"));
}

// Symbolgrafiken (OE2WAO, ursprünglich für aprsmap): `public/aprs-symbols.png`,
// eine Zeile mit 192 Feldern zu 48×48 Pixel: Primärtabelle (Zeichen 32–127),
// danach Alternativtabelle (Zeichen 32–127).
export const SYMBOL_SHEET = "/aprs-symbols.png";
export const SYMBOL_PX = 48;
const SYMBOLS_PER_TABLE = 96;
export const SYMBOL_COUNT = 2 * SYMBOLS_PER_TABLE;

export interface SymbolSprite {
  /** Feld in der Symbolzeile. */
  index: number;
  /** Überlagerungszeichen (0–9, A–Z) bei Alternativsymbolen, sonst leer. */
  overlay: string;
}

/** Feld und Überlagerung eines Symbols; `null` ohne Symbol oder bei ungültigem Code. */
export function symbolSprite(sym: AprsSymbol | null): SymbolSprite | null {
  if (!sym || sym.code.length !== 1) return null;
  const c = sym.code.charCodeAt(0) - 32;
  if (c < 1 || c >= SYMBOLS_PER_TABLE) return null;
  if (sym.table === "/") return { index: c, overlay: "" };
  if (sym.table === "\\") return { index: SYMBOLS_PER_TABLE + c, overlay: "" };
  if (/^[0-9A-Z]$/.test(sym.table)) return { index: SYMBOLS_PER_TABLE + c, overlay: sym.table };
  return null;
}

/** HTML eines Symbols in `size` Pixel (Karte, Listen); ohne Grafik ein Punkt. */
export function symbolHtml(sym: AprsSymbol | null, size: number): string {
  const sp = symbolSprite(sym);
  if (!sp) return `<span class="aprs-sym none" style="width:${size}px;height:${size}px"></span>`;
  const style =
    `width:${size}px;height:${size}px;background-image:url(${SYMBOL_SHEET});` +
    `background-size:${SYMBOL_COUNT * size}px ${size}px;background-position:-${sp.index * size}px 0`;
  const ov = sp.overlay ? `<span class="ov" style="font-size:${Math.round(size * 0.5)}px">${sp.overlay}</span>` : "";
  return `<span class="aprs-sym" style="${style}">${ov}</span>`;
}

/** Name des Symbols (englisch wie in aprsmap); `null` ohne bekannten Namen. */
export function symbolName(sym: AprsSymbol | null): string | null {
  const sp = symbolSprite(sym);
  return sp ? (SYMBOL_NAMES[sp.index] ?? null) : null;
}

// ---- Karte: Beschriftungen staffeln, Stationen an einem Standort ----

/** Höhe einer Beschriftungszeile in Pixeln. */
export const LABEL_H = 13;
/** Stationen am selben Standort: höchstens so viele Zeilen untereinander; danach überlappen. */
export const LABEL_MAX_SHIFT = 6;
/** Stationen innerhalb dieses Abstands (Pixel) gelten beim Klick als ein Standort. */
export const GROUP_PX = 12;

export interface LabelItem {
  key: string;
  /** Linke obere Ecke der Beschriftung in Pixeln der Karte. */
  x: number;
  y: number;
  /** Breite in Pixeln. */
  w: number;
}

/**
 * Zeilenversatz je Beschriftung: Stationen am selben Standort (innerhalb GROUP_PX) stehen
 * untereinander, jede höchstens so viele Zeilen tiefer, wie dort schon Stationen beschriftet
 * sind (höchstens LABEL_MAX_SHIFT). Andere Beschriftungen bleiben am Symbol und dürfen sich
 * überdecken: eine weit verschobene Beschriftung wäre keinem Symbol mehr zuzuordnen.
 */
export function placeLabels(items: LabelItem[]): Map<string, number> {
  const CELL = 64;
  const grid = new Map<string, { x1: number; x2: number; y1: number; y2: number }[]>();
  const cells = (b: { x1: number; x2: number; y1: number; y2: number }) => {
    const out: string[] = [];
    for (let cx = Math.floor(b.x1 / CELL); cx <= Math.floor((b.x2 - 1) / CELL); cx++)
      for (let cy = Math.floor(b.y1 / CELL); cy <= Math.floor((b.y2 - 1) / CELL); cy++) out.push(`${cx},${cy}`);
    return out;
  };
  const frei = (b: { x1: number; x2: number; y1: number; y2: number }) =>
    cells(b).every((c) => (grid.get(c) ?? []).every((o) => b.x2 <= o.x1 || b.x1 >= o.x2 || b.y2 <= o.y1 || b.y1 >= o.y2));
  const out = new Map<string, number>();
  const sorted = items.slice().sort((a, b) => a.y - b.y || a.x - b.x || a.key.localeCompare(b.key));
  const placed: LabelItem[] = [];
  for (const it of sorted) {
    const box = (k: number) => ({ x1: it.x, x2: it.x + it.w, y1: it.y + k * LABEL_H, y2: it.y + (k + 1) * LABEL_H });
    // Schon beschriftete Stationen am selben Standort: so weit darf diese nach unten.
    const same = placed.filter((o) => Math.hypot(o.x - it.x, o.y - it.y) <= GROUP_PX).length;
    const max = Math.min(same, LABEL_MAX_SHIFT);
    let k = 0;
    while (k <= max && !frei(box(k))) k++;
    if (k > max) k = max;
    placed.push(it);
    const b = box(k);
    for (const c of cells(b)) grid.set(c, [...(grid.get(c) ?? []), b]);
    out.set(it.key, k);
  }
  return out;
}

/**
 * Senkrecht mittig: Stationen am selben Standort (innerhalb GROUP_PX), die `placeLabels`
 * untereinander gesetzt hat, stehen als Block mittig zum Symbol. Ergebnis in Zeilen (auch halbe).
 */
export function centerLabels(items: LabelItem[], dy: Map<string, number>): Map<string, number> {
  const out = new Map<string, number>();
  const rest = items.slice();
  while (rest.length) {
    // Standort: alle, die (auch über andere) höchstens GROUP_PX voneinander entfernt sind.
    const group = [rest.pop()!];
    for (let i = 0; i < group.length; i++) {
      const g = group[i]!;
      for (let j = rest.length - 1; j >= 0; j--) {
        const o = rest[j]!;
        if (Math.hypot(o.x - g.x, o.y - g.y) <= GROUP_PX) group.push(...rest.splice(j, 1));
      }
    }
    const max = Math.max(...group.map((g) => dy.get(g.key) ?? 0));
    for (const g of group) out.set(g.key, (dy.get(g.key) ?? 0) - max / 2);
  }
  return out;
}

/**
 * Temperatur in °C (gerundet) aus einem Wetterbericht (`t` mit drei Zeichen in °F, z. B. `t042`,
 * `t-05`); `null` ohne gültige Angabe (`t...`, `t-999` = kein Sensor).
 */
export function weatherTempC(weather: string | null | undefined): number | null {
  if (!weather) return null;
  const m = /t(-\d\d|\d{3})/.exec(weatherSplit(weather).rest);
  if (!m) return null;
  const f = Number(m[1]);
  if (!Number.isFinite(f) || f <= -99 || f > 199) return null;
  const c = Math.round(((f - 32) * 5) / 9);
  return c === 0 ? 0 : c;
}

/**
 * Wetterbericht zerlegen: `pos` = Position samt Symbol (unkomprimiert 19 Zeichen, komprimiert 13,
 * ohne Position leer), `rest` = die Wetterdaten danach (Datentyp und Zeitstempel übersprungen).
 */
export function weatherSplit(weather: string): { pos: string; rest: string } {
  if (weather.startsWith("_")) return { pos: "", rest: weather.slice(9) };
  let w = weather;
  if (w[0] === "@" || w[0] === "/") w = w.slice(8);
  else if (w[0] === "!" || w[0] === "=") w = w.slice(1);
  const n = /^\d/.test(w) ? 19 : 13;
  return { pos: w.slice(0, n), rest: w.slice(n) };
}

/** Windrichtung (woher, Grad 1–360) und Geschwindigkeit in Knoten. */
export interface Wind {
  dir: number;
  kn: number;
}

const MPH_KN = 0.868976;

/**
 * Wind aus einem Wetterbericht: `ddd/sss` direkt nach der Position (mph), `cdddsddd` ohne Position
 * (mph) oder Kurs/Geschwindigkeit der komprimierten Position (Knoten); LoRa-APRS-Geräte hängen
 * `ddd/sss` auch an komprimierte Positionen. `null` ohne gültige Angabe (`.../...`); Windstille
 * liefert `kn: 0` (Fahne = Kreis).
 */
export function weatherWind(weather: string | null | undefined): Wind | null {
  if (!weather) return null;
  const { pos, rest } = weatherSplit(weather);
  let dir: number | null = null;
  let kn: number | null = null;
  const plain = pos.length > 0 ? /^(\d{3})\/(\d{3})/.exec(rest) : null;
  const cs = /c(\d{3})s(\d{3})/.exec(rest);
  if (plain) {
    dir = Number(plain[1]);
    kn = Number(plain[2]) * MPH_KN;
  } else if (cs) {
    dir = Number(cs[1]);
    kn = Number(cs[2]) * MPH_KN;
  } else if (pos.length === 13) {
    const c = pos.charCodeAt(10) - 33;
    const sp = pos.charCodeAt(11) - 33;
    const typ = pos.charCodeAt(12) - 33;
    // Leerzeichen = keine Angabe, `{` = Reichweite, Typ „GGA“ = Höhe statt Kurs.
    if (c >= 0 && c <= 89 && sp >= 0 && sp <= 93 && ((typ >> 3) & 3) !== 2) {
      dir = c * 4;
      kn = 1.08 ** sp - 1;
    }
  }
  if (dir === null || kn === null || dir > 360 || kn > 400) return null;
  const k = Math.round(kn);
  if (k < 1) return { dir: dir === 0 ? 360 : dir, kn: 0 };
  return { dir: dir === 0 ? 360 : dir, kn: k };
}

/** Halbe Kantenlänge der Windfahne in Pixeln (Mitte = Mitte des Symbols). */
export const BARB_R = 46;

/**
 * Meteorologische Windfahne als SVG: der Schaft zeigt vom Symbol in die Richtung, aus der der Wind
 * kommt; am Ende Wimpel (50 kn), lange (10 kn) und kurze Striche (5 kn), auf 5 kn gerundet. Die
 * Striche stehen auf der Nordhalbkugel im Uhrzeigersinn, auf der Südhalbkugel gegen ihn. Ohne Schein;
 * die Farbe (`currentColor`) richtet sich nach der Karte.
 */
export function windBarbSvg(w: Wind, south = false): string {
  const R = BARB_R;
  if (w.kn === 0) {
    // Windstille: Kreis um das Symbol (meteorologisches Zeichen).
    return (
      `<svg class="wind calm" width="${2 * R}" height="${2 * R}" viewBox="${-R} ${-R} ${2 * R} ${2 * R}" aria-hidden="true">` +
      `<circle r="15" stroke="currentColor" stroke-width="2.2" fill="none"/></svg>`
    );
  }
  const L = 36;
  const s = south ? -1 : 1;
  const n5 = Math.round(w.kn / 5);
  const pennants = Math.floor(n5 / 10);
  const full = Math.floor((n5 % 10) / 2);
  const half = n5 % 2;
  const lines: string[] = [`M0 -12V${-L}`];
  const polys: string[] = [];
  let p = L;
  for (let i = 0; i < pennants; i++) {
    polys.push(`M0 ${-p}L${9 * s} ${-(p - 2)}L0 ${-(p - 5)}Z`);
    p -= 6;
  }
  for (let i = 0; i < full; i++) {
    lines.push(`M0 ${-p}L${10 * s} ${-(p + 5)}`);
    p -= 4.5;
  }
  if (half) {
    // Allein ein kurzer Strich: etwas vom Ende abgesetzt, damit er nicht wie ein langer wirkt.
    if (p === L) p -= 4;
    lines.push(`M0 ${-p}L${5 * s} ${-(p + 2.5)}`);
  }
  const d = lines.join("");
  const f = polys.join("");
  return (
    `<svg class="wind" width="${2 * R}" height="${2 * R}" viewBox="${-R} ${-R} ${2 * R} ${2 * R}" aria-hidden="true">` +
    `<g transform="rotate(${w.dir})">` +
    `<path d="${d}" stroke="currentColor" stroke-width="2.2" fill="none" stroke-linecap="round"/>` +
    (f ? `<path d="${f}" fill="currentColor"/>` : "") +
    `</g></svg>`
  );
}

/** Gut unterscheidbare Spurfarben (auf hellen und dunklen Karten lesbar). */
export const TRACK_COLORS = [
  "#e6194b",
  "#3cb44b",
  "#4363d8",
  "#f58231",
  "#911eb4",
  "#0e9aa7",
  "#f032e6",
  "#9a6324",
  "#800000",
  "#469990",
  "#000075",
  "#808000",
];

/** Feste Spurfarbe je Station (aus dem Rufzeichen), damit sie zwischen Aktualisierungen gleich bleibt. */
export function trackColor(key: string): string {
  let h = 2166136261;
  for (let i = 0; i < key.length; i++) h = Math.imul(h ^ key.charCodeAt(i), 16777619);
  return TRACK_COLORS[(h >>> 0) % TRACK_COLORS.length]!;
}

/** Text so, wie er gesendet wird: Umlaute und ß umgeschrieben (ü → ue), sonst Nicht-ASCII zu `?`. */
export function aprsAscii(text: string): string {
  const um: Record<string, string> = { ä: "ae", ö: "oe", ü: "ue", Ä: "Ae", Ö: "Oe", Ü: "Ue", ß: "ss" };
  return [...text].map((c) => um[c] ?? (/^[\x20-\x7e]$/.test(c) ? c : "?")).join("");
}

/** Vorgabe der Helligkeit (wie in Rust `MapLook::default`). */
export const LOOK_DEFAULT: MapLook = {
  full_min: 360,
  fade_min: 30,
  track_points: 100,
  text: 100,
  symbol: 100,
  object: 100,
  track: 100,
  map: 30,
  map_bright: { standard: 30, topo: 30, sat: 100 },
  gamma: 2.2,
};

/** Helligkeit der Karte `id` (%). */
export function mapBright(look: MapLook, id: string): number {
  return look.map_bright?.[id] ?? LOOK_DEFAULT.map_bright?.[id] ?? look.map;
}

/**
 * Helligkeitsfaktor der Kacheln auf dem Bildschirm: wie aprsmap in linearem Licht gedämpft und
 * dann mit dem Bildschirm-Gamma zurückgerechnet, also (Helligkeit)^(1/Gamma); 30 % bei 2,2 ≈ 0,58.
 */
export function mapLumFactor(bright: number, gamma: number): number {
  const b = Math.max(0, Math.min(100, bright)) / 100;
  return b ** (1 / Math.max(0.1, gamma));
}

/** Untergrenze beim Ausblenden (aprsmap: 60/256). */
export const FADE_MIN_LEVEL = 0.23;

/**
 * Sichtbarkeit nach dem Alter des letzten Empfangs: 1 bis `full_min`, dann über `fade_min` linear
 * bis FADE_MIN_LEVEL, danach 0 (nicht mehr auf der Karte). Auf 0,05 gerundet (weniger Neuzeichnen).
 */
export function fadeLevel(ageMs: number, look: Pick<MapLook, "full_min" | "fade_min">): number {
  const full = look.full_min * 60_000;
  const fade = look.fade_min * 60_000;
  if (ageMs <= full) return 1;
  if (ageMs >= full + fade) return 0;
  const l = 1 - ((1 - FADE_MIN_LEVEL) * (ageMs - full)) / fade;
  return Math.round(l * 20) / 20;
}

/**
 * Spurpunkte, die noch auf die Karte gehören: empfangen innerhalb von `full_min` + `fade_min`.
 * Ältere Punkte fallen hinten weg, die Spur wird mit der Zeit kürzer. Punkte in Empfangsreihenfolge;
 * fällt nichts weg, kommt dasselbe Feld zurück (kein Neuzeichnen).
 */
export function trackWindow<P extends { ms: number }>(points: P[], nowMs: number, look: Pick<MapLook, "full_min" | "fade_min">): P[] {
  const ab = nowMs - (look.full_min + look.fade_min) * 60_000;
  const i = points.findIndex((p) => p.ms >= ab);
  if (i === 0) return points;
  return i < 0 ? [] : points.slice(i);
}

/** Wetterbericht mit mindestens einem gültigen Wert (Temperatur, Wind, Feuchte, Luftdruck, Regen). */
export function hasWeather(weather: string | null | undefined): boolean {
  if (!weather) return false;
  if (weatherTempC(weather) !== null || weatherWind(weather) !== null) return true;
  return /(h\d\d|b\d{5}|r\d{3}|p\d{3}|P\d{3})/.test(weatherSplit(weather).rest);
}

/** Eine Ansicht der Karte für „zurück“ (Rechtsklick): Ausschnitt und Filter. */
export interface MapViewState {
  lat: number;
  lon: number;
  zoom: number;
  /** Nur diese Station zeigen (Klick auf eine Spur). */
  only: string | null;
  /** Taste w: 0 = alle, 1 = nur Wetterstationen, 2 = Temperaturkarte. */
  wx: 0 | 1 | 2;
  /** Funkwege dieser Station eingeblendet (Klick auf das Rufzeichen). */
  rf: string | null;
}

/** Verlauf der Ansichten: höchstens `max` Schritte, gleiche Ansicht nicht doppelt. */
export class ViewHistory {
  private steps: MapViewState[] = [];
  constructor(private max = 50) {}
  push(v: MapViewState): void {
    const top = this.steps[this.steps.length - 1];
    if (top && sameView(top, v)) return;
    this.steps.push(v);
    if (this.steps.length > this.max) this.steps.shift();
  }
  pop(): MapViewState | null {
    return this.steps.pop() ?? null;
  }
  get size(): number {
    return this.steps.length;
  }
}

function sameView(a: MapViewState, b: MapViewState): boolean {
  return (
    a.zoom === b.zoom && a.only === b.only && a.wx === b.wx && a.rf === b.rf && Math.abs(a.lat - b.lat) < 1e-6 && Math.abs(a.lon - b.lon) < 1e-6
  );
}

/** Farbe der Temperatur: unter 0 °C blau, ab 30 °C orange, dazwischen gelb. */
export function tempClass(c: number): "cold" | "mild" | "hot" {
  return c < 0 ? "cold" : c >= 30 ? "hot" : "mild";
}

/** Stationen am Standort der geklickten (innerhalb GROUP_PX): die geklickte zuerst, dann nach Abstand. */
export function groupAt(points: { key: string; x: number; y: number }[], key: string, px: number = GROUP_PX): string[] {
  const me = points.find((p) => p.key === key);
  if (!me) return [key];
  return points
    .map((p) => ({ key: p.key, d: Math.hypot(p.x - me.x, p.y - me.y) }))
    .filter((p) => p.d <= px)
    .sort((a, b) => (a.key === key ? -1 : b.key === key ? 1 : a.d - b.d || a.key.localeCompare(b.key)))
    .map((p) => p.key);
}

/** Symbol aus der Kurzform der Einstellungen (`"/-"`, `"\\#"`, `"S#"`). */
export const symbolOf = (s: string): AprsSymbol => ({ table: s.charAt(0), code: s.charAt(1) });

export interface TileRange {
  x0: number;
  x1: number;
  y0: number;
  y1: number;
  count: number;
}

const MAX_LAT = 85.05112878;

function tileX(lon: number, n: number): number {
  return Math.floor(((lon + 180) / 360) * n);
}

function tileY(lat: number, n: number): number {
  const l = rad(Math.max(-MAX_LAT, Math.min(MAX_LAT, lat)));
  return Math.floor(((1 - Math.log(Math.tan(l) + 1 / Math.cos(l)) / Math.PI) / 2) * n);
}

/** Kachelbereich (Slippy-Map) eines Ausschnitts in Zoomstufe `z`. */
export function tileRange(b: { north: number; south: number; west: number; east: number }, z: number): TileRange {
  const n = 2 ** z;
  const klemm = (v: number) => Math.max(0, Math.min(n - 1, v));
  const west = Math.max(-180, Math.min(180, b.west));
  const east = Math.max(-180, Math.min(180, b.east));
  const x0 = klemm(tileX(west, n));
  const x1 = klemm(tileX(east, n));
  const y0 = klemm(tileY(b.north, n));
  const y1 = klemm(tileY(b.south, n));
  return { x0, x1, y0, y1, count: (x1 - x0 + 1) * (y1 - y0 + 1) };
}

/** Grenze für „Neu laden“ (kein Massenabruf). */
export const RELOAD_MAX_TILES = 400;

// ---- Nachrichten ----

/** Wiederholungen insgesamt; entspricht dem Rust-Kern (`MAX_TRIES`). */
export const MAX_TRIES = 20;
/** Längster Nachrichtentext. */
export const MSG_MAX_LEN = 67;

export interface Conversation {
  peer: string;
  unread: number;
  last_ms: number;
  /** Letzte Nachricht für die Vorschau; `null` bei einem neuen Gespräch. */
  last: AprsMsgRow | null;
}

/** Gespräche nach letzter Nachricht (neueste zuerst), ohne Bulletins. */
export function conversations(msgs: AprsMsgRow[], ownCall: string): Conversation[] {
  const base = baseCall(ownCall);
  const m = new Map<string, Conversation>();
  for (const r of msgs) {
    if (r.bulletin || (base && baseCall(r.own_call) !== base)) continue;
    const c: Conversation = m.get(r.peer) ?? { peer: r.peer, unread: 0, last_ms: 0, last: null };
    if (!c.last || r.created_ms > c.last_ms || (r.created_ms === c.last_ms && r.id > c.last.id)) c.last = r;
    c.last_ms = Math.max(c.last_ms, r.created_ms);
    if (!r.outgoing && !r.read) c.unread += 1;
    m.set(r.peer, c);
  }
  return [...m.values()].sort((a, b) => b.last_ms - a.last_ms || a.peer.localeCompare(b.peer));
}

/** Abstand vor dem Versuch n+1 nach n gesendeten (15 s, verdoppelt, höchstens 1 h). */
export function retryDelaySec(tries: number): number {
  return Math.min(15 * 2 ** Math.max(0, Math.min(tries, 20) - 1), 3600);
}

/** i18n-Schlüssel und Werte für den Zustand einer ausgehenden Nachricht; `fmt` formatiert die Uhrzeit. */
export function msgStateLabel(r: AprsMsgRow, fmt: (ms: number) => string): { key: string; vars: Record<string, string> } {
  switch (r.state) {
    case "waiting": {
      const vars: Record<string, string> = { n: String(r.tries), max: String(MAX_TRIES) };
      if (r.last_tx_ms === null) return { key: "aprs_st_waiting_first", vars };
      if (r.tries >= MAX_TRIES) return { key: "aprs_st_last_try", vars: { time: fmt(r.last_tx_ms + 3600 * 1000) } };
      return { key: "aprs_st_waiting", vars: { ...vars, time: fmt(r.last_tx_ms + retryDelaySec(r.tries) * 1000) } };
    }
    case "acked":
      return { key: "aprs_st_acked", vars: { time: fmt(r.done_ms ?? r.created_ms) } };
    case "queued":
      return { key: "aprs_st_queued", vars: {} };
    case "paused":
      return { key: "aprs_st_paused", vars: {} };
    case "rejected":
      return { key: "aprs_st_rejected", vars: {} };
    case "gave_up":
      return { key: "aprs_st_gave_up", vars: {} };
    case "sent":
      return { key: "aprs_st_sent", vars: {} };
    default:
      return { key: "", vars: {} };
  }
}

/** Neue, ungelesene Nachricht an uns (kein Bulletin), die noch nicht in `alt` steht: Anlass für einen Hinweis. */
export function isNewIncoming(alt: AprsMsgRow[], r: AprsMsgRow): boolean {
  return !r.outgoing && !r.bulletin && !r.read && !alt.some((m) => m.id === r.id);
}

/** Eigenes APRS-Rufzeichen mit SSID aus OPTIONEN → APRS; leer = nicht eingerichtet. */
export function aprsOwnCall(s: Settings | null): string {
  const a = s?.aprs;
  if (!a) return "";
  const entry = (s?.calls ?? []).find((c) => c.profiles.some((p) => p.id === a.profile));
  const call = entry?.call.trim().toUpperCase() ?? "";
  if (!call) return "";
  return a.ssid > 0 ? `${call}-${a.ssid}` : call;
}

// ---- OPTIONEN → APRS ----

/** „Auf Karte wählen“: der nächste Klick in die Karte übernimmt die eigene Position. */
export const aprsPickPosition = writable(false);

/** Gerätekennung (Ziel eigener Frames), wie `APRS_DEST` in der Engine. */
export const APRS_DEST = "APHMTM";
/** Längster Kommentar; wie `APRS_COMMENT_MAX` (aprs_settings.rs). */
export const APRS_COMMENT_MAX = 43;
export const APRS_INTERVALS = [10, 15, 20, 30, 45, 60] as const;
/** Aufbewahrung in Stunden; wie `APRS_KEEP_HOURS` (aprs_settings.rs). */
export const APRS_KEEP_HOURS = [6, 12, 24, 48, 168] as const;
/** Pfade zur Auswahl (leer = kein Pfad); alles andere ist ein eigener Pfad. */
export const APRS_PATHS = ["", "WIDE1-1", "WIDE2-1", "WIDE1-1,WIDE2-1", "WIDE2-2"] as const;
/** Häufige Symbole oben in der Auswahl: Haus, Auto, Wandern, LKW, Fahrrad, Digi, Wetter, Boot. */
export const COMMON_SYMBOLS = ["/-", "/>", "/[", "/k", "/b", "/#", "/_", "/s"] as const;

/** Vorgaben wie `AprsSettings::default()` (aprs_settings.rs). */
export function aprsDefaults(): AprsSettings {
  return {
    enabled: false,
    profile: 0,
    ssid: 0,
    lat: null,
    lon: null,
    symbol: "/-",
    comment: "",
    path: "",
    interval_min: 30,
    rx_ports: [],
    tx_ports: [],
    keep_hours: 24,
    net_enabled: false,
    net_servers: [
      { addr: "aprs.oe2xzr.hamnet.radio:14580", enabled: true },
      { addr: "euro.aprs2.net:14580", enabled: true },
    ],
    net_radius_km: 150,
    net_filter: "",
    net_beacon: true,
    answer_queries: true,
    emergency_alert: true,
    ignored: [],
  };
}

const ATTRIBUTION = "© OpenStreetMap-Mitwirkende";

/** Vorgegebene Karten. Doppelt zu `MapSettings::defaults_maps()` in
 *  crates/hamterm-app/src/aprs_settings.rs – bei Änderungen beide anpassen. */
export function defaultMaps(): MapDef[] {
  const src = (url: string) => ({ url, enabled: true });
  return [
    {
      id: "standard",
      name: "Standard",
      ext: "png",
      max_zoom: 19,
      attribution: ATTRIBUTION,
      sources: [
        src("http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png"),
        src("https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
      ],
    },
    {
      id: "topo",
      name: "Topo",
      ext: "png",
      max_zoom: 16,
      attribution: ATTRIBUTION,
      sources: [src("http://osm.oe2xzr.hamnet.radio/osm/tiles_topo/{z}/{x}/{y}.png")],
    },
    {
      id: "sat",
      name: "Satellit",
      ext: "jpg",
      max_zoom: 14,
      attribution: ATTRIBUTION,
      sources: [src("http://osm.oe2xzr.hamnet.radio/osm/tiles_sat/{z}/{x}/{y}.jpg")],
    },
  ];
}

const inRange = (p: Position): Position | null =>
  Number.isFinite(p.lat) && Number.isFinite(p.lon) && Math.abs(p.lat) <= 90 && Math.abs(p.lon) <= 180 ? p : null;

/** Grad + Minuten (Dezimalkomma oder -punkt); Minuten unter 60. */
function degMin(deg: string, min: string): number | null {
  const d = Number(deg);
  const m = Number(min.replace(",", "."));
  return Number.isFinite(d) && Number.isFinite(m) && m < 60 ? d + m / 60 : null;
}

const sign = (dir: string): number => (/[SW]/i.test(dir) ? -1 : 1);

const DM_SUFFIX =
  /^\s*(\d{1,3})\s*°\s*(\d{1,2}(?:[.,]\d+)?)\s*['′]?\s*([NS])\s*[,;]?\s*(\d{1,3})\s*°\s*(\d{1,2}(?:[.,]\d+)?)\s*['′]?\s*([OEW])\s*$/i;
const DM_PREFIX =
  /^\s*([NS])\s*(\d{1,3})[\s°]+(\d{1,2}(?:[.,]\d+)?)\s*['′]?\s*[,;]?\s*([OEW])\s*(\d{1,3})[\s°]+(\d{1,2}(?:[.,]\d+)?)\s*['′]?\s*$/i;
const DECIMAL = /^\s*(-?\d{1,3}(?:\.\d+)?)\s*(?:[,;]\s*|\s+)(-?\d{1,3}(?:\.\d+)?)\s*$/;
const DECIMAL_SUFFIX = /^\s*(\d{1,3}(?:\.\d+)?)\s*°?\s*([NS])\s*[,;]?\s*(\d{1,3}(?:\.\d+)?)\s*°?\s*([OEW])\s*$/i;

/** Position aus Dezimalgrad („47.8017, 13.0448“, „47.8017 N 13.0448 E“), Grad/Minuten („47°48,10′ N 13°02,69′ O“,
 *  „N47 48.10 E13 02.69“) oder Locator (Mitte des Feldes); sonst `null`. */
export function parseLatLon(s: string): Position | null {
  const t = s.trim();
  if (!t) return null;
  const loc = locatorCenter(t);
  if (loc) return loc;
  let m = DECIMAL.exec(t);
  if (m) return inRange({ lat: Number(m[1]), lon: Number(m[2]) });
  m = DECIMAL_SUFFIX.exec(t);
  if (m) return inRange({ lat: sign(m[2] ?? "") * Number(m[1]), lon: sign(m[4] ?? "") * Number(m[3]) });
  m = DM_SUFFIX.exec(t);
  if (m) {
    const lat = degMin(m[1] ?? "", m[2] ?? "");
    const lon = degMin(m[4] ?? "", m[5] ?? "");
    return lat === null || lon === null ? null : inRange({ lat: sign(m[3] ?? "") * lat, lon: sign(m[6] ?? "") * lon });
  }
  m = DM_PREFIX.exec(t);
  if (m) {
    const lat = degMin(m[2] ?? "", m[3] ?? "");
    const lon = degMin(m[5] ?? "", m[6] ?? "");
    return lat === null || lon === null ? null : inRange({ lat: sign(m[1] ?? "") * lat, lon: sign(m[4] ?? "") * lon });
  }
  return null;
}

/** Grad und Minuten-Hundertstel mit Übertrag bei 60,00 (wie `deg_min` in encode.rs). */
function degHundredths(v: number): [number, number] {
  const a = Math.abs(v);
  let d = Math.floor(a);
  let h = Math.round((a - d) * 6000);
  if (h >= 6000) {
    d += 1;
    h = 0;
  }
  return [d, h];
}

const pad = (n: number, w: number) => String(n).padStart(w, "0");
/** Nur druckbares ASCII, sonst `?` (wie `ascii` in encode.rs). */
const asciiOnly = (t: string) => [...t].map((c) => (c >= " " && c <= "~" ? c : "?")).join("");

/** Positionsbericht `=DDMM.mmN/DDDMM.mmE<code><comment>` wie `encode::position`. */
export function encodePosition(p: Position, symbol: string, comment: string): string {
  const clamp = (v: number, lim: number) => (Number.isNaN(v) ? 0 : Math.max(-lim, Math.min(lim, v)));
  const lat = clamp(p.lat, 90);
  const lon = clamp(p.lon, 180);
  const [ld, lh] = degHundredths(lat);
  const [od, oh] = degHundredths(lon);
  const table = symbol.charAt(0) || "/";
  const code = symbol.charAt(1) || "-";
  const latS = `${pad(ld, 2)}${pad(Math.floor(lh / 100), 2)}.${pad(lh % 100, 2)}${lat < 0 ? "S" : "N"}`;
  const lonS = `${pad(od, 3)}${pad(Math.floor(oh / 100), 2)}.${pad(oh % 100, 2)}${lon < 0 ? "W" : "E"}`;
  return `=${latS}${table}${lonS}${code}${asciiOnly(comment)}`;
}

/** Pfadelemente in Großbuchstaben (Komma oder Leerzeichen getrennt). */
export function pathHops(path: string): string[] {
  return path
    .split(/[,\s]/)
    .map((h) => h.trim().toUpperCase())
    .filter((h) => h !== "");
}

const WIDE = /^WIDE[1-7]-([12])$/;
const HOP_CALL = /^[A-Z0-9]{1,6}(-([0-9]|1[0-5]))?$/;
/** Höchstzahl der Sprünge im Pfad; wie `APRS_PATH_MAX_HOPS` (aprs_settings.rs). */
export const APRS_PATH_MAX_HOPS = 2;

/** Sprünge eines Pfadelements: `WIDEn-N` (N ≤ 2) zählt N, ein Digipeater-Rufzeichen 1;
 *  ungültig (`null`) auch `TRACE…`, `RELAY` und `WIDE` ohne gültiges `n-N` (wie `hop_count` in aprs_settings.rs). */
export function hopCount(hop: string): number | null {
  const h = hop.toUpperCase();
  if (h.startsWith("WIDE")) {
    const m = WIDE.exec(h);
    return m ? Number(m[1]) : null;
  }
  if (h.startsWith("TRACE") || h === "RELAY") return null;
  return HOP_CALL.test(h) ? 1 : null;
}

/** Gültiges Pfadelement (siehe `hopCount`). */
export function hopValid(hop: string): boolean {
  return hopCount(hop) !== null;
}

/** Pfad aus gültigen Elementen mit zusammen höchstens zwei Sprüngen. */
export function pathValid(path: string): boolean {
  let sum = 0;
  for (const h of pathHops(path)) {
    const n = hopCount(h);
    if (n === null) return false;
    sum += n;
  }
  return sum <= APRS_PATH_MAX_HOPS;
}

/** Kommentar: höchstens 43 druckbare ASCII-Zeichen ohne `|` und `~`. */
export function commentValid(c: string): boolean {
  return [...c].length <= APRS_COMMENT_MAX && [...c].every((ch) => ch >= " " && ch <= "~" && ch !== "|" && ch !== "~");
}

/** Vorschau der Bake wie gesendet (`CALL>APHMTM,PFAD:=…`); ohne Position `null`. */
export function beaconPreview(call: string, a: AprsSettings): string | null {
  if (a.lat === null || a.lon === null) return null;
  const hops = pathHops(a.path);
  const head = `${call}>${[APRS_DEST, ...hops].join(",")}`;
  return `${head}:${encodePosition({ lat: a.lat, lon: a.lon }, a.symbol, a.comment)}`;
}
