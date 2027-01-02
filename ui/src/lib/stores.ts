// Zentraler Zustand der Oberfläche. Gespeist wird er aus genau einer
// Ereignis-Subscription (`applyEvent`, siehe App.svelte).
import { errText } from "./engineText";
import { derived, get, readable, writable } from "svelte/store";
import type {
  RadioLogin,
  DisconnectReason,
  EngineEvent,
  LinkState,
  LinkStats,
  MonitorEntry,
  PortId,
  PortStatus,
  ExtModemPortState,
  DeviceReport,
  SessionId,
  Station,
  Settings,
  TransferInfo,
  SevenPlusInfo,
} from "./api";
import { aprsNetRelogin, aprsNetStatus, disconnect, ensurePathContacts, fetchPeerInfo, getSettings, saveSettings, saveStation, stationInfo } from "./api";
import type { AprsNetStatus, EncryptionInfo, HamtermInfo, HamtermNote, PathInfo, PeerInfoOutcome, SecurityInfo } from "./api";
import { t } from "./i18n";
import { SoftwareScan } from "./stationSoftware";
import { applyTraceEvent } from "./trace";
import { beacon } from "./beacon";
import { ownBulletins } from "./aprsOwnBulletins";
import { ownObjects } from "./aprsObjects";
import { applyMessage, applyStations, aprsBeacon, aprsIgnored, aprsOwnCall, loadAprs, loadAprsMessages, removeConversation } from "./aprs";
import { forgetReading, readingData } from "./readQueue";
import { forgetHistory, moveHistory } from "./history";
import { MONITOR_BUFFER, pushEntry } from "./monitorFilter";
import { formatBytes, formatRate, formatSpan } from "./format";
import { isActive, protocolLabel, rate, type RateStart } from "./transfer";

export type View = "terminal" | "monitor" | "mail" | "aprs" | "stations" | "log" | "settings";
export type SettingsPanel = "station" | "ports" | "appearance" | "terminal" | "monitor" | "notify" | "texts" | "incoming" | "mail" | "winlink" | "transfer" | "advanced" | "language" | "backup" | "diagnostics" | "about" | "aprs" | "aprs_conn" | "aprs_filter" | "map";

export interface Session {
  id: SessionId;
  local: string;
  remote: string;
  port: PortId;
  via: string[];
  incoming: boolean;
  ssidAuto: boolean;
  state: LinkState;
  reason: DisconnectReason | null;
  stats: LinkStats | null;
  /** Zeitpunkt (ms) des Verbindungsaufbaus, nur lokal gemerkt. */
  since: number | null;
  /** Weiterverbunden über die Gegenstelle (Knoten) zu diesen Stationen. */
  hops: string[];
  /** Version der erkannten hamterm-Gegenstelle, sonst `null`. */
  peer: string | null;
  /** Software der aktuellen Station aus ihrer Begrüßung, z. B. „OpenBCM V1.13“. */
  software?: string | null;
  /** Stationsdaten-Anfrage läuft (Knopf gesperrt). */
  peerBusy: boolean;
  /** Stand des hamterm-Modus (`null`: noch nie gemeldet). */
  hamterm: HamtermInfo | null;
  /** Modus endete durch ein BYE ohne gültiges Prüfzeichen: dauerhaftes Abzeichen, bis der Modus wieder läuft. */
  hmEndedUnverified?: boolean;
  /** Trennen ausgelöst, noch nicht getrennt (auch während die Engine auf Daten wartet). */
  disconnecting?: boolean;
  /** Verbindung über einen Pfad mit Knoten: letzter gemeldeter Stand. */
  path?: PathInfo;
}

/** Pfad-Aufbau läuft (Eingabe gesperrt, Tab trägt schon das Ziel). */
export function pathBusy(s: Session): boolean {
  const k = s.path?.state.kind;
  return s.state !== "Disconnected" && (k === "Connecting" || k === "Stepping");
}

/** Pfad aus Digipeater-Liste (Adressfeld) in der Schreibweise „V A, V B“. */
export function viaPath(via: string[]): string {
  return via.map((v) => `V ${v}`).join(", ");
}

/**
 * Ziel und Pfad für „Neu verbinden“: der Weg, wie er zuletzt im Kopf des Tabs stand, samt von Hand
 * weiterverbundener Knoten. Ohne diese bei Pfad-Verbindungen das Ziel des Pfads, sonst Gegenstelle und Digipeater.
 */
export function reconnectTarget(s: Session): { remote: string; path: string } {
  if (!s.incoming && s.hops.length) {
    const letzte = s.hops[s.hops.length - 1];
    if (!s.path) return { remote: letzte, path: sessionPath(s) };
    // Hinter dem Ziel des Pfads weiterverbunden. Ein `!BEFEHL` muss am Ende stehen und lässt sich nicht verlängern.
    const i = s.hops.findIndex((h) => gleichesRufzeichen(h, s.path!.target));
    if (i >= 0 && i < s.hops.length - 1 && !s.path.path.includes("!")) return { remote: letzte, path: sessionPath(s) };
  }
  return s.path ? { remote: s.path.target, path: s.path.path } : { remote: s.remote, path: viaPath(s.via) };
}

/** Wird getrennt: ausgelöst oder der Link wartet schon auf UA. */
export function isDisconnecting(s: Session): boolean {
  return s.state !== "Disconnected" && (s.disconnecting === true || s.state === "Disconnecting");
}

/**
 * Trennen (Knopf, X am Tab, Strg+D): erstes Auslösen sanft, jedes weitere hart
 * (entscheidet die Engine). Getrennte Sitzungen bleiben unberührt.
 */
export function requestDisconnect(id: SessionId): void {
  const s = get(sessions).find((x) => x.id === id);
  if (!s || s.state === "Disconnected") return;
  mapSession(id, (x) => ({ ...x, disconnecting: true }));
  disconnect(id).catch((e) => {
    // Nicht getrennt: Merker zurück, sonst stünde „wird getrennt“ bis zur nächsten Zustandsmeldung.
    mapSession(id, (x) => ({ ...x, disconnecting: false }));
    lastError.set(errText(e));
  });
}

/** Station, mit der man gerade spricht: das letzte Weiterverbindungsziel oder die Gegenstelle. */
export function target(s: Session): string {
  if (s.path && pathBusy(s)) return s.path.target;
  return s.hops.length ? s.hops[s.hops.length - 1] : s.remote;
}

function gleichesRufzeichen(a: string, b: string): boolean {
  const n = (c: string) => c.trim().toUpperCase().replace(/-0$/, "");
  return n(a) === n(b);
}

/**
 * Pfad zum Ziel (`target`) einer ausgehenden Verbindung, z. B. für einen neuen Kontakt:
 * bei Verbindungen über einen Pfad der verwendete Pfad, sonst die Digipeater und die
 * von Hand verbundenen Knoten (ohne das Ziel). Eingehende Verbindungen: leer (der Weg
 * des Anrufers ist nicht der eigene Pfad zu ihm).
 */
export function sessionPath(s: Session): string {
  let teile: string[];
  let weiter: string[];
  if (s.path) {
    // Nach dem Ziel des Pfads von Hand weiterverbunden: diese Knoten hängen sich an.
    const i = s.hops.findIndex((h) => gleichesRufzeichen(h, s.path!.target));
    if (i < 0) return s.path.path;
    teile = s.path.path ? [s.path.path] : [];
    weiter = [s.path.target, ...s.hops.slice(i + 1)];
  } else {
    if (s.incoming) return "";
    teile = s.via.map((v) => `V ${v}`);
    weiter = [s.remote, ...s.hops];
  }
  // Das letzte Glied ist das Ziel selbst.
  return [...teile, ...weiter.slice(0, -1)].join(", ");
}

/**
 * Eintrag im Terminal-Verlauf einer Sitzung. `read`: Lesemarke – bis hierher (Zeichen im
 * Ausgabeblock, sonst ganzer Eintrag) war der Tab zuletzt im Blick; höchstens eine je Sitzung.
 * `readAt`: wann der erste neue Text danach ankam.
 */
/** Ankunft empfangenen Texts: ab diesem Zeichen (Zeilenanfang) im Block, ms seit 1970. */
export type LineTime = [off: number, ms: number];

export type Entry =
  /** `unverified`: Text ohne bestätigtes Prüfzeichen (Version 3), wird markiert angezeigt.
   *  `enc`: verschlüsselt empfangen mit diesem Schlüssel; `unenc`: Klartext, während die
   *  Verschlüsselung galt (Warnung „unverschlüsselt empfangen“). */
  | { k: "out"; text: string; time: number; unverified?: true; enc?: EncryptionInfo; unenc?: true; at?: LineTime[]; read?: number; readAt?: number }
  | {
      k: "cmd";
      uid: number;
      text: string;
      send: number | null;
      failed?: boolean;
      /** Automatische Begrüßung (CTEXT) auf eingehender Verbindung. */
      greeting?: true;
      /** Automatische Antwort auf einen Fernsteuerbefehl. */
      reply?: true;
      /** Eingefrorener Zustellstatus (aus einer ersetzten Sitzung); sonst über `send` + `delivered`. */
      acked?: boolean;
      time: number;
      read?: number;
      readAt?: number;
    }
  | { k: "sys"; key: string; vars?: Record<string, string>; warn?: boolean; time: number; reveal?: string; read?: number; readAt?: number }
  /** Bildkarte beim hamterm-Empfang eines JPEG; `info` folgt den `Transfer`-Ereignissen. */
  | { k: "img"; uid: number; info: TransferInfo; time: number; read?: number; readAt?: number };

