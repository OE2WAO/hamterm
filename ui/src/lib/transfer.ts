// Hilfen für die Dateiübertragung (AutoBIN, DIDADIT, YAPP): Anzeige. Den Kompressionsvorschlag
// liefert `file_info` (`suggest_zip`, Liste der gepackten Formate nur im Rust-Teil).
import type { LinkStats, TransferInfo, TransferProtocol, TransferState, TxCompression } from "./api";

/** Größte Datei in beide Richtungen (10 MB, wie `MAX_FILE_BYTES` der Engine). */
export const MAX_FILE_BYTES = 10 * 1024 * 1024;

/** Wählbare Verfahren beim Senden (7plus geht über die Mail, hamterm nur im hamterm-Modus). */
export type SendProtocol = Exclude<TransferProtocol, "7plus" | "hamterm">;

/** Kompressionen je Verfahren; DIDADIT kennt kein //COMP. */
export const COMPRESSIONS: Record<SendProtocol, TxCompression[]> = {
  autobin: ["none", "zip", "huffman"],
  didadit: ["none", "zip"],
  yapp: ["none", "zip", "huffman"],
};

/**
 * Kompression nach einem Wechsel des Verfahrens: `current`, wenn erlaubt,
 * sonst `suggest`; gilt auch dieser nicht, "none".
 */
export function compressionFor(p: SendProtocol, current: TxCompression, suggest: TxCompression): TxCompression {
  const erlaubt = COMPRESSIONS[p];
  if (erlaubt.includes(current)) return current;
  return erlaubt.includes(suggest) ? suggest : "none";
}

const LABELS: Record<TransferProtocol, string> = { autobin: "AutoBIN", didadit: "DIDADIT", yapp: "YAPP", "7plus": "7plus", hamterm: "hamterm" };

/** Anzeigename des Verfahrens (Leiste, Systemzeilen). */
export function protocolLabel(p: TransferProtocol): string {
  return LABELS[p] ?? p;
}

/** Läuft die Übertragung noch (wartet auf die Gegenstelle oder überträgt)? */
export function isActive(s: TransferState): boolean {
  return s === "waiting" || s === "running";
}

/** Beginn der Datenphase einer Übertragung (Zeitpunkt in ms, bis dahin übertragene Bytes). */
export interface RateStart {
  t: number;
  done: number;
}

/** Kürzeste Messdauer, ab der eine Geschwindigkeit angezeigt wird (ms). */
export const RATE_MIN_MS = 1000;

/**
 * Mittlere Geschwindigkeit in Bytes/s seit `start`; `null`, solange weniger
 * als `RATE_MIN_MS` vergangen sind (zu ungenau).
 */
export function rate(start: RateStart, done: number, now: number): number | null {
  const ms = now - start.t;
  if (!(ms >= RATE_MIN_MS)) return null;
  return Math.max(0, done - start.done) / (ms / 1000);
}

/** Fortschritt in Prozent (0–100, ganzzahlig abgerundet). */
export function percent(x: Pick<TransferInfo, "done" | "size">): number {
  if (!(x.size > 0)) return 0;
  return Math.max(0, Math.min(100, Math.floor((x.done / x.size) * 100)));
}

/** Bilder, die der Dialog „Datei übertragen“ aufbereiten kann (nach Dateiendung). */
export function isImageName(name: string): boolean {
  return /\.(jpe?g|png)$/i.test(name);
}

/** Ausschnitt aus `DataTransfer`, den das Einfügen braucht. */
export interface ClipboardLike {
  items: ArrayLike<{ kind: string; type: string; getAsFile(): Blob | null }>;
  getData(format: string): string;
}

/** Enthält das Einfügen Text? Dann fügt das Feld ihn wie gewohnt ein. */
export function hasPastedText(data: ClipboardLike | null | undefined): boolean {
  return !!data && data.getData("text/plain") !== "";
}

/**
 * Bild aus der Zwischenablage, wenn sie eines und keinen Text enthält (Text geht vor:
 * Office-Programme legen beim Kopieren von Text zusätzlich ein Bild davon ab).
 */
