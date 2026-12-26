// Eingabelogik eines Funkwegs in den Optionen, gemeinsam für MAIL → Funk (PR-Box)
// und Winlink → Packet: Feld übernehmen (bei Fehler zurück), Pfad (Eingabe bei Fehler
// sichtbar), Intervall (0 = aus, sonst mindestens 10 mit Hinweis) und die Fehlerablage:
// Weg-Fehler (Ziel-Rufzeichen, Pfad) übersetzt unter „Pfad“, alle anderen unter dem Schalter.

import { get } from "svelte/store";
import { engineText } from "./engineText";
import { t } from "./i18n";
import { radioIntervalInput } from "./mail";

type Tr = (key: string) => string;

/** Felder, die ein Funkweg hat (das Funkmodem kennt keinen Pfad). */
export type RadioRouteFields = { via?: string; interval_min: number };

export interface RadioRouteOptions<R> {
  /** Speichert die Änderung `f`; Fehler an `onError`; `true` = gespeichert. */
  save: (f: (r: R) => R, onError: (e: string) => void) => Promise<boolean>;
  /** Fehler unter dem Schalter für die Anzeige aufbereiten; ohne: unverändert. */
  switchText?: (e: string, tr: Tr) => string;
  /** Vor jedem Speichern (z. B. Hinweise des Backends löschen). */
  onStart?: () => void;
}

export class RadioRouteForm<R extends RadioRouteFields> {
  /** Fehler unter dem Schalter. */
  error = $state("");
  /** Fehler von Ziel-Rufzeichen oder Pfad, unter „Pfad“. */
  pathError = $state("");
  /** Eingegebener, noch nicht angenommener Pfad (bei Fehler sichtbar behalten). */
  pathInput = $state<string | null>(null);
  /** Intervall wurde auf das Minimum angehoben (Hinweis). */
  raised = $state(false);
  /** Änderung von Ziel oder Pfad wird gespeichert. */
  busy = $state(false);

  #o: RadioRouteOptions<R>;

  constructor(o: RadioRouteOptions<R>) {
    this.#o = o;
  }

  /** Alles zurück (anderes Rufzeichen gewählt). */
  reset(): void {
    this.error = "";
    this.pathError = "";
    this.pathInput = null;
    this.raised = false;
  }

  /** Speichert eine Änderung. `path`: Fehler gehören unter „Pfad“; `revert` bei Fehler, `after` nach Erfolg. */
  change(f: (r: R) => R, opt: { path?: boolean; after?: () => void; revert?: () => void } = {}): void {
    this.error = "";
    this.pathError = "";
    this.raised = false;
    this.#o.onStart?.();
    if (opt.path) this.busy = true;
    void this.#o
      .save(f, (e) => {
        const tr = get(t);
        if (opt.path) this.pathError = engineText(e, tr);
        else this.error = this.#o.switchText ? this.#o.switchText(e, tr) : engineText(e, tr);
        opt.revert?.();
      })
      .then((ok) => {
        if (opt.path) this.busy = false;
        if (ok) {
          this.pathInput = null;
          opt.after?.();
        }
      });
  }

  /** Ziel-Rufzeichen (Box, Gateway): groß und getrimmt; bei Fehler springt das Feld zurück. */
  target<K extends keyof R & string>(key: K, alt: string, el: HTMLInputElement): void {
    const v = el.value.trim().toUpperCase();
    el.value = v;
    if (v !== alt) this.change((r) => ({ ...r, [key]: v }), { path: true, revert: () => (el.value = alt) });
  }

  /** Pfad: getrimmt; bei Fehler bleibt die Eingabe sichtbar. */
  via(alt: string, el: HTMLInputElement): void {
    const v = el.value.trim();
    el.value = v;
    this.pathInput = v;
    if (v !== alt) this.change((r) => ({ ...r, via: v }), { path: true });
    else this.pathInput = null;
  }

  /** Intervall: 0 = aus, sonst mindestens 10 (Hinweis); Unsinn stellt den alten Wert wieder her. */
  interval(alt: number, el: HTMLInputElement): void {
    const i = radioIntervalInput(el.value);
    if (i === null) {
      el.value = String(alt);
      return;
    }
    el.value = String(i.value);
    if (i.value !== alt) this.change((r) => ({ ...r, interval_min: i.value }), { after: () => (this.raised = i.raised), revert: () => (el.value = String(alt)) });
    else this.raised = i.raised;
  }
}