/** Grenzen je Sitzung: Einträge im Verlauf und Zeichen je Ausgabeblock (hält linkify klein). */
export const TRANSCRIPT_MAX_ENTRIES = 1500;
export const TRANSCRIPT_MIN_ENTRIES = 100;
export const TRANSCRIPT_LIMIT_ENTRIES = 20000;
/** Aktuelle Grenze aus den Einstellungen (`terminal.max_entries`). */
let maxEntries = TRANSCRIPT_MAX_ENTRIES;
export function transcriptMax(): number {
  return maxEntries;
}
export const BLOCK_MAX_CHARS = 4000;

/** Obergrenze für den Monitor-Puffer im Speicher (Ringpuffer siehe `pushEntry`). */
export const MONITOR_MAX = MONITOR_BUFFER;

export const settings = writable<Settings | null>(null);
settings.subscribe((s) => aprsIgnored.set(s?.aprs?.ignored ?? []));

/** Zustand der NET-Verbindung (APRS-IS); Ereignis `AprsNet` hält ihn aktuell. */
export const aprsNet = writable<AprsNetStatus>({ state: "off", addr: null, verified: false, retry_ms: null, missing: [] });

/** Aktuellen NET-Zustand von der Engine holen (beim Öffnen der Ansicht und nach dem Einspielen). */
export async function loadAprsNet(): Promise<void> {
  try {
    aprsNet.set(await aprsNetStatus());
  } catch {
    /* bisheriger Stand bleibt; das Ereignis hält ihn aktuell */
  }
}
settings.subscribe((s) => {
  const n = Number(s?.terminal?.max_entries);
  maxEntries = Number.isFinite(n) && n > 0
    ? Math.min(TRANSCRIPT_LIMIT_ENTRIES, Math.max(TRANSCRIPT_MIN_ENTRIES, Math.round(n)))
    : TRANSCRIPT_MAX_ENTRIES;
});
export const sessions = writable<Session[]>([]);
export const activeSession = writable<SessionId | null>(null);
/** Hat das Programmfenster den Fokus? (Lesemarke im Terminal) */
export const windowActive = writable(true);
export const monitorEntries = writable<MonitorEntry[]>([]);
/** Eingefrorene Anzeige des Monitors (Pause); `null` = live. Der Puffer sammelt weiter. */
export const monitorFrozen = writable<MonitorEntry[] | null>(null);
/** Rufzeichenfilter des Monitors (gilt für angedockte und Vollansicht). */
export const monitorFilter = writable("");
/** Läuft gerade ein pcap-Mitschnitt? */
export const capturing = writable(false);
export const view = writable<View>("terminal");
/** Aufgeschlagener Bereich in den Optionen. */
export const settingsPanel = writable<SettingsPanel>("station");
export const ports = writable<Record<PortId, PortStatus>>({});
/** Letzte Gerätemeldung je Port (nur Ports, deren Gerät etwas meldet); bei „Aus“ entfernt. */
export const portDevices = writable<Record<PortId, DeviceReport>>({});

/** Ports mit externem Modem: letzter gemeldeter Zustand; entfällt, wenn der Port nicht mehr bereit ist. */
export const portExtModem = writable<Record<PortId, ExtModemPortState>>({});

/** Soundkarten-Ports: Eingangspegel (dBFS), Kanal belegt, Senden; `at` = Eingang des letzten Pegels (ms). */
export interface PortAudioState {
  level: number;
  dcd: boolean;
  tx: boolean;
  at: number;
}
export const portAudio = writable<Record<PortId, PortAudioState>>({});
/** Soundkarte: zuletzt gemessene TXDelay je direkt gehörter Station, Schlüssel `peerKey(port, call)`; `at` in ms. */
export const peerTxDelay = writable<Record<string, { ms: number; at: number }>>({});
/**
 * Soundkarte: Empfang je direkt gehörter Station (Schlüssel `peerKey`): Qualität und Pegel des
 * letzten Rahmens, gleitendes Mittel der Qualität (`avg`, etwa die letzten 10 Rahmen).
 */
export const peerSignal = writable<Record<string, { quality: number; avg: number; level: number; at: number }>>({});
/** Soundkarte: Rahmen mit falscher Prüfsumme je Port seit Programmstart. */
export const portBadFrames = writable<Record<PortId, number>>({});
/** Soundkarte: mit FX.25 gehörte Rahmen je Port seit Programmstart, davon gerettete. */
export const portFx25 = writable<Record<PortId, { frames: number; rescued: number }>>({});
export const peerKey = (port: PortId, call: string): string => `${port}|${call.trim().toUpperCase().replace(/-0$/, "")}`;
/** Zähler über alle Frames (unabhängig von der Puffergröße). */
export const frameCount = writable({ tx: 0, rx: 0 });
export const lastError = writable<string | null>(null);

/** Nach dieser Zeit (ms) verschwindet die letzte Fehlermeldung aus der Statusleiste. */
export const ERROR_CLEAR_MS = 15_000;
let fehlerTimer: ReturnType<typeof setTimeout> | undefined;
lastError.subscribe((v) => {
  clearTimeout(fehlerTimer);
  if (v) fehlerTimer = setTimeout(() => lastError.set(null), ERROR_CLEAR_MS);
});

/** Verlauf je Sitzung; entsteht beim ersten Ereignis, auch vor `SessionOpened`. */
export const transcripts = writable<Record<SessionId, Entry[]>>({});
/** Zugestellte Sendungen als "Sitzung:Sendekennung" (kann vor dem `send`-Ergebnis eintreffen). */
export const delivered = writable<Record<string, true>>({});
export const unread = writable<Record<SessionId, number>>({});
/** Sitzungen der Mail-Automatik (Funk-Abgleich): ohne Ungelesen-Zähler und Hinweise, nicht gespeichert. */
export const mailSessions = writable<ReadonlySet<SessionId>>(new Set());
/** Letzte Dateiübertragung je Tab (Leiste über der Eingabe); entfällt mit „Schließen“. */
export const transfers = writable<Record<SessionId, TransferInfo>>({});
/**
 * Zweite, gleichzeitige Übertragung des Tabs in die Gegenrichtung (nur im hamterm-Modus:
 * Senden und Empfangen laufen parallel). `transfers` hält die zuerst gemeldete.
 */
export const transfersAlt = writable<Record<SessionId, TransferInfo>>({});

/** Mittlere Geschwindigkeit der Übertragung je Tab in Bytes/s (`null` = noch keine Messung). */
export const transferRates = writable<Record<SessionId, number | null>>({});
/** Geschwindigkeit der zweiten Übertragung (`transfersAlt`). */
export const transferRatesAlt = writable<Record<SessionId, number | null>>({});
/** Dauer der Datenphase (ms) einer beendeten Übertragung je Tab, für die Zusammenfassung. */
export const transferSpans = writable<Record<SessionId, number>>({});
/** Dauer der zweiten Übertragung (`transfersAlt`). */
export const transferSpansAlt = writable<Record<SessionId, number>>({});
/** Beginn der Datenphase je Tab und Platz (für die Geschwindigkeit). */
const rateStarts = new Map<string, RateStart>();
const ratePlatz = (id: SessionId, alt: boolean): string => `${id}${alt ? "b" : "a"}`;
/** Offene Bildkarte je Platz (wie `ratePlatz`) → Kennung des Eintrags. */
const bildKarten = new Map<string, number>();
let bildSeq = 0;

/** Bildkarte für diese Übertragung? hamterm-Empfang einer JPEG-Datei. */
function mitBildkarte(x: TransferInfo): boolean {
  return x.protocol === "hamterm" && x.direction === "rx" && /\.jpe?g$/i.test(x.name);
}

/** Bildkarte anlegen bzw. auf den Stand `x` bringen; beendet gibt den Platz frei. */
function bildKarte(id: SessionId, platz: string, x: TransferInfo): void {
  const uid = bildKarten.get(platz);
  if (uid === undefined) {
    if (!isActive(x.state)) return;
    const neu = ++bildSeq;
    bildKarten.set(platz, neu);
    addEntry(id, { k: "img", uid: neu, info: x, time: Date.now() });
  } else {
    transcripts.update((m) => ({
      ...m,
      [id]: (m[id] ?? []).map((e) => (e.k === "img" && e.uid === uid ? { ...e, info: x } : e)),
    }));
  }
  if (!isActive(x.state)) bildKarten.delete(platz);
}

/** Beide Übertragungen eines Tabs (erste zuerst), ohne leere. */
export function transferList(id: SessionId): TransferInfo[] {
  return [get(transfers)[id], get(transfersAlt)[id]].filter((x): x is TransferInfo => !!x);
}

/** Schließt die beendeten Übertragungsleisten eines Tabs (laufende bleiben). */
export function closeTransfer(id: SessionId): void {
  const frei = (m: Record<SessionId, TransferInfo>): Record<SessionId, TransferInfo> => {
    if (!m[id] || isActive(m[id].state)) return m;
    const { [id]: _w, ...rest } = m;
    return rest;
  };
  const ohneRate = (alt: boolean) => <T,>(m: Record<SessionId, T>): Record<SessionId, T> => {
    const info = get(alt ? transfersAlt : transfers)[id];
    if (info) return m;
    const { [id]: _w, ...rest } = m;
    return rest;
  };
  transfers.update(frei);
  transfersAlt.update(frei);
  transferRates.update(ohneRate(false));
  transferRatesAlt.update(ohneRate(true));
  transferSpans.update(ohneRate(false));
  transferSpansAlt.update(ohneRate(true));
}

