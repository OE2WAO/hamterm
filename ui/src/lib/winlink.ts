// Winlink in MAIL: Adressprüfung wie im Backend, Grenzen und Sichtbarkeit des Kontos.
import type { Settings, WinlinkStatus } from "./api";
import { callEntry } from "./ownCalls";
import { emergencyOn } from "./emergency";

/** Längster Betreff (Winlink-Grenze 128 Zeichen, wl2k-go/CMS; wie `SUBJECT_MAX` in `src-tauri/src/winlink.rs`). */
export const WINLINK_SUBJECT_MAX = 128;

/**
 * Ab dieser Gesamtgröße der Anhänge ein Hinweis beim Schreiben (kein Verbot): Winlink-Doku nennt
 * 120 KB als übliche Größengrenze einer Nachricht. Die harte technische Grenze (8 MB, `MAX_MESSAGE`
 * in `b2f.rs`) prüft das Backend.
 */
export const WINLINK_ATTACH_WARN = 120 * 1024;

const steuer = /\p{Cc}/u;

/** Rufzeichen (auch mit SSID) wie `is_callsign` in `address.rs`: 3–7 Zeichen, Buchstabe und Ziffer, optional `-0`…`-99`. */
function isCallsign(s: string): boolean {
  const i = s.indexOf("-");
  const base = i < 0 ? s : s.slice(0, i);
  if (i >= 0 && !/^[0-9]{1,2}$/.test(s.slice(i + 1))) return false;
  return /^[A-Za-z0-9]{3,7}$/.test(base) && /[0-9]/.test(base) && /[A-Za-z]/.test(base);
}

