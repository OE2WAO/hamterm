// Hinweis auf neue Versionen (Abfrage der Releases auf GitHub im Backend).
import { get, writable } from "svelte/store";
import { updateAck, updateCheck, updateSkip, updateStatus as loadStatus, type Settings, type UpdateStatus } from "./api";
import { changeSettings, settings } from "./stores";

/** Erste Abfrage kurz nach dem Start; danach stündlich nachfragen, ob sie fällig ist (höchstens einmal am Tag). */
export const FIRST_CHECK_MS = 20_000;
export const CHECK_TICK_MS = 3_600_000;

export const updateStatus = writable<UpdateStatus | null>(null);

export const updatesOn = (s: Settings | null): boolean => s?.update?.check !== false;

/** Selbsttätige Abfrage; ohne bestätigten Hinweis, ausgeschaltet oder nicht fällig macht das Backend nichts. */
async function autoCheck(): Promise<void> {
  if (!get(updateStatus)?.acknowledged || !updatesOn(get(settings))) return;
  try {
    updateStatus.set(await updateCheck(false));
  } catch {
    // Nur ein Hinweis: Fehler stören den Betrieb nicht.
  }
}

/** Beim Start: Stand laden und die Abfragen planen. Rückgabe beendet sie. */
export function startUpdates(): () => void {
  void (async () => {
    try {
      updateStatus.set(await loadStatus());
    } catch {
      // Ohne Stand gibt es keinen Hinweis und keine Abfrage.
    }
  })();
  const erste = setTimeout(() => void autoCheck(), FIRST_CHECK_MS);
  const takt = setInterval(() => void autoCheck(), CHECK_TICK_MS);
  return () => {
    clearTimeout(erste);
    clearInterval(takt);
  };
}

/** Schaltet die selbsttätige Abfrage und beantwortet damit den Hinweis beim ersten Start. */
export async function setUpdates(on: boolean): Promise<void> {
  // Erst die Einstellung: Scheitert sie, bleibt der Hinweis stehen und es wird nichts abgefragt.
  if (updatesOn(get(settings)) !== on && !(await changeSettings((s) => ({ ...s, update: { ...s.update, check: on } })))) return;
  updateStatus.set(await updateAck());
  if (on) await autoCheck();
}

/** „Jetzt prüfen“; wirft den Schlüssel des Fehlertextes. */
export async function checkNow(): Promise<void> {
  updateStatus.set(await updateCheck(true));
}

export async function skipVersion(version: string | null): Promise<void> {
  updateStatus.set(await updateSkip(version));
}

export type NoteBlock = { kind: "head" | "item" | "text"; parts: { bold: boolean; text: string }[] };

/** Release-Text (Markdown aus dem CHANGELOG) als Blöcke; angezeigt wird er als Text, nie als HTML. */
export function noteBlocks(md: string): NoteBlock[] {
  return md
    .split("\n")
    .map((z) => z.trim())
    .filter(Boolean)
    .map((z) => {
      const m = /^(#{1,6}|[-*])\s+(.*)$/.exec(z);
      const kind = !m ? "text" : m[1].startsWith("#") ? "head" : "item";
      const text = (m ? m[2] : z).replace(/`([^`]*)`/g, "$1").replace(/\[([^\]]+)\]\([^)]*\)/g, "$1");
      const parts = text
        .split("**")
        .map((t, i) => ({ bold: i % 2 === 1, text: t }))
        .filter((p) => p.text);
      return { kind, parts };
    });
}