/** Tabs mit stummgeschalteten Hinweisen (Hinweisfenster und Ton), nur solange der Tab offen ist. */
export const muted = writable<Record<SessionId, true>>({});

/** Schaltet Hinweisfenster und Ton für einen Tab stumm oder wieder ein. */
export function toggleMute(id: SessionId): void {
  muted.update((m) => {
    if (!m[id]) return { ...m, [id]: true };
    const { [id]: _w, ...rest } = m;
    return rest;
  });
}
export type TermStyle = "messenger" | "simple";

/** Globaler Terminal-Stil aus den Einstellungen; Unbekanntes gilt als Messenger. */
export function normalizeTermStyle(v: string | undefined | null): TermStyle {
  return v === "simple" ? "simple" : "messenger";
}

/** Stil je Tab, abweichend von der Einstellung; wird mit den Tabs für den nächsten Start gespeichert. */
export const termStyleOverride = writable<Record<SessionId, TermStyle>>({});

/** Schaltet den Stil eines Tabs um; entspricht er danach der Einstellung, entfällt die Abweichung. */
export function toggleTermStyle(id: SessionId, global: TermStyle): void {
  termStyleOverride.update((m) => {
    const jetzt = m[id] ?? global;
    const neu: TermStyle = jetzt === "simple" ? "messenger" : "simple";
    const { [id]: _w, ...rest } = m;
    return neu === global ? rest : { ...rest, [id]: neu };
  });
}

/** Text einer gesendeten Zeile, der ins Eingabefeld eines Tabs übernommen werden soll. */
export const recall = writable<{ id: SessionId; text: string; n: number } | null>(null);
let recallNr = 0;
export function recallCommand(id: SessionId, text: string): void {
  recall.set({ id, text, n: ++recallNr });
}

/** Strg+F im Terminal: Zähler, auf den der aktive Tab mit dem Öffnen der Suche reagiert. */
export const searchRequest = writable(0);

/** Nicht abgeschickte Eingabe je Sitzung. */
export const drafts = writable<Record<SessionId, string>>({});
/** Dialog „Neue Verbindung“; `remote` und `port` sind die Vorbelegung. */
/**
 * Sitzungen mit offener Entscheidung zu einem strittigen Schlüssel (Warteschlange).
 * Gezeigt wird der Dialog der aktiven Sitzung; „Später“ nimmt sie heraus, bis der Tab
 * wieder aktiviert wird oder sich Schlüssel bzw. Stufe ändern.
 */
export const keyPending = writable<SessionId[]>([]);
/**
 * Offene Entscheidung zu einem strittigen Schlüssel? Nicht bei fremdem
 * Grundrufzeichen: dort ist nichts gespeichert, der Hinweis steht im Verlauf.
 */
export function keyDecisionPending(sec: SecurityInfo | null | undefined): boolean {
  return sec?.trust === "disputed" && sec.call_mismatch !== true;
}
export function requestKeyDialog(id: SessionId): void {
  keyPending.update((l) => (l.includes(id) ? l : [...l, id]));
}
export function closeKeyDialog(id: SessionId): void {
  keyPending.update((l) => (l.includes(id) ? l.filter((x) => x !== id) : l));
}
/** Sitzung, deren Dialog „Schlüssel prüfen“ offen ist (Bestätigen aus dem Terminal). */
export const keyCheck = writable<SessionId | null>(null);
/** Öffnet die Schlüsselprüfung; ein strittiger Schlüssel geht immer in den Warnungsdialog. */
export function openKeyCheck(id: SessionId): void {
  const sec = get(sessions).find((s) => s.id === id)?.hamterm?.security;
  if (sec?.call_mismatch) return;
  if (keyDecisionPending(sec)) requestKeyDialog(id);
  else keyCheck.set(id);
}
/** `path` belegt den Pfad vor (sonst der gespeicherte Pfad des Kontakts); mit `replace` übernimmt die neue Verbindung
 *  diesen (getrennten) Tab samt Verlauf; `profile` belegt „Von“ vor (Unterkonfiguration der bisherigen Sitzung). */
export const dialog = writable<{ open: boolean; remote: string; port?: number; path?: string; replace?: SessionId; profile?: number }>({
  open: false,
  remote: "",
});
/** Sprung in die Stationsansicht: Station anzeigen oder (mit `create`) neu anlegen. */
/** `template`: beim Anlegen Felder aus diesem Eintrag vorbelegen (z. B. andere SSID derselben Station); `path`: Pfad vorbelegen. */
export const stationFocus = writable<{ call: string; create?: boolean; template?: Station; path?: string } | null>(null);
/** Rufzeichenfilter des Verbindungsprotokolls. */
export const logCallFilter = writable("");
/** Zähler, der steigt, wenn sich das Verbindungsprotokoll ändert (Sitzung geöffnet oder getrennt). */
export const logTick = writable(0);
/** Kurzer Hinweis (z. B. eingehende Verbindung), verschwindet von selbst. */
export const notice = writable<{ key: string; vars: Record<string, string> } | null>(null);

let noticeTimer: ReturnType<typeof setTimeout> | undefined;
export function showNotice(key: string, vars: Record<string, string> = {}): void {
  notice.set({ key, vars });
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => notice.set(null), 6000);
}

/** Farbschema ist genau "system" | "light" | "dark"; das frühere "auto" und Unbekanntes wird zu "system". */
export function normalizeTheme(theme: string): "system" | "light" | "dark" {
  return theme === "light" || theme === "dark" ? theme : "system";
}

// ---- Einstellungen: zentrales Speichern ----
// Alle Stellen, die Einstellungen ändern (Optionen, Titelleiste, Monitor), gehen
// über `changeSettings`. Die Änderung gilt sofort im Store; gespeichert wird
// nacheinander, und es gewinnt immer der neueste Stand (ein älterer Stand wird
// nie nach einem neueren geschrieben). Scheitert das Speichern, springt der Store
// auf den zuletzt erfolgreich gespeicherten Stand zurück und ein Hinweis erscheint.
let committed: Settings | null = null;
let version = 0;
let savedVersion = 0;
let failedUpTo = 0;
let openSaves = 0;
let tail: Promise<unknown> = Promise.resolve();

/** Übernimmt vom Backend geladene Einstellungen als gespeicherten Stand. */
export function loadSettings(s: Settings): void {
  const n = { ...s, ui: { ...s.ui, theme: normalizeTheme(s.ui.theme) } };
  committed = n;
  settings.set(n);
}

/** Zusätze beim Speichern: `radioLogin` (Anmeldung am Box-Kontakt) und `onError` (Fehlertext statt allgemeinem Hinweis). */
export interface ChangeOptions {
  radioLogin?: RadioLogin;
  onError?: (message: string) => void;
}

/** Ändert die Einstellungen und speichert sie; `true`, wenn der Stand gespeichert wurde. */
export function changeSettings(f: (s: Settings) => Settings, opts?: ChangeOptions): Promise<boolean> {
  const cur = get(settings);
  if (!cur) return Promise.resolve(false);
  // Läuft nichts, ist der Store der zuletzt gespeicherte Stand.
  if (openSaves === 0) committed = cur;
  settings.set(f(cur));
  const mine = ++version;
  openSaves++;
  const run = tail.then(async (): Promise<boolean> => {
    try {
      if (mine > savedVersion) {
        const snap = get(settings);
        const snapVersion = version;
        try {
          const aprsCallBefore = aprsOwnCall(committed);
          if (snap) await (opts?.radioLogin ? saveSettings(snap, opts.radioLogin) : saveSettings(snap));
          committed = snap;
          savedVersion = snapVersion;
          // Anderes APRS-Rufzeichen (Unterkonfiguration, SSID): dessen Nachrichten holen.
          if (aprsOwnCall(snap) !== aprsCallBefore) void loadAprsMessages();
        } catch (e) {
          // Alles, was bis jetzt geändert wurde, wird verworfen.
          settings.set(committed);
          savedVersion = failedUpTo = version;
          const msg = errText(e);
          if (opts?.onError) opts.onError(msg);
          else showNotice("notice_settings_save_failed", { error: msg });
        }
      }
      return mine > failedUpTo;
    } finally {
      openSaves--;
    }
  });
  tail = run;
  return run;
}

/** Sitzung, die aktiv werden soll, sobald ihr `SessionOpened` eintrifft. */
let pendingActive: SessionId | null = null;
/** Neue Sitzung, die einen Tab ersetzt: an dessen Stelle einreihen (Kennung → Index). */
const pendingPlace = new Map<SessionId, number>();

let cmdSeq = 0;

export const connectedCount = derived(
  sessions,
  ($s) => $s.filter((x) => x.state !== "Disconnected").length,
);

function kappen(l: Entry[]): Entry[] {
  return l.length > maxEntries ? l.slice(l.length - maxEntries) : l;
}

function addEntry(id: SessionId, e: Entry): void {
  const l = mitLesemarke(id, get(transcripts)[id] ?? []);
  transcripts.update((m) => ({ ...m, [id]: kappen([...l, e]) }));
}

