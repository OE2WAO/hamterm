// TRACE: mitgelesene fremde Verbindung als Unterhaltung (Tab in MONITOR).
import { get, writable } from "svelte/store";
import { traceStart, traceStop } from "./api";
import type { TraceItem, TraceSys } from "./api";
import { lastError, type TermStyle } from "./stores";

export const TRACE_MAX_BLOCKS = 5000;

export type TraceBlock =
  | { kind: "text"; time_ms: number; from: string; text: string }
  | { kind: "sys"; time_ms: number; sys: TraceSys; from: string | null };

export interface Trace {
  id: number;
  port: number;
  a: string;
  b: string;
  caller: string;
  blocks: TraceBlock[];
}

export const traces = writable<Trace[]>([]);
/** Gewählter Tab in MONITOR: null = Monitor, sonst Spur-Kennung. */
export const monitorTab = writable<number | null>(null);

/** Stil je TRACE-Tab, abweichend von der Einstellung Terminal-Stil; gilt nur, solange der Tab offen ist. */
export const traceStyleOverride = writable<Record<number, TermStyle>>({});

/** Schaltet den Stil eines TRACE-Tabs zwischen Messenger und Einfach um. */
export function toggleTraceStyle(id: number, global: TermStyle): void {
  traceStyleOverride.update((m) => {
    const neu: TermStyle = (m[id] ?? global) === "simple" ? "messenger" : "simple";
    const { [id]: _w, ...rest } = m;
    return neu === global ? rest : { ...rest, [id]: neu };
  });
}

/** Einträge vor der Antwort auf TraceStart, je Kennung (nur solange ein Start läuft). */
const pending = new Map<number, TraceItem[]>();
/** Laufende Starts je Port und Stationspaar (Reihenfolge egal). */
const inFlight = new Map<string, Promise<void>>();
/** Geschlossene Spuren: späte Einträge dafür werden verworfen. */
const closed = new Set<number>();

const pairKey = (port: number, a: string, b: string) => `${port}|${[a, b].sort().join("|")}`;

/** Nur für Tests: Anzahl gepufferter Kennungen. */
export function pendingCount(): number {
  return pending.size;
}

const normalize = (s: string) => s.replace(/\r\n/g, "\n").replace(/\r/g, "\n");

/** Hängt Einträge an: Text derselben Seite wird bis zum Zeilenende zusammengefügt. */
export function appendItems(blocks: TraceBlock[], items: TraceItem[]): TraceBlock[] {
  const out = blocks.slice();
  for (const it of items) {
    if (it.kind === "sys") {
      out.push({ ...it });
      continue;
    }
    const text = normalize(it.text);
    const last = out[out.length - 1];
    if (last && last.kind === "text" && last.from === it.from && !/[\r\n]$/.test(last.text)) {
      out[out.length - 1] = { ...last, text: last.text + text };
    } else {
      out.push({ kind: "text", time_ms: it.time_ms, from: it.from, text });
    }
  }
  return out.length > TRACE_MAX_BLOCKS ? out.slice(out.length - TRACE_MAX_BLOCKS) : out;
}

function callerOf(items: TraceItem[], current: string): string {
  let caller = current;
  for (const it of items) {
    if (it.kind === "sys" && (it.sys === "start" || it.sys === "connect") && it.from) caller = it.from;
  }
  return caller;
}

export function applyTraceEvent(id: number, items: TraceItem[]): void {
  if (!get(traces).some((x) => x.id === id)) {
    // Puffern nur, solange ein Start auf seine Antwort wartet; sonst verwerfen.
    if (inFlight.size > 0 && !closed.has(id)) pending.set(id, [...(pending.get(id) ?? []), ...items]);
    return;
  }
  traces.update((l) =>
    l.map((x) => (x.id === id ? { ...x, caller: callerOf(items, x.caller), blocks: appendItems(x.blocks, items) } : x)),
  );
}

export function openTrace(port: number, a: string, b: string): Promise<void> {
  const same = get(traces).find((x) => x.port === port && ((x.a === a && x.b === b) || (x.a === b && x.b === a)));
  if (same) {
    monitorTab.set(same.id);
    return Promise.resolve();
  }
  // Zweiter Klick auf dasselbe Paar vor der Antwort: keine zweite Spur.
  const key = pairKey(port, a, b);
  const running = inFlight.get(key);
  if (running) return running;
  const job = startTrace(port, a, b).finally(() => {
    inFlight.delete(key);
    // Kein Start mehr offen: übrig gebliebene Puffer gehören zu niemandem.
    if (inFlight.size === 0) pending.clear();
  });
  inFlight.set(key, job);
  return job;
}

async function startTrace(port: number, a: string, b: string): Promise<void> {
  try {
    const id = await traceStart(port, a, b);
    traces.update((l) => [...l, { id, port, a, b, caller: "", blocks: [] }]);
    const buffered = pending.get(id);
    pending.delete(id);
    if (buffered) applyTraceEvent(id, buffered);
    monitorTab.set(id);
  } catch (err) {
    lastError.set(String(err));
  }
}

export async function closeTrace(id: number): Promise<void> {
  try {
    await traceStop(id);
  } catch (err) {
    lastError.set(String(err));
  }
  pending.delete(id);
  closed.add(id);
  traceStyleOverride.update((m) => {
    const { [id]: _w, ...rest } = m;
    return rest;
  });
  traces.update((l) => l.filter((x) => x.id !== id));
  if (get(monitorTab) === id) monitorTab.set(null);
}
