// Zwischenspeicher für die Info-Spalte: je Rufzeichen ein Store mit dem Ergebnis von
// `stationInfo`. Ohne Datenbank (Abfrage scheitert) bleibt der Wert `null`, ohne Fehlermeldung.
import { readable, writable, type Readable, type Writable } from "svelte/store";
import { stationInfo, type StationInfo } from "./api";
import { logTick, onDirectoryChanged } from "./stores";

interface Eintrag {
  store: Writable<StationInfo | null>;
  nr: number;
  /** Hat der Eintrag gerade Abonnenten (angezeigt)? */
  aktiv: boolean;
}

const cache = new Map<string, Eintrag>();

function laden(call: string, e: Eintrag): void {
  const n = ++e.nr;
  stationInfo(call)
    .then((i) => {
      if (n === e.nr) e.store.set(i);
    })
    .catch(() => {
      // Keine Datenbank o. Ä.: nur Live-Daten anzeigen.
      if (n === e.nr) e.store.set(null);
    });
}

/** Info zu einem Rufzeichen (Zuordnungsregel im Backend); `null`, solange unbekannt oder ohne Datenbank. */
export function infoFor(call: string): Readable<StationInfo | null> {
  const key = call.trim().toUpperCase();
  if (!key) return readable(null);
  let e = cache.get(key);
  if (!e) {
    const neu: Eintrag = { store: undefined as never, nr: 0, aktiv: false };
    neu.store = writable<StationInfo | null>(null, () => {
      neu.aktiv = true;
      return () => {
        neu.aktiv = false;
      };
    });
    e = neu;
    cache.set(key, e);
    laden(key, e);
  }
  return { subscribe: e.store.subscribe };
}

function auffrischen(k: string, e: Eintrag): void {
  if (e.aktiv) laden(k, e);
  else cache.delete(k);
}

/** Verwirft den Zwischenspeicher (ein Rufzeichen oder alle): Angezeigtes wird neu geladen, der Rest vergessen. */
export function invalidate(call?: string): void {
  if (call === undefined) {
    for (const [k, e] of [...cache]) auffrischen(k, e);
    return;
  }
  const k = call.trim().toUpperCase();
  const e = cache.get(k);
  if (e) auffrischen(k, e);
}

// Übernommene Stationsdaten einer hamterm-Gegenstelle ändern das Verzeichnis.
onDirectoryChanged((call) => invalidate(call));

/** Anzahl zwischengespeicherter Rufzeichen (Tests). */
export function cacheSize(): number {
  return cache.size;
}

/** Leert den Speicher und hält ein ausstehendes Nachladen an (Tests). */
export function clearStationCache(): void {
  cache.clear();
  clearTimeout(nachTimer);
  nachTimer = undefined;
}

/** Zweite Abfrage nach einem Ereignis: Der Protokoll-Thread schreibt verzögert. */
const NACH_MS = 1000;
let nachTimer: ReturnType<typeof setTimeout> | undefined;
let ersterWert = true;

// Verbindungsende und neue Sitzungen ändern Letzte Verbindung/Anzahl.
logTick.subscribe(() => {
  // Der Anfangswert beim Abonnieren ist kein Ereignis.
  if (ersterWert) {
    ersterWert = false;
    return;
  }
  invalidate();
  clearTimeout(nachTimer);
  nachTimer = setTimeout(() => {
    for (const [k, e] of cache) if (e.aktiv) laden(k, e);
  }, NACH_MS);
});