/** Tab, der gerade im Blick ist: Fenster aktiv, Ansicht Terminal, Tab gewählt; sonst `null`. */
const imBlick = derived([windowActive, view, activeSession], ([$w, $v, $a]) => ($w && $v === "terminal" ? $a : null));
/** Sitzungen, deren Lesemarke in dieser Abwesenheit schon gesetzt ist. */
const markiert = new Set<SessionId>();
imBlick.subscribe((id) => {
  if (id !== null) markiert.delete(id);
});

/**
 * Vor neuem Text: Ist der Tab nicht im Blick, kommt beim ersten Mal die Lesemarke ans
 * bisherige Ende (eine frühere entfällt). Sonst bleibt der Verlauf, wie er ist.
 */
function mitLesemarke(id: SessionId, l: Entry[]): Entry[] {
  if (get(imBlick) === id || markiert.has(id)) return l;
  markiert.add(id);
  if (!l.length) return l;
  const ende = l.length - 1;
  return l.map((e, i) => {
    if (i === ende) return { ...e, read: e.k === "out" ? e.text.length : 0, readAt: Date.now() };
    if (e.read === undefined) return e;
    const { read: _weg, readAt: _zeit, ...rest } = e;
    return rest as Entry;
  });
}

/** Kennung eines Schlüssels für den Vergleich zweier Blöcke ("" = Klartext). */
function encId(e: EncryptionInfo | undefined): string {
  return e ? `${e.method}:${e.group_id ?? ""}` : "";
}

/**
 * `b` setzt den Ausgabeblock `a` fort: beide Ausgabe mit gleicher Kennzeichnung (nur wegen
 * der Blockgröße getrennt). Im Messenger-Stil schließen solche Blöcke nahtlos an.
 */
export function sameOutBlock(a: Entry | undefined, b: Entry | undefined): boolean {
  return (
    a?.k === "out" &&
    b?.k === "out" &&
    !!a.unverified === !!b.unverified &&
    encId(a.enc) === encId(b.enc) &&
    !!a.unenc === !!b.unenc
  );
}

/** Hängt Ausgabe an; Blöcke bleiben begrenzt (Trennung bevorzugt an Zeilenenden). */
function appendOut(l: Entry[], text: string, unverified = false, enc?: EncryptionInfo, unenc = false): Entry[] {
  const out = l.slice();
  let rest = text;
  // Nicht bestätigter, verschlüsselter (je Schlüssel) und gewarnter Text bekommt eigene
  // Blöcke: die Kennzeichnung gilt immer für den ganzen Block.
  const jetzt = Date.now();
  const neu = (): Extract<Entry, { k: "out" }> => {
    const e: Extract<Entry, { k: "out" }> = { k: "out", text: "", time: jetzt, at: [] };
    if (unverified) e.unverified = true;
    if (enc) e.enc = enc;
    if (unenc) e.unenc = true;
    return e;
  };
  // Muster mit derselben Kennzeichnung wie die neue Ausgabe (für den Vergleich).
  const muster = neu();
  // Angefangene Zeile und letzte Uhrzeit des Blocks davor gelten im neuen Block weiter.
  const davor = out[out.length - 1];
  const weiter = davor?.k === "out" && sameOutBlock(davor, muster) ? davor : null;
  let zeilenanfang = !weiter || weiter.text === "" || weiter.text.endsWith("\n");
  let zuletzt = weiter ? (weiter.at?.[weiter.at.length - 1]?.[1] ?? weiter.time) : null;
  /** Uhrzeiten des Blocks nach dem Anhängen von `stueck` an Stelle `base`. */
  const stempeln = (at: LineTime[], stueck: string, base: number): LineTime[] => {
    let i = zeilenanfang ? 0 : stueck.indexOf("\n") + 1;
    const offen = zeilenanfang || i > 0;
    zeilenanfang = stueck.endsWith("\n");
    // Leerzeilen bekommen keine Uhrzeit, sondern der Text danach.
    while (i < stueck.length && stueck[i] === "\n") i++;
    if (!offen || i >= stueck.length) return at;
    // Dieselbe Sekunde nicht wiederholen.
    if (zuletzt !== null && Math.floor(zuletzt / 1000) === Math.floor(jetzt / 1000)) return at;
    zuletzt = jetzt;
    return [...at, [base + i, jetzt]];
  };
  while (rest.length > 0) {
    const letzter = out[out.length - 1];
    const gleich = sameOutBlock(letzter, muster);
    const platz = gleich && letzter.k === "out" ? BLOCK_MAX_CHARS - letzter.text.length : 0;
    if (letzter && letzter.k === "out" && gleich && platz > 0) {
      let n = Math.min(platz, rest.length);
      if (n < rest.length) {
        const nl = rest.lastIndexOf(String.fromCharCode(10), n - 1);
        if (nl >= 0) n = nl + 1;
      }
      const stueck = rest.slice(0, n);
      out[out.length - 1] = { ...letzter, text: letzter.text + stueck, at: stempeln(letzter.at ?? [[0, letzter.time]], stueck, letzter.text.length) };
      rest = rest.slice(n);
      if (rest.length > 0) out.push(neu());
    } else {
      out.push(neu());
    }
  }
  return kappen(out);
}

function bekannt(id: SessionId): boolean {
  return id in get(transcripts) || get(sessions).some((s) => s.id === id);
}

/** `reveal`: Pfad einer gespeicherten Datei; die Zeile bietet dann „Ordner öffnen“. */
function addSys(id: SessionId, key: string, vars?: Record<string, string>, warn = false, reveal?: string): void {
  addEntry(id, reveal ? { k: "sys", key, vars, warn, time: Date.now(), reveal } : { k: "sys", key, vars, warn, time: Date.now() });
}

/** Eigener Befehl im Verlauf; liefert die Kennung zum späteren Zuordnen der Sendekennung. */
export function addCommand(id: SessionId, text: string): number {
  const uid = ++cmdSeq;
  addEntry(id, { k: "cmd", uid, text, send: null, time: Date.now() });
  return uid;
}

export function setCommandSend(id: SessionId, uid: number, send: number): void {
  if (!bekannt(id)) return;
  transcripts.update((m) => ({
    ...m,
    [id]: (m[id] ?? []).map((e) => (e.k === "cmd" && e.uid === uid ? { ...e, send } : e)),
  }));
}

/** Senden gescheitert: Befehl als fehlgeschlagen markieren, Meldung anfügen. */
export function addSendError(id: SessionId, uid: number, error: string): void {
  if (!bekannt(id)) return;
  transcripts.update((m) => ({
    ...m,
    [id]: (m[id] ?? []).map((e) => (e.k === "cmd" && e.uid === uid ? { ...e, failed: true } : e)),
  }));
  addSys(id, "sys_senderr", { error }, true);
}

/** Stellt einen nicht gesendeten Entwurf wieder her, wenn das Feld inzwischen leer ist. */
export function restoreDraft(id: SessionId, text: string): void {
  if (!get(sessions).some((s) => s.id === id)) return;
  drafts.update((d) => (d[id] ? d : { ...d, [id]: text }));
}

/** Macht eine Sitzung aktiv; existiert sie noch nicht, geschieht das mit ihrem `SessionOpened`. */
export function activateWhenOpen(id: SessionId): void {
  if (get(sessions).some((s) => s.id === id)) {
    pendingActive = null;
    selectSession(id);
  } else {
    pendingActive = id;
  }
}

/** Zurück im Terminal: der sichtbare Tab ist gelesen. */
view.subscribe((v) => {
  if (v !== "terminal") return;
  const id = get(activeSession);
  if (id !== null && id !== undefined) unread.update((u) => (u[id] ? { ...u, [id]: 0 } : u));
});

/** Letzter empfangener Frame je Port (ms seit 1970), für die Empfangsanzeige der Ports. */
export const lastRx = writable<Record<number, number>>({});

/** Grobe Uhr (alle 15 s) für „zuletzt empfangen vor …“. */
export const clock = readable(Date.now(), (set) => {
  const t = setInterval(() => set(Date.now()), 15_000);
  return () => clearInterval(t);
});

/** Ungelesene Terminal-Ausgaben aller Tabs (Zähler in der linken Leiste). */
export const terminalUnread = derived(unread, (u) => Object.values(u).reduce((a, n) => a + n, 0));

/** Verschiebt einen Tab an die Stelle `to` (0 = ganz links); die Reihenfolge wird mit den Tabs gespeichert. */
export function moveSession(id: SessionId, to: number): void {
  sessions.update((l) => {
    const von = l.findIndex((s) => s.id === id);
    if (von < 0) return l;
    const ziel = Math.max(0, Math.min(to, l.length - 1));
    if (ziel === von) return l;
    const neu = l.slice();
    const [s] = neu.splice(von, 1);
    neu.splice(ziel, 0, s);
    return neu;
  });
}

/** Aktiviert einen Tab und markiert ihn als gelesen. */
export function selectSession(id: SessionId): void {
  activeSession.set(id);
  unread.update((u) => (u[id] ? { ...u, [id]: 0 } : u));
  // Strittiger Schlüssel ohne Entscheidung: beim Aktivieren des Tabs erneut fragen.
  if (keyDecisionPending(get(sessions).find((s) => s.id === id)?.hamterm?.security)) requestKeyDialog(id);
}

