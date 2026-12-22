// Tabs der Mail-Automatik (PR-Box-Abruf über Funk, Winlink über Packet): Während
// des Laufs ist die Sitzung als Tab zu sehen (Funkverkehr mitlesen, abbrechen).
// Endet der Lauf ohne Fehler, schließt sich der Tab, sobald die Sitzung getrennt
// ist; mit Fehler bleibt er zum Nachlesen stehen, bis der nächste Lauf beginnt.
// So steht höchstens ein alter Mail-Tab in der Leiste. Beobachtet werden die
// Läufe aller eigenen Rufzeichen in beiden Konten (je Funk-Port läuft höchstens einer).

import { derived, get } from "svelte/store";
import { mailStates, winlinkStates } from "./mail";
import type { SessionId } from "./api";
import { closeSession, mailSessions, sessions } from "./stores";

/**
 * Lauf eines Kontos: Sitzung (oder keine), ob der laufende eine Kontoprüfung ist, und ob der
 * letzte Abgleich bzw. die letzte Kontoprüfung fehlerfrei endete.
 */
type Lauf = { session: SessionId | null; check: boolean; ok: boolean; checkOk: boolean };

/** Läufe je Konto und Rufzeichen (Schlüssel `prbox:<call>` bzw. `winlink:<call>`). */
const laeufe = derived([mailStates, winlinkStates], ([m, w]) => {
  const l = new Map<string, Lauf>();
  for (const [k, s] of Object.entries(m))
    l.set(`prbox:${k}`, { session: s.radio_session ?? null, check: false, ok: !!s.last_report && s.last_report.errors.length === 0, checkOk: false });
  for (const [k, s] of Object.entries(w))
    l.set(`winlink:${k}`, {
      session: s.packet_session ?? null,
      check: s.checking === true,
      ok: !!s.last_report && !s.last_report.error,
      checkOk: !!s.last_check && !s.last_check.error,
    });
  return l;
});

/** Beobachtet Mail- und Winlink-Stand und Tabs; liefert eine Funktion zum Beenden. */
export function startMailTabs(): () => void {
  /** Laufende Sitzung je Konto und Rufzeichen; `check`: Kontoprüfung (Ergebnis dort statt im Bericht). */
  const laufend = new Map<string, { id: SessionId; check: boolean }>();
  /** Tabs, die beim Trennen (bzw. sofort, wenn schon getrennt) schließen. */
  const schliessen = new Set<SessionId>();
  const aufraeumen = (): void => {
    const l = get(sessions);
    for (const id of [...schliessen]) {
      const s = l.find((x) => x.id === id);
      if (!s) {
        // Tab schon von Hand geschlossen.
        schliessen.delete(id);
        continue;
      }
      if (s.state === "Disconnected") {
        schliessen.delete(id);
        closeSession(id);
      }
    }
  };
  const unMail = laeufe.subscribe((all) => {
    const schluessel = new Set([...laufend.keys(), ...all.keys()]);
    for (const k of schluessel) {
      const lauf = all.get(k);
      const id = lauf?.session ?? null;
      const bisher = laufend.get(k) ?? null;
      const alt = bisher?.id ?? null;
      if (id === alt) continue;
      if (id !== null) {
        // Neuer Lauf: stehen gebliebene Tabs früherer Läufe schließen (laufende bleiben).
        const aktiv = new Set([...laufend.values()].map((x) => x.id));
        for (const t of get(mailSessions)) if (t !== id && !aktiv.has(t)) schliessen.add(t);
        mailSessions.update((m) => new Set(m).add(id));
        laufend.set(k, { id, check: lauf?.check === true });
      } else {
        laufend.delete(k);
        // Ohne Fehler zu, mit Fehler bleibt er – bei der Kontoprüfung nach deren Ergebnis.
        const ok = bisher?.check ? lauf?.checkOk : lauf?.ok;
        if (alt !== null && ok) schliessen.add(alt);
      }
    }
    aufraeumen();
  });
  const unTabs = sessions.subscribe(() => aufraeumen());
  return () => {
    unMail();
    unTabs();
  };
}
