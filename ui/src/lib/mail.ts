// Mail (Phase 3): Zustand aus dem Ereignis `mail` sowie Adress-, Antwort- und
// Einstellungs-Hilfen für die Oberfläche. Befehle selbst stehen in api.ts.
import { engineText } from "./engineText";
import { derived, get, writable, type Readable, type Writable } from "svelte/store";
import {
  mailDraftSave,
  mailOverview,
  mailStatus,
  type DraftData,
  type MailDraft,
  winlinkStatus,
  type MailAccount,
  type MailOverview,
  type MailAttachment,
  type MailFileInfo,
  type MailFolder,
  type MailMessage,
  type MailSettings,
  type MailStatus,
  type PortSettings,
  type SevenPlusInfo,
  type Settings,
  type SyncReport,
  type WinlinkStatus,
} from "./api";
import { fill } from "./i18n";
import { callEntry, defaultCall, mailCall as defaultMailCall, mailOf, ownCallList } from "./ownCalls";
import { settings } from "./stores";
import { WINLINK_SUBJECT_MAX } from "./winlink";

/** Letzter bekannter Stand je eigenem Grundrufzeichen (Ereignis `mail` bzw. `mailStatus`). */
export const mailStates: Writable<Record<string, MailStatus>> = writable({});

/** Schlüssel eines Stands: sein Rufzeichen, ohne Angabe (ältere Tests) das der Mail-Ansicht. */
function stateKey(s: MailStatus | null): string {
  return (s?.call ?? "").trim().toUpperCase() || activeMailCall().trim().toUpperCase();
}

/** Stand eines Rufzeichens übernehmen (Ereignis `mail`, `mailStatus`). */
export function setMailState(s: MailStatus): void {
  const key = stateKey(s);
  mailStates.update((m) => ({ ...m, [key]: s }));
}

// ---- Gewähltes Rufzeichen der Mail-Ansicht ----

const MAIL_CALL_KEY = "hamterm.mail.call";

function storedMailCall(): string {
  try {
    return localStorage.getItem(MAIL_CALL_KEY) ?? "";
  } catch {
    return "";
  }
}

/** Zuletzt gewähltes Rufzeichen, wie gemerkt (ungeprüft). */
const mailCallRaw = writable<string>(storedMailCall());

/**
 * Rufzeichen, dessen Mail die Oberfläche zeigt und bearbeitet: das zuletzt gewählte (im Browser gemerkt),
 * sonst – auch wenn es nicht mehr eingerichtet ist – das Standard-Rufzeichen; leer = keins eingerichtet.
 * `set` wählt ein Rufzeichen und merkt es.
 */
export const mailCall: Readable<string> & { set(call: string): void } = {
  ...derived([mailCallRaw, settings], ([raw, s]) => {
    const want = raw.trim().toUpperCase();
    return want && ownCallList(s).includes(want) ? want : defaultCall(s);
  }),
  set(call: string): void {
    const c = call.trim().toUpperCase();
    mailCallRaw.set(c);
    try {
      localStorage.setItem(MAIL_CALL_KEY, c);
    } catch {
      // nicht merken können ist kein Fehler
    }
  },
};

const activeState: Readable<MailStatus | null> = derived([mailStates, mailCall], ([m, call]) => {
  return m[call.trim().toUpperCase()] ?? m[""] ?? null;
});

/**
 * Stand des Rufzeichens, dessen Mail die Oberfläche zeigt (das gewählte);
 * `null` = noch unbekannt. `set` übernimmt einen Stand (ohne `call`: für dieses Rufzeichen), `null` vergisst ihn.
 */
export const mailState: Readable<MailStatus | null> & { set(s: MailStatus | null): void } = {
  subscribe: activeState.subscribe,
  set(s: MailStatus | null): void {
    if (s) {
      setMailState(s);
      return;
    }
    const key = activeMailCall().trim().toUpperCase();
    mailStates.update((m) => {
      const n = { ...m };
      delete n[key];
      delete n[""];
      return n;
    });
  },
};

/** Stand von `call` (ohne Eintrag: Stand ohne Rufzeichen, sonst `null`). */
export function stateOf(states: Record<string, MailStatus>, call: string): MailStatus | null {
  return states[(call ?? "").trim().toUpperCase()] ?? states[""] ?? null;
}

// ---- Winlink-Konto: Stand je Rufzeichen (Ereignis `mail` mit `account: "winlink"`, `winlinkStatus`) ----