/** Suche nach der Software-Kennung je Sitzung. */
const softwareScans = new Map<SessionId, SoftwareScan>();
function scanSoftware(id: SessionId, f: (s: SoftwareScan) => void): void {
  const sitzung = get(sessions).find((s) => s.id === id);
  if (!sitzung) return;
  let scan = softwareScans.get(id);
  if (!scan) softwareScans.set(id, (scan = new SoftwareScan()));
  f(scan);
  const software = scan.found;
  if ((sitzung.software ?? null) !== software) mapSession(id, (s) => ({ ...s, software }));
}

function dropSession(id: SessionId): void {
  softwareScans.delete(id);
  const ohne = <T>(m: Record<number, T>): Record<number, T> => {
    const { [id]: _w, ...rest } = m;
    return rest;
  };
  sessions.update((l) => l.filter((s) => s.id !== id));
  delivered.update((d) =>
    Object.fromEntries(Object.entries(d).filter(([k]) => !k.startsWith(`${id}:`))) as Record<string, true>,
  );
  transcripts.update(ohne);
  unread.update(ohne);
  drafts.update(ohne);
  muted.update(ohne);
  termStyleOverride.update(ohne);
  transfers.update(ohne);
  transfersAlt.update(ohne);
  transferRates.update(ohne);
  transferRatesAlt.update(ohne);
  transferSpans.update(ohne);
  transferSpansAlt.update(ohne);
  rateStarts.delete(ratePlatz(id, false));
  rateStarts.delete(ratePlatz(id, true));
  bildKarten.delete(ratePlatz(id, false));
  bildKarten.delete(ratePlatz(id, true));
}

/** Schließt einen Tab (ohne Trennen); der Nachbar wird aktiv. */
export function closeSession(id: SessionId): void {
  const l = get(sessions);
  const i = l.findIndex((s) => s.id === id);
  if (get(activeSession) === id) {
    const rest = l.filter((s) => s.id !== id);
    activeSession.set(rest.length ? rest[Math.min(i, rest.length - 1)].id : null);
  }
  forgetHistory(id);
  forgetReading(id);
  closeKeyDialog(id);
  dropSession(id);
}

/** Neu verbinden: Verlauf der alten Sitzung wandert in die neue, der alte Tab verschwindet. */
export function replaceSession(oldId: SessionId, newId: SessionId): void {
  tabUebergeben(oldId, newId);
  activateWhenOpen(newId);
}

/**
 * Getrennter Tab, der eine eingehende Verbindung aufnimmt: gleiche Gegenstelle (genau dieses
 * Rufzeichen mit SSID, direkt gesprochen, nicht über Knoten) an dasselbe eigene Rufzeichen
 * (Grundrufzeichen). Bei mehreren der am weitesten rechts stehende.
 */
function tabFuerAnruf(id: SessionId, local: string, remote: string): Session | undefined {
  const basis = (c: string) => c.trim().toUpperCase().split("-")[0];
  return get(sessions)
    .filter(
      (s) =>
        s.id !== id &&
        s.state === "Disconnected" &&
        basis(s.local) === basis(local) &&
        gleichesRufzeichen(s.remote, remote) &&
        gleichesRufzeichen(target(s), remote),
    )
    .at(-1);
}

/** Verlauf, Entwurf und Stelle eines Tabs gehen an eine neue Sitzung über; der alte Tab verschwindet. */
function tabUebergeben(oldId: SessionId, newId: SessionId): void {
  // Zustellstatus der alten Befehle einfrieren: Ihre Sendekennungen gehören
  // zur alten Sitzung und würden unter der neuen falsch nachgeschlagen.
  const alt = einfrieren(oldId, get(transcripts)[oldId] ?? []);
  transcripts.update((m) => ({ ...m, [newId]: kappen([...alt, ...(m[newId] ?? [])]) }));
  if (get(muted)[oldId]) muted.update((m) => ({ ...m, [newId]: true }));
  const stil = get(termStyleOverride)[oldId];
  if (stil) termStyleOverride.update((m) => ({ ...m, [newId]: stil }));
  moveHistory(oldId, newId);
  const entwurf = get(drafts)[oldId];
  if (entwurf && !get(drafts)[newId]) drafts.update((d) => ({ ...d, [newId]: entwurf }));
  // Der neue Tab nimmt die Stelle des alten ein (nicht ganz rechts).
  const stelle = get(sessions).findIndex((s) => s.id === oldId);
  if (get(activeSession) === oldId) {
    const rest = get(sessions).filter((s) => s.id !== oldId);
    activeSession.set(rest.length ? rest[0].id : null);
  }
  dropSession(oldId);
  if (stelle >= 0) {
    if (get(sessions).some((s) => s.id === newId)) moveSession(newId, stelle);
    else pendingPlace.set(newId, stelle);
  }
}

/** Gespeicherter Stand der offenen Tabs (Format der Datei `tabs.json`). */
export interface TabsSnapshot {
  v: 1;
  saved_ms: number;
  /** Index des aktiven Tabs in `tabs`, sonst `null`. */
  active: number | null;
  tabs: SavedTab[];
}

export interface SavedTab {
  local: string;
  remote: string;
  port: PortId;
  via: string[];
  incoming: boolean;
  hops: string[];
  /** Verbindung über einen Pfad: Ziel und Pfad (für „Neu verbinden“). */
  path?: { target: string; path: string };
  draft: string;
  entries: Entry[];
  /** Anzeigestil des Tabs, nur wenn er von der Einstellung abweicht. */
  style?: TermStyle;
}

/** Zustellstatus gesendeter Zeilen fest eintragen (die Sendekennungen gelten nur für die Sitzung). */
function einfrieren(id: SessionId, l: Entry[]): Entry[] {
  const zugestellt = get(delivered);
  return l.map((e): Entry =>
    e.k === "cmd" && e.acked === undefined
      ? { ...e, send: null, acked: e.send !== null && zugestellt[`${id}:${e.send}`] === true }
      : e,
  );
}

/** Schnappschuss aller offenen Tabs für den nächsten Start. */
export function tabsSnapshot(now = Date.now()): TabsSnapshot {
  const mail = get(mailSessions);
  const l = get(sessions).filter((s) => !mail.has(s.id));
  const tr = get(transcripts);
  const dr = get(drafts);
  const stile = get(termStyleOverride);
  const akt = get(activeSession);
  const i = l.findIndex((s) => s.id === akt);
  return {
    v: 1,
    saved_ms: now,
    active: i >= 0 ? i : null,
    tabs: l.map((s) => ({
      local: s.local,
      remote: s.remote,
      port: s.port,
      via: s.via,
      incoming: s.incoming,
      hops: s.hops,
      ...(s.path ? { path: { target: s.path.target, path: s.path.path } } : {}),
      draft: dr[s.id] ?? "",
      entries: einfrieren(s.id, tr[s.id] ?? []),
      ...(stile[s.id] ? { style: stile[s.id] } : {}),
    })),
  };
}

const istText = (v: unknown): v is string => typeof v === "string";
const istTextListe = (v: unknown): v is string[] => Array.isArray(v) && v.every(istText);

function eintragOk(e: unknown): e is Entry {
  if (!e || typeof e !== "object") return false;
  const x = e as Record<string, unknown>;
  if (typeof x.time !== "number") return false;
  if (x.k === "out") return istText(x.text) && (x.at === undefined || (Array.isArray(x.at) && x.at.every((a) => Array.isArray(a) && typeof a[0] === "number" && typeof a[1] === "number")));
  if (x.k === "cmd") return istText(x.text) && typeof x.uid === "number";
  if (x.k === "sys") return istText(x.key);
  return false;
}

/** Kennungen wiederhergestellter Tabs: negativ, damit sie nie mit Sitzungen der Engine kollidieren. */
let restoredSeq = 0;

/**
 * Stellt gespeicherte Tabs als getrennte Tabs wieder her (vor bereits offenen).
 * Unbrauchbares wird übersprungen. Liefert die Zahl der Tabs.
 */
export function restoreTabs(json: string): number {
  let d: unknown;
  try {
    d = JSON.parse(json);
  } catch {
    return 0;
  }
  const snap = d as Partial<TabsSnapshot> | null;
  if (!snap || snap.v !== 1 || !Array.isArray(snap.tabs)) return 0;
  const neu: Session[] = [];
  const verlauf: Record<SessionId, Entry[]> = {};
  const entwurf: Record<SessionId, string> = {};
  const stil: Record<SessionId, TermStyle> = {};
  let aktiv: SessionId | null = null;
  snap.tabs.forEach((t, i) => {
    if (!t || !istText(t.local) || !istText(t.remote) || typeof t.port !== "number") return;
    const id = --restoredSeq;
    // Frühere Versionen hängten bei jedem Neustart „Tab wiederhergestellt“ an: diese Zeilen fallen weg.
    const entries = (Array.isArray(t.entries) ? t.entries : [])
      .filter(eintragOk)
      .filter((e) => !(e.k === "sys" && e.key === "sys_restored"))
      .map((e): Entry => (e.k === "cmd" ? { ...e, send: null, acked: e.acked ?? false } : e));
    for (const e of entries) if (e.k === "cmd" && e.uid > cmdSeq) cmdSeq = e.uid;
    neu.push({
      id,
      local: t.local,
      remote: t.remote,
      port: t.port,
      via: istTextListe(t.via) ? t.via : [],
      incoming: t.incoming === true,
      ssidAuto: false,
      state: "Disconnected",
      reason: null,
      stats: null,
      since: null,
      hops: istTextListe(t.hops) ? t.hops : [],
      peer: null,
      peerBusy: false,
      hamterm: null,
      ...(t.path && istText(t.path.target) && istText(t.path.path)
        ? { path: { target: t.path.target, path: t.path.path, step: 0, total: 0, state: { kind: "Done" as const } } }
        : {}),
    });
    verlauf[id] = kappen(entries);
    if (istText(t.draft) && t.draft) entwurf[id] = t.draft;
    if (t.style === "simple" || t.style === "messenger") stil[id] = t.style;
    if (snap.active === i) aktiv = id;
  });
  if (!neu.length) return 0;
  sessions.update((l) => [...neu, ...l]);
  transcripts.update((m) => ({ ...m, ...verlauf }));
  drafts.update((m) => ({ ...m, ...entwurf }));
  termStyleOverride.update((m) => ({ ...m, ...stil }));
  if (aktiv !== null && get(activeSession) === null) activeSession.set(aktiv);
  return neu.length;
}

