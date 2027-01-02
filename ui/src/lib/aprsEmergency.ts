// APRS-Notfallwarnung: gemeldete Notfälle, welcher gezeigt wird, Quittieren, Ton.
// Ein neuer Notfall holt die Karte nur dann her, wenn kein anderer unquittierter offen ist.
import { derived, get, writable, type Readable } from "svelte/store";
import type { AprsEmergency } from "./api";

export interface EmergencyItem {
  /** Letzte Aussendung (Text, Position, Zeit). */
  alert: AprsEmergency;
  /** Quittiert um (ms); `null` = noch nicht. */
  ackedMs: number | null;
  /** Große Meldung offen (sonst schmale Zeile). */
  open: boolean;
  /** Die Station sendet kein Notfallkennzeichen mehr. */
  ended: boolean;
  /** Notruf kam (auch) in einer Nachricht: Eine Bake ohne Kennzeichen beendet ihn nicht. */
  fromMessage: boolean;
}

export const emergencies = writable<EmergencyItem[]>([]);
/** Gezeigter Eintrag in `emergencies`. */
export const emergencyIndex = writable(0);
/** Schlüssel der Station, auf die die Karte springen soll (setzt die Karte zurück). */
export const emergencyJump = writable<string | null>(null);
/** „Ton aus“ bis zum nächsten neuen Notfall. */
export const emergencySilent = writable(false);

const waiting = (i: EmergencyItem): boolean => i.ackedMs === null && !i.ended;

/** Alarmton wiederholen: ein laufender Notfall ist nicht quittiert. */
export const emergencySound: Readable<boolean> = derived([emergencies, emergencySilent], ([l, still]) => !still && l.some(waiting));

function show(index: number): void {
  emergencyIndex.set(index);
  emergencyJump.set(get(emergencies)[index]?.alert.key ?? null);
}

/** Notfallmeldung übernehmen; `true` = neu (Ansicht umschalten, Ton). */
export function applyEmergency(alert: AprsEmergency): boolean {
  const list = get(emergencies);
  const at = list.findIndex((i) => i.alert.key === alert.key);
  const old = at >= 0 ? list[at] : null;
  // Eine Probe ersetzt keinen laufenden Notfall derselben Station.
  if (old && !old.ended && old.alert.kind === "Emergency" && alert.kind === "Test") return false;
  // Aus einer angezeigten Probe wird ein Notfall: immer neu melden.
  const raised = old?.alert.kind === "Test" && alert.kind === "Emergency";
  const fromMessage = alert.sign === "Message" || (!!old && !old.ended && old.fromMessage && !raised);
  if (!alert.first && !raised) {
    // Weitere Aussendung: nur nachführen; war sie nicht gezeigt (geschlossen), bleibt es dabei.
    if (at >= 0) emergencies.set(list.map((i, n) => (n === at ? { ...i, alert, ended: false, fromMessage } : i)));
    return false;
  }
  const other = list.some((i, n) => n !== at && waiting(i));
  const item: EmergencyItem = { alert, ackedMs: null, open: true, ended: false, fromMessage };
  emergencies.set(at >= 0 ? list.map((i, n) => (n === at ? item : i)) : [...list, item]);
  emergencySilent.set(false);
  if (!other) show(at >= 0 ? at : list.length);
  return true;
}

/** Notfall aufgehoben: Quittierte verschwinden, andere bleiben mit Hinweis stehen. */
export function endEmergency(key: string): void {
  const i = get(emergencies).find((x) => x.alert.key === key);
  // Ein Notruf in einer Nachricht endet nicht mit einer gewöhnlichen Bake.
  if (!i || i.fromMessage) return;
  if (i.ackedMs !== null) closeEmergency(key);
  else emergencies.update((l) => l.map((x) => (x.alert.key === key ? { ...x, ended: true } : x)));
}

/** Gezeigten Notfall quittieren; ein weiterer offener kommt danach an die Reihe. */
export function ackEmergency(key: string, now: number = Date.now()): void {
  emergencies.update((l) => l.map((x) => (x.alert.key === key ? { ...x, ackedMs: now, open: false } : x)));
  const next = get(emergencies).findIndex((x) => x.ackedMs === null);
  if (next >= 0) show(next);
}

/** Blättern mit ‹ und ›: die Karte folgt. */
export function stepEmergency(d: 1 | -1): void {
  const n = get(emergencies).length;
  if (n) show((get(emergencyIndex) + d + n) % n);
}

/** „Zeigen“ in der schmalen Zeile: Meldung wieder groß, Karte auf die Station. */
export function reopenEmergency(key: string): void {
  emergencies.update((l) => l.map((x) => (x.alert.key === key ? { ...x, open: true } : x)));
  show(get(emergencies).findIndex((x) => x.alert.key === key));
}

/** Meldung samt Rahmen entfernen. */
export function closeEmergency(key: string): void {
  const l = get(emergencies);
  const at = l.findIndex((x) => x.alert.key === key);
  if (at < 0) return;
  const rest = l.filter((_, n) => n !== at);
  emergencies.set(rest);
  emergencyIndex.update((i) => Math.max(0, Math.min(i > at ? i - 1 : i, rest.length - 1)));
}

/** Meldungen entfernen, auf die `drop` zutrifft (Absender wird ignoriert). */
export function dropEmergencies(drop: (from: string) => boolean): void {
  for (const i of get(emergencies)) if (drop(i.alert.from)) closeEmergency(i.alert.key);
}

/** Svelte-Aktion: meldet die Höhe eines Elements jetzt und bei jeder Änderung. */
export function watchHeight(node: HTMLElement, report: (h: number) => void): { destroy: () => void } {
  const measure = () => report(node.offsetHeight);
  measure();
  const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
  ro?.observe(node);
  return { destroy: () => ro?.disconnect() };
}
