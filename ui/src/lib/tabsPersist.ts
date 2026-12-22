// Offene Terminal-Tabs für den nächsten Start: beim Start wiederherstellen,
// danach Änderungen gedrosselt als Schnappschuss ans Backend geben (das
// schreibt alle 30 s und beim Programmende).

import { get } from "svelte/store";
import { loadTabs, putTabs } from "./api";
import { activeSession, drafts, restoreTabs, sessions, settings, tabsSnapshot, termStyleOverride, transcripts } from "./stores";

/** Höchstens ein Schnappschuss je Zeitraum (ms) nach Änderungen. */
export const PUT_DELAY_MS = 2000;

const eingeschaltet = (): boolean => get(settings)?.terminal?.restore_tabs !== false;

/**
 * Stellt gespeicherte Tabs wieder her und beobachtet danach Änderungen.
 * Liefert eine Funktion zum Beenden (Tests).
 */
export async function startTabPersistence(delay = PUT_DELAY_MS): Promise<() => void> {
  try {
    const json = await loadTabs();
    if (json) restoreTabs(json);
  } catch {
    // Ohne gespeicherte Tabs weiter.
  }
  let timer: ReturnType<typeof setTimeout> | null = null;
  let bereit = false;
  const jetzt = (): void => {
    if (timer) clearTimeout(timer);
    timer = null;
    if (!eingeschaltet()) return;
    putTabs(JSON.stringify(tabsSnapshot())).catch(() => {});
  };
  const geaendert = (): void => {
    // Gedrosselt, nicht entprellt: bei Dauerverkehr trotzdem alle `delay` ms.
    if (!bereit || !eingeschaltet() || timer) return;
    timer = setTimeout(jetzt, delay);
  };
  // Tabs geöffnet/geschlossen, Zustand oder aktiver Tab: sofort übergeben, damit
  // ein kurz vor dem Beenden geschlossener Tab nicht wiederkommt (der Timer
  // stirbt mit dem Fenster, das Backend schreibt nur Übergebenes).
  // Mehrere Änderungen einer Aktion (z. B. Tab schließen: aktiver Tab und
  // Liste) ergeben einen Schnappschuss.
  let vorgemerkt = false;
  const sofort = (): void => {
    if (!bereit || vorgemerkt) return;
    vorgemerkt = true;
    queueMicrotask(() => {
      vorgemerkt = false;
      if (bereit) jetzt();
    });
  };
  // Sitzungen ändern sich auch bei Statistik und Zustand: sofort nur, wenn
  // Tabs dazukommen, wegfallen oder ein anderer aktiv ist; sonst gedrosselt.
  let tabsVorher = "";
  const tabsGeaendert = (): void => {
    const jetztTabs = `${get(sessions).map((x) => x.id).join(",")}|${get(activeSession)}`;
    if (jetztTabs !== tabsVorher) {
      tabsVorher = jetztTabs;
      sofort();
    } else geaendert();
  };
  let warAn = eingeschaltet();
  const abmelden = [
    ...[transcripts, drafts].map((s) => s.subscribe(geaendert)),
    ...[sessions, activeSession].map((s) => s.subscribe(tabsGeaendert)),
    // Anzeigestil umgeschaltet: sofort, damit er auch kurz vor dem Beenden erhalten bleibt.
    termStyleOverride.subscribe(sofort),
    // Option wieder eingeschaltet: aktuellen Stand gleich vormerken.
    settings.subscribe(() => {
      const an = eingeschaltet();
      if (an && !warAn) sofort();
      warAn = an;
    }),
  ];
  bereit = true;
  // Den wiederhergestellten Stand gleich wieder vormerken: ohne neue Änderung
  // bliebe sonst beim nächsten Programmende nichts gespeichert.
  geaendert();
  return () => {
    bereit = false;
    abmelden.forEach((f) => f());
    if (timer) clearTimeout(timer);
  };
}