/** Setzt den Terminal-Zustand zurück (Tests). */
export function resetTerminal(): void {
  sessions.set([]);
  mailSessions.set(new Set());
  activeSession.set(null);
  transcripts.set({});
  delivered.set({});
  keyCheck.set(null);
  unread.set({});
  drafts.set({});
  muted.set({});
  termStyleOverride.set({});
  keyPending.set([]);
  transfers.set({});
  transfersAlt.set({});
  transferRates.set({});
  transferRatesAlt.set({});
  transferSpans.set({});
  transferSpansAlt.set({});
  rateStarts.clear();
  bildKarten.clear();
  recall.set(null);
  dialog.set({ open: false, remote: "" });
  notice.set(null);
  pendingActive = null;
  pendingPlace.clear();
  softwareScans.clear();
}

// ---- hamterm-Gegenstelle ----

/** JSON-Schlüssel der Stationsdaten → Bezeichnung (i18n-Schlüssel der Stationsansicht). */
const PEER_FIELD_KEYS: Record<string, string> = {
  name: "sv_f_name",
  qth: "sv_f_qth",
  locator: "sv_f_loc",
  email: "sv_f_email",
  website: "sv_f_web",
  note: "sv_f_notes",
};

/** Wer sich für Verzeichnisänderungen interessiert (Stationscache, offene Stationsliste; direkter Import wäre zyklisch). */
let directoryListeners: ((call: string) => void)[] = [];
/** Meldet Verzeichnisänderungen an `cb`; liefert die Abmeldung. */
export function onDirectoryChanged(cb: (call: string) => void): () => void {
  directoryListeners = [...directoryListeners, cb];
  return () => {
    directoryListeners = directoryListeners.filter((f) => f !== cb);
  };
}

function fieldList(changed: string[]): string {
  const tr = get(t);
  return changed.map((k) => (PEER_FIELD_KEYS[k] ? tr(PEER_FIELD_KEYS[k]) : k)).join(", ");
}

function peerResult(id: SessionId, call: string, o: PeerInfoOutcome): void {
  mapSession(id, (s) => ({ ...s, peerBusy: false }));
  switch (o.kind) {
    case "Merged":
      if (o.created) {
        addSys(id, "sys_peer_created", { entry: o.entry, fields: fieldList(o.changed) });
        void pfadNachtragen(id, call, o.entry);
      }
      else if (o.changed.length) addSys(id, "sys_peer_merged", { call, fields: fieldList(o.changed) });
      else addSys(id, "sys_peer_current", { call });
      directoryListeners.forEach((f) => {
        f(call);
        f(o.entry);
      });
      break;
    case "NoAnswer":
      addSys(id, "sys_peer_noanswer", { call }, true);
      break;
    case "Unreadable":
      addSys(id, "sys_peer_unreadable", { call }, true);
      break;
    case "Empty":
      addSys(id, "sys_peer_empty", { call });
      break;
    case "Failed":
      addSys(id, "sys_peer_failed", { call, message: o.message }, true);
      break;
  }
}

/**
 * Neu angelegter Kontakt (Stationsdaten abgeholt): den Pfad der Sitzung eintragen, wie beim
 * Übernehmen über das Formular; Knoten des Pfads werden Digi-Kontakte.
 */
async function pfadNachtragen(id: SessionId, call: string, entry: string): Promise<void> {
  const s = get(sessions).find((x) => x.id === id);
  if (!s || !gleichesRufzeichen(target(s), call)) return;
  const path = sessionPath(s);
  if (!path) return;
  try {
    const st = (await stationInfo(entry)).station;
    if (!st || st.path) return;
    const saved = await saveStation({ ...st, path }, st.call);
    if (saved.path) {
      const andere = await ensurePathContacts(saved.call, saved.path);
      if (andere.length) showNotice("sf_path_note", { calls: andere.map((x) => x.call).join(", ") });
    }
    addSys(id, "sys_peer_path", { entry: saved.call, path: saved.path ?? path });
    directoryListeners.forEach((f) => f(saved.call));
  } catch (e) {
    addSys(id, "sys_peer_path_failed", { entry, message: errText(e) }, true);
  }
}

/** Fordert die Stationsdaten der hamterm-Gegenstelle an; Fehler erscheinen als Systemzeile. */
export async function requestPeerInfo(id: SessionId, call: string): Promise<void> {
  mapSession(id, (s) => ({ ...s, peerBusy: true }));
  addSys(id, "sys_peer_req", { call });
  try {
    await fetchPeerInfo(id);
  } catch (e) {
    mapSession(id, (s) => ({ ...s, peerBusy: false }));
    addSys(id, "sys_peer_failed", { call, message: errText(e) }, true);
  }
}

function mapSession(id: SessionId, f: (s: Session) => Session): void {
  sessions.update((l) => l.map((s) => (s.id === id ? f(s) : s)));
}

/** hamterm-Modus: Stand merken, Systemzeilen beim Wechsel nach aktiv bzw. von aktiv nach aus. */
function hamtermEvent(id: SessionId, info: HamtermInfo): void {
  const alt = get(sessions).find((s) => s.id === id)?.hamterm;
  const vorher = alt?.state ?? "off";
  // Das Abzeichen „Modus beendet (nicht bestätigt)“ bleibt, bis der Modus wieder aktiv ist.
  mapSession(id, (s) => ({ ...s, hamterm: info, hmEndedUnverified: info.state === "active" ? false : s.hmEndedUnverified }));
  const sec = info.security;
  const vor = alt?.security;
  // Nach Inhalt, nicht nur beim ersten Auftreten: anderer Schlüssel oder andere Stufe.
  if (sec && (!vor || vor.peer_pubkey !== sec.peer_pubkey || vor.trust !== sec.trust)) {
    // Fremdes Grundrufzeichen: der Hinweis „Schlüssel nicht gespeichert …“ kommt als Meldung
    // `CallMismatch`; keine Zeile „anderer Schlüssel“ und kein Warnungsdialog.
    if (!sec.call_mismatch) addSys(id, `sys_sec_${sec.trust}`, { call: sec.peer_call, fp: sec.peer_fingerprint }, sec.trust === "disputed");
    if (sec.keychange && (!vor || vor.peer_pubkey !== sec.peer_pubkey)) addSys(id, "sys_sec_keychange", { call: sec.peer_call });
    // Strittiger Schlüssel: Warnungsdialog öffnen (Entscheidung nie still).
    if (keyDecisionPending(sec)) requestKeyDialog(id);
  }
  // Keine offene Entscheidung mehr (entschieden, Modus beendet): Eintrag aus der Warteschlange.
  if (!keyDecisionPending(sec)) closeKeyDialog(id);
  // Neue Anfrage der Gegenstelle zur Verschlüsselung: im Verlauf festhalten (Dialog im Terminal).
  const req = sec?.enc_request;
  if (sec && req && !vor?.enc_request) {
    if (req.method === "group") addSys(id, "sys_enc_request_group", { call: sec.peer_call, group: req.group ?? "" });
    else addSys(id, "sys_enc_request_station", { call: sec.peer_call });
    // Auch auf einem anderen Tab sichtbar: die Rückfrage hat eine Frist (60 s).
    if (get(activeSession) !== id) showNotice("notice_enc_request", { call: sec.peer_call });
  }
  if (info.state === "active" && vorher !== "active") addSys(id, "sys_hmode_on");
  else if (info.state === "off" && vorher === "active") {
    if (info.reason) addSys(id, "sys_hmode_off", { reason: info.reason });
    else addSys(id, "sys_hmode_off_plain");
  }
}

