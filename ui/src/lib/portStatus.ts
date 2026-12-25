// Anzeige des Portstatus (Titelleiste, Statusleiste, Ports-Seite).
import type { DeviceReport, ExtModemPortState, ExtModemType, ModemSettings, PortKind, PortSettings, PortStatus, Settings } from "./api";
import { engineText } from "./engineText";
import { fill } from "./i18n";
import { profileLabel, profilesOnPort } from "./ownCalls";

type Tr = (key: string) => string;

/**
 * Port ist ausgefallen (belegt/gesperrt oder anderer Fehler): erneuter Versuch möglich.
 * Ein getrennter KISS-Port (`Reconnecting`) baut sich selbst neu auf und zählt nicht dazu.
 */
export function portFailed(st: PortStatus | undefined): boolean {
  return st !== undefined && st !== "Up" && st !== "Off" && !portReconnecting(st);
}

/** Ohne Empfang seit so vielen ms gilt ein AXUDP-Port als „bereit, nichts empfangen“. */
export const RX_QUIET_MS = 10 * 60_000;

/** Kurze Dauer für „vor …“: „45 s“, „12 min“, „3 h“, „2 d“. */
export function agoText(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} d`;
}

/**
 * AXUDP kennt keine Verbindung: „bereit“ heißt nur, dass der lokale UDP-Port offen ist.
 * `true`, solange von der Gegenstelle seit `RX_QUIET_MS` (oder noch nie) nichts kam.
 */
export function rxQuiet(k: PortKind, st: PortStatus | undefined, lastRx: number | undefined, now: number): boolean {
  return k.type === "axudp" && st === "Up" && (lastRx === undefined || now - lastRx > RX_QUIET_MS);
}

/** Port eingeschaltet (ältere Einstellungen ohne `enabled`: an). */
export function portOn(p: PortSettings): boolean {
  return p.enabled !== false;
}

/** KISS-Port getrennt, Neuaufbau läuft von selbst. */
export function portReconnecting(st: PortStatus | undefined): st is { Reconnecting: string } {
  return typeof st === "object" && "Reconnecting" in st;
}

/** Kurzbezeichnung: Bereit, Aus, Belegt, Fehler, getrennt (verbinde neu). */
export function portLabel(st: PortStatus, tr: Tr): string {
  if (st === "Up") return tr("port_up");
  if (st === "Off") return tr("port_off");
  if ("Busy" in st) return tr("port_busy");
  if ("Reconnecting" in st) return tr("port_reconnecting");
  return tr("port_error");
}

/** Ausführlicher Fehlertext; leer bei bereitem Port. */
export function portDetail(st: PortStatus, tr: Tr): string {
  if (st === "Up" || st === "Off") return "";
  if ("Busy" in st) return fill(tr("port_busy_detail"), { port: String(st.Busy) });
  if ("Reconnecting" in st) return engineText(st.Reconnecting, tr);
  return engineText(st.Error, tr);
}

/** Kurzliste der Rufzeichen auf einem Port („OE2WAO (0–4), DL1ABC (0)“); ohne Zuordnung der Hinweis. */
export function portCallsText(s: Settings | null | undefined, portId: number, tr: Tr): string {
  const l = profilesOnPort(s, portId);
  return l.length ? l.map((x) => profileLabel(x.entry, x.profile)).join(", ") : tr("port_no_call");
}

/** Grundport eines Soundkanals (Soundkarte: der Port selbst, weiteres Modem: `base`); sonst `null`. */
export function soundBase(p: PortSettings): number | null {
  return p.kind.type === "soundcard" ? p.id : p.kind.type === "soundcard_modem" ? p.kind.base : null;
}

/**
 * Ports, deren Verbindungen ein Neustart von `p` trennt: Bei Soundkarte und weiterem Modem
 * startet die Engine den ganzen Kanal neu (Grundport und alle weiteren Modems), sonst nur `p`.
 */
export function channelPorts(p: PortSettings, all: readonly PortSettings[]): number[] {
  const b = soundBase(p);
  if (b === null) return [p.id];
  const weitere = all.filter((q) => q.kind.type === "soundcard_modem" && q.kind.base === b).map((q) => q.id);
  return [...new Set([b, p.id, ...weitere])];
}

/** Offene (nicht beendete) Verbindungen auf den Ports `ids`. */
export function openSessionsOn(ids: readonly number[], sessions: readonly { port: number; state: string }[]): number {
  return sessions.filter((x) => ids.includes(x.port) && x.state !== "Disconnected").length;
}

/**
 * Warum ein eingeschaltetes weiteres Modem nicht läuft (wie `no_channel_reason` der Engine):
 * Grundport fehlt, ist keine Soundkarte oder ist ausgeschaltet. Sonst leer.
 */
export function modemOffReason(p: PortSettings, all: readonly PortSettings[], tr: Tr): string {
  if (p.kind.type !== "soundcard_modem" || !portOn(p)) return "";
  const base = p.kind.base;
  const b = all.find((q) => q.id === base);
  if (!b) return fill(tr("port_base_missing"), { id: String(base) });
  const name = b.name.trim() || String(b.id);
  if (b.kind.type !== "soundcard") return fill(tr("port_base_not_soundcard"), { name });
  if (!portOn(b)) return fill(tr("port_base_off"), { name });
  return "";
}

/** Vorgabe des Modems (wie `ModemSettings::default()` im Backend): AFSK 1200 Bd, 1700/1000 Hz. */
export const MODEM_DEFAULT: ModemSettings = {
  mode: "afsk",
  baud: 1200,
  afsk_mid_hz: 1700,
  afsk_shift_hz: 1000,
  scrambler: true,
  fx25: 0,
};

/** Modem in Objektform; die alte Form `"afsk1200"` (bis 0.9.3) und fehlende Felder ergeben die Vorgabe. */
export function modemOf(m: ModemSettings | "afsk1200" | undefined): ModemSettings {
  return typeof m === "object" && m !== null ? { ...MODEM_DEFAULT, ...m } : { ...MODEM_DEFAULT };
}

/** Kurzname des Modems, z. B. „AFSK 1200 Bd“ oder „FSK 9600 Bd“. */
export function modemText(m: ModemSettings | "afsk1200" | undefined): string {
  const x = modemOf(m);
  return `${x.mode.toUpperCase()} ${x.baud} Bd`;
}

/** Adresse eines Ports für die Anzeige: Host:Port, serielles Gerät, Tongerät bzw. Modem. */
export function portAddress(k: PortKind): string {
  if (k.type === "axudp") return `${k.remote_host}:${k.remote_port}`;
  if (k.type === "kiss_tcp") return `${k.host}:${k.port}`;
  if (k.type === "soundcard") return k.input_device;
  if (k.type === "soundcard_modem") return modemText(k.modem);
  if (k.type === "external_modem") return `${EXT_MODEM_NAMES[k.modem]} ${k.host}:${k.port}`;
  return k.device;
}

/** Namen der externen Modems (nicht übersetzt). */
export const EXT_MODEM_NAMES: Record<ExtModemType, string> = { ardop: "ARDOP", vara_hf: "VARA HF", vara_fm: "VARA FM" };

/** i18n-Endung der Port-Art (`po_kind_…`, `po_tag_…`). */
export function kindKey(type: PortKind["type"]): string {
  return type === "external_modem" ? "ext_modem" : type;
}

/**
 * Ports aus `ids`, auf denen einzelne Frames (UI: Bake, APRS) möglich sind: Ein externes
 * Modem kennt nur Verbindungen.
 */
export function framePorts(ids: readonly number[], all: readonly PortSettings[]): number[] {
  return ids.filter((id) => !all.some((p) => p.id === id && p.kind.type === "external_modem"));
}

/** Zustand eines externen Modems als Zeile: Gegenstelle, Bandbreite, Kanal, Sendepuffer. */
export function extModemText(s: ExtModemPortState, tr: Tr): string {
  const teile: string[] = [];
  if (s.remote) teile.push(`${tr("info_em_remote")} ${s.remote}`);
  if (s.bandwidth) teile.push(`${s.bandwidth} Hz`);
  teile.push(tr(s.busy ? "port_dev_busy" : "port_dev_free"));
  teile.push(`${tr("info_em_buffer")} ${fill(tr("info_em_bytes"), { n: String(s.buffer) })}`);
  return teile.join(" · ");
}


/**
 * Kurzzeile zur Gerätemeldung, z. B. „TH-D75 1.03 · 9600 Bd · Band A · Kanal frei · TNC bereit“.
 * Leer, wenn das Gerät nichts gemeldet hat.
 */
export function deviceText(d: DeviceReport | undefined, tr: Tr): string {
  if (!d) return "";
  const teile: string[] = [];
  const geraet = [d.model, d.firmware].filter(Boolean).join(" ");
  if (geraet) teile.push(geraet);
  if (d.radio_baud) teile.push(`${d.radio_baud} Bd`);
  if (d.band !== null) teile.push(fill(tr("port_dev_band"), { band: d.band === 1 ? "B" : "A" }));
  if (d.busy !== null) teile.push(tr(d.busy ? "port_dev_busy" : "port_dev_free"));
  if (d.tnc_on !== null) teile.push(tr(d.tnc_on ? "port_dev_tnc_on" : "port_dev_tnc_refused"));
  return teile.join(" · ");
}

/**
 * TNC-Parameter eines KISS-Ports, wie hamterm sie sendet; „Werte des Geräts“, wenn es keine sendet
 * (KISS kann sie nicht auslesen). Leer bei AXUDP.
 */
export function tncText(k: PortKind, tr: Tr): string {
  if (k.type === "axudp" || k.type === "external_modem") return "";
  // Weiteres Modem: eigene TXDELAY und TXTAIL; Persistenz, Slottime und Duplex hat der Grundport.
  if (k.type === "soundcard_modem")
    return fill(tr("port_tnc_modem"), { txdelay: String(k.txdelay_ms), tail: String(k.txtail_ms) });
  const p = k.tnc;
  // Die Soundkarte hat kein Gerät mit eigenen Werten: hamterm ist der TNC.
  if (k.type === "soundcard" && !p) return "";
  if (!p || (k.type !== "soundcard" && p.use_device)) return tr("port_tnc_device");
  const werte = fill(tr("port_tnc_params"), {
    txdelay: String(p.txdelay_ms),
    persist: String(p.persist),
    slot: String(p.slottime_ms),
    tail: String(p.txtail_ms),
  });
  return p.full_duplex ? `${werte} · ${tr("port_tnc_duplex")}` : werte;
}