/** Letzter bekannter Winlink-Stand je eigenem Grundrufzeichen. */
export const winlinkStates: Writable<Record<string, WinlinkStatus>> = writable({});

/** Winlink-Stand übernehmen (Ereignis, `winlinkStatus`). */
export function setWinlinkState(s: WinlinkStatus): void {
  const key = (s.call ?? "").trim().toUpperCase() || activeMailCall().trim().toUpperCase();
  winlinkStates.update((m) => ({ ...m, [key]: s }));
}

/** Winlink-Stand von `call` neu holen. */
export function refreshWinlinkStatus(call: string = activeMailCall()): void {
  try {
    winlinkStatus(call)
      .then((s) => setWinlinkState({ ...s, call: s.call || call }))
      .catch(() => {});
  } catch {
    // ohne Brücke (Tests): nichts zu tun
  }
}

/** Übersicht aller eigenen Rufzeichen (ungelesen, eingerichtet, läuft); Standard-Rufzeichen zuerst. */
export const mailOverviewStore: Writable<MailOverview[]> = writable([]);

/** Übersicht neu holen (nach Ereignis `mail` oder geänderten Einstellungen). */
export function refreshMailOverview(): void {
  try {
    mailOverview()
      .then((o) => mailOverviewStore.set(o))
      .catch(() => {});
  } catch {
    // ohne Brücke (Tests): nichts zu tun
  }
}

/** Zuletzt beachteter Stand je Rufzeichen: (läuft, Ende des letzten Berichts, ungelesen). */
const overviewSeen = new Map<string, string>();

/**
 * Übersicht nach einem Ereignis `mail` neu holen – nur wenn sich für dieses Rufzeichen etwas geändert hat
 * (Lauf beginnt/endet, neuer Bericht, Zahl der Ungelesenen), nicht bei jedem Fortschritt.
 */
export function refreshMailOverviewFor(s: MailStatus): void {
  const key = (s.call ?? "").trim().toUpperCase();
  const sig = `${s.running}|${s.last_report?.finished_ms ?? ""}|${s.counts.inbox_unread}`;
  if (overviewSeen.get(key) === sig) return;
  overviewSeen.set(key, sig);
  refreshMailOverview();
}

/**
 * Beschriftung des Funk-Tabs eines Mail-Abgleichs: „Mail · <Box>“, bei zwei Rufzeichen mit derselben Box
 * zusätzlich das Rufzeichen; `null`, wenn die Sitzung `session` keinem Funk-Abgleich gehört.
 */
export function mailTabLabel(
  states: Record<string, MailStatus>,
  session: number,
  t: (key: string) => string,
  s: Settings | null | undefined = get(settings),
): string | null {
  const all = Object.values(states);
  const st = all.find((s) => s.radio_session === session && s.radio_box);
  if (!st) return null;
  const box = st.radio_box!.trim().toUpperCase();
  const own = (st.call ?? "").trim().toUpperCase();
  const boxes = (s?.calls ?? []).filter((c) => (c.mail?.radio?.box_call ?? "").trim().toUpperCase() === box);
  return boxes.length > 1 && own ? fill(t("mail_tab_call"), { box: st.radio_box!, call: own }) : fill(t("mail_tab"), { box: st.radio_box! });
}

/** Beschriftung des Tabs eines Winlink-Laufs über Funk: „Winlink · <Gateway>“; `null`, wenn die Sitzung keinem gehört. */
export function winlinkTabLabel(states: Record<string, WinlinkStatus>, session: number, t: (key: string) => string): string | null {
  const st = Object.values(states).find((s) => s.packet_session === session);
  if (!st) return null;
  const gateway = st.routes?.modem?.state === "running" ? st.modem_gateway : st.packet_gateway;
  return gateway ? fill(t("wl_tab"), { gateway }) : null;
}

/** Zuletzt gewählter Ort, Filter und Mail der Mail-Ansicht: gilt wieder, wenn man aus einer anderen Ansicht zurückkehrt. */
export const mailViewMemory: { account: MailAccount; folder: MailFolder; board: string; filter: string; selected: number | null } = {
  account: "prbox",
  folder: "inbox",
  board: "",
  filter: "",
  selected: null,
};

/** Mail-Ansicht wieder ab Posteingang (Tests). */
export function resetMailViewMemory(): void {
  Object.assign(mailViewMemory, { account: "prbox", folder: "inbox", board: "", filter: "", selected: null });
}

/** Rufzeichen, dessen Mail die Oberfläche zeigt und bearbeitet (Auswahl im Mail-Bereich). */
export function activeMailCall(): string {
  return get(mailCall);
}