/** Systemzeilen zu den Meldungen des Modus mit Signatur (keine Geheimnisse). */
function hamtermNote(id: SessionId, n: HamtermNote): void {
  switch (n.kind) {
    case "BlocksMissing":
      addSys(id, "sys_hm_blocks_missing", { n: String(n.count) }, true);
      break;
    case "EndedUnverified":
      mapSession(id, (s) => ({ ...s, hmEndedUnverified: true }));
      addSys(id, "sys_hm_ended_unverified", undefined, true);
      break;
    case "UnreadableBlock":
      addSys(id, "sys_hm_unreadable", undefined, true);
      break;
    case "SecUnreadable":
      addSys(id, "sys_hm_sec_unreadable", undefined, true);
      break;
    case "CallMismatch":
      addSys(id, "sys_hm_call_mismatch", { declared: n.declared, seen: n.seen }, true);
      break;
    case "SeenAs":
      addSys(id, "sys_hm_seen_as", { seen: n.seen });
      break;
    case "NoSignature":
      addSys(id, "sys_hm_no_signature", undefined, true);
      break;
    case "EncOn":
      if (n.encryption.method === "group") addSys(id, "sys_enc_on_group", { by: n.by, group: n.encryption.group ?? "" });
      else addSys(id, "sys_enc_on_station", { by: n.by });
      break;
    case "EncOff":
      addSys(id, "sys_enc_off", { by: n.by }, true);
      break;
    case "EncEnded":
      addSys(id, "sys_enc_ended", undefined, true);
      break;
    case "EncRefused":
      // Grund als Schlüssel `reason_enc_<n>` (Übersetzung in der Anzeige).
      addSys(id, "sys_enc_refused", { reason: `enc_${n.reason}` }, true);
      break;
    case "SecDiscarded":
      addSys(id, "sys_enc_discarded", undefined, true);
      break;
    case "UnencryptedFile":
      addSys(id, "sys_enc_unencrypted_file", undefined, true);
      break;
    case "FileTxPaused":
      addSys(id, "sys_enc_file_paused", undefined, true);
      break;
  }
}

/**
 * Bilanz einer fertigen Übertragung für die Abschlusszeile: `size` (übertragene
 * Nutzbytes seit Beginn der Datenphase) und `time` (Dauer, ab 1 s mit mittlerer
 * Rate, z. B. „1 min 52 s (110 B/s)“; darunter „< 1 s“ ohne Rate).
 */
export function transferSummary(start: RateStart, done: number, now: number): Record<string, string> {
  const bytes = Math.max(0, done - start.done);
  const ms = Math.max(0, now - start.t);
  const r = rate(start, done, now);
  return { size: formatBytes(bytes), time: r === null ? "< 1 s" : `${formatSpan(ms)} (${formatRate(r)})` };
}

/** Übertragung: Zustand für die Leiste, Systemzeilen bei Beginn und Ende. */
function transferEvent(id: SessionId, x: TransferInfo): void {
  // Platz wählen: gleiche Richtung wie ein belegter Platz → dort; sonst der erste, wenn frei
  // oder beendet; sonst (andere Richtung läuft noch, hamterm-Modus) der zweite.
  const erste = get(transfers)[id];
  const zweite = get(transfersAlt)[id];
  const alt = erste?.direction === x.direction ? false : zweite?.direction === x.direction ? true : !!erste && isActive(erste.state);
  const vorher = alt ? zweite : erste;
  (alt ? transfersAlt : transfers).update((m) => ({ ...m, [id]: x }));
  const raten = alt ? transferRatesAlt : transferRates;
  const dauern = alt ? transferSpansAlt : transferSpans;
  const platz = ratePlatz(id, alt);
  // Geschwindigkeit: gemessen ab dem ersten Ereignis der Datenphase.
  const jetzt = Date.now();
  let bilanz: Record<string, string> | null = null;
  if (x.state === "waiting" || (x.state === "running" && vorher?.state !== "running")) {
    rateStarts.delete(platz);
    if (x.state === "running") rateStarts.set(platz, { t: jetzt, done: x.done });
    raten.update((m) => ({ ...m, [id]: null }));
    dauern.update((m) => {
      const { [id]: _w, ...rest } = m;
      return rest;
    });
  } else {
    const start = rateStarts.get(platz);
    // Abschlusszeile: übertragene Nutzbytes, Dauer und mittlere Rate der Datenphase.
    if (x.state === "done" && start) bilanz = transferSummary(start, x.done, jetzt);
    if (start) {
      const r = rate(start, x.done, jetzt);
      // Nach dem Ende bleibt die letzte Messung stehen, falls es zu kurz war.
      if (r !== null || x.state === "running") raten.update((m) => ({ ...m, [id]: r }));
    }
    if (!isActive(x.state)) {
      if (start) dauern.update((m) => ({ ...m, [id]: jetzt - start.t }));
      rateStarts.delete(platz);
    }
  }
  const name = x.name;
  // 7plus: nur die Anzeige; Meldungen je Teil kommen über das Ereignis `SevenPlus`.
  if (x.protocol === "7plus") return;
  if (isActive(x.state)) {
    if (!vorher || !isActive(vorher.state)) {
      addSys(id, x.direction === "rx" ? "sys_xfer_rx_start" : "sys_xfer_tx_start", {
        name,
        size: formatBytes(x.size),
        protocol: protocolLabel(x.protocol),
      });
    }
    if (mitBildkarte(x)) bildKarte(id, platz, x);
    return;
  }
  if (bildKarten.has(platz)) bildKarte(id, platz, x);
  switch (x.state) {
    case "done": {
      const mit = bilanz ? "_stats" : "";
      if (x.direction === "tx") addSys(id, `sys_xfer_tx_done${mit}`, { name, ...bilanz });
      else if (x.crc_ok === false) addSys(id, `sys_xfer_rx_done_crc${mit}`, { path: x.path || name, ...bilanz }, true, x.path || undefined);
      else addSys(id, `sys_xfer_rx_done${mit}`, { path: x.path || name, ...bilanz }, false, x.path || undefined);
      break;
    }
    case "failed":
      addSys(id, "sys_xfer_failed", { name, message: x.message ?? "" }, true);
      break;
    case "aborted":
      addSys(id, "sys_xfer_aborted", { name }, true);
      break;
  }
  if (x.state !== "done" && x.incomplete) addSys(id, "sys_xfer_rx_incomplete", { path: x.incomplete }, false, x.incomplete);
}

/** 7plus-Teil im Terminal: Stand des Satzes, Datei fertig oder Fehler (Warnung).
 *  Fertig hat Vorrang: eine Meldung dazu (z. B. Satzordner nicht gelöscht)
 *  ist nur ein Hinweis. */
function sevenPlusEvent(id: SessionId, x: SevenPlusInfo): void {
  if (!bekannt(id)) return;
  const name = x.name || "7plus";
  if (x.complete) {
    addSys(id, "sys_sevenplus_done", { name, path: x.path ?? "" }, false, x.path || undefined);
    if (x.message) addSys(id, "sys_sevenplus_note", { name, message: x.message }, true);
  } else if (x.message) addSys(id, "sys_sevenplus_error", { name, message: x.message }, true);
  else addSys(id, "sys_sevenplus_part", { name, part: String(x.part), parts: String(x.parts), have: String(x.have) });
}

/** Stand einer Verbindung über einen Pfad: Systemzeilen im Terminal. */
function pathEvent(id: SessionId, info: PathInfo): void {
  const vorher = get(sessions).find((s) => s.id === id)?.path;
  mapSession(id, (s) => ({ ...s, path: info }));
  const st = info.state;
  const schritt = { step: String(info.step), total: String(info.total), target: info.target };
  if (st.kind === "Connecting" && !vorher) addSys(id, "sys_path_start", { ...schritt, path: info.path });
  else if (st.kind === "Stepping") {
    // Der Befehl an den Knoten erscheint wie eine eigene Eingabe (mit Zustellhaken).
    addSys(id, "sys_path_step", schritt);
    addEntry(id, { k: "cmd", uid: ++cmdSeq, text: st.command, send: st.send, time: Date.now() });
  }
  else if (st.kind === "Done") addSys(id, "sys_path_done", schritt);
  else if (st.kind === "Failed") {
    const w = st.error.why;
    const v = { at: st.error.at, next: st.error.next };
    if (w.kind === "Node") addSys(id, "sys_path_failed_node", { ...v, line: w.line }, true);
    else if (w.kind === "Timeout") addSys(id, "sys_path_failed_timeout", { ...v, secs: String(w.secs) }, true);
    else if (w.kind === "SendFailed") addSys(id, "sys_path_failed_send", { ...v, message: w.message }, true);
    else if (w.kind === "Reset") addSys(id, "sys_path_failed_reset", v, true);
    else addSys(id, "sys_path_failed_disc", v, true);
  }
}

