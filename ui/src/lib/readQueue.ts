// Lesen aufgelisteter Nachrichten im Terminal: Auswahl je Sitzung und Reihe der Lesebefehle.
// Der nächste Befehl geht erst hinaus, wenn die Box wieder ihren Prompt zeigt.
import { get, writable } from "svelte/store";
import { send, type SessionId } from "./api";
import { isPrompt, lastLine, type BoxKind, type ListRow } from "./boxList";
import { errText } from "./engineText";
import { addCommand, addSendError, setCommandSend } from "./stores";

export interface ReadQueue {
  kind: BoxKind;
  prompt: string;
  /** Noch nicht gesendete Befehle. */
  pending: string[];
  total: number;
  /** Text der Box seit dem letzten Befehl (nur das Ende, für den Prompt). */
  tail: string;
}

/** Gewählte Nachrichten je Sitzung, in der Reihenfolge der Auswahl. */
export const readSelection = writable<Record<SessionId, ListRow[]>>({});
/** Laufende Reihen; endet, wenn nach der letzten Nachricht der Prompt kommt. */
export const readQueues = writable<Record<SessionId, ReadQueue>>({});

/** So viel Text bleibt für die Prompt-Erkennung stehen. */
const TAIL_MAX = 400;

function ohne<T>(m: Record<SessionId, T>, id: SessionId): Record<SessionId, T> {
  const { [id]: _weg, ...rest } = m;
  return rest;
}

export function toggleRead(id: SessionId, row: ListRow): void {
  readSelection.update((m) => {
    // Nummern verschiedener Boxtypen nie mischen (Weiterverbindung zu einer anderen Box).
    const l = (m[id] ?? []).filter((x) => x.kind === row.kind);
    const neu = l.some((x) => x.cmd === row.cmd) ? l.filter((x) => x.cmd !== row.cmd) : [...l, row];
    return neu.length ? { ...m, [id]: neu } : ohne(m, id);
  });
}

export function clearSelection(id: SessionId): void {
  readSelection.update((m) => ohne(m, id));
}

async function sende(id: SessionId, cmd: string): Promise<void> {
  const uid = addCommand(id, cmd);
  try {
    setCommandSend(id, uid, await send(id, `${cmd}\n`));
  } catch (e) {
    // Nicht gesendet (z. B. getrennt): die Reihe endet, nichts Weiteres geht hinaus.
    readQueues.update((m) => ohne(m, id));
    addSendError(id, uid, errText(e));
  }
}

/** Liest die gewählten Nachrichten nacheinander; `prompt` aus `promptOf`. */
export function startReading(id: SessionId, prompt: string): void {
  const l = get(readSelection)[id] ?? [];
  if (!l.length || get(readQueues)[id]) return;
  const [erster, ...pending] = l.map((x) => x.cmd);
  clearSelection(id);
  readQueues.update((m) => ({ ...m, [id]: { kind: l[0].kind, prompt, pending, total: l.length, tail: "" } }));
  void sende(id, erster);
}

/** „Abbrechen“ bzw. Verbindungsende: keine weiteren Befehle. */
export function stopReading(id: SessionId): void {
  readQueues.update((m) => ohne(m, id));
}

/** Verbindung beendet oder Tab geschlossen. */
export function forgetReading(id: SessionId): void {
  if (get(readQueues)[id]) stopReading(id);
  if (get(readSelection)[id]) clearSelection(id);
}

/** Neuer Text der Box: ist der Prompt da, folgt der nächste Befehl. */
export function readingData(id: SessionId, text: string): void {
  const q = get(readQueues)[id];
  if (!q) return;
  const tail = (q.tail + text).slice(-TAIL_MAX);
  if (!isPrompt(q.kind, q.prompt, lastLine(tail))) {
    readQueues.update((m) => ({ ...m, [id]: { ...q, tail } }));
    return;
  }
  const [naechster, ...pending] = q.pending;
  if (naechster === undefined) {
    stopReading(id);
    return;
  }
  readQueues.update((m) => ({ ...m, [id]: { ...q, pending, tail: "" } }));
  void sende(id, naechster);
}