export function pastedImage(data: ClipboardLike | null | undefined): Blob | null {
  if (!data || hasPastedText(data)) return null;
  for (let i = 0; i < data.items.length; i++) {
    const it = data.items[i];
    if (it.kind === "file" && it.type.startsWith("image/")) return it.getAsFile();
  }
  return null;
}

/** Länge eines Frames ohne Info-Feld (Adressen, Steuerung, FCS) und je Digipeater, wie im Kern (`rtt.rs`). */
const FRAME_OVERHEAD = 16;
const DIGI_BYTES = 7;
/** Angenommene Grundzeit je Fenster ohne Messung (TX-Delay, Bestätigung) in ms. */
const GUESS_BASE_MS = 1000;
/** Dateiblöcke im hamterm-Modus: Mindestzahl und Sendezeit-Vorlauf, wie `file.rs`. */
const FILE_WINDOW_BLOCKS = 2;
const FILE_AHEAD_MS = 5000;

/**
 * Unbestätigte Dateiblöcke im hamterm-Modus (wie `file_window` der Engine): so viele, wie in 5 s
 * Sendezeit passen, mindestens 2, höchstens Link-Fenster weniger eins; ohne Messung 2.
 */
export function fileWindow(perByteUs: number | null | undefined, paclen: number, window: number): number {
  if (perByteUs == null) return FILE_WINDOW_BLOCKS;
  const most = Math.max(window - 1, FILE_WINDOW_BLOCKS);
  const perBlockMs = Math.max(1, Math.ceil((perByteUs * (paclen + FRAME_OVERHEAD)) / 1000));
  return Math.min(most, Math.max(FILE_WINDOW_BLOCKS, Math.floor(FILE_AHEAD_MS / perBlockMs)));
}

/**
 * Erreichbare Nutzrate der Verbindung in Bytes/s aus dem Laufzeit-Modell des Links: ein volles
 * Fenster (`window` × `paclen` plus Rahmen) braucht `Grundzeit + Zeit je Byte × Byte` bis zur
 * Bestätigung. Ohne Messung (`measured: false`) gelten die Funk-Datenrate des Ports
 * (10 Bit je Byte) und eine Grundzeit von 1 s. Ruhezeiten der Verbindung zählen nicht mit.
 * `hamterm`: Verfahren hamterm, das Fenster der Dateiblöcke nach `fileWindow`.
 */
export function linkRate(
  stats: Pick<LinkStats, "rtt_base_ms" | "rtt_per_byte_us" | "window" | "maxframe" | "paclen"> | null,
  radioBaud: number | undefined,
  digis: number,
  hamterm = false,
): { rate: number; measured: boolean; baud: number } {
  const baud = radioBaud && radioBaud > 0 ? radioBaud : 1200;
  const p = Math.max(1, stats?.paclen ?? 256);
  const linkW = Math.max(1, stats?.window ?? stats?.maxframe ?? 4);
  const perByte = stats?.rtt_per_byte_us;
  const w = hamterm ? fileWindow(perByte, p, linkW) : linkW;
  const payload = w * p;
  const onAir = w * (p + FRAME_OVERHEAD + DIGI_BYTES * Math.max(0, digis));
  const base = stats?.rtt_base_ms;
  const measured = base != null && perByte != null;
  const ms = measured ? base + (perByte / 1000) * onAir : GUESS_BASE_MS + (10_000 / baud) * onAir;
  return { rate: (payload * 1000) / Math.max(ms, 1), measured, baud };
}

/** Dauer für die Anzeige: ganze Sekunden (mindestens 1) unter einer Minute, sonst gerundete Minuten. */
export function durationParts(bytes: number, rate: number): { unit: "s" | "min"; n: number } {
  const sec = Math.max(1, Math.round(bytes / Math.max(rate, 1)));
  return sec >= 60 ? { unit: "min", n: Math.round(sec / 60) } : { unit: "s", n: sec };
}