/** Stand neu holen (z. B. nach geänderten Einstellungen oder Passwort: Countdown). */
export function refreshMailStatus(call: string = activeMailCall()): void {
  try {
    mailStatus(call)
      .then((s) => setMailState(s))
      .catch(() => {});
  } catch {
    // ohne Brücke (Tests): nichts zu tun
  }
}

/** Voreinstellungen wie in Rust (`MailSettings::default`). */
export const MAIL_DEFAULTS: MailSettings = {
  tcp_enabled: false,
  host: "",
  user: "",
  pop3_port: 8110,
  smtp_port: 8025,
  nntp_port: 8119,
  home_bbs: "",
  interval_min: 15,
  charset: "latin1",
  radio: {
    enabled: false,
    port: 0,
    box_call: "",
    via: "",
    box_type: "auto",
    interval_min: 30,
    board_titles: 30,
  },
};

export const MAIL_INTERVAL_MIN = 5;
export const MAIL_INTERVAL_MAX = 1440;
/** Betreff höchstens so viele Zeichen (Box: 81, Rust: 80). */
export const SUBJECT_MAX = 80;
/** Längere Zeilen werden beim Senden nicht umbrochen (Hinweis im Editor). */
export const LINE_MAX = 79;

/**
 * Mail-Einstellungen des Standard-Rufzeichens mit Voreinstellungen für fehlende Felder
 * (ältere Tests, alte Dateien). Vorläufig: je Rufzeichen folgt in den nächsten Schritten.
 */
export function mailSettings(s: Settings | null | undefined, call: string = defaultCall(s)): MailSettings {
  return { ...MAIL_DEFAULTS, ...(mailOf(s, call) ?? {}) };
}

/** Mail eingerichtet, sobald irgendein Weg eingetragen ist (TCP-Host oder Box-Rufzeichen des Funkwegs; wie `any_configured` im Backend). */
export function mailEnabled(s: Settings | null | undefined, call: string = defaultCall(s)): boolean {
  const m = mailSettings(s, call);
  return m.host.trim() !== "" || (m.radio?.box_call ?? "").trim() !== "";
}

/** Wunsch-Abschnitt beim Öffnen von Optionen → Mail bzw. → Winlink (aus den Weg-Knöpfen); `null` = keiner. */
export const mailAnchor = writable<"tcp" | "radio" | "wl-telnet" | "wl-packet" | "wl-modem" | null>(null);

/** Wunsch beim Öffnen von Optionen → Mail: dieses Rufzeichen vorwählen (aus „Mail einrichten“); `null` = keins. */
export const mailSettingsCall = writable<string | null>(null);

/**
 * Effektiver Mail-Benutzer (zugleich Tresor-Schlüssel des Passworts):
 * `mail.user` oder das eigene Rufzeichen ohne SSID; Großbuchstaben.
 */
export function effectiveMailUser(s: Settings | null | undefined, call: string = defaultMailCall(s)): string {
  const u = mailSettings(s, call).user.trim();
  if (u) return u.toUpperCase();
  return call.trim().toUpperCase();
}

const rufzeichenartig = (p: string): boolean => /^[A-Za-z0-9]+$/.test(p) && /[A-Za-z]/.test(p) && /[0-9]/.test(p);

/**
 * Heimat-Box aus dem Host wie in Rust (`effective_home_bbs`): erster Teil mit
 * Buchstaben und Ziffer, sonst der erste Teil; Großbuchstaben. Eine
 * IP-Adresse (nur Ziffern und Punkte, oder IPv6 mit `:`) ergibt nichts.
 */
export function deriveHomeBbs(host: string): string {
  const h = host.trim();
  if (h.includes(":") || /^[0-9.]*$/.test(h)) return "";
  const teile = h.split(".");
  const erster = teile.find((p) => p !== "") ?? "";
  return (teile.find(rufzeichenartig) ?? erster).toUpperCase();
}

/** Intervall-Eingabe: 0 = aus, sonst 5..1440; Unsinn → `null`. */
export function clampInterval(v: string): number | null {
  if (!v.trim()) return null;
  const n = Math.round(Number(v));
  if (!Number.isFinite(n)) return null;
  if (n <= 0) return 0;
  return Math.min(MAIL_INTERVAL_MAX, Math.max(MAIL_INTERVAL_MIN, n));
}

export const RADIO_INTERVAL_MIN = 10;
export const BOARD_TITLES_MIN = 10;
export const BOARD_TITLES_MAX = 200;