/** Übernimmt ein Engine-Ereignis in die Stores. */
export function applyEvent(e: EngineEvent): void {
  switch (e.type) {
    case "SessionOpened": {
      const neu = !get(sessions).some((s) => s.id === e.id);
      sessions.update((l) =>
        !neu
          ? l
          : [
              ...l,
              {
                id: e.id,
                local: e.local,
                remote: e.remote,
                port: e.port,
                via: e.via,
                incoming: e.incoming,
                ssidAuto: e.ssid_auto,
                state: "Connecting",
                reason: null,
                stats: null,
                since: null,
                hops: [],
                peer: null,
                peerBusy: false,
                hamterm: null,
              },
            ],
      );
      if (neu) {
        logTick.update((n) => n + 1);
        if (e.incoming) {
          addSys(e.id, "sys_incoming", { remote: e.remote });
          showNotice("notice_incoming", { remote: e.remote });
          // Dieselbe Gegenstelle ruft wieder an: ihr getrennter Tab nimmt die Verbindung auf.
          const alt = tabFuerAnruf(e.id, e.local, e.remote);
          if (alt) {
            const warAktiv = get(activeSession) === alt.id;
            tabUebergeben(alt.id, e.id);
            if (warAktiv) selectSession(e.id);
          }
        } else {
          addSys(e.id, "sys_connecting", { remote: e.remote });
        }
      }
      const stelle = pendingPlace.get(e.id);
      if (stelle !== undefined) {
        pendingPlace.delete(e.id);
        if (neu) moveSession(e.id, stelle);
      }
      if (pendingActive === e.id) {
        pendingActive = null;
        selectSession(e.id);
      } else if (neu && e.incoming && get(settings)?.incoming?.focus_tab) {
        selectSession(e.id);
        view.set("terminal");
      } else if (get(activeSession) === null) activeSession.set(e.id);
      break;
    }
    case "SessionState": {
      const vorher = get(sessions).find((s) => s.id === e.id);
      if (e.state === "Disconnected") logTick.update((n) => n + 1);
      mapSession(e.id, (s) => ({
        ...s,
        state: e.state,
        reason: e.reason,
        since: e.state === "Connected" && s.since === null ? Date.now() : s.since,
        disconnecting: e.state === "Disconnected" || e.state === "Connecting" ? false : s.disconnecting,
      }));
      if (vorher) {
        if (e.state === "Connected" && vorher.state === "Connecting") {
          addSys(e.id, "sys_connected", { remote: vorher.remote });
        } else if (e.state === "Disconnected" && vorher.state !== "Disconnected") {
          forgetReading(e.id);
          addSys(
            e.id,
            e.reason ? "sys_disconnected_reason" : "sys_disconnected",
            e.reason ? { reason: e.reason } : undefined,
            e.reason === "Timeout" || e.reason === "Refused",
          );
        }
      }
      break;
    }
    case "SessionData": {
      const id = e.id;
      // Fortlaufende Ausgabe bleibt ein (begrenzter) Textblock.
      transcripts.update((m) => ({ ...m, [id]: appendOut(mitLesemarke(id, m[id] ?? []), e.text, e.unverified === true, e.encryption, e.unencrypted === true) }));
      // Ungelesen: anderer Tab, oder gerade nicht im Terminal (auch der aktive Tab).
      if ((get(activeSession) !== id || get(view) !== "terminal") && !get(mailSessions).has(id))
        unread.update((u) => ({ ...u, [id]: (u[id] ?? 0) + 1 }));
      readingData(id, e.text);
      scanSoftware(id, (s) => s.push(e.text));
      break;
    }
    case "SessionHops":
      mapSession(e.id, (s) => ({ ...s, hops: e.hops }));
      scanSoftware(e.id, (s) => s.hop());
      break;
    case "Path":
      pathEvent(e.id, e.info);
      break;
    case "Delivered":
      delivered.update((d) => ({ ...d, [`${e.id}:${e.send}`]: true }));
      break;
    case "Greeting":
      addEntry(e.id, { k: "cmd", uid: ++cmdSeq, text: e.text.replace(/[\r\n]+$/, ""), send: e.send, ...(e.reply ? { reply: true as const } : { greeting: true as const }), time: Date.now() });
      break;
    case "IncomingRejected":
      logTick.update((n) => n + 1);
      break;
    case "SessionReset":
      addSys(e.id, "sys_reset", undefined, true);
      break;
    case "PeerDetected":
      mapSession(e.id, (s) => ({ ...s, peer: e.version, peerBusy: e.version === null ? false : s.peerBusy }));
      if (e.version !== null) addSys(e.id, "sys_peer", { call: e.call, version: e.version });
      else addSys(e.id, "sys_peer_lost", { call: e.call });
      break;
    case "Hamterm":
      hamtermEvent(e.id, e.info);
      break;
    case "HamtermNote":
      hamtermNote(e.id, e.note);
      break;
    case "PeerInfoResult":
      peerResult(e.id, e.call, e.outcome);
      break;
    case "PeerInfoServed":
      addSys(e.id, "sys_peer_served", { call: e.call });
      break;
    case "RemoteCommand":
      addSys(e.id, "sys_remote_cmd", { call: e.call, command: e.command });
      break;
    case "RemoteRing":
      addSys(e.id, "sys_remote_ring", { call: e.call }, true);
      showNotice("notice_remote_ring", { call: e.call });
      break;
    case "LoginAnswered":
      addSys(e.id, e.sysop ? "sys_login_sysop_ok" : "sys_login_ok", { call: e.call });
      break;
    case "LoginFailed":
      addSys(e.id, e.sysop ? "sys_login_sysop_failed" : "sys_login_failed", { call: e.call, reason: e.reason }, true);
      break;
    case "Transfer":
      transferEvent(e.id, e.transfer);
      break;
    case "SevenPlus":
      sevenPlusEvent(e.id, e.info);
      break;
    case "Compression":
      addSys(e.id, `sys_comp_${e.on ? "on" : "off"}${e.by_peer ? "_peer" : ""}`);
      break;
    case "SessionStats":
      mapSession(e.id, (s) => ({ ...s, stats: e.stats }));
      break;
    case "Trace":
      applyTraceEvent(e.id, e.items);
      break;
    case "Beacon":
      beacon.set({ status: e.status, error: e.error ?? "" });
      break;
    case "AprsStations":
      applyStations(e);
      break;
    case "AprsMessage":
      applyMessage(e.msg);
      break;
    case "AprsEmergency":
      // Neuer Notfall steht im Logbuch.
      if (e.alert.first) logTick.update((n) => n + 1);
      break;
    case "AprsBulletins":
      ownBulletins.set(e.list);
      break;
    case "AprsObjects":
      ownObjects.set(e.list);
      break;
    case "AprsBulletinSent":
    case "AprsObjectSent":
      logTick.update((n) => n + 1);
      break;
    case "AprsPeerDeleted":
      removeConversation(e.own_call, e.peer);
      break;
    case "AprsBeacon":
      aprsBeacon.set(e.status);
      break;
    case "AprsNet":
      aprsNet.set(e.status);
      break;
    case "Monitor": {
      const { type: _t, ...eintrag } = e;
      monitorEntries.update((l) => pushEntry(l, eintrag));
      if (e.dir === "Tx") frameCount.update((c) => ({ ...c, tx: c.tx + 1 }));
      else if (e.dir === "Rx") {
        frameCount.update((c) => ({ ...c, rx: c.rx + 1 }));
        lastRx.update((m) => ({ ...m, [e.port]: e.time_ms }));
      }
      break;
    }
    case "Port":
      ports.update((p) => ({ ...p, [e.id]: e.status }));
      if (e.status === "Off")
        portDevices.update((d) => {
          const { [e.id]: _weg, ...rest } = d;
          return rest;
        });
      if (e.status !== "Up")
        portExtModem.update((d) => {
          const { [e.id]: _weg, ...rest } = d;
          return rest;
        });
      if (e.status !== "Up")
        portAudio.update((d) => {
          const { [e.id]: _weg, ...rest } = d;
          return rest;
        });
      break;
    case "PortAudio":
      portAudio.update((d) => ({
        ...d,
        [e.id]: { level: e.level_dbfs, dcd: e.dcd, tx: d[e.id]?.tx ?? false, at: Date.now() },
      }));
      break;
    case "PortTransmit":
      portAudio.update((d) => ({
        ...d,
        [e.id]: { level: d[e.id]?.level ?? -100, dcd: d[e.id]?.dcd ?? false, tx: e.on, at: d[e.id]?.at ?? 0 },
      }));
      break;
    case "PeerTxDelay":
      peerTxDelay.update((d) => ({ ...d, [peerKey(e.port, e.call)]: { ms: e.ms, at: Date.now() } }));
      break;
    case "PeerSignal":
      peerSignal.update((d) => {
        const k = peerKey(e.port, e.call);
        const alt = d[k]?.avg ?? e.quality;
        return { ...d, [k]: { quality: e.quality, avg: alt + (e.quality - alt) / 10, level: e.level_dbfs, at: Date.now() } };
      });
      break;
    case "PortBadFrames":
      portBadFrames.update((d) => ({ ...d, [e.id]: (d[e.id] ?? 0) + e.count }));
      break;
    case "PortFx25":
      portFx25.update((d) => {
        const alt = d[e.id] ?? { frames: 0, rescued: 0 };
        return { ...d, [e.id]: { frames: alt.frames + e.frames, rescued: alt.rescued + e.rescued } };
      });
      break;
    case "PortExtModem":
      portExtModem.update((d) => ({ ...d, [e.id]: e.state }));
      break;
    case "PortDevice":
      portDevices.update((d) => ({ ...d, [e.id]: e.device }));
      break;
    case "Error":
      lastError.set(e.message);
      break;
    default:
      break;
  }
}

/** Nach dem Einspielen einer Sicherung: Einstellungen neu laden, Stationsliste und Protokoll auffrischen. */
export async function reloadAfterRestore(): Promise<void> {
  loadSettings(await getSettings());
  logTick.update((n) => n + 1);
  directoryListeners.forEach((f) => f(""));
  // APRS: Stationen und Nachrichten aus der eingespielten Ablage.
  await loadAprs();
  // Eingespielter Passcode gilt sofort, nicht erst nach dem Neustart.
  try {
    await aprsNetRelogin();
  } catch {
    /* APRS oder NET aus: nichts neu anzumelden */
  }
  await loadAprsNet();
}

// Ob auf diesem Rechner schon ein Backup erstellt wurde (nur ein Merker im
// Browserspeicher; die Dateien selbst liegen beim Nutzer).
const BACKUP_DONE_KEY = "hamterm.backupDone";

export function markBackupDone(): void {
  try {
    localStorage.setItem(BACKUP_DONE_KEY, "1");
  } catch {
    /* ohne Speicher geht es auch */
  }
}

export function backupDone(): boolean {
  try {
    return localStorage.getItem(BACKUP_DONE_KEY) === "1";
  } catch {
    return false;
  }
}
