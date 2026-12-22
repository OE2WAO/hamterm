// Textsuche (Terminal, später Mail): Treffer finden und Text für die Markierung zerlegen.

/** Treffer als [Anfang, Ende) im Text; ohne Groß-/Kleinschreibung, nicht überlappend. */
export function findMatches(text: string, query: string): [number, number][] {
  if (!query) return [];
  const h = text.toLocaleLowerCase();
  const q = query.toLocaleLowerCase();
  // Kleinschreibung kann die Länge ändern (selten, z. B. „İ“); dann ohne Treffer statt falscher Stellen.
  if (h.length !== text.length) return [];
  const out: [number, number][] = [];
  let i = h.indexOf(q);
  while (i >= 0) {
    out.push([i, i + q.length]);
    i = h.indexOf(q, i + q.length);
  }
  return out;
}

export interface Segment {
  text: string;
  /** Laufende Nummer des Treffers über alle Texte, sonst -1. */
  hit: number;
}

/**
 * Zerlegt den Ausschnitt `text`, der im Gesamttext bei `offset` beginnt, in
 * Stücke mit und ohne Treffer. `ranges` sind die Treffer im Gesamttext,
 * `base` die laufende Nummer des ersten davon. Ein Treffer, der über den
 * Ausschnitt hinausreicht, wird im Ausschnitt markiert (gleiche Nummer).
 */
export function segments(text: string, offset: number, ranges: [number, number][], base: number): Segment[] {
  const out: Segment[] = [];
  const ende = offset + text.length;
  let pos = offset;
  ranges.forEach(([a, b], k) => {
    if (b <= offset || a >= ende) return;
    const s = Math.max(a, offset);
    const e = Math.min(b, ende);
    if (s > pos) out.push({ text: text.slice(pos - offset, s - offset), hit: -1 });
    out.push({ text: text.slice(s - offset, e - offset), hit: base + k });
    pos = e;
  });
  if (pos < ende || out.length === 0) out.push({ text: text.slice(pos - offset), hit: -1 });
  return out;
}

/** Anfangsstellen aufeinanderfolgender Teile eines Texts. */
export function offsets(parts: { value: string }[]): number[] {
  const out: number[] = [];
  let n = 0;
  for (const p of parts) {
    out.push(n);
    n += p.value.length;
  }
  return out;
}