/** Funk-Intervall: 0 = aus, sonst 10..1440 (kleiner → 10); Unsinn → `null`. */
export function clampRadioInterval(v: string): number | null {
  const n = clampInterval(v);
  return n === null || n === 0 ? n : Math.max(RADIO_INTERVAL_MIN, n);
}

/** Ports für einen Funkweg von `call` (PR-Box über Funk, Winlink über Packet): nur die seiner Unterkonfigurationen (ein- oder ausgeschaltet). */
export function radioPorts(s: Settings | null | undefined, call: string): PortSettings[] {
  const frei = new Set(callEntry(s, call)?.profiles.flatMap((p) => p.ports) ?? []);
  return (s?.ports ?? []).filter((p) => frei.has(p.id));
}

/** Auswahl im Port-Feld: ohne Ports 0, sonst der gespeicherte, wenn freigegeben; sonst keine (nie still der erste). */
export function radioPortChoice(ports: PortSettings[], port: number): number | null {
  return ports.length === 0 ? 0 : ports.some((p) => p.id === port) ? port : null;
}

/** Gespeicherter Port ist für das Rufzeichen nicht freigegeben: Hinweis zeigen. */
export function radioPortInvalid(ports: PortSettings[], port: number): boolean {
  return ports.length > 0 && port !== 0 && !ports.some((p) => p.id === port);
}

/** Intervall-Eingabe eines Funkwegs (PR-Box über Funk, Winlink über Packet): Wert wie `clampRadioInterval`
 *  (negativ = 0 = aus), `raised` = auf das Minimum angehoben; Unsinn → `null`. */
export function radioIntervalInput(v: string): { value: number; raised: boolean } | null {
  const value = clampRadioInterval(v);
  return value === null ? null : { value, raised: value > 0 && Number(v) < RADIO_INTERVAL_MIN };
}

/** Titel je Rubrik: 10..200; Unsinn → `null`. */
export function clampBoardTitles(v: string): number | null {
  if (!v.trim()) return null;
  const n = Math.round(Number(v));
  if (!Number.isFinite(n)) return null;
  return Math.min(BOARD_TITLES_MAX, Math.max(BOARD_TITLES_MIN, n));
}

/** Port-Eingabe: 1..65535; Unsinn → `null`. */
export function clampPort(v: string): number | null {
  if (!v.trim()) return null;
  const n = Math.round(Number(v));
  if (!Number.isFinite(n) || n < 1 || n > 65535) return null;
  return n;
}

// ---- Adressen ----

/** Zerlegt `call@bbs`, `<call@bbs>` oder `Name <call@bbs>`; ohne `@` ist `bbs` leer. */
export function parseAddress(raw: string): { call: string; bbs: string } {
  let s = raw.trim();
  const m = /<([^>]*)>/.exec(s);
  if (m) s = m[1].trim();
  s = s.replace(/^<|>$/g, "").trim();
  const at = s.indexOf("@");
  if (at < 0) return { call: s.toUpperCase(), bbs: "" };
  return { call: s.slice(0, at).trim().toUpperCase(), bbs: s.slice(at + 1).trim().toUpperCase() };
}

/** Anzeige und Antwort-Empfänger: `oe2xzr@oe2xzr` → `OE2XZR @ OE2XZR`. */
export function displayAddress(raw: string): string {
  const { call, bbs } = parseAddress(raw);
  return bbs ? `${call} @ ${bbs}` : call;
}

/** Nur das Rufzeichen (Listen): `oe2xzr@oe2xzr.aut.eu` → `OE2XZR`. */
export function addressCall(raw: string): string {
  return parseAddress(raw).call || raw.trim();
}

/** Sieht wie ein Rufzeichen aus (Buchstaben und Ziffer, optional SSID). */
export function looksLikeCall(s: string): boolean {
  const t = s.trim().replace(/-\d{1,2}$/, "");
  return rufzeichenartig(t);
}

/** Empfänger ist vermutlich eine Rubrik (`OEVSV @ OE`): Hinweis „noch ungetestet“. */
export function isBulletinRecipient(to: string): boolean {
  const at = to.indexOf("@");
  if (at < 0) return false;
  const vorne = to.slice(0, at).trim();
  return vorne !== "" && !looksLikeCall(vorne);
}

/**
 * Empfänger wie die Prüfung in Rust (`smtp_address`): `CALL` (Heimat-Box)
 * oder `CALL @ BOX`; Rufzeichen/Rubrik aus Buchstaben, Ziffern, `-`, `_`
 * (höchstens 30), Box zusätzlich `.` und `#` (höchstens 60).
 */
