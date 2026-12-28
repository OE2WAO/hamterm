// Hinweise, solange das hamterm-Fenster nicht aktiv ist: neue Daten im
// Terminal, eingehende Verbindungen, später neue Mails. Jede Meldung zählt
// (Fenstertitel); Blinken, Hinweisfenster und Ton kommen je Anlass erneut,
// sobald nach einer Pause wieder etwas eintrifft. So löst eine lange
// Mailbox-Ausgabe aus vielen Frames nur einen Hinweis aus.
import type { NotifySettings } from "./api";
import { requestAttention, setUnreadTitle, showNotification } from "./api";

export interface Aktionen {
  flash: () => Promise<void>;
  title: (n: number) => Promise<void>;
  toast: (title: string, body: string) => Promise<void>;
  sound: () => void;
}

/** Erste nicht leere Zeile, für die Benachrichtigung. */
export function ersteZeile(text: string): string {
  return text.split("\n").map((z) => z.trim()).find((z) => z !== "") ?? "";
}

/** Schlüssel der Anlässe. Neue Anlässe (z. B. Mail) bekommen hier einen eigenen. */
export const anlass = {
  daten: (id: number): string => `daten:${id}`,
  eingehend: (id: number): string => `eingehend:${id}`,
  mail: (): string => "mail",
  winlink: (): string => "winlink",
  aprs: (peer: string): string => `aprs:${peer}`,
  notfall: (key: string): string => `notfall:${key}`,
};

/** Ruhezeit je Anlass, nach der neue Daten wieder einen Hinweis auslösen. */
export const PAUSE_MS = 3000;

export class Melder {
  private aktiv = true;
  /** Zeitpunkt der letzten Meldung je Anlass. */
  private zuletzt = new Map<string, number>();
  private zaehler = 0;
  private titelGesetzt = false;

  constructor(
    private a: Aktionen,
    private fehler: (e: unknown) => void = () => {},
    private uhr: () => number = () => Date.now(),
  ) {}

  /** Fenster wurde aktiv: Zähler zurücksetzen, nächste Anlässe melden sofort. */
  fokus(): void {
    this.aktiv = true;
    this.zuletzt.clear();
    this.zaehler = 0;
    if (this.titelGesetzt) {
      this.titelGesetzt = false;
      this.a.title(0).catch(this.fehler);
    }
  }

  blur(): void {
    this.aktiv = false;
  }

  /**
   * Meldet einen Anlass laut Einstellungen. Zählt immer; Hinweis nur nach einer
   * Pause von PAUSE_MS. `still` (stummgeschalteter Tab) unterdrückt Hinweisfenster und Ton.
   */
  melden(schluessel: string, titel: string, text: string, s: NotifySettings | undefined, still = false): void {
    if (this.aktiv || !s) return;
    const jetzt = this.uhr();
    const vorher = this.zuletzt.get(schluessel);
    this.zuletzt.set(schluessel, jetzt);
    this.zaehler += 1;
    if (s.badge) {
      this.titelGesetzt = true;
      this.a.title(this.zaehler).catch(this.fehler);
    }
    if (vorher !== undefined && jetzt - vorher < PAUSE_MS) return;
    if (s.flash) this.a.flash().catch(this.fehler);
    if (still) return;
    if (s.toast) this.a.toast(titel, text).catch(this.fehler);
    if (s.sound) this.a.sound();
  }
}

// --- Ton: kurzer Zweiklang über WebAudio, ohne Audiodatei ---

let ctx: AudioContext | null = null;

/**
 * Bereitet den Ton vor. Browser lassen Audio erst nach einer Benutzeraktion
 * zu; deshalb wird der Kontext bei der ersten Taste/Klick angelegt.
 */
export function tonVorbereiten(): void {
  const an = () => {
    try {
      ctx ??= new AudioContext();
      void ctx.resume();
    } catch {
      /* kein Audio verfügbar */
    }
  };
  window.addEventListener("pointerdown", an, { once: true });
  window.addEventListener("keydown", an, { once: true });
}

export function ton(): void {
  spielen(
    [
      [880, 0],
      [1320, 0.12],
    ],
    0.15,
  );
}

/** Abstand, in dem sich der Notfallton wiederholt. */
export const NOTFALL_TON_MS = 3000;

/** Notfallton: drei absteigende Paare, lauter als der Hinweiston. */
export function notfallTon(): void {
  spielen(
    [0, 0.3, 0.6].flatMap((s) => [
      [1320, s],
      [880, s + 0.13],
    ]),
    0.35,
  );
}

function spielen(toene: number[][], laut: number): void {
  if (!ctx) return;
  const t0 = ctx.currentTime;
  for (const [f, start] of toene as [number, number][]) {
    const o = ctx.createOscillator();
    const g = ctx.createGain();
    o.frequency.value = f;
    g.gain.setValueAtTime(0.0001, t0 + start);
    g.gain.exponentialRampToValueAtTime(laut, t0 + start + 0.01);
    g.gain.exponentialRampToValueAtTime(0.0001, t0 + start + 0.11);
    o.connect(g).connect(ctx.destination);
    o.start(t0 + start);
    o.stop(t0 + start + 0.12);
  }
}

/** Standard-Aktionen über die Tauri-Befehle. */
export const AKTIONEN: Aktionen = {
  flash: () => requestAttention(),
  title: (n) => setUnreadTitle(n),
  toast: (title, body) => showNotification(title, body),
  sound: () => ton(),
};
