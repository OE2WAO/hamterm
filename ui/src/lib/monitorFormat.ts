// Reine Textformate des Monitors (Anzeige und Kopie): „hamterm“-Spalten und klassisches TNC.
import type { MonitorEntry, MonitorFormat } from "./api";
import { detail, hexOf, kindLabel } from "./monitorFilter";

export interface FormatOpts {
  showTime: boolean;
  showHex: boolean;
  showDetails: boolean;
  /** Port-Name je Eintrag oder null (Spalte aus). */
  portName: (e: MonitorEntry) => string | null;
  /** Beschriftung „Klartext“ und Hinweis „Verlauf fehlt“ (übersetzt). */
  plainLabel: string;
  plainMissing: string;
}

/** Uhrzeit `HH:MM:SS` (24 h, lokale Zeit), wie in der Spaltenansicht. */
export function timeOf(e: MonitorEntry): string {
  const d = new Date(e.time_ms);
  const z = (n: number): string => String(n).padStart(2, "0");
  return `${z(d.getHours())}:${z(d.getMinutes())}:${z(d.getSeconds())}`;
}

/** Zeilen eines Textes; Zeilenende `\r\n`, `\r` oder `\n`, abschließende leere Zeilen entfallen. */
function textLines(text: string): string[] {
  const l = text.split(/\r\n|\r|\n/);
  while (l.length && l[l.length - 1] === "") l.pop();
  return l;
}

function viaOf(e: MonitorEntry): [string, boolean][] {
  return e.summary ? e.summary.via : [];
}

/** Kopfzeile des TNC-Formats (nur die Kopfzeile, ohne Text). */
export function tncHead(e: MonitorEntry, o: FormatOpts): string {
  const time = o.showTime ? `${timeOf(e)} ` : "";
  if (e.dir === "Debug") return `${time}*** ${textLines(e.text)[0] ?? ""}`.trimEnd();
  const port = o.portName(e);
  const pre = time + (port ? `${port}: ` : "");
  const s = e.summary;
  if (!s) return `${pre}?`;
  const digis = viaOf(e)
    .map(([c, used]) => `,${c}${used ? "*" : ""}`)
    .join("");
  const det =
    o.showDetails && (s.kind === "I" || s.kind === "UI") && s.pid !== null
      ? ` pid=${s.pid.toString(16).toUpperCase().padStart(2, "0")} len=${s.len}`
      : "";
  return `${pre}${s.src}>${s.dst}${digis} <${kindLabel(s)}${det}>${textLines(e.text).length > 0 ? ":" : ""}`;
}

function extraLines(e: MonitorEntry, o: FormatOpts): string[] {
  const l: string[] = [];
  if (e.plain != null) l.push(`${o.plainLabel} ${e.plain}`);
  else if (e.plain_missing) l.push(o.plainMissing);
  if (o.showHex && e.dir !== "Debug" && e.raw.length) l.push(hexOf(e.raw));
  return l;
}

/** Alle Zeilen eines Frames im TNC-Format: Kopf, Textzeilen, Klartext, Hex. */
export function tncLines(e: MonitorEntry, o: FormatOpts): string[] {
  const text = textLines(e.text);
  // Debug trägt die erste Textzeile schon im Kopf.
  const rest = e.dir === "Debug" ? text.slice(1) : text;
  return [tncHead(e, o), ...rest, ...extraLines(e, o)];
}

interface Row {
  time: string;
  port: string | null;
  dir: string;
  path: string;
  kind: string;
  text: string[];
  det: string;
  extra: string[];
}

function rowOf(e: MonitorEntry, o: FormatOpts): Row {
  const s = e.summary;
  const debug = e.dir === "Debug";
  const via = viaOf(e)
    .map(([c, used]) => c + (used ? "*" : ""))
    .join(",");
  return {
    time: o.showTime ? timeOf(e) : "",
    port: o.portName(e) || null,
    dir: debug ? "⚙" : e.dir === "Tx" ? "▶" : "◀",
    path: debug ? "hamterm" : s ? `${s.src}>${s.dst}${via ? ` via ${via}` : ""}` : "",
    kind: debug ? "DBG" : s ? kindLabel(s) : "?",
    text: textLines(e.text),
    det: o.showDetails && !debug && s ? detail(s) : "",
    extra: extraLines(e, o),
  };
}

const SEP = "  ";

/** Zeilen im hamterm-Format: Spalten Port, Pfad und Art auf die längste Breite der Menge aufgefüllt. */
export function hamtermBlock(entries: MonitorEntry[], o: FormatOpts): string[] {
  const rows = entries.map((e) => rowOf(e, o));
  const width = (f: (r: Row) => string): number => rows.reduce((m, r) => Math.max(m, f(r).length), 0);
  const wPort = width((r) => r.port ?? "");
  const hasPort = rows.some((r) => r.port !== null);
  const wPath = width((r) => r.path);
  const wKind = width((r) => r.kind);
  const out: string[] = [];
  for (const r of rows) {
    const head: string[] = [];
    if (r.time) head.push(r.time);
    if (hasPort) head.push((r.port ?? "").padEnd(wPort));
    head.push(r.dir);
    if (wPath) head.push(r.path.padEnd(wPath));
    head.push(r.kind.padEnd(wKind));
    const headText = head.join(SEP);
    const indent = " ".repeat(headText.length + SEP.length);
    const first = [headText, r.text[0] ?? "", r.det].filter((p, i) => i === 0 || p !== "");
    out.push(first.join(SEP).trimEnd());
    for (const l of [...r.text.slice(1), ...r.extra]) out.push((indent + l).trimEnd());
  }
  return out;
}

/** Text für die Zwischenablage; Zeilen mit `\n`, kein Zeilenumbruch am Ende. */
export function copyText(entries: MonitorEntry[], format: MonitorFormat, o: FormatOpts): string {
  const lines = format === "tnc" ? entries.flatMap((e) => tncLines(e, o)) : hamtermBlock(entries, o);
  return lines.join("\n");
}
