// Vorschläge für das Feld „Gegenstelle“ im Dialog „Neue Verbindung“.

import type { LogEntry, Station } from "./api";

export const SUGGEST_MAX = 8;

export interface CallSuggestion {
  call: string;
  /** Name aus dem Stationsverzeichnis (leer bei zuletzt angerufenen). */
  name: string;
  /** Bevorzugter Port der Station, sonst `null`. */
  port: number | null;
  recent: boolean;
}

/** Zuletzt ausgehend angerufene Rufzeichen, neueste zuerst, ohne Doppelte. */
export function recentOutgoing(log: LogEntry[], max = SUGGEST_MAX): string[] {
  const out: string[] = [];
  for (const e of [...log].filter((e) => !e.incoming).sort((a, b) => b.started_ms - a.started_ms)) {
    const c = e.remote.toUpperCase();
    if (!out.includes(c)) out.push(c);
    if (out.length >= max) break;
  }
  return out;
}

/**
 * Port-Vorschlag für eine neue Verbindung zu `call` (genau dieses Rufzeichen
 * mit SSID): bevorzugter Port aus dem Stationsverzeichnis, sonst der Port der
 * letzten ausgehenden Verbindung, die zustande kam (fehlgeschlagene Versuche
 * zählen nicht). `null` = kein Vorschlag.
 */
export function suggestPort(call: string, log: LogEntry[], stations: Station[]): number | null {
  const c = call.trim().toUpperCase();
  if (!c) return null;
  const st = stations.find((s) => s.call.toUpperCase() === c);
  if (st?.preferred_port != null) return st.preferred_port;
  let best: LogEntry | null = null;
  for (const e of log) {
    if (e.incoming || e.connected_ms === null || e.remote.toUpperCase() !== c) continue;
    if (!best || e.started_ms > best.started_ms) best = e;
  }
  return best ? best.port_id : null;
}

/**
 * Liste unter dem Feld: ohne Eingabe die zuletzt angerufenen, sonst zuerst
 * passende zuletzt angerufene (Anfang des Rufzeichens), dann Stationen.
 * Das bereits vollständig eingegebene Rufzeichen erscheint nicht.
 */
export function buildSuggestions(query: string, recent: string[], stations: Station[], max = SUGGEST_MAX): CallSuggestion[] {
  const q = query.trim().toUpperCase();
  const out: CallSuggestion[] = [];
  const name = (c: string): Station | undefined => stations.find((s) => s.call === c);
  for (const c of recent) {
    if (c === q || (q && !c.startsWith(q))) continue;
    const s = name(c);
    out.push({ call: c, name: s?.name ?? "", port: s?.preferred_port ?? null, recent: true });
  }
  if (q) {
    for (const s of stations) {
      if (s.call === q || out.some((o) => o.call === s.call)) continue;
      out.push({ call: s.call, name: s.name, port: s.preferred_port, recent: false });
    }
  }
  return out.slice(0, max);
}