/** Internet-Adresse wie `is_internet` in `address.rs` (höchstens 254 Byte). */
function isInternet(s: string): boolean {
  const at = s.indexOf("@");
  if (at < 0) return false;
  const local = s.slice(0, at);
  const domain = s.slice(at + 1);
  const verboten = /[<>,;:"]/;
  return (
    new TextEncoder().encode(s).length <= 254 &&
    local !== "" &&
    !domain.includes("@") &&
    !/\s/u.test(s) &&
    !steuer.test(s) &&
    !verboten.test(local) &&
    domain.includes(".") &&
    !domain.startsWith(".") &&
    !domain.endsWith(".") &&
    !domain.includes("..") &&
    !verboten.test(domain)
  );
}

/**
 * Gültige Winlink-Empfängeradresse – dieselben Regeln wie `address::validate` im Backend
 * (`crates/hamterm-app/src/mail/winlink/address.rs`, nach wl2k-go, MIT): Rufzeichen,
 * `RUF@winlink.org` oder Internet-Adresse; ein Präfix `SMTP:` ist erlaubt; keine Steuerzeichen.
 */
export function winlinkAddressValid(addr: string): boolean {
  let a = addr.trim();
  if (!a || steuer.test(a)) return false;
  if (a.slice(0, 5).toLowerCase() === "smtp:") a = a.slice(5);
  const at = a.indexOf("@");
  if (at < 0) return isCallsign(a);
  if (a.slice(at + 1).toLowerCase() === "winlink.org") return isCallsign(a.slice(0, at));
  return isInternet(a);
}

/** Empfängerliste aufteilen wie `split_addrs` im Backend: Komma/Semikolon, leere weglassen. */
export function splitWinlinkAddrs(s: string): string[] {
  return s
    .split(/[,;]/)
    .map((a) => a.trim())
    .filter((a) => a !== "");
}

/**
 * Bis zur Registrierung von hamterm beim Winlink-Team laufen Release-Bauten im Testbetrieb (nur Telnet zum
 * Test-Server). Voll freigeben für einen eigenen Bau mit `VITE_HAMTERM_WINLINK=1`; Tests und Entwicklungsserver
 * sind immer freigegeben (wie `WINLINK_RELEASED` in settings.rs).
 */
export const WINLINK_RELEASED: boolean = import.meta.env.VITE_HAMTERM_WINLINK === "1" || import.meta.env.MODE === "test" || import.meta.env.DEV;

/** Test-Server des Testbetriebs (wie `WINLINK_TEST_HOST`/`WINLINK_TEST_PORT` in settings.rs). */
export const WINLINK_TEST_HOST = "cms-z.winlink.org";
export const WINLINK_TEST_PORT = 8772;

let testModeOverride: boolean | null = null;

/** Testbetrieb: Winlink nur über Telnet zum Test-Server, kein Packet. */
export function winlinkTestMode(): boolean {
  return testModeOverride ?? !WINLINK_RELEASED;
}

/** Nur für Tests: Testbetrieb erzwingen; `null` stellt den Bau-Zustand wieder her. */
export function setWinlinkTestModeForTests(on: boolean | null): void {
  testModeOverride = on;
}

/**
 * Winlink ist verfügbar. Vorübergehend an die Notfallfunktionen gekoppelt; das ist die einzige
 * Stelle dieser Kopplung in der Oberfläche. Dieselbe Regel wie `Settings::emergency_on` im Backend:
 * eingeschaltet und Rechtshinweis bestätigt.
 */
export function winlinkAllowed(s: Settings | null | undefined): boolean {
  return emergencyOn(s);
}

/** Packet-Weg verfügbar (im Testbetrieb nie). */
export function winlinkPacketAllowed(s: Settings | null | undefined): boolean {
  return winlinkAllowed(s) && !winlinkTestMode();
}

/** Winlink wirksam für dieses Rufzeichen: freigegeben und „Winlink nutzen“ an (`calls[].winlink.enabled`). */
export function winlinkEnabled(s: Settings | null | undefined, call: string): boolean {
  return winlinkAllowed(s) && callEntry(s, call)?.winlink?.enabled === true;
}

/** Winlink über Telnet wirksam (fehlender Schalter zählt als an). */
export function winlinkTelnetOn(s: Settings | null | undefined, call: string): boolean {
  return winlinkEnabled(s, call) && callEntry(s, call)?.winlink?.telnet_enabled !== false;
}

/** Winlink über Packet wirksam. */
export function winlinkPacketOn(s: Settings | null | undefined, call: string): boolean {
  return winlinkPacketAllowed(s) && winlinkEnabled(s, call) && callEntry(s, call)?.winlink?.packet?.enabled === true;
}

/** Funkmodem-Weg verfügbar (im Testbetrieb nie). */
export function winlinkModemAllowed(s: Settings | null | undefined): boolean {
  return winlinkPacketAllowed(s);
}

/** Winlink über Funkmodem wirksam. */
export function winlinkModemOn(s: Settings | null | undefined, call: string): boolean {
  return winlinkModemAllowed(s) && winlinkEnabled(s, call) && callEntry(s, call)?.winlink?.modem?.enabled === true;
}

/** Gateway des Funkmodem-Wegs wie `modem_gateway_valid` im Backend: AX.25-Rufzeichen, SSID (0-15) nicht nötig. */
export function winlinkModemGatewayValid(g: string): boolean {
  const m = /^[A-Za-z0-9]{1,6}(?:-([0-9]+))?$/.exec(g);
  return m !== null && Number(m[1] ?? 0) <= 15;
}

/** i18n-Schlüssel des Namens eines Winlink-Wegs (bzw. PR-Box-Wegs). */
export function routeNameKey(route: string): string {
  return route === "modem" ? "wl_route_modem" : `mail_route_${route}`;
}

/**
 * Gruppe „Winlink“ in der Ordnerspalte zeigen: nie ohne Freigabe; sonst eingeschaltet oder
 * Winlink-Mails vorhanden (ungelesen/Postausgang laut Stand; schon einmal abgeglichen = es kann Mails geben).
 */
export function winlinkGroupVisible(s: Settings | null | undefined, call: string, st: WinlinkStatus | null | undefined): boolean {
  if (!winlinkAllowed(s)) return false;
  if (winlinkEnabled(s, call)) return true;
  if (!st) return false;
  return st.counts.inbox_unread > 0 || st.counts.outbox > 0 || (st.counts.drafts ?? 0) > 0 || st.last_ok_ms !== null;
}
