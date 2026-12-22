// Reine Logik des Monitors: Sichtbarkeit, Ringpuffer, Anzeigehilfen.
import type { FrameSummary, MonitorEntry, MonitorSettings } from "./api";

export type MonitorOpts = Omit<MonitorSettings, "dock_open" | "details"> & { filter: string };

/** Obergrenze des Monitor-Puffers. */
export const MONITOR_BUFFER = 5000;

/** Wählbare Zahlen angezeigter Zeilen (Optionen → Monitor). */
export const MONITOR_LINES = [500, 1000, 2000, 5000] as const;

/** Hängt einen Eintrag an; die ältesten fallen heraus. Die Eingabeliste bleibt unverändert. */
export function pushEntry(list: MonitorEntry[], e: MonitorEntry, max = MONITOR_BUFFER): MonitorEntry[] {
  const n = list.length >= max ? list.slice(list.length - max + 1) : list.slice();
  n.push(e);
  return n;
}

function trifft(e: MonitorEntry, q: string): boolean {
  const s = e.summary;
  if (!s) return e.text.toUpperCase().includes(q);
  return (
    s.src.toUpperCase().includes(q) ||
    s.dst.toUpperCase().includes(q) ||
    s.via.some(([c]) => c.toUpperCase().includes(q))
  );
}

/**
 * Filtert nach Schaltern (Status/Debug) und Rufzeichen-Teilstring. Info und UI blenden
 * keine Zeilen aus, sondern nur deren Inhalt (`withContentSwitch`).
 */
export function visible(entries: MonitorEntry[], opts: MonitorOpts): MonitorEntry[] {
  const q = opts.filter.trim().toUpperCase();
  return entries.filter((e) => {
    if (e.dir === "Debug") {
      if (!opts.debug) return false;
    } else if (e.summary) {
      if (e.summary.category === "Status" && !opts.status) return false;
    }
    return !q || trifft(e, q);
  });
}

/** Einträge ohne Inhalt, je Original einmal (gleiches Objekt = Zeile wird nicht neu gezeichnet). */
const ohneInhalt = new WeakMap<MonitorEntry, MonitorEntry>();

/** Schalter Info bzw. UI aus: Der Frame bleibt mit Kopf und Details, Text, Klartext und Hex entfallen. */
export function withContentSwitch(e: MonitorEntry, opts: Pick<MonitorOpts, "info" | "ui">): MonitorEntry {
  const c = e.summary?.category;
  if (e.dir === "Debug" || !((c === "Info" && !opts.info) || (c === "Ui" && !opts.ui))) return e;
  let k = ohneInhalt.get(e);
  if (!k) {
    k = { ...e, text: "", raw: [], plain: undefined, plain_missing: false };
    ohneInhalt.set(e, k);
  }
  return k;
}

/** Hex-Darstellung der Rohbytes, nach `max` Bytes gekürzt. */
export function hexOf(raw: number[], max = 64): string {
  const h = raw
    .slice(0, max)
    .map((b) => b.toString(16).padStart(2, "0"))
    .join(" ");
  return raw.length > max ? `${h} …` : h;
}

const pidText = (pid: number | null): string => (pid === null ? "" : `PID ${pid.toString(16).toUpperCase().padStart(2, "0")} · `);

/**
 * Frame-Art in der Kurzform der Packet-Monitore: `SABM+`, `UA-`, `I42`
 * (N(S)=4, N(R)=2), `I75+`, `RR3-`, `REJ1-`. N(S) = eigene Folgenummer,
 * N(R) = nächste erwartete der Gegenrichtung (je 0–7); `+` = Poll-Bit im
 * Kommando, `-` = Final-Bit in der Antwort.
 */
export function kindLabel(s: FrameSummary): string {
  return `${s.kind}${s.ns ?? ""}${s.nr ?? ""}${pfMark(s)}`;
}

const pfMark = (s: FrameSummary): string => (s.pf === "P" ? "+" : s.pf === "F" ? "-" : "");

/** Erklärung der Kurzform eines Frames (Tooltip), z. B. „N(S) 4 · N(R) 2 · Poll“. */
export function kindTitle(s: FrameSummary, tr: (k: string) => string): string {
  const teile: string[] = [];
  if (s.ns !== null) teile.push(`${tr("mon_ns")} ${s.ns}`);
  if (s.nr !== null) teile.push(`${tr("mon_nr")} ${s.nr}`);
  if (s.pf === "P") teile.push(tr("mon_poll"));
  if (s.pf === "F") teile.push(tr("mon_final"));
  return teile.join(" · ");
}

/**
 * Kurzangaben zu einem Frame (Spalte „Details“): PID = Protokollkennung
 * (F0 = reiner Text) und Länge der Nutzdaten in Byte; Folgenummern und
 * Poll/Final stehen in der Frame-Art (`kindLabel`).
 */
export function detail(s: FrameSummary): string {
  if (s.kind === "I" || s.kind === "UI") return `${pidText(s.pid)}${s.len} B`;
  return "";
}
