/** Eingabe-Historie des Terminals: je Tab (Sitzung) getrennt, nur im Speicher. */
export const HISTORY_MAX = 100;

const verlaeufe = new Map<number, string[]>();

/** Gesendete Eingabe für den Tab `tab` merken; leere Eingaben und direkte Wiederholungen nicht. */
export function remember(tab: number, text: string): void {
  if (text.trim() === "") return;
  const e = verlaeufe.get(tab) ?? [];
  if (e[e.length - 1] === text) return;
  e.push(text);
  if (e.length > HISTORY_MAX) e.splice(0, e.length - HISTORY_MAX);
  verlaeufe.set(tab, e);
}

/** Historie eines geschlossenen Tabs verwerfen. */
export function forgetHistory(tab: number): void {
  verlaeufe.delete(tab);
}

/** Neu verbinden: die Historie wandert mit dem Verlauf in den neuen Tab. */
export function moveHistory(from: number, to: number): void {
  const e = verlaeufe.get(from);
  verlaeufe.delete(from);
  if (e) verlaeufe.set(to, e);
}

/** Nur für Tests. */
export function clearHistory(): void {
  verlaeufe.clear();
}

/** Gesendete Texte (älteste zuerst) als Historie: ohne leere und direkte Wiederholungen, wie `remember`. */
export function sentTexts(texts: string[]): string[] {
  return texts.filter((t, i) => t.trim() !== "" && t !== texts[i - 1]);
}

/**
 * Blättern in der Historie eines Tabs, oder in den Einträgen von `quelle` (älteste zuerst). `null` = Ende erreicht, nichts ändern.
 * Beim ersten Schritt nach oben wird der aktuelle Entwurf gemerkt und am unteren Ende wiederhergestellt.
 */
export class HistoryCursor {
  private pos: number | null = null;
  private entwurf = "";
  private tab: number | null = null;

  constructor(private quelle?: () => string[]) {}

  /** Tab wechseln; das Blättern beginnt wieder beim neuesten Eintrag. */
  setTab(tab: number): void {
    this.tab = tab;
    this.reset();
  }

  private get eintraege(): string[] {
    if (this.quelle) return this.quelle();
    return this.tab === null ? [] : (verlaeufe.get(this.tab) ?? []);
  }

  up(current: string): string | null {
    const e = this.eintraege;
    if (e.length === 0) return null;
    if (this.pos === null) {
      this.entwurf = current;
      this.pos = e.length - 1;
    } else if (this.pos > 0) {
      this.pos--;
    } else {
      return null;
    }
    return e[this.pos];
  }

  down(): string | null {
    if (this.pos === null) return null;
    const e = this.eintraege;
    if (this.pos < e.length - 1) {
      this.pos++;
      return e[this.pos];
    }
    this.pos = null;
    return this.entwurf;
  }

  reset(): void {
    this.pos = null;
    this.entwurf = "";
  }
}