export function recipientValid(to: string): boolean {
  const s = to.trim();
  const at = s.indexOf("@");
  const call = (at < 0 ? s : s.slice(0, at)).trim();
  if (!/^[A-Za-z0-9_-]{1,30}$/.test(call)) return false;
  if (at < 0) return true;
  return /^[A-Za-z0-9.#_-]{1,60}$/.test(s.slice(at + 1).trim());
}

/** Gibt es Zeilen über 79 Zeichen? */
export function hasLongLines(body: string): boolean {
  return body.split(/\r?\n/).some((z) => [...z].length > LINE_MAX);
}

// ---- Antworten ----

/** Betreff mit genau einem „Re: “ (auch „RE:“, „Re^2:“, „Re[3]:“ zählen als vorhanden). */
export function replySubject(subject: string): string {
  const rest = subject.replace(/^\s*(?:re(?:\^\d+|\[\d+\])?\s*:\s*)+/i, "").trim();
  return `Re: ${rest}`;
}

/** Betreff einer Weiterleitung: „Fwd: …“ (vorhandene „Fwd:“/„WG:“ einmal). */
export function forwardSubject(subject: string): string {
  const rest = subject.replace(/^\s*(?:(?:fwd?|wg)\s*:\s*)+/i, "").trim();
  return `Fwd: ${rest}`;
}

/**
 * Weiterleiten: Empfänger leer, Betreff „Fwd: …“, Text = `head` (Kopfblock der
 * Ursprungsmail) und ungekürzter Text; Anhänge gehen mit.
 */
export function forwardDraft(m: MailMessage, head: string): Draft {
  const text = (m.body ?? "").replace(/\r\n/g, "\n").trimEnd();
  const d: Draft = {
    id: null,
    to: "",
    subject: forwardSubject(m.subject).slice(0, SUBJECT_MAX),
    body: `\n\n${head}\n\n${text}\n`,
  };
  if (m.own_call) d.call = m.own_call;
  if (m.attachments?.length) d.fwd = { id: m.id, atts: [...m.attachments] };
  return d;
}

/** Zitat: jede Zeile mit „> “ (leere Zeile: „>“); Leerzeilen am Ende entfallen. */
export function quoteBody(body: string): string {
  const zeilen = body.replace(/\r\n/g, "\n").split("\n");
  while (zeilen.length && zeilen[zeilen.length - 1].trim() === "") zeilen.pop();
  return zeilen.map((z) => (z === "" ? ">" : `> ${z}`)).join("\n");
}

export interface Draft {
  /** „Senden über“: PR-Box oder Winlink; fehlt = PR-Box. */
  account?: MailAccount;
  /** Rufzeichen, von dem die Mail ausgeht (Antwort/Weiterleiten: das der Ursprungsmail); fehlt = gewähltes Rufzeichen. */
  call?: string;
  /** Kennung im Postausgang (Bearbeiten), sonst neu. */
  id: number | null;
  to: string;
  subject: string;
  body: string;
  /** Sendefehler aus dem Postausgang. */
  error?: string | null;
  /** Postausgang: Zustellung unklar, wird nicht automatisch erneut gesendet. */
  held?: boolean;
  /**
   * Rubrik-Beitrag: Rubrik (Kurzname) und Verteiler; `to` wird daraus gebildet
   * (`RUBRIK @ VERTEILER`). Fehlt bei persönlichen Mails.
   */
  board?: string;
  dist?: string;
  /** Schalter „Verschlüsseln“ (Phase 5c); bleibt im Entwurf erhalten. */
  encrypt?: boolean;
  /** Schalter „Signatur“; fehlt = an. Bleibt im Entwurf erhalten. */
  signature?: boolean;
  /** Neue Mail: angehängte Dateien (nur an Personen). */
  files?: MailFileInfo[];
  /** Postausgang: Namen der Anhänge, die beim Ändern erhalten bleiben. */
  kept?: string[];
  /** Postausgang: Größe dieser Anhänge zusammen (Byte, für die Funkzeit). */
  keptBytes?: number;
  /** Postausgang: Senden mit Anhang über Funk ist freigegeben. */
  radioRelease?: boolean;
  /** Weiterleiten: Anhänge der Mail `id`, die mitgehen. */
  fwd?: { id: number; atts: MailAttachment[] };
  /** Gespeicherter Entwurf (Ordner „Entwürfe“), den dieses Schreibfenster fortsetzt. */
  draftId?: number;
  /** Entwurf geöffnet: Anhänge, deren Datei fehlt (Hinweis). */
  missing?: string[];
  /** Antwort auf diese Mail (wird im Entwurf gemerkt). */
  replyTo?: number;
  /** Im Schreibfenster angezeigtes „Senden über“; dorthin wird der Entwurf gespeichert. */
  sendAccount?: MailAccount;
}

// ---- Offener Entwurf ----
// Liegt außerhalb der Mail-Ansicht, damit ein Entwurf den Wechsel zu
// Terminal & Co. übersteht; `original` ist der Stand beim Öffnen.

export interface DraftSession {
  /** Fortlaufende Nummer: ein neuer Entwurf baut das Formular neu auf. */
  seq: number;
  original: Draft;
  current: Draft;
}

export const draftSession = writable<DraftSession | null>(null);
let draftSeq = 0;

/** Öffnet einen Entwurf (ersetzt einen offenen ohne Rückfrage). */
export function startDraft(d: Draft): void {
  draftSession.set({ seq: ++draftSeq, original: { ...d }, current: { ...d } });
}

/** Übernimmt Eingaben des Formulars (nur in den Entwurf mit dieser Nummer). */
export function updateDraft(seq: number, fields: Pick<Draft, "to" | "subject" | "body" | "board" | "dist" | "encrypt" | "signature" | "files" | "fwd" | "account" | "sendAccount">): void {
  draftSession.update((s) => (s && s.seq === seq ? { ...s, current: { ...s.current, ...fields } } : s));
}

export function closeDraft(): void {
  draftSession.set(null);
}

/** Wurde der Entwurf seit dem Öffnen geändert? */
export function draftDirty(s: DraftSession | null): boolean {
  if (!s) return false;
  const a = s.original;
  const b = s.current;
  return (
    a.to !== b.to ||
    a.subject !== b.subject ||
    a.body !== b.body ||
    (a.board ?? "") !== (b.board ?? "") ||
    (a.dist ?? "") !== (b.dist ?? "") ||
    (a.encrypt ?? false) !== (b.encrypt ?? false) ||
    (a.signature ?? true) !== (b.signature ?? true) ||
    (a.account ?? "prbox") !== (b.account ?? "prbox") ||
    (a.files ?? []).map((f) => f.path).join("\n") !== (b.files ?? []).map((f) => f.path).join("\n") ||
    (a.fwd?.atts ?? []).map((x) => x.index).join(",") !== (b.fwd?.atts ?? []).map((x) => x.index).join(",")
  );
}

/** Felder eines Entwurfs zum Speichern (Anhänge als Pfade). */
export function draftData(d: Draft): DraftData {
  return {
    to: d.to,
    cc: "",
    subject: d.subject,
    body: d.body,
    files: (d.files ?? []).map((f) => f.path),
    reply_to: d.replyTo ?? null,
    encrypt: d.encrypt ?? false,
    signature: d.signature ?? true,
    board: d.board ?? null,
    dist: d.board !== undefined ? (d.dist ?? "") : null,
  };
}

/** Gespeicherten Entwurf im Schreibfenster öffnen. */
export function draftFromSaved(g: MailDraft): Draft {
  const d = g.draft;
  return {
    id: null,
    draftId: g.id,
    call: g.call,
    account: g.account,
    to: d.to,
    subject: d.subject,
    body: d.body,
    ...(d.encrypt ? { encrypt: true } : {}),
    ...(d.signature === false ? { signature: false } : {}),
    ...(g.files.length ? { files: g.files } : {}),
    ...(g.missing.length ? { missing: g.missing } : {}),
    ...(d.reply_to !== null ? { replyTo: d.reply_to } : {}),
    ...(d.board !== null ? { board: d.board, dist: d.dist ?? "" } : {}),
  };
}

/**
 * Offenen Entwurf (nur lokal) speichern: neu oder über den schon gespeicherten; `account` = „Senden über“
 * (fehlt: wie im Entwurf). Danach gilt er als unverändert. Liefert die Kennung; ohne offenen Entwurf `null`.
 */
export async function saveOpenDraft(account?: MailAccount): Promise<number | null> {
  const s = get(draftSession);
  if (!s) return null;
  const d = s.current;
  const konto = account ?? d.sendAccount ?? d.account ?? "prbox";
  const call = (d.call || activeMailCall()).trim().toUpperCase();
  const id = await mailDraftSave(call, konto, d.draftId ?? null, draftData(d));
  draftSession.update((x) =>
    x && x.seq === s.seq ? { ...x, original: { ...d, draftId: id }, current: { ...x.current, draftId: id } } : x,
  );
  return id;
}

/** Meldung nach dem Speichern eines Entwurfs (weitergeleitete Anhänge gehen nicht mit). */
export function draftSavedNotice(d: Draft | null | undefined): string {
  return d?.fwd?.atts.length ? "mail_draft_saved_no_fwd" : "mail_draft_saved";
}

/** Wunsch von außen (Rufzeichen-Menü): neue Mail an `to` schreiben. */
export const composeRequest = writable<{ to: string } | null>(null);

export function emptyDraft(): Draft {
  return { id: null, to: "", subject: "", body: "" };
}

/** Antwort auf eine Mail: An = Absender `CALL @ BBS`, Betreff „Re: …“, Text zitiert. */
/** Zitat für eine Antwort; verschlüsselte Mails nie (die Antwort könnte unverschlüsselt hinausgehen). */
function replyQuote(m: MailMessage): string {
  return m.body && !m.encrypted ? quoteBody(m.body) : "";
}

export function replyDraft(m: MailMessage): Draft {
  const zitat = replyQuote(m);
  // Winlink: Adresse unverändert (Internet-Adressen nicht groß schreiben), Betreff bis 128 Zeichen.
  const wl = m.account === "winlink";
  return {
    id: null,
    to: wl ? m.from_addr.trim().replace(/^smtp:/i, "").trim() : displayAddress(m.from_addr),
    subject: replySubject(m.subject).slice(0, wl ? WINLINK_SUBJECT_MAX : SUBJECT_MAX),
    body: zitat ? `${zitat}\n\n` : "",
    replyTo: m.id,
    ...(m.own_call ? { call: m.own_call } : {}),
    ...(m.account ? { account: m.account } : {}),
  };
}

// ---- Rubriken ----

/** Verteiler-Vorschlag für Rubrik-Beiträge, solange keiner gemerkt ist. */
export const DEFAULT_DIST = "OE";

/** Kurzname einer Rubrik aus dem NNTP-Gruppennamen: `ampr.bbs.oevsv` → `OEVSV`. */
export function boardShort(group: string): string {
  const teile = group.trim().split(".").filter((p) => p !== "");
  return (teile[teile.length - 1] ?? "").toUpperCase();
}

/** Empfänger eines Rubrik-Beitrags: `OEVSV @ OE`. */
export function bulletinTo(board: string, dist: string): string {
  return `${board.trim().toUpperCase()} @ ${dist.trim().toUpperCase()}`;
}

/** Zerlegt einen Rubrik-Empfänger (`OEVSV @ OE`); persönliche Empfänger → `null`. */
export function splitBulletin(to: string): { board: string; dist: string } | null {
  if (!isBulletinRecipient(to)) return null;
  const { call, bbs } = parseAddress(to);
  return { board: call, dist: bbs };
}

/** Neuer Beitrag in einer Rubrik (Kurzname). */
export function boardDraft(board: string, dist: string): Draft {
  return { id: null, to: bulletinTo(board, dist), subject: "", body: "", board, dist };
}

/** Antwort in die Rubrik des Beitrags `m` (öffentlich). */
export function boardReplyDraft(m: MailMessage, dist: string): Draft {
  const board = boardShort(m.board);
  const zitat = replyQuote(m);
  return {
    id: null,
    to: bulletinTo(board, dist),
    subject: replySubject(m.subject).slice(0, SUBJECT_MAX),
    body: zitat ? `${zitat}\n\n` : "",
    board,
    dist,
    ...(m.own_call ? { call: m.own_call } : {}),
  };
}

/**
 * Zusatzzeilen zum Abgleich-Bericht (keine Fehler): „über Funk (BPQMail 6.0.24.1)“ samt
 * „ältere Nachrichten übersprungen“, Hinweise des Laufs und bei Fehlern eines BPQ/FBB-Laufs
 * bzw. bei nicht erkanntem oder abweichendem Boxtyp der Hinweis zur Fehlersuche. Ohne Box-Angabe (TCP, OpenBCM) nur die Hinweise.
 */
export function syncReportNotes(r: SyncReport | null | undefined, t: (key: string) => string): string[] {
  if (!r) return [];
  const out: string[] = [];
  if (r.box_info) {
    let z = fill(t("mail_report_radio_box"), { box: r.box_info });
    if (r.radio_skipped_old) z += `, ${t("mail_report_skipped_old")}`;
    out.push(z);
  }
  out.push(...(r.hints ?? []).map((h) => engineText(h, t)));
  if ((r.box_info && r.errors.length) || r.radio_detect_failed) out.push(t("mail_report_debug_hint"));
  return out;
}

/** Restzeit als `m:ss` bzw. `h:mm:ss` (nie negativ). */
export function fmtCountdown(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** Ordner, in denen die Gegenstelle (An) statt des Absenders angezeigt wird. */
export function showsRecipient(f: MailFolder): boolean {
  return f === "outbox" || f === "sent" || f === "drafts";
}

/** i18n-Schlüssel der Löschbestätigung je Ordner. */
export function deleteConfirmKey(f: MailFolder): string {
  return `mail_confirm_${f}`;
}

/**
 * Anzahl neuer persönlicher Mails, die gemeldet werden soll: nur bei einem
 * neu abgeschlossenen Abgleich (Ende nach `seenFinished`).
 */
export function newPersonalToNotify(seenFinished: number | null, s: MailStatus): number {
  const r = s.last_report;
  if (s.running || !r) return 0;
  if (seenFinished !== null && r.finished_ms <= seenFinished) return 0;
  return r.new_personal;
}

/** Wie `newPersonalToNotify` für das Winlink-Konto (dort gibt es nur persönliche Mails). */
export function newWinlinkToNotify(seenFinished: number | null, s: WinlinkStatus): number {
  const r = s.last_report;
  if (s.running || !r) return 0;
  if (seenFinished !== null && r.finished_ms <= seenFinished) return 0;
  return r.received;
}

// ---- 7plus ----

/**
 * 7plus-Teil als Rohbytes gespeichert. Nur bei der PR-Box: Winlink-Mails im Postausgang und
 * unter „Gesendet“ haben immer eine Rohfassung (die ganze Nachricht), das ist kein 7plus.
 */
export const isRaw7plus = (m: Pick<MailMessage, "has_raw" | "encrypted" | "account">): boolean =>
  m.has_raw && !m.encrypted && m.account !== "winlink";

/** Vorprüfung (nur zum Anzeigen von Stand und Knopf): Startzeile „ go_7+. “ im Text. */
export function has7plusMarker(body: string | null): boolean {
  return !!body && body.includes(" go_7+. ");
}

/** Zeile im Leser: „7plus: Teil 2 von 5 – 3 von 5 Teilen vorhanden“ bzw. Fehlergrund. */
export function sevenplusLabel(info: SevenPlusInfo, t: (key: string) => string): string {
  // Fertig mit Meldung (z. B. Satzordner nicht gelöscht) ist kein Fehler.
  if (info.message && !info.complete) return fill(t("mail_7p_error"), { message: engineText(info.message, t) });
  return fill(t("mail_7p_status"), { part: String(info.part), parts: String(info.parts), have: String(info.have) });
}

/**
 * Rubrik tippen: `OEVSV` oder `VEREINE/OEVSV` → NNTP-Name `ampr.bbs.oevsv` bzw.
 * `ampr.bbs.vereine.oevsv` (wie `openbcm::group_of_box_dir`); leer bei leerer Eingabe.
 * Die volle Box-Schreibweise setzt das Programm beim ersten Funk-Verzeichnis.
 */
export function groupOfBoxDir(input: string): string {
  const teile = input
    .trim()
    .toLowerCase()
    .split("/")
    .map((p) => p.trim())
    .filter((p) => p !== "");
  return teile.length ? `ampr.bbs.${teile.join(".")}` : "";
}

/** TCP-Weg nutzbar (ein, eingerichtet, nicht gescheitert). Ohne Angabe (altes Ereignis): wie bisher ja. */
export function tcpUsable(s: MailStatus | null | undefined): boolean {
  const r = s?.tcp;
  return r ? r.enabled && r.configured && r.state !== "failed" : true;
}

/** Effektive Rate bei 1200 Bd (Byte/s), wie die Schätzung im Programmkern. */
export const RADIO_RATE_1200 = 80;

/** Geschätzte Funkzeit in ganzen Minuten (aufgerundet, mindestens 1). */
export function airtimeMinutes(seconds: number): number {
  return Math.max(1, Math.ceil(seconds / 60));
}

/** Index in der Liste (nach Datum, neueste zuerst), vor dem die Lücke steht: hinter allen Titeln mit höherer Nummer. */
export function gapBefore(items: { article_no: number | null }[], gap: { lo: number }): number {
  const i = items.findIndex((m) => m.article_no !== null && m.article_no < gap.lo);
  return i < 0 ? items.length : i;
}
